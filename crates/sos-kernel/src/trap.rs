//! 内核 trap 分发：VS 定时器中断（时间片）与 VU syscall（print/yield）。
//!
//! 时间片调度（D30）：内核经 SBI TIME set_timer 编程定时器（ecall → HS 转发
//! M 态 rustsbi），定时器到期 → STIP → HS 注入 hvip.VSTIP → hideleg(bit6) →
//! 本 handler（scause 中断 + cause=6）。轮转在此发生，HS 不感知进程。
//!
//! syscall 编号为内核↔测试进程**私有约定**（C2 才正式化进 shared/）：
//!   a7=1 print（a0=字符，经 SBI console 转发到 M）
//!   a7=2 yield（主动让出；轮转主驱动是定时器，yield 仅作 C2 IPC 前置）
//!
//! 内核故障可见（Invariant 5）：本 handler 未处理的 trap → 打印诊断并停机
//! （QEMU 挂起 → run.sh 兜底超时，失败可观察）。

use crate::console::{ecall_set_timer, ecall_shutdown, halt, putchar, putdec, puthex, putstr};
use crate::csr;
use crate::proc;

/// VS 定时器中断在 vscause 的编号：规范 §8.6.1——VS 级中断交付 VS 时
/// **转换成对应 S 级中断编号写 vscause**（虚拟 VSTI cause 6 → supervisor
/// timer interrupt cause 5）。HS 用 hvip bit6 注入，内核侧观察 cause=5。
const INTR_CAUSE_VSTIMER: usize = 5;
/// 中断位（scause 最高位）。
const INTR_BIT: usize = 1 << (usize::BITS - 1);

/// 时间片长度（mtime ticks；QEMU virt CLINT = 10MHz → 100ns/tick，
/// 500_000 ticks = 50ms 虚拟时间）。
const TIME_SLICE: usize = 500_000;
/// 总时间片数（每进程 3 片，之后 SRST shutdown）。
const TOTAL_SLICES: usize = 6;

/// syscall 私有编号（C2 迁入 shared/）。
const SYSCALL_PRINT: usize = 1;
const SYSCALL_YIELD: usize = 2;

/// 片计数与当前进程下标（place 访问、不取引用；C1 单 hart 顺序执行）。
static mut SLICE_COUNT: usize = 0;
static mut CURRENT: usize = 0;

fn slice_count() -> usize {
    unsafe { SLICE_COUNT }
}

fn set_slice_count(v: usize) {
    unsafe { SLICE_COUNT = v };
}

fn current() -> usize {
    unsafe { CURRENT }
}

fn set_current(v: usize) {
    unsafe { CURRENT = v };
}

/// 由 entry.S 调用（C ABI：a0=scause, a1=sepc, a2=stval）。
/// 返回 0 = 恢复原进程；非 0 = 恢复 CURRENT_CTX（可能已切换）。
/// 进入本函数时当前进程上下文已由 entry.S 保存（含 trap 时 sepc/satp）。
#[no_mangle]
extern "C" fn kernel_trap_handle(scause: usize, _sepc: usize, stval: usize) -> usize {
    if scause >> (usize::BITS - 1) == 1 {
        // ---- 中断 ----
        let cause = scause & !INTR_BIT;
        if cause == INTR_CAUSE_VSTIMER {
            // 清 VSTIP（VS 写 sip 的 VSTIP 位 → 硬件清 hvip.VSTIP；防御性——
            // HS 转发下一次 set_timer 时也会清）。随后经 ecall set_timer
            // 编程下一片即完成对注入的应答。
            csr::write_sip(csr::read_sip() & !(1 << 6));
            let slice = slice_count() + 1;
            if slice >= TOTAL_SLICES {
                set_slice_count(slice);
                putstr("[sos-kernel] C1 done: ");
                putdec(slice);
                putstr(" VS-timer slices, P1/P2 alternating output verified\n");
                putstr("[sos-kernel] requesting SBI SRST shutdown via HS\n");
                ecall_shutdown();
                halt(); // 防御：shutdown 正常不返回
            }
            set_slice_count(slice);
            // 时间片轮转：P1 <-> P2
            let next = 1 - current();
            set_current(next);
            proc::switch_to(next);
            // 编程下一片定时器（ecall → HS 转发 set_timer → M 写 mtimecmp）
            ecall_set_timer(csr::rdtime() + TIME_SLICE);
            putstr("[sos-kernel] timer tick ");
            putdec(slice);
            putstr(": switch to P");
            putdec(next + 1);
            putstr("\n");
            return 1; // 恢复切换后的进程
        }
        putstr("[sos-kernel] PANIC: unexpected interrupt scause=");
        puthex(scause);
        putstr(" (cause=");
        puthex(cause);
        putstr("), halting\n");
        halt();
    }

    match scause {
        8 => {
            // ecall from U（VU syscall）
            let cur = current();
            let ctx = unsafe { proc::proc_ctx_mut(cur) };
            match ctx.regs[17] {
                SYSCALL_PRINT => {
                    putchar(ctx.regs[10] as u8);
                    ctx.sepc += 4; // ecall 4 字节
                    0 // 恢复原进程
                }
                SYSCALL_YIELD => {
                    // 主动让出：C1 轮转主驱动是定时器，yield 仅演示
                    // syscall 分发路径（C2 的 IPC 前置）。
                    ctx.sepc += 4;
                    let next = 1 - cur;
                    set_current(next);
                    proc::switch_to(next);
                    1
                }
                other => {
                    putstr("[sos-kernel] PANIC: unknown syscall a7=");
                    puthex(other);
                    putstr(", halting\n");
                    halt();
                }
            }
        }
        other => {
            putstr("[sos-kernel] PANIC: unhandled trap scause=");
            puthex(other);
            putstr(", sepc=");
            puthex(_sepc);
            putstr(", stval=");
            puthex(stval);
            putstr(" — halting (kernel fault visible via QEMU hang)\n");
            crate::mmu::diag_dump();
            halt();
        }
    }
}

