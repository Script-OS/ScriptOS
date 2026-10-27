//! `hivebase` —— HiveBase-H（HS 底座，Task B1 + B2 + F2）。
//!
//! B1（docs/decisions/index.md D28）：HS trap 入口/出口与 VS→HS trap 路径实测、guest
//! 上下文、hgatp Sv39x4 恒等映射（GPA=HPA，G 阶段真实生效）、SBI console
//! 虚拟化（VS ecall → HS → M 转发）、崩溃隔离（A 非法指令仅 A 终止）。
//!
//! B2：HPA 区域静态分配器（2MiB first-fit + 配额拒绝，`alloc.rs`）、workspace
//! 生命周期原语（create/destroy/restart，`lifecycle.rs`）、G 阶段 fault 越界
//! 遏制（scause 20/21/23 显式分类，`trap.rs`）、SYSTEM 边界占位（类型级不可
//! 构造，`system.rs`）。
//!
//! F2（D44）：双 guest 化——per-guest 定时器上下文（GuestContext 的
//! timer_deadline/saved_hvip；STIP 比较 mtime 与两个 deadline、定向 VSTIP
//! 注入）、guest 轮转运行循环（`run_rotation`：trap/定时器驱动的固定次序
//! A↔B2 轮转）、第二 guest B2（0x87000000..0x89000000，G 阶段偏移映射复用
//! 同一套 sos-kernel/服务二进制）、共享包 cache 区（0x89000000..0x8A000000，
//! R|X 只读、配额豁免，两 guest G 阶段恒等映射，QEMU loader 装配期载入）。
//!
//! 调度：S1 `sched` 模块 = `pick_next` 决策点（默认 RR 与原 `next_runnable`
//! 环形扫描逐字等价）+ D61 状态机四分 + 饥饿 watchdog。VERIFY 恒 RR；
//! NORMAL 面 S4 前台优先（D62）。
//!
//! 不实现：分配器碎片整理（Deferred）、VS 级分页（内核自建，D29）、正式
//! syscall ABI（Task C —— yield-done 用私有 ecall 0x5941 表示，见 `trap.rs`）。

#![no_std]

mod alloc;
mod boot_block;
mod boot_kernel;
mod boot_private_handoff;
mod boot_reservation;
mod boot_resident_gateway;
mod boot_store;
/// pub：boot（二进制 crate）经 `hivebase::console` 复用本 crate 的 SBI legacy
/// console helper（复用方向 boot → hivebase，见 console.rs 头注释）。
pub mod console;
mod context;
mod csr;
mod device;
mod device_gstage;
#[cfg(all(target_arch = "riscv64", feature = "formal-boot"))]
mod formal_start;
#[cfg(all(target_arch = "riscv64", feature = "formal-boot"))]
mod formal_trap;
mod frame_ledger;
mod frames;
mod lifecycle;
mod mmu;
mod mp;
mod platform;
mod ram;
#[cfg(all(target_arch = "riscv64", feature = "formal-boot"))]
mod raw_boot;
mod rpc;
mod sched;
mod system;
#[cfg(not(feature = "formal-boot"))]
mod trap;
mod workspace;
mod workspace_memory;

#[cfg(all(target_arch = "riscv64", feature = "formal-boot"))]
pub use formal_start::start_formal_with_dtb;

use console::{halt, putstr};
#[cfg(not(feature = "formal-boot"))]
use console::{putdec, puthex};
#[cfg(not(feature = "formal-boot"))]
use context::{
    B_GUEST_SIZE, B_GUEST_START, GUEST_A_SIZE, GUEST_A_START, GUEST_B_SIZE, GUEST_B_START,
    HS_RESERVED_END, HS_RESERVED_START, KERNEL_GUEST_SIZE, KERNEL_GUEST_START, SHARED_CACHE_START,
};
#[cfg(not(feature = "formal-boot"))]
use mmu::hgatp_value;

// guest 代码（global_asm 嵌入独立 section，HS 启动时 memcpy 到 guest 区域）。
// 全部 pc-relative、无绝对重定位、不用栈，见各 guest_*.S 头部注释。
#[cfg(not(feature = "formal-boot"))]
extern "C" {
    static guest_a_start: u8;
    static guest_a_end: u8;
    static guest_b_start: u8;
    static guest_b_end: u8;
    static guest_c_start: u8;
    static guest_c_end: u8;
    static guest_f2b_start: u8;
    static guest_f2b_end: u8;
}

/// 区域分配器粒度示例请求（B2 场景：C/D 各 16MiB）。
#[cfg(not(feature = "formal-boot"))]
const GUEST_16M: usize = 16 * 1024 * 1024;
/// 配额拒绝请求：超过分配器全部自由空间（范围 190MiB）。
#[cfg(not(feature = "formal-boot"))]
const QUOTA_REQ: usize = 200 * 1024 * 1024;

/// F2（D44）：B2 探针镜像的 HPA（B 区域内空闲 2MiB 区块——同一批 sos-kernel/
/// 服务二进制已由 QEMU loader 装到 B 区对应偏移，探针不覆盖任何装配镜像）。
/// 入口 GPA = HPA - GUEST_OFFSET（偏移映射下执行）。
#[cfg(not(feature = "formal-boot"))]
const B2_PROBE_HPA: usize = 0x87E0_0000;
/// 共享包 cache 区公共内容魔数（run.sh 生成 "SOSC0001..." 装载到 0x89000000；
/// 与 guest_f2b.S 校验互指）：word0 = "SOSC" LE、word1 = "0001" LE。
#[cfg(not(feature = "formal-boot"))]
const SHARED_MAGIC0: usize = 0x4353_4f53;
#[cfg(not(feature = "formal-boot"))]
const SHARED_MAGIC1: usize = 0x3130_3030;
/// hvip.VSTIP（bit6；与 trap.rs HVIP_VSTIP 同义，轮转循环注入用）。
#[cfg(not(feature = "formal-boot"))]
const HVIP_VSTIP_BIT: usize = 1 << 6;

