//! G 阶段页表（hgatp Sv39x4，GPA=HPA 恒等映射，D28）。
//!
//! Sv39x4 root：16 KiB 对齐、2048 项（GPA[40:30] 索引）；中间表 4 KiB（GPA[29:21]）。
//! B1 用 2MB 大页 leaf ×8 覆盖 16 MiB guest 区域；guest satp = Bare（VS 级不分页）。

const PTE_V: usize = 1 << 0;
const PTE_R: usize = 1 << 1;
const PTE_W: usize = 1 << 2;
const PTE_X: usize = 1 << 3;
const PTE_U: usize = 1 << 4;
const PTE_A: usize = 1 << 6;
const PTE_D: usize = 1 << 7;

/// 2MB leaf 权限：V|R|W|X|U|A|D（G=0）。
///
/// **U=1 是 G 阶段叶 PTE 的必需位**：QEMU 11 以 U 视角（MMUIdx_U）执行 G 阶段
/// walk，叶 PTE 检查要求 U=1 才放行；U=0 直接 TRANSLATE_FAIL（guest-page fault）
/// —— 架构师独立探针实测证实（B1 平台事实①）。这与 VS 级页表语义不同：G 阶段的
/// U 位不表示「用户页」，而是该 guest 页对 G 阶段翻译放行的必要条件。
/// A/D 由软件预置 1：硬件自动更新 A/D 时保持不变；Svade 式实现也不会误报。
/// 非叶 PTE（root→中间表）只允许 V=1：A/D/U 任一为 1 会被 QEMU 判为
/// TRANSLATE_FAIL（cpu_helper.c 非叶检查），见 build_identity_map。
const PTE_LEAF_FLAGS: usize = PTE_V | PTE_R | PTE_W | PTE_X | PTE_U | PTE_A | PTE_D;

const ROOT_ENTRIES: usize = 16 * 1024 / 8; // 2048（Sv39x4 根表项数）
const MID_ENTRIES: usize = 4 * 1024 / 8; // 512
const MEGAPAGE: usize = 2 * 1024 * 1024;

/// hgatp 值：MODE = 8（Sv39x4），PPN = root >> 12。
pub fn hgatp_value(root: usize) -> usize {
    const SV39X4_MODE: usize = 8;
    (SV39X4_MODE << 60) | (root >> 12)
}

/// 为 guest 区域构建恒等映射（GPA = HPA）。
/// 前置条件：root 16KiB 对齐、mid 4KiB 对齐、region 2MiB 对齐、
/// region_size 为 2MiB 整数倍（B1 静态常量满足）。
pub unsafe fn build_identity_map(root: usize, mid: usize, region: usize, region_size: usize) {
    core::ptr::write_bytes(root as *mut u8, 0, 16 * 1024);
    core::ptr::write_bytes(mid as *mut u8, 0, 4 * 1024);
    let root_tbl = root as *mut usize;
    let mid_tbl = mid as *mut usize;
    // root 索引 = GPA[40:30]（Sv39x4 根表有 2048 项）
    // 非叶 PTE 只写 V（A/D/U 必须为 0，见 PTE_LEAF_FLAGS 注释）
    root_tbl
        .add((region >> 30) & (ROOT_ENTRIES - 1))
        .write((mid >> 2) | PTE_V);
    // 中间表 2MB leaf：索引 = GPA[29:21]；leaf PTE = (addr >> 2) | flags
    //（2MiB 对齐 ⇒ ppn[0]=0，addr>>2 == ppn<<10）
    let mut idx = (region >> 21) & (MID_ENTRIES - 1);
    let mut addr = region;
    let mut left = region_size / MEGAPAGE;
    while left > 0 {
        mid_tbl.add(idx).write((addr >> 2) | PTE_LEAF_FLAGS);
        idx += 1;
        addr += MEGAPAGE;
        left -= 1;
    }
}
