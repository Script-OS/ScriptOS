//! HPA 区域分配器（2MiB 粒度 first-fit + 空闲合并）与 G 阶段页表组 slab（64 组）。

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

use crate::context::{
    B_GUEST_SIZE, B_GUEST_START, B_RAMDISK_SIZE, B_RAMDISK_START, KERNEL_GUEST_SIZE,
    KERNEL_GUEST_START, PT_SLAB_START, RAMDISK_SIZE, RAMDISK_START, SHARED_CACHE_SIZE,
    SHARED_CACHE_START,
};

/// 物理区域与 G 阶段页表分配器叶子自旋锁（与 `HS_LOCK` 完全解耦，永不嵌套其它锁）。
static ALLOC_LOCK: AtomicBool = AtomicBool::new(false);

#[inline]
fn with_alloc_lock<R>(f: impl FnOnce() -> R) -> R {
    let sie: usize;
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::arch::asm!(
            "csrrc {s}, sstatus, {b}",
            s = out(reg) sie,
            b = in(reg) 2,
            options(nomem, nostack)
        );
    }
    #[cfg(not(target_arch = "riscv64"))]
    {
        sie = 0;
    }
    while ALLOC_LOCK
        .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
        .is_err()
    {
        core::hint::spin_loop();
    }
    let out = f();
    ALLOC_LOCK.store(false, Ordering::Release);
    #[cfg(target_arch = "riscv64")]
    if (sie & 2) != 0 {
        unsafe {
            core::arch::asm!("csrs sstatus, {b}", b = in(reg) 2, options(nomem, nostack));
        }
    }
    #[cfg(not(target_arch = "riscv64"))]
    let _ = sie;
    out
}

pub const REGION_ALLOC_BASE: usize = 0x8400_0000;
pub const REGION_ALLOC_END: usize = 0x9FE0_0000;
pub const REGION_BLOCK: usize = 2 * 1024 * 1024;
pub const REGION_MAX_RECORDS: usize = 32;

#[derive(Clone, Copy)]
struct RegionRecord {
    start: usize,
    size: usize,
    in_use: bool,
}

const EMPTY_RECORD: RegionRecord = RegionRecord {
    start: 0,
    size: 0,
    in_use: false,
};

struct Regions(UnsafeCell<[RegionRecord; REGION_MAX_RECORDS]>);
// SAFETY：所有读写均经 `ALLOC_LOCK` 串行化保护。
unsafe impl Sync for Regions {}

static REGIONS: Regions = Regions(UnsafeCell::new([EMPTY_RECORD; REGION_MAX_RECORDS]));

#[derive(Debug, PartialEq, Eq)]
pub enum AllocError {
    OutOfRegion,
    OutOfPageTables,
}

/// 初始化区域账本：
/// - `0x84000000..0x85000000`（16MiB 空闲）
/// - `0x85000000..0x8E000000`（Workspace A / B、共享包缓存、A/B 各自块设备区，预留占用）
/// - `0x8E000000..0x9FE00000`（286MiB 空闲，供动态 32MiB 交互工作区 + 32MiB RAMDISK 与弹性计算工作区分配）
pub fn init() {
    with_alloc_lock(|| unsafe {
        let regs = &mut *REGIONS.0.get();
        *regs = [EMPTY_RECORD; REGION_MAX_RECORDS];
        regs[0] = RegionRecord {
            start: REGION_ALLOC_BASE,
            size: KERNEL_GUEST_START - REGION_ALLOC_BASE,
            in_use: false,
        };
        regs[1] = RegionRecord {
            start: KERNEL_GUEST_START,
            size: KERNEL_GUEST_SIZE,
            in_use: true,
        };
        regs[2] = RegionRecord {
            start: B_GUEST_START,
            size: B_GUEST_SIZE,
            in_use: true,
        };
        regs[3] = RegionRecord {
            start: SHARED_CACHE_START,
            size: SHARED_CACHE_SIZE,
            in_use: true,
        };
        regs[4] = RegionRecord {
            start: RAMDISK_START,
            size: RAMDISK_SIZE,
            in_use: true,
        };
        regs[5] = RegionRecord {
            start: B_RAMDISK_START,
            size: B_RAMDISK_SIZE,
            in_use: true,
        };
        regs[6] = RegionRecord {
            start: B_RAMDISK_START + B_RAMDISK_SIZE,
            size: REGION_ALLOC_END - (B_RAMDISK_START + B_RAMDISK_SIZE),
            in_use: false,
        };
    });
}

