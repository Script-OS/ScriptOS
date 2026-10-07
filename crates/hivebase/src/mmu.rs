//! G 阶段页表（hgatp Sv39x4，GPA=HPA 恒等映射，D28；F2 偏移映射 + 只读共享区）。
//!
//! Sv39x4 root：16 KiB 对齐、2048 项（GPA[40:30] 索引）；中间表 4 KiB（GPA[29:21]）。
//! B1 用 2MB 大页 leaf ×8 覆盖 16 MiB guest 区域；guest satp = Bare（VS 级不分页）。
//! F2（D44）新增：`build_offset_map`（第二 guest B2 的 G 阶段偏移映射）与
//! `build_shared_map`（共享包 cache 区 R|X 恒等映射，追加到既有中间表）。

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

/// 共享包 cache 区 leaf 权限（F2/D44）：V|R|X|U|A|D——**只读**（无 W），
/// 两 guest 的 G 阶段均以此 perm 恒等映射 cache 区（无写映射）。
const PTE_SHARED_LEAF_FLAGS: usize = PTE_V | PTE_R | PTE_X | PTE_U | PTE_A | PTE_D;

/// RAM disk 块设备区 leaf 权限（J4/D50）：V|R|W|U|A|D——**RW 无 X**（数据面，
/// 非代码）。仅 A guest（kernel guest）的 G 阶段恒等映射本段（B2 无本区
/// 映射——数据面归 guest A 的块设备服务）。
const PTE_RAMDISK_LEAF_FLAGS: usize = PTE_V | PTE_R | PTE_W | PTE_U | PTE_A | PTE_D;

/// virtio MMIO 设备区 leaf 权限（Task H/D16）：V|R|W|U|A|D——**RW 无 X**
/// （MMIO 寄存器面，非代码；设备寄存器访问不需要 X）。A / B workspace
/// 内核 guest 都映射（挂载点一致）。F2 探针不加。
const PTE_MMIO_LEAF_FLAGS: usize = PTE_V | PTE_R | PTE_W | PTE_U | PTE_A | PTE_D;

const ROOT_ENTRIES: usize = 16 * 1024 / 8; // 2048（Sv39x4 根表项数）
const MID_ENTRIES: usize = 4 * 1024 / 8; // 512
const MID_BYTES: usize = 4 * 1024;
const MEGAPAGE: usize = 2 * 1024 * 1024;

/// hgatp 值：MODE = 8（Sv39x4），PPN = root >> 12。
pub fn hgatp_value(root: usize) -> usize {
    const SV39X4_MODE: usize = 8;
    (SV39X4_MODE << 60) | (root >> 12)
}

/// 区间映射核心：把 GPA `[gpa_start, gpa_start+size)` 映射到
/// `[hpa_start, hpa_start+size)`，2MiB 大页 leaf、权限 flags。
/// **不零化任何表**——调用方决定（新建表零化 / 追加映射保留既有条目）。
/// 前置条件：gpa_start/hpa_start/size 均 2MiB 对齐、size 为 2MiB 整数倍、
/// 区间不越出同一 1GiB root 项（GPA 的 root 索引一致）。
unsafe fn map_range(
    root: usize,
    mid: usize,
    gpa_start: usize,
    hpa_start: usize,
    size: usize,
    flags: usize,
) {
    let root_tbl = root as *mut usize;
    let mid_tbl = mid as *mut usize;
    // root 索引 = GPA[40:30]（Sv39x4 根表有 2048 项）
    // 非叶 PTE 只写 V（A/D/U 必须为 0，见 PTE_LEAF_FLAGS 注释）
    root_tbl
        .add((gpa_start >> 30) & (ROOT_ENTRIES - 1))
        .write((mid >> 2) | PTE_V);
    // 中间表 2MB leaf：索引 = GPA[29:21]；leaf PTE = (HPA >> 2) | flags
    //（2MiB 对齐 ⇒ ppn[0]=0，addr>>2 == ppn<<10）
    let mut idx = (gpa_start >> 21) & (MID_ENTRIES - 1);
    let mut addr = hpa_start;
    let mut left = size / MEGAPAGE;
    while left > 0 {
        mid_tbl.add(idx).write((addr >> 2) | flags);
        idx += 1;
        addr += MEGAPAGE;
        left -= 1;
    }
}

