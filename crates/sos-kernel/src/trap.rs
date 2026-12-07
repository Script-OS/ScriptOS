//! 微内核 Trap 分发：VS 定时器抢占轮转、最小机制系统调用（4KiB W^X 分页 + 防 ABA 能力句柄 IPC）与用户态异常隔离。

use shared::{
    DeathCause, Error, SYSCALL_GETCHAR, SYSCALL_HANDLE_DROP, SYSCALL_HANDLE_GRANT,
    SYSCALL_HANDLE_MINT, SYSCALL_HANDLE_SEND, SYSCALL_IPC_RECV, SYSCALL_IPC_SEND,
    SYSCALL_MAP_BLOCK, SYSCALL_MAP_PAGE, SYSCALL_PRINT, SYSCALL_PROCESS_CREATE,
    SYSCALL_PROCESS_EXIT, SYSCALL_PROCESS_START, SYSCALL_TIME, SYSCALL_UNMAP_BLOCK,
    SYSCALL_UNMAP_PAGE, SYSCALL_WATCH, SYSCALL_WORKSPACE, SYSCALL_YIELD,
};

use crate::console::{ecall_set_timer, ecall_shutdown, halt, putchar, putdec, puthex, putstr};
use crate::csr;
use crate::proc;

const INTR_CAUSE_VSTIMER: usize = 5;
const INTR_BIT: usize = 1 << (usize::BITS - 1);
/// 50ms 时间片（QEMU virt CLINT 10MHz）。
pub const TIME_SLICE: usize = 500_000;

pub fn arm_next_slice() {
    ecall_set_timer(csr::rdtime().wrapping_add(TIME_SLICE));
}

