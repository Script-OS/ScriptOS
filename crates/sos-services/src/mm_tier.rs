//! `mm_tier` —— Phase 3 `E2` 分级物理页池（Pinned vs. Discardable）与按需无损驱逐账本。
//!
//! 设计要点（正交解耦、零堆分配 `#![no_std]`、宿主机可全量单测）：
//! 1. **物理页双层分级**：
//!    - **Pinned（钉住层）**：`PAGE_BOOT` 引导页、进程 4 KiB 代码/只读/数据/弹性栈/启动页以及 2 MiB 大页数据块；
//!      计入 `ADR-T7` 显式物理承诺账本（`committed_pages = occupied_pinned_pages + reserved_pages`），绝不无故丢弃。
//!    - **Discardable（可丢弃缓存层）**：由受信任系统服务（如 `service-vfs` 的不可变 BLAKE3 CAS / `oci-erofs` 簇页缓存）
//!      托管的只读干净 4 KiB 缓存页，空闲期不映射到任何进程 Sv39 页表，**零占用** `committed_pages` 承诺额度。
//! 2. **双向物理隔离放置（杜绝 2 MiB 大页碎片税）**：
//!    - Pinned 4 KiB 页自底向上（`0..active`）凝聚分配，2 MiB 大页块自底向上（`1..active`）分配；
//!    - Discardable 4 KiB 缓存页自顶向下（`(1..active).rev()`）优先聚拢于纯可丢弃帧，最大化保留完整可瞬时回收的 2 MiB 帧。
//! 3. **全路径自动无损驱逐（Zero-Overcommit & Fail-Atomic Shrink）**：
//!    - `CMD_ALLOC_PAGE` 物理页满时按 Second-Chance Clock 指针自动驱逐 1 页 Discardable 缓存并清零复用；
//!    - `CMD_ALLOC` 无全空 2 MiB 帧时自动整帧驱逐纯 Discardable 2 MiB 帧（`reclaimed_frames += 1`）并凝聚为 2 MiB 连续块；
//!    - `CMD_MM_SHRINK`（`ws shrink`）先做失败原子预检（尾部 `new_active..active` 零 Pinned 页且缩容后仍兑现全部承诺），
//!      通过后自动无损驱逐尾部帧内全部 Discardable 缓存页，若存在任一 Pinned 页则零副作用返回 `Error::NoSpace`；
//!    - `CMD_RECLAIM(pid)` / `CACHE_OP_DROP` 按归属主体或全局确定性清理缓存槽（计入 `dropped_pages`，与压力驱逐 `evicted_pages` 正交分离）。

use shared::Error;

use crate::mm_protocol::{MemInfo, TieredCacheStats, PAGE_SIZE};

/// 统一物理池起点（内核独占 `0x8500_0000..0x8520_0000`；帧 `0..31` 覆盖 `0x8520_0000..0x8900_0000`）。
pub const POOL_BASE_GPA: usize = 0x8520_0000;
pub const MEGAPAGE: usize = 0x20_0000;
pub const PAGES_PER_FRAME: usize = MEGAPAGE / PAGE_SIZE; // 512
pub const BASE_FRAMES: usize = 15; // 32 MiB 基础配额减 2 MiB 内核帧 = 15 帧
pub const MAX_FRAMES: usize = 31; // 64 MiB 扩容上限减 2 MiB 内核帧 = 31 帧

/// `service-mm` 托管的可丢弃 4 KiB 缓存槽上限（256 槽 = 1 MiB 物理缓存窗口，元数据仅 6 KiB `.bss`）。
pub const CACHE_SLOTS: usize = 256;

pub const BLOCK_FREE: u8 = 0xFF;
pub const PAGE_BOOT: u8 = 0xFE;
pub const PAGE_FREE: u8 = 0xFF;

/// 页表项最高位标记该 4 KiB 物理槽位属于 Discardable 可丢弃缓存层（低 8 位为 `owner`，`bits 8..24` 为 `cache_slot` 下标）。
pub const PAGE_FLAG_DISCARDABLE: u32 = 1 << 31;

#[inline]
pub const fn frame_gpa(f: usize) -> usize {
    POOL_BASE_GPA + f * MEGAPAGE
}

#[inline]
pub const fn frame_index(gpa: usize) -> Option<usize> {
    if gpa < POOL_BASE_GPA || (gpa - POOL_BASE_GPA) % MEGAPAGE != 0 {
        return None;
    }
    let idx = (gpa - POOL_BASE_GPA) / MEGAPAGE;
    if idx < MAX_FRAMES {
        Some(idx)
    } else {
        None
    }
}

#[inline]
pub const fn pack_pinned_page(owner: u8, va_pfn: u32) -> u32 {
    (owner as u32) | ((va_pfn & 0x007F_FFFF) << 8)
}

#[inline]
pub const fn pack_discardable_page(owner: u8, cache_slot: u16) -> u32 {
    (owner as u32) | ((cache_slot as u32) << 8) | PAGE_FLAG_DISCARDABLE
}

#[inline]
pub const fn is_page_discardable(entry: u32) -> bool {
    (entry & PAGE_FLAG_DISCARDABLE) != 0
}

