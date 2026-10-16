//! Single-thread Native heap frontend over the original `mem::Heap` and C4 MM client.
//! Control storage is provided by the runtime's wired/static layout; payload is MM-reserved.
use crate::memory::{AnonymousMemory, Error as MemoryError, Progress};
use crate::trap::{KernelCallError, KernelCallSuccess, TrapCall};
use core::{alloc::Layout, ptr::NonNull};
use mem::{BackingAction, BackingChange, Heap, Stats};
pub use mem::{Error as AllocatorError, Owner, Page, MAX_PAGES, PAGE};
use shared::kernel_abi::{
    AbsoluteDeadline, BulkBufferProfileKey, RawHandle, VirtualLayoutReservationId,
};
use shared::memory_service::{
    MmAnonymousPageRange, MmAnonymousReservationSpec, MmSourceFactoryRequest,
    MmSystemMemoryReply as Reply, MmSystemMemoryRequest as Request, MmSystemMemoryRequestId,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Memory(MemoryError),
    Allocator(mem::Error),
    Pending,
    WrongPhase,
}

enum Storage<'a> {
    Unreserved(&'a mut [Page]),
    Active(Heap<'a>),
    Released,
    Invalid,
}

/// Serial M1 frontend. This is not a global allocator or a multi-Thread implementation.
/// Reserve/Commit/Decommit/Release all use one persistent MM request stream. An `alloc` that
/// needs backing prepares one bounded transition and returns Pending; poll it, then retry alloc.
pub struct NativeHeap<'a> {
    memory: AnonymousMemory,
    storage: Storage<'a>,
    spec: MmAnonymousReservationSpec,
    owner: Owner,
    seed: u64,
    reservation: Option<VirtualLayoutReservationId>,
}

impl<'a> NativeHeap<'a> {
    /// # Safety
    /// `memory` must exclusively own the actual caller's MM stream, backed by the live C4
    /// provider contract. Control pages and this object must remain wired, Ordinary, and
    /// outside the MM payload for their lifetime. No other party may access or release that
    /// payload. The seed must be fresh for this heap incarnation; owner is the actual serial
    /// runtime thread identity. Construction allocates nothing and does not touch payload.
    pub unsafe fn new(
        memory: AnonymousMemory,
        pages: &'a mut [Page],
        owner: Owner,
        seed: u64,
    ) -> Result<Self, Error> {
        if pages.is_empty()
            || pages.len() > MAX_PAGES
            || owner.thread == 0
            || owner.epoch == 0
            || seed == 0
        {
            return Err(Error::Allocator(mem::Error::InvalidArena));
        }
        let spec = MmAnonymousReservationSpec::new((pages.len() * (PAGE / 4096)) as u32, 16)
            .ok_or(Error::Allocator(mem::Error::InvalidArena))?;
        let mut result = Self {
            memory,
            storage: Storage::Unreserved(pages),
            spec,
            owner,
            seed,
            reservation: None,
        };
        result.reserve()?;
        Ok(result)
    }

    /// Retry only after a definitive Reserve rejection. Unknown Reserve stays in `memory`.
    pub fn reserve(&mut self) -> Result<(), Error> {
        if !matches!(self.storage, Storage::Unreserved(_)) {
            return Err(Error::WrongPhase);
        }
        let request = self.memory.next_request_id().map_err(Error::Memory)?;
        self.memory
            .begin(Request::ReserveAnonymous {
                request,
                spec: self.spec,
            })
            .map_err(Error::Memory)
    }

    pub fn alloc(&mut self, size: usize) -> Result<NonNull<u8>, Error> {
        if !matches!(&self.storage, Storage::Active(_)) {
            return Err(Error::WrongPhase);
        }
        let layout = Layout::from_size_align(size, 1)
            .map_err(|_| Error::Allocator(mem::Error::InvalidSize))?;
        self.alloc_layout(layout)
    }