/// S2-1：第一个进入 payload 的 hart 成为 init hart。
pub fn claim_init_hart(hartid: usize) -> bool {
    mp::claim_init_hart(hartid)
}

/// S2-6：panic owner 选举 + emergency 输出。
pub fn panic_try_own(hartid: usize) -> bool {
    console::panic_try_own(hartid)
}

pub fn putstr_emergency(s: &str) {
    console::putstr_emergency(s);
}

pub fn putdec_emergency(n: usize) {
    console::putdec_emergency(n);
}

pub fn this_hart() -> usize {
    context::this_hart()
}

/// S2-1/S2-2：副 hart 确认 HS、证明本 hart HOST_FRAMES 槽后停靠。
/// S2-3 才进 `run_rotation`。
#[cfg(not(feature = "formal-boot"))]
pub fn start_secondary(hartid: usize) -> ! {
    mp::start_secondary(hartid);
}

/// boot（Task A）在确认进入 HS 后调用本函数交接；本函数执行 B2 验证场景后
/// 经 SBI shutdown 干净退出，不返回。
#[cfg(not(feature = "formal-boot"))]
pub fn start() -> ! {
    start_with_dtb(0)
}

/// `dtb` = rustsbi 交给 payload 的 a1（FDT）。PT-1 在改任何映射之前发现 RAM。
#[cfg(not(feature = "formal-boot"))]
pub fn start_with_dtb(dtb: usize) -> ! {
    putstr("\n[hivebase] HiveBase-H init (Task B2): configuring HS trap delegation\n");
    trap::configure_traps();
    // W1（QEMU 11 串口流控 workaround ②）：使能 16550a RX FIFO——非 FIFO
    // 模式下 QEMU serial 的 can_receive = !(LSR.DR) 使整条 chardev 交付链
    // 按 1 字节流控停滞（动态 guest 轮转改变 guest 轮询时序后输入路径
    // 确定性卡死，W1 实测；机制见 console.rs uart_enable_fifo 注释）。
    console::uart_enable_fifo();
    let inventory = discover_and_adopt_platform(dtb);
    alloc::init();
    // D121/PT-2：全部 enabled RAM range 进入唯一稀疏 host-frame ledger；旧 REGION_*
    // 分配器只是冻结运行时的适配器，不再定义物理内存边界。
    if frames::init(inventory).is_err() {
        putstr("[hivebase] D121 physical extent ledger admission FAILED\n");
        halt();
    }
    if boot_reservation::init_qemu_virt(inventory).is_err() {
        putstr("[hivebase] D124 boot reservation authority admission FAILED\n");
        halt();
    }
    // 当 DTB 提供旧 256MiB 边界以上的 RAM 时，必须证明该空间可分配、可回收。
    // 256MiB profile 没有该范围，因而不输出此证据。
    if let Some(hpa) = frames::prove_roundtrip_at_or_above(0x9000_0000) {
        putstr("[hivebase] D121 extended RAM roundtrip: ");
        puthex(hpa);
        putstr(" allocated/freed above legacy boundary\n");
    }
    // PT-4：页表组改走 reserved 空隙帧 slab。不抢 0x84000000。
    alloc::pt_slab_init();
    pt3_smoke();
    putstr("[hivebase] PT-5: map_block a2 is GPA (workspace window)\n");
    // S2-2：idle ctx 在拉副 hart 之前填 host_hart（R11）。
    context::init_idle_ctxs();
    // S2-1：共享设备由 DTB 指定的 init hart 初始化（R11）后，再只拉起 inventory
    // 中其余 enabled hart；单 hart profile 不发出 HSM 启动请求。
    if !mp::bringup_secondary() {
        putstr("[hivebase] D121 hart bring-up FAILED\n");
        halt();
    }
    mp::prove_host_frame();
    if !rpc::serve_boot_ping() || !mp::prove_halt_quorum() || !mp::prove_remote_fence() {
        putstr("[hivebase] D121 enabled hart online proof FAILED\n");
        halt();
    }
    mp::report_online();
    // W2：启动模式读点（B 侧 guest 装配判定源——VERIFY = F2 探针、
    // NORMAL 面（'N'/'D'）= B workspace 真实内核；见 mode_normal 注释）。
    unsafe { read_boot_mode() };
    putstr("[hivebase] memory layout: HS reserved ");
    puthex(HS_RESERVED_START);
    putstr("..");
    puthex(HS_RESERVED_END);
    putstr(", PT-4 slab 64 x 32KiB (HS-private)\n");
    putstr("[hivebase] region allocator: ");
    puthex(alloc::REGION_ALLOC_BASE);
    putstr("..");
    puthex(alloc::REGION_ALLOC_END);
    putstr(" (2MiB first-fit), page-table slab: ");
    putdec(alloc::PT_POOL_GROUPS);
    putstr(" groups\n");

    unsafe {
        scenario();
    }
    // scenario 内已 SBI shutdown；到达此处仅当 shutdown 意外返回。
    halt();
}

// DTB discovery carries large temporary arrays. End their stack lifetime before FrameLedger
// initialization; inlining this into the shared caller retains both frames at once (HS 128KiB).
#[inline(never)]
pub(crate) fn discover_and_adopt_platform(dtb: usize) -> &'static platform::PlatformInventory {
    let inventory = match platform::discover_from_ptr(dtb) {
        Ok(inventory) => inventory,
        Err(_) => {
            putstr("[hivebase] D121 platform inventory FAILED\n");
            halt();
        }
    };
    if ram::adopt(inventory).is_err()
        || mp::adopt_inventory(inventory).is_err()
        || device::adopt_inventory(inventory).is_err()
    {
        putstr("[hivebase] D121 platform consumer admission FAILED\n");
        halt();
    }
    inventory
}

