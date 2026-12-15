//! 微内核静态流式环形管道（`MAX_PIPES = 8 × 4 KiB = 32 KiB`，零堆分配）。
//!
//! 生产者与消费者真正并发运行（支持同进程多线程读写，按 `tid` 精准阻塞/唤醒）：
//! - 环空且写端存活时读者线程进入 `BlockedPipeRead`（零忙等）；
//! - 环满且读端存活时写者线程进入 `BlockedPipeWrite`（真实背压）；
//! - 写端关闭/退出且环已排空时读者收到 `0`（EOF）；
//! - 读端关闭/退出时写者收到 `Error::BrokenPipe`；
//! - `proc::exit_process(pid)` 无条件调用 [`on_process_exit`]，崩溃或 `Ctrl-C`/`kill` 永不死锁下游。

use core::cell::UnsafeCell;

use shared::{Error, MAX_PIPES, PIPE_BUF_SIZE, PIPE_END_READ, PIPE_END_WRITE};

use crate::csr;
use crate::mmu::{self, PAGE_SIZE};
use crate::proc::{self, IDLE_PID};

#[derive(Clone, Copy)]
struct KernelPipe {
    in_use: bool,
    buf: [u8; PIPE_BUF_SIZE],
    head: usize,
    tail: usize,
    len: usize,
    reader_pid: u8,
    writer_pid: u8,
    reader_gen: u16,
    writer_gen: u16,
    blocked_reader_tid: u8,
    blocked_writer_tid: u8,
}

impl KernelPipe {
    const EMPTY: Self = Self {
        in_use: false,
        buf: [0; PIPE_BUF_SIZE],
        head: 0,
        tail: 0,
        len: 0,
        reader_pid: 0,
        writer_pid: 0,
        reader_gen: 0,
        writer_gen: 0,
        blocked_reader_tid: 0,
        blocked_writer_tid: 0,
    };

    #[inline]
    fn reset_slot(&mut self) {
        self.in_use = false;
        self.head = 0;
        self.tail = 0;
        self.len = 0;
        self.reader_pid = 0;
        self.writer_pid = 0;
        self.reader_gen = 0;
        self.writer_gen = 0;
        self.blocked_reader_tid = 0;
        self.blocked_writer_tid = 0;
    }

    #[inline]
    fn maybe_free(&mut self) {
        if self.reader_pid == 0 && self.writer_pid == 0 {
            self.reset_slot();
        }
    }
}

struct PipeTable(UnsafeCell<[KernelPipe; MAX_PIPES]>);
unsafe impl Sync for PipeTable {}

static PIPES: PipeTable = PipeTable(UnsafeCell::new([KernelPipe::EMPTY; MAX_PIPES]));

pub enum PipeIoOutcome {
    Done(Error, usize),
    BlockedRead,
    BlockedWrite,
}

pub fn init() {
    unsafe {
        let pipes = &mut *PIPES.0.get();
        for p in pipes.iter_mut() {
            p.reset_slot();
        }
    }
}

#[inline]
unsafe fn pipe_mut(pipe_id: usize) -> Option<&'static mut KernelPipe> {
    if pipe_id == 0 || pipe_id > MAX_PIPES {
        return None;
    }
    let p = &mut (&mut *PIPES.0.get())[pipe_id - 1];
    p.in_use.then_some(p)
}

#[inline]
unsafe fn with_sum<R>(f: impl FnOnce() -> R) -> R {
    const SSTATUS_SUM: usize = 1 << 18;
    csr::write_sstatus(csr::read_sstatus() | SSTATUS_SUM);
    let r = f();
    csr::write_sstatus(csr::read_sstatus() & !SSTATUS_SUM);
    r
}

/// 创建内核流式管道（仅持 `KCAP_PROC` 根服务可调），绑定 `(reader_pid, writer_pid)` 并返回 `1..=MAX_PIPES`。
pub fn create(reader_pid: usize, writer_pid: usize) -> Result<usize, Error> {
    if reader_pid == IDLE_PID
        || writer_pid == IDLE_PID
        || reader_pid == writer_pid
        || !proc::is_alive(reader_pid)
        || !proc::is_alive(writer_pid)
    {
        return Err(Error::InvalidPid);
    }
    let rgen = proc::generation(reader_pid);
    let wgen = proc::generation(writer_pid);
    unsafe {
        let pipes = &mut *PIPES.0.get();
        let Some((idx, slot)) = pipes.iter_mut().enumerate().find(|(_, p)| !p.in_use) else {
            return Err(Error::NoFreeSlot);
        };
        slot.reset_slot();
        slot.in_use = true;
        slot.reader_pid = reader_pid as u8;
        slot.writer_pid = writer_pid as u8;
        slot.reader_gen = rgen;
        slot.writer_gen = wgen;
        Ok(idx + 1)
    }
}

