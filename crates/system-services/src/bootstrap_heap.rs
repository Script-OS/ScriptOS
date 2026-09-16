//! Stateless NativeHeap bootstrap and backing completion helpers.
//!
//! These functions drive one caller-owned [`NativeHeap`] transaction.  They do not own a
//! queue, allocator, or retry state: an unknown provider result remains in the heap's existing
//! request stream and is retried with that same request identity.

use core::ptr::NonNull;

use runtime_native::heap::{Error as NativeHeapError, NativeHeap};
use runtime_native::memory::{Error as NativeMemoryError, Progress};
use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
use shared::kernel_abi::KernelStatus;
use shared::memory_service::{MmSystemMemoryProviderStatus, MmSystemMemoryReply};

const HEAP_PROGRESS_LIMIT: usize = 64;

/// Allocate and zero exactly `length` bytes, driving at most one NativeHeap poll per step.
///
/// # Safety
/// `heap` must own wired control storage and the exact C4 MM request stream for this caller.
/// `execute` must perform the real calls represented by each [`TrapCall`], including the mapping
/// effects of a Commit success.  The returned pointer is valid only under the heap's existing
/// ownership and lifetime contract; no cleanup or implicit Release is performed here.
pub unsafe fn allocate_zeroed_with(
    heap: &mut NativeHeap<'_>,
    length: usize,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<NonNull<u8>, KernelCallError> {
    if length == 0 {
        return Err(KernelCallError::Kernel(KernelStatus::InvalidDescriptor));
    }
    for _ in 0..HEAP_PROGRESS_LIMIT {
        if heap.pending_request().is_none() {
            match heap.alloc(length) {
                Ok(pointer) => {
                    // SAFETY: the caller's MM contract proves this exact allocation is mapped
                    // and writable.  Only the requested allocation is initialized.
                    unsafe { core::ptr::write_bytes(pointer.as_ptr(), 0, length) };
                    return Ok(pointer);
                }
                Err(NativeHeapError::Pending) => {}
                Err(NativeHeapError::Allocator(_)) => {
                    return Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
                }
                Err(NativeHeapError::Memory(error)) => return Err(memory_error_status(error)),
                Err(NativeHeapError::WrongPhase) => {
                    return Err(KernelCallError::NonCanonicalSuccess)
                }
            }
        }

        match unsafe { heap.poll_with(execute) } {
            Ok(Progress::Completed { reply, .. }) => {
                if let MmSystemMemoryReply::Failed(status) = reply {
                    return Err(KernelCallError::Kernel(provider_failure_status(status)));
                }
            }
            Ok(Progress::Pending | Progress::Idle) => {}
            Err(error) => {
                if let Some(error) = poll_error(error) {
                    return Err(error);
                }
            }
        }
    }
    Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

/// Finish only the exact request already pending in `heap`.
///
/// The result is successful only for an exact `Progress::Completed` carrying the request that
/// was pending on entry.  An idle heap, a mismatched completion, or an exhausted transient
/// budget is an error; no new request is started and an unknown request remains pending.
///
/// # Safety
/// The same contract as [`allocate_zeroed_with`] applies: `execute` must perform the exact real
/// Native ABI calls and their mapped memory effects.
pub unsafe fn finish_pending_with(
    heap: &mut NativeHeap<'_>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    let expected = heap
        .pending_request()
        .ok_or(KernelCallError::NonCanonicalSuccess)?;
    for _ in 0..HEAP_PROGRESS_LIMIT {
        match unsafe { heap.poll_with(execute) } {
            Ok(Progress::Completed { request, reply }) if request == expected => {
                if let MmSystemMemoryReply::Failed(status) = reply {
                    return Err(KernelCallError::Kernel(provider_failure_status(status)));
                }
                return Ok(());
            }
            Ok(Progress::Completed { .. }) | Ok(Progress::Idle) => {
                return Err(KernelCallError::NonCanonicalSuccess)
            }
            Ok(Progress::Pending) => {}
            Err(error) => {
                if let Some(error) = poll_error(error) {
                    return Err(error);
                }
            }
        }
    }
    Err(KernelCallError::Kernel(KernelStatus::ResourceExhausted))
}

fn map_heap_error(error: NativeHeapError) -> KernelCallError {
    match error {
        NativeHeapError::Memory(error) => memory_error_status(error),
        NativeHeapError::Allocator(_) => KernelCallError::NonCanonicalSuccess,
        NativeHeapError::Pending | NativeHeapError::WrongPhase => {
            KernelCallError::NonCanonicalSuccess
        }
    }
}

fn poll_error(error: NativeHeapError) -> Option<KernelCallError> {
    match error {
        NativeHeapError::Memory(
            NativeMemoryError::Kernel(KernelCallError::Kernel(
                KernelStatus::DeadlineExceeded
                | KernelStatus::ClockEpochMismatch
                | KernelStatus::AuditUnavailable,
            ))
            | NativeMemoryError::Protocol(
                shared::memory_service::MmSystemMemoryProtocolError::Transport(
                    KernelStatus::DeadlineExceeded
                    | KernelStatus::ClockEpochMismatch
                    | KernelStatus::AuditUnavailable,
                ),
            ),
        ) => None,
        other => Some(map_heap_error(other)),
    }
}

fn provider_failure_status(status: MmSystemMemoryProviderStatus) -> KernelStatus {
    match status {
        MmSystemMemoryProviderStatus::Success => KernelStatus::Success,
        MmSystemMemoryProviderStatus::InvalidRequest => KernelStatus::InvalidDescriptor,
        MmSystemMemoryProviderStatus::NotAuthorized => KernelStatus::OperationDenied,
        MmSystemMemoryProviderStatus::StaleRequest => KernelStatus::StaleHandle,
        MmSystemMemoryProviderStatus::Pending
        | MmSystemMemoryProviderStatus::CapacityExceeded
        | MmSystemMemoryProviderStatus::Unavailable => KernelStatus::ResourceExhausted,
        MmSystemMemoryProviderStatus::WrongPhase => KernelStatus::WrongState,
    }
}

fn memory_error_status(error: NativeMemoryError) -> KernelCallError {
    match error {
        NativeMemoryError::Kernel(error) => error,
        NativeMemoryError::UncertainProvider(status) => {
            KernelCallError::Kernel(provider_failure_status(status))
        }
        NativeMemoryError::Poisoned => KernelCallError::NonCanonicalSuccess,
        _ => KernelCallError::NonCanonicalSuccess,
    }
}

#[cfg(test)]
#[path = "bootstrap_heap_tests.rs"]
mod tests;
