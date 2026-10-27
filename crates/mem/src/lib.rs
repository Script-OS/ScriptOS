//! D122 page-local Native allocator core. No OS backing authority and no `alloc`.
//! Caller arenas serve host/bootstrap; `runtime-native::heap` owns the C4 MM slow path.
#![no_std]
#[cfg(test)]
mod backing_tests;
mod page;
use core::{alloc::Layout, ptr::NonNull};
pub use page::Page;
use page::{LARGE, SMALL, TAIL, UNUSED};

/// Tuning profile, not ABI. Every allocation page is aligned to this size.
pub const PAGE: usize = 32 * 1024;
pub const MAX_PAGES: usize = 128;
pub const SIZE_CLASSES: [u16; 23] = [
    16, 32, 48, 64, 80, 96, 128, 192, 256, 384, 512, 768, 1024, 1536, 2048, 3072, 4096, 6144, 8192,
    12288, 16384, 24576, 32768,
];
pub const MAX_CLASS: usize = SIZE_CLASSES[SIZE_CLASSES.len() - 1] as usize;
const CLASSES: usize = SIZE_CLASSES.len();

/// Runtime-local ownership identity; never a transferable capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner {
    pub thread: u64,
    pub epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidArena,
    InvalidOwner,
    InvalidSize,
    InvalidPointer,
    Corrupt,
    Exhausted,
    GenerationExhausted,
    BackingPending,
    BackingUnavailable,
    InvalidRange,
    NotEmpty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackingAction {
    Commit,
    Decommit,
}

/// An exact, single-use selector for one external backing transition.
/// This value carries identity, but is not an MM capability or authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackingChange {
    base: usize,
    seed: u64,
    owner: Owner,
    epoch: u64,
    first_page: usize,
    page_count: usize,
    action: BackingAction,
}

impl BackingChange {
    pub fn first_page(&self) -> usize {
        self.first_page
    }
    pub fn page_count(&self) -> usize {
        self.page_count
    }
    pub fn range(&self) -> (usize, usize) {
        (self.first_page, self.page_count)
    }
    pub fn action(&self) -> BackingAction {
        self.action
    }
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
}

/// Payload accounting. Remote frees remain charged until the owner collects them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub requested_bytes: usize,
    pub allocated_bytes: usize,
    pub peak_requested_bytes: usize,
    pub peak_allocated_bytes: usize,
    pub live_blocks: usize,
}

/// One serial owner frontend over a reserved/committed arena and independent control storage.
/// All three lists exist; cross-thread publication races/ownership takeover are H5.
pub struct Heap<'a> {
    base: NonNull<u8>,
    pages: &'a mut [Page],
    owner: Owner,
    seed: u64,
    available: [u128; CLASSES],
    full: [u128; CLASSES],
    empty_retained: [u128; CLASSES],
    free_pages: u128,
    full_cursor: [usize; CLASSES],
    stats: Stats,
    committed_pages: u128,
    pending: Option<BackingChange>,
    backing_epoch: u64,
}

impl<'a> Heap<'a> {
    fn page_mask(count: usize) -> u128 {
        if count == MAX_PAGES {
            u128::MAX
        } else {
            (1u128 << count) - 1
        }
    }

    fn range_mask(&self, first_page: usize, page_count: usize) -> Result<u128, Error> {
        if page_count == 0 || page_count > MAX_PAGES {
            return Err(Error::InvalidRange);
        }
        let end = first_page
            .checked_add(page_count)
            .ok_or(Error::InvalidRange)?;
        if end > self.pages.len() {
            return Err(Error::InvalidRange);
        }
        Ok(Self::page_mask(page_count) << first_page)
    }

    fn is_quarantined(&self, index: usize) -> bool {
        self.pending
            .map(|change| {
                index >= change.first_page && index < change.first_page + change.page_count
            })
            .unwrap_or(false)
    }

