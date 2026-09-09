//! Shared terminal cleanup for the Identity and Credential boot clients. Each caller supplies
//! its actual initial clock and bounded grace; this module performs no role or retry selection.
use runtime_native::trap::{
    BootMonotonicInstant, InvocationTakeResultDelivery, IpcWaitResult, KernelCallError,
    KernelCallSuccess, TrapCall,
};
use shared::kernel_abi::{
    AbsoluteDeadline, InvocationResultEnvelope, KernelStatus, RawHandle,
    INVOCATION_RESULT_ENVELOPE_MAX_BYTES,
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
