//! VS 级 Sv39 页表管理：内核区（U=0）共享，用户进程地址空间（U=1）彼此独立。
//!
//! 同时支持 2MiB 大页原语（`map_block` / `unmap_block`）与 4KiB 细粒度叶页表原语
//! （`map_page` / `unmap_page`，强制执行硬件 W^X 约束并支持未映射 Guard Page）。
//! 微内核只提供 GVA ↔ GPA 映射机制，物理帧/页分配策略由用户态 `service-mm` 持有。

use core::cell::UnsafeCell;

use shared::Error;

use crate::console::{putdec, puthex, putstr};
use crate::proc;

const PTE_V: usize = 1 << 0;
const PTE_R: usize = 1 << 1;
const PTE_W: usize = 1 << 2;
const PTE_X: usize = 1 << 3;
const PTE_U: usize = 1 << 4;
const PTE_A: usize = 1 << 6;
const PTE_D: usize = 1 << 7;
const PTE_RWX_MASK: usize = PTE_R | PTE_W | PTE_X;

const PTE_KERNEL_LEAF: usize = PTE_V | PTE_R | PTE_W | PTE_X | PTE_A | PTE_D;
const PTE_KERNEL_RO_LEAF: usize = PTE_V | PTE_R | PTE_A | PTE_D;
const PTE_USER_COMMON: usize = PTE_V | PTE_U | PTE_A | PTE_D;
const PTE_CACHE_LEAF: usize = PTE_V | PTE_R | PTE_U | PTE_A | PTE_D;
const PTE_MMIO_KERNEL_LEAF: usize = PTE_V | PTE_R | PTE_W | PTE_A | PTE_D;

pub const KERNEL_VBASE: usize = 0x8500_0000;
pub const KERNEL_VSIZE: usize = 0x0200_0000; // 32MiB 基础 Workspace 窗口
/// 交互式工作区在线弹性扩容上界（`0x8700_0000..0x8900_0000` 最多 +32MiB G-stage 扩容窗，总计至多 64MiB）。
pub const KERNEL_EXPAND_END: usize = 0x8900_0000;
pub const PAGE_SIZE: usize = 4096;
pub const MEGAPAGE: usize = 2 * 1024 * 1024;
pub const USER_VBASE: usize = 0x4000_0000;
pub const USER_VEND: usize = 0x8000_0000;

pub const CACHE_VBASE: usize = 0x8900_0000;
pub const CACHE_VSIZE: usize = 0x0100_0000; // 16MiB 共享只读包缓存
/// 包目录槽（2MiB 大页 `0x8960_0000..0x8980_0000`）：内核态 `U=0` 只读，用户态仅允许经 `KCAP_DEV_MAP` 只读私密映射。
pub const PKG_CATALOG_GPA: usize = 0x8960_0000;

pub const RAMDISK_VBASE: usize = 0x8A00_0000;
pub const RAMDISK_VSIZE: usize = 0x0200_0000; // 32MiB 块设备窗口

pub const MMIO_VBASE: usize = 0x1000_0000;
pub const MMIO_VSIZE: usize = 0x0020_0000; // 2MiB VirtIO MMIO 窗口

/// 内核自身独占首帧 `0x85000000..0x85200000`；`0x85200000` 首 4KiB 页为 VU idle 桩，`0x85201000..` 为 4KiB W^X 引导根服务包与 MM 统一页池。
pub const IMG_GPA_MIN: usize = KERNEL_VBASE + MEGAPAGE;
pub const IDLE_GPA: usize = shared::boot_bundle::IDLE_CODE_GPA;
pub const BOOT_BUNDLE_GPA: usize = shared::boot_bundle::BOOT_BUNDLE_GPA;

const PT_ENTRIES: usize = 512;
/// 4KiB L0 页表静态池容量（192 × 4KiB = 768KiB，覆盖 32 个并发 4KiB PIE 服务与应用进程）。
const L0_POOL_CAP: usize = 192;