/// PT-3 冒烟：帧池取还复原 + scatter 叶回读。不占用 scenario 资源。
#[cfg(not(feature = "formal-boot"))]
fn pt3_smoke() {
    let (_, _, free0) = frames::stats();
    let h = match frames::alloc_frame() {
        Some(x) => x,
        None => {
            putstr("[hivebase] PT-3 pool: DENIED (no free frame)\n");
            return;
        }
    };
    let restored = frames::free_frame(h) && frames::stats().2 == free0;
    putstr("[hivebase] PT-3 pool: alloc/free 2 MiB @ ");
    puthex(h);
    putstr(if restored {
        " (count restored)\n"
    } else {
        " (count NOT restored)\n"
    });
    let (root, mid) = match alloc::pt_alloc() {
        Ok(p) => p,
        Err(_) => {
            putstr("[hivebase] PT-3 pte: DENIED (pt pool)\n");
            return;
        }
    };
    let gpa = 0x8E20_0000usize;
    let hpa = 0x8E60_0000usize;
    let got = unsafe {
        crate::mmu::map_frame(root, mid, gpa, hpa);
        let v = crate::mmu::leaf_hpa(mid, gpa);
        crate::mmu::unmap_frame(mid, gpa);
        v
    };
    let _ = alloc::pt_free(root);
    putstr("[hivebase] PT-3 pte: GPA ");
    puthex(gpa);
    putstr(" -> HPA ");
    puthex(hpa);
    if got == Some(hpa) {
        putstr(" (scatter leaf ok)\n");
    } else {
        putstr(" (scatter leaf FAIL)\n");
    }
}

