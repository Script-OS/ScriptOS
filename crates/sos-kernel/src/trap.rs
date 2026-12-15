//! 微内核 Trap 分发：VS 定时器抢占轮转、最小机制系统调用（4KiB W^X 分页 + 防 ABA 能力句柄 IPC + ADR-T10 线程/Futex）与用户态异常隔离。

use core::sync::atomic::{AtomicU64, Ordering};

use shared::{
    DeathCause, Error, FUTEX_OP_REQUEUE, FUTEX_OP_WAIT, FUTEX_OP_WAKE, FUTEX_WAIT_MISMATCH,
    IRQ_OP_ACK, IRQ_OP_BIND, IRQ_OP_WAIT, PIPE_OP_CLOSE, PIPE_OP_CREATE, PIPE_OP_READ,
    PIPE_OP_WRITE, SYSCALL_FAULT_REPLY, SYSCALL_FUTEX, SYSCALL_GETCHAR, SYSCALL_HANDLE_DROP,
    SYSCALL_HANDLE_GRANT, SYSCALL_HANDLE_MINT, SYSCALL_HANDLE_SEND, SYSCALL_IPC_RECV,
    SYSCALL_IPC_SEND, SYSCALL_IRQ, SYSCALL_KLOG, SYSCALL_MAP_BLOCK, SYSCALL_MAP_PAGE, SYSCALL_PIPE,
    SYSCALL_PRINT, SYSCALL_PROCESS_ABORT, SYSCALL_PROCESS_CREATE, SYSCALL_PROCESS_EXIT,
    SYSCALL_PROCESS_START, SYSCALL_PROC_ATTENTION, SYSCALL_PROC_METRICS, SYSCALL_THREAD,
    SYSCALL_TIME, SYSCALL_UNMAP_BLOCK, SYSCALL_UNMAP_PAGE, SYSCALL_WATCH, SYSCALL_WORKSPACE,
    SYSCALL_YIELD, THREAD_OP_CTL, THREAD_OP_EXIT, THREAD_OP_IPC_TRY_RECV, THREAD_OP_JOIN,
    THREAD_OP_SELF, THREAD_OP_SPAWN, USER_STACK_ELASTIC_MIN_VA, USER_STACK_TOP_VA, WEIGHT_PROC_FG,
};

use crate::console::{
    ecall_set_timer, ecall_shutdown, halt, klog_bytes, log_both_dec, log_both_hex, log_both_str,
    putchar,
};
use crate::csr;
use crate::proc;

const INTR_CAUSE_VSTIMER: usize = 5;
const INTR_CAUSE_VSEXT: usize = 9;
const INTR_BIT: usize = 1 << (usize::BITS - 1);
const SIP_STIP: usize = 1 << 5;
const SIP_SEIP: usize = 1 << 9;
/// 50ms 时间片（QEMU virt CLINT 10MHz）。
pub const TIME_SLICE: usize = 500_000;
/// 显式空闲让出（`SYSCALL_YIELD(a0 > 0)`）的最小/最大 VS `wfi` 休眠窗口（1ms..5s @ 10MHz；PLIC UART0 IRQ 10 与切屏 IPI < 1ms 提前唤醒）。
const IDLE_MIN_TICKS: u64 = 10_000;
const IDLE_MAX_TICKS: u64 = 50_000_000;

static NEXT_SLICE_DEADLINE: AtomicU64 = AtomicU64::new(0);
static PENDING_WAKE_HINT: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

pub fn arm_next_slice() {
    let deadline = (csr::rdtime() as u64).wrapping_add(TIME_SLICE as u64);
    NEXT_SLICE_DEADLINE.store(deadline, Ordering::Relaxed);
    ecall_set_timer(deadline as usize);
}

fn dispatch_vsext_irqs() -> bool {
    let (err, mask) = crate::console::ecall_workspace(shared::WS_OP_IRQ_CONSUME as usize, 0, 0);
    if err == Error::Success as usize && mask != 0 {
        proc::on_external_irq_mask(mask as u64)
    } else {
        false
    }
}

fn idle_wfi(target_wake: u64) -> bool {
    let now = csr::rdtime() as u64;
    if target_wake <= now {
        return false;
    }
    let sip_before = csr::read_sip();
    if (sip_before & SIP_SEIP) != 0 {
        let _ = dispatch_vsext_irqs();
        arm_next_slice();
        return false;
    }
    if PENDING_WAKE_HINT.swap(false, Ordering::Relaxed) || (sip_before & SIP_STIP) != 0 {
        if (csr::read_sip() & SIP_SEIP) != 0 {
            let _ = dispatch_vsext_irqs();
        }
        arm_next_slice();
        return true;
    }
    let prev = NEXT_SLICE_DEADLINE.load(Ordering::Relaxed);
    if prev != target_wake {
        NEXT_SLICE_DEADLINE.store(target_wake, Ordering::Relaxed);
        ecall_set_timer(target_wake as usize);
    }
    // VS 态 `wfi`（vsstatus.SIE == 0, vsie.STIE|SEIE == 1, hstatus.VTW == 0）：
    // QEMU 将 vCPU 挂起至 HS stimecmp == target_wake、UART0 注入 HVIP_VSTIP 或外设注入 HVIP_VSEIP 后于 wfi+4 继续执行。
    unsafe {
        core::arch::asm!("wfi", options(nomem, nostack));
    }
    let after = csr::rdtime() as u64;
    let sip_after = csr::read_sip();
    if (sip_after & SIP_SEIP) != 0 {
        let _ = dispatch_vsext_irqs();
        arm_next_slice();
    }
    let stip = (sip_after & SIP_STIP) != 0;
    if stip || after >= NEXT_SLICE_DEADLINE.load(Ordering::Relaxed) {
        arm_next_slice();
    }
    stip && after < target_wake
}