pub fn region_alloc(size: usize) -> Result<(usize, usize), AllocError> {
    let req = align_up(size, REGION_BLOCK);
    if req == 0 || req > REGION_ALLOC_END - REGION_ALLOC_BASE {
        return Err(AllocError::OutOfRegion);
    }
    with_alloc_lock(|| {
        let idx = unsafe {
            (&*REGIONS.0.get())
                .iter()
                .position(|r| !r.in_use && r.size >= req)
        }
        .ok_or(AllocError::OutOfRegion)?;

        unsafe {
            let (start, old_size) = {
                let r = &(&*REGIONS.0.get())[idx];
                (r.start, r.size)
            };
            let remainder = old_size - req;
            let new_size = if remainder >= REGION_BLOCK {
                match free_record_slot() {
                    Some(slot) => {
                        (&mut *REGIONS.0.get())[slot] = RegionRecord {
                            start: start + req,
                            size: remainder,
                            in_use: false,
                        };
                        req
                    }
                    None => old_size,
                }
            } else {
                old_size
            };
            let r = &mut (&mut *REGIONS.0.get())[idx];
            r.size = new_size;
            r.in_use = true;
            crate::frames::mark_used(start, new_size);
            Ok((start, new_size))
        }
    })
}

pub fn region_free(start: usize, _size: usize) -> bool {
    with_alloc_lock(|| unsafe {
        for r in (&mut *REGIONS.0.get()).iter_mut() {
            if r.in_use && r.start == start {
                let sz = r.size;
                r.in_use = false;
                crate::frames::mark_free(start, sz);
                coalesce_free();
                return true;
            }
        }
        false
    })
}

pub fn region_grow(start: usize, extra: usize) -> Result<usize, AllocError> {
    let extra = align_up(extra, REGION_BLOCK);
    if extra == 0 || extra > REGION_ALLOC_END - REGION_ALLOC_BASE {
        return Err(AllocError::OutOfRegion);
    }
    with_alloc_lock(|| {
        let used_idx = unsafe {
            (&*REGIONS.0.get())
                .iter()
                .position(|r| r.in_use && r.start == start)
        }
        .ok_or(AllocError::OutOfRegion)?;
        let (used_start, used_size) = unsafe {
            let r = &(&*REGIONS.0.get())[used_idx];
            (r.start, r.size)
        };
        let need_at = used_start + used_size;
        let adj_idx = unsafe {
            (&*REGIONS.0.get())
                .iter()
                .position(|r| !r.in_use && r.size > 0 && r.start == need_at)
        }
        .ok_or(AllocError::OutOfRegion)?;
        let adj_size = unsafe { (&*REGIONS.0.get())[adj_idx].size };
        if adj_size < extra {
            return Err(AllocError::OutOfRegion);
        }
        unsafe {
            (&mut *REGIONS.0.get())[used_idx].size = used_size + extra;
            if adj_size == extra {
                (&mut *REGIONS.0.get())[adj_idx] = EMPTY_RECORD;
            } else {
                let adj = &mut (&mut *REGIONS.0.get())[adj_idx];
                adj.start = need_at + extra;
                adj.size = adj_size - extra;
            }
        }
        crate::frames::mark_used(need_at, extra);
        Ok(used_size + extra)
    })
}