/// B2 验证场景（顺序确定；每一步的成功/失败都有可 grep 的日志行）。
///
/// 顺序（对应 Verification Tier 证据清单）：
/// 1. B1 回归：A（非法指令→Dead）、B（完整打印→Done）；
/// 2. C 越界遏制：load 未映射 GPA → scause=21 → C Dead；
/// 3. destroy(C) → create(D) 区域地址与 C 相同（回收复用）；
/// 4. restart(B) → B 再次完整打印 → 再次 Done（真实重建）；
/// 5. 配额拒绝：200MiB 请求被结构化拒绝，系统继续；
/// 6. SYSTEM entry → DENIED；
/// 7. B2 OK 成功行；
/// 8. F2（D44）：kernel guest A + 第二 guest B2 双 guest 轮转——
///    A 侧共享区 HLV 校验 → B2 创建（偏移映射 + 共享区 R|X）→ 轮转循环
///    （A 完整 F1 链不回归 + B2 轻量场景：boot/共享区校验/越界隔离负向）
///    → 两 guest 收口 → F2 OK → SBI shutdown（QEMU 退出码 0）。
#[cfg(not(feature = "formal-boot"))]
unsafe fn scenario() {
    // ---- 1. B1 回归：静态 fixture A / B ----
    let ha = lifecycle::create_fixture(
        "A",
        GUEST_A_START,
        GUEST_A_SIZE,
        &raw const guest_a_start,
        &raw const guest_a_end,
    )
    .expect("fixture A must be created");
    let hb = lifecycle::create_fixture(
        "B",
        GUEST_B_START,
        GUEST_B_SIZE,
        &raw const guest_b_start,
        &raw const guest_b_end,
    )
    .expect("fixture B must be created");

    run_by_handle(ha); // A：打印 A123 → 非法指令 → scause=2 → Dead
    run_by_handle(hb); // B：打印 B12345 → yield-done → Done

    // ---- 2. C 越界遏制 ----
    let hc = lifecycle::create(
        "C",
        GUEST_16M,
        &raw const guest_c_start,
        &raw const guest_c_end,
    )
    .expect("guest C must be created");
    let c_region = lifecycle::ctx(hc).expect("ctx C").region_start;
    run_by_handle(hc); // C：打印 C123 → load 未映射 GPA → scause=21 → Dead

    // ---- 3. destroy(C) → create(D) 回收复用 ----
    lifecycle::destroy(hc).expect("destroy C");
    let hd = lifecycle::create(
        "D",
        GUEST_16M,
        &raw const guest_b_start,
        &raw const guest_b_end,
    )
    .expect("guest D must be created");
    let d_region = lifecycle::ctx(hd).expect("ctx D").region_start;
    putstr("[hivebase] lifecycle: destroy(C)->create(D) region reuse: D @ ");
    puthex(d_region);
    putstr(" vs C @ ");
    puthex(c_region);
    if d_region == c_region {
        putstr(" — same address (reclaim OK)\n");
    } else {
        putstr(" — MISMATCH (reclaim FAILED), halting\n");
        halt();
    }

    // ---- 4. restart(B)：重置上下文 + 重新载入镜像 ----
    lifecycle::restart(hb).expect("restart B");
    run_by_handle(hb); // B 再次完整打印 → 再次 Done

    // ---- D 运行（复用区域真实可用） ----
    run_by_handle(hd); // D：完整打印 → Done

    // ---- 5. 配额拒绝：请求超过全部自由区域 ----
    let quota = lifecycle::create(
        "Q",
        QUOTA_REQ,
        &raw const guest_a_start,
        &raw const guest_a_end,
    );
    if quota.is_err() {
        putstr("[hivebase] quota: 200 MiB create DENIED (structured reject), system continues\n");
    } else {
        putstr("[hivebase] quota: 200 MiB create unexpectedly SUCCEEDED — halting\n");
        halt();
    }

    // ---- 6. SYSTEM 边界 ----
    if let Ok(_gate) = system::acquire_system() {
        putstr("[hivebase] SYSTEM entry unexpectedly GRANTED — halting\n");
        halt();
    }
    putstr("[hivebase] SYSTEM boundary: no runtime entry path exists (type-level gate)\n");

    // ---- 7. 汇总 + B2 OK ----
    let a_state = lifecycle::ctx(ha).expect("ctx A").state;
    let b_state = lifecycle::ctx(hb).expect("ctx B").state;
    putstr("[hivebase] summary: guest A = ");
    putstr(state_str(a_state));
    putstr(", guest B = ");
    putstr(state_str(b_state));
    putstr("\n[hivebase] B2 OK: quota + lifecycle + isolation verified (destroy-reuse, restart, quota-deny, SYSTEM-deny)\n");

    // ---- 8. F2（D44）：内核 guest A（sos-kernel，D29/D30）+ 第二 guest B2 双 guest 轮转 ----
    // 内核镜像已由 QEMU -device loader 装入 0x85000000；B2 区域
    // （0x87000000..0x89000000）由同一批镜像在偏移处装配；共享包 cache 区
    // （0x89000000）公共内容由 loader 装配期载入（run.sh）。定时器虚拟化
    // （per-guest deadline + 定向 VSTIP 注入）见 trap.rs 与本文件 run_rotation。
    let hk = lifecycle::create_kernel_fixture("kernel", KERNEL_GUEST_START, KERNEL_GUEST_SIZE)
        .expect("kernel guest must be created");

    // A 侧共享区校验：hivebase 经 kernel guest 的 hgatp 用 HLV 读（G 阶段真实
    // 生效——A 的 hgatp 含 cache 区 R|X 恒等映射；A 的 guest 代码零改动且其
    // VS 级页表不覆盖 0x89000000，故 A 侧校验由 HS 以 HLV 完成。HLV 成功即
    // 证明 A 的 G 阶段可翻译该 GPA）。
    {
        let a_root = lifecycle::ctx(hk).expect("ctx kernel").hgatp_root;
        csr::write_hgatp(hgatp_value(a_root));
        let w0 = hlv_read_word(SHARED_CACHE_START);
        let w1 = hlv_read_word(SHARED_CACHE_START + 4);
        putstr("[hivebase] shared cache verify via guest kernel hgatp (HLV): GPA ");
        puthex(SHARED_CACHE_START);
        putstr(" -> HPA ");
        puthex(SHARED_CACHE_START);
        putstr(" word0=");
        puthex(w0);
        putstr(" word1=");
        puthex(w1);
        if w0 == SHARED_MAGIC0 && w1 == SHARED_MAGIC1 {
            putstr(" (R|X) OK\n");
        } else {
            putstr(" (R|X) MISMATCH — halting\n");
            halt();
        }
    }

    // W2：B 侧 guest 装配按启动模式分流——
    // - VERIFY：B2（ws 1）= F2 探针（B1–J/F2 判定逐字回归；pm ws_scenario 的
    //   status(1)=Dead 前提）；B workspace 内核在 A 的 SRST 收口相位 boot
    //   （静默 boot 证据，零污染）。
    // - NORMAL：ws 1 留空——A 的 shell 首次 op 6（boot 完成）时创建 B
    //   workspace 真实内核（boot 相位错开：A 完整 boot 后 B 才 boot，
    //   双方证据行互不切碎；见 workspace.rs ws_self）。
    if mode_normal() {
        workspace::register(0, hk);
        workspace::mark_interactive(0);
        putstr("[hivebase] W2 NORMAL mode: ws 0 = kernel guest A (handle ");
        putdec(hk);
        putstr(") registered; ws 1 = B workspace created on A shell identity query (op 6) — B boots quiet NORMAL after A boot completes (no VERIFY scenario chain in B)\n");
    } else {
        let hb2 = lifecycle::create_offset_fixture(
            "B2",
            B_GUEST_START,
            B_GUEST_SIZE,
            B2_PROBE_HPA,
            &raw const guest_f2b_start,
            &raw const guest_f2b_end,
        )
        .expect("guest B2 must be created");

        // W1：ws id 空间固定注册——ws 0 = kernel guest A、ws 1 = B2（F2 探针）。
        // 轮转循环以 ws 表为动态 guest 集（F2 固定次序 A↔B2 扩为动态集）。
        workspace::register(0, hk);
        workspace::mark_interactive(0);
        workspace::register(1, hb2);
        putstr("[hivebase] W1 workspace ids registered: ws 0 = kernel guest A (handle ");
        putdec(hk);
        putstr("), ws 1 = B2 (handle ");
        putdec(hb2);
        putstr(") — dynamic guests join via syscall 12 (D28); B workspace kernel boots at SRST close-out (W2)\n");
    }

    // F2 轮转循环：kernel guest A 与 B2 按固定次序轮转（trap/定时器驱动），
    // 直至两 guest 证据收口 → F2 OK → SRST shutdown（正常不返回）。
    // W1：轮转集 = ws 表（kernel + B2 + 动态 guest——动态 create 加入、
    // destroy 移除；per-guest 定时器上下文按既有模式）。
    run_rotation();
    halt(); // 防御：run_rotation 内已 SRST shutdown（正常不返回）
}

/// 顺序运行一个 guest 直到 trap 终止（Dead/Done）。B2 不变式：终止的 guest
/// 不再进入（除非 restart）。
#[cfg(not(feature = "formal-boot"))]
unsafe fn run_by_handle(handle: usize) {
    sched::mark_running(handle, sched::this_hart_id());
    let ctx = lifecycle::ctx_mut(handle).expect("guest handle must be in use");
    putstr("[hivebase] entering guest ");
    putstr(ctx.name_str());
    putstr(": hgatp = ");
    puthex(hgatp_value(ctx.hgatp_root));
    putstr("\n");
    let _code = trap::run_guest(ctx);
    // run_guest 返回 ⇒ guest 已终止或到达轮转点；B1/B2 fixture 无定时器、
    // 无 SRST，只会经终止码返回。trap 分类诊断由 hs_trap_handle 打印。
}

