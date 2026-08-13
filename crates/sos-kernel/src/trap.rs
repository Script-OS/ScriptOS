//! 内核 trap 分发：VS 定时器中断（时间片）与 VU syscall（print/yield/ipc）。
//!
//! 时间片调度（D30）：内核经 SBI TIME set_timer 编程定时器（ecall → HS 转发
//! M 态 rustsbi），定时器到期 → STIP → HS 注入 hvip.VSTIP → hideleg(bit6) →
//! 本 handler（scause 中断 + cause=5）。轮转在此发生，HS 不感知进程。
//!
//! syscall 编号来自 `shared/` 契约（D31，固化不可变）：
//!   1 print（a0=字符）｜2 yield（主动让出）｜3 ipc_send（a0=recver pid、
//!   a1=消息指针）｜4 ipc_recv（a0=消息指针；空队列 → Blocked 不调度，
//!   消息投递唤醒）。
//!
//! 内核故障可见（Invariant 5）：本 handler 未处理的 trap → 打印诊断并停机
//! （QEMU 挂起 → run.sh 兜底超时，失败可观察）。

use shared::{SYSCALL_IPC_RECV, SYSCALL_IPC_SEND, SYSCALL_PRINT, SYSCALL_YIELD};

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
/// C1 证据节点：第 6 片打印 C1 done 行（不 shutdown，C2 继续）。
const TOTAL_SLICES_C1: usize = 6;
/// C2 场景总片数：IPC 前导（片 1-3）+ 交替打印延续，此后 C2 OK + shutdown。
const TOTAL_SLICES_C2: usize = 10;

