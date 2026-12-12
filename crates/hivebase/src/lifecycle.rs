//! Workspace Guest 生命周期原语（create / create_workspace_a / create_workspace_b / destroy / restart）。

use core::cell::UnsafeCell;

use crate::alloc::{self, AllocError, REGION_ALLOC_BASE};
use crate::klog::{alert_str, boot_dec, boot_hex, boot_str};
use crate::context::{
    GuestContext, GuestState, B_GUEST_SIZE, B_GUEST_START, KERNEL_GUEST_SIZE, KERNEL_GUEST_START,
    RAMDISK_SIZE, RAMDISK_START, SHARED_CACHE_SIZE, SHARED_CACHE_START,
};
#[cfg(target_arch = "riscv64")]
use crate::context::{WS_TEMPLATE_SIZE, WS_TEMPLATE_START};
use crate::mmu::{
    build_bramdisk_map, build_identity_map, build_mmio_map, build_offset_map, build_ramdisk_map,
    build_ramdisk_offset_map, build_shared_map, hfence_gvma,
};

pub const MAX_GUESTS: usize = 8;

#[derive(Clone, Copy)]
struct GuestSlot {
    in_use: bool,
    ctx: GuestContext,
}

struct Guests(UnsafeCell<[GuestSlot; MAX_GUESTS]>);
// SAFETY：槽位分配/释放与调度元数据读写经 `HS_LOCK` 保护；Guest 执行态仅由当前持有的单一 hart 访问。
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
            alert_str("[hivebase] create guest '");
            alert_str(name);
            alert_str("' DENIED: out of region\n");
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
        ctx.base_weight = crate::sched::WEIGHT_COMPUTE;
        ctx.vtime = crate::sched::global_min_vtime();
    }
    Ok(handle)
}

/// 启动期在任何 Guest 运行之前，将预装载的交互工作区纯净镜像（`sos-kernel` + 5 个根服务）
/// 备份至 HS 保留模板区 `WS_TEMPLATE_START`，确保动态交互工作区 `ws 2..7` 与 `ws 1` 重建始终洁净。
pub fn snapshot_interactive_template() {
    #[cfg(target_arch = "riscv64")]
    unsafe {
        core::ptr::copy_nonoverlapping(
            B_GUEST_START as *const u8,
            WS_TEMPLATE_START as *mut u8,
            WS_TEMPLATE_SIZE,
        );
    }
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
        build_mmio_map(
            root,
            mid,
            crate::fdt::ws_blk_mmio_pair(0),
            crate::fdt::ws_net_mmio_base(0),
        );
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
        ctx.base_weight = crate::sched::WEIGHT_DEFAULT;
        ctx.vtime = crate::sched::global_min_vtime();
    }
    boot_str("[hivebase] workspace A ('");
    boot_str(name);
    boot_str("') ready @ ");
    boot_hex(KERNEL_GUEST_START);
    boot_str(" (");
    boot_dec(KERNEL_GUEST_SIZE >> 20);
    boot_str(" MiB, hgatp root ");
    boot_hex(root);
    boot_str(")\n");
    Ok(handle)
}

/// 创建第二完整工作区 Workspace B（G 阶段偏移映射复用同一套内核/服务二进制 + 共享只读包缓存 + 独立块设备 RAM 区）。
pub fn create_workspace_b(name: &'static str, start_frozen: bool) -> Result<usize, CreateError> {
    let (root, mid) = alloc::pt_alloc().map_err(|_| CreateError::NoPageTable)?;
    let handle = match alloc_slot() {
        Some(h) => h,
        None => {
            alloc::pt_free(root);
            return Err(CreateError::GuestTableFull);
        }
    };
    unsafe {
        #[cfg(target_arch = "riscv64")]
        {
            core::ptr::copy_nonoverlapping(
                WS_TEMPLATE_START as *const u8,
                B_GUEST_START as *mut u8,
                WS_TEMPLATE_SIZE,
            );
            core::ptr::write_bytes(
                (B_GUEST_START + WS_TEMPLATE_SIZE) as *mut u8,
                0,
                B_GUEST_SIZE - WS_TEMPLATE_SIZE,
            );
            core::arch::asm!("fence.i", options(nomem, nostack, preserves_flags));
        }
        build_offset_map(root, mid, KERNEL_GUEST_START, B_GUEST_START, B_GUEST_SIZE);
        build_shared_map(root, mid, SHARED_CACHE_START, SHARED_CACHE_SIZE);
        build_bramdisk_map(root, mid);
        build_mmio_map(
            root,
            mid,
            crate::fdt::ws_blk_mmio_pair(1),
            crate::fdt::ws_net_mmio_base(1),
        );
        hfence_gvma();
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
        ctx.frozen = start_frozen;
        ctx.base_weight = crate::sched::WEIGHT_DEFAULT;
        ctx.vtime = crate::sched::global_min_vtime();
    }
    Ok(handle)
}