#[inline]
pub const fn page_owner(entry: u32) -> u8 {
    (entry & 0xFF) as u8
}

#[inline]
pub const fn pinned_page_va(entry: u32) -> usize {
    debug_assert!(!is_page_discardable(entry));
    (((entry & !PAGE_FLAG_DISCARDABLE) >> 8) as usize) << 12
}

#[inline]
pub const fn discardable_cache_slot(entry: u32) -> usize {
    debug_assert!(is_page_discardable(entry));
    (((entry & !PAGE_FLAG_DISCARDABLE) >> 8) & 0xFFFF) as usize
}

pub const EMPTY_PAGE_ENTRY: u32 = pack_pinned_page(PAGE_FREE, 0);

#[derive(Clone, Copy)]
pub struct FrameMeta {
    pub block_owner: u8,
    pub lease_holder: u8,
    pub used_pages: u16,
    pub discardable_pages: u16,
    pub block_va: usize,
    pub lease_va: usize,
    pub pages: [u32; PAGES_PER_FRAME],
}

impl FrameMeta {
    pub const EMPTY: Self = Self {
        block_owner: BLOCK_FREE,
        lease_holder: 0,
        used_pages: 0,
        discardable_pages: 0,
        block_va: 0,
        lease_va: 0,
        pages: [EMPTY_PAGE_ENTRY; PAGES_PER_FRAME],
    };

    #[inline]
    pub const fn pinned_pages(&self) -> u16 {
        self.used_pages.saturating_sub(self.discardable_pages)
    }
}

/// 单条 4 KiB 可丢弃缓存页目录项（固定 24 字节，256 槽共 6 KiB）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheSlot {
    pub owner: u8,
    pub clock_ref: u8,
    pub frame_idx: u8,
    pub _pad: u8,
    pub page_idx: u16,
    pub data_len: u16,
    pub key_lo: u64,
    pub key_hi: u64,
}

const _: () = assert!(core::mem::size_of::<CacheSlot>() == 24);

impl CacheSlot {
    pub const EMPTY: Self = Self {
        owner: 0,
        clock_ref: 0,
        frame_idx: 0,
        _pad: 0,
        page_idx: 0,
        data_len: 0,
        key_lo: 0,
        key_hi: 0,
    };

    #[inline]
    pub const fn is_used(&self) -> bool {
        self.owner != 0
    }
}

pub struct TieredFramePool {
    pub active_frames: usize,
    pub boot_pages: usize,
    pub committed_reserve: [u16; shared::MAX_PROCS],
    /// ADR-T10：每进程 16 个子线程栈槽（`0x4140_0000..0x4150_0000`）活跃占用位图。
    pub thread_stack_mask: [u16; shared::MAX_PROCS],
    pub frames: [FrameMeta; MAX_FRAMES],
    pub cache_slots: [CacheSlot; CACHE_SLOTS],
    pub cache_slots_used: u16,
    pub clock_hand: u16,
    pub cache_hits: u32,
    pub cache_misses: u32,
    pub evicted_pages: u32,
    pub reclaimed_frames: u32,
    pub dropped_pages: u32,
}

impl TieredFramePool {
    pub const fn new() -> Self {
        Self {
            active_frames: BASE_FRAMES,
            boot_pages: 0,
            committed_reserve: [0; shared::MAX_PROCS],
            thread_stack_mask: [0; shared::MAX_PROCS],
            frames: [FrameMeta::EMPTY; MAX_FRAMES],
            cache_slots: [CacheSlot::EMPTY; CACHE_SLOTS],
            cache_slots_used: 0,
            clock_hand: 0,
            cache_hits: 0,
            cache_misses: 0,
            evicted_pages: 0,
            reclaimed_frames: 0,
            dropped_pages: 0,
        }
    }

    pub fn init_boot_pages(&mut self, total_boot_pages: usize) {
        self.boot_pages = total_boot_pages;
        let f0 = &mut self.frames[0];
        f0.block_owner = BLOCK_FREE;
        f0.used_pages = total_boot_pages as u16;
        f0.discardable_pages = 0;
        for p in 0..total_boot_pages {
            f0.pages[p] = pack_pinned_page(PAGE_BOOT, 0);
        }
    }

    #[inline]
    pub fn capacity_pages(&self, active: usize) -> usize {
        active * PAGES_PER_FRAME
    }

    /// 统计 `0..active` 内所有不可丢弃（Pinned）的物理页数（2 MiB 块折合 512 页 + Pinned 4 KiB 页）。
    pub fn occupied_pinned_pages(&self, active: usize) -> usize {
        let mut used = 0usize;
        for f in 0..active.min(MAX_FRAMES) {
            let fr = &self.frames[f];
            if fr.block_owner != BLOCK_FREE {
                used += PAGES_PER_FRAME;
            } else {
                used += fr.pinned_pages() as usize;
            }
        }
        used
    }

    /// 统计 `0..active` 内所有可丢弃（Discardable）4 KiB 缓存页数。
    pub fn occupied_discardable_pages(&self, active: usize) -> usize {
        let mut disc = 0usize;
        for f in 0..active.min(MAX_FRAMES) {
            let fr = &self.frames[f];
            if fr.block_owner == BLOCK_FREE {
                disc += fr.discardable_pages as usize;
            }
        }
        disc
    }