/// 为 guest 区域构建恒等映射（GPA = HPA）。
/// 前置条件：root 16KiB 对齐、mid 4KiB 对齐、region 2MiB 对齐、
/// region_size 为 2MiB 整数倍（B1 静态常量满足）。
pub unsafe fn build_identity_map(root: usize, mid: usize, region: usize, region_size: usize) {
    core::ptr::write_bytes(root as *mut u8, 0, 16 * 1024);
    // 同组的 RAM 与 MMIO 中间表均清空；不同 root 项不得共享叶表。
    core::ptr::write_bytes(mid as *mut u8, 0, 2 * MID_BYTES);
    map_range(root, mid, region, region, region_size, PTE_LEAF_FLAGS);
}

/// MEM-1：给已有恒等映射**追加**一段（不零化表）。`region` 必须紧挨
/// 既有区域高地址；几何要求同 [`map_range`]。
pub unsafe fn extend_identity_map(root: usize, mid: usize, region: usize, region_size: usize) {
    map_range(root, mid, region, region, region_size, PTE_LEAF_FLAGS);
}

/// PT-3：单帧 GPA→HPA（可散）。不零化表。调用方随后 `hfence.gvma`。
pub unsafe fn map_frame(root: usize, mid: usize, gpa: usize, hpa: usize) {
    map_range(root, mid, gpa, hpa, MEGAPAGE, PTE_LEAF_FLAGS);
}

/// PT-3：清一帧 GPA 叶。
pub unsafe fn unmap_frame(mid: usize, gpa: usize) {
    shrink_identity_map(0, mid, gpa, MEGAPAGE);
}

/// 回读 2MiB 叶的 HPA。V=0 → None。
pub unsafe fn leaf_hpa(mid: usize, gpa: usize) -> Option<usize> {
    let mid_tbl = mid as *const usize;
    let idx = (gpa >> 21) & (MID_ENTRIES - 1);
    let pte = mid_tbl.add(idx).read();
    if pte & PTE_V == 0 {
        None
    } else {
        Some((pte >> 10) << 12)
    }
}

/// MEM-6：清掉高地址一段恒等 leaf（写 0，不碰 root/其它 leaf）。
/// `region`/`region_size` 几何同 [`map_range`]。调用方随后 `hfence.gvma`。
pub unsafe fn shrink_identity_map(_root: usize, mid: usize, region: usize, region_size: usize) {
    let mid_tbl = mid as *mut usize;
    let mut idx = (region >> 21) & (MID_ENTRIES - 1);
    let mut left = region_size / MEGAPAGE;
    while left > 0 {
        mid_tbl.add(idx).write(0);
        idx += 1;
        left -= 1;
    }
}

/// G 阶段 TLB 失效（grow 追加 PTE 后）。无参 = 刷全部 G-stage。
pub unsafe fn hfence_gvma() {
    // The compiler memory clobber keeps preceding PTE stores and subsequent accesses on
    // their respective sides of the hardware translation fence.
    core::arch::asm!(
        ".option push",
        ".option arch,+h",
        "hfence.gvma",
        ".option pop",
        options(nostack, preserves_flags)
    );
}

/// F2（D44）偏移映射：把 GPA `[gpa_start, gpa_start+size)` 映射到
/// `[hpa_start, hpa_start+size)`（GPA ≠ HPA，offset = hpa - gpa）。
/// 用途：第二 guest B2 的 hgatp 把 GPA 0x85000000..0x87000000 映射到
/// HPA 0x87000000..0x89000000——复用同一套 sos-kernel/服务二进制
/// （链接地址不变、装载 HPA 平移），内核代码零改动。
/// 几何要求与 build_identity_map 相同；**新建并零化** root 与两张中间表。
pub unsafe fn build_offset_map(
    root: usize,
    mid: usize,
    gpa_start: usize,
    hpa_start: usize,
    size: usize,
) {
    core::ptr::write_bytes(root as *mut u8, 0, 16 * 1024);
    core::ptr::write_bytes(mid as *mut u8, 0, 2 * MID_BYTES);
    map_range(root, mid, gpa_start, hpa_start, size, PTE_LEAF_FLAGS);
}