    /// Allocate solely from existing committed backing. `None` needs additional backing;
    /// this method cannot prepare a change or begin an MM request.
    pub fn alloc_committed_layout(&mut self, layout: Layout) -> Result<Option<NonNull<u8>>, Error> {
        match self.active()?.alloc_layout(layout) {
            Ok(pointer) => Ok(Some(pointer)),
            Err(mem::Error::Exhausted) => Ok(None),
            Err(error) => Err(Error::Allocator(error)),
        }
    }

    /// The aligned allocation path uses the same exact Reserve/Commit request stream as `alloc`.
    /// An unsupported layout never starts a new backing transaction.
    pub fn alloc_layout(&mut self, layout: Layout) -> Result<NonNull<u8>, Error> {
        let Storage::Active(heap) = &mut self.storage else {
            return Err(Error::WrongPhase);
        };
        match heap.alloc_layout(layout) {
            Ok(pointer) => return Ok(pointer),
            Err(mem::Error::Exhausted) => {}
            Err(error) => return Err(Error::Allocator(error)),
        }
        if self.memory.pending_request().is_some() {
            return Err(Error::Pending);
        }
        let request = self.memory.next_request_id().map_err(Error::Memory)?;
        let change = heap
            .prepare_allocation_commit(layout.size())
            .map_err(Error::Allocator)?;
        let request = Request::CommitAnonymous {
            request,
            reservation: self.reservation.ok_or(Error::WrongPhase)?,
            range: range(change),
        };
        // Construction above is infallible after the preflight; no MM call has happened yet.
        if let Err(error) = self.memory.begin(request) {
            unsafe { heap.abort_backing_change(change) }.map_err(Error::Allocator)?;
            return Err(Error::Memory(error));
        }
        Err(Error::Pending)
    }

    /// # Safety
    /// Own the live pointer exclusively and stop using it after success, as for `mem::Heap`.
    pub unsafe fn dealloc(&mut self, pointer: NonNull<u8>) -> Result<(), Error> {
        self.active()?.dealloc(pointer).map_err(Error::Allocator)
    }

    pub fn collect_remote(&mut self, page: usize) -> Result<usize, Error> {
        self.active()?
            .collect_remote(page)
            .map_err(Error::Allocator)
    }

    /// Explicit empty-page maintenance. A live/remote-pending page rejects the entire range.
    pub fn decommit(&mut self, first_page: usize, page_count: usize) -> Result<(), Error> {
        let request = self.memory.next_request_id().map_err(Error::Memory)?;
        let reservation = self.reservation.ok_or(Error::WrongPhase)?;
        let change = self
            .active()?
            .prepare_decommit(first_page, page_count)
            .map_err(Error::Allocator)?;
        self.begin_decommit(request, reservation, change)
    }

    /// Start explicit maintenance of at most `max_pages` consecutive empty Native pages.
    /// `false` means none remain; `true` requires completing this exact MM request before
    /// further maintenance.
    pub fn decommit_empty(&mut self, max_pages: usize) -> Result<bool, Error> {
        let request = self.memory.next_request_id().map_err(Error::Memory)?;
        let reservation = self.reservation.ok_or(Error::WrongPhase)?;
        let Some(change) = self
            .active()?
            .prepare_empty_decommit(max_pages)
            .map_err(Error::Allocator)?
        else {
            return Ok(false);
        };
        self.begin_decommit(request, reservation, change)?;
        Ok(true)
    }

    fn begin_decommit(
        &mut self,
        request: shared::memory_service::MmSystemMemoryRequestId,
        reservation: VirtualLayoutReservationId,
        change: BackingChange,
    ) -> Result<(), Error> {
        if let Err(error) = self.memory.begin(Request::DecommitAnonymous {
            request,
            reservation,
            range: range(change),
        }) {
            unsafe { self.active()?.abort_backing_change(change) }.map_err(Error::Allocator)?;
            return Err(Error::Memory(error));
        }
        Ok(())
    }

