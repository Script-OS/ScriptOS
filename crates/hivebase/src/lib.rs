//! `hivebase` —— HiveBase-H（HS 底座，Task B1 + B2）。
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
//! 不实现：调度/时间片/中断路由/队列（Task C）、分配器碎片整理（Deferred）、
//! VS 级分页（B2/C）、正式 syscall ABI（Task C —— yield-done 用私有 ecall
//! 0x5941 表示，见 `trap.rs`）。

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
    GUEST_A_SIZE, GUEST_A_START, GUEST_B_SIZE, GUEST_B_START, HS_RESERVED_END, HS_RESERVED_START,
    KERNEL_GUEST_SIZE, KERNEL_GUEST_START, PAGE_TABLE_POOL_SIZE,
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
}

/// 区域分配器粒度示例请求（B2 场景：C/D 各 16MiB）。
const GUEST_16M: usize = 16 * 1024 * 1024;
/// 配额拒绝请求：超过分配器全部自由空间（范围 190MiB）。
const QUOTA_REQ: usize = 200 * 1024 * 1024;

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
/// 7. B2 OK 成功行 → SBI shutdown（QEMU 退出码 0）。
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

    // ---- 8. C1 内核 guest（sos-kernel，D29/D30）----
    // 内核镜像已由 QEMU -device loader 装入 0x85000000；hivebase 只建 G 阶段
    // 恒等映射并进入 VS。定时器虚拟化（set_timer 转发 + VSTIP 注入）见 trap.rs。
    let hk = lifecycle::create_kernel_fixture("kernel", KERNEL_GUEST_START, KERNEL_GUEST_SIZE)
        .expect("kernel guest must be created");
    run_by_handle(hk); // 内核运行至 SBI SRST shutdown（正常不返回）
    putstr("[hivebase] kernel guest terminated unexpectedly — shutting down\n");
    let ret = sbi_rt::system_reset(sbi_rt::Shutdown, sbi_rt::NoReason);
    putstr("[hivebase] ERROR: SBI shutdown returned unexpectedly (error = ");
    putdec(ret.error as usize);
    putstr("), halting\n");
    halt();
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
    trap::run_guest(ctx);
    // run_guest 返回 ⇒ guest 已终止；trap 分类诊断由 hs_trap_handle 打印。
}

fn state_str(state: context::GuestState) -> &'static str {
    match state {
        context::GuestState::Running => "Running",
        context::GuestState::Dead => "Dead",
        context::GuestState::Done => "Done",
    }
}