/// F2（D44）双 guest 轮转循环：kernel guest A 与 B2 按固定次序轮转。
/// W1 扩展：轮转集 = **ws 表**（ws 0 = kernel、ws 1 = B2、ws 2.. = 动态
/// guest——动态 create 加入轮转、destroy 移除；per-guest 定时器上下文按
/// 既有模式）。动态 guest 不存在时行为与 F2 逐字一致（两 guest 固定次序
/// A→B2 是 ws 表初始内容的特例）。
///
/// 轮转点（hs_trap_handle 返回码）：set_timer（TRAP_ROT_SET_TIMER）/ STIP
/// （TRAP_ROT_STIP）/ SRST（TRAP_ROT_SRST）；console putchar 等普通 trap 恢复
/// 同一 guest（返回 0，不轮转），保证双方证据行的输出完整连续。每轮
/// 进入前恢复该 guest 的 hgatp/hvip/上下文（run_guest 内做），离开时保存
/// hvip（含 guest 自身对 VSTIP 的应答结果）。STIP 时比较 mtime 与全部
/// guest 的 deadline：哪个（些）到期就向哪个（些）guest 注入 VSTIP（写
/// hvip 前保存旧值）；重编程 mtimecmp = min(全部 deadline)。终止/关机请求
/// 的 guest 的 deadline 解除武装（MAX）。
///
/// 确定性时间线：A 先入（boot + 首片 set_timer → 轮转）→ B2 round 1（boot +
/// 共享区校验 + set_timer(100k) → 轮转）→ A 运行至 B2 deadline 到期（STIP →
/// 注入 B2 → 轮转）→ B2 round 2（VSTI 应答 + 越界 → B2 Dead）→ A 继续其
/// F1 链（A 的 per-guest 定时器语义与单 guest 时一致：其 deadline 值原样
/// 编程、VSTIP 原样交付；B2 已死时轮转退化为恢复 A，等价 D30 路径）→
/// A 的 SRST → 两 guest 收口 → 真正 SRST。
///
/// W1 动态相位（VERIFY ws_scenario / NORMAL `ws create` 期间）：动态 guest
/// 加入后轮转次序 = kernel → B2(VERIFY Dead 跳过) → W2 → kernel …；W2
/// **20ms deadline + spin、零 VSTIP 机制**（guest_w.S：W2-FIX 2026-08-17
/// 终稿——片长必须 ≤ 内核片（50ms），否则探针的远期 deadline 恒占
/// 「干净进入」槽（唯一无 pending VSTIP 的进入 = 内核 guest 的 VU 时间
/// 片来源），内核 guest 每次进入都带 pending VSTIP → 立即 set_timer 轮转
/// → VU（shell）永无执行 → getchar 轮询停 → 输入链冻结——'D' 实测
/// rotation trace 定位；20ms 片使探针 deadline 恒为最小、每次 STIP 注入
/// 并由其 set_timer ecall 清除（trap.rs SET_TIMER 分支清 hvip.VSTIP），
/// 干净进入槽轮转回内核 guest；VSTI handler 机制因 QEMU 11 应答不可靠面
/// 整体移除、spin 而非 WFI（WFI 停摆 vCPU → 虚拟时钟冻结 → STIP 唤醒与
/// chardev 自愈全停摆——'N' 实测），见 guest_w.S 头注释），destroy 后
/// 移除。**节奏说明**：W2 存活期间 A 的真实时间片被 W2 的片打断（STIP
/// 中断 A → 注入 W2 → 轮转），A 的 VS 定时器语义不变（其 deadline/VSTIP
/// 原样编程/交付，仅真实时间变长）——ws 场景插入点按此选定（避开判定
/// 密集区，见 service_pm）。
///
/// W1 关机语义：SRST 请求 = 全系统收口——所有存活 guest 解除武装 + 置 Done
/// （动态 spin 探针无关机请求路径，不终止会永续轮转），随后真正转发 M。
/// W2（A6）双收口：SRST 先收口当前 guest——NORMAL 下其余存活 guest（B
/// workspace）同步收口（B 空转或 B 侧同步关机）；VERIFY 下 A 的 SRST 先
/// boot B workspace（静默 boot 证据：B 内核 boot → 服务静默启动 → B shell
/// 提示符），B 的 shell 首次 op 6（B_READY）后 N 个轮转点同步收口 B →
/// 真正 SRST（F2 同款「先收口再关机」语义）。
#[cfg(not(feature = "formal-boot"))]
unsafe fn run_rotation() {
    // A/B2 各自一次性的注入证据行（A 保持 C1 原文案，见打印处注释）。
    // R1 (c) hart0 独占（S2 central：决策 hart 独占调度诊断 / 收口计数）。
    static mut A_INJECT_PRINTED: bool = false;
    static mut B2_INJECT_PRINTED: bool = false;
    // W2（VERIFY SRST 收口相位）：B workspace 是否已创建 + 收口轮转计数。
    static mut B_KERNEL_BOOTED: bool = false;
    static mut B_READY_ROTATIONS: usize = 0;
    static mut SRST_ROTATIONS: usize = 0;
    // W2（2026-08-17）：NORMAL rotate 证据行噪音门控——per-guest 一次性标记，
    // 下标 = guest 句柄（guest 表槽下标 < MAX_GUESTS，与打印处的 guest 身份
    // 同维度）。destroy→create 复用同一槽下标时该 guest 的首入行早已打印，
    // NORMAL 存在性锚点（rotate: entering guest W2/B2）不受影响。
    // R1 (c) hart0 独占。
    static mut ROTATE_ENTRY_PRINTED: [bool; lifecycle::MAX_GUESTS] = [false; lifecycle::MAX_GUESTS];

    // ws 表固定条目：ws 0 = kernel guest A、ws 1 = B2（VERIFY：探针；
    // NORMAL：B workspace——A boot 后由 op 6 触发创建，见 workspace.rs）。
    let kernel_handle = workspace::snapshot()[0];
    let b2_handle = workspace::snapshot()[1];

    let mut current = kernel_handle;
    let mut prev: Option<usize> = None;
    let mut shutdown_requested = false;
    // 初态 Ready；进入轮转标 Running{0}（D61 单所有权）。
    sched::mark_running(current, sched::this_hart_id());

    loop {
        crate::rpc::poll();
        // ---- W2 VERIFY：SRST 收口相位的 B 侧收口判定 ----
        // B_READY（B 的 shell 首次 op 6）之后 N 个轮转点收口——B 的提示符/
        // banner 是同步 putchar（trap 内完成），1-2 个轮转点即足，取 5 余量；
        // 防御上限 1200 轮转点（~60s）防 B 永不 READY 的无限轮转。
        if shutdown_requested && workspace::b_ready() && B_READY_ROTATIONS >= 5 {
            putstr("[hivebase] W2: B workspace boot complete (shell identity op 6) + close-out rotations — sync shutdown, dual SRST close-out\n");
            close_out_all();
            break;
        }
        if shutdown_requested && SRST_ROTATIONS >= 1200 {
            putstr("[hivebase] W2: B workspace close-out rotation cap reached — forcing sync shutdown\n");
            close_out_all();
            break;
        }
        // ---- 进入 current：轮转行（切换时打印）+ run_guest 内恢复 hgatp/hvip ----
        if prev != Some(current) {
            let c = lifecycle::ctx(current).expect("current guest ctx must be in use");
            // ---- W2 噪音门控（2026-08-17）：NORMAL 面（'N'/'D'）下 rotate
            // 证据行 per-guest 仅首次进入时打印一次，之后的切换静默 ----
            // 噪音来源：NORMAL 的 B workspace 常驻后 A/B 双内核按 ~50ms 片轮流
            // 切换，每片一次 rotate 行（用户实测 4759 行/会话刷屏）。门控依据：
            // VERIFY 判定逐字依赖全部 rotate 行（F2/W1 回归基线计数），VERIFY
            // 下本门控恒 false；NORMAL 判定只依赖两处存在性锚点（`rotate:
            // entering guest W2` / `rotate: entering guest B2`）——每 guest 首入
            // 一次即命中。B-clone 与模式字节的关系：hivebase 直读的是真实 cache
            // 0x89000020 = A 的模式字节（HS satp=0 Bare 物理直读，见
            // read_boot_mode）——正确；不得经 guest G 阶段翻译（HLV 走 guest
            // hgatp，B guest 会读到其 B-clone 映射的 'N'，非本意）。
            // 'N'：零 rotate 行（自检/轮转不得污染实际使用）。
            // 'D'：每 guest 首入一次（判定锚点）。VERIFY：每片都打。
            if !mode_normal() || (hs_note() && !ROTATE_ENTRY_PRINTED[current]) {
                putstr("[hivebase] rotate: entering guest ");
                putstr(c.name_str());
                putstr(": hgatp = ");
                puthex(hgatp_value(c.hgatp_root));
                putstr(", hvip = ");
                puthex(c.saved_hvip);
                putstr(" (per-guest restore)\n");
                ROTATE_ENTRY_PRINTED[current] = true;
            }
            prev = Some(current);
        }
        let code =
            trap::run_guest(lifecycle::ctx_mut(current).expect("current guest ctx must be in use"));
        // run_guest 返回时已把当前 hvip 保存进 current.saved_hvip。

        match code {
            trap::TRAP_TERMINATE => {
                // 终止（Dead/Done）的 guest：deadline 解除武装（不参与 mtimecmp）
                if let Some(c) = lifecycle::ctx_mut(current) {
                    c.timer_deadline = u64::MAX;
                }
                match sched::rotate_to_next(current) {
                    Some(next) => current = next,
                    None => break,
                }
            }
            trap::TRAP_ROT_SET_TIMER => {
                // set_timer：deadline 已更新、hvip.VSTIP 已清（trap.rs）；
                // 重编程 mtimecmp = min(全部 guest 的 deadline)。
                if shutdown_requested {
                    SRST_ROTATIONS += 1;
                    if workspace::b_ready() {
                        B_READY_ROTATIONS += 1;
                    }
                }
                reprogram_timer();
                match sched::rotate_to_next(current) {
                    Some(next) => current = next,
                    None => continue,
                }
            }
            trap::TRAP_ROT_STIP => {
                // STIP：比较 mtime 与全部 guest 的 deadline，向到期的 guest(s)
                // 注入 VSTIP。run_guest 返回时已把当前 guest 的 VSTIP 位保存进其
                // saved_hvip；此处在其上叠加注入位（软件记账），当前 guest
                // 另需读-改-写 CSR bit6（QEMU 11 hvip/mip 共享存储，全写会
                // 破坏 STIP，见 trap.rs run_guest 注释）。
                if shutdown_requested {
                    SRST_ROTATIONS += 1;
                    if workspace::b_ready() {
                        B_READY_ROTATIONS += 1;
                    }
                }
                let now = rdtime();
                for h in workspace::snapshot() {
                    if h == usize::MAX {
                        continue;
                    }
                    if let Some(c) = lifecycle::ctx_mut(h) {
                        if c.timer_deadline != u64::MAX && now >= c.timer_deadline {
                            c.timer_deadline = u64::MAX;
                            // 写 hvip 前保存旧值：saved_hvip 已在 run_guest
                            // 返回时保存；此处在其上叠加注入位。
                            c.saved_hvip |= HVIP_VSTIP_BIT;
                            if h == current {
                                // 当前 guest 的 VSTIP 仍在 CSR 中：注入后同步
                                // （读-改-写只动 bit6，保留 STIP 等其余位）。
                                csr::write_hvip(csr::read_hvip() | HVIP_VSTIP_BIT);
                            }
                            if h == kernel_handle {
                                // A 的一次性注入行：保持 C1 原文案。此时序下
                                // A 的到期总发生在 B2 已死（deadline=MAX）时，
                                // 剩余 deadline 均为 MAX → 重编程即 ack(MAX)，
                                // 且 B2 不可运行 → 恢复 A——文案与实际行为一致
                                // （时间线保证见函数头注释；动态 guest 存在期
                                // 不触发——W2 存活期间 A 的到期发生在 W2 片
                                // 打断之前/之后，首行时机在 B2 死后、W2 创建前
                                // 的既有 F2 相位，不回归）。
                                if !A_INJECT_PRINTED {
                                    A_INJECT_PRINTED = true;
                                    putstr("[hivebase] S-timer -> ack(MAX) -> hvip.VSTIP injected (hideleg bit6), guest resumed\n");
                                }
                            } else if h == b2_handle && !B2_INJECT_PRINTED {
                                B2_INJECT_PRINTED = true;
                                putstr("[hivebase] S-timer: guest B2 deadline expired -> VSTIP injected into B2 (per-guest saved_hvip), rotating\n");
                            }
                        }
                    }
                }
                reprogram_timer();
                match sched::rotate_to_next(current) {
                    Some(next) => current = next,
                    None => continue,
                }
            }
            trap::TRAP_ROT_SRST => {
                // W2（A6）双收口：SRST 请求来自当前 guest（A 或 B）——先收口
                // 当前 guest，再按模式处理其余：
                // - NORMAL：B workspace 已 boot（B 空转）→ 全系统同步收口
                //   （B 侧同步关机——W1 全系统收口语义扩展）。
                // - VERIFY：A 的 SRST → 先 boot B workspace 收集静默 boot
                //   证据（B 内核 boot → 服务静默启动 → B shell 提示符）→
                //   B_READY 后同步收口 B → 真正 SRST（F2 同款「先收口再
                //   关机」语义）。
                shutdown_requested = true;
                if let Some(c) = lifecycle::ctx_mut(current) {
                    c.timer_deadline = u64::MAX;
                    c.state = context::GuestState::Done;
                }
                if mode_normal() {
                    putstr("[hivebase] W2: SRST request — B workspace idle or B-side sync shutdown: closing out all live workspaces (dual close-out)\n");
                    close_out_all();
                    break;
                } else if !B_KERNEL_BOOTED {
                    B_KERNEL_BOOTED = true;
                    putstr("[hivebase] W2: SRST from guest kernel A — A closed out; booting B workspace (quiet NORMAL, offset-mapped) for close-out evidence\n");
                    match lifecycle::create_workspace_b_fixture("WB") {
                        Ok(h) => {
                            workspace::register(2, h);
                            workspace::mark_interactive(2);
                            // 收口相位 A 已 Done：把前台交给 B，否则 AD-3
                            // apps-shell 后台不印提示符，VERIFY `[B]sos:` 判定失配。
                            workspace::set_foreground(2);
                            putstr(
                                "[hivebase] W2: B workspace ws id 2 created (guest 'WB', handle ",
                            );
                            putdec(h);
                            putstr(") — entry GPA 0x85000000 -> HPA 0x87000000, B-clone (mode byte 'D') + shared cache + B-ramdisk\n");
                            sched::mark_running(h, sched::this_hart_id());
                            current = h;
                            continue;
                        }
                        Err(_) => {
                            // create 已打印结构化诊断；B 缺席 → 直接全系统收口。
                            putstr("[hivebase] W2: B workspace create FAILED — falling back to full close-out\n");
                            close_out_all();
                            break;
                        }
                    }
                }
                // VERIFY + B 已 boot：有其他可运行 guest 才继续轮转。
                // 当前 guest 已 Done；None 不能解释为继续运行 current。
                match sched::rotate_to_next(current) {
                    Some(next) => {
                        current = next;
                        continue;
                    }
                    None => {
                        close_out_all();
                        break;
                    }
                }
            }
            // 返回码域核实（trap.rs hs_trap_handle 全分支 + hs_entry.S
            // `_hs_trap_entry` 尾部 `bnez a0, 1f / j resume_guest`）：0（resume）
            // 在汇编层回 guest、不逃逸到本循环；非零只有 TRAP_TERMINATE /
            // TRAP_ROT_SET_TIMER / TRAP_ROT_STIP / TRAP_ROT_SRST（= 1-4），
            // 已被前四臂全覆盖。落入此处即返回码域被破坏 → fail-stop。
            other => panic!("unexpected run_guest return code: {}", other),
        }
    }

    // ---- 全部 guest 收口 ----
    if shutdown_requested {
        if mode_normal() {
            putstr("[hivebase] F2 OK: dual-guest rotation (per-guest timer contexts + G-stage offset mapping) and shared package cache (R|X) verified — guest kernel shutdown via SRST, B workspace (B2) sync-shutdown (W2 dual close-out)\n");
        } else {
            putstr("[hivebase] F2 OK: dual-guest rotation (per-guest timer contexts + G-stage offset mapping) and shared package cache (R|X) verified — guest kernel shutdown via SRST, guest B2 = Dead (F2 probe), B workspace (WB) quiet-booted + sync-shutdown (W2 dual close-out)\n");
        }
    } else {
        putstr("[hivebase] kernel guest terminated unexpectedly — shutting down\n");
    }
    mp::halt_secondaries_for_srst();
    let ret = sbi_rt::system_reset(sbi_rt::Shutdown, sbi_rt::NoReason);
    putstr("[hivebase] ERROR: SBI shutdown returned unexpectedly (error = ");
    putdec(ret.error as usize);
    putstr("), halting\n");
    halt();
}

