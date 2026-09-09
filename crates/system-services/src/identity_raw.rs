//! Identity's Native raw reader. The Entry adapter supplies the exact MM-issued owner window;
//! no provider-local DescribeLocalWindow observation can establish that owner binding.

#[cfg(test)]
#[path = "identity_raw_tests.rs"]
mod tests;

use crate::identity_recovery::{RecoveredHistory, RecoveryError};
use runtime_native::trap::{
    BootMonotonicInstant, ControlBufferSnapshot, InvocationTakeResultDelivery, IpcWaitResult,
    KernelCallError, KernelCallSuccess, RawStoreInvocation, TrapCall,
};
use shared::kernel_abi::{
    AbsoluteDeadline, InvocationResultEnvelope, KernelStatus, RawHandle,
    INVOCATION_RESULT_ENVELOPE_MAX_BYTES,
};
use shared::raw_store::RAW_STORE_PAGE_BYTES;
use shared::raw_store_service::{
    RawStoreEndpointRequest as Request, RawStoreProviderStatus as Status, RawStoreRefObservation,
    RawStoreServiceProtocolError, RawStoreServiceReply, RawStoreSessionObservation,
    RAW_STORE_REF_OBSERVATION_BYTES, RAW_STORE_SESSION_OBSERVATION_BYTES,
};
use shared::{identity_creation, system_boot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    Kernel(KernelCallError),
    Protocol(RawStoreServiceProtocolError),
    Provider(Status),
    Body,
}

/// Recover only from Identity's sealed raw Endpoint and its domain's claimed objects.
///
/// # Safety
/// Entry and the five initial handles must already be validated against the Identity contract.
/// `owner_page` must name the exact live, page-aligned, one-page MM-issued Ordinary
/// WriteTransferred RW window belonging to `buffer`, with the sealed ReturnOnAnyTerminal rule.
/// The sole root thread must own this window exclusively; neither aliases nor another operation
/// may access/reuse it during recovery. No Rust reference to the page may span a raw invocation.
/// Any error is a pre-Ready failure: the caller must enter the existing boot failure/D90 path,
/// without reading, scrubbing or reborrowing this page. In particular, a custody failure does
/// not establish that the owner mapping has returned. This function does not publish Ready.
#[cfg(target_os = "scriptos")]
pub unsafe fn recover(
    history: &mut RecoveredHistory,
    buffer: RawHandle,
    owner_page: *const u8,
) -> Result<identity_creation::HistorySummary, RecoveryError<ReadError>> {
    // SAFETY: the Entry caller supplies the exact MM binding and exclusive lifetime above.
    unsafe {
        recover_with(
            history,
            buffer,
            owner_page,
            &mut runtime_native::trap::invoke,
        )
    }
}

unsafe fn recover_with(
    history: &mut RecoveredHistory,
    buffer: RawHandle,
    owner_page: *const u8,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<identity_creation::HistorySummary, RecoveryError<ReadError>> {
    // Session failure must invalidate an older successful recovery too.
    history.invalidate();
    if owner_page.is_null() || owner_page as usize % RAW_STORE_PAGE_BYTES != 0 {
        return Err(RecoveryError::Source(ReadError::Body));
    }
    let session = call_raw(
        Request::DescribeSession {
            buffer_offset: 0,
            buffer,
        },
        execute,
    )
    .map_err(RecoveryError::Source)?;
    require_success(session).map_err(RecoveryError::Source)?;
    // SAFETY: successful TakeResult and the sealed ReturnOnAnyTerminal rule returned the
    // exact owner mapping; call_raw also completed both closes. Consume before the next borrow.
    let bytes =
        unsafe { core::slice::from_raw_parts(owner_page, RAW_STORE_SESSION_OBSERVATION_BYTES) };
    let store = session_store(session, bytes).map_err(RecoveryError::Source)?;
    let reply = call_raw(
        Request::ReadRef {
            ref_key: words(identity_creation::head_ref_key()),
            buffer_offset: 0,
            buffer,
        },
        execute,
    )
    .map_err(RecoveryError::Source)?;
    let head = match reply.status() {
        Status::NotFound => None,
        Status::Success => {
            // SAFETY: same terminal owner-return proof as the session read above.
            let bytes =
                unsafe { core::slice::from_raw_parts(owner_page, RAW_STORE_REF_OBSERVATION_BYTES) };
            Some(ref_head(reply, bytes).map_err(RecoveryError::Source)?)
        }
        status => return Err(RecoveryError::Source(ReadError::Provider(status))),
    };
    history.recover(
        store,
        Ok(head),
        system_boot::IDENTITY_MAX_HISTORY_RECORDS,
        |id, output| {
            let reply = call_raw(
                Request::ReadObjectRange {
                    object_id: words(id),
                    object_offset: 0,
                    requested_bytes: output.len() as u64,
                    buffer_offset: 0,
                    buffer,
                },
                execute,
            )?;
            require_success(reply)?;
            let length = complete_length(reply, output.len())?;
            // SAFETY: call_raw returned the original terminal delivery and completed custody
            // cleanup. The validated complete object fits this MM-issued page and output.
            let bytes = unsafe { core::slice::from_raw_parts(owner_page, length) };
            copy_object(id, bytes, output)
        },
    )
}

fn words(bytes: [u8; 32]) -> [u64; 4] {
    core::array::from_fn(|i| u64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap()))
}

