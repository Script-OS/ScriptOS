//! guest 上下文、运行状态与内存布局静态常量。

use core::arch::global_asm;

global_asm!(include_str!("hs_entry.S"));
global_asm!(include_str!("guest_a.S"));
global_asm!(include_str!("guest_b.S"));
global_asm!(include_str!("guest_c.S"));
global_asm!(include_str!("guest_f2b.S"));
global_asm!(include_str!("guest_w.S"));

/// guest 运行状态（S1 / D61 四分）。
///
/// 单所有权不变量：每个 guest 恰在 {某 hart 的 `Running`, Ready 集, Dead/Done}
/// 之一——禁止「正在某核执行 + 仍在 Ready 集」（K210 double-run）。
/// 可见语义（ws_status / switch / 判定锚点）：Ready 与 `Running { .. }` 对外
/// 均为 Running=0；打印用 [`GuestState::visible_code`]，不依赖 discriminant。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(C, u8)]
pub enum GuestState {
    /// 可运行、未上 hart。
    Ready,
    /// 正在 `hart` 上执行。S1 单 hart 下 hart 恒 0。
    Running {
        hart: u8,
    },
    Dead,
    Done,
}

impl GuestState {
    /// 可调度 / 可切换（Ready = 可运行未上 hart）。
    pub fn is_live(self) -> bool {
        matches!(self, GuestState::Ready | GuestState::Running { .. })
    }

    /// 对外状态码：Ready|Running → 0，Dead → 1，Done → 2（旧 repr(u8) 同值）。
    pub fn visible_code(self) -> usize {
        match self {
            GuestState::Ready | GuestState::Running { .. } => 0,
            GuestState::Dead => 1,
            GuestState::Done => 2,
        }
    }
}

/// guest 上下文（HS 视角，Task B1 授权复杂度；F2 扩展 per-guest 定时器上下文）。
///
/// 布局契约：`hs_entry.S` 直接按字节偏移访问 regs/sepc/vsstatus/vsatp 字段，
/// 偏移由下方 `offset_of!` 静态断言守护；修改本结构必须同步 `hs_entry.S`。
/// F2 新增字段（timer_deadline/saved_hvip）位于结构尾部，汇编不访问。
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
    /// guest stvec（VS 视角 = vstvec CSR）。F2：guest 可自主写 vstvec
    /// （内核 trap 入口 / B2 探针的 VSTI handler），且 CSR 全 guest 共享——
    /// 轮转必须按 guest 保存/恢复（B2 覆盖 vstvec 曾使 kernel guest 的
    /// trap 落入 B2 的 GPA 空间，实测踩坑）。
    pub vstvec: usize,
    /// guest sie（VS 视角 = vsie CSR）。F2：同上——每因使能位为 guest 状态，
    /// 轮转必须按 guest 保存/恢复。
    pub vsie: usize,
    /// guest sscratch（VS 视角 = vsscratch CSR）。F2：同上——内核以之保存
    /// 当前进程上下文指针，轮转必须按 guest 保存/恢复。
    pub vsscratch: usize,
    /// 陷阱来源特权（FIX-HS）：陷阱入口从 hstatus.SPVP 保存（VU=0/VS=1），
    /// resume/_enter_guest 以此恢复 HS 级 sstatus.SPP（sret 目标特权级）。
    /// 行级理由：SPVP 是全局 CSR——轮转循环在 _enter_guest 前运行另一 guest
    /// 时，其陷阱/恢复会覆写 hstatus.SPVP，无法跨轮转携带陷阱来源特权；
    /// 且保存的 vsstatus.SPP 不是可靠判别源（B2 探针合法地以 VS+SIE=1+SPP=0
    /// 运行，其陷阱的 vsstatus.SPP=0 与 VU 陷阱同值——见 hs_entry.S 根因注释）。
    /// 初值 1（VS）：新 guest 一律从 VS 进入（内核/probe 启动态）。
    pub trap_priv: usize,
    /// guest 陷阱时的 sepc（FIX-HS）：陷阱入口从 vsepc 保存（swap 后 env->vsepc
    /// = 陷阱瞬间 guest 的活动 sepc，见 hs_entry.S 根因注释），
    /// resume/_enter_guest 写回 vsepc。行级理由：sret 的 swap（V=0→V=1）把
    /// env->vsepc 装回活动 sepc——不按 guest 落盘时跨轮转携带上一 guest 的
    /// 残留（实测指纹：B2 探针 spin 0x85e00090 流入 kernel guest）；且不得
    /// 用「ctx->sepc（陷阱 PC）」同步 vsepc——反例：STIP 打断内核 resume_proc
    /// 中途时，guest 活动 sepc 是 resume_proc 刚写入的进程 PC（≠ 陷阱 PC），
    /// 用陷阱 PC 覆写后内核续跑 resume_proc 的 sret 把进程送上内核代码地址
    /// （实测指纹 scause=0xc, sepc=0x85000134）。必须保存/恢复 sepc-at-trap
    /// 原值——与 QEMU swap 的 sepc/vsepc 成对语义一致。
    pub vsepc: usize,
    /// 进入本 guest 的宿主 hart（S2-2）。`_enter_guest` 在 sret 前从 HS `tp`
    /// 写入。陷阱入口的 `tp` 是 guest x4，不能用来索引 `HOST_FRAMES`——必须
    /// 从本字段取 hart，再恢复 `HOST_FRAMES[host_hart]`（含 host `tp`）。
    pub host_hart: usize,
    /// 运行状态（Ready / Running{hart} / Dead / Done）。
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
    /// per-guest 定时器 deadline（mtime ticks；u64::MAX = 未武装）。F2（D44）：
    /// HS 在 STIP 时比较 mtime 与**两个** guest 的 deadline，向到期的 guest(s)
    /// 定向注入 VSTIP；转发 guest 的 set_timer 时更新**该 guest** 的 deadline。
    pub timer_deadline: u64,
    /// 轮转时保存/恢复的 pending VSTIP 位（F2）：只存 bit6（0 或 0x40）。
    /// 离开 guest 时保存其未应答的 VSTIP（run_guest 返回路径），进入时恢复；
    /// guest 自身对 VSTIP 的应答（VS 写 sip）经 QEMU 的 hvip/mip 共享存储
    /// 直接反映在 CSR bit6 上，保存时回读（见 trap.rs run_guest 注释）。
    pub saved_hvip: usize,
    /// S1 饥饿计数：连续未被 pick_next 选中的轮转点数；被选中清零。
    pub starve_skip: u32,
    /// S1 idle-disarm 位。恒 `false`（唯一写入钩子 `sched::idle_disarm`/
    /// `idle_rearm` 已删零调用面；字段保留——`is_valid_pick`/`apply_starve`/
    /// `rotate_to_next` 仍按「未 disarm」读取）。
    pub idle: bool,
    /// PT-3：与 `region_start` 紧邻的 HPA 前缀长度（恒等段）。
    /// `region_size` = GPA 窗口 = prefix + extra_n × 2MiB。
    pub prefix_size: usize,
    /// 散帧 HPA（GPA = region_start + prefix_size + i×2MiB）。
    pub extra_hpa: [usize; 16],
    pub extra_n: u8,
}

