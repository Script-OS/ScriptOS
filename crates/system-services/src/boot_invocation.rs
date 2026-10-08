//! Shared invocation cleanup for Native boot clients. Each caller supplies
//! its actual initial clock and bounded grace; this module performs no role or retry selection.
use runtime_native::trap::{
    BootMonotonicInstant, ControlBufferSnapshot, InvocationTakeResultDelivery, IpcWaitResult,
    KernelCallError, KernelCallSuccess, RawStoreInvocation, TrapCall,
};
use shared::kernel_abi::{
    AbsoluteDeadline, InvocationResultEnvelope, KernelStatus, RawHandle,
    INVOCATION_RESULT_ENVELOPE_MAX_BYTES,
};
use shared::raw_store_service::{
    RawStoreEndpointRequest as Request, RawStoreProviderStatus as Status,
    RawStoreServiceProtocolError, RawStoreServiceReply,
};

pub(crate) fn deadline(
    clock: RawHandle,
    ticks: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<AbsoluteDeadline, KernelCallError> {
    let now = execute(TrapCall::clock_now(clock).map_err(KernelCallError::Kernel)?)
        .and_then(BootMonotonicInstant::from_call_success)?;
    now.checked_add_ticks(ticks)
        .ok_or(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

pub(crate) fn take_terminal(
    invocation: RawHandle,
    end: AbsoluteDeadline,
    clock: RawHandle,
    grace_ticks: u64,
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
            let grace = deadline(clock, grace_ticks, execute)
                .map_err(|_| KernelCallError::NonCanonicalSuccess)?;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawCallError {
    Kernel(KernelCallError),
    Protocol(RawStoreServiceProtocolError),
    Provider(Status),
    Body,
    /// A caller's independent local work budget was exhausted before starting another call.
    Capacity,
    /// Checked outer clock expiry/epoch mismatch while no new invocation is outstanding.
    OuterDeadline(KernelStatus),
}

/// Caller supplies its sealed initial handles and operation budget. Descriptor storage on this
/// calling stack must be Ordinary; secret-stack clients use their own approved control window.
/// This neither authorizes a raw domain nor establishes the caller's owner mapping. On error,
/// the caller cannot access a transferred page, even if a late provider result was successful.
pub(crate) fn raw_call(
    process_self: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    ticks: u64,
    request: Request,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, RawCallError> {
    let end = deadline(clock, ticks, execute).map_err(RawCallError::Kernel)?;
    raw_call_with_deadline(process_self, clock, endpoint, end, ticks, request, execute)
}

/// Use one already checked absolute end for a nested request. `grace_ticks` is only for
/// reaping the same cancelled Invocation after that end, never for another provider operation.
pub(crate) fn raw_call_with_deadline(
    process_self: RawHandle,
    clock: RawHandle,
    endpoint: RawHandle,
    end: AbsoluteDeadline,
    grace_ticks: u64,
    request: Request,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, RawCallError> {
    if !end.is_well_formed() || end.clock_epoch == 0 || grace_ticks == 0 {
        return Err(RawCallError::Body);
    }
    if request.descriptor_word_count() == 0 && request.attachment_count() == 0 {
        if !request.is_canonical() {
            return Err(RawCallError::Body);
        }
        let start =
            TrapCall::raw_store_service_invoke_start(endpoint, request, RawHandle::INVALID, end)
                .map_err(KernelCallError::Kernel)
                .and_then(&mut *execute)
                .and_then(|result| RawStoreInvocation::from_call_success(request, result))
                .map_err(RawCallError::Kernel)?;
        return finish_raw(start, Ok(()), end, clock, grace_ticks, execute);
    }
    let descriptor = request
        .encode_buffer_descriptor(end)
        .ok_or(RawCallError::Body)?;
    let snapshot_call = TrapCall::snapshot_control_buffer(
        process_self,
        descriptor.as_bytes().as_ptr() as u64,
        descriptor.len() as u64,
        end,
    )
    .map_err(|status| RawCallError::Kernel(KernelCallError::Kernel(status)))?;
    // Snapshot copies these original, live descriptor bytes synchronously before they expire.
    let snapshot = execute(snapshot_call)
        .and_then(|result| {
            ControlBufferSnapshot::from_call_success(result, descriptor.len() as u64)
        })
        .map_err(RawCallError::Kernel)?;
    let start = TrapCall::raw_store_service_invoke_start(endpoint, request, snapshot.handle(), end)
        .map_err(KernelCallError::Kernel)
        .and_then(&mut *execute)
        .and_then(|result| RawStoreInvocation::from_call_success(request, result));
    let snapshot_close = TrapCall::close_control_buffer(snapshot.handle())
        .map_err(KernelCallError::Kernel)
        .and_then(&mut *execute)
        .and_then(KernelCallSuccess::expect_empty);
    let invocation = match (start, snapshot_close) {
        (Ok(invocation), _) => invocation,
        (Err(error), Ok(())) => return Err(RawCallError::Kernel(error)),
        (Err(_), Err(_)) => return Err(RawCallError::Kernel(KernelCallError::NonCanonicalSuccess)),
    };
    finish_raw(invocation, snapshot_close, end, clock, grace_ticks, execute)
}

fn finish_raw(
    invocation: RawStoreInvocation,
    snapshot_close: Result<(), KernelCallError>,
    end: AbsoluteDeadline,
    clock: RawHandle,
    ticks: u64,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<RawStoreServiceReply, RawCallError> {
    // Even descriptor-close failure after Start must reap this invocation before failing.
    let result = take_terminal(invocation.invocation(), end, clock, ticks, execute);
    let close = invocation
        .close()
        .map_err(KernelCallError::Kernel)
        .and_then(&mut *execute)
        .and_then(KernelCallSuccess::expect_empty);
    if snapshot_close.is_err() || close.is_err() {
        return Err(RawCallError::Kernel(KernelCallError::NonCanonicalSuccess));
    }
    invocation
        .decode_result(result.map_err(RawCallError::Kernel)?)
        .map_err(RawCallError::Protocol)
}