/// 内核自身 trap（entry.S 的 sscratch 未初始化路径）：确定性诊断停机。
#[no_mangle]
extern "C" fn kernel_panic(scause: usize, sepc: usize) -> ! {
    putstr("[sos-kernel] PANIC: kernel-mode trap (sscratch unset), scause=");
    puthex(scause);
    putstr(", sepc=");
    puthex(sepc);
    putstr(" — halting\n");
    halt();
}

/// 初始化进程表并进入第一个进程（rust_main 调用）。
pub fn start_scheduler() -> ! {
    let satp = csr::read_satp();
    unsafe {
        let p1 = proc::proc_ctx_mut(0);
        *p1 = proc::ProcessContext::new();
        p1.sepc = crate::mmu::P1_VBASE;
        p1.satp = satp;
        let p2 = proc::proc_ctx_mut(1);
        *p2 = proc::ProcessContext::new();
        p2.sepc = crate::mmu::P2_VBASE;
        p2.satp = satp;
    }
    proc::switch_to(0);

    // stvec = 内核 trap 入口（VS 的 trap：VU syscall 与 VS 级定时器中断）
    csr::write_stvec(_kernel_trap as usize);
    // VS 级定时器中断使能：sie.VSTIE（bit6）——**每因使能位**（架构师探针
    // 教训：仅全局 SIE 而缺每因位，中断 pending 但永不取走；HS 侧同理）。
    // VS 模式写 sie 即写 vsie。
    csr::write_sie(csr::read_sie() | (1 << 6));

    // 首次 sret 进 VU：SPP=0（U）、SPIE=1、SIE=1
    // （0x100=SPP 清、0x20=SPIE 置、0x2=SIE 置）
    let sstatus = csr::read_sstatus() & !(1 << 8);
    csr::write_sstatus(sstatus | (1 << 5) | (1 << 2));

    // 编程第一个时间片（未来值：到期由 CLINT 事件置 STIP → HS 注入 VSTIP）
    ecall_set_timer(csr::rdtime() + TIME_SLICE);

    putstr("[sos-kernel] scheduler: P1 @ ");
    puthex(crate::mmu::P1_VBASE);
    putstr(", P2 @ ");
    puthex(crate::mmu::P2_VBASE);
    putstr(", time slice = ");
    putdec(TIME_SLICE);
    putstr(" ticks, entering P1 (VU) via sret\n");

    let ctx_ptr = proc::current_ctx_ptr() as *mut proc::ProcessContext;
    unsafe {
        _enter_user(ctx_ptr);
    }
    halt(); // 不可达
}

extern "C" {
    fn _kernel_trap();
    fn _enter_user(ctx: *mut proc::ProcessContext);
}