    pub fn reserved_pages(&self) -> usize {
        let mut total = 0usize;
        for pid in 1..shared::MAX_PROCS {
            total += self.committed_reserve[pid] as usize;
        }
        total
    }

    #[inline]
    pub fn committed_pages(&self, active: usize) -> usize {
        self.occupied_pinned_pages(active)
            .saturating_add(self.reserved_pages())
    }

    #[inline]
    pub fn avail_commit_pages(&self, active: usize) -> usize {
        self.capacity_pages(active)
            .saturating_sub(self.committed_pages(active))
    }

    /// ADR-T10 × ADR-T7：校验并为 `pid` 挑选一个空闲子线程栈槽（`req_slot == 0xFF` 自动分配，否则指定 `0..16`），
    /// 同时强制检查工作区物理承诺余额足以覆盖完整 `THREAD_STACK_TOTAL_PAGES`（2 页立即物化 + 13 页弹性栈预承诺 = 15 页，零无担保 Overcommit）。
    pub fn can_alloc_thread_stack(
        &self,
        active: usize,
        pid: usize,
        req_slot: u8,
    ) -> Result<usize, Error> {
        if pid == 0 || pid >= shared::MAX_PROCS {
            return Err(Error::InvalidPid);
        }
        let mask = self.thread_stack_mask[pid];
        let slot = if req_slot == 0xFF {
            (0..shared::MAX_CHILD_THREAD_SLOTS)
                .find(|&s| (mask & (1u16 << s)) == 0)
                .ok_or(Error::NoFreeSlot)?
        } else {
            let s = req_slot as usize;
            if s >= shared::MAX_CHILD_THREAD_SLOTS {
                return Err(Error::InvalidArg);
            }
            if (mask & (1u16 << s)) != 0 {
                return Err(Error::NoFreeSlot);
            }
            s
        };
        let next_reserve = (self.committed_reserve[pid] as usize)
            .checked_add(shared::THREAD_STACK_RESERVE_PAGES)
            .ok_or(Error::InvalidArg)?;
        if next_reserve > crate::mm_protocol::MAX_PROC_COMMIT_PAGES {
            return Err(Error::NoSpace);
        }
        let active = active.min(MAX_FRAMES);
        if self.avail_commit_pages(active) < shared::THREAD_STACK_TOTAL_PAGES {
            return Err(Error::NoSpace);
        }
        Ok(slot)
    }

    /// ADR-T10：校验 `va` 是否落在 `pid` 当前已激活的子线程弹性栈可增长窗口内（拒绝 Guard Page 或未申请槽位）。
    #[inline]
    pub fn valid_child_stack_fault_va(&self, pid: usize, va: usize) -> bool {
        matches!(
            shared::thread_stack_slot_of_va(va),
            Some((slot, false))
                if pid > 0
                    && pid < shared::MAX_PROCS
                    && (self.thread_stack_mask[pid] & (1u16 << slot)) != 0
        )
    }

    /// 从缓存目录精确释放单个槽位及其物理 4 KiB 页记录。
    fn remove_cache_slot(&mut self, slot_idx: usize, count_as_pressure: bool) -> (usize, usize) {
        let slot = self.cache_slots[slot_idx];
        debug_assert!(slot.is_used());
        let f = slot.frame_idx as usize;
        let p = slot.page_idx as usize;
        self.cache_slots[slot_idx] = CacheSlot::EMPTY;
        self.cache_slots_used = self.cache_slots_used.saturating_sub(1);
        if f < MAX_FRAMES && p < PAGES_PER_FRAME {
            let fr = &mut self.frames[f];
            if fr.block_owner == BLOCK_FREE && is_page_discardable(fr.pages[p]) {
                fr.pages[p] = EMPTY_PAGE_ENTRY;
                fr.used_pages = fr.used_pages.saturating_sub(1);
                fr.discardable_pages = fr.discardable_pages.saturating_sub(1);
            }
        }
        if count_as_pressure {
            self.evicted_pages = self.evicted_pages.saturating_add(1);
        } else {
            self.dropped_pages = self.dropped_pages.saturating_add(1);
        }
        (f, p)
    }

    /// Second-Chance Clock 驱逐一个位于 `0..active` 内的可丢弃 4 KiB 缓存槽，返回 `(evicted_slot, frame_idx, page_idx)`。
    pub fn evict_one_clock(&mut self, active: usize) -> Option<(usize, usize, usize)> {
        if self.cache_slots_used == 0 {
            return None;
        }
        let max_scan = CACHE_SLOTS * 2;
        let mut cursor = (self.clock_hand as usize) % CACHE_SLOTS;
        for _ in 0..max_scan {
            let idx = cursor;
            cursor = (cursor + 1) % CACHE_SLOTS;
            let slot = &mut self.cache_slots[idx];
            if !slot.is_used() || (slot.frame_idx as usize) >= active {
                continue;
            }
            if slot.clock_ref != 0 {
                slot.clock_ref = 0;
                continue;
            }
            self.clock_hand = cursor as u16;
            let (f, p) = self.remove_cache_slot(idx, true);
            return Some((idx, f, p));
        }
        None
    }

