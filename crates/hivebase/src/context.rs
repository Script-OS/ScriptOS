//! guest 上下文、运行状态与 B1 内存布局静态常量。

use core::arch::global_asm;

global_asm!(include_str!("hs_entry.S"));
global_asm!(include_str!("guest_a.S"));
global_asm!(include_str!("guest_b.S"));

/// guest 运行状态。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum GuestState {
    Running = 0,
    Dead = 1,
    Done = 2,
}

/// guest 上下文（HS 视角，Task B1 授权复杂度）。
///
/// 布局契约：`hs_entry.S` 直接按字节偏移访问 regs/sepc/vsstatus/vsatp 字段，
/// 偏移由下方 `offset_of!` 静态断言守护；修改本结构必须同步 `hs_entry.S`。
#[derive(Clone, Copy)]
#[repr(C)]
pub struct GuestContext {
    /// 通用寄存器 x0..x31（x0 恒 0，汇编不保存/恢复）。
    pub regs: [usize; 32],
    /// guest 陷入时的 PC（VS 模式 sepc）。
    pub sepc: usize,
    /// guest sstatus（HS 视角 = vsstatus CSR）。
    pub vsstatus: usize,
    /// guest satp（B1 恒为 Bare = 0；VS 级分页归 B2/C）。
    pub vsatp: usize,
    /// 运行状态（Running/Dead/Done）。
    pub state: GuestState,
    /// G 阶段（hgatp Sv39x4）root 页表物理地址（16KiB 对齐）。
    pub hgatp_root: usize,
    /// guest 内存区域（GPA=HPA 恒等）。
    pub region_start: usize,
    pub region_size: usize,
}

// hs_entry.S 硬编码偏移的编译期守护（偏移不一致直接编译失败）。
const _: () = {
    assert!(core::mem::offset_of!(GuestContext, regs) == 0);
    assert!(core::mem::offset_of!(GuestContext, sepc) == 256);
    assert!(core::mem::offset_of!(GuestContext, vsstatus) == 264);
    assert!(core::mem::offset_of!(GuestContext, vsatp) == 272);
};

impl GuestContext {
    pub const fn new() -> Self {
        Self {
            regs: [0; 32],
            sepc: 0,
            vsstatus: 0,
            vsatp: 0,
            state: GuestState::Running,
            hgatp_root: 0,
            region_start: 0,
            region_size: 0,
        }
    }
}

// ---------------------------------------------------------------------------
// B1 内存布局静态常量（ARCHITECTURE.md D28 静态分区配额）。
// 注意：B2 由分配器接管这些常量（PLAN.md §3 Task B2）；B1 只有 2 个静态区域 guest。
// ---------------------------------------------------------------------------

/// HS 保留区（boot 镜像 + HS 运行数据）。
pub const HS_RESERVED_START: usize = 0x8020_0000;
pub const HS_RESERVED_END: usize = 0x8100_0000;

/// G 阶段页表池（HS 私有，不映射进任何 guest）。
pub const PAGE_TABLE_POOL_START: usize = 0x8100_0000;
pub const PAGE_TABLE_POOL_SIZE: usize = 0x0010_0000; // 1 MiB

/// guest A 区域（GPA=HPA 恒等）。
pub const GUEST_A_START: usize = 0x8200_0000;
pub const GUEST_A_SIZE: usize = 0x0100_0000; // 16 MiB

/// guest B 区域（GPA=HPA 恒等）。
pub const GUEST_B_START: usize = 0x8300_0000;
pub const GUEST_B_SIZE: usize = 0x0100_0000; // 16 MiB

/// 页表池内固定分配：每 guest = 1 个 16KiB root（Sv39x4）+ 1 个 4KiB 中间表。
pub const GUEST_A_ROOT: usize = PAGE_TABLE_POOL_START;
pub const GUEST_A_MID: usize = PAGE_TABLE_POOL_START + 0x4000;
pub const GUEST_B_ROOT: usize = PAGE_TABLE_POOL_START + 0x8000;
pub const GUEST_B_MID: usize = PAGE_TABLE_POOL_START + 0xC000;

// 布局不变量编译期校验（B1 静态常量必须自洽；B2 分配器接管后由分配器保证）。
const _: () = {
    assert!(HS_RESERVED_START < HS_RESERVED_END);
    assert!(HS_RESERVED_END == PAGE_TABLE_POOL_START); // 页表池紧接 HS 保留区
    assert!(GUEST_A_MID >= GUEST_A_ROOT + 16 * 1024); // root 16KiB
    assert!(GUEST_B_ROOT >= GUEST_A_MID + 4 * 1024); // 中间表 4KiB
    assert!(GUEST_B_MID + 4 * 1024 <= PAGE_TABLE_POOL_START + PAGE_TABLE_POOL_SIZE);
    assert!(GUEST_A_START + GUEST_A_SIZE == GUEST_B_START); // 区域紧邻
};

/// 当前 guest 上下文指针（`hs_entry.S` 按符号读写；Rust 侧冗余写入使其成为链接根符号）。
#[no_mangle]
#[used]
pub static mut CURRENT_GUEST: usize = 0;

/// HS 运行环境保存帧（`hs_entry.S` 布局：sp, ra, gp, tp, s0..s11, sstatus，共 17 字）。
#[no_mangle]
#[used]
pub static mut HOST_FRAME: [usize; 17] = [0; 17];