// hs_entry.S 硬编码偏移的编译期守护（偏移不一致直接编译失败）。
const _: () = {
    assert!(core::mem::offset_of!(GuestContext, regs) == 0);
    assert!(core::mem::offset_of!(GuestContext, sepc) == 256);
    assert!(core::mem::offset_of!(GuestContext, vsstatus) == 264);
    assert!(core::mem::offset_of!(GuestContext, vsatp) == 272);
    assert!(core::mem::offset_of!(GuestContext, vstvec) == 280);
    assert!(core::mem::offset_of!(GuestContext, vsie) == 288);
    assert!(core::mem::offset_of!(GuestContext, vsscratch) == 296);
    // FIX-HS：trap_priv 由 hs_entry.S 按 0x130 直接访问（见该字段注释）。
    assert!(core::mem::offset_of!(GuestContext, trap_priv) == 304);
    // FIX-HS：vsepc 由 hs_entry.S 按 0x138 直接访问（见该字段注释）。
    assert!(core::mem::offset_of!(GuestContext, vsepc) == 312);
    // S2-2：host_hart 由 hs_entry.S 按 0x140 直接访问。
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
            trap_priv: 1, // FIX-HS：新 guest 从 VS 进入（内核/probe 启动态）
            vsepc: 0,     // FIX-HS：guest 陷阱时 sepc（首入前无陷阱，0 = 上电复位值）
            host_hart: 0, // S2-2：进入前由 _enter_guest 覆写为当时 HS tp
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
            starve_skip: 0,
            idle: false,
            prefix_size: 0,
            extra_hpa: [0; 16],
            extra_n: 0,
        }
    }

    /// 诊断名（'static 字符串字面量来源）。
    /// SAFETY：name_ptr/name_len 由 lifecycle 以 'static 字面量写入（as_ptr/len），
    /// 内容为合法 UTF-8 且在 guest 生命周期内不变。
    pub fn name_str(&self) -> &'static str {
        unsafe {
            core::str::from_utf8_unchecked(core::slice::from_raw_parts(
                self.name_ptr,
                self.name_len,
            ))
        }
    }
}

