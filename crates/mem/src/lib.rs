//! ScriptOS size-class heap (MEM-1).
//!
//! Inspired by mimalloc (size classes + per-class free lists + in-band
//! header) but **not a port**: `no_std`, no `alloc`, single-hart, caller
//! arena. MEM-7 coalesces adjacent large frees. MEM-8: 64 KiB pages
//! (small arenas stay one page). TLS shards remain later.
//!
//! MEM-2：16-byte header so user pointers are 16-aligned (`GlobalAlloc`).
//!
//! Architecture constraints: [`../README.md`](../README.md).

#![cfg_attr(not(test), no_std)]

use core::ptr::NonNull;

/// 16-byte header immediately before the user pointer.
///
/// ```text
/// [0..4]   size   u32  payload bytes (class size or large size)
/// [4]      class  u8   0..N-1 or CLASS_LARGE
/// [5]      magic  u8   MAGIC_LIVE / MAGIC_FREE
/// [6..16]  pad         keeps the user pointer 16-aligned
/// ```
const HEADER_SIZE: usize = 16;
const ALIGN: usize = 16;
const MAGIC_LIVE: u8 = 0xA5;
const MAGIC_FREE: u8 = 0x5A;
const CLASS_LARGE: u8 = 0xFF;

/// Small-object size classes (user payload, not including the header).
/// Subset of mimalloc's small bins — enough to replace hardcoded buffers
/// without a 64 KiB page heap.
pub const SIZE_CLASSES: [u16; 13] = [16, 32, 48, 64, 80, 96, 128, 192, 256, 384, 512, 768, 1024];

const N_CLASSES: usize = SIZE_CLASSES.len();

/// Largest size-class payload. Bigger requests go through the large path.
pub const MAX_CLASS: usize = SIZE_CLASSES[N_CLASSES - 1] as usize;

/// MEM-8 page size. Arenas smaller than this (tmpfs 8KiB) are one page.
pub const PAGE: usize = 64 * 1024;
const MAX_PAGES: usize = 32;

/// Size-class heap over a caller-owned arena.
///
/// Free-list nodes live in the payload of freed blocks (every class is
/// ≥16 bytes, so an 8-byte next pointer fits). Large objects use a
/// first-fit list (MEM-7 coalesces). MEM-8 recycles empty 64KiB pages.
pub struct Heap {
    base: *mut u8,
    cap: usize,
    /// Unified bump (single-page arenas only).
    bump: usize,
    /// Heads point at the **header**, not the user payload.
    free: [*mut u8; N_CLASSES],
    large: *mut u8,
    page_sz: usize,
    n_pages: usize,
    /// Class pages carved from the low end (split mode).
    virgin: usize,
    page_live: [u16; MAX_PAGES],
    page_bump: [u16; MAX_PAGES],
    page_free: u32,
    /// Bytes consumed from the high end (split mode large objects).
    large_used: usize,
    current: usize,
}

impl Heap {
    /// Wrap `arena[..len]`.
    ///
    /// # Safety
    /// `arena` must be 16-aligned, valid for `len` bytes, and exclusively
    /// owned for the lifetime of the `Heap`.
    pub unsafe fn new(arena: *mut u8, len: usize) -> Self {
        debug_assert!(!arena.is_null());
        debug_assert!((arena as usize) % ALIGN == 0);
        let page_sz = if len >= PAGE { PAGE } else { len.max(1) };
        let n_pages = (len / page_sz).min(MAX_PAGES).max(1);
        Self {
            base: arena,
            cap: len,
            bump: 0,
            free: [core::ptr::null_mut(); N_CLASSES],
            large: core::ptr::null_mut(),
            page_sz,
            n_pages,
            virgin: 0,
            page_live: [0; MAX_PAGES],
            page_bump: [0; MAX_PAGES],
            page_free: 0,
            large_used: 0,
            current: usize::MAX,
        }
    }

    fn split_mode(&self) -> bool {
        self.n_pages > 1
    }

    /// Bytes still sitting past the bump pointer (not counting freed slots).
    pub fn remaining(&self) -> usize {
        if self.split_mode() {
            self.cap
                .saturating_sub(self.virgin.saturating_mul(self.page_sz))
                .saturating_sub(self.large_used)
        } else {
            self.cap.saturating_sub(self.bump)
        }
    }

    /// Allocate `size` payload bytes. Size 0 → `None`.
    pub fn alloc(&mut self, size: usize) -> Option<NonNull<u8>> {
        if size == 0 {
            return None;
        }
        if let Some(idx) = class_for(size) {
            return self.alloc_class(idx);
        }
        self.alloc_large(align_up(size, ALIGN))
    }