/// W2（A6）全系统收口：所有存活 guest 解除武装 + 置 Done（B 侧同步关机）。
/// SRST 请求 guest 已在调用前收口（Deadline 清 + Done）。
#[cfg(not(feature = "formal-boot"))]
unsafe fn close_out_all() {
    for h in workspace::snapshot() {
        if h == usize::MAX {
            continue;
        }
        if let Some(c) = lifecycle::ctx_mut(h) {
            c.timer_deadline = u64::MAX;
            c.state = context::GuestState::Done;
        }
    }
}

/// 重编程 mtimecmp = min(全部 guest 的 deadline)（MAX = 未武装/已终止）。
/// sbi_rt::set_timer 内部先清 STIP 再写 mtimecmp（D30 防重入语义）。
#[cfg(not(feature = "formal-boot"))]
unsafe fn reprogram_timer() {
    let mut next = u64::MAX;
    for h in workspace::snapshot() {
        if h == usize::MAX {
            continue;
        }
        if let Some(c) = lifecycle::ctx(h) {
            if c.timer_deadline <= next {
                next = c.timer_deadline;
            }
        }
    }
    sbi_rt::set_timer(next);
}

/// 当前 mtime（HS 模式读 time CSR；mcounteren.TM 由 rustsbi-qemu 置 !0）。
#[cfg(not(feature = "formal-boot"))]
fn rdtime() -> u64 {
    let t: u64;
    unsafe {
        core::arch::asm!(
            "rdtime {t}",
            t = out(reg) t,
            options(nomem, nostack, preserves_flags)
        );
    }
    t
}

