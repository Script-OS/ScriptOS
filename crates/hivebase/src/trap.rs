//! HS trap 入口/出口与 trap 分类（Task B1 授权复杂度 + C1 定时器虚拟化扩展）。
//!
//! 委派语义（D28/D30）与平台事实：
//! - **medeleg/mideleg 是 M 级 CSR**：特权级规范 H 扩展章节明确「M-mode uses
//!   medeleg/mideleg to delegate some traps to HS-mode」，HS 无权读写（QEMU 11.0.3
//!   实测：HS 执行 `csrw medeleg`/`csrr medeleg` 均触发 illegal-instruction trap；
//!   架构师独立探针复核确认，见 docs/PLAN.md Task B「B1 平台事实」③）。
//!   本环境由 rustsbi-qemu（M 态）在交接前配置 medeleg，HS 侧自主配置 stvec。
//! - 委派覆盖（bit2 illegal-instruction / bit10 ecall-from-VS 等）由 VS→HS 探针
//!   行为实测验证（HS 无法读 medeleg，只能行为验证）：见 `hs_trap_handle` 的
//!   scause=2 分支 —— 探针失败（trap 落入 M 态 rustsbi）即 Reject Condition。
//! - 不得委派 ecall from HS(9)：HS 自身 SBI 调用（console 转发、shutdown、
//!   set_timer）直达 M 态 rustsbi。
//! - **C1（D30）VS 定时器虚拟化**：HS 使能 sstatus.SIE 接收 M 委派的 STIP；
//!   收到 S-timer 中断（cause=5）→ 清硬件 STIP（重编程 mtimecmp 到远未来）+
//!   置 hvip.VSTIP + 经 hideleg(bit6) 注入 VS 定时器中断；转发 SBI TIME
//!   set_timer 时清 hvip.VSTIP；hcounteren.TM=1 让 VS guest 可 rdtime。
//!   时间片调度在 sos-kernel（VS），HS 不感知进程。
//! - hedeleg 保持 0（默认）：不把 trap 继续委派到 VS（hideleg bit6 除外，D30）。
//! - B2 越界遏制：scause=20/21/23（guest-page fault）显式分类为「访问未映射
//!   GPA」→ 仅该 guest 被终止（Dead），其余 guest 继续（见 hs_trap_handle）。
//!
//! 上下文切换契约见 `hs_entry.S` 头部注释（host frame / sscratch 约定）。

use crate::console::{halt, putchar, putdec, puthex, putstr};
use crate::context::{GuestContext, GuestState, CURRENT_GUEST};
use crate::csr;
use crate::mmu::hgatp_value;

extern "C" {
    fn _hs_trap_entry();
    fn _enter_guest(ctx: *mut GuestContext);
}

/// B1 期望的 M→HS 委派位（由 M 态 rustsbi 配置；HS 无法读写 medeleg，
/// 本常量仅用于文档与探针行为对照，不写入任何 CSR）：
/// illegal-instruction(2)、ecall-from-VS(10)、guest-page fault(20/21/23)、
/// 诊断性 VS 级 page fault(12/13/15) 与 access fault(1/5/7)；
/// **bit9（ecall-from-HS）不得委派** —— HS 自身 SBI 调用必须直达 M 态 rustsbi。
const MEDELEG_EXPECTED: usize = (1 << 2) // illegal instruction
    | (1 << 10) // ecall from VS
    | (1 << 20) // instruction guest-page fault
    | (1 << 21) // load guest-page fault
    | (1 << 23) // store/AMO guest-page fault
    | (1 << 12) | (1 << 13) | (1 << 15) // VS 级 page fault（诊断）
    | (1 << 1) | (1 << 5) | (1 << 7); // access fault（诊断）

/// SBI legacy console_putchar（guest VS ecall → HS 转发 M 态 rustsbi）。
const ECALL_CONSOLE_PUTCHAR: usize = 1;

/// B1 私有约定：guest "yield-done"（HS 标记 Done）。
/// Task C 定义正式 syscall ABI 前保持局部；该值不会到达 M 态（bit10 已委派给 HS）。
const ECALL_YIELD_DONE: usize = 0x5941;

/// SBI v0.2+ EID：TIME（"TIME"）。
const SBI_EID_TIME: usize = 0x5449_4D45;
/// SBI v0.2+ EID：SRST（"SRST"）。
const SBI_EID_SRST: usize = 0x5352_5354;
/// SBI TIME FID 0 = set_timer。
const SBI_FID_SET_TIMER: usize = 0;
/// SBI SRST FID 0 = system reset（shutdown 用 reason=NoReason）。
const SBI_FID_SRST_RESET: usize = 0;