    pub fn release(&mut self) -> Result<(), Error> {
        let request = self.memory.next_request_id().map_err(Error::Memory)?;
        if !self.active()?.can_release() {
            return Err(Error::Allocator(mem::Error::NotEmpty));
        }
        self.memory
            .begin(Request::ReleaseAnonymous {
                request,
                reservation: self.reservation.ok_or(Error::WrongPhase)?,
            })
            .map_err(Error::Memory)
    }

    pub fn set_outer_deadline(&mut self, deadline: Option<AbsoluteDeadline>) -> Result<(), Error> {
        self.memory
            .set_outer_deadline(deadline)
            .map_err(Error::Memory)
    }

    pub fn set_query_binding(
        &mut self,
        binding: Option<(AbsoluteDeadline, RawHandle)>,
    ) -> Result<(), Error> {
        self.memory
            .set_query_binding(binding)
            .map_err(Error::Memory)
    }

    pub fn pending_request(&self) -> Option<Request> {
        self.memory.pending_request()
    }

    /// Acquire one machine-approved window through this same process MM stream. The heap
    /// reservation and any live allocations remain unchanged. The caller owns the returned
    /// Buffer after Completed and must validate its actual approved profile before use.
    pub fn acquire_bulk_window(&mut self, profile_key: BulkBufferProfileKey) -> Result<(), Error> {
        if !matches!(&self.storage, Storage::Active(heap) if heap.pending_change().is_none()) {
            return Err(Error::WrongPhase);
        }
        let request = self.memory.next_request_id().map_err(Error::Memory)?;
        self.memory
            .begin(Request::AcquireBulkBufferWindow {
                request,
                profile_key,
            })
            .map_err(Error::Memory)
    }

    /// Start Source construction on this process's original MM stream. The producer must
    /// retain its query Reply, checked allocation and Buffer until the same request completes.
    /// Source operations do not prepare an anonymous backing change or alter the allocator.
    pub fn begin_source_factory(
        &mut self,
        request: impl FnOnce(MmSystemMemoryRequestId) -> MmSourceFactoryRequest,
    ) -> Result<(), Error> {
        if !matches!(&self.storage, Storage::Active(heap) if heap.pending_change().is_none()) {
            return Err(Error::WrongPhase);
        }
        let id = self.memory.next_request_id().map_err(Error::Memory)?;
        self.memory
            .begin(Request::SourceFactory(request(id)))
            .map_err(Error::Memory)
    }

    /// Ordinary frames share the original allocator's MM request stream and pending Invocation.
    pub fn begin_ordinary(
        &mut self,
        request: impl FnOnce(MmSystemMemoryRequestId) -> shared::memory_service::MmOrdinaryRequest,
    ) -> Result<(), Error> {
        if !matches!(&self.storage,Storage::Active(heap) if heap.pending_change().is_none()) {
            return Err(Error::WrongPhase);
        }
        let id = self.memory.next_request_id().map_err(Error::Memory)?;
        self.memory
            .begin(Request::Ordinary(request(id)))
            .map_err(Error::Memory)
    }

    /// The authenticated query binding is active, and both the MM stream and local backing
    /// transition are idle. This observation alone does not classify an allocation failure.
    pub fn query_is_quiescent(&self) -> bool {
        self.query_is_active()
            && self.memory.pending_request().is_none()
            && matches!(&self.storage, Storage::Active(heap) if heap.pending_change().is_none())
    }

    pub fn query_is_active(&self) -> bool {
        self.memory.outer_deadline().is_some()
    }

