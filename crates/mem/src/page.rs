use crate::{Error, Owner, PAGE, SIZE_CLASSES};
use core::sync::atomic::{AtomicU32, Ordering};

const SLOTS: usize = PAGE / 16;
const WORDS: usize = SLOTS / 64;
pub(crate) const CADENCE: usize = 32;
pub(crate) const UNUSED: u8 = 0;
pub(crate) const SMALL: u8 = 1;
pub(crate) const LARGE: u8 = 2;
pub(crate) const TAIL: u8 = 3;

/// Out-of-band control storage, never allocated from the heap it describes.
/// EMPTY is zero-filled so bootstrap storage requires no large init frame.
pub struct Page {
    pub(crate) kind: u8,
    pub(crate) class: usize,
    pub(crate) owner: Owner,
    pub(crate) generation: u64,
    pub(crate) cookie: u64,
    pub(crate) used: usize,
    pub(crate) span: usize,
    pub(crate) large_requested: usize,
    initialized: usize,
    allocation: u32,
    local: u32,
    remote: AtomicU32,
    live: [u64; WORDS],
    pending: [u64; WORDS],
    requested: [u16; SLOTS],
}

impl Page {
    pub const EMPTY: Self = Self {
        kind: UNUSED,
        class: 0,
        owner: Owner {
            thread: 0,
            epoch: 0,
        },
        generation: 0,
        cookie: 0,
        used: 0,
        span: 0,
        large_requested: 0,
        initialized: 0,
        allocation: 0,
        local: 0,
        remote: AtomicU32::new(0),
        live: [0; WORDS],
        pending: [0; WORDS],
        requested: [0; SLOTS],
    };
    pub(crate) fn clear(&mut self) {
        self.kind = UNUSED;
        self.used = 0;
        self.span = 0;
        self.large_requested = 0;
        self.initialized = 0;
        self.allocation = 0;
        self.local = 0;
        self.remote.store(0, Ordering::Relaxed);
        self.live.fill(0);
        self.pending.fill(0);
        self.requested.fill(0);
    }
    pub(crate) fn clear_preserve_generation(&mut self) {
        let generation = self.generation;
        *self = Self::EMPTY;
        self.generation = generation;
    }
    pub(crate) fn releasable_empty(&self) -> bool {
        self.kind == UNUSED
            && self.class == 0
            && self.owner
                == (Owner {
                    thread: 0,
                    epoch: 0,
                })
            && self.cookie == 0
            && self.used == 0
            && self.span == 0
            && self.large_requested == 0
            && self.initialized == 0
            && self.allocation == 0
            && self.local == 0
            && !self.has_remote()
            && self.live.iter().all(|&word| word == 0)
            && self.pending.iter().all(|&word| word == 0)
            && self.requested.iter().all(|&value| value == 0)
    }
    pub(crate) fn capacity(&self) -> usize {
        PAGE / SIZE_CLASSES[self.class] as usize
    }
    pub(crate) fn has_remote(&self) -> bool {
        self.remote.load(Ordering::Acquire) != 0
    }
    pub(crate) fn empty(&self) -> bool {
        self.used == 0
            && !self.has_remote()
            && self.live.iter().all(|&word| word == 0)
            && self.pending.iter().all(|&word| word == 0)
            && self.requested.iter().all(|&value| value == 0)
    }
    pub(crate) fn available(&self) -> bool {
        self.initialized < self.capacity()
            || self.allocation != 0
            || self.local != 0
            || self.has_remote()
    }
    fn is_live(&self, slot: usize) -> bool {
        self.live[slot / 64] & (1 << (slot % 64)) != 0
    }
    fn is_pending(&self, slot: usize) -> bool {
        self.pending[slot / 64] & (1 << (slot % 64)) != 0
    }
    fn set_live(&mut self, slot: usize, value: bool) {
        let bit = 1 << (slot % 64);
        if value {
            self.live[slot / 64] |= bit;
        } else {
            self.live[slot / 64] &= !bit;
        }
    }
    fn set_pending(&mut self, slot: usize, value: bool) {
        let bit = 1 << (slot % 64);
        if value {
            self.pending[slot / 64] |= bit;
        } else {
            self.pending[slot / 64] &= !bit;
        }
    }
    fn checked_id(&self, id: u32, remote: bool) -> Result<usize, Error> {
        let slot = id.checked_sub(1).ok_or(Error::Corrupt)? as usize;
        if slot >= self.initialized
            || slot >= self.capacity()
            || self.is_live(slot) != remote
            || self.is_pending(slot) != remote
            || (self.requested[slot] != 0) != remote
        {
            return Err(Error::Corrupt);
        }
        Ok(slot)
    }
    fn key(&self, slot: usize) -> u64 {
        self.cookie ^ (slot as u64).wrapping_mul(0x9e3779b97f4a7c15)
    }
    unsafe fn write_link(&self, base: *mut u8, slot: usize, next: u32) {
        let encoded = (next as u64).rotate_left(17) ^ self.key(slot);
        base.add(slot * SIZE_CLASSES[self.class] as usize)
            .cast::<u64>()
            .write(encoded);
    }
    unsafe fn next(&self, base: *mut u8, id: u32, remote: bool) -> Result<u32, Error> {
        let slot = self.checked_id(id, remote)?;
        let encoded = base
            .add(slot * SIZE_CLASSES[self.class] as usize)
            .cast::<u64>()
            .read();
        let next = u32::try_from((encoded ^ self.key(slot)).rotate_right(17))
            .map_err(|_| Error::Corrupt)?;
        if next != 0 {
            if next == id {
                return Err(Error::Corrupt);
            }
            self.checked_id(next, remote)?;
        }
        Ok(next)
    }
    pub(crate) fn live_slot(&self, offset: usize) -> Result<usize, Error> {
        let size = SIZE_CLASSES[self.class] as usize;
        if offset % size != 0 {
            return Err(Error::InvalidPointer);
        }
        let slot = offset / size;
        if slot >= self.initialized
            || slot >= self.capacity()
            || !self.is_live(slot)
            || self.is_pending(slot)
            || self.requested[slot] == 0
        {
            return Err(Error::InvalidPointer);
        }
        Ok(slot)
    }
    pub(crate) unsafe fn allocate(
        &mut self,
        base: *mut u8,
        requested: usize,
    ) -> Result<usize, Error> {
        if self.allocation == 0 {
            self.allocation = self.local;
            self.local = 0;
        }
        if self.allocation == 0 && self.initialized < self.capacity() {
            let end = (self.initialized + CADENCE).min(self.capacity());
            for slot in (self.initialized..end).rev() {
                self.write_link(base, slot, self.allocation);
                self.allocation = slot as u32 + 1;
            }
            self.initialized = end;
        }
        if self.allocation == 0 {
            return Err(Error::Exhausted);
        }
        let id = self.allocation;
        let next = self.next(base, id, false)?;
        let slot = id as usize - 1;
        self.allocation = next;
        self.set_live(slot, true);
        self.requested[slot] = requested as u16;
        self.used += 1;
        Ok(slot * SIZE_CLASSES[self.class] as usize)
    }
    pub(crate) unsafe fn free_local(&mut self, base: *mut u8, slot: usize) -> Result<usize, Error> {
        if self.local != 0 {
            self.checked_id(self.local, false)?;
        }
        let requested = self.requested[slot] as usize;
        self.set_live(slot, false);
        self.requested[slot] = 0;
        self.used -= 1;
        self.write_link(base, slot, self.local);
        self.local = slot as u32 + 1;
        Ok(requested)
    }
    /// Serial H2 seam: real release/CAS publication, not a concurrent frontend.
    /// H5 must close bitmap, owner-exit and purge races before sharing descriptors.
    pub(crate) unsafe fn free_remote(&mut self, base: *mut u8, slot: usize) -> Result<(), Error> {
        let head = self.remote.load(Ordering::Acquire);
        if head != 0 {
            self.checked_id(head, true)?;
        }
        self.write_link(base, slot, head);
        self.set_pending(slot, true);
        self.remote
            .compare_exchange(head, slot as u32 + 1, Ordering::Release, Ordering::Relaxed)
            .map_err(|_| Error::Corrupt)?;
        Ok(())
    }
    pub(crate) unsafe fn collect_one(&mut self, base: *mut u8) -> Result<Option<usize>, Error> {
        let head = self.remote.load(Ordering::Acquire);
        if head == 0 {
            return Ok(None);
        }
        let next = self.next(base, head, true)?;
        if self.local != 0 {
            self.checked_id(self.local, false)?;
        }
        self.remote
            .compare_exchange(head, next, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| Error::Corrupt)?;
        let slot = head as usize - 1;
        self.set_pending(slot, false);
        self.free_local(base, slot).map(Some)
    }
}
