//! Package's Native journal reader, using the original raw Endpoint and terminal custody path.
//! Initial handles and the MM-issued owner window are supplied by the eventual Package Entry;
//! this adapter does not create that contract, a domain binding, allocator or service Ready.

use crate::{
    boot_invocation,
    package_recovery::{Error, RecoveredJournal, MAX_HISTORY_RECORDS},
};
use core::cell::RefCell;
use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
use shared::kernel_abi::RawHandle;
use shared::raw_store::RAW_STORE_PAGE_BYTES;
use shared::raw_store_service::{
    RawStoreEndpointRequest as Request, RawStoreProviderStatus as Status, RawStoreRefObservation,
    RawStoreServiceReply, RawStoreSessionObservation, RAW_STORE_REF_OBSERVATION_BYTES,
    RAW_STORE_SESSION_OBSERVATION_BYTES,
};

pub use crate::boot_invocation::RawCallError as ReadError;

/// Read the authenticated session, Head, complete history and its original publication indices.
/// The returned session is the original observation, not a reservation or a fresh mutation ID.
///
/// # Safety
/// The Package Entry must validate these actual initial ProcessSelf/Clock/raw Endpoint handles,
/// current role/generation and exclusive Package domain binding before calling. owner_page must
/// be the exact live page-aligned, one-page Ordinary RW MM owner mapping for buffer, under the
/// sealed WriteTransferred/ReturnOnAnyTerminal contract. The sole caller owns it without aliases
/// or outstanding invocations, and performs no Package-domain writes during this recovery.
/// The calling stack is Ordinary so the public request descriptor can be snapshotted from it.
/// request_ticks comes from the sealed call policy, never a request payload. No Rust reference
/// to the owner page may span an invocation. On any error enter pre-Ready failure/D90 without
/// accessing or scrubbing the transferred window: terminal cleanup may not have proved return.
/// This verifies journal facts only; complete packages/current trust and Ready remain separate.
#[cfg(target_os = "scriptos")]
pub unsafe fn recover(
    history: &mut RecoveredJournal,
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
) -> Result<RawStoreSessionObservation, Error<ReadError>> {
    // SAFETY: Entry supplies the exact sealed handles, owner mapping and exclusive lifetime above.
    unsafe {
        recover_with(
            history,
            process_self,
            clock,
            raw_endpoint,
            buffer,
            owner_page,
            request_ticks,
            &mut runtime_native::trap::invoke,
        )
    }
}

unsafe fn recover_with(
    history: &mut RecoveredJournal,
    process_self: RawHandle,
    clock: RawHandle,
    raw_endpoint: RawHandle,
    buffer: RawHandle,
    owner_page: *const u8,
    request_ticks: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreSessionObservation, Error<ReadError>> {
    history.invalidate();
    if owner_page.is_null() || owner_page as usize % RAW_STORE_PAGE_BYTES != 0 || request_ticks == 0
    {
        return Err(Error::Source(ReadError::Body));
    }
    let call = RefCell::new(|request| {
        boot_invocation::raw_call(
            process_self,
            clock,
            raw_endpoint,
            request_ticks,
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
            shared::package_publication::journal_head_key(),
            buffer,
            owner_page,
            &mut *call.borrow_mut(),
        )
    };
    history.recover(
        session.store_id(),
        session.anchor_generation(),
        head,
        MAX_HISTORY_RECORDS as u64,
        |id, output| {
            if output.is_empty() || output.len() > RAW_STORE_PAGE_BYTES {
                return Err(ReadError::Body);
            }
            let reply = call.borrow_mut()(Request::ReadObjectRange {
                object_id: words(id),
                object_offset: 0,
                requested_bytes: output.len() as u64,
                buffer_offset: 0,
                buffer,
            })?;
            require_success(reply)?;
            let [total, copied] = reply.inline_words();
            if copied > output.len() as u64 {
                return Err(ReadError::Body);
            }
            // SAFETY: successful original terminal delivery restored this owner mapping. The
            // bounded copy ends before the next invocation; core checks exact total/copy/raw ID.
            let bytes = unsafe { core::slice::from_raw_parts(owner_page, copied as usize) };
            output[..bytes.len()].copy_from_slice(bytes);
            Ok((total, bytes.len()))
        },
        |key| {
            // SAFETY: the reader serializes all calls on the same exact returned owner window.
            unsafe { read_ref(key, buffer, owner_page, &mut *call.borrow_mut()) }
        },
    )?;
    Ok(session)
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
#[path = "package_raw_tests.rs"]
mod tests;