/// 从管道环读取最多 `max_len` 字节至用户态 `buf_va`。
pub fn read(cur_tid: usize, cur_pid: usize, pipe_id: usize, buf_va: usize, max_len: usize) -> PipeIoOutcome {
    let Some(pipe) = (unsafe { pipe_mut(pipe_id) }) else {
        return PipeIoOutcome::Done(Error::InvalidArg, 0);
    };
    if pipe.reader_pid as usize != cur_pid || pipe.reader_gen != proc::generation(cur_pid) {
        return PipeIoOutcome::Done(Error::CapDenied, 0);
    }
    if max_len == 0 {
        return PipeIoOutcome::Done(Error::Success, 0);
    }
    if pipe.len == 0 {
        if pipe.writer_pid == 0 {
            return PipeIoOutcome::Done(Error::Success, 0);
        }
        if mmu::translate_user_write(cur_pid, buf_va).is_none() {
            return PipeIoOutcome::Done(Error::InvalidArg, 0);
        }
        pipe.blocked_reader_tid = cur_tid as u8;
        let wp = pipe.writer_pid as usize;
        if wp != IDLE_PID && proc::is_alive(wp) {
            proc::donate_attention_to_proc(cur_tid, wp);
        }
        return PipeIoOutcome::BlockedRead;
    }

    let take = max_len.min(pipe.len);
    let Some(end_incl) = buf_va.checked_add(take - 1) else {
        return PipeIoOutcome::Done(Error::InvalidArg, 0);
    };
    let first_page_rem = PAGE_SIZE - (buf_va & (PAGE_SIZE - 1));
    let n0 = take.min(first_page_rem);
    let n1 = take - n0;
    let Some(gpa0) = mmu::translate_user_write(cur_pid, buf_va) else {
        return PipeIoOutcome::Done(Error::InvalidArg, 0);
    };
    let gpa1 = if n1 > 0 {
        let next_va = (end_incl) & !(PAGE_SIZE - 1);
        let Some(g) = mmu::translate_user_write(cur_pid, next_va) else {
            return PipeIoOutcome::Done(Error::InvalidArg, 0);
        };
        g
    } else {
        0
    };

    copy_from_ring(pipe, gpa0, n0);
    if n1 > 0 {
        copy_from_ring(pipe, gpa1, n1);
    }

    if pipe.blocked_writer_tid != 0 {
        let wt = pipe.blocked_writer_tid as usize;
        pipe.blocked_writer_tid = 0;
        proc::wake_pipe_writer_tid(wt);
    }
    PipeIoOutcome::Done(Error::Success, take)
}

/// 向管道环写入最多 `len` 字节（源地址为用户态 `buf_va`）。
pub fn write(cur_tid: usize, cur_pid: usize, pipe_id: usize, buf_va: usize, len: usize) -> PipeIoOutcome {
    let Some(pipe) = (unsafe { pipe_mut(pipe_id) }) else {
        return PipeIoOutcome::Done(Error::InvalidArg, 0);
    };
    if pipe.writer_pid as usize != cur_pid || pipe.writer_gen != proc::generation(cur_pid) {
        return PipeIoOutcome::Done(Error::CapDenied, 0);
    }
    if pipe.reader_pid == 0 {
        return PipeIoOutcome::Done(Error::BrokenPipe, 0);
    }
    if len == 0 {
        return PipeIoOutcome::Done(Error::Success, 0);
    }
    let space = PIPE_BUF_SIZE - pipe.len;
    if space == 0 {
        if mmu::translate_user(cur_pid, buf_va).is_none() {
            return PipeIoOutcome::Done(Error::InvalidArg, 0);
        }
        pipe.blocked_writer_tid = cur_tid as u8;
        let rp = pipe.reader_pid as usize;
        if rp != IDLE_PID && proc::is_alive(rp) {
            proc::donate_attention_to_proc(cur_tid, rp);
        }
        return PipeIoOutcome::BlockedWrite;
    }

    let take = len.min(space);
    let Some(end_incl) = buf_va.checked_add(take - 1) else {
        return PipeIoOutcome::Done(Error::InvalidArg, 0);
    };
    let first_page_rem = PAGE_SIZE - (buf_va & (PAGE_SIZE - 1));
    let n0 = take.min(first_page_rem);
    let n1 = take - n0;
    let Some(gpa0) = mmu::translate_user(cur_pid, buf_va) else {
        return PipeIoOutcome::Done(Error::InvalidArg, 0);
    };
    let gpa1 = if n1 > 0 {
        let next_va = end_incl & !(PAGE_SIZE - 1);
        let Some(g) = mmu::translate_user(cur_pid, next_va) else {
            return PipeIoOutcome::Done(Error::InvalidArg, 0);
        };
        g
    } else {
        0
    };

    copy_to_ring(pipe, gpa0, n0);
    if n1 > 0 {
        copy_to_ring(pipe, gpa1, n1);
    }

    if pipe.blocked_reader_tid != 0 {
        let rt = pipe.blocked_reader_tid as usize;
        pipe.blocked_reader_tid = 0;
        proc::wake_pipe_reader_tid(rt);
    }
    PipeIoOutcome::Done(Error::Success, take)
}