    fn next_backing_epoch(&mut self) -> Result<u64, Error> {
        let next = self
            .backing_epoch
            .checked_add(1)
            .ok_or(Error::GenerationExhausted)?;
        self.backing_epoch = next;
        Ok(next)
    }

    fn make_change(
        &mut self,
        first_page: usize,
        page_count: usize,
        action: BackingAction,
    ) -> Result<BackingChange, Error> {
        let epoch = self.next_backing_epoch()?;
        Ok(BackingChange {
            base: self.base.as_ptr() as usize,
            seed: self.seed,
            owner: self.owner,
            epoch,
            first_page,
            page_count,
            action,
        })
    }

    fn exact_pending(&self, change: BackingChange) -> Result<(), Error> {
        match self.pending {
            Some(expected) if expected == change => Ok(()),
            Some(_) => Err(Error::InvalidRange),
            None => Err(Error::BackingPending),
        }
    }

    /// Prepare an external commit. No arena bytes are accessed or changed.
    pub fn prepare_commit(
        &mut self,
        first_page: usize,
        page_count: usize,
    ) -> Result<BackingChange, Error> {
        if self.pending.is_some() {
            return Err(Error::BackingPending);
        }
        let mask = self.range_mask(first_page, page_count)?;
        if self.committed_pages & mask != 0 {
            return Err(Error::BackingUnavailable);
        }
        for index in first_page..first_page + page_count {
            if !self.pages[index].releasable_empty() {
                return Err(Error::Corrupt);
            }
        }
        let change = self.make_change(first_page, page_count, BackingAction::Commit)?;
        self.pending = Some(change);
        Ok(change)
    }

    /// Prepare an external decommit. Remote publications must first be
    /// collected by the bounded `collect_remote` maintenance route.
    pub fn prepare_decommit(
        &mut self,
        first_page: usize,
        page_count: usize,
    ) -> Result<BackingChange, Error> {
        if self.pending.is_some() {
            return Err(Error::BackingPending);
        }
        let mask = self.range_mask(first_page, page_count)?;
        if self.committed_pages & mask != mask {
            return Err(Error::BackingUnavailable);
        }
        // Validate every descriptor before changing any queue state. This is
        // intentionally a whole-range preflight, including later pages.
        for index in first_page..first_page + page_count {
            let page = &self.pages[index];
            if page.kind == SMALL {
                self.check_page(index)?;
                if page.has_remote() {
                    return Err(Error::NotEmpty);
                }
                if !page.empty() {
                    return Err(Error::NotEmpty);
                }
                let bit = 1u128 << index;
                if self.free_pages & bit == 0
                    || self.empty_retained[page.class] & bit == 0
                    || self.available[page.class] & bit != 0
                    || self.full[page.class] & bit != 0
                {
                    return Err(Error::Corrupt);
                }
            } else if page.kind == UNUSED {
                if !page.releasable_empty() || self.free_pages & (1u128 << index) == 0 {
                    return Err(Error::Corrupt);
                }
            } else {
                // A large head or tail occupies at least one selected page.
                return Err(Error::NotEmpty);
            }
        }
        let change = self.make_change(first_page, page_count, BackingAction::Decommit)?;
        // Keep commitment and descriptor/list data intact until finish, while
        // making the range unavailable to every allocator route.
        for index in first_page..first_page + page_count {
            self.detach(index);
        }
        self.pending = Some(change);
        Ok(change)
    }

    /// Prepare at most `max_pages` contiguous empty committed pages for explicit maintenance.
    /// `max_pages` must be within the fixed arena bound. Live and remote-pending pages never
    /// enter `free_pages`; the exact range still passes the same descriptor preflight and
    /// quarantine as `prepare_decommit`.
    pub fn prepare_empty_decommit(
        &mut self,
        max_pages: usize,
    ) -> Result<Option<BackingChange>, Error> {
        if max_pages == 0 || max_pages > MAX_PAGES {
            return Err(Error::InvalidRange);
        }
        if self.pending.is_some() {
            return Err(Error::BackingPending);
        }
        let empty = self.free_pages & self.committed_pages;
        if empty == 0 {
            return Ok(None);
        }
        let first = empty.trailing_zeros() as usize;
        let count = core::cmp::min((empty >> first).trailing_ones() as usize, max_pages);
        self.prepare_decommit(first, count).map(Some)
    }