/// HLV 读（word）：以当前 hgatp 的 G 阶段翻译读 GPA——用于经 kernel guest
/// 的 hgatp 验证共享 cache 区映射（A 侧校验；HLV 成功即证明 A 的 G 阶段
/// 可翻译该 GPA，若映射缺失则 guest-page fault → hs_unexpected_trap 停机）。
///
/// 编码说明：目标 riscv64gc-unknown-none-elf 的默认 march 不含 H 扩展，
/// LLVM 集成汇编器拒绝 `hlv.w` 助记符（"instruction requires 'H'"）。
/// 为不越出授权面（boot/.cargo/config.toml 的 rustflags 不在 Allowed Change
/// Surface），按特权规范 1.12 直接编码：HLV.W = 0110100_00010_rs1_100_rd_1110011
/// （编码经 GNU binutils 反汇编实证），此处 rs1=a0（addr）、rd=t0（结果），
/// 即 0x680542F3。
#[cfg(not(feature = "formal-boot"))]
unsafe fn hlv_read_word(addr: usize) -> usize {
    let v: usize;
    unsafe {
        core::arch::asm!(
            ".word 0x680542f3", // hlv.w t0, 0(a0)
            in("a0") addr,
            out("t0") v,
            options(nomem, nostack, preserves_flags)
        );
    }
    v
}

