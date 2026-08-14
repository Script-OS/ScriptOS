//! `hivebase` —— HiveBase-H（HS 底座，Task B1 + B2 + F2）。
//!
//! B1（`docs/PLAN.md` §3）：HS trap 入口/出口与 VS→HS trap 路径实测、guest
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
//! 不实现：调度策略（固定次序轮转 ceiling，见 PLAN Task F2 Deferred）、
//! 分配器碎片整理（Deferred）、VS 级分页（内核自建，D29）、正式 syscall
//! ABI（Task C —— yield-done 用私有 ecall 0x5941 表示，见 `trap.rs`）。

#![no_std]

mod alloc;
mod console;
mod context;
mod csr;
mod lifecycle;
mod mmu;
mod system;
mod trap;

use console::{halt, putdec, puthex, putstr};
use context::{
    B_GUEST_SIZE, B_GUEST_START, GUEST_A_SIZE, GUEST_A_START, GUEST_B_SIZE, GUEST_B_START,
    HS_RESERVED_END, HS_RESERVED_START, KERNEL_GUEST_SIZE, KERNEL_GUEST_START,
    PAGE_TABLE_POOL_SIZE, SHARED_CACHE_START,
};
use mmu::hgatp_value;

// guest 代码（global_asm 嵌入独立 section，HS 启动时 memcpy 到 guest 区域）。
// 全部 pc-relative、无绝对重定位、不用栈，见各 guest_*.S 头部注释。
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
const GUEST_16M: usize = 16 * 1024 * 1024;
/// 配额拒绝请求：超过分配器全部自由空间（范围 190MiB）。
const QUOTA_REQ: usize = 200 * 1024 * 1024;

/// F2（D44）：B2 探针镜像的 HPA（B 区域内空闲 2MiB 区块——同一批 sos-kernel/
/// 服务二进制已由 QEMU loader 装到 B 区对应偏移，探针不覆盖任何装配镜像）。
/// 入口 GPA = HPA - GUEST_OFFSET（偏移映射下执行）。
const B2_PROBE_HPA: usize = 0x87E0_0000;
/// 共享包 cache 区公共内容魔数（run.sh 生成 "SOSC0001..." 装载到 0x89000000；
/// 与 guest_f2b.S 校验互指）：word0 = "SOSC" LE、word1 = "0001" LE。
const SHARED_MAGIC0: usize = 0x4353_4f53;
const SHARED_MAGIC1: usize = 0x3130_3030;
/// hvip.VSTIP（bit6；与 trap.rs HVIP_VSTIP 同义，轮转循环注入用）。
const HVIP_VSTIP_BIT: usize = 1 << 6;

/// boot（Task A）在确认进入 HS 后调用本函数交接；本函数执行 B2 验证场景后
/// 经 SBI shutdown 干净退出，不返回。
pub fn start() -> ! {
    putstr("\n[hivebase] HiveBase-H init (Task B2): configuring HS trap delegation\n");
    trap::configure_traps();
    alloc::init();
    putstr("[hivebase] memory layout: HS reserved ");
    puthex(HS_RESERVED_START);
    putstr("..");
    puthex(HS_RESERVED_END);
    putstr(", page-table pool +");
    putdec(PAGE_TABLE_POOL_SIZE >> 10);
    putstr(" KiB (HS-private)\n");
    putstr("[hivebase] region allocator: ");
    puthex(alloc::REGION_ALLOC_BASE);
    putstr("..");
    puthex(alloc::REGION_ALLOC_END);
    putstr(" (2MiB first-fit), page-table pool: ");
    putdec(alloc::PT_POOL_GROUPS);
    putstr(" groups\n");

    unsafe {
        scenario();
    }
    // scenario 内已 SBI shutdown；到达此处仅当 shutdown 意外返回。
    halt();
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
    let hc = lifecycle::create("C", GUEST_16M, &raw const guest_c_start, &raw const guest_c_end)
        .expect("guest C must be created");
    let c_region = lifecycle::ctx(hc).expect("ctx C").region_start;
    run_by_handle(hc); // C：打印 C123 → load 未映射 GPA → scause=21 → Dead

    // ---- 3. destroy(C) → create(D) 回收复用 ----
    lifecycle::destroy(hc).expect("destroy C");
    let hd = lifecycle::create("D", GUEST_16M, &raw const guest_b_start, &raw const guest_b_end)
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
    let quota = lifecycle::create("Q", QUOTA_REQ, &raw const guest_a_start, &raw const guest_a_end);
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

    let hb2 = lifecycle::create_offset_fixture(
        "B2",
        B_GUEST_START,
        B_GUEST_SIZE,
        B2_PROBE_HPA,
        &raw const guest_f2b_start,
        &raw const guest_f2b_end,
    )
    .expect("guest B2 must be created");

    // F2 轮转循环：kernel guest A 与 B2 按固定次序轮转（trap/定时器驱动），
    // 直至两 guest 证据收口 → F2 OK → SRST shutdown（正常不返回）。
    run_rotation(hk, hb2);
    halt(); // 防御：run_rotation 内已 SRST shutdown（正常不返回）
}

