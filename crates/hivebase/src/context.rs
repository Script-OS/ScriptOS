//! Guest 上下文、运行状态与物理内存布局常量。

#[cfg(target_arch = "riscv64")]
use core::arch::global_asm;

#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("hs_entry.S"));
#[cfg(target_arch = "riscv64")]
global_asm!(include_str!("guest_w.S"));

/// Guest 运行状态（单所有权：任一时刻最多在一个 hart 上 `Running`）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(C, u8)]
pub enum GuestState {
    Ready,
    Running { hart: u8 },
    Dead,
    Done,
}

impl GuestState {
    pub fn is_live(self) -> bool {
        matches!(self, GuestState::Ready | GuestState::Running { .. })
    }

    pub fn visible_code(self) -> usize {
        match self {
            GuestState::Ready | GuestState::Running { .. } => 0,
            GuestState::Dead => 1,
            GuestState::Done => 2,
        }
    }
}

/// HS 视角的 VS/VU Guest 上下文（前半部分偏移与 `hs_entry.S` 硬编码严格对齐）。
#[derive(Clone, Copy)]
#[repr(C)]
pub struct GuestContext {
    pub regs: [usize; 32],
    pub sepc: usize,
    pub vsstatus: usize,
    pub vsatp: usize,
    pub vstvec: usize,
    pub vsie: usize,
    pub vsscratch: usize,
    pub trap_priv: usize,
    pub vsepc: usize,
    pub host_hart: usize,
    pub state: GuestState,
    pub hgatp_root: usize,
    pub region_start: usize,
    pub region_size: usize,
    pub handle: usize,
    pub name_ptr: *const u8,
    pub name_len: usize,
    pub image_start: *const u8,
    pub image_len: usize,
    pub timer_deadline: u64,
    pub saved_hvip: usize,
    pub idle: bool,
    pub prefix_size: usize,
    pub extra_hpa: [usize; 16],
    pub extra_n: u8,
    pub frozen: bool,
    pub daemon: bool,
    /// 动态交互式工作区（`ws >= 2`）独占的 32 MiB RAMDISK HPA（0 表示静态或无 RAMDISK）。
    pub ramdisk_hpa: usize,
    /// 上一次执行该 Guest 的宿主 hart（`u32::MAX` 表示尚未调度运行过）。
    pub last_hart: u32,
    /// 跨 hart 迁移次数。
    pub migrations: u64,
    /// 累计实际运行时间（mtime ticks）。
    pub sum_exec_ticks: u64,
    /// 注意力加权虚拟运行时间（`vtime`，越小越优先）。
    pub vtime: u64,
    /// 基础注意力权重（`1..=10_000`；交互式默认 100，计算工作区默认 50）。
    pub base_weight: u32,
    /// 自愿让出 / 空闲等待唤醒次数（如 `SBI_EID_TIME` / `wfi` 休眠让出）。
    pub nvcsw: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GuestContext, regs) == 0);
    assert!(core::mem::offset_of!(GuestContext, sepc) == 256);
    assert!(core::mem::offset_of!(GuestContext, vsstatus) == 264);
    assert!(core::mem::offset_of!(GuestContext, vsatp) == 272);
    assert!(core::mem::offset_of!(GuestContext, vstvec) == 280);
    assert!(core::mem::offset_of!(GuestContext, vsie) == 288);
    assert!(core::mem::offset_of!(GuestContext, vsscratch) == 296);
    assert!(core::mem::offset_of!(GuestContext, trap_priv) == 304);
    assert!(core::mem::offset_of!(GuestContext, vsepc) == 312);
    assert!(core::mem::offset_of!(GuestContext, host_hart) == 320);
};

impl GuestContext {
    pub const fn new() -> Self {
        Self {
            regs: [0; 32],
            sepc: 0,
            vsstatus: 0,
            vsatp: 0,
            vstvec: 0,
            vsie: 0,
            vsscratch: 0,
            trap_priv: 1,
            vsepc: 0,
            host_hart: 0,
            state: GuestState::Ready,
            hgatp_root: 0,
            region_start: 0,
            region_size: 0,
            handle: usize::MAX,
            name_ptr: core::ptr::null(),
            name_len: 0,
            image_start: core::ptr::null(),
            image_len: 0,
            timer_deadline: u64::MAX,
            saved_hvip: 0,
            idle: false,
            prefix_size: 0,
            extra_hpa: [0; 16],
            extra_n: 0,
            frozen: false,
            daemon: false,
            ramdisk_hpa: 0,
            last_hart: u32::MAX,
            migrations: 0,
            sum_exec_ticks: 0,
            vtime: 0,
            base_weight: crate::sched::WEIGHT_DEFAULT,
            nvcsw: 0,
        }
    }

    pub fn name_str(&self) -> &'static str {
        unsafe {
            core::str::from_utf8_unchecked(core::slice::from_raw_parts(
                self.name_ptr,
                self.name_len,
            ))
        }
    }
}

impl Default for GuestContext {
    fn default() -> Self {
        Self::new()
    }
}

/// HS 保留区（boot + hivebase 代码与栈）。
pub const HS_RESERVED_START: usize = 0x8020_0000;
pub const HS_RESERVED_END: usize = 0x8100_0000;