    /// # Safety
    /// The caller must have applied the exact external MM terminal result for
    /// this change and must pass the exact value returned by preparation.
    pub unsafe fn finish_backing_change(&mut self, change: BackingChange) -> Result<(), Error> {
        self.exact_pending(change)?;
        let mask = self.range_mask(change.first_page, change.page_count)?;
        match change.action {
            BackingAction::Commit => {
                self.committed_pages |= mask;
                self.free_pages |= mask;
            }
            BackingAction::Decommit => {
                for index in change.first_page..change.first_page + change.page_count {
                    self.pages[index].clear_preserve_generation();
                }
                self.committed_pages &= !mask;
                self.free_pages &= !mask;
            }
        }
        self.pending = None;
        Ok(())
    }

    /// # Safety
    /// The caller must have observed an exact external MM rejection or proved that the
    /// entire request never started externally, and must pass the exact prepared value.
    pub unsafe fn abort_backing_change(&mut self, change: BackingChange) -> Result<(), Error> {
        self.exact_pending(change)?;
        let mask = self.range_mask(change.first_page, change.page_count)?;
        self.pending = None;
        if change.action == BackingAction::Decommit {
            // The descriptors were preserved, so reclassifying them restores
            // the exact reusable queues without touching the arena payload.
            for index in change.first_page..change.first_page + change.page_count {
                if self.pages[index].kind == UNUSED {
                    self.free_pages |= 1u128 << index;
                } else {
                    self.refresh(index);
                }
            }
        } else {
            self.committed_pages &= !mask;
            self.free_pages &= !mask;
        }
        Ok(())
    }

