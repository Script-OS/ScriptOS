//! 内核自建 VS 级 Sv39 页表（D29）：内核区恒等 U=0、进程区 U=1。
//!
//! 布局：
//! - root（4KiB，Sv39 标准）：vpn[2] 索引；root[2] → 内核中间表，
//!   root[1] → 用户中间表；
//! - 内核区：VA=GPA 恒等 0x85000000..0x87000000（32MiB，16 个 2MB leaf，U=0）；
//! - 进程区：P1 VA 0x40000000（2MiB，U=1）→ GPA 0x86800000；
//!   P2 VA 0x40200000（2MiB，U=1）→ GPA 0x86A00000。
//!   进程 HPA 在内核 guest 区域内（G 阶段恒等映射覆盖），且避开内核镜像/栈。
//!
//! 注意：这是 VS 级页表 —— U 位语义正常（U=0 内核、U=1 用户），
//! 与 G 阶段叶 PTE 必须 U=1 的 QEMU 行为（B1 平台事实①）无关。

use core::cell::UnsafeCell;

const PTE_V: usize = 1 << 0;
const PTE_R: usize = 1 << 1;
const PTE_W: usize = 1 << 2;
const PTE_X: usize = 1 << 3;
const PTE_U: usize = 1 << 4;
const PTE_A: usize = 1 << 6;
const PTE_D: usize = 1 << 7;

/// 内核 leaf（U=0）：V|R|W|X|A|D。
const PTE_KERNEL_LEAF: usize = PTE_V | PTE_R | PTE_W | PTE_X | PTE_A | PTE_D;
/// 用户 leaf（U=1）：V|R|W|X|U|A|D。
const PTE_USER_LEAF: usize = PTE_V | PTE_R | PTE_W | PTE_X | PTE_U | PTE_A | PTE_D;

/// 内核区（D29：0x85000000..0x87000000，恒等）。
pub const KERNEL_VBASE: usize = 0x8500_0000;
pub const KERNEL_VSIZE: usize = 0x0200_0000; // 32MiB
/// P1 用户虚拟区（2MiB）。
pub const P1_VBASE: usize = 0x4000_0000;
/// P2 用户虚拟区（2MiB）。
pub const P2_VBASE: usize = 0x4020_0000;
/// P1 进程 HPA（内核 guest 区域内）。
pub const P1_HPA: usize = 0x8680_0000;
/// P2 进程 HPA（内核 guest 区域内）。
pub const P2_HPA: usize = 0x86A0_0000;

const MEGAPAGE: usize = 2 * 1024 * 1024;

/// 单 hart 内核全局：页表仅在启动期写入一次、此后只读；
/// 包装 `UnsafeCell` 以承载启动期写入（`static` 要求 `Sync`，
/// 而 `UnsafeCell` 本身 `!Sync`）。16KiB 对齐保证 root 页表对齐。
#[repr(align(4096))]
struct KernelRoot(UnsafeCell<[usize; 512]>);
/// SAFETY：非 pub、单 hart 顺序执行（C1 无多核），写入仅发生在启动期。
unsafe impl Sync for KernelRoot {}
/// 同理：内核中间表（4KiB 对齐）。
#[repr(align(4096))]
struct KernelMid(UnsafeCell<[usize; 512]>);
/// SAFETY：同 KernelRoot。
unsafe impl Sync for KernelMid {}

static KERNEL_ROOT: KernelRoot = KernelRoot(UnsafeCell::new([0; 512]));
static KERNEL_MID_KERNEL: KernelMid = KernelMid(UnsafeCell::new([0; 512]));
static KERNEL_MID_USER: KernelMid = KernelMid(UnsafeCell::new([0; 512]));

/// satp 值：MODE=8（Sv39），PPN = root >> 12。
pub fn satp_value() -> usize {
    (8usize << 60) | (&KERNEL_ROOT as *const KernelRoot as usize >> 12)
}

/// 诊断转储（内核 trap 未处理路径使用）：打印 root[1] 与用户中间表项。
pub fn diag_dump() {
    use crate::console::{putdec, puthex, putstr};
    // SAFETY：单 hart 顺序执行。
    unsafe {
        let root = &*KERNEL_ROOT.0.get();
        let mid_user = &*KERNEL_MID_USER.0.get();
        putstr("[sos-kernel][diag] root[1]=");
        puthex(root[1]);
        putstr(", mid_user[0]=");
        puthex(mid_user[0]);
        putstr(", mid_user[1]=");
        puthex(mid_user[1]);
        putstr(", KERNEL_MID_USER addr=");
        puthex(&KERNEL_MID_USER as *const KernelMid as usize);
        putstr(", P2 entry idx=");
        putdec((P2_VBASE >> 21) & 0x1FF);
        putstr(", satp=");
        puthex(crate::csr::read_satp());
        putstr(", sstatus=");
        puthex(crate::csr::read_sstatus());
        putstr("\n");
    }
}

/// 构建 VS 级页表并启用（写入 satp + sfence.vma）。
pub fn init() {
    // SAFETY：启动期单线程写入（见 KernelRoot 注释）。
    unsafe {
        let root = &mut *KERNEL_ROOT.0.get();
        let mid_kernel = &mut *KERNEL_MID_KERNEL.0.get();
        let mid_user = &mut *KERNEL_MID_USER.0.get();
        root.iter_mut().for_each(|p| *p = 0);
        mid_kernel.iter_mut().for_each(|p| *p = 0);
        mid_user.iter_mut().for_each(|p| *p = 0);

        // root[2] = 内核区中间表；root[1] = 用户区中间表（非叶只写 V）
        root[2] = (&KERNEL_MID_KERNEL as *const KernelMid as usize >> 2) | PTE_V;
        root[1] = (&KERNEL_MID_USER as *const KernelMid as usize >> 2) | PTE_V;

        // 内核区：0x85000000..0x87000000 恒等，U=0，2MB leaf ×16
        let mut addr = KERNEL_VBASE;
        let mut idx = (KERNEL_VBASE >> 21) & 0x1FF;
        let mut left = KERNEL_VSIZE / MEGAPAGE;
        while left > 0 {
            mid_kernel[idx] = (addr >> 2) | PTE_KERNEL_LEAF;
            idx += 1;
            addr += MEGAPAGE;
            left -= 1;
        }

        // 用户区：P1/P2 各 2MiB，U=1，映射到内核 guest 区域内的 HPA
        mid_user[(P1_VBASE >> 21) & 0x1FF] = (P1_HPA >> 2) | PTE_USER_LEAF;
        mid_user[(P2_VBASE >> 21) & 0x1FF] = (P2_HPA >> 2) | PTE_USER_LEAF;
    }

    crate::csr::write_satp(satp_value());
    unsafe {
        core::arch::asm!("sfence.vma", options(nomem, nostack, preserves_flags));
    }
}
