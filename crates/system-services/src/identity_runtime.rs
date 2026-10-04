//! Native initialization and provider boundary for the read-only Identity root.

#[cfg(test)]
#[path = "identity_runtime_tests.rs"]
mod tests;

use crate::identity_raw::{deadline, take_terminal};
use crate::identity_recovery::{CallerPolicy, Error, RecoveredHistory};
use runtime_native::trap::{
    BufferLocalWindowObservation, EndpointReceiveDelivery, InvocationStartResult, KernelCallError,
    KernelCallSuccess, TrapCall,
};
use shared::identity_service::{self as service, Status};
use shared::kernel_abi::{
    KernelStatus, RawHandle, ReceivedInvocationEnvelope, BUFFER_RIGHT_READ, BUFFER_RIGHT_WRITE,
    RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES,
};
use shared::memory_service::{
    MmSystemMemoryProtocolError, MmSystemMemoryProviderStatus, MmSystemMemoryReply,
    MmSystemMemoryRequest, MmSystemMemoryRequestId,
};
use shared::system_boot::*;

#[cfg(target_os = "scriptos")]
pub fn acquire_raw_window(expected_gva: u64) -> Result<RawHandle, KernelCallError> {
    acquire_with(expected_gva, &mut |call| {
        // SAFETY: the scoped helper owns its stack descriptors and receive storage; the raw
        // window has its Entry-bound owner.
        unsafe { runtime_native::trap::invoke(call) }
    })
}

