//! Native Credential bootstrap clients. The exact secret/ordinary owner mappings are established
//! by Entry, the signed root plan and MM; a provider-local Describe cannot substitute for them.

use crate::{
    boot_invocation,
    credential_recovery::{RecoveredHistory, RecoveryError},
};
use core::cell::RefCell;
use runtime_native::trap::{
    ControlBufferSnapshot, InvocationStartResult, KernelCallError, KernelCallSuccess,
    RawStoreInvocation, TrapCall,
};
use shared::kernel_abi::{
    AbsoluteDeadline, BulkBufferProfileKey, InvocationResultEnvelope, KernelStatus, RawHandle,
    PROCESS_CONTROL_BUFFER_MAX_BYTES,
};
use shared::memory_service::{
    MmSystemMemoryProtocolError, MmSystemMemoryProviderStatus, MmSystemMemoryReply,
    MmSystemMemoryRequest, MmSystemMemoryRequestId,
};
use shared::raw_store_service::{
    RawStoreEndpointRequest as RawRequest, RawStoreProviderStatus, RawStoreRefObservation,
    RawStoreServiceProtocolError, RawStoreServiceReply, RawStoreSessionObservation,
    RAW_STORE_REF_OBSERVATION_BYTES, RAW_STORE_SESSION_OBSERVATION_BYTES,
};
use shared::{credential_enrollment as journal, identity_service as identity, system_boot::*};
use zeroize::Zeroize;

const PAGE_BYTES: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    Kernel(KernelCallError),
    RawProtocol(RawStoreServiceProtocolError),
    RawProvider(RawStoreProviderStatus),
    IdentityProtocol(identity::Error),
    IdentityProvider(identity::Status),
    Body,
}

