//! Stateless NativeHeap bootstrap and backing completion helpers.
//!
//! These functions drive one caller-owned [`NativeHeap`] transaction.  They do not own a
//! queue, allocator, or retry state: an unknown provider result remains in the heap's existing
//! request stream and is retried with that same request identity.

use core::{alloc::Layout, ptr::NonNull};

use runtime_native::heap::{Error as NativeHeapError, NativeHeap, MAX_PAGES, PAGE};
use runtime_native::memory::{Error as NativeMemoryError, Progress};
use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
use shared::kernel_abi::KernelStatus;
use shared::memory_service::{MmSystemMemoryProviderStatus, MmSystemMemoryReply};

const HEAP_PROGRESS_LIMIT: usize = 64;

/// One driven-heap failure plus which `KernelStatus::ResourceExhausted` arm produced it.
///
/// `error` is exactly the [`KernelCallError`] the `_with` helpers return today.  `exhaustion`
/// classifies only the arms that surface as ResourceExhausted: `0` = none of them (layout,
/// memory, poll, phase and other errors keep their existing statuses), `1` =
/// `NativeHeapError::Allocator` from `alloc_layout`, `2` = provider `Pending`, `3` =
/// provider `CapacityExceeded`, `4` = provider `Unavailable`, `5` = `HEAP_PROGRESS_LIMIT`
/// polls consumed without a completion.  `step` supplements exhaustion `5` with the memory
/// client's final [`AnonymousMemory::last_step`] poll step; every other arm reports `0`.
/// `phase` further refines exhaustion `5` when that step is 3: the `Phase` the final poll
/// entered ([`AnonymousMemory::last_phase`], 1 Clock through 7 Close); every other step
/// reports `0`.
pub struct DrivenHeapError {
    pub error: KernelCallError,
    pub exhaustion: u32,
    pub step: u32,
    pub phase: u32,
}