    /// Retire the exact ordinary frame only before any Start could reach MM. A failed local
    /// snapshot Close or an unknown Start preserves the request; the ID is never reused.
    ///
    /// # Safety
    /// The same executor and payload lifetime contract as [`Self::poll_with`] applies.
    pub unsafe fn retire_unstarted_ordinary_with(
        &mut self,
        expected: Request,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<bool, Error> {
        if !matches!(expected, Request::Ordinary(_))
            || !matches!(&self.storage, Storage::Active(heap) if heap.pending_change().is_none())
        {
            return Ok(false);
        }
        self.memory
            .retire_never_started_with(expected, execute)
            .map_err(Error::Memory)
    }

    /// Retire a guarded query's exact never-started backing request. Earlier success or
    /// ambiguity, a mismatched change, or failed snapshot Close preserves both owners.
    /// No MM Decommit/Release is issued, and the consumed request ID is never reused.
    ///
    /// # Safety
    /// The same executor and payload lifetime contract as [`Self::poll_with`] applies.
    pub unsafe fn retire_unstarted_query_with(
        &mut self,
        expected: Request,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<bool, Error> {
        if !self.memory.has_query_guard() || self.memory.pending_request() != Some(expected) {
            return Ok(false);
        }
        let (reservation, requested, action) = match expected {
            Request::CommitAnonymous {
                reservation, range, ..
            } => (reservation, range, BackingAction::Commit),
            Request::DecommitAnonymous {
                reservation, range, ..
            } => (reservation, range, BackingAction::Decommit),
            _ => return Ok(false),
        };
        let change = self.active()?.pending_change().ok_or(Error::WrongPhase)?;
        if self.reservation != Some(reservation)
            || range(change) != requested
            || change.action() != action
        {
            return Err(Error::WrongPhase);
        }
        if !self
            .memory
            .retire_never_started_with(expected, execute)
            .map_err(Error::Memory)?
        {
            return Ok(false);
        }
        // SAFETY: the entire exact request never reached MM, its owned snapshot is closed,
        // and the sole allocator's unchanged pending token was checked before retirement.
        unsafe { self.active()?.abort_backing_change(change) }.map_err(Error::Allocator)?;
        Ok(true)
    }
    /// The most recent memory-client poll step; driven-heap exhaustion diagnostics only.
    pub fn last_step(&self) -> u32 {
        self.memory.last_step()
    }
    /// The phase the most recent step-3 poll entered; driven-heap exhaustion diagnostics only.
    pub fn last_phase(&self) -> u32 {
        self.memory.last_phase()
    }
    pub fn committed_bytes(&self) -> usize {
        match &self.storage {
            Storage::Active(heap) => heap.committed_bytes(),
            _ => 0,
        }
    }
    pub fn stats(&self) -> Stats {
        match &self.storage {
            Storage::Active(heap) => heap.stats(),
            _ => Stats::default(),
        }
    }
    pub fn is_released(&self) -> bool {
        matches!(self.storage, Storage::Released)
    }

    #[cfg(target_os = "scriptos")]
    pub fn poll(&mut self) -> Result<Progress, Error> {
        // SAFETY: the unsafe constructor binds the actual C4 provider and wired control
        // storage. The allocator keeps affected pages empty or quarantined through Pending and
        // unknown outcomes; it exposes newly mapped payload only after a completed transition.
        unsafe {
            self.poll_with(&mut |call| {
                // SAFETY: the serialized MM request owns its wired control and result storage.
                crate::trap::invoke(call)
            })
        }
    }

    /// Finish one already decoded definitive terminal by closing its owned Invocation.
    /// `None` performs no call; a failed Close retains the original request and backing state.
    ///
    /// # Safety
    /// The same executor, mapping and payload lifetime contract as [`Self::poll_with`] applies.
    pub unsafe fn finish_terminal_with(
        &mut self,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Option<Result<Progress, Error>> {
        if !self.memory.terminal_reply_pending() {
            return None;
        }
        Some(unsafe { self.poll_with(execute) })
    }

    /// Close only the retained transport after a poisoned ordinary frame. This cannot enter
    /// Clock, Snapshot or Start, infer Move custody, or make the original stream usable again.
    ///
    /// # Safety
    /// The same executor and payload lifetime contract as [`Self::poll_with`] applies.
    pub unsafe fn finish_ordinary_failure_with(
        &mut self,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Option<Result<Progress, Error>> {
        if !self.memory.ordinary_failure_cleanup_pending() {
            return None;
        }
        Some(unsafe { self.poll_with(execute) })
    }

    /// # Safety
    /// Execute the exact syscall with its real memory effects. Test executors must provide
    /// equivalent mapped storage: forged Commit success would expose inaccessible payload.
    pub unsafe fn poll_with(
        &mut self,
        execute: &mut impl FnMut(TrapCall) -> Result<KernelCallSuccess, KernelCallError>,
    ) -> Result<Progress, Error> {
        let progress = self.memory.poll_with(execute).map_err(Error::Memory)?;
        let Progress::Completed { request, reply } = progress else {
            return Ok(progress);
        };
        match (request, reply) {
            (Request::SourceFactory(_), Reply::SourceFactory { .. })
            | (Request::Ordinary(_), Reply::Ordinary { .. })
            | (Request::Ordinary(_), Reply::OrdinaryPrepared { .. }) => {
                if !matches!(&self.storage, Storage::Active(heap) if heap.pending_change().is_none())
                {
                    return Err(Error::WrongPhase);
                }
            }
            (Request::AcquireBulkBufferWindow { .. }, Reply::BulkBufferWindow { .. }) => {
                if !matches!(&self.storage, Storage::Active(heap) if heap.pending_change().is_none())
                {
                    return Err(Error::WrongPhase);
                }
            }
            (Request::ReserveAnonymous { .. }, Reply::Reserved { reservation, gva }) => {
                let Storage::Unreserved(pages) =
                    core::mem::replace(&mut self.storage, Storage::Invalid)
                else {
                    return Err(Error::WrongPhase);
                };
                self.reservation = Some(reservation);
                let heap = Heap::new_reserved(
                    gva as *mut u8,
                    self.spec.length() as usize,
                    pages,
                    self.owner,
                    self.seed,
                )
                .map_err(Error::Allocator)?;
                self.storage = Storage::Active(heap);
            }
            (
                Request::CommitAnonymous {
                    range: requested, ..
                },
                Reply::Committed { .. },
            )
            | (
                Request::DecommitAnonymous {
                    range: requested, ..
                },
                Reply::Decommitted { .. },
            ) => {
                let heap = self.active()?;
                let change = heap.pending_change().ok_or(Error::WrongPhase)?;
                if range(change) != requested
                    || (change.action() == BackingAction::Commit)
                        != matches!(request, Request::CommitAnonymous { .. })
                {
                    return Err(Error::WrongPhase);
                }
                heap.finish_backing_change(change)
                    .map_err(Error::Allocator)?;
            }
            (
                Request::CommitAnonymous {
                    range: requested, ..
                }
                | Request::DecommitAnonymous {
                    range: requested, ..
                },
                Reply::Failed(_),
            ) => {
                let heap = self.active()?;
                let change = heap.pending_change().ok_or(Error::WrongPhase)?;
                if range(change) != requested
                    || (change.action() == BackingAction::Commit)
                        != matches!(request, Request::CommitAnonymous { .. })
                {
                    return Err(Error::WrongPhase);
                }
                heap.abort_backing_change(change)
                    .map_err(Error::Allocator)?;
            }
            (Request::ReleaseAnonymous { .. }, Reply::Released { .. }) => {
                if !self.active()?.can_release() {
                    return Err(Error::WrongPhase);
                }
                self.storage = Storage::Released;
                self.reservation = None;
            }
            (_, Reply::Failed(_)) => {}
            _ => return Err(Error::WrongPhase),
        }
        Ok(progress)
    }

    fn active(&mut self) -> Result<&mut Heap<'a>, Error> {
        match &mut self.storage {
            Storage::Active(heap) => Ok(heap),
            _ => Err(Error::WrongPhase),
        }
    }
}

fn range(change: BackingChange) -> MmAnonymousPageRange {
    // Every core selector is bounded by 64 allocator pages; MM ranges use 4 KiB pages.
    MmAnonymousPageRange::new(
        (change.first_page() * (PAGE / 4096)) as u64,
        (change.page_count() * (PAGE / 4096)) as u64,
    )
    .unwrap()
}

#[cfg(test)]
mod tests;