fn acquire_with(
    expected_gva: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawHandle, KernelCallError> {
    let end = deadline(execute)?;
    let request = MmSystemMemoryRequest::AcquireBulkBufferWindow {
        request: MmSystemMemoryRequestId::new(1).unwrap(),
        profile_key: IDENTITY_RAW_READ_PROFILE_KEY,
    };
    let endpoint = identity_initial_handles()[IDENTITY_MEMORY_CLIENT_SLOT as usize];
    for attempt in 0..C3_BOOTSTRAP_MAX_REQUEST_ATTEMPTS {
        let start =
            TrapCall::mm_system_memory_invoke_start(endpoint, request, RawHandle::INVALID, end)
                .map_err(KernelCallError::Kernel)?;
        let invocation = execute(start)
            .and_then(InvocationStartResult::from_call_success)?
            .invocation();
        let result = take_terminal(invocation, end, execute);
        let close = TrapCall::close_invocation(invocation)
            .map_err(KernelCallError::Kernel)
            .and_then(&mut *execute)
            .and_then(KernelCallSuccess::expect_empty);
        if close.is_err() {
            return Err(KernelCallError::NonCanonicalSuccess);
        }
        // Never retry timeout/unknown publication. Only MM's explicit Pending result permits
        // another attempt, with the same request ID, profile, and original business deadline.
        let reply =
            MmSystemMemoryReply::decode(request.operation(), result?).map_err(
                |error| match error {
                    MmSystemMemoryProtocolError::Transport(status)
                    | MmSystemMemoryProtocolError::Delivery(status) => {
                        KernelCallError::Kernel(status)
                    }
                    _ => KernelCallError::NonCanonicalSuccess,
                },
            )?;
        match reply {
            MmSystemMemoryReply::BulkBufferWindow {
                buffer,
                gva,
                length,
            } if expected_gva != 0
                && gva == expected_gva
                && length == u64::from(IDENTITY_RAW_READ_PAGE_COUNT) * 4096 =>
            {
                return Ok(buffer)
            }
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

/// Receive through Identity's sealed provider. The caller has completed recovery and Ready.
#[cfg(target_os = "scriptos")]
pub fn receive_and_serve(
    policy: CallerPolicy,
    history: &RecoveredHistory,
) -> Result<(), KernelCallError> {
    receive_with(policy, history, &mut |call| {
        // SAFETY: the scoped helper owns its stack descriptors and receive storage; the raw
        // window has its Entry-bound owner.
        unsafe { runtime_native::trap::invoke(call) }
    })
}

fn receive_with(
    policy: CallerPolicy,
    history: &RecoveredHistory,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    let end = deadline(execute)?;
    let mut bytes = [0; RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES];
    let receive = TrapCall::endpoint_receive(
        identity_initial_handles()[IDENTITY_PROVIDER_SLOT as usize],
        bytes.as_mut_ptr() as u64,
        bytes.len() as u64,
        end,
    )
    .map_err(KernelCallError::Kernel)?;
    let delivery = match execute(receive).and_then(EndpointReceiveDelivery::from_call_success) {
        Ok(delivery) => delivery,
        Err(KernelCallError::Kernel(
            KernelStatus::WouldBlock
            | KernelStatus::DeadlineExceeded
            | KernelStatus::ClockEpochMismatch,
        )) => return Ok(()),
        Err(error) => return Err(error),
    };
    let reply = delivery
        .reply()
        .ok_or(KernelCallError::NonCanonicalSuccess)?;
    let envelope = ReceivedInvocationEnvelope::decode(&bytes[..delivery.envelope_bytes()])
        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    // Caller authorization precedes history lookup and any Buffer operation or dereference.
    let request = match policy.authorize(envelope) {
        Ok(request) => request,
        Err(Error::NotAuthorized) => return commit(reply, Status::NotAuthorized, [0, 0], execute),
        Err(Error::Protocol(_)) => return commit(reply, Status::InvalidRequest, [0, 0], execute),
        Err(_) => return Err(KernelCallError::NonCanonicalSuccess),
    };
    let mut output = [0; service::MAX_OBSERVATION_BYTES];
    let result = history
        .reply(policy, envelope, &mut output)
        .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
    if result.status() == Status::Success {
        let describe = TrapCall::buffer_describe_local_window(request.buffer, envelope.deadline)
            .map_err(KernelCallError::Kernel)?;
        let window =
            match execute(describe).and_then(BufferLocalWindowObservation::from_call_success) {
                Ok(window) => window.get(),
                Err(KernelCallError::Kernel(KernelStatus::OperationDenied)) => {
                    return commit(reply, Status::NotAuthorized, [0, 0], execute)
                }
                Err(KernelCallError::Kernel(
                    KernelStatus::StaleHandle
                    | KernelStatus::DeadlineExceeded
                    | KernelStatus::Cancelled
                    | KernelStatus::StalePermit
                    | KernelStatus::AlreadyCompleted
                    | KernelStatus::ClockEpochMismatch
                    | KernelStatus::WrongState,
                )) => return commit(reply, Status::InvalidRequest, [0, 0], execute),
                Err(error) => return Err(error),
            };
        if window.access() != BUFFER_RIGHT_READ | BUFFER_RIGHT_WRITE
            || request
                .buffer_offset
                .checked_add(request.window_bytes())
                .is_none_or(|end| end > window.length())
        {
            return commit(reply, Status::InvalidRequest, [0, 0], execute);
        }
        // The original live provider-local Describe is the final trap before this bounded copy.
        // No reference or pointer to the non-retained mapping survives ReplyCommit.
        let length = result.inline_words()[0] as usize;
        // SAFETY: the sealed bulk policy and successful Describe establish the live writable
        // mapping; canonical result length fits the request window checked above. Parsing/history
        // work happened in local storage before Describe. The sole thread performs no intervening
        // trap, and both checked window endpoints are representable.
        unsafe {
            core::ptr::copy_nonoverlapping(
                output.as_ptr(),
                (window.gva() + request.buffer_offset) as *mut u8,
                length,
            );
        }
    }
    commit(reply, result.status(), result.inline_words(), execute)
}

fn commit(
    reply: RawHandle,
    status: Status,
    words: [u64; 2],
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    let call = TrapCall::reply_commit(reply, status as u32, words, RawHandle::INVALID, 0)
        .map_err(KernelCallError::Kernel)?;
    match execute(call).and_then(KernelCallSuccess::expect_empty) {
        Ok(())
        | Err(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
            | KernelStatus::Cancelled
            | KernelStatus::StaleHandle
            | KernelStatus::AlreadyCompleted,
        )) => Ok(()),
        Err(error) => Err(error),
    }
}
