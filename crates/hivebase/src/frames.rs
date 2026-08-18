//! PT-2：把 PT-1 发现的 RAM 切成 2MiB HPA 帧并登记 reserved。
//!
//! 本批只做库存：不改 hgatp、不改 `REGION_*`、不发帧（`alloc_frame` = PT-3）。
//! 帧粒度与 G 阶段叶 / MM 区块 / ws grow 同构（D65 ④）。MMIO（0x10000000）
//! 不在 RAM 窗口内，不算帧。
//!
//! 保留策略（现行静态区，PT-3 才松）：
//! - `[discovered.base, REGION_ALLOC_BASE)`：固件 / DTB / HS / PT 池 / guest A·B
//! - 分配器范围内的 in-use 装配区：内核 / B2 / cache / ramdisk / B-ramdisk / B-clone
//! - `[REGION_ALLOC_END, discovered.end)`：高位 DT 余量
//!
//! 自由帧因此与现行 `region_alloc` 空闲同构（256 MiB 下 = 22）。PT-3 发帧
//! 改映射后这条同构才会破。

use core::cell::UnsafeCell;

use crate::alloc::{REGION_ALLOC_BASE, REGION_ALLOC_END};
use crate::console::{putdec, putstr};
use crate::context::{
    B_CLONE_SIZE, B_CLONE_START, B_GUEST_SIZE, B_GUEST_START, B_RAMDISK_SIZE, B_RAMDISK_START,
    KERNEL_GUEST_SIZE, KERNEL_GUEST_START, RAMDISK_SIZE, RAMDISK_START, SHARED_CACHE_SIZE,
    SHARED_CACHE_START,
};
use crate::ram;

/// 与 G 阶段叶 / `REGION_BLOCK` 同构。
pub const FRAME: usize = 2 * 1024 * 1024;
/// 静态表上限：512 × 2MiB = 1 GiB。超出则截断并打标（POC `-m` 远小于此）。
const MAX_FRAMES: usize = 512;

struct PoolInner {
    base: usize,
    n: usize,
    /// 1 = reserved，0 = free。
    reserved: [u8; MAX_FRAMES],
}

struct Pool(UnsafeCell<PoolInner>);
/// SAFETY：非 pub；单 hart 启动期写一次，之后只读。与 `alloc::Regions` 同模型。
unsafe impl Sync for Pool {}

static POOL: Pool = Pool(UnsafeCell::new(PoolInner {
    base: 0,
    n: 0,
    reserved: [0; MAX_FRAMES],
}));

/// 在 `ram::discover` + `alloc::init` 之后调用。只记账，不改映射。
pub fn init() {
    let map = ram::discovered();
    let base = align_up(map.base, FRAME);
    let end = align_down(map.base.wrapping_add(map.size), FRAME);
    let mut n = if end > base { (end - base) / FRAME } else { 0 };
    let capped = n > MAX_FRAMES;
    if capped {
        n = MAX_FRAMES;
    }
    // SAFETY：启动期单 hart，尚无并发访问者。
    unsafe {
        let p = &mut *POOL.0.get();
        p.base = base;
        p.n = n;
        p.reserved = [0; MAX_FRAMES];
        // 分配器以下：固件、HS、PT 池、guest A/B、其间空隙。
        mark_range(p, map.base, REGION_ALLOC_BASE);
        // loader / 静态 in-use（与 alloc.rs 记录 1–6 同址）。
        mark_range(p, KERNEL_GUEST_START, KERNEL_GUEST_START + KERNEL_GUEST_SIZE);
        mark_range(p, B_GUEST_START, B_GUEST_START + B_GUEST_SIZE);
        mark_range(p, SHARED_CACHE_START, SHARED_CACHE_START + SHARED_CACHE_SIZE);
        mark_range(p, RAMDISK_START, RAMDISK_START + RAMDISK_SIZE);
        mark_range(p, B_RAMDISK_START, B_RAMDISK_START + B_RAMDISK_SIZE);
        mark_range(p, B_CLONE_START, B_CLONE_START + B_CLONE_SIZE);
        // 分配器以上：DT / 高位余量。
        mark_range(p, REGION_ALLOC_END, map.base.wrapping_add(map.size));
    }
    let (total, reserved, free) = stats();
    putstr("[hivebase] PT-2 frames: ");
    putdec(total);
    putstr(" total, ");
    putdec(reserved);
    putstr(" reserved, ");
    putdec(free);
    putstr(" free (2 MiB)");
    if capped {
        putstr(" (capped at 1 GiB)");
    }
    putstr("\n");
}

