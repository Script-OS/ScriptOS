//! Assembler's Native domain-4 raw client. Session and Head travel through the independent raw
//! slot and its one-page Ordinary owner window. Recover copies the named record into a
//! caller-owned destination; persist ObjectPuts that record and CAS-replaces Head. This does
//! not call Package/Identity or publish Ready.

use crate::boot_invocation::{
    raw_next_operation as next_operation, raw_put_object as put_object,
    raw_read_object as read_object, raw_read_ref as read_ref,
    raw_require_success as require_success, raw_words as words,
};
use crate::{
    assembler_preparation::{self, RecoveredPreparation},
    boot_invocation,
};
#[cfg(any(feature = "package-verification", test))]
use crate::assembler_blueprint;
use core::cell::RefCell;
use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
use shared::bootstrap_preparation::{self as preparation, PreparationRecord, MAX_BYTES};
use shared::kernel_abi::{AbsoluteDeadline, KernelStatus, RawHandle};
use shared::raw_store::RAW_STORE_PAGE_BYTES;
use shared::raw_store_service::{
    RawStoreEndpointRequest as Request, RawStoreServiceReply, RawStoreSessionObservation,
    RAW_STORE_SESSION_OBSERVATION_BYTES,
};
use shared::system_boot::*;

pub use crate::boot_invocation::RawCallError as ReadError;
pub use assembler_preparation::Error;

// Share recovery's same-deadline wait with boot Source reads. Only a proven unstarted
// WouldBlock may wait; Invocation or descriptor-custody uncertainty still ends this path.
fn call_with_admission_wait(
    request: Request,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, ReadError> {
    let handles = assembler_initial_handles();
    boot_invocation::raw_call_with_admission_wait(
        handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
        handles[ASSEMBLER_CLOCK_SLOT as usize],
        handles[ASSEMBLER_RAW_CLIENT_SLOT as usize],
        end, ASSEMBLER_RAW_REQUEST_WINDOW_TICKS, ASSEMBLER_IDLE_SLEEP_TICKS, request, execute,
    )
}

/// Read one range of the already committed loader configuration through this assembler's
/// sealed RawStore client. The Namespace owner supplies the exact selected ObjectId and length.
///
/// # Safety
/// `owner_page` is the exclusive, page-aligned RawStore MM window and does not alias `output`.
/// No other RawStore invocation may use the window until this call returns.
#[cfg(all(target_os = "scriptos", feature = "package-verification"))]
pub unsafe fn read_configuration_range(
    reply: RawHandle,
    parent_end: AbsoluteDeadline,
    object_id: [u8; 32],
    object_length: usize,
    offset: u64,
    buffer: RawHandle,
    owner_page: *const u8,
    output: &mut [u8],
) -> Result<(u64, usize), ReadError> {
    if owner_page.is_null() || owner_page as usize % RAW_STORE_PAGE_BYTES != 0 {
        return Err(ReadError::Body);
    }
    let handles = assembler_initial_handles();
    let mut call = |request| {
        let clock = handles[ASSEMBLER_CLOCK_SLOT as usize];
        let mut execute = |trap| unsafe { runtime_native::trap::invoke(trap) };
        let mut end = boot_invocation::deadline(clock, ASSEMBLER_RAW_REQUEST_WINDOW_TICKS, &mut execute)
            .map_err(ReadError::Kernel)?;
        if end.clock_epoch != parent_end.clock_epoch {
            return Err(ReadError::OuterDeadline(KernelStatus::ClockEpochMismatch));
        }
        end.ticks = end.ticks.min(parent_end.ticks);
        boot_invocation::raw_call_with_deadline_guarded(
            handles[ASSEMBLER_PROCESS_SELF_SLOT as usize], clock,
            handles[ASSEMBLER_RAW_CLIENT_SLOT as usize], end,
            ASSEMBLER_RAW_REQUEST_WINDOW_TICKS, request, reply, &mut execute,
        )
    };
    unsafe {
        boot_invocation::raw_read_object_range(
            object_id, offset, object_length as u64, buffer, owner_page, output, &mut call,
        )
    }
}

/// Read the signed initial locator and its exact immutable configuration objects through the
/// existing assembler-domain client. Each configuration is compared to the original checked
/// Assembly owner while its bytes are live. The caller must still establish complete durable
/// retention and commit the Selection journal before use.
///
/// # Safety
/// Same sealed raw handle, exclusive owner page, and private destination contract as `recover`.
/// No owner-page reference may survive a synchronous raw invocation.
#[cfg(all(target_os = "scriptos", feature = "package-verification"))]
pub unsafe fn read_initial_blueprint<'a>(
    expected_store: [u8; 32],
    expected_workspace: u64,
    locator: shared::startup_abi::InitialBlueprintSelectionObjectId,
    buffer: RawHandle,
    owner_page: *const u8,
    destination: &'a mut [u8],
    owner: &crate::assembly_runtime::RuntimeAssemblyOwner,
    machine: shared::boot_native_source::BootNativeSourceSelection,
) -> Result<assembler_blueprint::InitialBlueprint<'a>, assembler_blueprint::Error<ReadError>> {
    unsafe {
        read_initial_blueprint_with(
            expected_store,
            expected_workspace,
            locator,
            buffer,
            owner_page,
            destination,
            |configuration| owner.check_initial_configuration_targets(machine, configuration).is_ok(),
            &mut |call| runtime_native::trap::invoke(call),
        )
    }
}