fn deadline(
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<AbsoluteDeadline, KernelCallError> {
    boot_invocation::deadline(
        credential_initial_handles()[CREDENTIAL_CLOCK_SLOT as usize],
        CREDENTIAL_CALL_DEADLINE_TICKS,
        execute,
    )
}

#[cfg(target_os = "scriptos")]
pub fn acquire_windows(raw_gva: u64, identity_gva: u64) -> Result<[RawHandle; 2], KernelCallError> {
    acquire_with(raw_gva, identity_gva, &mut |call| {
        // SAFETY: the bounded helper owns its stack descriptors and the Entry-bound
        // raw/identity windows throughout each synchronous call.
        unsafe { runtime_native::trap::invoke(call) }
    })
}

fn acquire_with(
    raw_gva: u64,
    identity_gva: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<[RawHandle; 2], KernelCallError> {
    if !separate_pages(raw_gva, identity_gva) {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    let raw = acquire_one(1, CREDENTIAL_RAW_READ_PROFILE_KEY, raw_gva, execute)?;
    let identity = acquire_one(2, CREDENTIAL_IDENTITY_PROFILE_KEY, identity_gva, execute)?;
    if raw == identity {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    Ok([raw, identity])
}

fn acquire_one(
    id: u64,
    key: BulkBufferProfileKey,
    expected_gva: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawHandle, KernelCallError> {
    let end = deadline(execute)?;
    let request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
        request: MmSystemMemoryRequestId::new(id).ok_or(KernelCallError::NonCanonicalSuccess)?,
        profile_key: key,
    };
    for attempt in 0..C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS {
        let start = TrapCall::mm_system_memory_invoke_start(
            credential_initial_handles()[CREDENTIAL_MEMORY_CLIENT_SLOT as usize],
            request,
            RawHandle::INVALID,
            end,
        )
        .map_err(KernelCallError::Kernel)
        .and_then(&mut *execute)
        .and_then(InvocationStartResult::from_call_success)
        .map(|r| r.invocation());
        let envelope = finish(start, Ok(()), end, execute)?;
        let reply =
            MmSystemMemoryReply::decode(request.operation(), envelope).map_err(|e| match e {
                MmSystemMemoryProtocolError::Transport(status)
                | MmSystemMemoryProtocolError::Delivery(status) => KernelCallError::Kernel(status),
                _ => KernelCallError::NonCanonicalSuccess,
            })?;
        match reply {
            MmSystemMemoryReply::BulkBufferWindow {
                buffer,
                gva,
                length,
            } if gva == expected_gva && length == PAGE_BYTES as u64 => return Ok(buffer),
            MmSystemMemoryReply::Failed(MmSystemMemoryProviderStatus::Pending)
                if attempt + 1 < C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS =>
            {
                execute(TrapCall::yield_now()).and_then(KernelCallSuccess::expect_empty)?;
            }
            MmSystemMemoryReply::Failed(status) => {
                return Err(KernelCallError::Kernel(match status {
                    MmSystemMemoryProviderStatus::NotAuthorized => KernelStatus::OperationDenied,
                    MmSystemMemoryProviderStatus::Pending
                    | MmSystemMemoryProviderStatus::CapacityExceeded => {
                        KernelStatus::ResourceExhausted
                    }
                    _ => KernelStatus::WrongState,
                }))
            }
            _ => return Err(KernelCallError::NonCanonicalSuccess),
        }
    }
    Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

/// # Safety
/// Entry, ProcessSelf role and all five initial handles must match the Credential contract.
/// history, its backing allocation and the calling stack are SystemSecret. raw_page is the exact
/// one-page RW SystemSecret MM owner mapping for raw_buffer; identity_page is the distinct Ordinary
/// owner mapping for identity_buffer. Both are exclusive WriteTransferred, ReturnOnAnyTerminal
/// windows of the sole thread, with no aliases or outstanding calls. No page reference may cross
/// an invocation. On any error caller must enter pre-Ready failure/D90 without touching either
/// transferred window. The Ordinary Identity page also stages public snapshot descriptors before
/// any Endpoint Start; it is erased once Snapshot returns and before transfer. This function clears
/// only locally owned history, control metadata and proven returned response pages.
#[cfg(target_os = "scriptos")]
pub unsafe fn recover(
    history: &mut RecoveredHistory,
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    identity_buffer: RawHandle,
    identity_page: *mut u8,
) -> Result<journal::HistorySummary, RecoveryError<ReadError>> {
    // SAFETY: Entry provides the exact classified windows and exclusive lifetime described above.
    unsafe {
        recover_with(
            history,
            raw_buffer,
            raw_page,
            identity_buffer,
            identity_page,
            &mut |call| {
                // SAFETY: the bounded helper owns its stack descriptors and the Entry-bound
                // raw/identity windows throughout each synchronous call.
                runtime_native::trap::invoke(call)
            },
        )
    }
}

unsafe fn recover_with(
    history: &mut RecoveredHistory,
    raw_buffer: RawHandle,
    raw_page: *mut u8,
    identity_buffer: RawHandle,
    identity_page: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<journal::HistorySummary, RecoveryError<ReadError>> {
    history.invalidate();
    if !separate_pages(raw_page as u64, identity_page as u64) || raw_buffer == identity_buffer {
        return Err(RecoveryError::Source(ReadError::Body));
    }
    let reply = unsafe {
        call_raw(
            RawRequest::DescribeSession {
                buffer_offset: 0,
                buffer: raw_buffer,
            },
            identity_page,
            execute,
        )
    }
    .map_err(RecoveryError::Source)?;
    // SAFETY: call_raw completed TakeResult and both closes; only now is owner custody proven.
    let store = unsafe {
        consume_page(raw_page, |page| {
            require_success(reply)?;
            let session = RawStoreSessionObservation::from_le_bytes(
                page[..RAW_STORE_SESSION_OBSERVATION_BYTES]
                    .try_into()
                    .unwrap(),
            )
            .ok_or(ReadError::Body)?;
            if !reply.matches_session_observation(session) {
                return Err(ReadError::Body);
            }
            Ok(session.store_id())
        })
    }
    .map_err(RecoveryError::Source)?;
    let reply = unsafe {
        call_raw(
            RawRequest::ReadRef {
                ref_key: words(journal::head_ref_key()),
                buffer_offset: 0,
                buffer: raw_buffer,
            },
            identity_page,
            execute,
        )
    }
    .map_err(RecoveryError::Source)?;
    // SAFETY: the original terminal rule returned this same exclusive window before decoding.
    let head = unsafe {
        consume_page(raw_page, |page| match reply.status() {
            RawStoreProviderStatus::NotFound => Ok(None),
            RawStoreProviderStatus::Success => {
                let head = RawStoreRefObservation::from_le_bytes(
                    page[..RAW_STORE_REF_OBSERVATION_BYTES].try_into().unwrap(),
                )
                .ok_or(ReadError::Body)?;
                if !reply.matches_ref_observation(head) {
                    return Err(ReadError::Body);
                }
                Ok(Some(head.object_id()))
            }
            status => Err(ReadError::RawProvider(status)),
        })
    }
    .map_err(RecoveryError::Source)?;
    // The core calls its two source callbacks sequentially. A checked local borrow shares the
    // executor without raw aliasing; no callback retains it or invokes the other callback.
    let execute = RefCell::new(execute);
    history.recover(
        store,
        Ok(head),
        CREDENTIAL_MAX_HISTORY_RECORDS,
        identity_buffer,
        |id, output| {
            let mut executor = execute
                .try_borrow_mut()
                .map_err(|_| ReadError::Kernel(KernelCallError::NonCanonicalSuccess))?;
            let reply = unsafe {
                call_raw(
                    RawRequest::ReadObjectRange {
                        object_id: words(id),
                        object_offset: 0,
                        requested_bytes: output.len() as u64,
                        buffer_offset: 0,
                        buffer: raw_buffer,
                    },
                    identity_page,
                    &mut **executor,
                )
            }?;
            // SAFETY: successful call completion/close returned the raw owner page. No trap
            // occurs in the bounded hash/copy, and both success and parse failure erase it.
            unsafe {
                consume_page(raw_page, |page| {
                    require_success(reply)?;
                    let [total, copied] = reply.inline_words();
                    if total == 0
                        || total != copied
                        || total > output.len() as u64
                        || total > PAGE_BYTES as u64
                    {
                        return Err(ReadError::Body);
                    }
                    let bytes = &page[..total as usize];
                    let mut hash = blake3::Hasher::new();
                    hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
                    hash.update(bytes);
                    if *hash.finalize().as_bytes() != id {
                        return Err(ReadError::Body);
                    }
                    output[..bytes.len()].copy_from_slice(bytes);
                    Ok(bytes.len())
                })
            }
        },
        |request, output| {
            let mut executor = execute
                .try_borrow_mut()
                .map_err(|_| ReadError::Kernel(KernelCallError::NonCanonicalSuccess))?;
            let reply = unsafe { call_identity(request, identity_page, &mut **executor) }?;
            // SAFETY: original Identity ReturnOnAnyTerminal and both closes restored this distinct
            // Ordinary window. Only its actual bounded prefix is copied into classified history.
            unsafe {
                consume_page(identity_page, |page| {
                    if reply.status() != identity::Status::Success {
                        return Err(ReadError::IdentityProvider(reply.status()));
                    }
                    let length = reply.inline_words()[0] as usize;
                    if length > output.len() || length > PAGE_BYTES {
                        return Err(ReadError::Body);
                    }
                    output[..length].copy_from_slice(&page[..length]);
                    Ok(length)
                })
            }
        },
    )
}

fn separate_pages(first: u64, second: u64) -> bool {
    first != 0
        && second != 0
        && first != second
        && first % PAGE_BYTES as u64 == 0
        && second % PAGE_BYTES as u64 == 0
}

unsafe fn consume_page<T>(page: *mut u8, consume: impl FnOnce(&[u8]) -> T) -> T {
    // SAFETY: caller proves exact returned exclusive one-page custody. The callback performs no
    // trap and cannot return a reference to these bytes; zeroize runs before any result escapes.
    let page = unsafe { core::slice::from_raw_parts_mut(page, PAGE_BYTES) };
    let result = consume(page);
    page.zeroize();
    result
}

fn words(bytes: [u8; 32]) -> [u64; 4] {
    core::array::from_fn(|i| u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap()))
}
fn require_success(reply: RawStoreServiceReply) -> Result<(), ReadError> {
    if reply.status() == RawStoreProviderStatus::Success {
        Ok(())
    } else {
        Err(ReadError::RawProvider(reply.status()))
    }
}

unsafe fn snapshot(
    bytes: &[u8],
    control_page: *mut u8,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<ControlBufferSnapshot, KernelCallError> {
    if bytes.is_empty() || bytes.len() > PROCESS_CONTROL_BUFFER_MAX_BYTES as usize {
        return Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor));
    }
    // SAFETY: the exact Ordinary Identity page is caller-owned with no invocation outstanding.
    // Only encoded public control metadata enters it; no verifier/history bytes are copied here.
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), control_page, bytes.len()) };
    let result = TrapCall::snapshot_control_buffer(
        credential_initial_handles()[CREDENTIAL_PROCESS_SELF_SLOT as usize],
        control_page as u64,
        bytes.len() as u64,
        end,
    )
    .map_err(KernelCallError::Kernel)
    .and_then(execute)
    .and_then(|result| ControlBufferSnapshot::from_call_success(result, bytes.len() as u64));
    // Snapshot copies into a separate immutable object and never transfers the source window.
    // Thus both success and failure leave this page locally owned. Erase before Endpoint Start.
    unsafe { core::slice::from_raw_parts_mut(control_page, PAGE_BYTES) }.zeroize();
    result
}
fn close_snapshot(
    snapshot: ControlBufferSnapshot,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    TrapCall::close_control_buffer(snapshot.handle())
        .map_err(KernelCallError::Kernel)
        .and_then(execute)
        .and_then(KernelCallSuccess::expect_empty)
}

unsafe fn call_raw(
    request: RawRequest,
    control_page: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, ReadError> {
    let end = deadline(execute).map_err(ReadError::Kernel)?;
    let descriptor = request
        .encode_buffer_descriptor(end)
        .ok_or(ReadError::Body)?;
    let snapshot = unsafe { snapshot(descriptor.as_bytes(), control_page, end, execute) }
        .map_err(ReadError::Kernel)?;
    let start = TrapCall::raw_store_service_invoke_start(
        credential_initial_handles()[CREDENTIAL_RAW_CLIENT_SLOT as usize],
        request,
        snapshot.handle(),
        end,
    )
    .map_err(KernelCallError::Kernel)
    .and_then(&mut *execute)
    .and_then(|result| RawStoreInvocation::from_call_success(request, result));
    let closed = close_snapshot(snapshot, execute);
    let result = finish(
        start.as_ref().map(|i| i.invocation()).map_err(|e| *e),
        closed,
        end,
        execute,
    )
    .map_err(ReadError::Kernel)?;
    start
        .map_err(ReadError::Kernel)?
        .decode_result(result)
        .map_err(ReadError::RawProtocol)
}

unsafe fn call_identity(
    request: identity::Request,
    control_page: *mut u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<identity::Reply, ReadError> {
    let end = deadline(execute).map_err(ReadError::Kernel)?;
    let mut descriptor = [0; identity::MAX_DESCRIPTOR_BYTES];
    let length = request
        .encode_descriptor(end, &mut descriptor)
        .map_err(ReadError::IdentityProtocol)?;
    let snapshot = unsafe { snapshot(&descriptor[..length], control_page, end, execute) }
        .map_err(ReadError::Kernel)?;
    let start = TrapCall::endpoint_invoke_start(
        credential_initial_handles()[CREDENTIAL_IDENTITY_CLIENT_SLOT as usize],
        request.operation(),
        0,
        [0; 2],
        snapshot.handle(),
        1,
        end,
    )
    .map_err(KernelCallError::Kernel)
    .and_then(&mut *execute)
    .and_then(InvocationStartResult::from_call_success)
    .map(|r| r.invocation());
    let closed = close_snapshot(snapshot, execute);
    let envelope = finish(start, closed, end, execute).map_err(ReadError::Kernel)?;
    identity::Reply::decode(request, envelope).map_err(ReadError::IdentityProtocol)
}

fn finish(
    start: Result<RawHandle, KernelCallError>,
    snapshot_close: Result<(), KernelCallError>,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<InvocationResultEnvelope, KernelCallError> {
    let invocation = match (start, snapshot_close) {
        (Ok(invocation), _) => invocation,
        (Err(error), Ok(())) => return Err(error),
        (Err(_), Err(_)) => return Err(KernelCallError::NonCanonicalSuccess),
    };
    let result = boot_invocation::take_terminal(
        invocation,
        end,
        credential_initial_handles()[CREDENTIAL_CLOCK_SLOT as usize],
        CREDENTIAL_CALL_DEADLINE_TICKS,
        execute,
    );
    let close = TrapCall::close_invocation(invocation)
        .map_err(KernelCallError::Kernel)
        .and_then(execute)
        .and_then(KernelCallSuccess::expect_empty);
    if snapshot_close.is_err() || close.is_err() {
        return Err(KernelCallError::NonCanonicalSuccess);
    }
    result
}

#[cfg(test)]
#[path = "credential_runtime_tests.rs"]
mod tests;