#[no_mangle]
extern "C" fn kernel_trap_handle(scause: usize, sepc: usize, stval: usize) -> usize {
    if scause >> (usize::BITS - 1) == 1 {
        let cause = scause & !INTR_BIT;
        if cause == INTR_CAUSE_VSTIMER {
            csr::write_sip(csr::read_sip() & !(1 << 6));
            let cur = proc::current_pid();
            proc::make_ready(cur);
            let next = proc::pick_next_ready(cur);
            proc::switch_to(next);
            arm_next_slice();
            return 1;
        }
        putstr("[sos-kernel] PANIC: unexpected interrupt scause=");
        puthex(scause);
        putstr("\n");
        halt();
    }

    let cur = proc::current_pid();
    match scause {
        8 => {
            let (a7, a0, a1, a2, a3) = {
                let ctx = unsafe { proc::frame_mut(cur) };
                (
                    ctx.regs[17] as u32,
                    ctx.regs[10],
                    ctx.regs[11],
                    ctx.regs[12],
                    ctx.regs[13],
                )
            };
            match a7 {
                SYSCALL_PRINT => {
                    putchar(a0 as u8);
                    unsafe { proc::frame_mut(cur).sepc += 4 };
                    0
                }
                SYSCALL_YIELD => {
                    unsafe { proc::frame_mut(cur).sepc += 4 };
                    proc::make_ready(cur);
                    let next = proc::pick_next_ready(cur);
                    proc::switch_to(next);
                    1
                }
                SYSCALL_IPC_SEND => {
                    let err = unsafe { crate::ipc::ipc_send(cur, a0, a1) };
                    let ctx = unsafe { proc::frame_mut(cur) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_IPC_RECV => match unsafe { crate::ipc::ipc_recv(cur, a0) } {
                    Ok(crate::ipc::RecvOutcome::Ok) => {
                        unsafe { proc::frame_mut(cur).sepc += 4 };
                        0
                    }
                    Ok(crate::ipc::RecvOutcome::Blocked) => {
                        unsafe { proc::frame_mut(cur).sepc += 4 };
                        let next = proc::pick_next_ready(cur);
                        proc::switch_to(next);
                        1
                    }
                    Err(e) => {
                        let ctx = unsafe { proc::frame_mut(cur) };
                        ctx.regs[10] = e as usize;
                        ctx.sepc += 4;
                        0
                    }
                },
                SYSCALL_PROCESS_CREATE => {
                    let ctx = unsafe { proc::frame_mut(cur) };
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
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_MAP_BLOCK => {
                    let err = crate::mmu::map_block(a0, a1, a2, a3);
                    let ctx = unsafe { proc::frame_mut(cur) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_UNMAP_BLOCK => {
                    let err = crate::mmu::unmap_block(a0, a1);
                    let ctx = unsafe { proc::frame_mut(cur) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_MAP_PAGE => {
                    let err = crate::mmu::map_page(a0, a1, a2, a3);
                    let ctx = unsafe { proc::frame_mut(cur) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_UNMAP_PAGE => {
                    let err = crate::mmu::unmap_page(a0, a1);
                    let ctx = unsafe { proc::frame_mut(cur) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_PROCESS_START => {
                    let err = proc::start_process(a0, a1, a2);
                    let ctx = unsafe { proc::frame_mut(cur) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_HANDLE_MINT => {
                    let ctx = unsafe { proc::frame_mut(cur) };
                    match proc::handle_mint(cur, a0, a1) {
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
                SYSCALL_HANDLE_SEND => {
                    let err = unsafe { crate::ipc::ipc_handle_send(cur, a0, a1) };
                    let ctx = unsafe { proc::frame_mut(cur) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_HANDLE_GRANT => {
                    let ctx = unsafe { proc::frame_mut(cur) };
                    match proc::handle_grant(cur, a0, a1, a2) {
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
                    let err = proc::handle_drop(cur, a0);
                    let ctx = unsafe { proc::frame_mut(cur) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_PROCESS_EXIT => {
                    death_convert(cur, DeathCause::Exit, a0 as u32);
                    death_switch(cur)
                }
                SYSCALL_WATCH => {
                    let err = proc::watch(a0, a1, cur);
                    let ctx = unsafe { proc::frame_mut(cur) };
                    ctx.regs[10] = err as usize;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_TIME => {
                    let t = csr::rdtime();
                    let ctx = unsafe { proc::frame_mut(cur) };
                    ctx.regs[10] = t & 0xFFFF_FFFF;
                    ctx.regs[11] = t >> 32;
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_GETCHAR => {
                    let c = crate::console::ecall_getchar();
                    let ctx = unsafe { proc::frame_mut(cur) };
                    if (c as u32) == u32::MAX {
                        ctx.regs[10] = Error::NoData as usize;
                    } else {
                        ctx.regs[10] = Error::Success as usize;
                        ctx.regs[11] = c as u8 as usize;
                    }
                    ctx.sepc += 4;
                    0
                }
                SYSCALL_WORKSPACE => {
                    let ctx = unsafe { proc::frame_mut(cur) };
                    let (err, data) = workspace(&mut ctx.regs);
                    ctx.regs[10] = err;
                    ctx.regs[11] = data;
                    ctx.sepc += 4;
                    0
                }
                other => {
                    putstr("[sos-kernel] fatal: pid ");
                    putdec(cur);
                    putstr(" unknown syscall a7=");
                    puthex(other as usize);
                    putstr(" @ sepc=");
                    puthex(sepc);
                    putstr("\n");
                    death_convert(cur, DeathCause::Fault, 0);
                    death_switch(cur)
                }
            }
        }
        2 | 12 | 13 | 15 => {
            putstr("[sos-kernel] fatal: pid ");
            putdec(cur);
            putstr(" trap scause=");
            putdec(scause);
            putstr(" sepc=");
            puthex(sepc);
            putstr(" stval=");
            puthex(stval);
            putstr("\n");
            death_convert(cur, DeathCause::Fault, 0);
            death_switch(cur)
        }
        other => {
            putstr("[sos-kernel] PANIC: unhandled trap scause=");
            puthex(other);
            putstr(" sepc=");
            puthex(sepc);
            putstr(" stval=");
            puthex(stval);
            putstr("\n");
            crate::mmu::diag_dump();
            halt();
        }
    }
}

/// 一帧的所有 HS 分片都在本次 VU 陷入内完成。同一 Workspace 在返回前不会调度其他用户进程。
fn workspace(regs: &mut [usize; 32]) -> (usize, usize) {
    use crate::console::ecall_workspace;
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
        0..=6 | 8 if arg == 0 => ecall_workspace(op, meta, arg),
        7 | 9 if arg != 0 => ecall_workspace(op, meta, arg),
        12 => ecall_workspace(op, meta, arg),
        _ => invalid,
    }
}

fn death_convert(pid: usize, cause: DeathCause, status: u32) {
    let watcher = proc::watcher(pid);
    proc::exit_process(pid);
    if watcher != proc::WATCHER_NONE {
        crate::ipc::death_record_deliver(pid, watcher as usize, cause, status);
    }
}

fn death_switch(after_pid: usize) -> usize {
    if !proc::has_live_user_processes() {
        putstr("[sos-kernel] all userland processes exited, requesting workspace shutdown\n");
        ecall_shutdown();
        halt();
    }
    let next = proc::pick_next_ready(after_pid);
    proc::switch_to(next);
    1
}

#[no_mangle]
extern "C" fn kernel_panic(scause: usize, sepc: usize) -> ! {
    putstr("\n[sos-kernel] KERNEL PANIC: trap in S-mode scause=");
    puthex(scause);
    putstr(" sepc=");
    puthex(sepc);
    putstr("\n");
    crate::mmu::diag_dump();
    halt();
}