/// 中断 cause（scause 最高位 1 时低 63 位）：S-timer = 5。
const INTR_CAUSE_STIMER: usize = 5;

/// sip/hvip 的 VSTIP 位（bit6；hideleg bit6 委派 VS 级定时器中断）。
const HVIP_VSTIP: usize = 1 << 6;

/// 首次注入/转发只打印一次（避免每个时间片刷屏）。
static mut VSTIP_INJECT_PRINTED: bool = false;
static mut SET_TIMER_FWD_PRINTED: bool = false;

/// 委派配置（D30）：**hedeleg** bit8 = VU ecall 委派 VS（用户进程 syscall
/// 必须落入内核 trap 分发）；bit12/13/15 = VS 级 page fault 委派 VS
/// （内核启用 Sv39 后，进程页错误由内核页表逻辑处理，否则直达 HS 终止 guest）。
/// **bit2 = VU illegal-instruction 委派 VS（F1b 死亡转换前提，架构师裁决
/// 2026-08-14）**：无 bit2 时 VU 非法指令直达 HS 杀死整个 kernel guest；
/// B1 的 guest-A 探针（VS 态非法指令）随之改经「委派 VS → stvec=0 → GPA 0
/// 取指 G 阶段 fault → HS 遏制终止」，判定行「guest A = Dead」不回归
/// （实测）。
/// **hideleg** bit6 = VS 级定时器中断委派 VS。
/// 两个寄存器分工：hedeleg=异常、hideleg=中断（写反会导致 VU ecall 落 HS）。
/// VS ecall（bit10）不委派：内核自身的 SBI 调用经 HS 转发到 M。
const HEDELEG_C1: usize = (1 << 2) | (1 << 8) | (1 << 12) | (1 << 13) | (1 << 15);
const HIDELEG_C1: usize = 1 << 6; // VSTI -> VS

/// 安装 HS trap handler 并自主配置 trap 委派与中断路径（D28 + D30）。
///
/// medeleg 由 M 态 rustsbi 配置（HS 无权读写，见模块头注释）；本函数配置
/// stvec / hedeleg(bit8 VU ecall → VS) / hideleg(bit6 定时器中断 → VS) /
/// hvip 清零 / hcounteren.TM=1（VS guest 可 rdtime）/ sstatus.SIE=1
/// （HS 接收 M 委派的 STIP）。
pub fn configure_traps() {
    csr::write_stvec(_hs_trap_entry as usize);
    csr::write_hedeleg(HEDELEG_C1); // VU ecall → VS（内核 syscall 分发）
    csr::write_hideleg(HIDELEG_C1); // VS 定时器中断 → VS（时间片）
    csr::write_hvip(0); // 初始无注入
    csr::write_hcounteren(1 << 1); // TM=1：VS guest 可 rdtime（内核时间片用）
    // sstatus.SIE=1：HS 接收 S-timer 中断（全局使能）
    csr::write_sstatus(csr::read_sstatus() | 0x2);
    // sie.STIE=1（bit5=0x20）：S-timer 的**每因使能位**。架构师探针实测
    // （2026-08-13）：仅 SIE 而缺 STIE 时，set_timer(0) 后 sip.STIP=0x20
    // 置位但中断永不取走；加 STIE 后立即交付。csrsi 立即数仅 5 位放不下
    // bit5，用寄存器形式置位。
    unsafe {
        core::arch::asm!(
            "li {tmp}, 0x20",
            "csrs sie, {tmp}",
            tmp = out(reg) _,
            options(nomem, nostack, preserves_flags)
        );
    }
    putstr("[hivebase] trap delegation: stvec = ");
    puthex(csr::read_stvec());
    putstr(" (HS-configured); medeleg owned by M-mode (rustsbi), expected delegated bits = ");
    puthex(MEDELEG_EXPECTED);
    putstr(" — verified behaviorally by VS->HS probe\n");
    putstr("[hivebase] D30 timer path: hedeleg = ");
    puthex(HEDELEG_C1);
    putstr(" (bit2 VU-illegal-instruction + bit8 VU-ecall + bit12/13/15 VS-page-fault -> VS), hideleg = ");
    puthex(HIDELEG_C1);
    putstr(" (bit6 VSTI -> VS), hvip = 0, hcounteren.TM = 1, sstatus.SIE = 1 (HS receives STIP)\n");
}