#[cfg(not(feature = "formal-boot"))]
fn state_str(state: context::GuestState) -> &'static str {
    match state {
        context::GuestState::Ready => "Ready",
        context::GuestState::Running { .. } => "Running",
        context::GuestState::Dead => "Dead",
        context::GuestState::Done => "Done",
    }
}

// ---------------------------------------------------------------------------
// W2：hivebase 的启动模式读点（与 Task K 的内核/p1.S/p2.S/service-pm 读点
// 同源——shared-cache.bin offset 0x20，HPA 0x89000020）。HS 以物理直读
// （HS 无自身分页，satp=0）区分 VERIFY/NORMAL 以装配 B 侧 guest：
// - VERIFY（'V'）：B2（ws 1）= F2 探针（B1–J/F2 判定逐字回归 + pm ws_scenario
//   status(1)=Dead 前提）；B workspace 内核在 A 的 SRST 收口相位 boot
//   （静默 boot 证据 + 零污染）。
// - NORMAL 面（'N'/'D'——三模式 debug 分级 2026-08-17：'N' 纯净 / 'D'
//   应用级 debug，B 装配与轮转门控同款）：B2（ws 1）= B workspace 真实
//   内核（`ws switch 1` 目标），A 的 shell 首次 op 6（boot 完成信号）时
//   创建（boot 相位错开防日志互切）。
// 值非 'N'/'D' 一律按 VERIFY（防御性默认——与内核同纪律）。
// ---------------------------------------------------------------------------

static BOOT_MODE_NORMAL: BootModeNormal = BootModeNormal(core::cell::UnsafeCell::new(false));
static BOOT_MODE_CLEAN: BootModeClean = BootModeClean(core::cell::UnsafeCell::new(false));

struct BootModeNormal(core::cell::UnsafeCell<bool>);
/// SAFETY：非 pub、单 hart 顺序执行（启动期读一次，此后只读）。
/// R1 (a) boot 后不可变。
unsafe impl Sync for BootModeNormal {}

struct BootModeClean(core::cell::UnsafeCell<bool>);
/// SAFETY：同 BootModeNormal。
unsafe impl Sync for BootModeClean {}

/// NORMAL 面启动模式？（false = VERIFY；'N'/'D' 均 true——B 装配与轮转
/// 首入门控对两种 NORMAL 面同款）。scenario() 首行读一次。
pub fn mode_normal() -> bool {
    // SAFETY：单 hart 顺序执行；启动期写一次，此后只读。
    unsafe { *BOOT_MODE_NORMAL.0.get() }
}

/// 纯净 NORMAL？（`'N'` 才 true）。HS 成功诊断行 / 自检拉 B / S4 激活行
/// / rotate 首入在此面静默——实际使用与 interactive-debug 分离。
pub fn mode_clean() -> bool {
    // SAFETY：同 mode_normal。
    unsafe { *BOOT_MODE_CLEAN.0.get() }
}

/// HS 成功诊断行？（`'N'` 静默；`'D'`/`'V'` 打印。DENIED/PANIC 不走此门）。
pub fn hs_note() -> bool {
    !mode_clean()
}

/// 读共享 cache 模式字节（HPA 0x89000020；HS 物理直读，与 Task K 三读点
/// 同源同址）。'N'/'D' = NORMAL 面；其余打一行诊断后按 VERIFY（防御性默认，
/// 判定语义与改动前一致）。
#[cfg(not(feature = "formal-boot"))]
unsafe fn read_boot_mode() {
    let byte = core::ptr::read_volatile((SHARED_CACHE_START + 0x20) as *const u8);
    if byte != b'N' && byte != b'D' {
        putstr("[hivebase] unexpected boot mode byte ");
        puthex(byte as usize);
        putstr(", using default boot mode\n");
    }
    // SAFETY：单 hart 启动期唯一写者。
    unsafe {
        *BOOT_MODE_NORMAL.0.get() = byte == b'N' || byte == b'D';
        *BOOT_MODE_CLEAN.0.get() = byte == b'N';
    }
}
