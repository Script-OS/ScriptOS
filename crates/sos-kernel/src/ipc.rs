//! 微内核 IPC 子系统（send / recv / try_recv / 线程级阻塞唤醒 / 弹性扩容 / 死亡与缺页通知投递）。

use shared::{DeathCause, Error, Message};

use crate::console::{putdec, puthex, putstr};
use crate::csr;
use crate::proc::{self, IDLE_PID, IDLE_TID};

pub enum RecvOutcome {
    Ok,
    Blocked,
}

unsafe fn with_sum<R>(f: impl FnOnce() -> R) -> R {
    csr::write_sstatus(csr::read_sstatus() | (1 << 18));
    let r = f();
    csr::write_sstatus(csr::read_sstatus() & !(1 << 18));
    r
}

unsafe fn read_user(ptr: usize, msg: &mut Message) {
    with_sum(|| {
        core::ptr::copy_nonoverlapping(
            ptr as *const u8,
            msg as *mut Message as *mut u8,
            core::mem::size_of::<Message>(),
        );
    });
}

unsafe fn write_user(ptr: usize, msg: &Message) {
    with_sum(|| {
        core::ptr::copy_nonoverlapping(
            msg as *const Message as *const u8,
            ptr as *mut u8,
            core::mem::size_of::<Message>(),
        );
    });
}

/// 跨进程用户缓冲区回填（目标进程独立 Sv39 页表软件翻译 -> 内核恒等映射 GPA 写入）。
unsafe fn write_user_via(pid: usize, ptr: usize, msg: &Message) -> bool {
    let src = msg as *const Message as *const u8;
    let mut off = 0usize;
    while off < core::mem::size_of::<Message>() {
        let va = ptr + off;
        let Some(gpa) = crate::mmu::translate_user_write(pid, va) else {
            putstr("[sos-kernel] IPC wake invalid user buffer VA ");
            puthex(va);
            putstr(" of pid ");
            putdec(pid);
            putstr("\n");
            return false;
        };
        core::ptr::copy_nonoverlapping(src.add(off), gpa as *mut u8, 8);
        off += 8;
    }
    true
}

pub unsafe fn ipc_send(
    sender_tid: usize,
    sender_pid: usize,
    recver_pid: usize,
    msg_ptr: usize,
) -> Error {
    if recver_pid == IDLE_PID || !proc::is_alive(recver_pid) {
        return Error::InvalidPid;
    }
    ipc_send_to_verified(sender_tid, sender_pid, recver_pid, msg_ptr)
}

pub unsafe fn ipc_handle_send(
    sender_tid: usize,
    sender_pid: usize,
    handle_slot: usize,
    msg_ptr: usize,
) -> Error {
    if msg_ptr == 0 {
        return match proc::handle_resolve(sender_pid, handle_slot, false) {
            Ok(_) => Error::Success,
            Err(e) => e,
        };
    }
    let recver_pid = match proc::handle_resolve(sender_pid, handle_slot, true) {
        Ok(pid) => pid,
        Err(e) => return e,
    };
    ipc_send_to_verified(sender_tid, sender_pid, recver_pid, msg_ptr)
}

unsafe fn ipc_send_to_verified(
    sender_tid: usize,
    sender_pid: usize,
    recver_pid: usize,
    msg_ptr: usize,
) -> Error {
    if crate::mmu::translate_user(sender_pid, msg_ptr).is_none()
        || crate::mmu::translate_user(sender_pid, msg_ptr + core::mem::size_of::<Message>() - 1)
            .is_none()
    {
        return Error::InvalidArg;
    }
    let mut msg = Message::new();
    read_user(msg_ptr, &mut msg);
    msg.sender = sender_pid as u32;
    msg.recver = recver_pid as u32;
    let err = enqueue_or_wake(sender_tid, sender_pid, recver_pid, msg);
    if err == Error::Success && sender_pid != IDLE_PID {
        proc::record_ipc_send(sender_pid, core::mem::size_of::<Message>() as u64);
    }
    err
}