    /// Prepare the first contiguous uncommitted run that could complete an
    /// allocation of `size`. The caller may finish it and retry allocation.
    pub fn prepare_allocation_commit(&mut self, size: usize) -> Result<BackingChange, Error> {
        if self.pending.is_some() {
            return Err(Error::BackingPending);
        }
        if size == 0 {
            return Err(Error::InvalidSize);
        }
        let count = size.checked_add(PAGE - 1).ok_or(Error::InvalidSize)? / PAGE;
        if count == 0 || count > self.pages.len() {
            return Err(Error::Exhausted);
        }
        let all = Self::page_mask(self.pages.len());
        let uncommitted = all & !self.committed_pages;
        let candidates = self.free_pages | uncommitted;
        let mut start = 0;
        while start + count <= self.pages.len() {
            let span_mask = Self::page_mask(count) << start;
            if candidates & span_mask == span_mask {
                let mut run = start;
                while run < start + count && self.committed_pages & (1u128 << run) != 0 {
                    run += 1;
                }
                if run < start + count {
                    let run_start = run;
                    while run < start + count && self.committed_pages & (1u128 << run) == 0 {
                        run += 1;
                    }
                    return self.prepare_commit(run_start, run - run_start);
                }
            }
            start += 1;
        }
        Err(Error::BackingUnavailable)
    }
    /// # Safety
    /// `base..base+len` must be exclusively owned, committed writable storage for
    /// this heap's lifetime. Both `pages` and the Heap itself must live outside
    /// that range. Construction performs no mapping/commitment or allocation.
    /// When rebuilding a heap at the same address, `seed` must be fresh for that
    /// incarnation: a previous backing selector must never identify the new heap.
    pub unsafe fn new(
        base: *mut u8,
        len: usize,
        pages: &'a mut [Page],
        owner: Owner,
        seed: u64,
    ) -> Result<Self, Error> {
        Self::new_with_commitment(base, len, pages, owner, seed, true)
    }
    /// # Safety
    /// The address range must be exclusively reserved for this heap's lifetime,
    /// with the same independent control storage and fresh seed as [`Heap::new`].
    /// The arena pages start uncommitted and must be externally committed before
    /// `finish_backing_change` exposes them to this allocator.
    pub unsafe fn new_reserved(
        base: *mut u8,
        len: usize,
        pages: &'a mut [Page],
        owner: Owner,
        seed: u64,
    ) -> Result<Self, Error> {
        Self::new_with_commitment(base, len, pages, owner, seed, false)
    }
    unsafe fn new_with_commitment(
        base: *mut u8,
        len: usize,
        pages: &'a mut [Page],
        owner: Owner,
        seed: u64,
        committed: bool,
    ) -> Result<Self, Error> {
        if owner.thread == 0 || owner.epoch == 0 || seed == 0 {
            return Err(Error::InvalidOwner);
        }
        let base = NonNull::new(base).ok_or(Error::InvalidArena)?;
        let start = base.as_ptr() as usize;
        let end = start.checked_add(len).ok_or(Error::InvalidArena)?;
        let control = pages.as_ptr() as usize;
        let control_end = control
            .checked_add(core::mem::size_of_val(pages))
            .ok_or(Error::InvalidArena)?;
        if start % PAGE != 0
            || len % PAGE != 0
            || pages.is_empty()
            || pages.len() > MAX_PAGES
            || len / PAGE != pages.len()
            || (start < control_end && control < end)
        {
            return Err(Error::InvalidArena);
        }
        for p in pages.iter_mut() {
            *p = Page::EMPTY;
        }
        let page_mask = Self::page_mask(pages.len());
        let committed_pages = if committed { page_mask } else { 0 };
        let free_pages = committed_pages;
        Ok(Self {
            base,
            pages,
            owner,
            seed,
            available: [0; CLASSES],
            full: [0; CLASSES],
            empty_retained: [0; CLASSES],
            free_pages,
            full_cursor: [0; CLASSES],
            stats: Stats::default(),
            committed_pages,
            pending: None,
            backing_epoch: 0,
        })
    }
    pub fn stats(&self) -> Stats {
        self.stats
    }
    pub fn page_count(&self) -> usize {
        self.pages.len()
    }
    /// Retained/unassigned whole pages; not an MM commitment statistic.
    pub fn remaining(&self) -> usize {
        self.free_pages.count_ones() as usize * PAGE
    }
    /// Locally confirmed backing, not a system quota ledger. Unknown Commit can
    /// already be charged at MM; unknown Decommit retains this prior observation.
    pub fn committed_bytes(&self) -> usize {
        self.committed_pages.count_ones() as usize * PAGE
    }
    pub fn pending_change(&self) -> Option<BackingChange> {
        self.pending
    }
    pub fn can_release(&self) -> bool {
        self.pending.is_none()
            && self.committed_pages == 0
            && self.free_pages == 0
            && self.available.iter().all(|&mask| mask == 0)
            && self.full.iter().all(|&mask| mask == 0)
            && self.empty_retained.iter().all(|&mask| mask == 0)
            && self.stats.live_blocks == 0
            && self.stats.requested_bytes == 0
            && self.stats.allocated_bytes == 0
            && self.pages.iter().all(|p| p.releasable_empty())
    }
    pub fn alloc(&mut self, size: usize) -> Result<NonNull<u8>, Error> {
        let layout = Layout::from_size_align(size, 1).map_err(|_| Error::InvalidSize)?;
        self.alloc_layout(layout)
    }
    /// Allocate an uninitialized block with the requested size and alignment. Alignment is
    /// supported through [`PAGE`]; zero-sized layouts are rejected. Padding is charged only to
    /// allocated bytes, while requested bytes retain the original layout size.
    pub fn alloc_layout(&mut self, layout: Layout) -> Result<NonNull<u8>, Error> {
        if layout.size() == 0 || layout.align() > PAGE {
            return Err(Error::InvalidSize);
        }
        let size = layout.size();
        let (offset, capacity) = if let Some(class) = SIZE_CLASSES.iter().position(|&n| {
            let capacity = n as usize;
            capacity >= size && capacity % layout.align() == 0
        }) {
            let index = self.select_small(class)?;
            self.check_page(index)?;
            self.collect_remote(index)?;
            let base = unsafe { self.base.as_ptr().add(index * PAGE) };
            let slot = unsafe { self.pages[index].allocate(base, size)? };
            self.refresh(index);
            (index * PAGE + slot, SIZE_CLASSES[class] as usize)
        } else {
            self.allocate_large(size)?
        };
        self.stats.requested_bytes += size;
        self.stats.allocated_bytes += capacity;
        self.stats.live_blocks += 1;
        self.stats.peak_requested_bytes = self
            .stats
            .peak_requested_bytes
            .max(self.stats.requested_bytes);
        self.stats.peak_allocated_bytes = self
            .stats
            .peak_allocated_bytes
            .max(self.stats.allocated_bytes);
        Ok(unsafe { NonNull::new_unchecked(self.base.as_ptr().add(offset)) })
    }
    /// # Safety
    /// For a live allocation, own it exclusively and stop using it after success.
    /// Foreign/interior and duplicate frees return an error. Raw pointers cannot
    /// identify stale ABA after the same address is reused.
    pub unsafe fn dealloc(&mut self, pointer: NonNull<u8>) -> Result<(), Error> {
        self.dealloc_from(pointer, self.owner)
    }
    /// Serial H2 routing seam: another owner only publishes to the atomic remote
    /// list. The owner updates queues/accounting when it collects that list.
    /// # Safety
    /// Same as `dealloc`; `caller` must be the runtime's actual identity. This
    /// method does not permit concurrent access to the Heap or descriptors.
    pub unsafe fn dealloc_from(
        &mut self,
        pointer: NonNull<u8>,
        caller: Owner,
    ) -> Result<(), Error> {
        if caller.thread == 0
            || caller.epoch == 0
            || (caller.thread == self.owner.thread && caller != self.owner)
        {
            return Err(Error::InvalidOwner);
        }
        let offset = (pointer.as_ptr() as usize)
            .checked_sub(self.base.as_ptr() as usize)
            .ok_or(Error::InvalidPointer)?;
        if offset >= self.pages.len() * PAGE {
            return Err(Error::InvalidPointer);
        }
        let index = offset / PAGE;
        self.access_page(index)?;
        self.check_page(index)?;
        if self.pages[index].kind == LARGE {
            if offset % PAGE != 0 {
                return Err(Error::InvalidPointer);
            }
            if caller != self.owner {
                return Err(Error::InvalidOwner);
            }
            return self.free_large(index);
        }
        if self.pages[index].kind != SMALL {
            return Err(Error::InvalidPointer);
        }
        let slot = self.pages[index].live_slot(offset % PAGE)?;
        let base = self.base.as_ptr().add(index * PAGE);
        if caller != self.owner {
            return self.pages[index].free_remote(base, slot);
        }
        let requested = self.pages[index].free_local(base, slot)?;
        self.subtract(requested, SIZE_CLASSES[self.pages[index].class] as usize);
        self.refresh(index);
        Ok(())
    }
    /// Bounded owner maintenance: at most 32 remote entries from one exact page.
    pub fn collect_remote(&mut self, index: usize) -> Result<usize, Error> {
        self.access_page(index)?;
        self.check_page(index)?;
        if self.pages[index].kind != SMALL {
            return Err(Error::InvalidPointer);
        }
        let base = unsafe { self.base.as_ptr().add(index * PAGE) };
        let mut count = 0;
        for _ in 0..page::CADENCE {
            let Some(requested) = (unsafe { self.pages[index].collect_one(base)? }) else {
                break;
            };
            self.subtract(requested, SIZE_CLASSES[self.pages[index].class] as usize);
            count += 1;
        }
        self.refresh(index);
        Ok(count)
    }
    fn subtract(&mut self, requested: usize, capacity: usize) {
        self.stats.requested_bytes -= requested;
        self.stats.allocated_bytes -= capacity;
        self.stats.live_blocks -= 1;
    }
    fn cookie(&self, index: usize) -> u64 {
        let p = &self.pages[index];
        (self.seed
            ^ p.generation.wrapping_mul(0x9e3779b97f4a7c15)
            ^ (index as u64).rotate_left(29)
            ^ (p.kind as u64).rotate_left(3)
            ^ (p.class as u64).rotate_left(19)
            ^ (p.span as u64).rotate_left(37)
            ^ (p.large_requested as u64).rotate_left(5)
            ^ self.owner.thread.rotate_left(11)
            ^ self.owner.epoch.rotate_left(43))
            | 1
    }
    fn check_page(&self, index: usize) -> Result<(), Error> {
        let p = self.pages.get(index).ok_or(Error::InvalidPointer)?;
        if p.kind == UNUSED {
            return Err(Error::InvalidPointer);
        }
        if p.owner != self.owner
            || p.generation == 0
            || p.cookie != self.cookie(index)
            || (p.kind == SMALL && p.class >= CLASSES)
        {
            return Err(Error::Corrupt);
        }
        Ok(())
    }
    fn detach(&mut self, index: usize) {
        let bit = !(1u128 << index);
        if self.pages[index].kind == SMALL && self.pages[index].class < CLASSES {
            let class = self.pages[index].class;
            self.available[class] &= bit;
            self.full[class] &= bit;
            self.empty_retained[class] &= bit;
        }
        self.free_pages &= bit;
    }
    fn assign(&mut self, index: usize, kind: u8, class: usize) -> Result<(), Error> {
        self.access_page(index)?;
        let generation = self.prepare_reuse(index)?;
        self.detach(index);
        let p = &mut self.pages[index];
        p.clear();
        p.kind = kind;
        p.class = class;
        p.owner = self.owner;
        p.generation = generation;
        self.pages[index].cookie = self.cookie(index);
        Ok(())
    }
    fn prepare_reuse(&self, index: usize) -> Result<u64, Error> {
        self.access_page(index)?;
        let p = &self.pages[index];
        if p.kind == SMALL {
            self.check_page(index)?;
        } else if p.kind != UNUSED {
            return Err(Error::Corrupt);
        }
        if !p.empty() || p.span != 0 || p.large_requested != 0 {
            return Err(Error::Corrupt);
        }
        p.generation
            .checked_add(1)
            .ok_or(Error::GenerationExhausted)
    }
    fn refresh(&mut self, index: usize) {
        if !self.is_committed(index) || self.is_quarantined(index) {
            self.detach(index);
            return;
        }
        let class = self.pages[index].class;
        if class >= CLASSES {
            self.detach(index);
            return;
        }
        self.detach(index);
        let bit = 1u128 << index;
        if self.pages[index].used == 0 && !self.pages[index].has_remote() {
            self.empty_retained[class] |= bit;
            self.free_pages |= bit;
        } else if self.pages[index].available() {
            self.available[class] |= bit;
        } else {
            self.full[class] |= bit;
        }
    }
    fn select_small(&mut self, class: usize) -> Result<usize, Error> {
        if self.available[class] != 0 {
            return Ok(self.available[class].trailing_zeros() as usize);
        }
        // At most two full candidates, rotated fairly. Concurrent frontend and
        // owner-exit scheduling are H5, not inferred from these serial queues.
        for _ in 0..2 {
            let mask = self.full[class];
            if mask == 0 {
                break;
            }
            let after = mask & (u128::MAX << self.full_cursor[class]);
            let index = (if after != 0 { after } else { mask }).trailing_zeros() as usize;
            self.full_cursor[class] = (index + 1) % MAX_PAGES;
            self.collect_remote(index)?;
            if self.available[class] != 0 {
                return Ok(self.available[class].trailing_zeros() as usize);
            }
        }
        let same_class = self.empty_retained[class];
        let mask = if same_class != 0 {
            same_class
        } else {
            self.free_pages
        };
        if mask == 0 {
            return Err(Error::Exhausted);
        }
        let index = mask.trailing_zeros() as usize;
        self.assign(index, SMALL, class)?;
        Ok(index)
    }
    fn allocate_large(&mut self, size: usize) -> Result<(usize, usize), Error> {
        let count = size.checked_add(PAGE - 1).ok_or(Error::InvalidSize)? / PAGE;
        if count == 0 || count > self.pages.len() {
            return Err(Error::Exhausted);
        }
        let mut starts = self.free_pages;
        for shift in 1..count {
            starts &= self.free_pages >> shift;
        }
        if starts == 0 {
            return Err(Error::Exhausted);
        }
        let index = starts.trailing_zeros() as usize;
        for i in index..index + count {
            self.prepare_reuse(i)?;
        }
        for i in index..index + count {
            self.assign(i, if i == index { LARGE } else { TAIL }, 0)?;
            self.pages[i].span = if i == index { count } else { index + 1 };
            self.pages[i].cookie = self.cookie(i);
        }
        self.pages[index].large_requested = size;
        self.pages[index].cookie = self.cookie(index);
        Ok((index * PAGE, count * PAGE))
    }
    fn free_large(&mut self, index: usize) -> Result<(), Error> {
        let count = self.pages[index].span;
        let end = index
            .checked_add(count)
            .filter(|&end| end <= self.pages.len())
            .ok_or(Error::Corrupt)?;
        if count == 0
            || self.pages[index].large_requested == 0
            || self.pages[index].large_requested > count * PAGE
        {
            return Err(Error::Corrupt);
        }
        for i in index + 1..end {
            self.check_page(i)?;
            if self.pages[i].kind != TAIL || self.pages[i].span != index + 1 {
                return Err(Error::Corrupt);
            }
        }
        self.subtract(self.pages[index].large_requested, count * PAGE);
        for i in index..end {
            self.pages[i].clear_preserve_generation();
            self.free_pages |= 1u128 << i;
        }
        Ok(())
    }