pub fn stats() -> (usize, usize, usize) {
    // SAFETY：init 之后只读。
    let p = unsafe { &*POOL.0.get() };
    let mut reserved = 0usize;
    for i in 0..p.n {
        reserved += p.reserved[i] as usize;
    }
    (p.n, reserved, p.n - reserved)
}

/// 帧是否空闲（未对齐 / 越界 = 否）。
#[allow(dead_code)]
pub fn is_free(hpa: usize) -> bool {
    let p = unsafe { &*POOL.0.get() };
    if p.n == 0 || hpa < p.base {
        return false;
    }
    let off = hpa - p.base;
    if off % FRAME != 0 {
        return false;
    }
    let i = off / FRAME;
    i < p.n && p.reserved[i] == 0
}

/// 取最低地址空闲帧。PT-3 冒烟 / 日后发帧。
pub fn alloc_frame() -> Option<usize> {
    // SAFETY：单 hart。
    unsafe {
        let p = &mut *POOL.0.get();
        for i in 0..p.n {
            if p.reserved[i] == 0 {
                p.reserved[i] = 1;
                return Some(p.base + i * FRAME);
            }
        }
    }
    None
}

/// 归还 `alloc_frame` 取出的帧。越界 / 未占用 = false。
pub fn free_frame(hpa: usize) -> bool {
    unsafe {
        let p = &mut *POOL.0.get();
        if p.n == 0 || hpa < p.base {
            return false;
        }
        let off = hpa - p.base;
        if off % FRAME != 0 {
            return false;
        }
        let i = off / FRAME;
        if i >= p.n || p.reserved[i] == 0 {
            return false;
        }
        p.reserved[i] = 0;
        true
    }
}

/// `region_*` 同步：把区间标占用（部分重叠的整帧都占）。
pub fn mark_used(start: usize, size: usize) {
    unsafe {
        mark_range(&mut *POOL.0.get(), start, start.wrapping_add(size));
    }
}

/// `region_*` 同步：把区间标空闲。
pub fn mark_free(start: usize, size: usize) {
    if size == 0 {
        return;
    }
    unsafe {
        let p = &mut *POOL.0.get();
        if p.n == 0 {
            return;
        }
        let pool_end = p.base.wrapping_add(p.n.saturating_mul(FRAME));
        let a = if start < p.base { p.base } else { start };
        let end = start.wrapping_add(size);
        let b = if end > pool_end { pool_end } else { end };
        if b <= a {
            return;
        }
        let i0 = (a - p.base) / FRAME;
        let i1 = (b - p.base + FRAME - 1) / FRAME;
        let i1 = if i1 > p.n { p.n } else { i1 };
        for i in i0..i1 {
            p.reserved[i] = 0;
        }
    }
}

fn mark_range(p: &mut PoolInner, start: usize, end: usize) {
    if p.n == 0 || end <= start {
        return;
    }
    let pool_end = p.base.wrapping_add(p.n.saturating_mul(FRAME));
    let a = if start < p.base { p.base } else { start };
    let b = if end > pool_end { pool_end } else { end };
    if b <= a {
        return;
    }
    let i0 = (a - p.base) / FRAME;
    let i1 = (b - p.base + FRAME - 1) / FRAME;
    let i1 = if i1 > p.n { p.n } else { i1 };
    for i in i0..i1 {
        p.reserved[i] = 1;
    }
}

fn align_up(x: usize, a: usize) -> usize {
    x.wrapping_add(a - 1) & !(a - 1)
}

fn align_down(x: usize, a: usize) -> usize {
    x & !(a - 1)
}