const _: () = {
    assert!(IDLE_GPA == IMG_GPA_MIN);
    assert!(BOOT_BUNDLE_GPA == IDLE_GPA + PAGE_SIZE);
    assert!(KERNEL_VBASE + KERNEL_VSIZE <= KERNEL_EXPAND_END);
    assert!(KERNEL_EXPAND_END == CACHE_VBASE);
    assert!(CACHE_VBASE == 0x8900_0000 && CACHE_VSIZE == 0x0100_0000);
    assert!(
        PKG_CATALOG_GPA % MEGAPAGE == 0
            && PKG_CATALOG_GPA >= CACHE_VBASE
            && PKG_CATALOG_GPA + MEGAPAGE <= CACHE_VBASE + CACHE_VSIZE
    );
    assert!(RAMDISK_VBASE == CACHE_VBASE + CACHE_VSIZE && RAMDISK_VSIZE == 0x0200_0000);
    assert!(MMIO_VBASE == 0x1000_0000 && MMIO_VSIZE == MEGAPAGE);
};

#[repr(align(4096))]
struct PageTable(UnsafeCell<[usize; PT_ENTRIES]>);
unsafe impl Sync for PageTable {}

#[repr(align(4096))]
struct ProcTables(UnsafeCell<[[usize; PT_ENTRIES]; proc::MAX_PROCS]>);
unsafe impl Sync for ProcTables {}

#[repr(align(4096))]
struct L0Tables(UnsafeCell<[[usize; PT_ENTRIES]; L0_POOL_CAP]>);
unsafe impl Sync for L0Tables {}

struct L0Used(UnsafeCell<[bool; L0_POOL_CAP]>);
unsafe impl Sync for L0Used {}

static KERNEL_ROOT: PageTable = PageTable(UnsafeCell::new([0; PT_ENTRIES]));
static KERNEL_MID_KERNEL: PageTable = PageTable(UnsafeCell::new([0; PT_ENTRIES]));
static KERNEL_MID_MMIO: PageTable = PageTable(UnsafeCell::new([0; PT_ENTRIES]));
static PROC_ROOTS: ProcTables = ProcTables(UnsafeCell::new([[0; PT_ENTRIES]; proc::MAX_PROCS]));
static PROC_MIDS_USER: ProcTables = ProcTables(UnsafeCell::new([[0; PT_ENTRIES]; proc::MAX_PROCS]));
static L0_POOL: L0Tables = L0Tables(UnsafeCell::new([[0; PT_ENTRIES]; L0_POOL_CAP]));
static L0_USED: L0Used = L0Used(UnsafeCell::new([false; L0_POOL_CAP]));

pub fn satp_value() -> usize {
    (8usize << 60) | (&KERNEL_ROOT as *const PageTable as usize >> 12)
}

pub fn proc_satp(pid: usize) -> usize {
    let root = unsafe { (PROC_ROOTS.0.get() as *const [usize; PT_ENTRIES]).add(pid) };
    (8usize << 60) | ((root as usize) >> 12)
}

fn va_block_valid(va: usize) -> bool {
    va % MEGAPAGE == 0 && (USER_VBASE..USER_VEND).contains(&va)
}

fn va_page_valid(va: usize) -> bool {
    va % PAGE_SIZE == 0 && (USER_VBASE..USER_VEND).contains(&va)
}

pub fn gpa_valid(
    gpa: usize,
    writable: bool,
    executable: bool,
    allow_dev: bool,
) -> Result<(), Error> {
    if gpa % MEGAPAGE != 0 {
        return Err(Error::InvalidArg);
    }
    let Some(end) = gpa.checked_add(MEGAPAGE) else {
        return Err(Error::InvalidArg);
    };
    if (PKG_CATALOG_GPA..PKG_CATALOG_GPA + MEGAPAGE).contains(&gpa) {
        if !allow_dev {
            return Err(Error::CapDenied);
        }
        if writable || executable {
            return Err(Error::InvalidArg);
        }
        return Ok(());
    }
    let in_ws = gpa >= IMG_GPA_MIN && end <= KERNEL_EXPAND_END;
    let in_cache = !writable && gpa >= CACHE_VBASE && end <= CACHE_VBASE + CACHE_VSIZE;
    if in_ws || in_cache {
        return Ok(());
    }
    let in_ramdisk = gpa >= RAMDISK_VBASE && end <= RAMDISK_VBASE + RAMDISK_VSIZE;
    if in_ramdisk {
        if !allow_dev {
            return Err(Error::CapDenied);
        }
        if executable {
            return Err(Error::InvalidArg);
        }
        return Ok(());
    }
    Err(Error::InvalidArg)
}

