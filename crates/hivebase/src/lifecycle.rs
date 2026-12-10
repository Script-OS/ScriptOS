//! Workspace Guest 生命周期原语（create / create_workspace_a / create_workspace_b / destroy / restart）。

use core::cell::UnsafeCell;

use crate::alloc::{self, AllocError, REGION_ALLOC_BASE};
use crate::console::{putdec, puthex, putstr};
use crate::context::{
    GuestContext, GuestState, B_GUEST_SIZE, B_GUEST_START, KERNEL_GUEST_SIZE, KERNEL_GUEST_START,
    RAMDISK_SIZE, RAMDISK_START, SHARED_CACHE_SIZE, SHARED_CACHE_START,
};
use crate::mmu::{
    build_bramdisk_map, build_identity_map, build_mmio_map, build_offset_map, build_ramdisk_map,
    build_shared_map,
};

pub const MAX_GUESTS: usize = 8;

#[derive(Clone, Copy)]
struct GuestSlot {
    in_use: bool,
    ctx: GuestContext,
}

struct Guests(UnsafeCell<[GuestSlot; MAX_GUESTS]>);
// SAFETY：仅决策 hart 顺序访问 Guest 表。
unsafe impl Sync for Guests {}

static GUESTS: Guests = Guests(UnsafeCell::new(
    [GuestSlot {
        in_use: false,
        ctx: GuestContext::new(),
    }; MAX_GUESTS],
));

#[derive(Debug, PartialEq, Eq)]
pub enum CreateError {
    NoRegion,
    NoPageTable,
    GuestTableFull,
}

#[derive(Debug, PartialEq, Eq)]
pub struct BadHandle;

/// 动态分配空闲 HPA 区域并创建轻量 Guest。
pub fn create(
    name: &'static str,
    size: usize,
    image_start: *const u8,
    image_end: *const u8,
) -> Result<usize, CreateError> {
    let (region_start, region_size) = match alloc::region_alloc(size) {
        Ok(ok) => ok,
        Err(AllocError::OutOfRegion) => {
            putstr("[hivebase] create guest '");
            putstr(name);
            putstr("' DENIED: out of region\n");
            return Err(CreateError::NoRegion);
        }
        Err(AllocError::OutOfPageTables) => return Err(CreateError::NoPageTable),
    };
    let (root, mid) = match alloc::pt_alloc() {
        Ok(ok) => ok,
        Err(_) => {
            alloc::region_free(region_start, region_size);
            return Err(CreateError::NoPageTable);
        }
    };
    let handle = match alloc_slot() {
        Some(h) => h,
        None => {
            alloc::region_free(region_start, region_size);
            alloc::pt_free(root);
            return Err(CreateError::GuestTableFull);
        }
    };
    unsafe {
        build_identity_map(root, mid, region_start, region_size);
        let image_len = image_end as usize - image_start as usize;
        let dst = region_start as *mut u8;
        core::ptr::write_bytes(dst, 0, region_size);
        core::ptr::copy_nonoverlapping(image_start, dst, image_len);
        let ctx = &mut (&mut *GUESTS.0.get())[handle].ctx;
        *ctx = GuestContext::new();
        ctx.handle = handle;
        ctx.name_ptr = name.as_ptr();
        ctx.name_len = name.len();
        ctx.sepc = region_start;
        ctx.hgatp_root = root;
        ctx.region_start = region_start;
        ctx.region_size = region_size;
        ctx.prefix_size = region_size;
        ctx.image_start = image_start;
        ctx.image_len = image_len;
    }
    Ok(handle)
}

/// 创建主工作区 Workspace A（恒等映射 `0x85000000..0x87000000` + 共享包缓存 R|X + 块设备 RAM 区 + MMIO）。
pub fn create_workspace_a(name: &'static str) -> Result<usize, CreateError> {
    let (root, mid) = alloc::pt_alloc().map_err(|_| CreateError::NoPageTable)?;
    let handle = match alloc_slot() {
        Some(h) => h,
        None => {
            alloc::pt_free(root);
            return Err(CreateError::GuestTableFull);
        }
    };
    unsafe {
        build_identity_map(root, mid, KERNEL_GUEST_START, KERNEL_GUEST_SIZE);
        build_shared_map(root, mid, SHARED_CACHE_START, SHARED_CACHE_SIZE);
        build_ramdisk_map(root, mid, RAMDISK_START, RAMDISK_SIZE);
        build_mmio_map(root, mid, shared::virt_mmio::BLOCK[0]);
        let ctx = &mut (&mut *GUESTS.0.get())[handle].ctx;
        *ctx = GuestContext::new();
        ctx.handle = handle;
        ctx.name_ptr = name.as_ptr();
        ctx.name_len = name.len();
        ctx.sepc = KERNEL_GUEST_START;
        ctx.hgatp_root = root;
        ctx.region_start = KERNEL_GUEST_START;
        ctx.region_size = KERNEL_GUEST_SIZE;
        ctx.prefix_size = KERNEL_GUEST_SIZE;
    }
    putstr("[hivebase] workspace A ('");
    putstr(name);
    putstr("') ready @ ");
    puthex(KERNEL_GUEST_START);
    putstr(" (");
    putdec(KERNEL_GUEST_SIZE >> 20);
    putstr(" MiB, hgatp root ");
    puthex(root);
    putstr(")\n");
    Ok(handle)
}

