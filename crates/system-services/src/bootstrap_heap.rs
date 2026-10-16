//! Stateless NativeHeap bootstrap and backing completion helpers.
//!
//! These functions drive one caller-owned [`NativeHeap`] transaction.  They do not own a
//! queue, allocator, or retry state: an unknown provider result remains in the heap's existing
//! request stream and is retried with that same request identity.

use core::{alloc::Layout, ptr::NonNull};

use runtime_native::heap::{AllocatorError, Error as NativeHeapError, NativeHeap, MAX_PAGES, PAGE};
use runtime_native::memory::{Error as NativeMemoryError, Progress};
use runtime_native::trap::{KernelCallError, KernelCallSuccess, TrapCall};
use shared::kernel_abi::KernelStatus;
use shared::memory_service::{
    MmSystemMemoryProviderStatus, MmSystemMemoryReply, MmSystemMemoryRequest,
};

pub(crate) const HEAP_PROGRESS_LIMIT: usize = 64;

/// Original heap failure. The numeric failure summary is a diagnostic projection only;
/// it cannot establish a capacity refusal or release unknown request/backing custody.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrivenHeapError {
    Allocation(NativeHeapError),
    Heap(NativeHeapError),
    Kernel(KernelCallError),
    /// Original cancellation/expiry after the exact never-started query request was retired
    /// and its local backing change aborted. This is not a provider reply.
    QueryAdmission(KernelCallError),
    Provider {
        request: MmSystemMemoryRequest,
        status: MmSystemMemoryProviderStatus,
    },
    ProgressLimit {
        step: u32,
        phase: u32,
    },
}

impl DrivenHeapError {
    pub fn error(&self) -> KernelCallError {
        match *self {
            Self::Allocation(NativeHeapError::Allocator(_)) => {
                KernelCallError::Kernel(KernelStatus::ResourceExhausted)
            }
            Self::Allocation(error) | Self::Heap(error) => map_heap_error(error),
            Self::Kernel(error) | Self::QueryAdmission(error) => error,
            Self::Provider { status, .. } => {
                KernelCallError::Kernel(provider_failure_status(status))
            }
            Self::ProgressLimit { .. } => KernelCallError::Kernel(KernelStatus::ResourceExhausted),
        }
    }

    /// Preserve the original ReadyFailed hash inputs: allocator 1, provider Pending 2,
    /// CapacityExceeded 3, Unavailable 4, progress limit 5, otherwise 0.
    pub fn exhaustion(&self) -> u32 {
        match self {
            Self::Allocation(NativeHeapError::Allocator(_)) => 1,
            Self::Provider { status, .. } => match status {
                MmSystemMemoryProviderStatus::Pending => 2,
                MmSystemMemoryProviderStatus::CapacityExceeded => 3,
                MmSystemMemoryProviderStatus::Unavailable => 4,
                _ => 0,
            },
            Self::ProgressLimit { .. } => 5,
            _ => 0,
        }
    }

    pub fn step(&self) -> u32 {
        match *self {
            Self::ProgressLimit { step, .. } => step,
            _ => 0,
        }
    }

    pub fn phase(&self) -> u32 {
        match *self {
            Self::ProgressLimit { step: 3, phase } => phase,
            _ => 0,
        }
    }

    /// A query may handle only a known allocation refusal after the same stream and backing
    /// transition are idle. Provider rejection requires Close and exact abort; cancellation or
    /// expiry requires retirement of the whole never-started request and exact local abort.
    /// Ready remains the Package entry owner's separate condition.
    pub fn recoverable_query_allocation(&self, heap: &NativeHeap<'_>) -> bool {
        heap.query_is_quiescent()
            && matches!(
                self,
                Self::QueryAdmission(KernelCallError::Kernel(
                    KernelStatus::AlreadyCompleted | KernelStatus::DeadlineExceeded
                )) | Self::Allocation(NativeHeapError::Allocator(
                    AllocatorError::Exhausted | AllocatorError::BackingUnavailable
                )) | Self::Provider {
                    request: MmSystemMemoryRequest::CommitAnonymous { .. },
                    status: MmSystemMemoryProviderStatus::CapacityExceeded,
                }
            )
    }
}