fn require_success(reply: RawStoreServiceReply) -> Result<(), ReadError> {
    match reply.status() {
        Status::Success => Ok(()),
        status => Err(ReadError::Provider(status)),
    }
}

fn session_store(reply: RawStoreServiceReply, bytes: &[u8]) -> Result<[u8; 32], ReadError> {
    let session =
        RawStoreSessionObservation::from_le_bytes(bytes.try_into().map_err(|_| ReadError::Body)?)
            .ok_or(ReadError::Body)?;
    if !reply.matches_session_observation(session) {
        return Err(ReadError::Body);
    }
    Ok(session.store_id())
}

fn ref_head(reply: RawStoreServiceReply, bytes: &[u8]) -> Result<[u8; 32], ReadError> {
    let head =
        RawStoreRefObservation::from_le_bytes(bytes.try_into().map_err(|_| ReadError::Body)?)
            .ok_or(ReadError::Body)?;
    if !reply.matches_ref_observation(head) {
        return Err(ReadError::Body);
    }
    Ok(head.object_id())
}

fn complete_length(reply: RawStoreServiceReply, capacity: usize) -> Result<usize, ReadError> {
    let [total, copied] = reply.inline_words();
    if total == 0
        || copied != total
        || total > capacity as u64
        || total > RAW_STORE_PAGE_BYTES as u64
    {
        return Err(ReadError::Body);
    }
    Ok(total as usize)
}

fn copy_object(id: [u8; 32], bytes: &[u8], output: &mut [u8]) -> Result<usize, ReadError> {
    let mut hash = blake3::Hasher::new();
    hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(bytes);
    if *hash.finalize().as_bytes() != id || bytes.len() > output.len() {
        return Err(ReadError::Body);
    }
    output[..bytes.len()].copy_from_slice(bytes);
    Ok(bytes.len())
}

