//! IPC 子系统（Task C2，D31 语义）：send/recv 系统调用 + 阻塞/唤醒。
//!
//! 语义（契约见 shared/）：
//! - send（非阻塞）：读用户消息（sstatus.SUM 窗口）→ 校验 recver pid
//!   （InvalidPid）→ 队列满返回 QueueFull → 否则入队；
//!   若 recver 处于 Blocked（recv 空队列）→ 投递消息并唤醒（回填其
//!   recv 缓冲区 + a0=Success + 状态转 Running）。
//! - recv：队列空 → 进程置 Blocked（调度器跳过，不占时间片），调用方负责
//!   调度切换；非空 → 出队回填用户缓冲区。
//! - 数据面在内核队列（D31）；进程通过 ecall 走本模块，无共享内存直读。
//!
//! 内核访问用户页（U=1）需要 sstatus.SUM=1：read_user/write_user 以短窗口
//! 开/关 SUM（uaccess 惯例），窗口内不触发 trap（无 ecall、无页错误预期——
//! 用户缓冲区位于已映射进程页）。

use crate::console::{putdec, puthex, putstr};
use crate::csr;
use crate::proc::{self, ProcState};
use shared::{Error, Message};

/// recv 结果：Ok = 已回填；Blocked = 队列空、进程已置 Blocked（调用方切调度）。
pub enum RecvOutcome {
    Ok,
    Blocked,
}

/// 打印 pid 标识（P1/P2…）。
fn putpid(pid: usize) {
    putstr("P");
    putdec(pid + 1);
}

/// 载荷前 4 字节（小端 u32，证据打印用）。
fn payload_magic(msg: &Message) -> u32 {
    u32::from_le_bytes([msg.payload[0], msg.payload[1], msg.payload[2], msg.payload[3]])
}

/// sstatus.SUM 短窗口（读/写用户页）。
unsafe fn with_sum<R>(f: impl FnOnce() -> R) -> R {
    csr::write_sstatus(csr::read_sstatus() | (1 << 18));
    let r = f();
    csr::write_sstatus(csr::read_sstatus() & !(1 << 18));
    r
}

unsafe fn read_user(ptr: usize, msg: &mut Message) {
    with_sum(|| {
        let src = ptr as *const u8;
        let dst = msg as *mut Message as *mut u8;
        for i in 0..core::mem::size_of::<Message>() {
            *dst.add(i) = *src.add(i);
        }
    });
}

unsafe fn write_user(ptr: usize, msg: &Message) {
    with_sum(|| {
        let dst = ptr as *mut u8;
        let src = msg as *const Message as *const u8;
        for i in 0..core::mem::size_of::<Message>() {
            *dst.add(i) = *src.add(i);
        }
    });
}

/// SYSCALL_IPC_SEND（a0=recver pid、a1=消息指针）。返回 Error（结构化）。
pub unsafe fn ipc_send(sender: usize, recver_pid: usize, msg_ptr: usize) -> Error {
    if recver_pid >= proc::MAX_PROCS {
        putstr("[sos-kernel] IPC: send ");
        putpid(sender);
        putstr(" -> pid ");
        putdec(recver_pid);
        putstr(" = InvalidPid\n");
        return Error::InvalidPid;
    }
    let mut msg = Message::new();
    read_user(msg_ptr, &mut msg);
    msg.sender = sender as u32;
    msg.recver = recver_pid as u32;

    let recv = proc::proc_ctx_mut(recver_pid);
    if recv.queue.is_full() {
        putstr("[sos-kernel] IPC: send ");
        putpid(sender);
        putstr(" -> ");
        putpid(recver_pid);
        putstr(" = QueueFull (queue 4/4)\n");
        return Error::QueueFull;
    }
    let magic = payload_magic(&msg);
    recv.queue.push(msg);
    putstr("[sos-kernel] IPC: send ");
    putpid(sender);
    putstr(" -> ");
    putpid(recver_pid);
    putstr(" queued (magic ");
    puthex(magic as usize);
    putstr(")\n");

    if recv.state == ProcState::Blocked {
        // 唤醒：回填消息到 recv 进程的 recv 缓冲区（其 a0 保存的指针）
        // + a0 = Success + 状态转 Running。
        recv.state = ProcState::Running;
        let rbuf = recv.regs[10];
        write_user(rbuf, &recv.queue.pop());
        recv.regs[10] = Error::Success as usize;
        putstr("[sos-kernel] IPC: ");
        putpid(recver_pid);
        putstr(" woken by message from ");
        putpid(sender);
        putstr(" (Blocked -> Running, msg delivered)\n");
    }
    Error::Success
}

/// SYSCALL_IPC_RECV（a0=消息指针）。空队列 → 置 Blocked 并返回 Blocked
/// （调用方负责调度切换）；非空 → 回填并置 a0=Success。
pub unsafe fn ipc_recv(cur: usize, msg_ptr: usize) -> RecvOutcome {
    let ctx = proc::proc_ctx_mut(cur);
    if ctx.queue.is_empty() {
        ctx.state = ProcState::Blocked;
        putstr("[sos-kernel] IPC: ");
        putpid(cur);
        putstr(" recv: empty queue -> Blocked (skipped by scheduler)\n");
        return RecvOutcome::Blocked;
    }
    let msg = ctx.queue.pop();
    putstr("[sos-kernel] IPC: ");
    putpid(cur);
    putstr(" recv <- message from ");
    putpid(msg.sender as usize);
    putstr(" (magic ");
    puthex(payload_magic(&msg) as usize);
    putstr(")\n");
    write_user(msg_ptr, &msg);
    ctx.regs[10] = Error::Success as usize;
    RecvOutcome::Ok
}