/// 运行一个 guest 直到 trap 终止（Dead/Done）。返回后由调用方检查 ctx.state。
/// hgatp 在此处按 guest 切换（G 阶段真实生效）。
pub unsafe fn run_guest(ctx: &mut GuestContext) {
    csr::write_hgatp(hgatp_value(ctx.hgatp_root));
    // 与 hs_entry.S 同步：CURRENT_GUEST 由 _enter_guest 写入，这里冗余写入
    // 使该符号成为链接根（避免被 linker GC）。
    CURRENT_GUEST = ctx as *mut GuestContext as usize;
    _enter_guest(ctx);
    // 返回 = guest 已终止；不变量：终止的 guest 不再进入（由调用方循环保证）。
}

/// HS trap 分类（由 hs_entry.S 调用，C ABI：a0=ctx, a1=scause, a2=sepc, a3=stval, a4=htval）。
/// 返回 0 = 恢复 guest（sret 回 VS/VU）；非 0 = 终止 guest，返回 HS 运行循环。
#[no_mangle]
extern "C" fn hs_trap_handle(
    ctx: *mut GuestContext,
    scause: usize,
    sepc: usize,
    stval: usize,
    htval: usize,
) -> usize {
    let g = unsafe { &mut *ctx };

    // ---- 中断（scause 最高位 1）----
    if scause >> (usize::BITS - 1) == 1 {
        let cause = scause & !(1 << (usize::BITS - 1));
        if cause == INTR_CAUSE_STIMER {
            // D30：S-timer（M 已委派 STIP，mideleg bit5 由固件置 !0——架构师
            // 探针已证伪「固件未委派」）。**先应答防重入**：sbi_rt::set_timer
            // 到远未来（rustsbi 内部先 clear_stimer 再写 mtimecmp，MAX 即
            // 解除武装）→ 再置 hvip.VSTIP。经 hideleg(bit6) 注入 VS 定时器
            // 中断；guest（VS）若 vsie.VSTIE=1 会在下一条指令边界进其 vstvec。
            // 不得终止 guest：中断必须恢复（0 = resume）。
            sbi_rt::set_timer(u64::MAX);
            csr::write_hvip(csr::read_hvip() | HVIP_VSTIP);
            if !unsafe { VSTIP_INJECT_PRINTED } {
                unsafe { VSTIP_INJECT_PRINTED = true };
                putstr("[hivebase] S-timer -> ack(MAX) -> hvip.VSTIP injected (hideleg bit6), guest resumed\n");
            }
            return 0;
        }
        // 其他中断：C1 不路由（软件/外部中断虚拟化归 C2/D），终止 + 诊断。
        putstr("[hivebase] guest ");
        putstr(g.name_str());
        putstr(" interrupt: cause=");
        puthex(cause);
        putstr(" — not routed (C1 only routes S-timer), terminating guest (state = Dead)\n");
        g.state = GuestState::Dead;
        return 1;
    }

    match scause {
        2 => {
            // 非法指令：B1 崩溃隔离探针路径（VS→HS trap 必须落入本 handler，
            // 若落入 M 态 rustsbi 则探针失败 —— Reject Condition）。
            putstr("[hivebase] guest ");
            putstr(g.name_str());
            putstr(" trap: scause=2 (illegal instruction), sepc=");
            puthex(sepc);
            putstr(", stval=");
            puthex(stval);
            putstr(", htval=");
            puthex(htval);
            putstr("\n[hivebase] VS->HS trap path CONFIRMED (handled in HS, not M)\n");
            g.state = GuestState::Dead;
            1
        }
        20 | 21 | 23 => {
            // guest-page fault：B2 越界遏制路径（G 阶段翻译失败 = 访问未映射 GPA）。
            // 显式区分指令(20)/load(21)/store(23)，stval = guest VA（satp=Bare 时即 GPA），
            // htval = faulting GPA >> 2。
            putstr("[hivebase] guest ");
            putstr(g.name_str());
            putstr(" trap: scause=");
            putdec(scause);
            putstr(" (guest-page fault: ");
            putstr(match scause {
                20 => "instruction fetch",
                21 => "load",
                _ => "store/AMO",
            });
            putstr("), sepc=");
            puthex(sepc);
            putstr(", stval(GVA)=");
            puthex(stval);
            putstr(", htval(GPA>>2)=");
            puthex(htval);
            putstr(" (GPA ");
            puthex(htval << 2);
            putstr(")\n[hivebase] out-of-bounds GPA access contained: terminating guest ");
            putstr(g.name_str());
            putstr(" (state = Dead)\n");
            g.state = GuestState::Dead;
            1
        }
        10 => {
            // ecall from VS：SBI 转发表（console / yield-done 私有约定 / TIME / SRST）
            match g.regs[17] {
                ECALL_CONSOLE_PUTCHAR => {
                    putchar(g.regs[10] as u8);
                    g.sepc = sepc + 4; // ecall 4 字节，恢复点 = 下一条指令
                    0
                }
                ECALL_YIELD_DONE => {
                    putstr("[hivebase] guest ");
                    putstr(g.name_str());
                    putstr(" yield-done (B1 private ecall 0x5941): state = Done\n");
                    g.state = GuestState::Done;
                    1
                }
                SBI_EID_TIME => {
                    let fid = g.regs[16]; // a6
                    if fid == SBI_FID_SET_TIMER {
                        // D30：转发 set_timer 到 M（rustsbi 内部先 clear_stimer
                        // 再写 mtimecmp），并清 hvip.VSTIP
                        //（新定时器开始前撤销旧的注入）。
                        if !unsafe { SET_TIMER_FWD_PRINTED } {
                            unsafe { SET_TIMER_FWD_PRINTED = true };
                            putstr("[hivebase] SBI TIME set_timer forwarding (a0=");
                            puthex(g.regs[10]);
                            putstr(")\n");
                        }
                        sbi_rt::set_timer(g.regs[10] as u64);
                        csr::write_hvip(csr::read_hvip() & !HVIP_VSTIP);
                        if !unsafe { SET_TIMER_FWD_PRINTED } {
                            // 首次转发后打印 sip 观察
                            putstr("[hivebase] SBI TIME set_timer forwarded, hvip.VSTIP cleared, sip=");
                            puthex(csr::read_sip());
                            putstr("\n");
                        }
                        g.sepc = sepc + 4;
                        0
                    } else {
                        putstr("[hivebase] guest ");
                        putstr(g.name_str());
                        putstr(" unknown TIME fid: a6=");
                        puthex(fid);
                        putstr(" — terminating guest (state = Dead)\n");
                        g.state = GuestState::Dead;
                        1
                    }
                }
                SBI_EID_SRST => {
                    let fid = g.regs[16];
                    if fid == SBI_FID_SRST_RESET {
                        // D29 关机路径：guest 请求 SRST shutdown → 转发 M。
                        // 正常不返回；若返回则打印诊断并恢复 guest。
                        let ret =
                            sbi_rt::system_reset(sbi_rt::Shutdown, sbi_rt::NoReason);
                        putstr("[hivebase] SRST shutdown returned unexpectedly (error = ");
                        putdec(ret.error as usize);
                        putstr("), resuming guest\n");
                        g.sepc = sepc + 4;
                        0
                    } else {
                        putstr("[hivebase] guest ");
                        putstr(g.name_str());
                        putstr(" unknown SRST fid: a6=");
                        puthex(fid);
                        putstr(" — terminating guest (state = Dead)\n");
                        g.state = GuestState::Dead;
                        1
                    }
                }
                other => {
                    putstr("[hivebase] guest ");
                    putstr(g.name_str());
                    putstr(" unknown ecall: a7=");
                    puthex(other);
                    putstr(" — terminating guest (state = Dead)\n");
                    g.state = GuestState::Dead;
                    1
                }
            }
        }
        other => {
            putstr("[hivebase] guest ");
            putstr(g.name_str());
            putstr(" trap: scause=");
            puthex(other);
            putstr(", sepc=");
            puthex(sepc);
            putstr(", stval=");
            puthex(stval);
            putstr(", htval=");
            puthex(htval);
            putstr(" — terminating guest (state = Dead)\n");
            g.state = GuestState::Dead;
            1
        }
    }
}

/// 未初始化 sscratch 时落入 HS trap 入口（即 HS 自身异常，而非 guest trap）：
/// 打印诊断后停机（确定性失败信号：QEMU 挂起 → run.sh 兜底超时）。
/// 注意：guest trap 路径进入本函数前已恢复 host frame，HS 栈有效。
#[no_mangle]
extern "C" fn hs_unexpected_trap(scause: usize, sepc: usize) -> ! {
    putstr("[hivebase] unexpected HS trap (sscratch not set): scause=");
    puthex(scause);
    putstr(", sepc=");
    puthex(sepc);
    putstr(" — halting\n");
    halt();
}