// ---------------------------------------------------------------------------
// 内存布局静态常量（docs/decisions/index.md D28 静态分区）。
// B2：guest 区域与页表组的**动态分配**由 alloc.rs 分配器接管；
// 下方保留 HS 保留区/池范围常量与 A/B fixture 的静态区域、页表池几何。
// ---------------------------------------------------------------------------

/// HS 保留区（boot 镜像 + HS 运行数据）。
pub const HS_RESERVED_START: usize = 0x8020_0000;
pub const HS_RESERVED_END: usize = 0x8100_0000;

/// G 阶段页表池（HS 私有；PT-4 前 8 组写死，现仅作布局锚点）。
#[allow(dead_code)]
pub const PAGE_TABLE_POOL_START: usize = 0x8100_0000;
#[allow(dead_code)]
pub const PAGE_TABLE_POOL_SIZE: usize = 0x0010_0000; // 1 MiB
/// PT-4：页表 slab = 紧接旧池的 reserved 空隙帧（2MiB）。不抢 REGION first-fit。
pub const PT_SLAB_START: usize = PAGE_TABLE_POOL_START + 0x0020_0000;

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

/// 第二 guest（B2，Task F2/D44）区域：HPA 0x87000000..0x89000000（32MiB），
/// 区域分配器预留 in-use（配额语义）。B2 的 hgatp 把 GPA 0x85000000..0x87000000
/// 偏移映射到本区域（offset = `GUEST_OFFSET`）——复用同一套 sos-kernel/服务
/// 二进制（QEMU loader 把同一批镜像装到本区对应偏移），内核代码零改动。
pub const B_GUEST_START: usize = 0x8700_0000;
pub const B_GUEST_SIZE: usize = 0x0200_0000; // 32 MiB

/// 共享包 cache 区（0x89000000..0x8A000000，16MiB，只读 R|X，配额豁免，D44）：
/// A/B2 的 hgatp 均恒等映射本段；公共内容由 QEMU loader 装配期载入（run.sh
/// 生成 "SOSC0001..." 并装载）。无写映射（两 guest 的 G 阶段 perm 仅 R+X）。
pub const SHARED_CACHE_START: usize = 0x8900_0000;
pub const SHARED_CACHE_SIZE: usize = 0x0100_0000; // 16 MiB

/// RAM disk 块设备区（0x8A000000..0x8C000000，32MiB，D50/J4）：FS 无关的
/// 块设备数据面——分配器预留 in-use（正常配额记账），**仅 A guest**（kernel
/// guest）的 hgatp 恒等 RW 映射（B2 无本区映射——数据面归 guest A 的块设备
/// 服务，D50）。块设备服务映像位于共享 cache 区（0x89A00000，运行期装载）。
pub const RAMDISK_START: usize = 0x8A00_0000;
pub const RAMDISK_SIZE: usize = 0x0200_0000; // 32 MiB

/// virtio MMIO 设备区（Task H/D16：0x10000000..0x10200000，2MiB，恒等 RW）。
/// QEMU virt 机 virtio-mmio 基址 0x10001000 落在本区（首槽；实现时读 magic
/// 0x74726976 实证）。**仅 A guest**（kernel guest）的 hgatp 恒等映射本段
/// （B2 无本区映射——设备归 guest A 的网络渠道服务，与 RAM disk 同款纪律）。
/// G 阶段 root 索引 0（0x10000000 >> 30 == 0），与内核区/cache/ramdisk 的
/// root 索引 2 不同根项——hivebase 侧在 root[0] 挂同一中间表（见 mmu.rs
/// build_mmio_map）。per-process 设备映射（4KiB 叶级 + 设备授权表）为
/// Deferred Concern：ceiling = 全可信进程；trigger = 不可信进程引入。
pub const MMIO_START: usize = 0x1000_0000;
pub const MMIO_SIZE: usize = 0x0020_0000; // 2 MiB（1 个 2MiB 叶）

/// W2（A2）：B workspace 独立 RAM disk 区（HPA 0x8C000000..0x8E000000，
/// 32MiB，2MiB 对齐）。**仅 B workspace**（kernel-B guest）的 hgatp 以
/// GPA 0x8A000000..0x8C000000（恒等 VA、偏移 HPA）映射本段——B 的 vfs
/// 镜像藏匿/blk 数据面 per-workspace 隔离（共享 A 的 ramdisk = 跨
/// workspace 数据损坏）。分配器 init 预留 in-use（A 的 ws create 不可占用）。
/// run.sh 把 vfs 平铺镜像装入 0x8C200000（相对 B-ramdisk 基址 +0x200000）。
pub const B_RAMDISK_START: usize = 0x8C00_0000;
pub const B_RAMDISK_SIZE: usize = 0x0200_0000; // 32 MiB