unsafe fn enqueue_or_wake(
    sender_tid: usize,
    sender_pid: usize,
    receiver_pid: usize,
    msg: Message,
) -> Error {
    let waiting_tid = proc::pick_waiting_ipc_tid(receiver_pid);
    let delivered = {
        let recv_q = &mut proc::proc_mut(receiver_pid).queue;
        if recv_q.is_full() && recv_q.try_grow().is_none() {
            return Error::QueueFull;
        }
        recv_q.push(msg);
        if waiting_tid.is_some() {
            Some(recv_q.pop())
        } else {
            if recv_q.cap >= proc::PRE_EXPAND_MIN_CAP
                && recv_q.count >= recv_q.cap / 2
                && recv_q.cap < proc::MAX_QUEUE_CAP
                && proc::pool_free_total() >= recv_q.cap
            {
                let _ = recv_q.try_grow();
            }
            None
        }
    };
    proc::pool_usage_inc(sender_pid);
    // 同步 IPC 注意力继承：仅当接收方为常驻系统服务（`1..=SERVICE_PID_MAX`）时瞬态捐赠调用方生效权重，
    // 消除服务替前台进程干活（及服务间级联调用 VFS->PM/MM/Store->Blk）时的优先级反转；
    // 系统服务向用户态进程（`> SERVICE_PID_MAX`，如后台 `&` 作业 `wt=50`）回包时绝不反向污染客户端权重。
    if receiver_pid != IDLE_PID && receiver_pid <= shared::SERVICE_PID_MAX {
        if let Some(recv_tid) = waiting_tid {
            proc::donate_attention_tid(sender_tid, recv_tid);
        } else {
            proc::donate_attention_to_proc(sender_tid, receiver_pid);
        }
    }

    if let (Some(recv_tid), Some(delivered)) = (waiting_tid, delivered) {
        let rbuf = proc::thread_frame_mut(recv_tid).regs[10];
        proc::pool_usage_dec(delivered.sender as usize);
        if write_user_via(receiver_pid, rbuf, &delivered) {
            proc::record_ipc_recv(receiver_pid, core::mem::size_of::<Message>() as u64);
            proc::thread_frame_mut(recv_tid).regs[10] = Error::Success as usize;
        } else {
            proc::thread_frame_mut(recv_tid).regs[10] = Error::InvalidArg as usize;
        }
        proc::wake_ipc_tid(recv_tid);
    } else {
        proc::clear_sleep_until_proc(receiver_pid);
    }
    Error::Success
}

/// 向观察者投递微内核合成的缺页上调消息（sender=0，32 字节载荷，含 `fault_tid`）；若 IPC 池满返回 `false` 供 trap 安全回落终止故障进程。
pub fn deliver_page_fault(
    watcher: usize,
    fault_pid: usize,
    fault_tid: usize,
    scause: usize,
    stval: usize,
    sepc: usize,
) -> bool {
    if watcher == IDLE_PID || watcher == fault_pid || !proc::is_alive(watcher) {
        return false;
    }
    let mut msg = Message::new();
    msg.sender = IDLE_PID as u32;
    msg.recver = watcher as u32;
    msg.payload[0..4].copy_from_slice(&shared::MAGIC_PAGE_FAULT.to_le_bytes());
    msg.payload[4..8].copy_from_slice(&(fault_pid as u32).to_le_bytes());
    msg.payload[8..12].copy_from_slice(&(scause as u32).to_le_bytes());
    msg.payload[12..16].copy_from_slice(&(fault_tid as u32).to_le_bytes());
    msg.payload[16..24].copy_from_slice(&(stval as u64).to_le_bytes());
    msg.payload[24..32].copy_from_slice(&(sepc as u64).to_le_bytes());
    unsafe { enqueue_or_wake(IDLE_TID, IDLE_PID, watcher, msg) == Error::Success }
}