/// 顺序运行一个 guest 直到 trap 终止（Dead/Done）。B2 不变式：终止的 guest
/// 不再进入（除非 restart）。
unsafe fn run_by_handle(handle: usize) {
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
///
/// 轮转点（hs_trap_handle 返回码）：set_timer（TRAP_ROT_SET_TIMER）/ STIP
/// （TRAP_ROT_STIP）/ SRST（TRAP_ROT_SRST）；console putchar 等普通 trap 恢复
/// 同一 guest（返回 0，不轮转），保证双方证据行的输出完整连续。每轮
/// 进入前恢复该 guest 的 hgatp/hvip/上下文（run_guest 内做），离开时保存
/// hvip（含 guest 自身对 VSTIP 的应答结果）。STIP 时比较 mtime 与两个
/// deadline：哪个（些）到期就向哪个（些）guest 注入 VSTIP（写 hvip 前保存
/// 旧值）；重编程 mtimecmp = min(剩余 deadline)。终止/关机请求的 guest 的
/// deadline 解除武装（MAX）。
///
/// 确定性时间线：A 先入（boot + 首片 set_timer → 轮转）→ B2 round 1（boot +
/// 共享区校验 + set_timer(100k) → 轮转）→ A 运行至 B2 deadline 到期（STIP →
/// 注入 B2 → 轮转）→ B2 round 2（VSTI 应答 + 越界 → B2 Dead）→ A 继续其
/// F1 链（A 的 per-guest 定时器语义与单 guest 时一致：其 deadline 值原样
/// 编程、VSTIP 原样交付；B2 已死时轮转退化为恢复 A，等价 D30 路径）→
/// A 的 SRST → 两 guest 收口 → 真正 SRST。
unsafe fn run_rotation(handle_a: usize, handle_b: usize) {
    // A/B2 各自一次性的注入证据行（A 保持 C1 原文案，见打印处注释）。
    static mut A_INJECT_PRINTED: bool = false;
    static mut B2_INJECT_PRINTED: bool = false;

    let mut current = handle_a;
    let mut prev: Option<usize> = None;
    let mut shutdown_requested = false;

    loop {
        // ---- 进入 current：轮转行（切换时打印）+ run_guest 内恢复 hgatp/hvip ----
        if prev != Some(current) {
            let c = lifecycle::ctx(current).expect("current guest ctx must be in use");
            putstr("[hivebase] rotate: entering guest ");
            putstr(c.name_str());
            putstr(": hgatp = ");
            puthex(hgatp_value(c.hgatp_root));
            putstr(", hvip = ");
            puthex(c.saved_hvip);
            putstr(" (per-guest restore)\n");
            prev = Some(current);
        }
        let code =
            trap::run_guest(lifecycle::ctx_mut(current).expect("current guest ctx must be in use"));
        // run_guest 返回时已把当前 hvip 保存进 current.saved_hvip。

        let other = if current == handle_a { handle_b } else { handle_a };
        let other_runnable = lifecycle::ctx(other)
            .map(|c| c.state == context::GuestState::Running)
            .unwrap_or(false);

        match code {
            trap::TRAP_TERMINATE => {
                // 终止（Dead/Done）的 guest：deadline 解除武装（不参与 mtimecmp）
                if let Some(c) = lifecycle::ctx_mut(current) {
                    c.timer_deadline = u64::MAX;
                }
                if !other_runnable {
                    break;
                }
                current = other;
            }
            trap::TRAP_ROT_SET_TIMER => {
                // set_timer：deadline 已更新、hvip.VSTIP 已清（trap.rs）；
                // 重编程 mtimecmp = min(两个 deadline)。
                reprogram_timer(handle_a, handle_b);
                if !other_runnable {
                    continue;
                }
                current = other;
            }
            trap::TRAP_ROT_STIP => {
                // STIP：比较 mtime 与两个 deadline，向到期的 guest(s) 注入 VSTIP。
                // run_guest 返回时已把当前 guest 的 VSTIP 位保存进其
                // saved_hvip；此处在其上叠加注入位（软件记账），当前 guest
                // 另需读-改-写 CSR bit6（QEMU 11 hvip/mip 共享存储，全写会
                // 破坏 STIP，见 trap.rs run_guest 注释）。
                let now = rdtime();
                for (h, is_current) in [
                    (handle_a, handle_a == current),
                    (handle_b, handle_b == current),
                ] {
                    if let Some(c) = lifecycle::ctx_mut(h) {
                        if c.timer_deadline != u64::MAX && now >= c.timer_deadline {
                            c.timer_deadline = u64::MAX;
                            // 写 hvip 前保存旧值：saved_hvip 已在 run_guest
                            // 返回时保存；此处在其上叠加注入位。
                            c.saved_hvip |= HVIP_VSTIP_BIT;
                            if is_current {
                                // 当前 guest 的 VSTIP 仍在 CSR 中：注入后同步
                                // （读-改-写只动 bit6，保留 STIP 等其余位）。
                                csr::write_hvip(csr::read_hvip() | HVIP_VSTIP_BIT);
                            }
                            if h == handle_a {
                                // A 的一次性注入行：保持 C1 原文案。此时序下
                                // A 的到期总发生在 B2 已死（deadline=MAX）时，
                                // 剩余 deadline 均为 MAX → 重编程即 ack(MAX)，
                                // 且 B2 不可运行 → 恢复 A——文案与实际行为一致
                                // （时间线保证见函数头注释）。
                                if !A_INJECT_PRINTED {
                                    A_INJECT_PRINTED = true;
                                    putstr("[hivebase] S-timer -> ack(MAX) -> hvip.VSTIP injected (hideleg bit6), guest resumed\n");
                                }
                            } else if !B2_INJECT_PRINTED {
                                B2_INJECT_PRINTED = true;
                                putstr("[hivebase] S-timer: guest B2 deadline expired -> VSTIP injected into B2 (per-guest saved_hvip), rotating\n");
                            }
                        }
                    }
                }
                reprogram_timer(handle_a, handle_b);
                if !other_runnable {
                    continue;
                }
                current = other;
            }
            trap::TRAP_ROT_SRST => {
                // SRST：记录关机请求，轮转到另一 guest 收集其证据；
                // 两 guest 均不可运行后再真正转发 M。
                shutdown_requested = true;
                if let Some(c) = lifecycle::ctx_mut(current) {
                    c.timer_deadline = u64::MAX;
                    c.state = context::GuestState::Done;
                }
                if !other_runnable {
                    break;
                }
                current = other;
            }
            _ => break, // 0（resume，sret 回 guest）不会返回；其余为防御
        }
    }

    // ---- 两 guest 均不可运行：收口 ----
    if shutdown_requested {
        putstr("[hivebase] F2 OK: dual-guest rotation (per-guest timer contexts + G-stage offset mapping) and shared package cache (R|X, same HPA 0x89000000) verified — guest kernel shutdown via SRST, guest B2 = Dead\n");
    } else {
        putstr("[hivebase] kernel guest terminated unexpectedly — shutting down\n");
    }
    let ret = sbi_rt::system_reset(sbi_rt::Shutdown, sbi_rt::NoReason);
    putstr("[hivebase] ERROR: SBI shutdown returned unexpectedly (error = ");
    putdec(ret.error as usize);
    putstr("), halting\n");
    halt();
}

/// 重编程 mtimecmp = min(两个 guest 的 deadline)（MAX = 未武装/已终止）。
/// sbi_rt::set_timer 内部先清 STIP 再写 mtimecmp（D30 防重入语义）。
unsafe fn reprogram_timer(handle_a: usize, handle_b: usize) {
    let da = lifecycle::ctx(handle_a)
        .map(|c| c.timer_deadline)
        .unwrap_or(u64::MAX);
    let db = lifecycle::ctx(handle_b)
        .map(|c| c.timer_deadline)
        .unwrap_or(u64::MAX);
    let next = if da <= db { da } else { db };
    sbi_rt::set_timer(next);
}

/// 当前 mtime（HS 模式读 time CSR；mcounteren.TM 由 rustsbi-qemu 置 !0）。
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

fn state_str(state: context::GuestState) -> &'static str {
    match state {
        context::GuestState::Running => "Running",
        context::GuestState::Dead => "Dead",
        context::GuestState::Done => "Done",
    }
}