/// 动态分配 32 MiB 内存 + 32 MiB 私有 RAMDISK，创建完整交互式工作区（`ws 2..WS_MAX`）。
/// 初始置于 `frozen = true`，避免后台静默刷屏或空转，直到用户执行 `ws switch <id>` 或 `ws thaw <id>`。
pub fn create_interactive(name: &'static str) -> Result<usize, CreateError> {
    let (guest_hpa, guest_size) = match alloc::region_alloc(KERNEL_GUEST_SIZE) {
        Ok(ok) => ok,
        Err(AllocError::OutOfRegion) => return Err(CreateError::NoRegion),
        Err(AllocError::OutOfPageTables) => return Err(CreateError::NoPageTable),
    };
    let (ramdisk_hpa, ramdisk_size) = match alloc::region_alloc(RAMDISK_SIZE) {
        Ok(ok) => ok,
        Err(AllocError::OutOfRegion) => {
            alloc::region_free(guest_hpa, guest_size);
            return Err(CreateError::NoRegion);
        }
        Err(AllocError::OutOfPageTables) => {
            alloc::region_free(guest_hpa, guest_size);
            return Err(CreateError::NoPageTable);
        }
    };
    let (root, mid) = match alloc::pt_alloc() {
        Ok(ok) => ok,
        Err(_) => {
            alloc::region_free(ramdisk_hpa, ramdisk_size);
            alloc::region_free(guest_hpa, guest_size);
            return Err(CreateError::NoPageTable);
        }
    };
    let handle = match alloc_slot() {
        Some(h) => h,
        None => {
            alloc::pt_free(root);
            alloc::region_free(ramdisk_hpa, ramdisk_size);
            alloc::region_free(guest_hpa, guest_size);
            return Err(CreateError::GuestTableFull);
        }
    };
    unsafe {
        #[cfg(target_arch = "riscv64")]
        {
            core::ptr::copy_nonoverlapping(
                WS_TEMPLATE_START as *const u8,
                guest_hpa as *mut u8,
                WS_TEMPLATE_SIZE,
            );
            core::ptr::write_bytes(
                (guest_hpa + WS_TEMPLATE_SIZE) as *mut u8,
                0,
                KERNEL_GUEST_SIZE - WS_TEMPLATE_SIZE,
            );
            core::ptr::write_bytes(ramdisk_hpa as *mut u8, 0, RAMDISK_SIZE);
            core::arch::asm!("fence.i", options(nomem, nostack, preserves_flags));
        }
        build_offset_map(root, mid, KERNEL_GUEST_START, guest_hpa, KERNEL_GUEST_SIZE);
        build_shared_map(root, mid, SHARED_CACHE_START, SHARED_CACHE_SIZE);
        build_ramdisk_offset_map(root, mid, ramdisk_hpa);
        build_mmio_map(root, mid, None, None);
        hfence_gvma();
        let ctx = &mut (&mut *GUESTS.0.get())[handle].ctx;
        *ctx = GuestContext::new();
        ctx.handle = handle;
        ctx.name_ptr = name.as_ptr();
        ctx.name_len = name.len();
        ctx.sepc = KERNEL_GUEST_START;
        ctx.hgatp_root = root;
        ctx.region_start = guest_hpa;
        ctx.region_size = KERNEL_GUEST_SIZE;
        ctx.prefix_size = KERNEL_GUEST_SIZE;
        ctx.frozen = true;
        ctx.ramdisk_hpa = ramdisk_hpa;
        ctx.base_weight = crate::sched::WEIGHT_DEFAULT;
        ctx.vtime = crate::sched::global_min_vtime();
    }
    Ok(handle)
}

pub fn destroy(handle: usize) -> Result<(), BadHandle> {
    let (region_start, region_size, ramdisk_hpa, extra_n, extras, root) =
        crate::mp::with_hs_lock(|| unsafe {
            let slot = get_slot_mut(handle).ok_or(BadHandle)?;
            if matches!(slot.ctx.state, GuestState::Running { .. }) {
                return Err(BadHandle);
            }
            let out = (
                slot.ctx.region_start,
                slot.ctx.region_size,
                slot.ctx.ramdisk_hpa,
                slot.ctx.extra_n as usize,
                slot.ctx.extra_hpa,
                slot.ctx.hgatp_root,
            );
            slot.in_use = false;
            Ok(out)
        })?;

    for extra_hpa in extras.iter().take(extra_n) {
        let _ = alloc::region_free(*extra_hpa, crate::frames::FRAME);
    }
    if region_start >= REGION_ALLOC_BASE
        && region_start != KERNEL_GUEST_START
        && region_start != B_GUEST_START
    {
        let _ = alloc::region_free(region_start, region_size);
    }
    if ramdisk_hpa != 0 {
        let _ = alloc::region_free(ramdisk_hpa, RAMDISK_SIZE);
    }
    let _ = alloc::pt_free(root);
    Ok(())
}

pub fn ctx(handle: usize) -> Option<GuestContext> {
    get_slot(handle).map(|s| s.ctx)
}

pub unsafe fn ctx_mut(handle: usize) -> Option<&'static mut GuestContext> {
    get_slot_mut(handle).map(|s| &mut s.ctx)
}

fn alloc_slot() -> Option<usize> {
    crate::mp::with_hs_lock(|| unsafe {
        for (i, s) in (&mut *GUESTS.0.get()).iter_mut().enumerate() {
            if !s.in_use {
                s.in_use = true;
                return Some(i);
            }
        }
        None
    })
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