    fn is_committed(&self, index: usize) -> bool {
        index < self.pages.len() && self.committed_pages & (1u128 << index) != 0
    }

    fn access_page(&self, index: usize) -> Result<(), Error> {
        if index >= self.pages.len() {
            return Err(Error::InvalidPointer);
        }
        if self.is_quarantined(index) {
            return Err(Error::BackingPending);
        }
        if !self.is_committed(index) {
            return Err(Error::BackingUnavailable);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    fn with_heap(count: usize, run: impl FnOnce(&mut Heap<'_>)) {
        let mut storage = std::vec![0u8; (count + 1) * PAGE];
        let offset = (PAGE - storage.as_ptr() as usize % PAGE) % PAGE;
        let base = unsafe { storage.as_mut_ptr().add(offset) };
        let mut control: Vec<_> = (0..count).map(|_| Page::EMPTY).collect();
        let owner = Owner {
            thread: 9,
            epoch: 17,
        };
        let mut heap =
            unsafe { Heap::new(base, count * PAGE, &mut control, owner, 0x9123) }.unwrap();
        run(&mut heap);
    }

    #[test]
    fn full_remote_empty_and_retyped_queues_preserve_owner_generation() {
        with_heap(1, |heap| {
            let blocks: Vec<_> = (0..64).map(|_| heap.alloc(PAGE / 64).unwrap()).collect();
            let class = SIZE_CLASSES
                .iter()
                .position(|&n| n as usize == PAGE / 64)
                .unwrap();
            let generation = heap.pages[0].generation;
            let cookie = heap.pages[0].cookie;
            assert_eq!(heap.full[class], 1);
            assert_eq!(heap.available[class], 0);
            let other = Owner {
                thread: 10,
                epoch: 1,
            };
            for &p in &blocks {
                unsafe { heap.dealloc_from(p, other) }.unwrap();
            }
            assert_eq!(
                heap.full[class], 1,
                "publisher does not manipulate owner queues"
            );
            assert_eq!(heap.pages[0].owner, heap.owner);
            assert_eq!(heap.collect_remote(0), Ok(32));
            assert_eq!(heap.available[class], 1);
            assert_eq!(heap.remaining(), 0);
            assert_eq!(heap.collect_remote(0), Ok(32));
            assert_eq!(heap.empty_retained[class], 1);
            assert_eq!(heap.remaining(), PAGE);
            let live = heap.alloc(256).unwrap();
            assert_eq!(heap.pages[0].generation, generation + 1);
            assert_ne!(heap.pages[0].cookie, cookie);
            assert_eq!(heap.empty_retained[class], 0);
            assert_eq!(
                unsafe { heap.dealloc(*blocks.last().unwrap()) },
                Err(Error::InvalidPointer)
            );
            unsafe { heap.dealloc(live) }.unwrap();
        });
    }

    #[test]
    fn descriptor_identity_corruption_fails_before_alloc_or_free_effects() {
        with_heap(1, |heap| {
            let p = heap.alloc(32).unwrap();
            let stats = heap.stats();
            let class = heap.pages[0].class;
            heap.pages[0].class += 1;
            assert_eq!(heap.alloc(32), Err(Error::Corrupt));
            assert_eq!(unsafe { heap.dealloc(p) }, Err(Error::Corrupt));
            assert_eq!(heap.stats(), stats);
            heap.pages[0].class = class;
            heap.pages[0].owner.epoch += 1;
            assert_eq!(unsafe { heap.dealloc(p) }, Err(Error::Corrupt));
            heap.pages[0].owner = heap.owner;
            heap.pages[0].cookie ^= 2;
            assert_eq!(unsafe { heap.dealloc(p) }, Err(Error::Corrupt));
            heap.pages[0].cookie ^= 2;
            unsafe { heap.dealloc(p) }.unwrap();
        });
    }

    #[test]
    fn large_generation_overflow_and_tail_corruption_are_atomic() {
        with_heap(2, |heap| {
            heap.pages[1].generation = u64::MAX;
            assert_eq!(heap.alloc(PAGE + 1), Err(Error::GenerationExhausted));
            assert_eq!(heap.free_pages, 3);
            assert_eq!(heap.pages[0].kind, UNUSED);
            assert_eq!(heap.pages[0].generation, 0);
            heap.pages[1].generation = 0;
            let p = heap.alloc(PAGE + 1).unwrap();
            let stats = heap.stats();
            heap.pages[1].span += 1;
            assert_eq!(unsafe { heap.dealloc(p) }, Err(Error::Corrupt));
            assert_eq!(heap.stats(), stats);
            assert_eq!(heap.free_pages, 0);
            assert_eq!(heap.pages[0].kind, LARGE);
            heap.pages[1].span -= 1;
            unsafe { heap.dealloc(p) }.unwrap();
            assert_eq!(heap.remaining(), 2 * PAGE);
        });
    }

    #[test]
    fn large_reuse_validates_every_retained_page_before_any_change() {
        with_heap(2, |heap| {
            let a = heap.alloc(256).unwrap();
            let b = heap.alloc(512).unwrap();
            unsafe { heap.dealloc(a) }.unwrap();
            unsafe { heap.dealloc(b) }.unwrap();
            let generation = heap.pages[0].generation;
            let cookie = heap.pages[0].cookie;
            heap.pages[1].cookie ^= 2;
            assert_eq!(heap.alloc(PAGE + 1), Err(Error::Corrupt));
            assert_eq!(heap.free_pages, 3);
            assert_eq!(heap.pages[0].kind, SMALL);
            assert_eq!(heap.pages[0].generation, generation);
            assert_eq!(heap.pages[0].cookie, cookie);
            assert_eq!(heap.stats().live_blocks, 0);
        });
    }
}