    /// 整帧批量驱逐帧 `f` 内的全部 Discardable 缓存页（用于 2 MiB 大页凝聚分配与 `ws shrink` 尾部帧回收）。
    pub fn evict_frame_discardable(&mut self, f: usize, count_reclaimed_frame: bool) -> usize {
        if f >= MAX_FRAMES || self.frames[f].block_owner != BLOCK_FREE {
            return 0;
        }
        if self.frames[f].discardable_pages == 0 {
            return 0;
        }
        let mut count = 0usize;
        for p in 0..PAGES_PER_FRAME {
            let entry = self.frames[f].pages[p];
            if is_page_discardable(entry) {
                let slot_idx = discardable_cache_slot(entry);
                if slot_idx < CACHE_SLOTS && self.cache_slots[slot_idx].is_used() {
                    let _ = self.remove_cache_slot(slot_idx, true);
                    count += 1;
                } else {
                    self.frames[f].pages[p] = EMPTY_PAGE_ENTRY;
                    self.frames[f].used_pages = self.frames[f].used_pages.saturating_sub(1);
                    self.frames[f].discardable_pages =
                        self.frames[f].discardable_pages.saturating_sub(1);
                }
            }
        }
        if count > 0 && count_reclaimed_frame && self.frames[f].used_pages == 0 {
            self.reclaimed_frames = self.reclaimed_frames.saturating_add(1);
        }
        count
    }

    /// 规划并预留一个 2 MiB 连续帧（`1..active`）：
    /// 1. 严格校验 `avail_commit_pages(active) >= 512`（零无担保 Overcommit）；
    /// 2. 优先选取完全空闲的 2 MiB 帧；
    /// 3. 若无全空帧，则自动挑选纯 Discardable 2 MiB 帧（优先驱逐页数最少且靠尾部的帧）整帧无损驱逐并凝聚返回。
    pub fn plan_alloc_2m_frame(&mut self, active: usize) -> Option<usize> {
        let active = active.min(MAX_FRAMES);
        if self.avail_commit_pages(active) < PAGES_PER_FRAME {
            return None;
        }
        if let Some(empty_f) = (1..active).find(|&f| {
            self.frames[f].block_owner == BLOCK_FREE && self.frames[f].used_pages == 0
        }) {
            return Some(empty_f);
        }
        let victim = (1..active)
            .rev()
            .filter(|&f| {
                let fr = &self.frames[f];
                fr.block_owner == BLOCK_FREE && fr.pinned_pages() == 0 && fr.discardable_pages > 0
            })
            .min_by_key(|&f| self.frames[f].discardable_pages);
        if let Some(vf) = victim {
            self.evict_frame_discardable(vf, true);
            debug_assert_eq!(self.frames[vf].used_pages, 0);
            debug_assert_eq!(self.frames[vf].discardable_pages, 0);
            return Some(vf);
        }
        None
    }

    /// 规划单个 4 KiB Pinned 页槽位 `(frame_idx, page_idx, use_reserved)`：
    /// 1. 优先凝聚至已有 Pinned 4 KiB 页的半满帧（自底向上 `0..active`）；
    /// 2. 其次分配全空帧（自底向上 `0..active`）；
    /// 3. 再次借用含 Discardable 页的半满帧；
    /// 4. 若物理池满但承诺额度充足，自动按 Clock 指针无损驱逐 1 页 Discardable 缓存复用。
    pub fn plan_alloc_pinned_page(
        &mut self,
        active: usize,
        target_pid: usize,
        consume_commit_flag: bool,
    ) -> Option<(usize, usize, bool)> {
        let active = active.min(MAX_FRAMES);
        let use_reserved = consume_commit_flag && self.committed_reserve[target_pid] > 0;
        if !use_reserved && self.avail_commit_pages(active) < 1 {
            return None;
        }
        // Pass 1: 已有 Pinned 页的半满帧（自底向上凝聚）
        if let Some(pos) = (0..active).find_map(|f| {
            let fr = &self.frames[f];
            if fr.block_owner == BLOCK_FREE
                && fr.pinned_pages() > 0
                && (fr.used_pages as usize) < PAGES_PER_FRAME
            {
                fr.pages
                    .iter()
                    .position(|&e| !is_page_discardable(e) && page_owner(e) == PAGE_FREE)
                    .map(|p| (f, p))
            } else {
                None
            }
        }) {
            return Some((pos.0, pos.1, use_reserved));
        }
        // Pass 2: 全空帧（自底向上）
        if let Some(f) = (0..active)
            .find(|&f| self.frames[f].block_owner == BLOCK_FREE && self.frames[f].used_pages == 0)
        {
            return Some((f, 0, use_reserved));
        }
        // Pass 3: 含 Discardable 页的半满帧
        if let Some(pos) = (0..active).find_map(|f| {
            let fr = &self.frames[f];
            if fr.block_owner == BLOCK_FREE && (fr.used_pages as usize) < PAGES_PER_FRAME {
                fr.pages
                    .iter()
                    .position(|&e| !is_page_discardable(e) && page_owner(e) == PAGE_FREE)
                    .map(|p| (f, p))
            } else {
                None
            }
        }) {
            return Some((pos.0, pos.1, use_reserved));
        }
        // Pass 4: 物理池已满，按 Clock 驱逐 1 页 Discardable 缓存
        let (_, f, p) = self.evict_one_clock(active)?;
        Some((f, p, use_reserved))
    }