/// Allocate a layout without initializing its payload, driving at most 64 normal polls and one
/// already definitive terminal Close, and report which ResourceExhausted arm failed.
///
/// # Safety
/// `heap` must own wired control storage and the exact C4 MM request stream for this caller.
/// `execute` must perform the real calls represented by each [`TrapCall`], including the mapping
/// effects of a Commit success. The caller must initialize the returned allocation before reading
/// it, and must obey the heap's existing ownership and lifetime contract; no cleanup or implicit
/// Release is performed here.
pub unsafe fn allocate_layout_reporting(
    heap: &mut NativeHeap<'_>,
    layout: Layout,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<NonNull<u8>, DrivenHeapError> {
    if layout.size() == 0 || layout.align() > PAGE {
        return Err(DrivenHeapError {
            error: KernelCallError::Kernel(KernelStatus::InvalidDescriptor),
            exhaustion: 0,
            step: 0,
            phase: 0,
        });
    }
    for _ in 0..HEAP_PROGRESS_LIMIT {
        if heap.pending_request().is_none() {
            match heap.alloc_layout(layout) {
                Ok(pointer) => return Ok(pointer),
                Err(NativeHeapError::Pending) => {}
                Err(error) => return Err(allocation_error(error)),
            }
        }

        match unsafe { heap.poll_with(execute) } {
            Ok(Progress::Completed { reply, .. }) => {
                if let MmSystemMemoryReply::Failed(status) = reply {
                    return Err(provider_exhaustion_error(status));
                }
            }
            Ok(Progress::Pending | Progress::Idle) => {}
            Err(error) => {
                if let Some(error) = poll_error(error) {
                    return Err(DrivenHeapError {
                        error,
                        exhaustion: 0,
                        step: 0,
                        phase: 0,
                    });
                }
            }
        }
    }
    if let Some(Progress::Completed { reply, .. }) =
        unsafe { finish_terminal_reporting(heap, execute) }?
    {
        if let MmSystemMemoryReply::Failed(status) = reply {
            return Err(provider_exhaustion_error(status));
        }
    }
    if heap.pending_request().is_none() {
        match heap.alloc_committed_layout(layout) {
            Ok(Some(pointer)) => return Ok(pointer),
            // The business budget is consumed. Do not prepare another Commit to fill the gap.
            Ok(None) => {}
            Err(error) => return Err(allocation_error(error)),
        }
    }
    let step = heap.last_step();
    Err(DrivenHeapError {
        error: KernelCallError::Kernel(KernelStatus::ResourceExhausted),
        exhaustion: 5,
        step,
        phase: if step == 3 { heap.last_phase() } else { 0 },
    })
}

/// Allocate a layout without initializing its payload; the exhaustion arm is not reported.
///
/// # Safety
/// `heap` must own wired control storage and the exact C4 MM request stream for this caller.
/// `execute` must perform the real calls represented by each [`TrapCall`], including the mapping
/// effects of a Commit success. The caller must initialize the returned allocation before reading
/// it, and must obey the heap's existing ownership and lifetime contract; no cleanup or implicit
/// Release is performed here.
pub unsafe fn allocate_layout_with(
    heap: &mut NativeHeap<'_>,
    layout: Layout,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<NonNull<u8>, KernelCallError> {
    unsafe { allocate_layout_reporting(heap, layout, execute) }.map_err(|driven| driven.error)
}

/// Allocate and zero exactly `length` bytes, driving at most one NativeHeap poll per step, and
/// report which ResourceExhausted arm failed.
///
/// # Safety
/// The same heap, executor, ownership, and lifetime contract as [`allocate_layout_reporting`]
/// applies. The returned allocation is initialized only across the requested `length` bytes; no
/// cleanup or implicit Release is performed here.
pub unsafe fn allocate_zeroed_reporting(
    heap: &mut NativeHeap<'_>,
    length: usize,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<NonNull<u8>, DrivenHeapError> {
    let layout = Layout::from_size_align(length, 1).map_err(|_| DrivenHeapError {
        error: KernelCallError::Kernel(KernelStatus::InvalidDescriptor),
        exhaustion: 0,
        step: 0,
        phase: 0,
    })?;
    let pointer = unsafe { allocate_layout_reporting(heap, layout, execute) }?;
    // SAFETY: the caller's MM contract proves this exact allocation is mapped and writable. Only
    // the requested allocation is initialized.
    unsafe { core::ptr::write_bytes(pointer.as_ptr(), 0, length) };
    Ok(pointer)
}

/// Allocate and zero exactly `length` bytes; the exhaustion arm is not reported.
///
/// # Safety
/// The same heap, executor, ownership, and lifetime contract as [`allocate_layout_reporting`]
/// applies. The returned allocation is initialized only across the requested `length` bytes; no
/// cleanup or implicit Release is performed here.
pub unsafe fn allocate_zeroed_with(
    heap: &mut NativeHeap<'_>,
    length: usize,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<NonNull<u8>, KernelCallError> {
    unsafe { allocate_zeroed_reporting(heap, length, execute) }.map_err(|driven| driven.error)
}

/// Free an allocation and return all completely empty backing runs through the existing MM
/// stream. A live allocation's page stays committed. No reservation Release is performed.
/// Unknown or failed Decommit stops maintenance; only an exact completed success removes backing.
///
/// # Safety
/// Own `pointer` exclusively, as for `NativeHeap::dealloc`, and stop using it on entry. The
/// heap and executor contracts of `allocate_layout_reporting` apply. Control remains wired;
/// no payload borrow may survive deallocation or span a selected empty-page Decommit.
pub unsafe fn dealloc_and_decommit_reporting(
    heap: &mut NativeHeap<'_>,
    pointer: NonNull<u8>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), DrivenHeapError> {
    let failure = |error| DrivenHeapError {
        error: map_heap_error(error),
        exhaustion: 0,
        step: 0,
        phase: 0,
    };
    unsafe { heap.dealloc(pointer) }.map_err(failure)?;
    // Every completed run removes at least one allocator page. The immutable arena has at
    // most MAX_PAGES pages; no allocation or new Commit occurs inside this maintenance.
    for _ in 0..MAX_PAGES {
        if !heap.decommit_empty().map_err(failure)? {
            return Ok(());
        }
        unsafe { finish_pending_reporting(heap, execute) }?;
    }
    // The last run can consume the final page: verify exhaustion without starting another run.
    if heap.committed_bytes() == 0 {
        Ok(())
    } else {
        Err(failure(NativeHeapError::WrongPhase))
    }
}

/// Finish only the exact request already pending in `heap`, and report which
/// ResourceExhausted arm failed.
///
/// The result is successful only for an exact `Progress::Completed` carrying the request that
/// was pending on entry. At most 64 normal polls and one already definitive terminal Close
/// are allowed. An idle heap, a mismatched completion, or an exhausted transient
/// budget is an error; no new request is started and an unknown request remains pending.
///
/// # Safety
/// The same contract as [`allocate_zeroed_reporting`] applies: `execute` must perform the exact
/// real Native ABI calls and their mapped memory effects.
pub unsafe fn finish_pending_reporting(
    heap: &mut NativeHeap<'_>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), DrivenHeapError> {
    let expected = heap.pending_request().ok_or(DrivenHeapError {
        error: KernelCallError::NonCanonicalSuccess,
        exhaustion: 0,
        step: 0,
        phase: 0,
    })?;
    for _ in 0..HEAP_PROGRESS_LIMIT {
        match unsafe { heap.poll_with(execute) } {
            Ok(Progress::Completed { request, reply }) if request == expected => {
                if let MmSystemMemoryReply::Failed(status) = reply {
                    return Err(provider_exhaustion_error(status));
                }
                return Ok(());
            }
            Ok(Progress::Completed { .. }) | Ok(Progress::Idle) => {
                return Err(DrivenHeapError {
                    error: KernelCallError::NonCanonicalSuccess,
                    exhaustion: 0,
                    step: 0,
                    phase: 0,
                })
            }
            Ok(Progress::Pending) => {}
            Err(error) => {
                if let Some(error) = poll_error(error) {
                    return Err(DrivenHeapError {
                        error,
                        exhaustion: 0,
                        step: 0,
                        phase: 0,
                    });
                }
            }
        }
    }
    if let Some(Progress::Completed { request, reply }) =
        unsafe { finish_terminal_reporting(heap, execute) }?
    {
        if request != expected {
            return Err(allocation_error(NativeHeapError::WrongPhase));
        }
        if let MmSystemMemoryReply::Failed(status) = reply {
            return Err(provider_exhaustion_error(status));
        }
        return Ok(());
    }
    let step = heap.last_step();
    Err(DrivenHeapError {
        error: KernelCallError::Kernel(KernelStatus::ResourceExhausted),
        exhaustion: 5,
        step,
        phase: if step == 3 { heap.last_phase() } else { 0 },
    })
}

/// Finish only the exact request already pending in `heap`; the exhaustion arm is not reported.
///
/// The result is successful only for an exact `Progress::Completed` carrying the request that
/// was pending on entry. At most 64 normal polls and one already definitive terminal Close
/// are allowed. An idle heap, a mismatched completion, or an exhausted transient
/// budget is an error; no new request is started and an unknown request remains pending.
///
/// # Safety
/// The same contract as [`allocate_zeroed_reporting`] applies: `execute` must perform the exact
/// real Native ABI calls and their mapped memory effects.
pub unsafe fn finish_pending_with(
    heap: &mut NativeHeap<'_>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), KernelCallError> {
    unsafe { finish_pending_reporting(heap, execute) }.map_err(|driven| driven.error)
}

// A separate one-call terminal tail cannot spend another business attempt or replay.
unsafe fn finish_terminal_reporting(
    heap: &mut NativeHeap<'_>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<Option<Progress>, DrivenHeapError> {
    match unsafe { heap.finish_terminal_with(execute) } {
        None => Ok(None),
        Some(Ok(done @ Progress::Completed { .. })) => Ok(Some(done)),
        Some(Ok(_)) => Err(allocation_error(NativeHeapError::WrongPhase)),
        Some(Err(error)) => Err(DrivenHeapError {
            error: map_heap_error(error),
            exhaustion: 0,
            step: 0,
            phase: 0,
        }),
    }
}

fn allocation_error(error: NativeHeapError) -> DrivenHeapError {
    let (error, exhaustion) = match error {
        NativeHeapError::Allocator(_) => {
            (KernelCallError::Kernel(KernelStatus::ResourceExhausted), 1)
        }
        NativeHeapError::Memory(error) => (memory_error_status(error), 0),
        NativeHeapError::Pending | NativeHeapError::WrongPhase => {
            (KernelCallError::NonCanonicalSuccess, 0)
        }
    };
    DrivenHeapError {
        error,
        exhaustion,
        step: 0,
        phase: 0,
    }
}

/// Classify a provider `Failed` reply: the three retryable ResourceExhausted statuses keep
/// distinguishable arms, every other status reports exhaustion `0`.
fn provider_exhaustion_error(status: MmSystemMemoryProviderStatus) -> DrivenHeapError {
    DrivenHeapError {
        error: KernelCallError::Kernel(provider_failure_status(status)),
        exhaustion: match status {
            MmSystemMemoryProviderStatus::Pending => 2,
            MmSystemMemoryProviderStatus::CapacityExceeded => 3,
            MmSystemMemoryProviderStatus::Unavailable => 4,
            _ => 0,
        },
        step: 0,
        phase: 0,
    }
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
