//! HS trap 入口/出口与 trap 分类（Task B1 授权复杂度）。
//!
//! 委派语义（D28）与平台事实：
//! - **medeleg/mideleg 是 M 级 CSR**：特权级规范 H 扩展章节明确「M-mode uses
//!   medeleg/mideleg to delegate some traps to HS-mode」，HS 无权读写（QEMU 11.0.3
//!   实测：HS 执行 `csrw medeleg`/`csrr medeleg` 均触发 illegal-instruction trap；
//!   架构师独立探针复核确认，见 docs/PLAN.md Task B「B1 平台事实」③）。
//!   本环境由 rustsbi-qemu（M 态）在交接前配置 medeleg，HS 侧自主配置 stvec。
//! - 委派覆盖（bit2 illegal-instruction / bit10 ecall-from-VS 等）由 VS→HS 探针
//!   行为实测验证（HS 无法读 medeleg，只能行为验证）：见 `hs_trap_handle` 的
//!   scause=2 分支 —— 探针失败（trap 落入 M 态 rustsbi）即 Reject Condition。
//! - 不得委派 ecall from HS(9)：HS 自身 SBI 调用（console 转发、shutdown）直达
//!   M 态 rustsbi；本任务不写 mideleg，无中断路由（时间片/定时器归 Task C）。
//! - hedeleg 保持 0（默认）：不把 trap 继续委派到 VS。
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

/// 安装 HS trap handler（HS 侧自主配置面 = stvec）。
///
/// medeleg 由 M 态 rustsbi 配置（HS 无权读写，见模块头注释）；本函数只配置
/// stvec 并打印期望的委派位集合，实际委派由 VS→HS 探针行为验证。
pub fn configure_traps() {
    csr::write_stvec(_hs_trap_entry as usize);
    putstr("[hivebase] trap delegation: stvec = ");
    puthex(csr::read_stvec());
    putstr(" (HS-configured); medeleg owned by M-mode (rustsbi), expected delegated bits = ");
    puthex(MEDELEG_EXPECTED);
    putstr(" — verified behaviorally by VS->HS probe\n");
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
/// 返回 0 = 恢复 guest（sret 回 VS）；非 0 = 终止 guest，返回 HS 运行循环。
#[no_mangle]
extern "C" fn hs_trap_handle(
    ctx: *mut GuestContext,
    scause: usize,
    sepc: usize,
    stval: usize,
    htval: usize,
) -> usize {
    let g = unsafe { &mut *ctx };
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
            // ecall from VS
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