    /// Return a pointer previously produced by [`alloc`](Self::alloc).
    ///
    /// Double-free and foreign pointers are no-ops (magic check).
    ///
    /// # Safety
    /// `ptr` must address a live block from this heap, or the call is a
    /// no-op. After a successful free the pointer is invalid.
    pub unsafe fn dealloc(&mut self, ptr: NonNull<u8>) {
        let hdr = match header_of(ptr.as_ptr()) {
            Some(h) => h,
            None => return,
        };
        if (*hdr).magic != MAGIC_LIVE {
            return;
        }
        (*hdr).magic = MAGIC_FREE;
        let block = hdr as *mut u8;
        let is_large = (*hdr).class == CLASS_LARGE;
        if is_large {
            write_next(block, self.large);
            self.large = block;
            self.coalesce_large();
        } else {
            let idx = (*hdr).class as usize;
            if idx >= N_CLASSES {
                return;
            }
            write_next(block, self.free[idx]);
            self.free[idx] = block;
        }
        if let Some(pg) = self.page_of(block) {
            if !self.split_mode() || !is_large {
                self.page_live[pg] = self.page_live[pg].saturating_sub(1);
                if self.page_live[pg] == 0 {
                    self.recycle_page(pg);
                }
            }
        }
    }

    fn alloc_class(&mut self, idx: usize) -> Option<NonNull<u8>> {
        let head = self.free[idx];
        if !head.is_null() {
            // SAFETY: head is a header we previously freed into this list.
            unsafe {
                self.free[idx] = read_next(head);
                (*header_ptr(head)).magic = MAGIC_LIVE;
                if let Some(pg) = self.page_of(head) {
                    self.page_live[pg] = self.page_live[pg].saturating_add(1);
                }
                return payload_of(head);
            }
        }
        let payload = SIZE_CLASSES[idx] as usize;
        let block = self.carve(HEADER_SIZE + payload)?;
        if let Some(pg) = self.page_of(block) {
            self.page_live[pg] = self.page_live[pg].saturating_add(1);
        }
        unsafe {
            write_header(block, payload as u32, idx as u8, MAGIC_LIVE);
            payload_of(block)
        }
    }

    fn alloc_large(&mut self, payload: usize) -> Option<NonNull<u8>> {
        // First-fit on the large free list. No split (MEM-7 coalesces on free).
        let mut prev: *mut u8 = core::ptr::null_mut();
        let mut cur = self.large;
        while !cur.is_null() {
            unsafe {
                let hdr = header_ptr(cur);
                let next = read_next(cur);
                if (*hdr).size as usize >= payload {
                    if prev.is_null() {
                        self.large = next;
                    } else {
                        write_next(prev, next);
                    }
                    (*hdr).magic = MAGIC_LIVE;
                    if !self.split_mode() {
                        if let Some(pg) = self.page_of(cur) {
                            self.page_live[pg] = self.page_live[pg].saturating_add(1);
                        }
                    }
                    return payload_of(cur);
                }
                prev = cur;
                cur = next;
            }
        }
        let block = if self.split_mode() {
            self.carve_large(HEADER_SIZE + payload)?
        } else {
            self.carve(HEADER_SIZE + payload)?
        };
        if !self.split_mode() {
            if let Some(pg) = self.page_of(block) {
                self.page_live[pg] = self.page_live[pg].saturating_add(1);
            }
        }
        unsafe {
            write_header(block, payload as u32, CLASS_LARGE, MAGIC_LIVE);
            payload_of(block)
        }
    }

    /// Merge address-adjacent large free blocks (MEM-7).
    /// `A.end == B.start` → A absorbs B's header + payload.
    fn coalesce_large(&mut self) {
        loop {
            let mut merged = false;
            let mut cur = self.large;
            while !cur.is_null() {
                let cur_size = unsafe { (*header_ptr(cur)).size as usize };
                let cur_end = (cur as usize).wrapping_add(HEADER_SIZE + cur_size);
                let mut other = self.large;
                while !other.is_null() {
                    if other != cur && other as usize == cur_end {
                        let other_size = unsafe { (*header_ptr(other)).size as usize };
                        self.unlink_large(other);
                        unsafe {
                            (*header_ptr(cur)).size = (cur_size + HEADER_SIZE + other_size) as u32;
                        }
                        merged = true;
                        break;
                    }
                    other = unsafe { read_next(other) };
                }
                if merged {
                    break;
                }
                cur = unsafe { read_next(cur) };
            }
            if !merged {
                break;
            }
        }
    }

    fn unlink_large(&mut self, target: *mut u8) {
        let mut prev: *mut u8 = core::ptr::null_mut();
        let mut cur = self.large;
        while !cur.is_null() {
            let next = unsafe { read_next(cur) };
            if cur == target {
                if prev.is_null() {
                    self.large = next;
                } else {
                    unsafe { write_next(prev, next) };
                }
                return;
            }
            prev = cur;
            cur = next;
        }
    }

    fn carve(&mut self, need: usize) -> Option<*mut u8> {
        let need = align_up(need, ALIGN);
        if !self.split_mode() {
            return self.bump_unified(need);
        }
        if let Some(pg) = self.try_current(need) {
            return Some(pg);
        }
        let i = self.take_page()?;
        self.current = i;
        self.try_current(need)
    }

