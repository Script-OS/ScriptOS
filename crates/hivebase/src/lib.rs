//! `hivebase` —— HiveBase-H（HS 底座，Task B1）。
//!
//! 范围（`docs/PLAN.md` §3 Task B1；`docs/ARCHITECTURE.md` D28）：
//! - HS trap 入口/出口与 VS→HS trap 路径实测（stvec 由 HS 自主配置；
//!   medeleg 为 M 级 CSR、由 rustsbi 配置，见 `trap.rs` 头注释）；
//! - guest 上下文（x0-x31、sstatus/sepc/satp、hgatp 根、区域、状态）；
//! - hgatp Sv39x4 恒等映射（GPA=HPA，G 阶段真实生效），guest satp = Bare；
//! - guest 创建/销毁（B1 销毁语义 = 状态 Dead 且不再进入；区域回收归 B2 分配器）；
//! - 顺序运行循环（每个 guest 运行至 trap 或终止；时间片归 Task C）；
//! - SBI console 虚拟化（VS ecall → HS 转发 M 态 rustsbi）；
//! - 崩溃隔离（guest A 非法指令仅 A 被终止，B 继续运行）。
//!
//! 不实现：调度/时间片/中断路由/队列（Task C）、HPA 分配器与配额拒绝（B2）、
//! VS 级分页（B2/C）、正式 syscall ABI（Task C —— 本任务的 yield-done 用私有
//! ecall 0x5941 表示，见 `trap.rs`）。

#![no_std]

mod console;
mod context;
mod csr;
mod mmu;
mod trap;

use console::{halt, putdec, puthex, putstr};
use context::{
    GuestContext, GuestState, GUEST_A_MID, GUEST_A_ROOT, GUEST_A_SIZE, GUEST_A_START,
    GUEST_B_MID, GUEST_B_ROOT, GUEST_B_SIZE, GUEST_B_START, HS_RESERVED_END, HS_RESERVED_START,
    PAGE_TABLE_POOL_SIZE,
};
use mmu::{build_identity_map, hgatp_value};

// guest 代码（global_asm 嵌入独立 section，HS 启动时 memcpy 到 guest 区域）。
// 全部 pc-relative、无绝对重定位、不用栈，见 `guest_a.S` / `guest_b.S` 头部注释。
extern "C" {
    static guest_a_start: u8;
    static guest_a_end: u8;
    static guest_b_start: u8;
    static guest_b_end: u8;
}

/// boot（Task A）在确认进入 HS 后调用本函数交接；本函数完成 B1 全流程后
/// 经 SBI shutdown 干净退出，不返回。
pub fn start() -> ! {
    putstr("\n[hivebase] HiveBase-H init (Task B1): configuring HS trap delegation\n");
    trap::configure_traps();
    putstr("[hivebase] memory layout: HS reserved ");
    puthex(HS_RESERVED_START);
    putstr("..");
    puthex(HS_RESERVED_END);
    putstr(", page-table pool +");
    putdec(PAGE_TABLE_POOL_SIZE >> 10);
    putstr(" KiB (HS-private, not mapped into guests)\n");

    let mut guests: [GuestContext; 2] = [GuestContext::new(); 2];
    unsafe {
        init_guest(
            &mut guests[0],
            GUEST_A_START,
            GUEST_A_SIZE,
            GUEST_A_ROOT,
            GUEST_A_MID,
            &raw const guest_a_start,
            &raw const guest_a_end,
        );
        putstr("[hivebase] guest 0 (A) created: region ");
        puthex(GUEST_A_START);
        putstr("..");
        puthex(GUEST_A_START + GUEST_A_SIZE);
        putstr(" (");
        putdec(GUEST_A_SIZE >> 20);
        putstr(" MiB), hgatp root ");
        puthex(GUEST_A_ROOT);
        putstr(", guest satp = Bare\n");

        init_guest(
            &mut guests[1],
            GUEST_B_START,
            GUEST_B_SIZE,
            GUEST_B_ROOT,
            GUEST_B_MID,
            &raw const guest_b_start,
            &raw const guest_b_end,
        );
        putstr("[hivebase] guest 1 (B) created: region ");
        puthex(GUEST_B_START);
        putstr("..");
        puthex(GUEST_B_START + GUEST_B_SIZE);
        putstr(" (");
        putdec(GUEST_B_SIZE >> 20);
        putstr(" MiB), hgatp root ");
        puthex(GUEST_B_ROOT);
        putstr(", guest satp = Bare\n");
    }

    putstr("[hivebase] run loop: sequential, no time slices (guest 0 first = VS->HS probe)\n");
    for (i, g) in guests.iter_mut().enumerate() {
        if g.state != GuestState::Running {
            // 已终止（Dead/Done）的 guest 不再进入：B1 崩溃隔离语义。
            continue;
        }
        putstr("[hivebase] entering guest ");
        putdec(i);
        putstr(": hgatp = ");
        puthex(hgatp_value(g.hgatp_root));
        putstr("\n");
        unsafe { trap::run_guest(g) };
        // run_guest 返回 ⇒ guest 已终止；trap 分类诊断由 hs_trap_handle 打印。
    }

    putstr("[hivebase] summary: guest A = ");
    putstr(state_str(guests[0].state));
    putstr(", guest B = ");
    putstr(state_str(guests[1].state));
    putstr("\n[hivebase] shutting down via SBI system_reset(Shutdown)\n");
    let ret = sbi_rt::system_reset(sbi_rt::Shutdown, sbi_rt::NoReason);
    putstr("[hivebase] ERROR: SBI shutdown returned unexpectedly (error = ");
    putdec(ret.error as usize);
    putstr("), halting\n");
    halt();
}

fn state_str(state: GuestState) -> &'static str {
    match state {
        GuestState::Running => "Running",
        GuestState::Dead => "Dead",
        GuestState::Done => "Done",
    }
}

/// 创建 guest：清空并构建 G 阶段恒等映射，把嵌入的 PIC guest 代码复制进区域，
/// 初始上下文 sepc = 区域起点、satp = Bare、状态 Running。
unsafe fn init_guest(
    ctx: &mut GuestContext,
    region_start: usize,
    region_size: usize,
    root: usize,
    mid: usize,
    code_start: *const u8,
    code_end: *const u8,
) {
    build_identity_map(root, mid, region_start, region_size);
    let code_len = code_end as usize - code_start as usize;
    let dst = region_start as *mut u8;
    for i in 0..code_len {
        *dst.add(i) = *code_start.add(i);
    }
    *ctx = GuestContext::new();
    ctx.sepc = region_start;
    ctx.vsatp = 0; // Bare：B1 不给 guest 开 VS 级页表
    ctx.hgatp_root = root;
    ctx.region_start = region_start;
    ctx.region_size = region_size;
}