/// 创建第二完整工作区 Workspace B（G 阶段偏移映射复用同一套内核/服务二进制 + 共享只读包缓存 + 独立块设备 RAM 区）。
pub fn create_workspace_b(name: &'static str) -> Result<usize, CreateError> {
    let (root, mid) = alloc::pt_alloc().map_err(|_| CreateError::NoPageTable)?;
    let handle = match alloc_slot() {
        Some(h) => h,
        None => {
            alloc::pt_free(root);
            return Err(CreateError::GuestTableFull);
        }
    };
    unsafe {
        build_offset_map(root, mid, KERNEL_GUEST_START, B_GUEST_START, B_GUEST_SIZE);
        build_shared_map(root, mid, SHARED_CACHE_START, SHARED_CACHE_SIZE);
        build_bramdisk_map(root, mid);
        build_mmio_map(root, mid, shared::virt_mmio::BLOCK[1]);
        let ctx = &mut (&mut *GUESTS.0.get())[handle].ctx;
        *ctx = GuestContext::new();
        ctx.handle = handle;
        ctx.name_ptr = name.as_ptr();
        ctx.name_len = name.len();
        ctx.sepc = KERNEL_GUEST_START;
        ctx.hgatp_root = root;
        ctx.region_start = B_GUEST_START;
        ctx.region_size = B_GUEST_SIZE;
        ctx.prefix_size = B_GUEST_SIZE;
    }
    Ok(handle)
}

pub fn destroy(handle: usize) -> Result<(), BadHandle> {
    unsafe {
        let slot = get_slot_mut(handle).ok_or(BadHandle)?;
        if matches!(slot.ctx.state, GuestState::Running { .. }) {
            return Err(BadHandle);
        }
        let region_start = slot.ctx.region_start;
        let region_size = slot.ctx.region_size;
        let extra_n = slot.ctx.extra_n as usize;
        let extras = slot.ctx.extra_hpa;
        let root = slot.ctx.hgatp_root;
        for extra_hpa in extras.iter().take(extra_n) {
            let _ = alloc::region_free(*extra_hpa, crate::frames::FRAME);
        }
        if region_start >= REGION_ALLOC_BASE {
            let _ = alloc::region_free(region_start, region_size);
        }
        let _ = alloc::pt_free(root);
        slot.in_use = false;
        Ok(())
    }
}

pub fn ctx(handle: usize) -> Option<GuestContext> {
    get_slot(handle).map(|s| s.ctx)
}

pub unsafe fn ctx_mut(handle: usize) -> Option<&'static mut GuestContext> {
    get_slot_mut(handle).map(|s| &mut s.ctx)
}

fn alloc_slot() -> Option<usize> {
    unsafe {
        for (i, s) in (&mut *GUESTS.0.get()).iter_mut().enumerate() {
            if !s.in_use {
                s.in_use = true;
                return Some(i);
            }
        }
    }
    None
}

fn get_slot(handle: usize) -> Option<&'static GuestSlot> {
    unsafe {
        if handle < MAX_GUESTS && (&*GUESTS.0.get())[handle].in_use {
            Some(&(&*GUESTS.0.get())[handle])
        } else {
            None
        }
    }
}

unsafe fn get_slot_mut(handle: usize) -> Option<&'static mut GuestSlot> {
    if handle < MAX_GUESTS && (&*GUESTS.0.get())[handle].in_use {
        Some(&mut (&mut *GUESTS.0.get())[handle])
    } else {
        None
    }
}

#[cfg(test)]
pub(crate) fn test_set_slot(handle: usize, in_use: bool, ctx: GuestContext) {
    unsafe {
        let slot = &mut (&mut *GUESTS.0.get())[handle];
        slot.in_use = in_use;
        slot.ctx = ctx;
    }
}

#[cfg(test)]
pub(crate) fn test_get_slot(handle: usize) -> (bool, GuestContext) {
    unsafe {
        let slot = (&*GUESTS.0.get())[handle];
        (slot.in_use, slot.ctx)
    }
}