pub fn gpa_page_valid(
    gpa: usize,
    writable: bool,
    executable: bool,
    allow_dev: bool,
) -> Result<(), Error> {
    if gpa % PAGE_SIZE != 0 {
        return Err(Error::InvalidArg);
    }
    let Some(end) = gpa.checked_add(PAGE_SIZE) else {
        return Err(Error::InvalidArg);
    };
    if (PKG_CATALOG_GPA..PKG_CATALOG_GPA + MEGAPAGE).contains(&gpa) {
        if !allow_dev {
            return Err(Error::CapDenied);
        }
        if writable || executable {
            return Err(Error::InvalidArg);
        }
        return Ok(());
    }
    let in_ws = gpa >= IMG_GPA_MIN && end <= KERNEL_EXPAND_END;
    let in_cache = !writable && gpa >= CACHE_VBASE && end <= CACHE_VBASE + CACHE_VSIZE;
    if in_ws || in_cache {
        return Ok(());
    }
    // 硬件不变量：QEMU 16550 UART 页（0x1000_0000）永不以 U=1 映射进任何用户进程。
    if gpa == MMIO_VBASE {
        return Err(Error::CapDenied);
    }
    let in_mmio = gpa >= MMIO_VBASE + PAGE_SIZE && end <= MMIO_VBASE + MMIO_VSIZE;
    if in_mmio {
        if !allow_dev {
            return Err(Error::CapDenied);
        }
        if executable {
            return Err(Error::InvalidArg);
        }
        return Ok(());
    }
    Err(Error::InvalidArg)
}

fn perm_valid(perm: usize) -> bool {
    perm != 0 && perm <= 7
}

/// 4KiB 细粒度页权限校验：必须可读（RISC-V Sv39 禁止只写无读 PTE），且严格执行 W^X（禁止同时置 W 与 X）。
fn perm_page_wx_valid(perm: usize) -> bool {
    if perm == 0 || perm > 7 || (perm & 0b001) == 0 {
        return false;
    }
    let w = (perm & 0b010) != 0;
    let x = (perm & 0b100) != 0;
    !(w && x)
}

unsafe fn alloc_l0_table() -> Option<usize> {
    let used = &mut *L0_USED.0.get();
    let idx = used.iter().position(|u| !*u)?;
    used[idx] = true;
    let tbl = (L0_POOL.0.get() as *mut [usize; PT_ENTRIES]).add(idx);
    (*tbl).fill(0);
    Some(tbl as usize)
}

unsafe fn free_l0_table_by_addr(addr: usize) {
    let base = L0_POOL.0.get() as usize;
    if addr < base {
        return;
    }
    let off = addr - base;
    if off % PAGE_SIZE != 0 {
        return;
    }
    let idx = off / PAGE_SIZE;
    if idx < L0_POOL_CAP {
        let tbl = (L0_POOL.0.get() as *mut [usize; PT_ENTRIES]).add(idx);
        (*tbl).fill(0);
        (&mut *L0_USED.0.get())[idx] = false;
    }
}

#[inline]
fn is_l1_nonleaf(pte: usize) -> bool {
    (pte & PTE_V) != 0 && (pte & PTE_RWX_MASK) == 0
}