    fn bump_unified(&mut self, need: usize) -> Option<*mut u8> {
        if self.virgin == 0 {
            self.virgin = 1;
            self.current = 0;
        }
        let start = align_up(self.bump, ALIGN);
        let end = start.checked_add(need)?;
        if end > self.cap {
            return None;
        }
        self.bump = end;
        self.page_bump[0] = end.min(u16::MAX as usize) as u16;
        // SAFETY: start..end sits inside the caller arena.
        Some(unsafe { self.base.add(start) })
    }

    fn try_current(&mut self, need: usize) -> Option<*mut u8> {
        let i = self.current;
        if i >= self.n_pages {
            return None;
        }
        let start = align_up(self.page_bump[i] as usize, ALIGN);
        let end = start.checked_add(need)?;
        if end > self.page_sz {
            return None;
        }
        self.page_bump[i] = end as u16;
        // SAFETY: page i was carved from the arena.
        Some(unsafe { self.base.add(i * self.page_sz + start) })
    }

    fn take_page(&mut self) -> Option<usize> {
        if self.page_free != 0 {
            let i = self.page_free.trailing_zeros() as usize;
            if i < self.n_pages {
                self.page_free &= !(1 << i);
                self.page_bump[i] = 0;
                return Some(i);
            }
        }
        let next = self.virgin + 1;
        if next > self.n_pages {
            return None;
        }
        if next
            .saturating_mul(self.page_sz)
            .saturating_add(self.large_used)
            > self.cap
        {
            return None;
        }
        let i = self.virgin;
        self.virgin = next;
        self.page_bump[i] = 0;
        Some(i)
    }

    fn carve_large(&mut self, need: usize) -> Option<*mut u8> {
        let need = align_up(need, ALIGN);
        let used = self.large_used.checked_add(need)?;
        let class_hi = self.virgin.saturating_mul(self.page_sz);
        if used.saturating_add(class_hi) > self.cap {
            return None;
        }
        self.large_used = used;
        // SAFETY: high-end span [cap-used, cap-used+need) is inside the arena.
        Some(unsafe { self.base.add(self.cap - used) })
    }

    fn page_of(&self, p: *mut u8) -> Option<usize> {
        let off = (p as usize).wrapping_sub(self.base as usize);
        if off >= self.cap || self.page_sz == 0 {
            return None;
        }
        let i = off / self.page_sz;
        if i < self.n_pages {
            Some(i)
        } else {
            None
        }
    }

    fn recycle_page(&mut self, i: usize) {
        if i >= self.n_pages {
            return;
        }
        let start = unsafe { self.base.add(i * self.page_sz) };
        let end = unsafe { start.add(self.page_sz.min(self.cap - i * self.page_sz)) };
        for c in 0..N_CLASSES {
            self.free[c] = unlink_range(self.free[c], start, end);
        }
        self.large = unlink_range(self.large, start, end);
        self.page_bump[i] = 0;
        if !self.split_mode() {
            self.bump = 0;
        }
        self.page_free |= 1 << i;
        if self.current == i {
            self.current = usize::MAX;
        }
    }
}

fn unlink_range(head: *mut u8, start: *mut u8, end: *mut u8) -> *mut u8 {
    let mut new_head: *mut u8 = core::ptr::null_mut();
    let mut tail: *mut u8 = core::ptr::null_mut();
    let mut cur = head;
    while !cur.is_null() {
        let next = unsafe { read_next(cur) };
        let keep = (cur as usize) < (start as usize) || (cur as usize) >= (end as usize);
        if keep {
            unsafe { write_next(cur, core::ptr::null_mut()) };
            if new_head.is_null() {
                new_head = cur;
            } else {
                unsafe { write_next(tail, cur) };
            }
            tail = cur;
        }
        cur = next;
    }
    new_head
}

fn class_for(size: usize) -> Option<usize> {
    SIZE_CLASSES.iter().position(|&c| (c as usize) >= size)
}

fn align_up(v: usize, align: usize) -> usize {
    v.checked_add(align - 1)
        .map(|x| x & !(align - 1))
        .unwrap_or(usize::MAX)
}

fn header_ptr(block: *mut u8) -> *mut Header {
    block as *mut Header
}

unsafe fn header_of(user: *mut u8) -> Option<*mut Header> {
    if user.is_null() {
        return None;
    }
    Some(user.sub(HEADER_SIZE) as *mut Header)
}

unsafe fn payload_of(block: *mut u8) -> Option<NonNull<u8>> {
    NonNull::new(block.add(HEADER_SIZE))
}

unsafe fn write_header(block: *mut u8, size: u32, class: u8, magic: u8) {
    let h = header_ptr(block);
    (*h).size = size;
    (*h).class = class;
    (*h).magic = magic;
    (*h).pad = 0;
}

unsafe fn read_next(block: *mut u8) -> *mut u8 {
    core::ptr::read_unaligned(block.add(HEADER_SIZE) as *const *mut u8)
}

unsafe fn write_next(block: *mut u8, next: *mut u8) {
    core::ptr::write_unaligned(block.add(HEADER_SIZE) as *mut *mut u8, next);
}

#[repr(C)]
struct Header {
    size: u32,
    class: u8,
    magic: u8,
    pad: u16,
}

const _: () = {
    assert!(core::mem::size_of::<Header>() <= HEADER_SIZE);
};