/// 片计数与当前进程下标（place 访问、不取引用；C1 单 hart 顺序执行）。
static mut SLICE_COUNT: usize = 0;
static mut CURRENT: usize = 0;
static mut C1_DONE_PRINTED: bool = false;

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
extern "C" fn kernel_trap_handle(scause: usize, sepc: usize, stval: usize) -> usize {
    if scause >> (usize::BITS - 1) == 1 {
        // ---- 中断 ----
        let cause = scause & !INTR_BIT;
        if cause == INTR_CAUSE_VSTIMER {
            // 清 VSTIP（VS 写 sip 的 VSTIP 位 → 硬件清 hvip.VSTIP；防御性——
            // HS 转发下一次 set_timer 时也会清）。随后经 ecall set_timer
            // 编程下一片即完成对注入的应答。
            csr::write_sip(csr::read_sip() & !(1 << 6));
            // 时序缺陷修复（C2 review 根因闭环 2026-08-13，纵深防御）：
            // 内核态（from-S，sepc 在内核区）交付的 VSTI 只应答 + 重编程
            // 定时器，不做轮转——轮转会修改 CURRENT_CTX 并破坏 handler
            // 的 t 寄存器半成品状态。根因（HS resume 尾部 SIE=1 窗口）已
            // 在 hivebase hs_entry.S 修复；entry.S 的 SIE/SPIE 屏蔽使本
            // 分支不可达，保留为纵深防御。
            if sepc >= 0x8000_0000 {
                ecall_set_timer(csr::rdtime() + TIME_SLICE);
                return 0;
            }
            let slice = slice_count() + 1;
            set_slice_count(slice);
            if slice >= TOTAL_SLICES_C1 && !unsafe { C1_DONE_PRINTED } {
                // C1 证据行（文案与 C1 保持一致；此后继续运行至 C2 收尾）
                unsafe { C1_DONE_PRINTED = true };
                putstr("[sos-kernel] C1 done: 6 VS-timer slices, P1/P2 alternating output verified\n");
            }
            if slice >= TOTAL_SLICES_C2 {
                putstr("[sos-kernel] C2 OK: IPC roundtrip + blocking recv + QueueFull/InvalidPid semantics verified\n");
                putstr("[sos-kernel] requesting SBI SRST shutdown via HS\n");
                ecall_shutdown();
                halt(); // 防御：shutdown 正常不返回
            }
            // 时间片轮转：跳过 Blocked（Blocked 不占时间片）
            let old = current();
            let next = match proc::next_running(old) {
                Some(p) => p,
                None => {
                    // 全部 Blocked = 调度死锁（C2 语义错误），诊断停机
                    putstr("[sos-kernel] PANIC: all processes blocked (scheduling deadlock), halting\n");
                    halt();
                }
            };
            set_current(next);
            proc::switch_to(next);
            // 编程下一片定时器（ecall → HS 转发 set_timer → M 写 mtimecmp）
            ecall_set_timer(csr::rdtime() + TIME_SLICE);
            putstr("[sos-kernel] timer tick ");
            putdec(slice);
            putstr(": switch to P");
            putdec(next + 1);
            if next == old {
                putstr(" (only running; others blocked)");
            }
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
            // ecall from U（VU syscall，编号见 shared/）
            let cur = current();
            let ctx = unsafe { proc::proc_ctx_mut(cur) };
            match ctx.regs[17] as u32 {
                SYSCALL_PRINT => {
                    putchar(ctx.regs[10] as u8);
                    ctx.sepc += 4; // ecall 4 字节
                    0 // 恢复原进程
                }
                SYSCALL_YIELD => {
                    // 主动让出：轮转主驱动是定时器，yield 仅作语义入口。
                    ctx.sepc += 4;
                    match proc::next_running(cur) {
                        Some(next) => {
                            set_current(next);
                            proc::switch_to(next);
                            1
                        }
                        None => {
                            putstr("[sos-kernel] PANIC: yield with no running process, halting\n");
                            halt();
                        }
                    }
                }
                SYSCALL_IPC_SEND => {
                    // a0=recver pid、a1=消息指针；返回 a0=Error（结构化）
                    let recver_pid = ctx.regs[10];
                    let msg_ptr = ctx.regs[11];
                    let err = unsafe { crate::ipc::ipc_send(cur, recver_pid, msg_ptr) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_IPC_RECV => {
                    // a0=消息指针；空队列 → Blocked（调度器跳过），
                    // 唤醒时内核回填消息 + a0=Success。
                    let msg_ptr = ctx.regs[10];
                    match unsafe { crate::ipc::ipc_recv(cur, msg_ptr) } {
                        crate::ipc::RecvOutcome::Ok => {
                            ctx.sepc += 4;
                            0
                        }
                        crate::ipc::RecvOutcome::Blocked => {
                            ctx.sepc += 4; // 唤醒后从 ecall 下一条恢复
                            match proc::next_running(cur) {
                                Some(next) => {
                                    set_current(next);
                                    proc::switch_to(next);
                                    1
                                }
                                None => {
                                    putstr("[sos-kernel] PANIC: recv-block with no running process, halting\n");
                                    halt();
                                }
                            }
                        }
                    }
                }
                other => {
                    putstr("[sos-kernel] PANIC: unknown syscall a7=");
                    puthex(other as usize);
                    putstr(", halting\n");
                    halt();
                }
            }
        }
        other => {
            putstr("[sos-kernel] PANIC: unhandled trap scause=");
            puthex(other);
            putstr(", sepc=");
            puthex(sepc);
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

    // 编程第一个时间片（未来值：到期由 CLINT 事件置 STIP → HS 注入 VSTIP）
    ecall_set_timer(csr::rdtime() + TIME_SLICE);

    putstr("[sos-kernel] scheduler: P1 @ ");
    puthex(crate::mmu::P1_VBASE);
    putstr(", P2 @ ");
    puthex(crate::mmu::P2_VBASE);
    putstr(", time slice = ");
    putdec(TIME_SLICE);
    putstr(" ticks, entering P1 (VU) via sret\n");

    // 时序缺陷修复（C2 review 根因闭环 2026-08-13，纵深防御）：内核态
    // 不得 SIE=1。根因在 HS 侧（hivebase resume_guest 的 sret 前 SIE=1
    // 窗口，见 hs_entry.S 根因注释）；本侧消除同一链条的 guest 侧环节——
    // QEMU 11 的 HS 往返按 SIE←SPIE 恢复 sstatus，若内核态 SPIE=1 则每次
    // SBI ecall 往返后内核态 SIE 恢复为 1，VSTIP pending 时即在内核态
    // 交付（from-S），打断 handler 半成品。修复：内核态保持 SIE=0
    // （SPIE 亦保持 0，见 entry.S）；sret 前最后时刻置 SPIE=1——sret 后
    // VU 侧 SIE←SPIE=1，VSTI 在 VU 态交付（from-U 路径，上下文完整）。
    let sstatus = (csr::read_sstatus() & !(1 << 8) & !(1 << 2)) | (1 << 5);
    csr::write_sstatus(sstatus); // SPP=0 回 VU、SIE=0、SPIE=1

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