/// 向观察者投递微内核合成的前台 `Ctrl-C` (`0x03`) 中断消息（`sender = 0`，32 字节载荷）。
pub fn deliver_interrupt(watcher: usize) -> bool {
    if watcher == IDLE_PID || !proc::is_alive(watcher) {
        return false;
    }
    let mut msg = Message::new();
    msg.sender = IDLE_PID as u32;
    msg.recver = watcher as u32;
    msg.payload[0..4].copy_from_slice(&shared::MAGIC_INTERRUPT.to_le_bytes());
    unsafe { enqueue_or_wake(IDLE_TID, IDLE_PID, watcher, msg) == Error::Success }
}

pub fn death_record_deliver(dying: usize, watcher: usize, cause: DeathCause, status: u32) {
    if watcher == IDLE_PID || watcher == dying || !proc::is_alive(watcher) {
        return;
    }
    let mut msg = Message::new();
    msg.sender = dying as u32;
    msg.recver = watcher as u32;
    msg.payload[0..4].copy_from_slice(&shared::MAGIC_DEATH.to_le_bytes());
    msg.payload[shared::DEATH_CAUSE_OFF..shared::DEATH_CAUSE_OFF + 4]
        .copy_from_slice(&(cause as u32).to_le_bytes());
    msg.payload[shared::DEATH_STATUS_OFF..shared::DEATH_STATUS_OFF + 4]
        .copy_from_slice(&status.to_le_bytes());
    if unsafe { enqueue_or_wake(IDLE_TID, dying, watcher, msg) } != Error::Success {
        putstr("[sos-kernel] PANIC: death record delivery failed (IPC pool exhausted)\n");
        crate::console::halt();
    }
}

pub unsafe fn ipc_recv(cur_tid: usize, cur_pid: usize, msg_ptr: usize) -> Result<RecvOutcome, Error> {
    if crate::mmu::translate_user_write(cur_pid, msg_ptr).is_none()
        || crate::mmu::translate_user_write(cur_pid, msg_ptr + core::mem::size_of::<Message>() - 1)
            .is_none()
    {
        return Err(Error::InvalidArg);
    }
    let msg = {
        let process = proc::proc_mut(cur_pid);
        if process.queue.is_empty() {
            None
        } else {
            Some(process.queue.pop())
        }
    };
    let Some(msg) = msg else {
        proc::mark_waiting_ipc_tid(cur_tid);
        return Ok(RecvOutcome::Blocked);
    };
    proc::pool_usage_dec(msg.sender as usize);
    write_user(msg_ptr, &msg);
    proc::record_ipc_recv(cur_pid, core::mem::size_of::<Message>() as u64);
    proc::thread_frame_mut(cur_tid).regs[10] = Error::Success as usize;
    Ok(RecvOutcome::Ok)
}

/// 非阻塞从当前进程 `MessageQueue` 取一条消息（供 `THREAD_OP_IPC_TRY_RECV` 用户态协程执行器轮询）：
/// 队列为空时立即返回 `Error::NoData`，绝不阻塞当前线程。
pub unsafe fn ipc_try_recv(_cur_tid: usize, cur_pid: usize, msg_ptr: usize) -> Error {
    if crate::mmu::translate_user_write(cur_pid, msg_ptr).is_none()
        || crate::mmu::translate_user_write(cur_pid, msg_ptr + core::mem::size_of::<Message>() - 1)
            .is_none()
    {
        return Error::InvalidArg;
    }
    let msg = {
        let process = proc::proc_mut(cur_pid);
        if process.queue.is_empty() {
            None
        } else {
            Some(process.queue.pop())
        }
    };
    let Some(msg) = msg else {
        return Error::NoData;
    };
    proc::pool_usage_dec(msg.sender as usize);
    write_user(msg_ptr, &msg);
    proc::record_ipc_recv(cur_pid, core::mem::size_of::<Message>() as u64);
    Error::Success
}