/// 关闭管道的一端，唤醒阻塞对端并在两端均关闭时释放槽位。
pub fn close(cur_pid: usize, pipe_id: usize, end: u32, is_priv: bool) -> Error {
    let Some(pipe) = (unsafe { pipe_mut(pipe_id) }) else {
        return Error::InvalidArg;
    };
    match end {
        PIPE_END_READ => {
            let owns = pipe.reader_pid as usize == cur_pid && pipe.reader_gen == proc::generation(cur_pid);
            if !owns && !is_priv {
                return Error::CapDenied;
            }
            pipe.reader_pid = 0;
            pipe.reader_gen = 0;
            if pipe.blocked_reader_tid != 0 {
                let rt = pipe.blocked_reader_tid as usize;
                pipe.blocked_reader_tid = 0;
                proc::wake_pipe_reader_tid(rt);
            }
            if pipe.blocked_writer_tid != 0 {
                let wt = pipe.blocked_writer_tid as usize;
                pipe.blocked_writer_tid = 0;
                proc::wake_pipe_writer_tid(wt);
            }
            pipe.maybe_free();
            Error::Success
        }
        PIPE_END_WRITE => {
            let owns = pipe.writer_pid as usize == cur_pid && pipe.writer_gen == proc::generation(cur_pid);
            if !owns && !is_priv {
                return Error::CapDenied;
            }
            pipe.writer_pid = 0;
            pipe.writer_gen = 0;
            if pipe.blocked_writer_tid != 0 {
                let wt = pipe.blocked_writer_tid as usize;
                pipe.blocked_writer_tid = 0;
                proc::wake_pipe_writer_tid(wt);
            }
            if pipe.blocked_reader_tid != 0 {
                let rt = pipe.blocked_reader_tid as usize;
                pipe.blocked_reader_tid = 0;
                proc::wake_pipe_reader_tid(rt);
            }
            pipe.maybe_free();
            Error::Success
        }
        _ => Error::InvalidArg,
    }
}

/// 单子线程退出钩子：清理其可能在管道上的阻塞槽位。
pub fn on_thread_exit(tid: usize) {
    if tid == proc::IDLE_TID {
        return;
    }
    unsafe {
        let pipes = &mut *PIPES.0.get();
        for pipe in pipes.iter_mut() {
            if !pipe.in_use {
                continue;
            }
            if pipe.blocked_reader_tid as usize == tid {
                pipe.blocked_reader_tid = 0;
            }
            if pipe.blocked_writer_tid as usize == tid {
                pipe.blocked_writer_tid = 0;
            }
        }
    }
}

/// 进程退出/崩溃/中止钩子：无条件剥离 `pid` 持有的全部管道读写端并唤醒阻塞对端。
pub fn on_process_exit(pid: usize) {
    if pid == IDLE_PID {
        return;
    }
    unsafe {
        let pipes = &mut *PIPES.0.get();
        for pipe in pipes.iter_mut() {
            if !pipe.in_use {
                continue;
            }
            if pipe.reader_pid as usize == pid {
                pipe.reader_pid = 0;
                pipe.reader_gen = 0;
                pipe.blocked_reader_tid = 0;
                if pipe.blocked_writer_tid != 0 {
                    let wt = pipe.blocked_writer_tid as usize;
                    pipe.blocked_writer_tid = 0;
                    proc::wake_pipe_writer_tid(wt);
                }
            }
            if pipe.writer_pid as usize == pid {
                pipe.writer_pid = 0;
                pipe.writer_gen = 0;
                pipe.blocked_writer_tid = 0;
                if pipe.blocked_reader_tid != 0 {
                    let rt = pipe.blocked_reader_tid as usize;
                    pipe.blocked_reader_tid = 0;
                    proc::wake_pipe_reader_tid(rt);
                }
            }
            pipe.maybe_free();
        }
    }
}

fn copy_from_ring(pipe: &mut KernelPipe, dst_gpa: usize, len: usize) {
    let first = len.min(PIPE_BUF_SIZE - pipe.head);
    unsafe {
        core::ptr::copy_nonoverlapping(
            pipe.buf.as_ptr().add(pipe.head),
            dst_gpa as *mut u8,
            first,
        );
        if first < len {
            core::ptr::copy_nonoverlapping(
                pipe.buf.as_ptr(),
                (dst_gpa + first) as *mut u8,
                len - first,
            );
        }
    }
    pipe.head = (pipe.head + len) % PIPE_BUF_SIZE;
    pipe.len -= len;
}

fn copy_to_ring(pipe: &mut KernelPipe, src_gpa: usize, len: usize) {
    let first = len.min(PIPE_BUF_SIZE - pipe.tail);
    unsafe {
        with_sum(|| {
            core::ptr::copy_nonoverlapping(
                src_gpa as *const u8,
                pipe.buf.as_mut_ptr().add(pipe.tail),
                first,
            );
            if first < len {
                core::ptr::copy_nonoverlapping(
                    (src_gpa + first) as *const u8,
                    pipe.buf.as_mut_ptr(),
                    len - first,
                );
            }
        });
    }
    pipe.tail = (pipe.tail + len) % PIPE_BUF_SIZE;
    pipe.len += len;
}