#[cfg(any(feature = "package-verification", test))]
pub(crate) unsafe fn read_initial_blueprint_with<'a>(
    expected_store: [u8; 32],
    expected_workspace: u64,
    locator: shared::startup_abi::InitialBlueprintSelectionObjectId,
    buffer: RawHandle,
    owner_page: *const u8,
    destination: &'a mut [u8],
    check: impl FnMut(shared::blueprint_selection::ConfigurationRecord<'_>) -> bool,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<assembler_blueprint::InitialBlueprint<'a>, assembler_blueprint::Error<ReadError>> {
    use assembler_blueprint::Error as BlueprintError;
    if owner_page.is_null() || owner_page as usize % RAW_STORE_PAGE_BYTES != 0 {
        return Err(BlueprintError::Input);
    }
    let handles = assembler_initial_handles();
    let mut call = |request| {
        let end = boot_invocation::deadline(
            handles[ASSEMBLER_CLOCK_SLOT as usize],
            ASSEMBLER_RAW_REQUEST_WINDOW_TICKS,
            execute,
        )
        .map_err(ReadError::Kernel)?;
        call_with_admission_wait(request, end, execute)
    };
    let reply = call(Request::DescribeSession {
        buffer_offset: 0,
        buffer,
    })
    .map_err(BlueprintError::Read)?;
    require_success(reply).map_err(BlueprintError::Read)?;
    let session = {
        let bytes = unsafe { core::slice::from_raw_parts(owner_page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
        RawStoreSessionObservation::from_le_bytes(bytes.try_into().unwrap())
            .filter(|session| reply.matches_session_observation(*session))
            .ok_or(BlueprintError::Input)?
    };
    if session.store_id() != expected_store
        || session.anchor_generation() == 0
        || session.anchor_generation() == u64::MAX
    {
        return Err(BlueprintError::Input);
    }
    assembler_blueprint::read_initial(
        expected_store,
        expected_workspace,
        locator,
        destination,
        |id, output| unsafe {
            read_object(id, output.len() as u64, buffer, owner_page, output, &mut call)
        },
        check,
    )
}

// Same local domain-4 writer and original owner window, with its separate business Heads.
#[cfg(any(feature = "package-verification", test))]
#[path = "assembler_assembly.rs"]
pub mod assembly;

/// Head after a successful persist. Matching the current selector does not grant Ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PersistedPreparation {
    pub object_id: [u8; 32],
    pub ref_sequence: u64,
}

/// Read the independently machine-selected source after preparation persistence. This is a
/// direct immutable input fact, not an AssemblyHead, checked launch plan or grant.
///
/// # Safety
/// Same original sealed Raw handle and owner-window custody contract as `recover`; the
/// destination is exclusive scratch and no reference to the owner page spans IPC.
#[cfg(target_os = "scriptos")]
pub unsafe fn read_boot_source(
    expected_store: [u8; 32],
    selection: shared::boot_native_source::BootNativeSourceSelection,
    buffer: RawHandle,
    owner_page: *const u8,
    destination: &mut [u8],
) -> Result<(), ReadError> {
    unsafe {
        read_boot_source_with(
            expected_store,
            selection,
            buffer,
            owner_page,
            destination,
            &mut |call| runtime_native::trap::invoke(call),
        )
    }
}

pub(crate) unsafe fn read_boot_source_with(
    expected_store: [u8; 32],
    selection: shared::boot_native_source::BootNativeSourceSelection,
    buffer: RawHandle,
    owner_page: *const u8,
    destination: &mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), ReadError> {
    let source_bytes = usize::try_from(selection.source_bytes()).map_err(|_| ReadError::Body)?;
    if expected_store == [0; 32]
        || destination.len() < source_bytes
        || owner_page.is_null()
        || owner_page as usize % RAW_STORE_PAGE_BYTES != 0
    {
        return Err(ReadError::Body);
    }
    let handles = assembler_initial_handles();
    let mut call = |request| {
        let end = boot_invocation::deadline(
            handles[ASSEMBLER_CLOCK_SLOT as usize],
            ASSEMBLER_RAW_REQUEST_WINDOW_TICKS,
            execute,
        )
        .map_err(ReadError::Kernel)?;
        call_with_admission_wait(request, end, execute)
    };
    let reply = call(Request::DescribeSession {
        buffer_offset: 0,
        buffer,
    })?;
    require_success(reply)?;
    let session = {
        let bytes =
            unsafe { core::slice::from_raw_parts(owner_page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
        RawStoreSessionObservation::from_le_bytes(bytes.try_into().unwrap())
            .filter(|session| reply.matches_session_observation(*session))
            .ok_or(ReadError::Body)?
    };
    if session.store_id() != expected_store || session.anchor_generation() == 0 {
        return Err(ReadError::Body);
    }
    let object_id = selection.action().source_object_id;
    let retained =
        unsafe { read_ref(selection.retention_ref_key(), buffer, owner_page, &mut call) }?
            .ok_or(ReadError::Body)?;
    if retained.0 != object_id || retained.1 == 0 || retained.1 == u64::MAX {
        return Err(ReadError::Body);
    }
    let output = &mut destination[..source_bytes];
    let (total, copied) = unsafe {
        read_object(
            object_id,
            selection.source_bytes(),
            buffer,
            owner_page,
            output,
            &mut call,
        )
    }?;
    if total != selection.source_bytes() || copied != source_bytes {
        return Err(ReadError::Body);
    }
    selection.check_source(output).map_err(|_| ReadError::Body)
}

/// Observe the authenticated session and Head, then recover the named record through the owner
/// window into `destination`. `Ok(None)` is verified Head absence. Isolated objects are not
/// facts. Source, missing, incomplete and damaged records are not an empty domain.
///
/// # Safety
/// Entry must validate the sealed ProcessSelf/Clock/raw Endpoint handles, current role and
/// exclusive domain-4 binding before calling. `owner_page` is the exact live page-aligned,
/// one-page Ordinary RW MM owner mapping for `buffer` under WriteTransferred/ReturnOnAnyTerminal.
/// The sole caller owns it without aliases or outstanding invocations. No Rust reference to the
/// owner page may span an invocation. On error enter pre-Ready failure/D90 without accessing or
/// scrubbing the transferred window. `destination` is caller-owned; this function does not
/// allocate and does not retain a mapping. Matching the current selector does not grant Ready.
#[cfg(target_os = "scriptos")]
pub unsafe fn recover<'a>(
    expected_store: [u8; 32],
    buffer: RawHandle,
    owner_page: *const u8,
    destination: &'a mut [u8],
) -> Result<Option<RecoveredPreparation<'a>>, Error<ReadError>> {
    unsafe {
        recover_with(
            expected_store,
            buffer,
            owner_page,
            destination,
            &mut |call| {
                // SAFETY: the helper keeps its descriptor and exclusive raw owner page alive
                // across each synchronous call.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

pub(crate) unsafe fn recover_with<'a>(
    expected_store: [u8; 32],
    buffer: RawHandle,
    owner_page: *const u8,
    destination: &'a mut [u8],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<Option<RecoveredPreparation<'a>>, Error<ReadError>> {
    if owner_page.is_null() || owner_page as usize % RAW_STORE_PAGE_BYTES != 0 {
        return Err(Error::Source(ReadError::Body));
    }
    let handles = assembler_initial_handles();
    let call = RefCell::new(|request| {
        let clock = handles[ASSEMBLER_CLOCK_SLOT as usize];
        let end = boot_invocation::deadline(clock, ASSEMBLER_RAW_REQUEST_WINDOW_TICKS, execute)
            .map_err(ReadError::Kernel)?;
        call_with_admission_wait(request, end, execute)
    });
    let reply = call.borrow_mut()(Request::DescribeSession {
        buffer_offset: 0,
        buffer,
    })
    .map_err(Error::Source)?;
    require_success(reply).map_err(Error::Source)?;
    // SAFETY: TakeResult plus both closes completed with successful original delivery. Copy the
    // session observation now; no reference to this page survives the next call.
    let session = {
        let bytes =
            unsafe { core::slice::from_raw_parts(owner_page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
        RawStoreSessionObservation::from_le_bytes(bytes.try_into().unwrap())
            .filter(|session| reply.matches_session_observation(*session))
            .ok_or(Error::Source(ReadError::Body))?
    };
    // SAFETY: only the sealed original owner window is consumed after a successful raw return.
    let head = unsafe {
        read_ref(
            preparation::head_key(),
            buffer,
            owner_page,
            &mut *call.borrow_mut(),
        )
    }
    .map_err(Error::Source)?;
    assembler_preparation::recover(
        expected_store,
        session.store_id(),
        session.anchor_generation(),
        Ok(head),
        destination,
        |id, output| unsafe {
            read_object(
                id,
                MAX_BYTES as u64,
                buffer,
                owner_page,
                output,
                &mut *call.borrow_mut(),
            )
        },
    )
}

/// ObjectPut the encoded record, then CAS Head from the exact value validated by recovery.
/// Recheck that value before either reuse or writing; an intervening change is not a new base.
/// Head already naming this exact valid object is reused. Isolated objects are not facts.
/// Unknown write effects fail-stop. This does not allocate and does not retain a mapping.
///
/// # Safety
/// Same sealed-handle and exclusive-lifetime contract as [`recover`], except `owner_page` is
/// writable: WriteObjectChunk copies one Ordinary page of payload into it before each invoke.
/// `expected_head` must be the ID/sequence returned by successful recovery, or its verified absence.
/// No Rust reference to the owner page may span an invocation.
#[cfg(target_os = "scriptos")]
pub unsafe fn persist(
    expected_store: [u8; 32],
    expected_head: Option<([u8; 32], u64)>,
    record: &[u8],
    buffer: RawHandle,
    owner_page: *mut u8,
) -> Result<PersistedPreparation, Error<ReadError>> {
    unsafe {
        persist_with(
            expected_store,
            expected_head,
            record,
            buffer,
            owner_page,
            &mut |call| {
                // SAFETY: the helper keeps its descriptor and exclusive raw owner page alive
                // across each synchronous call.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

pub(crate) unsafe fn persist_with(
    expected_store: [u8; 32],
    expected_head: Option<([u8; 32], u64)>,
    record: &[u8],
    buffer: RawHandle,
    owner_page: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<PersistedPreparation, Error<ReadError>> {
    if owner_page.is_null() || owner_page as usize % RAW_STORE_PAGE_BYTES != 0 {
        return Err(Error::Source(ReadError::Body));
    }
    let parsed = PreparationRecord::parse(record).map_err(Error::Record)?;
    if parsed.as_bytes().len() != record.len() || parsed.binding().store_id() != expected_store {
        return Err(Error::Input);
    }
    let object_id = parsed.raw_object_id();
    let handles = assembler_initial_handles();
    let call = RefCell::new(|request| {
        let clock = handles[ASSEMBLER_CLOCK_SLOT as usize];
        let end = boot_invocation::deadline(clock, ASSEMBLER_RAW_REQUEST_WINDOW_TICKS, execute)
            .map_err(ReadError::Kernel)?;
        call_with_admission_wait(request, end, execute)
    });
    let reply = call.borrow_mut()(Request::DescribeSession {
        buffer_offset: 0,
        buffer,
    })
    .map_err(Error::Source)?;
    require_success(reply).map_err(Error::Source)?;
    let session = {
        let bytes =
            unsafe { core::slice::from_raw_parts(owner_page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
        RawStoreSessionObservation::from_le_bytes(bytes.try_into().unwrap())
            .filter(|session| reply.matches_session_observation(*session))
            .ok_or(Error::Source(ReadError::Body))?
    };
    if session.store_id() != expected_store
        || session.anchor_generation() == 0
        || session.anchor_generation() == u64::MAX
        || !assembler_preparation::valid_ref(expected_head, session.anchor_generation())
    {
        return Err(Error::Input);
    }
    let head = unsafe {
        read_ref(
            preparation::head_key(),
            buffer,
            owner_page,
            &mut *call.borrow_mut(),
        )
    }
    .map_err(Error::Source)?;
    if head != expected_head {
        return Err(Error::HeadChanged);
    }
    if let Some((id, sequence)) = head {
        if id == object_id {
            return Ok(PersistedPreparation {
                object_id,
                ref_sequence: sequence,
            });
        }
    }
    let put_op = next_operation(session.anchor_generation()).map_err(Error::Source)?;
    let commit_anchor = unsafe {
        put_object(
            put_op,
            object_id,
            record,
            buffer,
            owner_page,
            RAW_STORE_PAGE_BYTES,
            &mut *call.borrow_mut(),
        )
    }
    .map_err(Error::Source)?;
    let (expected_object_id, expected_ref_sequence) = expected_head.unwrap_or(([0; 32], 0));
    let reply = call.borrow_mut()(Request::CompareExchangeRef {
        operation_id: next_operation(commit_anchor).map_err(Error::Source)?,
        ref_key: words(preparation::head_key()),
        expected_object_id: words(expected_object_id),
        expected_ref_sequence,
        desired_object_id: words(object_id),
    })
    .map_err(Error::Source)?;
    require_success(reply).map_err(Error::Source)?;
    let [anchor, sequence] = reply.inline_words();
    if sequence != anchor || sequence == 0 || sequence == u64::MAX {
        return Err(Error::Source(ReadError::Body));
    }
    Ok(PersistedPreparation {
        object_id,
        ref_sequence: sequence,
    })
}

#[cfg(test)]
#[path = "assembler_raw_tests.rs"]
mod tests;