/// F2（D44）共享包 cache 区映射：恒等 + 只读 R|X，**追加**到既有中间表
/// （与内核区共享同一 root/mid——0x85000000 与 0x89000000 同属 root 索引 2）。
/// 因此**不得零化表**（会抹掉已建的内核区映射）；只写入 cache 区条目。
pub unsafe fn build_shared_map(root: usize, mid: usize, region: usize, region_size: usize) {
    map_range(
        root,
        mid,
        region,
        region,
        region_size,
        PTE_SHARED_LEAF_FLAGS,
    );
}

/// J4（D50）RAM disk 块设备区映射：恒等 + RW（无 X），**追加**到既有中间表
/// （0x8A000000 与内核区/cache 区同属 root 索引 2，中间表 512 项覆盖
/// 0x80000000..0xC0000000 段全部 2MiB 索引）。同样**不得零化表**。
/// 仅 A guest（kernel guest）的 hgatp 使用（create_kernel_fixture 追加）。
pub unsafe fn build_ramdisk_map(root: usize, mid: usize, region: usize, region_size: usize) {
    map_range(
        root,
        mid,
        region,
        region,
        region_size,
        PTE_RAMDISK_LEAF_FLAGS,
    );
}

/// W2（A1）B-clone 映射：GPA 0x89000000..0x89200000 → HPA `B_CLONE_START`
/// （R|X，cache 首块 2MiB），**追加**到既有中间表（不得零化——与内核区/
/// cache 区同属 root 索引 2）。B workspace 的内核/pm 读 VA 0x89000020 经
/// 本映射落 clone 区 → 模式字节 'N'（run.sh 写入）。A guest 不使用本映射
/// （A 侧 cache 8 块恒等共享不变）。
pub unsafe fn build_bclone_map(root: usize, mid: usize) {
    map_range(
        root,
        mid,
        crate::context::SHARED_CACHE_START,
        crate::context::B_CLONE_START,
        crate::context::B_CLONE_SIZE,
        PTE_SHARED_LEAF_FLAGS,
    );
}

/// W2（A2）B-ramdisk 映射：GPA 0x8A000000..0x8C000000 → HPA `B_RAMDISK_START`
/// （RW 无 X，恒等 VA、偏移 HPA），**追加**（不得零化）。B workspace 的
/// 内核 VS 级对 0x8A000000 的 U=1 RW 映射经本 G 阶段条目落到 B 自己的
/// ramdisk——vfs 镜像藏匿/blk 数据面 per-workspace 隔离。A guest 不使用
/// （A 侧 ramdisk 恒等 RW 不变）。
pub unsafe fn build_bramdisk_map(root: usize, mid: usize) {
    map_range(
        root,
        mid,
        crate::context::RAMDISK_START,
        crate::context::B_RAMDISK_START,
        crate::context::B_RAMDISK_SIZE,
        PTE_RAMDISK_LEAF_FLAGS,
    );
}

/// Task H（D16）virtio MMIO 设备区映射：恒等 + RW（无 X），**追加**到既有
/// root 的独立 MMIO 中间表（0x10000000 属 root 索引 0，内核 RAM 属索引 2）。
/// 两表位于同一页表组；新建组时均已清空，此处只追加 MMIO 叶，不擦 RAM。
/// A 的 `create_kernel_fixture` 与 B 的 `create_workspace_b_fixture` 都追加
/// （挂载点一致：两边都能看见 `/disk`）。F2 探针不加。
pub unsafe fn build_mmio_map(root: usize, mid: usize, region: usize, region_size: usize) {
    map_range(
        root,
        mid + MID_BYTES,
        region,
        region,
        region_size,
        PTE_MMIO_LEAF_FLAGS,
    );
}