    pub fn commit_pinned_page(
        &mut self,
        f: usize,
        p: usize,
        target_pid: usize,
        target_va: usize,
        use_reserved: bool,
    ) {
        let fr = &mut self.frames[f];
        debug_assert!(!is_page_discardable(fr.pages[p]) && page_owner(fr.pages[p]) == PAGE_FREE);
        fr.pages[p] = pack_pinned_page(target_pid as u8, (target_va >> 12) as u32);
        fr.used_pages = fr.used_pages.saturating_add(1);
        if use_reserved {
            self.committed_reserve[target_pid] =
                self.committed_reserve[target_pid].saturating_sub(1);
        }
    }

    /// 写入或原地刷新一条 4 KiB 可丢弃缓存槽，返回 `(slot_idx, frame_idx, page_idx)`。
    pub fn put_discardable_slot(
        &mut self,
        active: usize,
        owner: u8,
        key_lo: u64,
        key_hi: u64,
        data_len: u16,
    ) -> Option<(usize, usize, usize)> {
        let active = active.min(MAX_FRAMES);
        if owner == 0 || data_len == 0 || (data_len as usize) > PAGE_SIZE || active == 0 {
            return None;
        }
        // 1. 同 `(owner, key_lo, key_hi)` 命中已有槽位时原地刷新长度与 Clock 引用位
        for idx in 0..CACHE_SLOTS {
            let slot = &mut self.cache_slots[idx];
            if slot.owner == owner
                && slot.key_lo == key_lo
                && slot.key_hi == key_hi
                && (slot.frame_idx as usize) < active
            {
                slot.data_len = data_len;
                slot.clock_ref = 1;
                return Some((idx, slot.frame_idx as usize, slot.page_idx as usize));
            }
        }

        // 2. 若 256 个目录槽已满，直接通过 Clock 驱逐 1 条槽位并原地复用其物理页与目录槽
        if (self.cache_slots_used as usize) >= CACHE_SLOTS {
            let (slot_idx, f, p) = self.evict_one_clock(active)?;
            self.bind_discardable_slot(slot_idx, f, p, owner, key_lo, key_hi, data_len);
            return Some((slot_idx, f, p));
        }

        // 3. 自顶向下寻找物理页槽位（优先聚拢于纯 Discardable 半满帧 -> 尾部全空帧 -> 任意半满帧 -> Clock 驱逐）
        let phys = (1..active)
            .rev()
            .find_map(|f| {
                let fr = &self.frames[f];
                if fr.block_owner == BLOCK_FREE
                    && fr.discardable_pages > 0
                    && fr.pinned_pages() == 0
                    && (fr.used_pages as usize) < PAGES_PER_FRAME
                {
                    fr.pages
                        .iter()
                        .position(|&e| !is_page_discardable(e) && page_owner(e) == PAGE_FREE)
                        .map(|p| (f, p))
                } else {
                    None
                }
            })
            .or_else(|| {
                (1..active)
                    .rev()
                    .find(|&f| {
                        self.frames[f].block_owner == BLOCK_FREE && self.frames[f].used_pages == 0
                    })
                    .map(|f| (f, 0))
            })
            .or_else(|| {
                (0..active).rev().find_map(|f| {
                    let fr = &self.frames[f];
                    if fr.block_owner == BLOCK_FREE && (fr.used_pages as usize) < PAGES_PER_FRAME {
                        fr.pages
                            .iter()
                            .position(|&e| !is_page_discardable(e) && page_owner(e) == PAGE_FREE)
                            .map(|p| (f, p))
                    } else {
                        None
                    }
                })
            });

        if let Some((f, p)) = phys {
            let slot_idx = self.cache_slots.iter().position(|s| !s.is_used())?;
            self.bind_discardable_slot(slot_idx, f, p, owner, key_lo, key_hi, data_len);
            Some((slot_idx, f, p))
        } else {
            let (slot_idx, f, p) = self.evict_one_clock(active)?;
            self.bind_discardable_slot(slot_idx, f, p, owner, key_lo, key_hi, data_len);
            Some((slot_idx, f, p))
        }
    }

    fn bind_discardable_slot(
        &mut self,
        slot_idx: usize,
        f: usize,
        p: usize,
        owner: u8,
        key_lo: u64,
        key_hi: u64,
        data_len: u16,
    ) {
        self.cache_slots[slot_idx] = CacheSlot {
            owner,
            clock_ref: 1,
            frame_idx: f as u8,
            _pad: 0,
            page_idx: p as u16,
            data_len,
            key_lo,
            key_hi,
        };
        let fr = &mut self.frames[f];
        debug_assert!(!is_page_discardable(fr.pages[p]) && page_owner(fr.pages[p]) == PAGE_FREE);
        fr.pages[p] = pack_discardable_page(owner, slot_idx as u16);
        fr.used_pages = fr.used_pages.saturating_add(1);
        fr.discardable_pages = fr.discardable_pages.saturating_add(1);
        self.cache_slots_used = self.cache_slots_used.saturating_add(1);
    }