pub fn init() {
    unsafe {
        let root = &mut *KERNEL_ROOT.0.get();
        let mid_kernel = &mut *KERNEL_MID_KERNEL.0.get();
        let mid_mmio = &mut *KERNEL_MID_MMIO.0.get();
        root.fill(0);
        mid_kernel.fill(0);
        mid_mmio.fill(0);
        (*L0_USED.0.get()).fill(false);

        root[2] = (&KERNEL_MID_KERNEL as *const PageTable as usize >> 2) | PTE_V;
        root[0] = (&KERNEL_MID_MMIO as *const PageTable as usize >> 2) | PTE_V;

        // 内核窗口 0x85000000..0x89000000（U=0，涵盖基础 32MiB 与 +32MiB 在线弹性扩容 GPA 窗口）
        let mut addr = KERNEL_VBASE;
        let mut idx = (KERNEL_VBASE >> 21) & 0x1FF;
        for _ in 0..((KERNEL_EXPAND_END - KERNEL_VBASE) / MEGAPAGE) {
            mid_kernel[idx] = (addr >> 2) | PTE_KERNEL_LEAF;
            idx += 1;
            addr += MEGAPAGE;
        }

        // 共享包缓存窗口 0x89000000..0x8A000000（默认 U=1 只读；包目录槽 0x89600000 为 U=0 只读，仅授权服务经 KCAP_DEV_MAP 私密映射）
        let mut addr = CACHE_VBASE;
        let mut idx = (CACHE_VBASE >> 21) & 0x1FF;
        for _ in 0..(CACHE_VSIZE / MEGAPAGE) {
            let leaf = if addr == PKG_CATALOG_GPA {
                PTE_KERNEL_RO_LEAF
            } else {
                PTE_CACHE_LEAF
            };
            mid_kernel[idx] = (addr >> 2) | leaf;
            idx += 1;
            addr += MEGAPAGE;
        }

        // VirtIO MMIO 窗口 0x10000000..0x10200000（仅 U=0 内核页表可见，绝不挂入任何用户进程根）
        let mut addr = MMIO_VBASE;
        let mut idx = (MMIO_VBASE >> 21) & 0x1FF;
        for _ in 0..(MMIO_VSIZE / MEGAPAGE) {
            mid_mmio[idx] = (addr >> 2) | PTE_MMIO_KERNEL_LEAF;
            idx += 1;
            addr += MEGAPAGE;
        }
    }

    crate::csr::write_satp(satp_value());
    sfence_vma();
}

pub fn init_proc_root(pid: usize) {
    unsafe {
        let root = &mut *(PROC_ROOTS.0.get() as *mut [usize; PT_ENTRIES]).add(pid);
        let mid = &mut *(PROC_MIDS_USER.0.get() as *mut [usize; PT_ENTRIES]).add(pid);
        root.fill(0);
        mid.fill(0);
        root[0] = 0;
        root[1] = (mid.as_ptr() as usize >> 2) | PTE_V;
        root[2] = (&KERNEL_MID_KERNEL as *const PageTable as usize >> 2) | PTE_V;
    }
}

pub fn teardown_proc_root(pid: usize) {
    if crate::csr::read_satp() == proc_satp(pid) {
        crate::csr::write_satp(satp_value());
    }
    unsafe {
        let mid = &mut *(PROC_MIDS_USER.0.get() as *mut [usize; PT_ENTRIES]).add(pid);
        for pte in mid.iter_mut() {
            if is_l1_nonleaf(*pte) {
                free_l0_table_by_addr((*pte >> 10) << 12);
            }
            *pte = 0;
        }
        let root = &mut *(PROC_ROOTS.0.get() as *mut [usize; PT_ENTRIES]).add(pid);
        root.fill(0);
    }
    sfence_vma();
}

pub fn map_block(pid: usize, va: usize, gpa: usize, perm: usize, allow_dev: bool) -> Error {
    if !proc::is_alive(pid) {
        return Error::InvalidPid;
    }
    if !va_block_valid(va) || !perm_valid(perm) {
        return Error::InvalidArg;
    }
    let writable = (perm & 0b010) != 0;
    let executable = (perm & 0b100) != 0;
    if let Err(err) = gpa_valid(gpa, writable, executable, allow_dev) {
        return err;
    }
    let l1_idx = (va >> 21) & (PT_ENTRIES - 1);
    unsafe {
        let mid = &mut *(PROC_MIDS_USER.0.get() as *mut [usize; PT_ENTRIES]).add(pid);
        if is_l1_nonleaf(mid[l1_idx]) {
            return Error::InvalidArg;
        }
        mid[l1_idx] = (gpa >> 2) | PTE_USER_COMMON | (perm << 1);
    }
    sfence_vma();
    Error::Success
}

