//! 2MiB 物理帧池（覆盖 DTB 发现的全部物理 RAM，最大跟踪 1GiB = 512 帧）。

use core::cell::UnsafeCell;

use crate::alloc::{REGION_ALLOC_BASE, REGION_ALLOC_END};
use crate::klog::{boot_dec, boot_str};
use crate::context::{
    B_GUEST_SIZE, B_GUEST_START, B_RAMDISK_SIZE, B_RAMDISK_START, KERNEL_GUEST_SIZE,
    KERNEL_GUEST_START, RAMDISK_SIZE, RAMDISK_START, SHARED_CACHE_SIZE, SHARED_CACHE_START,
};
use crate::ram;

pub const FRAME: usize = 2 * 1024 * 1024;
pub const MAX_FRAMES: usize = 512;

struct PoolInner {
    base: usize,
    n: usize,
    reserved: [u8; MAX_FRAMES],
}

struct Pool(UnsafeCell<PoolInner>);
// SAFETY：仅决策 hart 顺序访问物理帧分配器。
unsafe impl Sync for Pool {}

static POOL: Pool = Pool(UnsafeCell::new(PoolInner {
    base: 0,
    n: 0,
    reserved: [0; MAX_FRAMES],
}));

pub fn init() {
    let map = ram::discovered();
    let base = align_up(map.base, FRAME);
    let end = align_down(map.base.wrapping_add(map.size), FRAME);
    let mut n = if end > base { (end - base) / FRAME } else { 0 };
    if n > MAX_FRAMES {
        n = MAX_FRAMES;
    }
    unsafe {
        let p = &mut *POOL.0.get();
        p.base = base;
        p.n = n;
        p.reserved = [0; MAX_FRAMES];
        // 固件、HS 代码与页表 slab
        mark_range(p, map.base, REGION_ALLOC_BASE);
        // Workspace A / B、共享只读包缓存与各自块设备区预留
        mark_range(p, KERNEL_GUEST_START, KERNEL_GUEST_START + KERNEL_GUEST_SIZE);
        mark_range(p, B_GUEST_START, B_GUEST_START + B_GUEST_SIZE);
        mark_range(p, SHARED_CACHE_START, SHARED_CACHE_START + SHARED_CACHE_SIZE);
        mark_range(p, RAMDISK_START, RAMDISK_START + RAMDISK_SIZE);
        mark_range(p, B_RAMDISK_START, B_RAMDISK_START + B_RAMDISK_SIZE);
        // 设备树末端保护帧（0x9FE00000..0xA0000000）；高于 0xA0000000 的扩展 RAM 保持自由可分！
        mark_range(p, REGION_ALLOC_END, 0xA000_0000);
    }
    let (total, reserved, free) = stats();
    boot_str("[hivebase] frames: ");
    boot_dec(total);
    boot_str(" x 2MiB (");
    boot_dec(reserved);
    boot_str(" reserved, ");
    boot_dec(free);
    boot_str(" free)\n");
}

pub fn stats() -> (usize, usize, usize) {
    let p = unsafe { &*POOL.0.get() };
    let mut reserved = 0usize;
    for i in 0..p.n {
        reserved += p.reserved[i] as usize;
    }
    (p.n, reserved, p.n - reserved)
}

#[allow(dead_code)]
pub fn alloc_frame() -> Option<usize> {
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

#[allow(dead_code)]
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

pub fn mark_used(start: usize, size: usize) {
    unsafe {
        mark_range(&mut *POOL.0.get(), start, start.wrapping_add(size));
    }
}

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
        let a = start.max(p.base);
        let b = start.wrapping_add(size).min(pool_end);
        if b <= a {
            return;
        }
        let i0 = (a - p.base) / FRAME;
        let i1 = ((b - p.base + FRAME - 1) / FRAME).min(p.n);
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
    let a = start.max(p.base);
    let b = end.min(pool_end);
    if b <= a {
        return;
    }
    let i0 = (a - p.base) / FRAME;
    let i1 = ((b - p.base + FRAME - 1) / FRAME).min(p.n);
    for i in i0..i1 {
        p.reserved[i] = 1;
    }
}

const fn align_up(x: usize, a: usize) -> usize {
    x.wrapping_add(a - 1) & !(a - 1)
}

const fn align_down(x: usize, a: usize) -> usize {
    x & !(a - 1)
}