/// Allocate a layout without initializing its payload, driving at most 64 normal polls and one
/// already definitive terminal Close or never-started query snapshot Close, and report the
/// original failure. Query cancellation/expiry can retire only a proven never-started request.
///
/// # Safety
/// `heap` must own wired control storage and the exact C4 MM request stream for this caller.
/// `execute` must perform the real calls represented by each [`TrapCall`], including the mapping
/// effects of a Commit success. The caller must initialize the returned allocation before reading
/// it, and must obey the heap's existing ownership and lifetime contract. Only the exact
/// never-started query transition can be aborted here; no MM Release is performed.
pub unsafe fn allocate_layout_reporting(
    heap: &mut NativeHeap<'_>,
    layout: Layout,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<NonNull<u8>, DrivenHeapError> {
    if layout.size() == 0 || layout.align() > PAGE {
        return Err(DrivenHeapError::Kernel(KernelCallError::Kernel(
            KernelStatus::InvalidDescriptor,
        )));
    }
    for _ in 0..HEAP_PROGRESS_LIMIT {
        if heap.pending_request().is_none() {
            match heap.alloc_layout(layout) {
                Ok(pointer) => return Ok(pointer),
                Err(NativeHeapError::Pending) => {}
                Err(error) => return Err(DrivenHeapError::Allocation(error)),
            }
        }

        match unsafe { heap.poll_with(execute) } {
            Ok(Progress::Completed { request, reply }) => {
                if let MmSystemMemoryReply::Failed(status) = reply {
                    return Err(DrivenHeapError::Provider { request, status });
                }
            }
            Ok(Progress::Pending | Progress::Idle) => {}
            Err(error) => {
                if let NativeHeapError::Memory(NativeMemoryError::Kernel(
                    cause @ KernelCallError::Kernel(
                        KernelStatus::AlreadyCompleted | KernelStatus::DeadlineExceeded,
                    ),
                )) = error
                {
                    let expected = heap.pending_request().ok_or(DrivenHeapError::Heap(error))?;
                    if unsafe { heap.retire_unstarted_query_with(expected, execute) }
                        .map_err(DrivenHeapError::Heap)?
                    {
                        return Err(DrivenHeapError::QueryAdmission(cause));
                    }
                }
                if let Some(error) = poll_error(error, heap.query_is_active()) {
                    return Err(DrivenHeapError::Heap(error));
                }
            }
        }
    }
    if let Some(Progress::Completed { request, reply }) =
        unsafe { finish_terminal_reporting(heap, execute) }?
    {
        if let MmSystemMemoryReply::Failed(status) = reply {
            return Err(DrivenHeapError::Provider { request, status });
        }
    }
    if heap.pending_request().is_none() {
        match heap.alloc_committed_layout(layout) {
            Ok(Some(pointer)) => return Ok(pointer),
            // The business budget is consumed. Do not prepare another Commit to fill the gap.
            Ok(None) => {}
            Err(error) => return Err(DrivenHeapError::Allocation(error)),
        }
    }
    let step = heap.last_step();
    Err(DrivenHeapError::ProgressLimit {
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
/// it, and must obey the heap's existing ownership and lifetime contract. Only the exact
/// never-started query transition can be aborted here; no MM Release is performed.
pub unsafe fn allocate_layout_with(
    heap: &mut NativeHeap<'_>,
    layout: Layout,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<NonNull<u8>, KernelCallError> {
    unsafe { allocate_layout_reporting(heap, layout, execute) }.map_err(|driven| driven.error())
}

/// Allocate and zero exactly `length` bytes, driving at most one NativeHeap poll per step, and
/// report which ResourceExhausted arm failed.
///
/// # Safety
/// The same heap, executor, ownership, and lifetime contract as [`allocate_layout_reporting`]
/// applies. The returned allocation is initialized only across the requested `length` bytes;
/// query retirement has the same narrow contract, and no MM Release is performed.
pub unsafe fn allocate_zeroed_reporting(
    heap: &mut NativeHeap<'_>,
    length: usize,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<NonNull<u8>, DrivenHeapError> {
    let layout = Layout::from_size_align(length, 1).map_err(|_| {
        DrivenHeapError::Kernel(KernelCallError::Kernel(KernelStatus::InvalidDescriptor))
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
/// applies. The returned allocation is initialized only across the requested `length` bytes;
/// query retirement has the same narrow contract, and no MM Release is performed.
pub unsafe fn allocate_zeroed_with(
    heap: &mut NativeHeap<'_>,
    length: usize,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<NonNull<u8>, KernelCallError> {
    unsafe { allocate_zeroed_reporting(heap, length, execute) }.map_err(|driven| driven.error())
}

/// Free an allocation. During a quiescent query retain committed backing for subsequent reuse;
/// query Drop never starts Decommit. Outside a query return completely empty runs through the
/// existing MM stream. A live allocation's page stays committed. No Release is performed.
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
    let failure = DrivenHeapError::Heap;
    unsafe { heap.dealloc(pointer) }.map_err(failure)?;
    if heap.query_is_quiescent() {
        return Ok(());
    }
    unsafe { decommit_empty_reporting(heap, execute) }
}

/// Return all currently empty backing through the original bounded maintenance stream. Live
/// allocations remain backed; the caller can then charge the actual remaining arena pages.
///
/// # Safety
/// The heap/executor contracts above apply. No borrow may refer to a selected empty page.
pub unsafe fn decommit_empty_reporting(
    heap: &mut NativeHeap<'_>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<(), DrivenHeapError> {
    let failure = DrivenHeapError::Heap;
    if heap.query_is_active() {
        return Err(failure(NativeHeapError::WrongPhase));
    }
    // Every completed run removes at least one allocator page. The immutable arena has at
    // most MAX_PAGES pages; no allocation or new Commit occurs inside this maintenance.
    for _ in 0..MAX_PAGES {
        if !heap.decommit_empty(1).map_err(failure)? {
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
) -> Result<MmSystemMemoryReply, DrivenHeapError> {
    let expected = heap.pending_request().ok_or(DrivenHeapError::Kernel(
        KernelCallError::NonCanonicalSuccess,
    ))?;
    for _ in 0..HEAP_PROGRESS_LIMIT {
        match unsafe { heap.poll_with(execute) } {
            Ok(Progress::Completed { request, reply }) if request == expected => {
                if let MmSystemMemoryReply::Failed(status) = reply {
                    return Err(DrivenHeapError::Provider { request, status });
                }
                return Ok(reply);
            }
            Ok(Progress::Completed { .. }) | Ok(Progress::Idle) => {
                return Err(DrivenHeapError::Kernel(
                    KernelCallError::NonCanonicalSuccess,
                ))
            }
            Ok(Progress::Pending) => {}
            Err(error) => {
                if let Some(error) = poll_error(error, heap.query_is_active()) {
                    return Err(DrivenHeapError::Heap(error));
                }
            }
        }
    }
    if let Some(Progress::Completed { request, reply }) =
        unsafe { finish_terminal_reporting(heap, execute) }?
    {
        if request != expected {
            return Err(DrivenHeapError::Allocation(NativeHeapError::WrongPhase));
        }
        if let MmSystemMemoryReply::Failed(status) = reply {
            return Err(DrivenHeapError::Provider { request, status });
        }
        return Ok(reply);
    }
    let step = heap.last_step();
    Err(DrivenHeapError::ProgressLimit {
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
    unsafe { finish_pending_reporting(heap, execute) }
        .map(|_| ())
        .map_err(|driven| driven.error())
}

// A separate one-call terminal tail cannot spend another business attempt or replay.
unsafe fn finish_terminal_reporting(
    heap: &mut NativeHeap<'_>,
    execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
) -> Result<Option<Progress>, DrivenHeapError> {
    match unsafe { heap.finish_terminal_with(execute) } {
        None => Ok(None),
        Some(Ok(done @ Progress::Completed { .. })) => Ok(Some(done)),
        Some(Ok(_)) => Err(DrivenHeapError::Allocation(NativeHeapError::WrongPhase)),
        Some(Err(error)) => Err(DrivenHeapError::Heap(error)),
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

fn poll_error(error: NativeHeapError, query_active: bool) -> Option<NativeHeapError> {
    match error {
        // Bootstrap keeps its original bounded retry policy. Query Close failure retains
        // custody and returns immediately; it cannot be reclassified as query expiry.
        NativeHeapError::Memory(NativeMemoryError::DescriptorClose(KernelCallError::Kernel(
            KernelStatus::DeadlineExceeded
            | KernelStatus::ClockEpochMismatch
            | KernelStatus::AuditUnavailable,
        ))) if !query_active => None,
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
        other => Some(other),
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
        NativeMemoryError::Kernel(error) | NativeMemoryError::DescriptorClose(error) => error,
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