pub fn unmap_block(pid: usize, va: usize) -> Error {
    if !proc::is_alive(pid) {
        return Error::InvalidPid;
    }
    if !va_block_valid(va) {
        return Error::InvalidArg;
    }
    let l1_idx = (va >> 21) & (PT_ENTRIES - 1);
    unsafe {
        let mid = &mut *(PROC_MIDS_USER.0.get() as *mut [usize; PT_ENTRIES]).add(pid);
        if is_l1_nonleaf(mid[l1_idx]) {
            free_l0_table_by_addr((mid[l1_idx] >> 10) << 12);
        }
        mid[l1_idx] = 0;
    }
    sfence_vma();
    Error::Success
}

/// 映射单个 4KiB 物理页到指定进程地址空间，强制 W^X。
pub fn map_page(pid: usize, va: usize, gpa: usize, perm: usize, allow_dev: bool) -> Error {
    if !proc::is_alive(pid) {
        return Error::InvalidPid;
    }
    if !va_page_valid(va) || !perm_page_wx_valid(perm) {
        return Error::InvalidArg;
    }
    let writable = (perm & 0b010) != 0;
    let executable = (perm & 0b100) != 0;
    if let Err(err) = gpa_page_valid(gpa, writable, executable, allow_dev) {
        return err;
    }
    let l1_idx = (va >> 21) & (PT_ENTRIES - 1);
    let l0_idx = (va >> 12) & (PT_ENTRIES - 1);
    unsafe {
        let mid = &mut *(PROC_MIDS_USER.0.get() as *mut [usize; PT_ENTRIES]).add(pid);
        let l1_pte = mid[l1_idx];
        let l0_addr = if l1_pte == 0 {
            let Some(new_l0) = alloc_l0_table() else {
                return Error::NoFreeSlot;
            };
            mid[l1_idx] = (new_l0 >> 2) | PTE_V;
            new_l0
        } else if is_l1_nonleaf(l1_pte) {
            (l1_pte >> 10) << 12
        } else {
            // 已存在 2MiB 大页映射，拒绝在不先解映射大页的情况下混挂 4KiB 页。
            return Error::InvalidArg;
        };
        let l0 = &mut *(l0_addr as *mut [usize; PT_ENTRIES]);
        l0[l0_idx] = ((gpa >> 12) << 10) | PTE_USER_COMMON | (perm << 1);
    }
    sfence_vma();
    Error::Success
}

/// 解除单个 4KiB 页映射；若所属 L0 页表已全空则自动回收归池。
pub fn unmap_page(pid: usize, va: usize) -> Error {
    if !proc::is_alive(pid) {
        return Error::InvalidPid;
    }
    if !va_page_valid(va) {
        return Error::InvalidArg;
    }
    let l1_idx = (va >> 21) & (PT_ENTRIES - 1);
    let l0_idx = (va >> 12) & (PT_ENTRIES - 1);
    unsafe {
        let mid = &mut *(PROC_MIDS_USER.0.get() as *mut [usize; PT_ENTRIES]).add(pid);
        let l1_pte = mid[l1_idx];
        if !is_l1_nonleaf(l1_pte) {
            return if l1_pte == 0 {
                Error::Success
            } else {
                Error::InvalidArg
            };
        }
        let l0_addr = (l1_pte >> 10) << 12;
        let l0 = &mut *(l0_addr as *mut [usize; PT_ENTRIES]);
        l0[l0_idx] = 0;
        if l0.iter().all(|&e| e == 0) {
            free_l0_table_by_addr(l0_addr);
            mid[l1_idx] = 0;
        }
    }
    sfence_vma();
    Error::Success
}

