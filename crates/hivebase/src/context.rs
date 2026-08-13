//! guest 上下文、运行状态与内存布局静态常量。

use core::arch::global_asm;

global_asm!(include_str!("hs_entry.S"));
global_asm!(include_str!("guest_a.S"));
global_asm!(include_str!("guest_b.S"));
global_asm!(include_str!("guest_c.S"));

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
    /// 生命周期句柄（guest 表下标，B2）。
    pub handle: usize,
    /// 诊断名指针（FFI-safe 存储：extern "C" 会递归检查 repr(C) 字段，
    /// `&'static str` 是宽指针、非 FFI-safe，故拆为 ptr+len；打印用 `name_str()`）。
    pub name_ptr: *const u8,
    /// 诊断名字节数（B2）。
    pub name_len: usize,
    /// 镜像源地址（PIC 汇编 section；restart 重新载入，B2）。
    pub image_start: *const u8,
    /// 镜像字节数（B2）。
    pub image_len: usize,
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
            handle: usize::MAX,
            name_ptr: core::ptr::null(),
            name_len: 0,
            image_start: core::ptr::null(),
            image_len: 0,
        }
    }

    /// 诊断名（'static 字符串字面量来源）。
    /// SAFETY：name_ptr/name_len 由 lifecycle 以 'static 字面量写入（as_ptr/len），
    /// 内容为合法 UTF-8 且在 guest 生命周期内不变。
    pub fn name_str(&self) -> &'static str {
        unsafe {
            core::str::from_utf8_unchecked(core::slice::from_raw_parts(self.name_ptr, self.name_len))
        }
    }
}

// ---------------------------------------------------------------------------
// 内存布局静态常量（ARCHITECTURE.md D28 静态分区）。
// B2：guest 区域与页表组的**动态分配**由 alloc.rs 分配器接管；
// 下方保留 HS 保留区/池范围常量与 A/B fixture 的静态区域、页表池几何。
// ---------------------------------------------------------------------------

/// HS 保留区（boot 镜像 + HS 运行数据）。
pub const HS_RESERVED_START: usize = 0x8020_0000;
pub const HS_RESERVED_END: usize = 0x8100_0000;

/// G 阶段页表池（HS 私有，不映射进任何 guest；布局见 alloc.rs）。
pub const PAGE_TABLE_POOL_START: usize = 0x8100_0000;
pub const PAGE_TABLE_POOL_SIZE: usize = 0x0010_0000; // 1 MiB

/// guest A 区域（GPA=HPA 恒等；B1/B2 静态 fixture，在区域分配器范围之下）。
pub const GUEST_A_START: usize = 0x8200_0000;
pub const GUEST_A_SIZE: usize = 0x0100_0000; // 16 MiB

/// guest B 区域（GPA=HPA 恒等；B1/B2 静态 fixture）。
pub const GUEST_B_START: usize = 0x8300_0000;
pub const GUEST_B_SIZE: usize = 0x0100_0000; // 16 MiB

/// 内核 guest（sos-kernel）区域（D29）：静态固定 0x85000000..0x87000000
/// （32MiB，链接=装载地址，内核非 PIC）；镜像由 QEMU `-device loader` 装配期
/// 装入（POC 装配机制，Task F 包机制取代），hivebase 创建时不做 memcpy。
pub const KERNEL_GUEST_START: usize = 0x8500_0000;
pub const KERNEL_GUEST_SIZE: usize = 0x0200_0000; // 32 MiB

// 注：B1 静态页表地址（GUEST_A_ROOT=0x81000000 等）已被 alloc.rs 的池布局取代
// （组 i 基址 = 池起点 + i*0x8000，组 0/1 几何位置与 B1 一致），其 16KiB 对齐
// 与容量正确性由 alloc.rs 的 const 断言承担，此处不再重复常量。

// 布局不变量编译期校验（几何自洽；页表池几何见 alloc.rs 断言）。
const _: () = {
    assert!(HS_RESERVED_START < HS_RESERVED_END);
    assert!(HS_RESERVED_END == PAGE_TABLE_POOL_START); // 页表池紧接 HS 保留区
    assert!(GUEST_A_START + GUEST_A_SIZE == GUEST_B_START); // 区域紧邻
    // B 区结束 = 分配器起点（alloc.rs REGION_ALLOC_BASE）；
    // 分配器首块（B2 的 C/D 区）16MiB，其后才是内核 guest 区。
    assert!(GUEST_B_START + GUEST_B_SIZE == 0x8400_0000);
    assert!(KERNEL_GUEST_START == 0x8400_0000 + 16 * 1024 * 1024);
};

/// 当前 guest 上下文指针（`hs_entry.S` 按符号读写；Rust 侧冗余写入使其成为链接根符号）。
#[no_mangle]
#[used]
pub static mut CURRENT_GUEST: usize = 0;

/// HS 运行环境保存帧（`hs_entry.S` 布局：sp, ra, gp, tp, s0..s11, sstatus，共 17 字）。
#[no_mangle]
#[used]
pub static mut HOST_FRAME: [usize; 17] = [0; 17];