pub fn region_shrink(start: usize, extra: usize) -> Result<usize, AllocError> {
    let extra = align_up(extra, REGION_BLOCK);
    if extra == 0 {
        return Err(AllocError::OutOfRegion);
    }
    with_alloc_lock(|| {
        let used_idx = unsafe {
            (&*REGIONS.0.get())
                .iter()
                .position(|r| r.in_use && r.start == start)
        }
        .ok_or(AllocError::OutOfRegion)?;
        let (used_start, used_size) = unsafe {
            let r = &(&*REGIONS.0.get())[used_idx];
            (r.start, r.size)
        };
        if extra >= used_size || used_size - extra < REGION_BLOCK {
            return Err(AllocError::OutOfRegion);
        }
        let new_size = used_size - extra;
        let release_at = used_start + new_size;
        let old_end = used_start + used_size;
        let adj_idx = unsafe {
            (&*REGIONS.0.get())
                .iter()
                .position(|r| !r.in_use && r.size > 0 && r.start == old_end)
        };
        unsafe {
            if let Some(adj) = adj_idx {
                let r = &mut (&mut *REGIONS.0.get())[adj];
                r.start = release_at;
                r.size += extra;
            } else {
                let slot = free_record_slot().ok_or(AllocError::OutOfRegion)?;
                (&mut *REGIONS.0.get())[slot] = RegionRecord {
                    start: release_at,
                    size: extra,
                    in_use: false,
                };
            }
            (&mut *REGIONS.0.get())[used_idx].size = new_size;
            crate::frames::mark_free(release_at, extra);
            coalesce_free();
        }
        Ok(new_size)
    })
}

fn coalesce_free() -> usize {
    let mut n = 0usize;
    loop {
        let found = unsafe {
            let regs = &*REGIONS.0.get();
            let mut hit = None;
            'outer: for i in 0..REGION_MAX_RECORDS {
                if regs[i].in_use || regs[i].size == 0 {
                    continue;
                }
                for j in 0..REGION_MAX_RECORDS {
                    if i != j
                        && !regs[j].in_use
                        && regs[j].size != 0
                        && regs[i].start.wrapping_add(regs[i].size) == regs[j].start
                    {
                        hit = Some((i, j));
                        break 'outer;
                    }
                }
            }
            hit
        };
        match found {
            Some((keep, drop)) => {
                unsafe {
                    let add = (&*REGIONS.0.get())[drop].size;
                    (&mut *REGIONS.0.get())[keep].size += add;
                    (&mut *REGIONS.0.get())[drop] = EMPTY_RECORD;
                }
                n += 1;
            }
            None => break,
        }
    }
    n
}

fn free_record_slot() -> Option<usize> {
    unsafe {
        (&*REGIONS.0.get())
            .iter()
            .position(|r| !r.in_use && r.size == 0)
    }
}

#[allow(dead_code)]
pub fn region_free_total() -> usize {
    with_alloc_lock(|| unsafe {
        (&*REGIONS.0.get())
            .iter()
            .filter(|r| !r.in_use && r.size > 0)
            .map(|r| r.size)
            .sum()
    })
}

pub const PT_GROUP_STRIDE: usize = 0x8000;
pub const PT_GROUP_MID_OFF: usize = 0x4000;
pub const PT_POOL_GROUPS: usize = crate::frames::FRAME / PT_GROUP_STRIDE;

struct PtGroups(UnsafeCell<[u8; PT_POOL_GROUPS]>);
unsafe impl Sync for PtGroups {}

static PT_GROUPS: PtGroups = PtGroups(UnsafeCell::new([0; PT_POOL_GROUPS]));

const _: () = {
    assert!(PT_GROUP_STRIDE % (16 * 1024) == 0);
    assert!(PT_GROUP_MID_OFF == 0x4000);
    // RAM L1 + MMIO L1 + MMIO L0, after the 16 KiB Sv39x4 root.
    assert!(PT_GROUP_MID_OFF + 3 * 0x1000 <= PT_GROUP_STRIDE);
    assert!(PT_POOL_GROUPS == 64);
    assert!(PT_SLAB_START % crate::frames::FRAME == 0);
};

