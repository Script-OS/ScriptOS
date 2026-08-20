//! IPC 子系统（Task C2 D31 语义 + Task D1 弹性扩容）：send/recv 系统调用 + 阻塞/唤醒。
//!
//! 语义（契约见 shared/）：
//! - send（非阻塞）：读用户消息（sstatus.SUM 窗口）→ 校验 recver pid
//!   （InvalidPid，含已退出槽）→ 队列满时**弹性扩容**（D33：从内核 IPC 池
//!   翻倍扩容，见 proc.rs try_grow）→ 池耗尽返回 QueueFull（E6 回收重试
//!   与归因是 D2 验证面，本步保留语义入口）→ 否则入队；
//!   若 recver 的初始 Thread 正在等待（recv 空队列）→ 投递消息并唤醒
//!   （回填其 recv 缓冲区 + a0=Success + Thread 状态转 Ready）。
//! - recv：队列空 → 当前 Thread 置 WaitingLegacyIpc（调度器跳过，不占
//!   时间片），调用方负责调度切换；非空 → 出队回填用户缓冲区。
//! - 数据面在内核队列（D31）；进程通过 ecall 走本模块，无共享内存直读。
//! - **死亡记录投递（F1b D43）**：死亡转换时内核经
//!   [`death_record_deliver`] 向 watcher 投递结构化记录（sender = 死亡 pid、
//!   载荷 = MAGIC_DEATH + DeathCause），复用与 ipc_send 相同的入队/唤醒
//!   机制（enqueue_or_wake，E6 归因同模式）；exactly-once，池耗尽停机可见。
//!
//! 内核访问用户页（U=1）需要 sstatus.SUM=1：read_user/write_user 以短窗口
//! 开/关 SUM（uaccess 惯例），窗口内不触发 trap（无 ecall、无页错误预期——
//! 用户缓冲区位于已映射进程页）。

use crate::console::{putdec, puthex, putstr};
use crate::csr;
use crate::proc::{self, ThreadState};
use shared::{Error, Message};

/// recv 结果：Ok = 已回填；Blocked = 队列空、当前 Thread 已等待（调用方切调度）。
pub enum RecvOutcome {
    Ok,
    Blocked,
}