/// 检查用户虚址 `va` 在进程 `pid` 的 Sv39 页表中是否已解析到有效叶表项（零分配）。
/// 用于在缺页异常中区分「弹性栈区未映射页」与「已映射页权限违例（如写 RX 代码页）」。
pub fn is_user_mapped(pid: usize, va: usize) -> bool {
    if pid >= proc::MAX_PROCS || !(USER_VBASE..USER_VEND).contains(&va) {
        return false;
    }
    unsafe {
        let root = &*(PROC_ROOTS.0.get() as *const [usize; PT_ENTRIES]).add(pid);
        if (root[1] & PTE_V) == 0 {
            return false;
        }
        let mid = &*(PROC_MIDS_USER.0.get() as *const [usize; PT_ENTRIES]).add(pid);
        let l1_pte = mid[(va >> 21) & (PT_ENTRIES - 1)];
        if (l1_pte & PTE_V) == 0 {
            return false;
        }
        if is_l1_nonleaf(l1_pte) {
            let l0_addr = (l1_pte >> 10) << 12;
            let l0 = &*(l0_addr as *const [usize; PT_ENTRIES]);
            let l0_pte = l0[(va >> 12) & (PT_ENTRIES - 1)];
            (l0_pte & PTE_V) != 0 && (l0_pte & PTE_RWX_MASK) != 0
        } else {
            (l1_pte & PTE_RWX_MASK) != 0
        }
    }
}

pub fn translate_user(pid: usize, va: usize) -> Option<usize> {
    translate_user_perm(pid, va, false, false)
}

pub fn translate_user_write(pid: usize, va: usize) -> Option<usize> {
    translate_user_perm(pid, va, true, false)
}

pub fn translate_user_exec(pid: usize, va: usize) -> Option<usize> {
    translate_user_perm(pid, va, false, true)
}

fn translate_user_perm(pid: usize, va: usize, need_write: bool, need_exec: bool) -> Option<usize> {
    if pid >= proc::MAX_PROCS || !(USER_VBASE..USER_VEND).contains(&va) {
        return None;
    }
    unsafe {
        let root = &*(PROC_ROOTS.0.get() as *const [usize; PT_ENTRIES]).add(pid);
        if root[1] & PTE_V == 0 {
            return None;
        }
        let mid = &*(PROC_MIDS_USER.0.get() as *const [usize; PT_ENTRIES]).add(pid);
        let l1_pte = mid[(va >> 21) & (PT_ENTRIES - 1)];
        if l1_pte & PTE_V == 0 {
            return None;
        }
        let (pte, gpa) = if is_l1_nonleaf(l1_pte) {
            let l0_addr = (l1_pte >> 10) << 12;
            let l0 = &*(l0_addr as *const [usize; PT_ENTRIES]);
            let l0_pte = l0[(va >> 12) & (PT_ENTRIES - 1)];
            if l0_pte & PTE_V == 0 {
                return None;
            }
            (l0_pte, ((l0_pte >> 10) << 12) | (va & (PAGE_SIZE - 1)))
        } else {
            (l1_pte, ((l1_pte >> 19) << 21) | (va & (MEGAPAGE - 1)))
        };
        if (pte & PTE_U) == 0 || (pte & PTE_R) == 0 {
            return None;
        }
        if need_write && (pte & PTE_W) == 0 {
            return None;
        }
        if need_exec && (pte & PTE_X) == 0 {
            return None;
        }
        // S 态内核仅恒等映射 Workspace RAM（可读写）与共享包缓存（只读）；拒绝 MMIO/RAMDISK GPA 防止 S 态缺页 panic。
        let in_ws = (IMG_GPA_MIN..KERNEL_EXPAND_END).contains(&gpa);
        let in_cache = (CACHE_VBASE..CACHE_VBASE + CACHE_VSIZE).contains(&gpa);
        if need_write {
            if !in_ws {
                return None;
            }
        } else if !in_ws && !in_cache {
            return None;
        }
        Some(gpa)
    }
}

pub fn diag_dump() {
    unsafe {
        putstr("[sos-kernel][diag] satp=");
        puthex(crate::csr::read_satp());
        putstr(" sstatus=");
        puthex(crate::csr::read_sstatus());
        putstr("\n");
        for i in 0..proc::MAX_PROCS {
            if proc::is_alive(i) {
                let mid = &*(PROC_MIDS_USER.0.get() as *const [usize; PT_ENTRIES]).add(i);
                putstr("[sos-kernel][diag] pid ");
                putdec(i);
                putstr(" mid[0]=");
                puthex(mid[0]);
                putstr(" mid[2]=");
                puthex(mid[2]);
                putstr("\n");
            }
        }
    }
}

#[inline]
fn sfence_vma() {
    unsafe {
        core::arch::asm!("sfence.vma", options(nostack, preserves_flags));
    }
}