pub fn pt_slab_init() {
    use crate::klog::{boot_dec, boot_hex, boot_str};
    boot_str("[hivebase] page-table slab: ");
    boot_hex(PT_SLAB_START);
    boot_str(" (");
    boot_dec(PT_POOL_GROUPS);
    boot_str(" groups)\n");
}

pub fn pt_alloc() -> Result<(usize, usize), AllocError> {
    with_alloc_lock(|| unsafe {
        let groups = &mut *PT_GROUPS.0.get();
        for (i, g) in groups.iter_mut().enumerate() {
            if *g == 0 {
                *g = 1;
                let base = PT_SLAB_START + i * PT_GROUP_STRIDE;
                return Ok((base, base + PT_GROUP_MID_OFF));
            }
        }
        Err(AllocError::OutOfPageTables)
    })
}

pub fn pt_free(root: usize) -> bool {
    let base = root.wrapping_sub(PT_SLAB_START);
    if base % PT_GROUP_STRIDE != 0 {
        return false;
    }
    let i = base / PT_GROUP_STRIDE;
    if i >= PT_POOL_GROUPS {
        return false;
    }
    with_alloc_lock(|| unsafe {
        let groups = &mut *PT_GROUPS.0.get();
        if groups[i] != 0 {
            groups[i] = 0;
            return true;
        }
        false
    })
}

fn align_up(v: usize, align: usize) -> usize {
    v.checked_add(align - 1)
        .map(|x| x & !(align - 1))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_pool_512m_allocates_multiple_interactive_workspaces_and_reclaims() {
        crate::workspace::with_test_lock(|| {
            init();
            // 16 MiB low pool (0x8400_0000..0x8500_0000) + 286 MiB high pool (0x8E00_0000..0x9FE0_0000)
            let expected_total = (16 + 286) * 1024 * 1024;
            assert_eq!(region_free_total(), expected_total);

            // Allocate 4 dynamic interactive workspaces (each 32 MiB guest + 32 MiB ramdisk = 64 MiB -> 256 MiB total)
            let mut pairs = [(0usize, 0usize); 4];
            for slot in &mut pairs {
                let (guest, gsz) = region_alloc(KERNEL_GUEST_SIZE).expect("32 MiB guest alloc");
                let (ramdisk, rsz) = region_alloc(RAMDISK_SIZE).expect("32 MiB ramdisk alloc");
                assert_eq!(gsz, KERNEL_GUEST_SIZE);
                assert_eq!(rsz, RAMDISK_SIZE);
                assert!(guest >= 0x8E00_0000 && guest + gsz <= REGION_ALLOC_END);
                assert!(ramdisk >= 0x8E00_0000 && ramdisk + rsz <= REGION_ALLOC_END);
                *slot = (guest, ramdisk);
            }
            // Remaining pool: 16 MiB low + 30 MiB high = 46 MiB (enough for compute workers, too small for a 5th 64 MiB pair).
            assert_eq!(region_free_total(), expected_total - 4 * 64 * 1024 * 1024);
            let (worker, wsz) = region_alloc(REGION_BLOCK).expect("2 MiB compute worker in low pool");
            assert_eq!(worker, REGION_ALLOC_BASE);
            assert_eq!(wsz, REGION_BLOCK);
            assert!(region_free(worker, wsz));

            // Free all 4 interactive pairs in reverse order and confirm full coalesced reclaim.
            for &(guest, ramdisk) in pairs.iter().rev() {
                assert!(region_free(ramdisk, RAMDISK_SIZE));
                assert!(region_free(guest, KERNEL_GUEST_SIZE));
            }
            assert_eq!(region_free_total(), expected_total);

            // Re-allocating a full 286 MiB contiguous block proves coalescing restored the high pool intact.
            let (big, bsz) = region_alloc(286 * 1024 * 1024).expect("coalesced high pool");
            assert_eq!(big, 0x8E00_0000);
            assert_eq!(bsz, 286 * 1024 * 1024);
            assert!(region_free(big, bsz));
            assert_eq!(region_free_total(), expected_total);
        });
    }
}