fn check_foreground_interrupt() -> bool {
    let Some(watcher) = proc::watched_child_watcher() else {
        return false;
    };
    if !crate::console::ws_take_intr() {
        return false;
    }
    crate::ipc::deliver_interrupt(watcher)
}

#[no_mangle]
extern "C" fn kernel_trap_handle(scause: usize, sepc: usize, stval: usize) -> usize {
    if scause >> (usize::BITS - 1) == 1 {
        let cause = scause & !INTR_BIT;
        if cause == INTR_CAUSE_VSTIMER {
            PENDING_WAKE_HINT.store(true, Ordering::Relaxed);
            if (csr::read_sip() & SIP_SEIP) != 0 {
                let _ = dispatch_vsext_irqs();
            }
            let _ = check_foreground_interrupt();
            let cur_tid = proc::current_tid();
            let now = csr::rdtime() as u64;
            proc::charge_running_tid(cur_tid, now, false);
            proc::make_ready_tid(cur_tid);
            let next_tid = proc::pick_next_ready(cur_tid, now);
            proc::switch_to_tid(next_tid);
            arm_next_slice();
            return 1;
        }
        if cause == INTR_CAUSE_VSEXT {
            let woke = dispatch_vsext_irqs();
            if woke {
                PENDING_WAKE_HINT.store(true, Ordering::Relaxed);
                let cur_tid = proc::current_tid();
                let now = csr::rdtime() as u64;
                proc::charge_running_tid(cur_tid, now, false);
                proc::make_ready_tid(cur_tid);
                let next_tid = proc::pick_next_ready(cur_tid, now);
                proc::switch_to_tid(next_tid);
                return 1;
            }
            return 0;
        }
        log_both_str("[sos-kernel] PANIC: unexpected interrupt scause=");
        log_both_hex(scause);
        log_both_str("\n");
        halt();
    }

    let cur_tid = proc::current_tid();
    let cur_pid = proc::current_pid();
    match scause {
        8 => {
            proc::record_syscall(cur_pid);
            let (a7, a0, a1, a2, a3, a4, a5) = {
                let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                (
                    ctx.regs[17] as u32,
                    ctx.regs[10],
                    ctx.regs[11],
                    ctx.regs[12],
                    ctx.regs[13],
                    ctx.regs[14],
                    ctx.regs[15],
                )
            };
            match a7 {
                SYSCALL_PRINT => {
                    putchar(a0 as u8);
                    unsafe { proc::thread_frame_mut(cur_tid).sepc += 4 };
                    0
                }
                SYSCALL_YIELD => {
                    unsafe { proc::thread_frame_mut(cur_tid).sepc += 4 };
                    let now = csr::rdtime() as u64;
                    proc::charge_running_tid(cur_tid, now, a0 == 0);
                    proc::make_ready_tid(cur_tid);
                    if a0 > 0 {
                        let clamped = (a0 as u64).clamp(IDLE_MIN_TICKS, IDLE_MAX_TICKS);
                        let wake = now.saturating_add(clamped);
                        if cur_tid != proc::IDLE_TID {
                            proc::set_sleep_until_tid(cur_tid, wake);
                        }
                        let mut next_tid = proc::pick_next_ready(cur_tid, now);
                        if next_tid == proc::IDLE_TID {
                            let target_wake = proc::earliest_sleep_deadline(now)
                                .map_or(wake, |earliest| earliest.min(wake));
                            let early_wake = idle_wfi(target_wake);
                            if early_wake {
                                proc::wake_all_sleepers();
                            }
                            let _ = check_foreground_interrupt();
                            let after = csr::rdtime() as u64;
                            next_tid = proc::pick_next_ready(cur_tid, after);
                        }
                        proc::switch_to_tid(next_tid);
                        1
                    } else {
                        let next_tid = proc::pick_next_ready(cur_tid, now);
                        proc::switch_to_tid(next_tid);
                        1
                    }
                }
                SYSCALL_IPC_SEND => {
                    let err = unsafe { crate::ipc::ipc_send(cur_tid, cur_pid, a0, a1) };
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_IPC_RECV => match unsafe { crate::ipc::ipc_recv(cur_tid, cur_pid, a0) } {
                    Ok(crate::ipc::RecvOutcome::Ok) => {
                        unsafe { proc::thread_frame_mut(cur_tid).sepc += 4 };
                        0
                    }
                    Ok(crate::ipc::RecvOutcome::Blocked) => {
                        unsafe { proc::thread_frame_mut(cur_tid).sepc += 4 };
                        let now = csr::rdtime() as u64;
                        proc::charge_running_tid(cur_tid, now, false);
                        let next_tid = proc::pick_next_ready(cur_tid, now);
                        proc::switch_to_tid(next_tid);
                        1
                    }
                    Err(e) => {
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = e as usize;
                        ctx.sepc += 4;
                        0
                    }
                },
                SYSCALL_PROCESS_CREATE => {
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    if !proc::has_kernel_cap(cur_pid, proc::KCAP_PROC) {
                        ctx.regs[10] = Error::CapDenied as usize;
                        ctx.regs[11] = 0;
                    } else if a0 == 0 && a1 != 0 {
                        // 空地址空间 4KiB 进程受控根能力转授：仅允许同时持 KCAP_PROC|KCAP_MINT_GRANT 的 PM 转授 KCAP_MINT_GRANT（供 ipc-reg 拉起与崩溃恢复）。
                        if !proc::has_kernel_cap(cur_pid, proc::KCAP_MINT_GRANT) {
                            ctx.regs[10] = Error::CapDenied as usize;
                            ctx.regs[11] = 0;
                        } else if a1 != (proc::KCAP_MINT_GRANT as usize) {
                            ctx.regs[10] = Error::InvalidArg as usize;
                            ctx.regs[11] = 0;
                        } else {
                            match proc::create_process_with_caps(0, 0, a2, proc::KCAP_MINT_GRANT) {
                                Ok(pid) => {
                                    ctx.regs[10] = Error::Success as usize;
                                    ctx.regs[11] = pid;
                                }
                                Err(e) => {
                                    ctx.regs[10] = e as usize;
                                    ctx.regs[11] = 0;
                                }
                            }
                        }
                    } else {
                        match proc::create_process(a0, a1, a2) {
                            Ok(pid) => {
                                ctx.regs[10] = Error::Success as usize;
                                ctx.regs[11] = pid;
                            }
                            Err(e) => {
                                ctx.regs[10] = e as usize;
                                ctx.regs[11] = 0;
                            }
                        }
                    }
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_MAP_BLOCK => {
                    let err = if proc::has_kernel_cap(cur_pid, proc::KCAP_MAP) {
                        let allow_dev = proc::has_kernel_cap(cur_pid, proc::KCAP_DEV_MAP);
                        crate::mmu::map_block(a0, a1, a2, a3, allow_dev)
                    } else {
                        Error::CapDenied
                    };
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_UNMAP_BLOCK => {
                    let err = if proc::has_kernel_cap(cur_pid, proc::KCAP_MAP) || a0 == cur_pid {
                        crate::mmu::unmap_block(a0, a1)
                    } else {
                        Error::CapDenied
                    };
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_MAP_PAGE => {
                    let err = if proc::has_kernel_cap(cur_pid, proc::KCAP_MAP) {
                        let allow_dev = proc::has_kernel_cap(cur_pid, proc::KCAP_DEV_MAP);
                        crate::mmu::map_page(a0, a1, a2, a3, allow_dev)
                    } else {
                        Error::CapDenied
                    };
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_UNMAP_PAGE => {
                    let err = if proc::has_kernel_cap(cur_pid, proc::KCAP_MAP) || a0 == cur_pid {
                        crate::mmu::unmap_page(a0, a1)
                    } else {
                        Error::CapDenied
                    };
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_PROCESS_START => {
                    let err = if proc::has_kernel_cap(cur_pid, proc::KCAP_PROC) {
                        proc::start_process(a0, a1, a2)
                    } else {
                        Error::CapDenied
                    };
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_PROCESS_ABORT => {
                    let err = if proc::has_kernel_cap(cur_pid, proc::KCAP_PROC) {
                        proc::abort_process(a0)
                    } else {
                        Error::CapDenied
                    };
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_HANDLE_MINT => {
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    if (a1 & shared::HANDLE_RIGHT_GRANT) != 0
                        && !proc::has_kernel_cap(cur_pid, proc::KCAP_MINT_GRANT)
                    {
                        ctx.regs[10] = Error::CapDenied as usize;
                        ctx.regs[11] = 0;
                    } else {
                        match proc::handle_mint(cur_pid, a0, a1) {
                            Ok(slot) => {
                                ctx.regs[10] = Error::Success as usize;
                                ctx.regs[11] = slot;
                            }
                            Err(e) => {
                                ctx.regs[10] = e as usize;
                                ctx.regs[11] = 0;
                            }
                        }
                    }
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_HANDLE_SEND => {
                    let err = unsafe { crate::ipc::ipc_handle_send(cur_tid, cur_pid, a0, a1) };
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_HANDLE_GRANT => {
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    match proc::handle_grant(cur_pid, a0, a1, a2) {
                        Ok(slot) => {
                            ctx.regs[10] = Error::Success as usize;
                            ctx.regs[11] = slot;
                        }
                        Err(e) => {
                            ctx.regs[10] = e as usize;
                            ctx.regs[11] = 0;
                        }
                    }
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_HANDLE_DROP => {
                    let err = proc::handle_drop(cur_pid, a0);
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_PROCESS_EXIT => {
                    death_convert(cur_pid, DeathCause::Exit, a0 as u32);
                    death_switch(cur_tid)
                }
                SYSCALL_WATCH => {
                    let err = if proc::has_kernel_cap(cur_pid, proc::KCAP_PROC) {
                        proc::watch(a0, a1, cur_pid)
                    } else {
                        Error::CapDenied
                    };
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_TIME => {
                    let t = csr::rdtime();
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    ctx.regs[10] = t & 0xFFFF_FFFF;
                    ctx.regs[11] = t >> 32;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_GETCHAR => {
                    if cur_pid >= shared::FIRST_NON_SERVICE_PID + 1
                        && proc::base_weight(cur_pid) >= WEIGHT_PROC_FG
                        && check_foreground_interrupt()
                    {
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = Error::NoData as usize;
                        ctx.sepc += 4;
                        let now = csr::rdtime() as u64;
                        proc::charge_running_tid(cur_tid, now, false);
                        proc::make_ready_tid(cur_tid);
                        let next_tid = proc::pick_next_ready(cur_tid, now);
                        proc::switch_to_tid(next_tid);
                        1
                    } else {
                        PENDING_WAKE_HINT.store(false, Ordering::Relaxed);
                        let c = crate::console::ecall_getchar();
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        if (c as u32) == u32::MAX {
                            ctx.regs[10] = Error::NoData as usize;
                        } else {
                            ctx.regs[10] = Error::Success as usize;
                            ctx.regs[11] = c as u8 as usize;
                        }
                        ctx.sepc += 4;
                        0
                    }
                }
                SYSCALL_WORKSPACE => {
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    let (err, data) = if !ws_op_unprivileged(a0)
                        && !proc::has_kernel_cap(cur_pid, proc::KCAP_PROC)
                    {
                        (Error::CapDenied as usize, 0)
                    } else {
                        workspace(&mut ctx.regs)
                    };
                    ctx.regs[10] = err;
                    ctx.regs[11] = data;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_FAULT_REPLY => {
                    let err = if !proc::has_kernel_cap(cur_pid, proc::KCAP_PROC) {
                        Error::CapDenied
                    } else {
                        match proc::fault_reply(a0, a1) {
                            Ok(proc::FaultReplyOutcome::Resumed) => Error::Success,
                            Ok(proc::FaultReplyOutcome::Kill(kill_pid)) => {
                                death_convert(kill_pid, DeathCause::Fault, 0);
                                Error::Success
                            }
                            Err(e) => e,
                        }
                    };
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_PROC_METRICS => {
                    let (err, state_code) = if !proc::has_kernel_cap(cur_pid, proc::KCAP_PROC) {
                        (Error::CapDenied, 0)
                    } else if let Some((m, st)) = proc::metrics(a0) {
                        let mut raw = [0u8; 40];
                        raw[0..8].copy_from_slice(&m.ipc_sent.to_le_bytes());
                        raw[8..16].copy_from_slice(&m.ipc_recv.to_le_bytes());
                        raw[16..24].copy_from_slice(&m.ipc_bytes.to_le_bytes());
                        raw[24..32].copy_from_slice(&m.syscalls.to_le_bytes());
                        raw[32..40].copy_from_slice(&m.page_faults.to_le_bytes());
                        if write_user_bytes(cur_pid, a1, &raw) {
                            (Error::Success, st as usize)
                        } else {
                            (Error::InvalidArg, 0)
                        }
                    } else {
                        (Error::InvalidPid, 0)
                    };
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    ctx.regs[10] = err as usize;
                    ctx.regs[11] = state_code;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_KLOG => {
                    let err = if cur_pid == proc::IDLE_PID || cur_pid >= shared::FIRST_NON_SERVICE_PID
                    {
                        Error::CapDenied
                    } else {
                        handle_user_klog(cur_pid, a0, a1)
                    };
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_PROC_ATTENTION => {
                    let (err, eff_weight) = if !proc::has_kernel_cap(cur_pid, proc::KCAP_PROC) {
                        (Error::CapDenied, 0)
                    } else {
                        match proc::set_or_query_attention(a0, a1) {
                            Ok(w) => (Error::Success, w),
                            Err(e) => (e, 0),
                        }
                    };
                    let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                    ctx.regs[10] = err as usize;
                    ctx.regs[11] = eff_weight;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_PIPE => match a0 as u32 {
                    PIPE_OP_CREATE => {
                        let (err, pipe_id) = if !proc::has_kernel_cap(cur_pid, proc::KCAP_PROC) {
                            (Error::CapDenied, 0)
                        } else {
                            match crate::pipe::create(a1, a2) {
                                Ok(id) => (Error::Success, id),
                                Err(e) => (e, 0),
                            }
                        };
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = err as usize;
                        ctx.regs[11] = pipe_id;
                        ctx.sepc += 4;
                        0
                    }
                    PIPE_OP_READ => match crate::pipe::read(cur_tid, cur_pid, a1, a2, a3) {
                        crate::pipe::PipeIoOutcome::Done(err, count) => {
                            let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                            ctx.regs[10] = err as usize;
                            ctx.regs[11] = count;
                            ctx.sepc += 4;
                            0
                        }
                        crate::pipe::PipeIoOutcome::BlockedRead => {
                            // 保持 sepc 指向 ecall 指令，对端唤醒后自动重试完整读写语义。
                            let now = csr::rdtime() as u64;
                            proc::charge_running_tid(cur_tid, now, false);
                            proc::mark_blocked_pipe_read_tid(cur_tid);
                            let next_tid = proc::pick_next_ready(cur_tid, now);
                            proc::switch_to_tid(next_tid);
                            1
                        }
                        crate::pipe::PipeIoOutcome::BlockedWrite => unreachable!(),
                    },
                    PIPE_OP_WRITE => match crate::pipe::write(cur_tid, cur_pid, a1, a2, a3) {
                        crate::pipe::PipeIoOutcome::Done(err, count) => {
                            let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                            ctx.regs[10] = err as usize;
                            ctx.regs[11] = count;
                            ctx.sepc += 4;
                            0
                        }
                        crate::pipe::PipeIoOutcome::BlockedWrite => {
                            // 保持 sepc 指向 ecall 指令，对端读出腾空后自动重试。
                            let now = csr::rdtime() as u64;
                            proc::charge_running_tid(cur_tid, now, false);
                            proc::mark_blocked_pipe_write_tid(cur_tid);
                            let next_tid = proc::pick_next_ready(cur_tid, now);
                            proc::switch_to_tid(next_tid);
                            1
                        }
                        crate::pipe::PipeIoOutcome::BlockedRead => unreachable!(),
                    },
                    PIPE_OP_CLOSE => {
                        let is_priv = proc::has_kernel_cap(cur_pid, proc::KCAP_PROC);
                        let err = crate::pipe::close(cur_pid, a1, a2 as u32, is_priv);
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = err as usize;
                        ctx.regs[11] = 0;
                        ctx.sepc += 4;
                        0
                    }
                    _ => {
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = Error::InvalidArg as usize;
                        ctx.regs[11] = 0;
                        ctx.sepc += 4;
                        0
                    }
                },
                SYSCALL_IRQ => match a0 as u32 {
                    IRQ_OP_BIND => {
                        let err = if !proc::has_kernel_cap(cur_pid, proc::KCAP_DEV_MAP) {
                            Error::CapDenied
                        } else {
                            match proc::irq_bind(a1, a2) {
                                Ok(true) => {
                                    let (werr, _) = crate::console::ecall_workspace(
                                        shared::WS_OP_IRQ_ACK as usize,
                                        a1,
                                        0,
                                    );
                                    if werr == Error::Success as usize {
                                        Error::Success
                                    } else {
                                        let _ = proc::irq_bind(a1, 0);
                                        shared::error_from_code(werr)
                                    }
                                }
                                Ok(false) => Error::Success,
                                Err(e) => e,
                            }
                        };
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = err as usize;
                        ctx.regs[11] = 0;
                        ctx.sepc += 4;
                        0
                    }
                    IRQ_OP_WAIT => {
                        let now = csr::rdtime() as u64;
                        match proc::irq_wait(cur_tid, a1, a2 as u64, now) {
                            Ok(proc::IrqWaitOutcome::Ready) => {
                                let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                                ctx.regs[10] = Error::Success as usize;
                                ctx.regs[11] = 1;
                                ctx.sepc += 4;
                                0
                            }
                            Ok(proc::IrqWaitOutcome::Blocked) => {
                                unsafe { proc::thread_frame_mut(cur_tid).sepc += 4 };
                                proc::charge_running_tid(cur_tid, now, false);
                                let next_tid = proc::pick_next_ready(cur_tid, now);
                                proc::switch_to_tid(next_tid);
                                1
                            }
                            Err(e) => {
                                let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                                ctx.regs[10] = e as usize;
                                ctx.regs[11] = 0;
                                ctx.sepc += 4;
                                0
                            }
                        }
                    }
                    IRQ_OP_ACK => {
                        let err = if !proc::irq_clear_pending(a1, cur_pid) {
                            Error::CapDenied as usize
                        } else {
                            crate::console::ecall_workspace(
                                shared::WS_OP_IRQ_ACK as usize,
                                a1,
                                0,
                            )
                            .0
                        };
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = err;
                        ctx.regs[11] = 0;
                        ctx.sepc += 4;
                        0
                    }
                    _ => {
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = Error::InvalidArg as usize;
                        ctx.regs[11] = 0;
                        ctx.sepc += 4;
                        0
                    }
                },
                SYSCALL_THREAD => match a0 as u32 {
                    THREAD_OP_SPAWN => {
                        let (err, tref) = match proc::thread_spawn(cur_tid, a1, a2, a3, a4, a5) {
                            Ok(tr) => (Error::Success, tr),
                            Err(e) => (e, 0),
                        };
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = err as usize;
                        ctx.regs[11] = tref;
                        ctx.sepc += 4;
                        0
                    }
                    THREAD_OP_EXIT => {
                        let code = a1 as u32;
                        let now = csr::rdtime() as u64;
                        proc::charge_running_tid(cur_tid, now, false);
                        match proc::thread_exit(cur_tid, code) {
                            proc::ThreadExitOutcome::SwitchNext => {
                                let next_tid = proc::pick_next_ready(cur_tid, now);
                                proc::switch_to_tid(next_tid);
                                1
                            }
                            proc::ThreadExitOutcome::ProcessExited => {
                                death_convert(cur_pid, DeathCause::Exit, code);
                                death_switch(cur_tid)
                            }
                        }
                    }
                    THREAD_OP_JOIN => match proc::thread_join(cur_tid, a1) {
                        Ok(proc::ThreadJoinOutcome::Joined(code)) => {
                            let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                            ctx.regs[10] = Error::Success as usize;
                            ctx.regs[11] = code as usize;
                            ctx.sepc += 4;
                            0
                        }
                        Ok(proc::ThreadJoinOutcome::Blocked) => {
                            unsafe { proc::thread_frame_mut(cur_tid).sepc += 4 };
                            let now = csr::rdtime() as u64;
                            proc::charge_running_tid(cur_tid, now, false);
                            let next_tid = proc::pick_next_ready(cur_tid, now);
                            proc::switch_to_tid(next_tid);
                            1
                        }
                        Err(e) => {
                            let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                            ctx.regs[10] = e as usize;
                            ctx.regs[11] = 0;
                            ctx.sepc += 4;
                            0
                        }
                    },
                    THREAD_OP_SELF => {
                        let packed = proc::thread_self_packed(cur_tid);
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = Error::Success as usize;
                        ctx.regs[11] = packed;
                        ctx.sepc += 4;
                        0
                    }
                    THREAD_OP_CTL => {
                        let (err, val) = match proc::thread_ctl(cur_tid, a1, a2, a3) {
                            Ok(v) => (Error::Success, v),
                            Err(e) => (e, 0),
                        };
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = err as usize;
                        ctx.regs[11] = val;
                        ctx.sepc += 4;
                        0
                    }
                    THREAD_OP_IPC_TRY_RECV => {
                        let err = unsafe { crate::ipc::ipc_try_recv(cur_tid, cur_pid, a1) };
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = err as usize;
                        ctx.regs[11] = 0;
                        ctx.sepc += 4;
                        0
                    }
                    _ => {
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = Error::InvalidArg as usize;
                        ctx.regs[11] = 0;
                        ctx.sepc += 4;
                        0
                    }
                },
                SYSCALL_FUTEX => match a0 as u32 {
                    FUTEX_OP_WAIT => {
                        let now = csr::rdtime() as u64;
                        match proc::futex_wait(cur_tid, a1, a2 as u32, a3 as u64, now) {
                            Ok(proc::FutexWaitOutcome::Mismatch) => {
                                let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                                ctx.regs[10] = Error::Success as usize;
                                ctx.regs[11] = FUTEX_WAIT_MISMATCH;
                                ctx.sepc += 4;
                                0
                            }
                            Ok(proc::FutexWaitOutcome::Blocked) => {
                                unsafe { proc::thread_frame_mut(cur_tid).sepc += 4 };
                                proc::charge_running_tid(cur_tid, now, false);
                                let next_tid = proc::pick_next_ready(cur_tid, now);
                                proc::switch_to_tid(next_tid);
                                1
                            }
                            Err(e) => {
                                let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                                ctx.regs[10] = e as usize;
                                ctx.regs[11] = 0;
                                ctx.sepc += 4;
                                0
                            }
                        }
                    }
                    FUTEX_OP_WAKE => {
                        let (err, woken) = match proc::futex_wake(cur_pid, a1, a2) {
                            Ok(n) => (Error::Success, n),
                            Err(e) => (e, 0),
                        };
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = err as usize;
                        ctx.regs[11] = woken;
                        ctx.sepc += 4;
                        0
                    }
                    FUTEX_OP_REQUEUE => {
                        let (err, woken) = match proc::futex_requeue(cur_pid, a1, a2, a3, a4) {
                            Ok(n) => (Error::Success, n),
                            Err(e) => (e, 0),
                        };
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = err as usize;
                        ctx.regs[11] = woken;
                        ctx.sepc += 4;
                        0
                    }
                    _ => {
                        let ctx = unsafe { proc::thread_frame_mut(cur_tid) };
                        ctx.regs[10] = Error::InvalidArg as usize;
                        ctx.regs[11] = 0;
                        ctx.sepc += 4;
                        0
                    }
                },
                other => {
                    log_both_str("[sos-kernel] fatal: pid ");
                    log_both_dec(cur_pid);
                    log_both_str(" tid ");
                    log_both_dec(cur_tid);
                    log_both_str(" unknown syscall a7=");
                    log_both_hex(other as usize);
                    log_both_str(" @ sepc=");
                    log_both_hex(sepc);
                    log_both_str("\n");
                    death_convert(cur_pid, DeathCause::Fault, 0);
                    death_switch(cur_tid)
                }
            }
        }
        13 | 15 => {
            proc::record_page_fault(cur_pid);
            let is_elastic_stack_va = (USER_STACK_ELASTIC_MIN_VA..USER_STACK_TOP_VA)
                .contains(&stval)
                || matches!(shared::thread_stack_slot_of_va(stval), Some((_, false)));
            if is_elastic_stack_va && !crate::mmu::is_user_mapped(cur_pid, stval) {
                if let Some(watcher) = proc::park_page_fault_tid(cur_tid) {
                    if crate::ipc::deliver_page_fault(
                        watcher, cur_pid, cur_tid, scause, stval, sepc,
                    ) {
                        let now = csr::rdtime() as u64;
                        proc::charge_running_tid(cur_tid, now, false);
                        let next_tid = proc::pick_next_ready(cur_tid, now);
                        proc::switch_to_tid(next_tid);
                        return 1;
                    }
                }
            }
            log_both_str("[sos-kernel] fatal: pid ");
            log_both_dec(cur_pid);
            log_both_str(" tid ");
            log_both_dec(cur_tid);
            log_both_str(" trap scause=");
            log_both_dec(scause);
            log_both_str(" sepc=");
            log_both_hex(sepc);
            log_both_str(" stval=");
            log_both_hex(stval);
            log_both_str("\n");
            death_convert(cur_pid, DeathCause::Fault, 0);
            death_switch(cur_tid)
        }
        2 | 12 => {
            if scause == 12 {
                proc::record_page_fault(cur_pid);
            }
            log_both_str("[sos-kernel] fatal: pid ");
            log_both_dec(cur_pid);
            log_both_str(" tid ");
            log_both_dec(cur_tid);
            log_both_str(" trap scause=");
            log_both_dec(scause);
            log_both_str(" sepc=");
            log_both_hex(sepc);
            log_both_str(" stval=");
            log_both_hex(stval);
            log_both_str("\n");
            death_convert(cur_pid, DeathCause::Fault, 0);
            death_switch(cur_tid)
        }
        other => {
            log_both_str("[sos-kernel] PANIC: unhandled trap scause=");
            log_both_hex(other);
            log_both_str(" sepc=");
            log_both_hex(sepc);
            log_both_str(" stval=");
            log_both_hex(stval);
            log_both_str("\n");
            crate::mmu::diag_dump();
            halt();
        }
    }
}

#[inline]
fn ws_op_unprivileged(op: usize) -> bool {
    op == shared::WS_OP_SELF as usize
        || op == shared::WS_OP_LIST as usize
        || op == shared::WS_OP_STATUS as usize
        || op == shared::WS_OP_QUOTA as usize
        || op == shared::WS_OP_CHAN_SEND as usize
        || op == shared::WS_OP_CHAN_RECV as usize
        || op == shared::WS_OP_CHAN_METRICS as usize
        || op == shared::WS_OP_FG_EPOCH as usize
        || op == shared::WS_OP_GET_NAME as usize
        || op == shared::WS_OP_SCHED_INFO as usize
}

/// 一帧的所有 HS 分片都在本次 VU 陷入内完成。同一 Workspace 在返回前不会调度其他用户线程。
fn workspace(regs: &mut [usize; 32]) -> (usize, usize) {
    use crate::console::{ecall_workspace, ecall_workspace3};
    let op = regs[10];
    let meta = regs[11];
    let arg = regs[12];
    let invalid = (Error::InvalidArg as usize, 0);
    if op == shared::WS_OP_CHAN_SEND as usize {
        let dst = meta & 0xff;
        let len = meta >> 8;
        if !(1..=shared::WS_FRAME_MAX).contains(&len) {
            return invalid;
        }
        for (index, &word) in regs[12..12 + len.div_ceil(8)].iter().enumerate() {
            let remaining = len - index * 8;
            let commit = usize::from(remaining <= 8);
            let chunk = dst | (index << 8) | (remaining.min(8) << 16) | (commit << 24);
            let (err, _) = ecall_workspace(op, chunk, word);
            if err != Error::Success as usize {
                return (err, 0);
            }
        }
        return (Error::Success as usize, len);
    }
    if op == shared::WS_OP_CHAN_RECV as usize {
        let (err, frame) = ecall_workspace(op, 0, 0);
        if err != Error::Success as usize {
            return (err, 0);
        }
        let len = frame >> 8;
        if !(1..=shared::WS_FRAME_MAX).contains(&len) {
            return invalid;
        }
        for (index, word) in regs[12..12 + len.div_ceil(8)].iter_mut().enumerate() {
            let (err, data) = ecall_workspace(op, index + 1, 0);
            if err != Error::Success as usize {
                return (err, 0);
            }
            *word = data;
        }
        return (Error::Success as usize, frame);
    }
    match op {
        0..=6 | 8 | 13 | 14 | 16 if arg == 0 => ecall_workspace(op, meta, arg),
        7 | 9 if arg != 0 => ecall_workspace(op, meta, arg),
        12 | 15 => ecall_workspace(op, meta, arg),
        17 if arg <= 1 => ecall_workspace(op, meta, arg),
        20 if meta <= 1 && arg == 0 => ecall_workspace(op, meta, arg),
        21 => ecall_workspace3(op, meta, arg, regs[13]),
        22 if arg <= 1 => ecall_workspace(op, meta, arg),
        23 if (1..=10_000).contains(&arg) => ecall_workspace(op, meta, arg),
        24 if arg <= 4 => ecall_workspace(op, meta, arg),
        25 | 26 if arg == 0 => ecall_workspace(op, meta, arg),
        _ => invalid,
    }
}

fn copy_from_gpa_to_klog(gpa: usize, len: usize) {
    const SSTATUS_SUM: usize = 1 << 18;
    let mut off = 0usize;
    let mut chunk = [0u8; 64];
    while off < len {
        let take = (len - off).min(chunk.len());
        unsafe {
            core::arch::asm!(
                "csrs sstatus, {sum}",
                sum = in(reg) SSTATUS_SUM,
                options(nomem, nostack)
            );
            core::ptr::copy_nonoverlapping((gpa + off) as *const u8, chunk.as_mut_ptr(), take);
            core::arch::asm!(
                "csrc sstatus, {sum}",
                sum = in(reg) SSTATUS_SUM,
                options(nomem, nostack)
            );
        }
        klog_bytes(&chunk[..take]);
        off += take;
    }
}

fn handle_user_klog(pid: usize, va: usize, len: usize) -> Error {
    if len == 0 {
        return Error::Success;
    }
    if len > crate::mmu::PAGE_SIZE {
        return Error::InvalidArg;
    }
    let Some(end_incl) = va.checked_add(len - 1) else {
        return Error::InvalidArg;
    };
    let page_mask = !(crate::mmu::PAGE_SIZE - 1);
    let first_page = va & page_mask;
    let last_page = end_incl & page_mask;
    if first_page == last_page {
        let Some(gpa) = crate::mmu::translate_user(pid, va) else {
            return Error::InvalidArg;
        };
        copy_from_gpa_to_klog(gpa, len);
    } else {
        let first_len = (first_page + crate::mmu::PAGE_SIZE) - va;
        let Some(gpa0) = crate::mmu::translate_user(pid, va) else {
            return Error::InvalidArg;
        };
        let Some(gpa1) = crate::mmu::translate_user(pid, last_page) else {
            return Error::InvalidArg;
        };
        copy_from_gpa_to_klog(gpa0, first_len);
        copy_from_gpa_to_klog(gpa1, len - first_len);
    }
    Error::Success
}

fn write_user_bytes(pid: usize, va: usize, data: &[u8]) -> bool {
    if data.is_empty() || data.len() > crate::mmu::PAGE_SIZE {
        return false;
    }
    let Some(end_incl) = va.checked_add(data.len() - 1) else {
        return false;
    };
    let page_mask = !(crate::mmu::PAGE_SIZE - 1);
    let first_page = va & page_mask;
    let last_page = end_incl & page_mask;
    if first_page == last_page {
        let Some(gpa) = crate::mmu::translate_user_write(pid, va) else {
            return false;
        };
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), gpa as *mut u8, data.len()) };
        true
    } else {
        let first_len = (first_page + crate::mmu::PAGE_SIZE) - va;
        let Some(gpa0) = crate::mmu::translate_user_write(pid, va) else {
            return false;
        };
        let Some(gpa1) = crate::mmu::translate_user_write(pid, last_page) else {
            return false;
        };
        unsafe {
            core::ptr::copy_nonoverlapping(data.as_ptr(), gpa0 as *mut u8, first_len);
            core::ptr::copy_nonoverlapping(
                data.as_ptr().add(first_len),
                gpa1 as *mut u8,
                data.len() - first_len,
            );
        }
        true
    }
}

fn death_convert(pid: usize, cause: DeathCause, status: u32) {
    let watcher = proc::watcher(pid);
    proc::exit_process(pid);
    if (pid == 1 || pid == 2)
        && (cause == DeathCause::Fault
            || status != 0
            || (pid == 1 && proc::has_live_user_processes()))
    {
        log_both_str("[sos-kernel] FATAL: root service pid ");
        log_both_dec(pid);
        log_both_str(" terminated unexpectedly — halting workspace\n");
        ecall_shutdown();
        halt();
    }
    if watcher != proc::WATCHER_NONE {
        crate::ipc::death_record_deliver(pid, watcher as usize, cause, status);
    }
}

fn death_switch(after_tid: usize) -> usize {
    if !proc::has_live_user_processes() {
        log_both_str("[sos-kernel] all userland processes exited, requesting workspace shutdown\n");
        ecall_shutdown();
        halt();
    }
    let next_tid = proc::pick_next_ready(after_tid, csr::rdtime() as u64);
    proc::switch_to_tid(next_tid);
    1
}

#[no_mangle]
extern "C" fn kernel_panic(scause: usize, sepc: usize) -> ! {
    log_both_str("\n[sos-kernel] KERNEL PANIC: trap in S-mode scause=");
    log_both_hex(scause);
    log_both_str(" sepc=");
    log_both_hex(sepc);
    log_both_str("\n");
    crate::mmu::diag_dump();
    halt();
}
