//! Assembler's Native domain-4 raw client. Session and Head travel through the independent raw
//! slot and its one-page Ordinary owner window. Recover copies the named record into a
//! caller-owned destination; persist ObjectPuts that record and CAS-replaces Head. This does
//! not call Package/Identity or publish Ready.

use crate::{
    assembler_preparation::{self, RecoveredPreparation},
    boot_invocation,
};
use core::cell::RefCell;
use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
use shared::bootstrap_preparation::{self as preparation, PreparationRecord, MAX_BYTES};
use shared::kernel_abi::RawHandle;
use shared::raw_store::RAW_STORE_PAGE_BYTES;
use shared::raw_store_service::{
    RawStoreCommitDisposition, RawStoreEndpointRequest as Request,
    RawStoreProviderStatus as Status, RawStoreRefObservation, RawStoreServiceReply,
    RawStoreSessionObservation, RAW_STORE_REF_OBSERVATION_BYTES,
    RAW_STORE_SESSION_OBSERVATION_BYTES,
};
use shared::system_boot::*;

pub use crate::boot_invocation::RawCallError as ReadError;
pub use assembler_preparation::Error;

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
        boot_invocation::raw_call(
            handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
            handles[ASSEMBLER_CLOCK_SLOT as usize],
            handles[ASSEMBLER_RAW_CLIENT_SLOT as usize],
            ASSEMBLER_RAW_REQUEST_WINDOW_TICKS,
            request,
            execute,
        )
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
    let (total, copied) = read_object(
        object_id,
        selection.source_bytes(),
        buffer,
        owner_page,
        output,
        &mut call,
    )?;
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
        boot_invocation::raw_call(
            handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
            handles[ASSEMBLER_CLOCK_SLOT as usize],
            handles[ASSEMBLER_RAW_CLIENT_SLOT as usize],
            ASSEMBLER_RAW_REQUEST_WINDOW_TICKS,
            request,
            execute,
        )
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
        |id, output| {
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
        boot_invocation::raw_call(
            handles[ASSEMBLER_PROCESS_SELF_SLOT as usize],
            handles[ASSEMBLER_CLOCK_SLOT as usize],
            handles[ASSEMBLER_RAW_CLIENT_SLOT as usize],
            ASSEMBLER_RAW_REQUEST_WINDOW_TICKS,
            request,
            execute,
        )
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
    let put_op = next_operation(session.anchor_generation())?;
    let commit_anchor = put_object(
        put_op,
        object_id,
        record,
        buffer,
        owner_page,
        &mut *call.borrow_mut(),
    )?;
    let (expected_object_id, expected_ref_sequence) = expected_head.unwrap_or(([0; 32], 0));
    let reply = call.borrow_mut()(Request::CompareExchangeRef {
        operation_id: next_operation(commit_anchor)?,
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

fn put_object(
    operation_id: u64,
    object_id: [u8; 32],
    record: &[u8],
    buffer: RawHandle,
    owner_page: *mut u8,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, ReadError>,
) -> Result<u64, Error<ReadError>> {
    let total = record.len() as u64;
    let reply = call(Request::BeginObjectPut {
        operation_id,
        expected_object_id: words(object_id),
        total_bytes: total,
    })
    .map_err(Error::Source)?;
    require_success(reply).map_err(Error::Source)?;
    let [mut prefix, observed_total] = reply.inline_words();
    if observed_total != total || prefix > total {
        return Err(Error::Source(ReadError::Body));
    }
    while prefix < total {
        let chunk = core::cmp::min(RAW_STORE_PAGE_BYTES as u64, total - prefix) as usize;
        // SAFETY: the exclusive Ordinary owner mapping is live and no invocation is outstanding.
        unsafe {
            core::ptr::copy_nonoverlapping(
                record.as_ptr().wrapping_add(prefix as usize),
                owner_page,
                chunk,
            );
        }
        let reply = call(Request::WriteObjectChunk {
            operation_id,
            object_offset: prefix,
            chunk_bytes: chunk as u64,
            buffer_offset: 0,
            buffer,
        })
        .map_err(Error::Source)?;
        if let Err(error) = require_success(reply) {
            // Only a canonical provider rejection after successful terminal/close permits Abort.
            // A transport, custody or progress error has unknown effects: leave it to D90/recovery.
            abort_put(operation_id, call).map_err(Error::Source)?;
            return Err(Error::Source(error));
        }
        let [accepted, observed_total] = reply.inline_words();
        if observed_total != total || accepted != prefix + chunk as u64 {
            return Err(Error::Source(ReadError::Body));
        }
        prefix = accepted;
    }
    let reply = call(Request::CommitObjectPut { operation_id }).map_err(Error::Source)?;
    require_success(reply).map_err(Error::Source)?;
    let [anchor, disposition] = reply.inline_words();
    match RawStoreCommitDisposition::from_raw(disposition) {
        Some(RawStoreCommitDisposition::New | RawStoreCommitDisposition::Deduplicated)
            if anchor != 0 && anchor != u64::MAX =>
        {
            Ok(anchor)
        }
        _ => Err(Error::Source(ReadError::Body)),
    }
}

fn abort_put(
    operation_id: u64,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, ReadError>,
) -> Result<(), ReadError> {
    require_success(call(Request::AbortObjectPut { operation_id })?)
}

fn next_operation(anchor: u64) -> Result<u64, Error<ReadError>> {
    match anchor.checked_add(1) {
        Some(id) if id != u64::MAX => Ok(id),
        _ => Err(Error::Source(ReadError::Body)),
    }
}

unsafe fn read_ref(
    key: [u8; 32],
    buffer: RawHandle,
    owner_page: *const u8,
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, ReadError>,
) -> Result<Option<([u8; 32], u64)>, ReadError> {
    let reply = call(Request::ReadRef {
        ref_key: words(key),
        buffer_offset: 0,
        buffer,
    })?;
    if reply.status() == Status::NotFound {
        return Ok(None);
    }
    require_success(reply)?;
    // SAFETY: the caller guarantees the exact MM owner mapping; raw_call completed original
    // TakeResult and both closes before success. Failed/noncanonical replies never read the page.
    let bytes = unsafe { core::slice::from_raw_parts(owner_page, RAW_STORE_REF_OBSERVATION_BYTES) };
    let reference = RawStoreRefObservation::from_le_bytes(bytes.try_into().unwrap())
        .filter(|reference| reply.matches_ref_observation(*reference))
        .ok_or(ReadError::Body)?;
    Ok(Some((reference.object_id(), reference.ref_sequence())))
}

fn read_object(
    object_id: [u8; 32],
    maximum_bytes: u64,
    buffer: RawHandle,
    owner_page: *const u8,
    output: &mut [u8],
    call: &mut impl FnMut(Request) -> Result<RawStoreServiceReply, ReadError>,
) -> Result<(u64, usize), ReadError> {
    if output.is_empty() {
        return Err(ReadError::Body);
    }
    let mut offset = 0usize;
    let mut total = None;
    loop {
        let mut chunk = core::cmp::min(RAW_STORE_PAGE_BYTES, output.len() - offset);
        if let Some(total) = total {
            let remaining = (total as usize).saturating_sub(offset);
            chunk = core::cmp::min(chunk, remaining);
        }
        if chunk == 0 {
            return Ok((total.unwrap_or(offset as u64), offset));
        }
        let reply = call(Request::ReadObjectRange {
            object_id: words(object_id),
            object_offset: offset as u64,
            requested_bytes: chunk as u64,
            buffer_offset: 0,
            buffer,
        })?;
        require_success(reply)?;
        let [observed_total, copied] = reply.inline_words();
        if copied == 0 || copied > chunk as u64 {
            return Err(ReadError::Body);
        }
        match total {
            None => {
                if observed_total == 0 || observed_total > maximum_bytes {
                    return Ok((observed_total, 0));
                }
                total = Some(observed_total);
            }
            Some(known) if known != observed_total => return Err(ReadError::Body),
            Some(_) => {}
        }
        let copied = copied as usize;
        let known = total.unwrap();
        if (offset as u64)
            .checked_add(copied as u64)
            .is_none_or(|end| end > known)
        {
            return Err(ReadError::Body);
        }
        // SAFETY: successful original terminal delivery restored this owner mapping. The bounded
        // copy ends before the next invocation; recover checks exact total/copy/raw ID.
        let bytes = unsafe { core::slice::from_raw_parts(owner_page, copied) };
        output[offset..offset + copied].copy_from_slice(bytes);
        offset += copied;
        if offset as u64 == known || offset == output.len() {
            return Ok((known, offset));
        }
    }
}

fn require_success(reply: RawStoreServiceReply) -> Result<(), ReadError> {
    match reply.status() {
        Status::Success => Ok(()),
        status => Err(ReadError::Provider(status)),
    }
}

fn words(bytes: [u8; 32]) -> [u64; 4] {
    core::array::from_fn(|i| u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap()))
}

#[cfg(test)]
#[path = "assembler_raw_tests.rs"]
mod tests;