pub(crate) fn deadline(
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<AbsoluteDeadline, KernelCallError> {
    let clock = system_boot::identity_initial_handles()[system_boot::IDENTITY_CLOCK_SLOT as usize];
    let now = execute(TrapCall::clock_now(clock).map_err(KernelCallError::Kernel)?)
        .and_then(BootMonotonicInstant::from_call_success)?;
    now.checked_add_ticks(system_boot::IDENTITY_RAW_REQUEST_WINDOW_TICKS)
        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

fn call_raw(
    request: Request,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, ReadError> {
    let end = deadline(execute).map_err(ReadError::Kernel)?;
    let descriptor = request
        .encode_buffer_descriptor(end)
        .ok_or(ReadError::Body)?;
    let handles = system_boot::identity_initial_handles();
    let snapshot_call = TrapCall::snapshot_control_buffer(
        handles[system_boot::IDENTITY_PROCESS_SELF_SLOT as usize],
        descriptor.as_bytes().as_ptr() as u64,
        descriptor.len() as u64,
        end,
    )
    .map_err(|status| ReadError::Kernel(KernelCallError::Kernel(status)))?;
    // Snapshot copies these original, live descriptor bytes synchronously before they expire.
    let snapshot = execute(snapshot_call)
        .and_then(|result| {
            ControlBufferSnapshot::from_call_success(result, descriptor.len() as u64)
        })
        .map_err(ReadError::Kernel)?;
    let start = TrapCall::raw_store_service_invoke_start(
        handles[system_boot::IDENTITY_RAW_CLIENT_SLOT as usize],
        request,
        snapshot.handle(),
        end,
    )
    .map_err(KernelCallError::Kernel)
    .and_then(&mut *execute)
    .and_then(|result| RawStoreInvocation::from_call_success(request, result));
    let snapshot_close = TrapCall::close_control_buffer(snapshot.handle())
        .map_err(KernelCallError::Kernel)
        .and_then(&mut *execute)
        .and_then(KernelCallSuccess::expect_empty);
    let invocation = match (start, snapshot_close) {
        (Ok(invocation), _) => invocation,
        (Err(error), Ok(())) => return Err(ReadError::Kernel(error)),
        (Err(_), Err(_)) => return Err(ReadError::Kernel(KernelCallError::NonCanonicalSuccess)),
    };
    // Even descriptor-close failure after Start must reap this invocation before failing.
    let result = take_terminal(invocation.invocation(), end, execute);
    let close = invocation
        .close()
        .map_err(KernelCallError::Kernel)
        .and_then(&mut *execute)
        .and_then(KernelCallSuccess::expect_empty);
    if snapshot_close.is_err() || close.is_err() {
        return Err(ReadError::Kernel(KernelCallError::NonCanonicalSuccess));
    }
    invocation
        .decode_result(result.map_err(ReadError::Kernel)?)
        .map_err(ReadError::Protocol)
}

pub(crate) fn take_terminal(
    invocation: RawHandle,
    end: AbsoluteDeadline,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<InvocationResultEnvelope, KernelCallError> {
    let wait = |end, execute: &mut _| {
        TrapCall::wait_invocation_terminal(invocation, 0, end)
            .map_err(KernelCallError::Kernel)
            .and_then(execute)
            .and_then(IpcWaitResult::from_invocation_call_success)
    };
    let timeout = match wait(end, &mut *execute) {
        Ok(_) => None,
        Err(KernelCallError::Kernel(
            status @ (KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch),
        )) => {
            let cancel = TrapCall::invocation_cancel(invocation)
                .map_err(KernelCallError::Kernel)
                .and_then(&mut *execute)
                .and_then(KernelCallSuccess::expect_empty);
            match cancel {
                Ok(())
                | Err(KernelCallError::Kernel(
                    KernelStatus::AlreadyCompleted | KernelStatus::Cancelled,
                )) => {}
                Err(_) => return Err(KernelCallError::NonCanonicalSuccess),
            }
            // One new deadline only for reaping this same cancelled invocation; never retry
            // the provider operation or accept its late success as recovery evidence.
            let grace = deadline(execute).map_err(|_| KernelCallError::NonCanonicalSuccess)?;
            wait(grace, &mut *execute).map_err(|_| KernelCallError::NonCanonicalSuccess)?;
            Some(status)
        }
        Err(_) => return Err(KernelCallError::NonCanonicalSuccess),
    };
    let mut bytes = [0; INVOCATION_RESULT_ENVELOPE_MAX_BYTES];
    let delivery =
        TrapCall::invocation_take_result(invocation, bytes.as_mut_ptr() as u64, bytes.len() as u64)
            .map_err(KernelCallError::Kernel)
            .and_then(&mut *execute)
            .and_then(InvocationTakeResultDelivery::from_call_success)
            .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    let envelope = InvocationResultEnvelope::decode(&bytes[..delivery.envelope_bytes()])
        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    match timeout {
        Some(status) => Err(KernelCallError::Kernel(status)),
        None => Ok(envelope),
    }
}