/// W2（A1）：B-clone 区（HPA 0x8E000000..0x8E200000，2MiB）。B workspace 的
/// G 阶段把 cache 首块 GPA 0x89000000..0x89200000 改指本区（R|X）——
/// run.sh 复制 SOSC 数据块内容 + 模式字节 'N'（offset 0x20）写入；B 的内核/
/// pm 读同一 VA 0x89000020 得 'N' → 内核噪音 gate + pm normal_boot 静默
/// 启动（B 绝不执行 VERIFY 场景链）。A 侧不变（cache 8 块恒等共享）。
/// 分配器 init 预留 in-use（A 的 ws create 不可占用）。
pub const B_CLONE_START: usize = 0x8E00_0000;
pub const B_CLONE_SIZE: usize = 0x0020_0000; // 2 MiB

/// Legacy MM/IPC service image slots, outside the kernel's enlarged PT_LOAD/BSS.
/// Both workspaces use the same two GPAs; B maps them to its own HPA pair.
/// All four HPA frames are permanently reserved from the dynamic allocator.
pub const SERVICE_IMAGE_GPA_START: usize = 0x8F60_0000;
pub const B_SERVICE_IMAGE_HPA_START: usize = 0x8FA0_0000;
pub const SERVICE_IMAGE_PAIR_SIZE: usize = 0x0040_0000; // 2 × 2 MiB

/// B2 hgatp 的 G 阶段偏移：GPA 0x85000000..0x87000000 → HPA 0x87000000..0x89000000。
pub const GUEST_OFFSET: usize = 0x0200_0000;

// 注：B1 静态页表地址（GUEST_A_ROOT=0x81000000 等）已被 PT-4 slab
// （PT_SLAB_START + i*0x8000）取代。16KiB 对齐由 alloc.rs 断言承担。

// 布局不变量编译期校验（几何自洽；页表池几何见 alloc.rs 断言）。
const _: () = {
    assert!(HS_RESERVED_START < HS_RESERVED_END);
    assert!(HS_RESERVED_END == PAGE_TABLE_POOL_START); // 旧页表池紧接 HS 保留区
    assert!(PT_SLAB_START == PAGE_TABLE_POOL_START + 0x0020_0000); // 下一 2MiB 帧
    assert!(PT_SLAB_START + 0x0020_0000 <= GUEST_A_START); // 不踩 guest A
    assert!(GUEST_A_START + GUEST_A_SIZE == GUEST_B_START); // 区域紧邻
                                                            // B 区结束 = 分配器起点（alloc.rs REGION_ALLOC_BASE）；
                                                            // 分配器首块（B2 的 C/D 区）16MiB，其后才是内核 guest 区。
    assert!(GUEST_B_START + GUEST_B_SIZE == 0x8400_0000);
    assert!(KERNEL_GUEST_START == 0x8400_0000 + 16 * 1024 * 1024);
    // F2（D44）：内核区 → B 区 → 共享 cache 区依次紧邻；偏移量自洽。
    assert!(KERNEL_GUEST_START + KERNEL_GUEST_SIZE == B_GUEST_START);
    assert!(B_GUEST_START == KERNEL_GUEST_START + GUEST_OFFSET);
    assert!(B_GUEST_START + B_GUEST_SIZE == SHARED_CACHE_START);
    assert!(SHARED_CACHE_START + SHARED_CACHE_SIZE == 0x8A00_0000);
    // J4（D50）：RAM disk 区紧接共享 cache 区之后，32MiB 2MiB 对齐、在
    // 分配器范围内（0x8C000000 < REGION_ALLOC_END）——分配器正常记账。
    assert!(SHARED_CACHE_START + SHARED_CACHE_SIZE == RAMDISK_START);
    assert!(RAMDISK_START + RAMDISK_SIZE == 0x8C00_0000);
    assert!(RAMDISK_SIZE % (2 * 1024 * 1024) == 0);
    assert!(RAMDISK_START >> 30 == KERNEL_GUEST_START >> 30); // 同一 root 索引（1GiB 段）
                                                              // W2（A2/A1）：B-ramdisk 紧接 A ramdisk、B-clone 紧接 B-ramdisk、B-clone
                                                              // 终点不越区域分配器终点；全部 2MiB 对齐；guest-physical 侧（ramdisk 0x8A000000、
                                                              // clone 0x89000000）与内核区同 root 索引 2（共用同一中间表）。
    assert!(B_RAMDISK_START == RAMDISK_START + RAMDISK_SIZE);
    assert!(B_RAMDISK_SIZE % (2 * 1024 * 1024) == 0);
    assert!(B_RAMDISK_START >> 30 == KERNEL_GUEST_START >> 30);
    assert!(B_CLONE_START == B_RAMDISK_START + B_RAMDISK_SIZE);
    assert!(B_CLONE_SIZE == 2 * 1024 * 1024);
    assert!(B_CLONE_START % (2 * 1024 * 1024) == 0);
    assert!(B_CLONE_START + B_CLONE_SIZE <= 0x8FE0_0000); // REGION_ALLOC_END
    assert!(SERVICE_IMAGE_GPA_START % (2 * 1024 * 1024) == 0);
    assert!(B_SERVICE_IMAGE_HPA_START == SERVICE_IMAGE_GPA_START + SERVICE_IMAGE_PAIR_SIZE);
    assert!(B_SERVICE_IMAGE_HPA_START + SERVICE_IMAGE_PAIR_SIZE == 0x8FE0_0000);
    assert!(B_CLONE_START + B_CLONE_SIZE < SERVICE_IMAGE_GPA_START);
    assert!(SERVICE_IMAGE_GPA_START >> 30 == KERNEL_GUEST_START >> 30);
    // Task H：MMIO 区几何——2MiB 对齐、单叶（2MiB）、root 索引 0（与内核区
    // root 索引 2 不同根项）、不与任何既有区域重叠、覆盖 QEMU virtio-mmio
    // 基址 0x10001000。
    assert!(MMIO_START % (2 * 1024 * 1024) == 0 && MMIO_SIZE % (2 * 1024 * 1024) == 0);
    assert!(MMIO_SIZE / (2 * 1024 * 1024) == 1);
    assert!(MMIO_START >> 30 == 0 && MMIO_START >> 30 != KERNEL_GUEST_START >> 30);
    assert!(MMIO_START + MMIO_SIZE <= GUEST_A_START); // 低于全部 guest 区域
    assert!(MMIO_START <= 0x1000_1000 && 0x1000_1000 + 0x200 <= MMIO_START + MMIO_SIZE);
    // 偏移映射的 GPA 范围恰为内核区（同一套二进制复用同一链接地址）。
    assert!(KERNEL_GUEST_START + GUEST_OFFSET == B_GUEST_START);
};