    /// 查找 `(owner, key_lo, key_hi)` 对应的可丢弃缓存页；命中时置 `clock_ref = 1` 并累加 `cache_hits`，未命中累加 `cache_misses`。
    pub fn lookup_discardable_slot(
        &mut self,
        active: usize,
        owner: u8,
        key_lo: u64,
        key_hi: u64,
    ) -> Option<(usize, usize, u16)> {
        let active = active.min(MAX_FRAMES);
        for idx in 0..CACHE_SLOTS {
            let slot = &mut self.cache_slots[idx];
            if slot.owner == owner
                && slot.key_lo == key_lo
                && slot.key_hi == key_hi
                && (slot.frame_idx as usize) < active
            {
                slot.clock_ref = 1;
                self.cache_hits = self.cache_hits.saturating_add(1);
                return Some((slot.frame_idx as usize, slot.page_idx as usize, slot.data_len));
            }
        }
        self.cache_misses = self.cache_misses.saturating_add(1);
        None
    }

    /// 按归属主体批量丢弃其托管的全部 Discardable 缓存页（用于进程退出 `CMD_RECLAIM`、服务重启或 `CACHE_DROP_SELF`）。
    pub fn drop_owner_discardable(&mut self, owner: u8) -> usize {
        if owner == 0 || self.cache_slots_used == 0 {
            return 0;
        }
        let mut dropped = 0usize;
        for idx in 0..CACHE_SLOTS {
            if self.cache_slots[idx].owner == owner {
                let _ = self.remove_cache_slot(idx, false);
                dropped += 1;
            }
        }
        dropped
    }

    /// 显式清空全工作区全部 Discardable 缓存页（仅限经顶层会话鉴权的 `free --drop-caches`）。
    pub fn drop_all_discardable(&mut self) -> usize {
        if self.cache_slots_used == 0 {
            return 0;
        }
        let mut dropped = 0usize;
        for idx in 0..CACHE_SLOTS {
            if self.cache_slots[idx].is_used() {
                let _ = self.remove_cache_slot(idx, false);
                dropped += 1;
            }
        }
        self.clock_hand = 0;
        dropped
    }

    /// 协同在线缩容（`CMD_MM_SHRINK` / `ws shrink`）：
    /// 失败原子预检尾部 `new_active..active` 零 Pinned 分配且承诺总额不超新容量；通过后自动无损驱逐尾部 Discardable 缓存帧。
    pub fn try_shrink(&mut self, active: usize, units: usize) -> Result<usize, Error> {
        let active = active.min(MAX_FRAMES);
        if units == 0 || active < BASE_FRAMES + units {
            return Err(Error::InvalidArg);
        }
        let new_active = active - units;
        let tail_no_pinned = (new_active..active).all(|f| {
            let fr = &self.frames[f];
            fr.block_owner == BLOCK_FREE && fr.pinned_pages() == 0
        });
        if !tail_no_pinned || self.committed_pages(active) > self.capacity_pages(new_active) {
            return Err(Error::NoSpace);
        }
        for f in new_active..active {
            if self.frames[f].discardable_pages > 0 {
                self.evict_frame_discardable(f, true);
            }
        }
        self.active_frames = new_active;
        Ok(new_active)
    }

    /// 生成 `CMD_MEM_INFO` 快照：纯 Discardable 2 MiB 帧因可随时无损整帧回收，保留在可用 2 MiB 块池总容量内。
    pub fn snapshot_mem_info(&self, active: usize) -> MemInfo {
        let active = active.min(MAX_FRAMES);
        let mut block_used = 0u32;
        let mut pinned_page_frames = 0usize;
        let mut pinned_page_used = 0u32;
        for f in 0..active {
            let fr = &self.frames[f];
            if fr.block_owner != BLOCK_FREE {
                block_used += 1;
            } else if fr.pinned_pages() > 0 {
                pinned_page_frames += 1;
                pinned_page_used += fr.pinned_pages() as u32;
            }
        }
        let block_total = active.saturating_sub(pinned_page_frames) as u32;
        let reserved_pages = self.reserved_pages().min(u16::MAX as usize) as u16;
        let committed_pages = self.committed_pages(active).min(u16::MAX as usize) as u16;
        let capacity_pages = self.capacity_pages(active).min(u16::MAX as usize) as u16;
        MemInfo {
            block_total,
            block_used,
            page_total: (pinned_page_frames * PAGES_PER_FRAME) as u32,
            page_used: pinned_page_used,
            block_bytes_kib: (MEGAPAGE / 1024) as u32,
            page_bytes_kib: (PAGE_SIZE / 1024) as u32,
            reserved_pages,
            committed_pages,
            capacity_pages,
        }
    }