/// 载荷前 4 字节（小端 u32，证据打印用）。
fn payload_magic(msg: &Message) -> u32 {
    u32::from_le_bytes([
        msg.payload[0],
        msg.payload[1],
        msg.payload[2],
        msg.payload[3],
    ])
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

/// 跨进程用户内存写（唤醒回填路径）：经**目标进程自己的 Sv39 根**逐 8 字节
/// 翻译（E5 独立地址空间——内核当前运行在发送方的根下，直接经 satp 写
/// 目标 VA 会页错误；C2 共享根时代该边界被掩盖）。HPA 落在内核 guest 区域
/// （所有根的共享内核区恒等映射），直写无需 SUM。
/// 翻译失败 = 目标进程的用户映射与契约不符（内核语义错误），诊断停机。
unsafe fn write_user_via(pid: usize, ptr: usize, msg: &Message) {
    let src = msg as *const Message as *const u8;
    let mut off = 0usize;
    while off < core::mem::size_of::<Message>() {
        let va = ptr + off;
        match crate::mmu::translate_user(pid, va) {
            Some(hpa) => {
                core::ptr::copy_nonoverlapping(src.add(off), hpa as *mut u8, 8);
            }
            None => {
                putstr("[sos-kernel] PANIC: cross-process uaccess to unmapped VA ");
                puthex(va);
                putstr(" of ");
                putstr(proc::name(pid));
                putstr(" — halting\n");
                crate::console::halt();
            }
        }
        off += 8;
    }
}

/// SYSCALL_IPC_SEND（a0=recver pid、a1=消息指针）。返回 Error（结构化）。
pub unsafe fn ipc_send(sender: usize, recver_pid: usize, msg_ptr: usize) -> Error {
    if !proc::is_alive(recver_pid) {
        // 三模式 debug 分级（2026-08-17）：InvalidPid 行含 shell 前台探针
        // 的良性竞态（等命令死亡期间的存活探针）——'D' 保留为
        // interactive-debug 证据、'N' 纯净静默（错误码返回语义不变）。
        if !crate::mmu::mode_clean() {
            putstr("[sos-kernel] IPC: send ");
            putstr(proc::name(sender));
            putstr(" -> pid ");
            putstr(crate::console::putdec_str(recver_pid));
            putstr(" = InvalidPid\n");
        }
        return Error::InvalidPid;
    }
    let mut msg = Message::new();
    read_user(msg_ptr, &mut msg);
    msg.sender = sender as u32;
    msg.recver = recver_pid as u32;
    // SAFETY：单 hart 顺序执行（见 enqueue_or_wake 内 UnsafeCell 约定）。
    unsafe { enqueue_or_wake(sender, recver_pid, msg) }
}

/// 入队/直投递公共尾段（F1b 起 ipc_send 与死亡记录投递共用同一机制，
/// E6 归因同模式：池消耗按 msg.sender 计数）。队列满 → 弹性扩容；
/// 池耗尽 → Err(QueueFull)（调用方决定语义：syscall 返回错误码；
/// 死亡记录投递 = 系统资源耗尽，停机可见——exactly-once 不变量禁静默丢弃）。
///
/// SAFETY：单 hart 顺序执行；receiver 已通过存活校验且 != 当前访问
/// 冲突的借用（与 ipc_send 原有约定一致）。
unsafe fn enqueue_or_wake(sender: usize, receiver: usize, msg: Message) -> Error {
    let magic = payload_magic(&msg);
    let waiting_thread = proc::initial_thread(receiver);
    let is_waiting = proc::thread_state(waiting_thread) == ThreadState::WaitingLegacyIpc;
    let delivered = {
        // SAFETY：单 hart 顺序执行；本作用域只借用 Process 的迁移期 queue。
        let recv = unsafe { proc::process_mut(receiver) };
        if recv.queue.is_full() {
            // D33 弹性扩容：占满 → 从内核 IPC 池翻倍（4→8→16→32）；
            // 池耗尽 → QueueFull（E6 的耗尽回收重试与消耗归因是 D2 验证面）。
            if recv.queue.try_grow(proc::name(receiver)).is_none() {
                putstr("[sos-kernel] IPC: send ");
                putstr(proc::name(sender));
                putstr(" -> ");
                putstr(proc::name(receiver));
                putstr(" = QueueFull (queue ");
                putstr(crate::console::putdec_str(recv.queue.cap));
                putstr("/");
                putstr(crate::console::putdec_str(recv.queue.cap));
                putstr(", elastic pool exhausted)\n");
                return Error::QueueFull;
            }
        }
        recv.queue.push(msg);
        proc::pool_usage_inc(sender); // E6 归因：入队消息按 sender 计数
                                      // Task K（NORMAL）：send 成功入队行 = IPC 噪音类，源头抑制；
                                      // 错误行（上方 InvalidPid/QueueFull）保持可见。
        if !crate::mmu::mode_normal() {
            putstr("[sos-kernel] IPC: send ");
            putstr(proc::name(sender));
            putstr(" -> ");
            putstr(proc::name(receiver));
            putstr(" queued (magic ");
            puthex(magic as usize);
            putstr(")\n");
        }

        if is_waiting {
            Some(recv.queue.pop())
        } else {
            // D34 阈值预扩容（HongMeng「余量低于阈值预先扩容」）：入队后
            // count ≥ cap/2、cap ≥ PRE_EXPAND_MIN_CAP（4 槽队列保留满时
            // 扩容链）。池余量不足只记录诊断，不改变 send 成功语义。
            if recv.queue.cap >= proc::PRE_EXPAND_MIN_CAP
                && recv.queue.count >= recv.queue.cap / 2
                && recv.queue.cap < proc::MAX_QUEUE_CAP
            {
                if proc::pool_free_total() >= recv.queue.cap {
                    recv.queue.try_pre_grow(proc::name(receiver));
                } else {
                    putstr("[sos-kernel] IPC queue of ");
                    putstr(proc::name(receiver));
                    putstr(" pre-expand skipped (pool exhausted)\n");
                }
            }
            None
        }
    };

    if let Some(delivered) = delivered {
        // 迁移期唤醒协议仍从目标初始 Thread 的 a0 读取 recv 缓冲区；IPC-1/
        // WAIT-1 会以 kernel-owned result slot 取代这个用户 VA 支架。
        let rbuf = unsafe { proc::thread_frame_mut(waiting_thread) }.regs[10];
        proc::pool_usage_dec(delivered.sender as usize);
        write_user_via(receiver, rbuf, &delivered);
        unsafe { proc::thread_frame_mut(waiting_thread) }.regs[10] = Error::Success as usize;
        let woken = proc::wake_legacy_ipc(receiver);
        debug_assert!(woken == Some(waiting_thread));
        if !crate::mmu::mode_normal() {
            putstr("[sos-kernel] IPC: ");
            putstr(proc::name(receiver));
            putstr(" woken by message from ");
            putstr(proc::name(sender));
            putstr(" (WaitingLegacyIpc -> Ready, msg delivered)\n");
        }
    }
    Error::Success
}

/// F1b（D43）：死亡记录投递——内核在死亡转换（exit syscall 或 VU 致命
/// fault）后调用：构造结构化记录（sender = 死亡 pid、payload[0..4] =
/// MAGIC_DEATH、payload[4..8] = DeathCause）经与 ipc_send 相同的入队机制
/// 投递 watcher（E6 归因同模式：池消耗按死亡 pid 计数）。exactly-once 由
/// 唯一死亡转换调用一次保证（禁止任何其它调用点）。
/// watcher 已死 / 自观察 / 越界 = 防御性跳过（结构化日志，不吞没）——
/// 正常路径不可达（watcher 槽在投递前刚经存活校验）。
pub fn death_record_deliver(dying: usize, watcher: usize, cause: shared::DeathCause) {
    if watcher >= proc::MAX_PROCS || watcher == dying || !proc::is_alive(watcher) {
        putstr("[sos-kernel] death: pid ");
        putdec(dying);
        putstr(" (");
        putstr(proc::name(dying));
        putstr("), watcher ");
        putdec(watcher);
        putstr(" dead/self — no death record delivered\n");
        return;
    }
    let mut msg = Message::new();
    msg.sender = dying as u32;
    msg.recver = watcher as u32;
    msg.payload[0..4].copy_from_slice(&shared::MAGIC_DEATH.to_le_bytes());
    msg.payload[shared::DEATH_CAUSE_OFF..shared::DEATH_CAUSE_OFF + 4]
        .copy_from_slice(&(cause as u32).to_le_bytes());
    putstr("[sos-kernel] death record: pid ");
    putdec(dying);
    putstr(" (");
    putstr(proc::name(dying));
    putstr(") -> watcher pid ");
    putdec(watcher);
    putstr(" (");
    putstr(proc::name(watcher));
    putstr("), cause ");
    putstr(match cause {
        shared::DeathCause::Exit => "Exit",
        shared::DeathCause::Fault => "Fault",
    });
    putstr("\n");
    // SAFETY：单 hart 顺序执行；watcher 已通过存活校验。
    if unsafe { enqueue_or_wake(dying, watcher, msg) } != Error::Success {
        // 死亡记录不可丢弃（exactly-once + pm 失效流程的唯一触发源）；
        // 池耗尽 = 系统资源耗尽 → 诊断停机（可见失败，不静默吞没）。
        putstr("[sos-kernel] PANIC: death record delivery failed (IPC pool exhausted), halting\n");
        crate::console::halt();
    }
}

/// SYSCALL_IPC_RECV（a0=消息指针）。空队列 → 当前 Thread 置
/// WaitingLegacyIpc 并返回 Blocked（调用方负责调度切换）；非空 → 回填并置
/// a0=Success。
pub unsafe fn ipc_recv(cur_process: usize, msg_ptr: usize) -> RecvOutcome {
    let thread = proc::current_thread();
    debug_assert!(proc::thread_process(thread) == cur_process);
    let msg = {
        let process = proc::process_mut(cur_process);
        if process.queue.is_empty() {
            None
        } else {
            Some(process.queue.pop())
        }
    };
    let Some(msg) = msg else {
        proc::wait_legacy_ipc(thread);
        // Task K（NORMAL）：recv 空队列 → waiting 行 = IPC 噪音类，源头抑制。
        if !crate::mmu::mode_normal() {
            putstr("[sos-kernel] IPC: ");
            putstr(proc::name(cur_process));
            putstr(" recv: empty queue -> WaitingLegacyIpc (Thread skipped by scheduler)\n");
        }
        return RecvOutcome::Blocked;
    };
    // E6 归因（D34）：排空路径每回收一条消息打印归因行——该槽被接收方
    // 释放复用，消耗归因于初始发送者（调用链开销归因语义）。
    proc::pool_usage_dec(msg.sender as usize);
    // Task K（NORMAL）：归因行与 recv 成功行 = IPC 噪音类，源头抑制。
    if !crate::mmu::mode_normal() {
        putstr("[sos-kernel] IPC pool reclaimed: slots freed for ");
        putstr(proc::name(cur_process));
        putstr(" (attributed to sender ");
        putstr(proc::name(msg.sender as usize));
        putstr(", usage ");
        putstr(crate::console::putdec_str(proc::pool_usage(
            msg.sender as usize,
        )));
        putstr(")\n");
        putstr("[sos-kernel] IPC: ");
        putstr(proc::name(cur_process));
        putstr(" recv <- message from ");
        putstr(proc::name(msg.sender as usize));
        putstr(" (magic ");
        puthex(payload_magic(&msg) as usize);
        putstr(")\n");
    }
    write_user(msg_ptr, &msg);
    proc::thread_frame_mut(thread).regs[10] = Error::Success as usize;
    RecvOutcome::Ok
}