/// 支持的物理 hart 数（S2-1/`-smp 4` 验收上限）。
pub const MAX_HARTS: usize = 4;
/// `HOST_FRAMES` 步长（字节）。`hs_entry.S` 用 `slli hart, 8` 索引。
#[allow(dead_code)]
pub const HOST_FRAME_STRIDE: usize = 256;

/// HS 运行环境保存帧（`hs_entry.S` 布局：sp, ra, gp, tp, s0..s11, sstatus，共 17 字）。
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

/// 当前 guest 上下文指针（`hs_entry.S` 按符号读写；Rust 侧冗余写入使其成为链接根符号）。
/// R1 (b) per-hart（S2-2）。
#[no_mangle]
#[used]
pub static mut CURRENT_GUESTS: [usize; MAX_HARTS] = [0; MAX_HARTS];

/// HS 运行环境保存帧。R1 (b) per-hart（S2-2）；步长 256。
#[no_mangle]
#[used]
pub static mut HOST_FRAMES: [HostFrame; MAX_HARTS] = [HostFrame::empty(); MAX_HARTS];

/// per-hart idle ctx（S2-2 锚定；S2-3 才接入 `pick_next`）。
pub static mut IDLE_CTXS: [GuestContext; MAX_HARTS] = [GuestContext::new(); MAX_HARTS];

/// boot 把 `tp` 设为 hartid（`entry.S` `_start` / `_start_secondary`）。
/// trap 路径在恢复 host frame 之后 `tp` 才再次等于 hartid。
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

/// 本 hart 当前 guest ctx 指针（0 = 无）。调用方须在 host 上下文（`tp`=hartid）。
#[inline]
pub fn current_guest_ptr() -> usize {
    let h = this_hart();
    if h >= MAX_HARTS {
        return 0;
    }
    unsafe { CURRENT_GUESTS[h] }
}

/// init hart 在拉副 hart 之前填 idle ctx 的 `host_hart`（R11）。
pub fn init_idle_ctxs() {
    unsafe {
        for h in 0..MAX_HARTS {
            IDLE_CTXS[h] = GuestContext::new();
            IDLE_CTXS[h].host_hart = h;
        }
    }
}