    /// 生成 `CMD_MM_STATS` `(free_2m_blocks, used_pinned_4k_pages)`（纯 Discardable 帧计入随时可分配的空闲 2 MiB 帧）。
    pub fn snapshot_mm_stats(&self, active: usize) -> (usize, usize) {
        let active = active.min(MAX_FRAMES);
        let free_blocks = (1..active)
            .filter(|&f| {
                let fr = &self.frames[f];
                fr.block_owner == BLOCK_FREE && fr.pinned_pages() == 0
            })
            .count();
        let used_pages: usize = (0..active)
            .map(|f| {
                let fr = &self.frames[f];
                if fr.block_owner == BLOCK_FREE {
                    fr.pinned_pages() as usize
                } else {
                    0
                }
            })
            .sum();
        (free_blocks, used_pages)
    }

    /// 生成 `CMD_MM_CACHE(CACHE_OP_STATS)` 分级可丢弃内存遥测快照。
    pub fn snapshot_tier_stats(&self, active: usize) -> TieredCacheStats {
        let active = active.min(MAX_FRAMES);
        TieredCacheStats {
            discardable_pages: self
                .occupied_discardable_pages(active)
                .min(u16::MAX as usize) as u16,
            pinned_pages: self.occupied_pinned_pages(active).min(u16::MAX as usize) as u16,
            cache_slots_used: self.cache_slots_used,
            cache_slots_cap: CACHE_SLOTS as u16,
            active_frames: active as u16,
            cache_hits: self.cache_hits,
            cache_misses: self.cache_misses,
            evicted_pages: self.evicted_pages,
            reclaimed_frames: self.reclaimed_frames,
            dropped_pages: self.dropped_pages,
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    fn boxed_pool() -> std::boxed::Box<TieredFramePool> {
        let mut p = std::boxed::Box::new(TieredFramePool::new());
        p.init_boot_pages(32);
        p
    }

    #[test]
    fn discardable_pages_do_not_consume_commit_and_segregate_top_down() {
        let mut pool = boxed_pool();
        let base_commit = pool.committed_pages(BASE_FRAMES);
        assert_eq!(base_commit, 32);

        // Put 10 discardable pages for VFS (pid 6): must land in top frame (14) and leave committed_pages unchanged!
        for k in 0..10u64 {
            let (_, f, p) = pool
                .put_discardable_slot(BASE_FRAMES, 6, 0x1000 + k, 0xABCD, 4096)
                .unwrap();
            assert_eq!(f, BASE_FRAMES - 1);
            assert_eq!(p, k as usize);
        }
        assert_eq!(pool.committed_pages(BASE_FRAMES), base_commit);
        assert_eq!(pool.occupied_discardable_pages(BASE_FRAMES), 10);

        // MemInfo continues to report 14 total 2MiB blocks (since frame 14 has 0 pinned pages) + 512 4K slab pages (frame 0).
        let info = pool.snapshot_mem_info(BASE_FRAMES);
        assert_eq!(info.block_total, 14);
        assert_eq!(info.block_used, 0);
        assert_eq!(info.page_total, 512);
        assert_eq!(info.page_used, 32);

        // Hit & Miss counters track exact probes.
        assert_eq!(
            pool.lookup_discardable_slot(BASE_FRAMES, 6, 0x1005, 0xABCD),
            Some((14, 5, 4096))
        );
        assert_eq!(
            pool.lookup_discardable_slot(BASE_FRAMES, 6, 0x9999, 0xABCD),
            None
        );
        // Cross-owner isolation: PID 7 cannot read PID 6's cache key.
        assert_eq!(
            pool.lookup_discardable_slot(BASE_FRAMES, 7, 0x1005, 0xABCD),
            None
        );
        let st = pool.snapshot_tier_stats(BASE_FRAMES);
        assert_eq!(st.discardable_pages, 10);
        assert_eq!(st.pinned_pages, 32);
        assert_eq!(st.cache_hits, 1);
        assert_eq!(st.cache_misses, 2);
    }

    #[test]
    fn alloc_2m_coalesces_pure_discardable_frame_under_memory_pressure() {
        let mut pool = boxed_pool();
        // Populate 8 discardable pages in frame 14.
        for k in 0..8u64 {
            let (_, f, _) = pool
                .put_discardable_slot(BASE_FRAMES, 6, k + 1, 0x22, 1024)
                .unwrap();
            assert_eq!(f, 14);
        }
        // Allocate 13 empty 2 MiB blocks (frames 1..=13).
        for expected_f in 1..14 {
            let f = pool.plan_alloc_2m_frame(BASE_FRAMES).unwrap();
            assert_eq!(f, expected_f);
            pool.frames[f].block_owner = 9;
        }
        assert_eq!(pool.evicted_pages, 0);
        assert_eq!(pool.reclaimed_frames, 0);

        // 14th 2 MiB allocation must automatically coalesce & evict all 8 discardable pages in frame 14!
        let f14 = pool.plan_alloc_2m_frame(BASE_FRAMES).unwrap();
        assert_eq!(f14, 14);
        pool.frames[f14].block_owner = 9;
        assert_eq!(pool.evicted_pages, 8);
        assert_eq!(pool.reclaimed_frames, 1);
        assert_eq!(pool.cache_slots_used, 0);
        assert_eq!(
            pool.lookup_discardable_slot(BASE_FRAMES, 6, 1, 0x22),
            None
        );
    }

    #[test]
    fn pinned_4k_page_evicts_discardable_page_when_all_frames_full_and_clock_second_chance_works() {
        let mut pool = boxed_pool();
        // Restrict test window to 1 active frame (frame 0: 32 boot pages + 480 free slots).
        let active = 1usize;
        // Fill 256 slots with discardable pages and remaining 224 slots with pinned pages => 512/512 full!
        for k in 0..256u64 {
            assert!(pool
                .put_discardable_slot(active, 6, 100 + k, 0, 4096)
                .is_some());
        }
        // Clear clock_ref on slot 0..256, then touch slot 0 so Clock skips slot 0 and evicts slot 1!
        for s in &mut pool.cache_slots {
            s.clock_ref = 0;
        }
        assert!(pool.lookup_discardable_slot(active, 6, 100, 0).is_some()); // sets slot 0 clock_ref = 1

        for i in 0..224usize {
            let (f, p, rsv) = pool.plan_alloc_pinned_page(active, 9, false).unwrap();
            pool.commit_pinned_page(f, p, 9, 0x4400_0000 + i * PAGE_SIZE, rsv);
        }
        assert_eq!(pool.frames[0].used_pages as usize, PAGES_PER_FRAME);
        assert_eq!(pool.evicted_pages, 0);

        // Next pinned 4 KiB allocation must evict slot 1 (key 101) while keeping recently accessed slot 0 (key 100)!
        let (f, p, rsv) = pool.plan_alloc_pinned_page(active, 9, false).unwrap();
        pool.commit_pinned_page(f, p, 9, 0x4500_0000, rsv);
        assert_eq!(pool.evicted_pages, 1);
        assert_eq!(pool.cache_slots_used, 255);
        assert!(pool.lookup_discardable_slot(active, 6, 100, 0).is_some());
        assert!(pool.lookup_discardable_slot(active, 6, 101, 0).is_none());
    }

    #[test]
    fn ws_shrink_evicts_tail_discardable_frames_and_stays_fail_atomic_when_pinned_present() {
        let mut pool = boxed_pool();
        pool.active_frames = 19; // grown by +4 frames (15..19)
        for k in 0..6u64 {
            let (_, f, _) = pool.put_discardable_slot(19, 6, k + 1, 77, 512).unwrap();
            assert_eq!(f, 18);
        }
        // Case A: Pin 1 page in frame 17 => try_shrink(19, 4) MUST fail atomically with NoSpace and evict 0 pages!
        pool.frames[17].pages[0] = pack_pinned_page(9, 0x44000);
        pool.frames[17].used_pages = 1;
        assert_eq!(pool.try_shrink(19, 4), Err(Error::NoSpace));
        assert_eq!(pool.cache_slots_used, 6);
        assert_eq!(pool.evicted_pages, 0);

        // Unpin frame 17 => try_shrink(19, 4) MUST evict frame 18's 6 discardable pages and shrink to 15!
        pool.frames[17].pages[0] = EMPTY_PAGE_ENTRY;
        pool.frames[17].used_pages = 0;
        assert_eq!(pool.try_shrink(19, 4), Ok(15));
        assert_eq!(pool.active_frames, 15);
        assert_eq!(pool.cache_slots_used, 0);
        assert_eq!(pool.evicted_pages, 6);
        assert_eq!(pool.reclaimed_frames, 1);
    }

    #[test]
    fn owner_drop_and_drop_all_track_voluntary_drops_separately_from_pressure_evictions() {
        let mut pool = boxed_pool();
        pool.put_discardable_slot(BASE_FRAMES, 6, 1, 1, 128).unwrap();
        pool.put_discardable_slot(BASE_FRAMES, 6, 2, 1, 128).unwrap();
        pool.put_discardable_slot(BASE_FRAMES, 4, 3, 1, 128).unwrap();
        assert_eq!(pool.drop_owner_discardable(6), 2);
        assert_eq!(pool.cache_slots_used, 1);
        assert_eq!(pool.dropped_pages, 2);
        assert_eq!(pool.evicted_pages, 0);
        assert_eq!(pool.drop_all_discardable(), 1);
        assert_eq!(pool.cache_slots_used, 0);
        assert_eq!(pool.dropped_pages, 3);
    }

    #[test]
    fn child_thread_stack_admission_enforces_slots_guard_va_and_zero_overcommit() {
        let mut pool = boxed_pool();
        let pid = 11usize;
        let slot0 = pool.can_alloc_thread_stack(BASE_FRAMES, pid, 0xFF).unwrap();
        assert_eq!(slot0, 0);
        pool.thread_stack_mask[pid] |= 1 << slot0;
        pool.committed_reserve[pid] += shared::THREAD_STACK_RESERVE_PAGES as u16;

        assert!(!pool.valid_child_stack_fault_va(pid, shared::thread_stack_guard_va(0)));
        assert!(pool.valid_child_stack_fault_va(pid, shared::thread_stack_elastic_min_va(0)));
        assert!(!pool.valid_child_stack_fault_va(pid, shared::thread_stack_elastic_min_va(1)));

        pool.committed_reserve[pid] = (crate::mm_protocol::MAX_PROC_COMMIT_PAGES - 4) as u16;
        assert_eq!(
            pool.can_alloc_thread_stack(BASE_FRAMES, pid, 0xFF),
            Err(Error::NoSpace)
        );
    }
}