/// G 阶段页表池 slab（64 组 × 32KiB = 2MiB）。
pub const PT_SLAB_START: usize = 0x8120_0000;

/// 交互式工作区内核与引导根服务纯净模板区（4 MiB：`0x8500_0000..0x8540_0000`，覆盖 `sos-kernel` 2 MiB +
/// 预重定位 4 KiB W^X `idle/PM/MM` 引导包 `boot-services.bin`；HS 启动期自 Workspace B 冷拷贝保留）。
pub const WS_TEMPLATE_START: usize = 0x8200_0000;
pub const WS_TEMPLATE_SIZE: usize = 0x0040_0000;

/// Workspace A（ws 0）物理区域：32MiB，G 阶段恒等映射。
pub const KERNEL_GUEST_START: usize = 0x8500_0000;
pub const KERNEL_GUEST_SIZE: usize = 0x0200_0000;

/// Workspace B（ws 1）物理区域：32MiB，G 阶段将 GPA `0x8500_0000..0x8700_0000` 偏移映射至此。
pub const B_GUEST_START: usize = 0x8700_0000;
pub const B_GUEST_SIZE: usize = 0x0200_0000;
pub const GUEST_OFFSET: usize = B_GUEST_START - KERNEL_GUEST_START;

/// 跨 Workspace 共享只读包缓存区：16MiB（G 阶段 R|X 只读共享）。
pub const SHARED_CACHE_START: usize = 0x8900_0000;
pub const SHARED_CACHE_SIZE: usize = 0x0100_0000;

/// Workspace A 独立块设备 RAM 区（32MiB）。
pub const RAMDISK_START: usize = 0x8A00_0000;
pub const RAMDISK_SIZE: usize = 0x0200_0000;

/// Workspace B 独立块设备 RAM 区（32MiB，G 阶段映射为 GPA `0x8A00_0000..0x8C00_0000`）。
pub const B_RAMDISK_START: usize = 0x8C00_0000;
pub const B_RAMDISK_SIZE: usize = 0x0200_0000;

/// QEMU virt 机 VirtIO MMIO 寄存器窗口（2MiB）。
pub const MMIO_START: usize = shared::virt_mmio::UART;
pub const MMIO_SIZE: usize = 0x0020_0000;

const _: () = {
    assert!(HS_RESERVED_START < HS_RESERVED_END);
    assert!(PT_SLAB_START >= HS_RESERVED_END);
    assert!(PT_SLAB_START + 0x0020_0000 <= WS_TEMPLATE_START);
    assert!(WS_TEMPLATE_START + WS_TEMPLATE_SIZE <= crate::alloc::REGION_ALLOC_BASE);
    assert!(WS_TEMPLATE_SIZE <= KERNEL_GUEST_SIZE);
    assert!(KERNEL_GUEST_START + KERNEL_GUEST_SIZE == B_GUEST_START);
    assert!(GUEST_OFFSET == 0x0200_0000);
    assert!(B_GUEST_START + B_GUEST_SIZE == SHARED_CACHE_START);
    assert!(SHARED_CACHE_START + SHARED_CACHE_SIZE == RAMDISK_START);
    assert!(RAMDISK_START + RAMDISK_SIZE == B_RAMDISK_START);
    assert!(B_RAMDISK_START + B_RAMDISK_SIZE == 0x8E00_0000);
    assert!(MMIO_START + MMIO_SIZE <= HS_RESERVED_START);
};

pub const MAX_HARTS: usize = 4;
pub const HOST_FRAME_STRIDE: usize = 256;

#[derive(Clone, Copy)]
#[repr(C, align(256))]
pub struct HostFrame {
    pub words: [usize; 17],
}

impl HostFrame {
    pub const fn empty() -> Self {
        Self { words: [0; 17] }
    }
}

const _: () = {
    assert!(core::mem::size_of::<HostFrame>() == HOST_FRAME_STRIDE);
    assert!(core::mem::align_of::<HostFrame>() == HOST_FRAME_STRIDE);
};

#[no_mangle]
#[used]
pub static mut CURRENT_GUESTS: [usize; MAX_HARTS] = [0; MAX_HARTS];

#[no_mangle]
#[used]
pub static mut HOST_FRAMES: [HostFrame; MAX_HARTS] = [HostFrame::empty(); MAX_HARTS];

pub static mut IDLE_CTXS: [GuestContext; MAX_HARTS] = [GuestContext::new(); MAX_HARTS];

#[cfg(target_arch = "riscv64")]
#[inline]
pub fn this_hart() -> usize {
    let tp: usize;
    unsafe {
        core::arch::asm!(
            "mv {t}, tp",
            t = out(reg) tp,
            options(nomem, nostack, preserves_flags)
        );
    }
    tp
}

#[cfg(not(target_arch = "riscv64"))]
#[inline]
pub fn this_hart() -> usize {
    0
}

#[inline]
pub fn current_guest_ptr() -> usize {
    let h = this_hart();
    if h >= MAX_HARTS {
        return 0;
    }
    unsafe { CURRENT_GUESTS[h] }
}

pub fn init_idle_ctxs() {
    unsafe {
        let ptr = &raw mut IDLE_CTXS as *mut GuestContext;
        for h in 0..MAX_HARTS {
            let slot = ptr.add(h);
            slot.write(GuestContext::new());
            (*slot).host_hart = h;
        }
    }
}
