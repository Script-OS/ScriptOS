//! 进程容器（`Process`）、抢占式执行流线程表（`Thread`）、共享内核陷入栈、弹性 IPC 队列池、
//! 物理地址索引 `Futex` 等待表与进程/线程两级注意力 `vtime` 调度队列（`ADR-T10`）。
//!
//! 槽位约定：
//! - `pid = 0` / `tid = 0`：内核管理的最小 VU idle 上下文（仅在无任何活跃用户线程可运行时调度，不接收普通 IPC）；
//! - `pid = 1..MAX_PROCS`：地址空间、能力句柄、消息队列与死亡观察的隔离容器；
//! - `tid = 1..MAX_THREADS`：共享所属 `pid` 地址空间与能力边界的 CPU 调度执行流（携带独立 `TrapFrame`、`tp` TLS、`SchedState` 与 `IsaTag`）。

use core::cell::UnsafeCell;

use shared::sched::{self, SchedState};
use shared::{
    pack_tref, unpack_tref, Error, Message, ThreadInfoSnap, FAULT_ACTION_KILL,
    FAULT_ACTION_RESUME, FUTEX_WAIT_WOKEN, HANDLE_RIGHTS_ALL, HANDLE_RIGHT_GRANT,
    HANDLE_RIGHT_SEND, ISA_TAG_MAX, ISA_TAG_RV64GC, MAX_THREADS, MAX_THREADS_PER_PROC,
    THREAD_CTL_GET_INFO, THREAD_CTL_SET_ISA, THREAD_CTL_SET_WEIGHT, THREAD_FLAGS_ALL,
    THREAD_FLAG_CLEAR_TID, THREAD_FLAG_DETACHED, WATCH_OP_CLEAR, WATCH_OP_REGISTER,
    WEIGHT_PROC_FG, WEIGHT_PROC_MAX, WEIGHT_PROC_MIN,
};

use crate::console::{klog_dec, klog_str};
use crate::csr;
use crate::mmu;

pub const MAX_PROCS: usize = shared::MAX_PROCS;
pub const IDLE_PID: usize = 0;
pub const IDLE_TID: usize = 0;
pub const MAX_HANDLES: usize = 16;

pub const IPC_QUEUE_INIT_CAP: usize = 4;
pub const MAX_QUEUE_CAP: usize = 32;
pub const PRE_EXPAND_MIN_CAP: usize = 8;
pub const IPC_POOL_TOTAL: usize = 512;

/// Run-to-Completion 微内核共享陷入栈（S 态绝不跨 `sret` 睡眠挂起，相比每进程独立 8 KiB 内核栈净省 >215 KiB `.bss`）。
const TRAP_STACK_SIZE: usize = 16384;
pub const WATCHER_NONE: u8 = u8::MAX;
const TID_NONE: u8 = u8::MAX;

/// 微内核根能力位掩码（仅授予引导阶段启动的根服务；运行期新建进程恒为 0）。
pub const KCAP_PROC: u8 = 1 << 0;
pub const KCAP_MAP: u8 = 1 << 1;
pub const KCAP_DEV_MAP: u8 = 1 << 2;
pub const KCAP_MINT_GRANT: u8 = 1 << 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ThreadState {
    Vacant = 0,
    Ready = 1,
    Running = 2,
    WaitingIpc = 3,
    Suspended = 4,
    Faulted = 5,
    BlockedPipeRead = 6,
    BlockedPipeWrite = 7,
    BlockedIrq = 8,
    BlockedFutex = 9,
    BlockedJoin = 10,
    Zombie = 11,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IrqWaitOutcome {
    Ready,
    Blocked,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FutexWaitOutcome {
    Mismatch,
    Blocked,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThreadJoinOutcome {
    Joined(u32),
    Blocked,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ThreadExitOutcome {
    SwitchNext,
    ProcessExited,
}

/// 零分配进程级内核遥测计数（S3：跨同进程所有线程聚合，通过 `SYSCALL_PROC_METRICS` 向持 `KCAP_PROC` 的根服务暴露）。
#[derive(Clone, Copy, Default)]
pub struct ProcMetrics {
    pub ipc_sent: u64,
    pub ipc_recv: u64,
    pub ipc_bytes: u64,
    pub syscalls: u64,
    pub page_faults: u64,
}

impl ProcMetrics {
    pub const ZERO: Self = Self {
        ipc_sent: 0,
        ipc_recv: 0,
        ipc_bytes: 0,
        syscalls: 0,
        page_faults: 0,
    };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FaultReplyOutcome {
    Resumed,
    Kill(usize),
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct TrapFrame {
    pub regs: [usize; 32],
    pub sepc: usize,
}

const _: () = {
    assert!(core::mem::offset_of!(TrapFrame, regs) == 0);
    assert!(core::mem::offset_of!(TrapFrame, sepc) == 0x100);
};

impl TrapFrame {
    pub const fn new() -> Self {
        Self {
            regs: [0; 32],
            sepc: 0,
        }
    }
}

#[derive(Clone, Copy)]
#[repr(C)]
pub struct MessageQueue {
    pub slots: [usize; MAX_QUEUE_CAP],
    pub head: usize,
    pub count: usize,
    pub cap: usize,
}

impl MessageQueue {
    pub const fn new() -> Self {
        Self {
            slots: [usize::MAX; MAX_QUEUE_CAP],
            head: 0,
            count: 0,
            cap: 0,
        }
    }

    pub fn is_full(&self) -> bool {
        self.count >= self.cap
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn push(&mut self, msg: Message) {
        let idx = (self.head + self.count) % self.cap;
        let slot = self.slots[idx];
        unsafe {
            (&mut *IPC_POOL.0.get())[slot] = msg;
        }
        self.count += 1;
    }

    pub fn pop(&mut self) -> Message {
        let slot = self.slots[self.head];
        self.head = (self.head + 1) % self.cap;
        self.count -= 1;
        unsafe { (&*IPC_POOL.0.get())[slot] }
    }

    pub fn try_grow(&mut self) -> Option<usize> {
        let new_cap = self.cap * 2;
        if new_cap > MAX_QUEUE_CAP {
            return None;
        }
        let mut newslots = [usize::MAX; MAX_QUEUE_CAP];
        if !pool_alloc(self.cap, &mut newslots) {
            return None;
        }
        let cap = self.cap;
        let mut ordered = [usize::MAX; MAX_QUEUE_CAP];
        for (i, item) in ordered.iter_mut().enumerate().take(cap) {
            *item = self.slots[(self.head + i) % cap];
        }
        self.slots[..cap].copy_from_slice(&ordered[..cap]);
        self.head = 0;
        self.slots[cap..new_cap].copy_from_slice(&newslots[..cap]);
        self.cap = new_cap;
        Some(new_cap)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(C)]
pub struct CapHandle {
    pub target_pid: u8,
    pub rights: u8,
    /// 目标进程创建时的代数（`0` 表示空闲句柄槽）。
    pub generation: u16,
}

impl CapHandle {
    pub const VACANT: Self = Self {
        target_pid: 0,
        rights: 0,
        generation: 0,
    };
}

/// 资源与安全隔离容器（`Process`）：持有页表、能力句柄、消息队列、死亡观察者与遥测。
#[derive(Clone, Copy)]
pub struct Process {
    pub alive: bool,
    pub kernel_caps: u8,
    pub generation: u16,
    pub main_tid: u8,
    pub live_threads: u8,
    pub tcb_slots: u8,
    pub watcher: u8,
    pub base_weight: u32,
    pub queue: MessageQueue,
    pub handles: [CapHandle; MAX_HANDLES],
    pub pool_attributed: usize,
    pub metrics: ProcMetrics,
}

impl Process {
    const fn vacant() -> Self {
        Self {
            alive: false,
            kernel_caps: 0,
            generation: 0,
            main_tid: 0,
            live_threads: 0,
            tcb_slots: 0,
            watcher: WATCHER_NONE,
            base_weight: 0,
            queue: MessageQueue::new(),
            handles: [CapHandle::VACANT; MAX_HANDLES],
            pool_attributed: 0,
            metrics: ProcMetrics::ZERO,
        }
    }
}

/// CPU 调度与寄存器执行流实体（`Thread`）。
#[derive(Clone, Copy)]
pub struct Thread {
    pub state: ThreadState,
    pub pid: u8,
    pub isa_tag: u8,
    pub detached: bool,
    pub join_waiter: u8,
    pub tid_gen: u16,
    pub exit_code: u32,
    pub frame: TrapFrame,
    pub sched: SchedState,
    /// `SYSCALL_YIELD(a0 > 0)` / `IRQ_OP_WAIT` / `FUTEX_OP_WAIT` 空闲等待截止时刻（0 表示无超时或立即可运行）。
    pub sleep_until: u64,
    /// `BlockedFutex` 时等待的 4 字节对齐物理地址 `GPA`（0 表示未阻塞于 Futex）。
    pub futex_gpa: usize,
    /// 阻塞入队单调序号（同权重下保证 IPC / Futex 严格 FIFO 公平唤醒）。
    pub wait_seq: u64,
    /// `THREAD_FLAG_CLEAR_TID` 注册的用户态 `u32` 虚址（线程退出时清零并触发一次 `futex_wake(1)`）。
    pub clear_tid_va: usize,
}

impl Thread {
    const fn vacant() -> Self {
        Self {
            state: ThreadState::Vacant,
            pid: 0,
            isa_tag: ISA_TAG_RV64GC,
            detached: false,
            join_waiter: TID_NONE,
            tid_gen: 0,
            exit_code: 0,
            frame: TrapFrame::new(),
            sched: SchedState::VACANT,
            sleep_until: 0,
            futex_gpa: 0,
            wait_seq: 0,
            clear_tid_va: 0,
        }
    }
}

struct Procs(UnsafeCell<[Process; MAX_PROCS]>);
unsafe impl Sync for Procs {}
static PROCS: Procs = Procs(UnsafeCell::new([Process::vacant(); MAX_PROCS]));

struct Threads(UnsafeCell<[Thread; MAX_THREADS]>);
unsafe impl Sync for Threads {}
static THREADS: Threads = Threads(UnsafeCell::new([Thread::vacant(); MAX_THREADS]));

#[repr(align(16))]
struct TrapStack(UnsafeCell<[u8; TRAP_STACK_SIZE]>);
unsafe impl Sync for TrapStack {}
static TRAP_STACK: TrapStack = TrapStack(UnsafeCell::new([0; TRAP_STACK_SIZE]));

struct IpcPool(UnsafeCell<[Message; IPC_POOL_TOTAL]>);
unsafe impl Sync for IpcPool {}
static IPC_POOL: IpcPool = IpcPool(UnsafeCell::new([Message::new(); IPC_POOL_TOTAL]));

struct PoolUsed(UnsafeCell<[bool; IPC_POOL_TOTAL]>);
unsafe impl Sync for PoolUsed {}
static POOL_USED: PoolUsed = PoolUsed(UnsafeCell::new([false; IPC_POOL_TOTAL]));

static mut CURRENT_TID: usize = IDLE_TID;
static mut GLOBAL_MIN_VTIME: u64 = 0;
static mut NEXT_WAIT_SEQ: u64 = 1;
static mut IRQ_OWNER: [u8; shared::MAX_IRQS] = [0; shared::MAX_IRQS];
static mut IRQ_PENDING: u64 = 0;
static mut WAIT_IRQ_TID: [u8; MAX_THREADS] = [0; MAX_THREADS];

/// 供 `entry.S` 读取的三个当前执行上下文投影。
#[no_mangle]
#[used]
pub static mut CURRENT_CTX: usize = 0;

#[no_mangle]
#[used]
pub static mut CURRENT_ADDRESS_SPACE_SATP: usize = 0;

#[no_mangle]
#[used]
pub static mut CURRENT_KERNEL_STACK_TOP: usize = 0;

#[inline]
unsafe fn proc_ptr(pid: usize) -> *const Process {
    (PROCS.0.get() as *const Process).add(pid)
}

#[inline]
unsafe fn proc_ptr_mut(pid: usize) -> *mut Process {
    (PROCS.0.get() as *mut Process).add(pid)
}

#[inline]
unsafe fn thread_ptr(tid: usize) -> *const Thread {
    (THREADS.0.get() as *const Thread).add(tid)
}

#[inline]
unsafe fn thread_ptr_mut(tid: usize) -> *mut Thread {
    (THREADS.0.get() as *mut Thread).add(tid)
}

#[inline]
unsafe fn alloc_wait_seq() -> u64 {
    let s = NEXT_WAIT_SEQ;
    NEXT_WAIT_SEQ = NEXT_WAIT_SEQ.wrapping_add(1);
    s
}

#[inline]
unsafe fn reset_tcb_preserving_gen(tid: usize) {
    let t = thread_ptr_mut(tid);
    let gen = (*t).tid_gen;
    t.write(Thread::vacant());
    (*t).tid_gen = gen;
}

pub fn init() {
    unsafe {
        for i in 0..MAX_PROCS {
            proc_ptr_mut(i).write(Process::vacant());
        }
        for t in 0..MAX_THREADS {
            thread_ptr_mut(t).write(Thread::vacant());
        }
        *POOL_USED.0.get() = [false; IPC_POOL_TOTAL];
        CURRENT_TID = IDLE_TID;
        GLOBAL_MIN_VTIME = 0;
        NEXT_WAIT_SEQ = 1;
        IRQ_OWNER = [0; shared::MAX_IRQS];
        IRQ_PENDING = 0;
        WAIT_IRQ_TID = [0; MAX_THREADS];
        CURRENT_KERNEL_STACK_TOP = (TRAP_STACK.0.get() as usize) + TRAP_STACK_SIZE;
    }
}

#[inline]
fn next_generation(prev: u16) -> u16 {
    let next = prev.wrapping_add(1);
    if next == 0 { 1 } else { next }
}

pub fn init_idle(idle_gpa: usize, idle_va: usize) {
    unsafe {
        mmu::init_proc_root(IDLE_PID);
        let w = sched::default_base_weight(IDLE_PID);
        let p = proc_ptr_mut(IDLE_PID);
        p.write(Process::vacant());
        (*p).alive = true;
        (*p).generation = 1;
        (*p).main_tid = IDLE_TID as u8;
        (*p).live_threads = 1;
        (*p).tcb_slots = 1;
        (*p).base_weight = w;

        let t = thread_ptr_mut(IDLE_TID);
        t.write(Thread::vacant());
        (*t).state = ThreadState::Ready;
        (*t).pid = IDLE_PID as u8;
        (*t).tid_gen = 1;
        (*t).sched = SchedState::new(w, 0);
        (*t).frame.sepc = idle_va;

        // 只读+可执行单页 4KiB W^X 映射（R=1, X=4 => PAGE_PERM_RX），无需占用整块 2MiB 大页
        let err = mmu::map_page(IDLE_PID, idle_va, idle_gpa, shared::PAGE_PERM_RX, false);
        assert!(err == Error::Success, "idle map_page failed");
    }
}

pub fn set_kernel_caps(pid: usize, caps: u8) {
    if pid != IDLE_PID && is_alive(pid) {
        unsafe {
            (*proc_ptr_mut(pid)).kernel_caps = caps;
        }
    }
}

pub fn has_kernel_cap(pid: usize, cap: u8) -> bool {
    cap != 0
        && pid != IDLE_PID
        && is_alive(pid)
        && unsafe { ((*proc_ptr(pid)).kernel_caps & cap) == cap }
}

#[inline]
pub fn current_tid() -> usize {
    unsafe { CURRENT_TID }
}

#[inline]
pub fn current_pid() -> usize {
    unsafe { (*thread_ptr(CURRENT_TID)).pid as usize }
}

#[inline]
pub fn pid_of_tid(tid: usize) -> usize {
    if tid >= MAX_THREADS {
        return IDLE_PID;
    }
    unsafe { (*thread_ptr(tid)).pid as usize }
}

#[inline]
pub fn is_thread_live(tid: usize) -> bool {
    tid < MAX_THREADS
        && unsafe {
            !matches!(
                (*thread_ptr(tid)).state,
                ThreadState::Vacant | ThreadState::Zombie
            )
        }
}

pub fn is_alive(pid: usize) -> bool {
    pid < MAX_PROCS && unsafe { (*proc_ptr(pid)).alive }
}

pub fn has_live_user_processes() -> bool {
    (1..MAX_PROCS).any(is_alive)
}

#[inline]
pub fn main_tid_of(pid: usize) -> usize {
    if !is_alive(pid) {
        return IDLE_TID;
    }
    unsafe { (*proc_ptr(pid)).main_tid as usize }
}

pub fn generation(pid: usize) -> u16 {
    if !is_alive(pid) {
        return 0;
    }
    unsafe { (*proc_ptr(pid)).generation }
}

pub fn base_weight(pid: usize) -> u32 {
    if !is_alive(pid) {
        return 0;
    }
    unsafe { (*proc_ptr(pid)).base_weight }
}

/// 查询或调节目标进程注意力权重（`weight == 0` 仅查询生效权重；`1..=10_000` 设置基础权重并同步进程内线程权重上限）。
pub fn set_or_query_attention(pid: usize, weight: usize) -> Result<usize, Error> {
    if pid == IDLE_PID || !is_alive(pid) {
        return Err(Error::InvalidPid);
    }
    if weight == 0 {
        unsafe {
            let mut best = 0u32;
            for tid in 1..MAX_THREADS {
                let t = thread_ptr(tid);
                if (*t).pid as usize == pid
                    && !matches!((*t).state, ThreadState::Vacant | ThreadState::Zombie)
                {
                    best = best.max((*t).sched.effective_weight());
                }
            }
            if best == 0 {
                best = (*proc_ptr(pid)).base_weight;
            }
            return Ok(best as usize);
        }
    }
    if !(WEIGHT_PROC_MIN as usize..=WEIGHT_PROC_MAX as usize).contains(&weight) {
        return Err(Error::InvalidArg);
    }
    let new_w = weight as u32;
    unsafe {
        let p = proc_ptr_mut(pid);
        let old_w = (*p).base_weight;
        (*p).base_weight = new_w;
        let mut best = new_w;
        for tid in 1..MAX_THREADS {
            let t = thread_ptr_mut(tid);
            if (*t).pid as usize == pid
                && !matches!((*t).state, ThreadState::Vacant | ThreadState::Zombie)
            {
                if (*t).sched.base_weight == old_w || (*t).sched.base_weight > new_w {
                    (*t).sched.set_base_weight(new_w);
                }
                best = best.max((*t).sched.effective_weight());
            }
        }
        Ok(best as usize)
    }
}

/// 离核记账：将当前时间片已耗 ticks 按生效权重累加到当前线程 `vtime` 与 `sum_exec_ticks`。
pub fn charge_running_tid(tid: usize, now: u64, force_min_step: bool) {
    if tid != IDLE_TID && is_thread_live(tid) {
        unsafe {
            (*thread_ptr_mut(tid)).sched.charge(now, force_min_step);
        }
    }
}

/// 同步 IPC / 管道注意力继承：将 `sender_tid` 的生效权重瞬态捐赠给 `receiver_tid`（或目标进程代表线程），消除优先级反转。
pub fn donate_attention_tid(sender_tid: usize, receiver_tid: usize) {
    if sender_tid == IDLE_TID || receiver_tid == IDLE_TID || sender_tid == receiver_tid {
        return;
    }
    if !is_thread_live(sender_tid) || !is_thread_live(receiver_tid) {
        return;
    }
    unsafe {
        let s = thread_ptr(sender_tid);
        let sender_eff = (*s).sched.effective_weight();
        let sender_vtime = (*s).sched.vtime;
        let min_v = GLOBAL_MIN_VTIME;
        (*thread_ptr_mut(receiver_tid))
            .sched
            .inherit_from(sender_eff, sender_vtime, min_v);
    }
}

pub fn donate_attention_to_proc(sender_tid: usize, receiver_pid: usize) {
    if sender_tid == IDLE_TID || receiver_pid == IDLE_PID || !is_alive(receiver_pid) {
        return;
    }
    let mtid = main_tid_of(receiver_pid);
    if mtid != IDLE_TID && is_thread_live(mtid) {
        donate_attention_tid(sender_tid, mtid);
    }
}

pub unsafe fn proc_mut(pid: usize) -> &'static mut Process {
    &mut *proc_ptr_mut(pid)
}

pub unsafe fn thread_frame_mut(tid: usize) -> &'static mut TrapFrame {
    &mut (*thread_ptr_mut(tid)).frame
}

pub fn make_ready_tid(tid: usize) {
    if tid < MAX_THREADS {
        unsafe {
            let t = thread_ptr_mut(tid);
            if (*t).state == ThreadState::Running {
                (*t).state = ThreadState::Ready;
            }
        }
    }
}

pub fn mark_waiting_ipc_tid(tid: usize) {
    unsafe {
        let t = thread_ptr_mut(tid);
        (*t).state = ThreadState::WaitingIpc;
        (*t).wait_seq = alloc_wait_seq();
        (*t).sched.on_ipc_block();
    }
}

/// 在目标进程 `pid` 中选取一个正阻塞在 `SYSCALL_IPC_RECV` 的等待线程（高生效权重优先，同权重按 FIFO `wait_seq`）。
pub fn pick_waiting_ipc_tid(pid: usize) -> Option<usize> {
    if pid == IDLE_PID || !is_alive(pid) {
        return None;
    }
    unsafe {
        let mut best: Option<(usize, u32, u64)> = None;
        for tid in 1..MAX_THREADS {
            let t = thread_ptr(tid);
            if (*t).pid as usize == pid && (*t).state == ThreadState::WaitingIpc {
                let w = (*t).sched.effective_weight();
                let seq = (*t).wait_seq;
                let replace = match best {
                    None => true,
                    Some((_, bw, bseq)) => w > bw || (w == bw && seq < bseq),
                };
                if replace {
                    best = Some((tid, w, seq));
                }
            }
        }
        best.map(|(tid, _, _)| tid)
    }
}

pub fn mark_blocked_pipe_read_tid(tid: usize) {
    unsafe {
        let t = thread_ptr_mut(tid);
        (*t).state = ThreadState::BlockedPipeRead;
        (*t).sched.record_voluntary_switch();
    }
}

pub fn mark_blocked_pipe_write_tid(tid: usize) {
    unsafe {
        let t = thread_ptr_mut(tid);
        (*t).state = ThreadState::BlockedPipeWrite;
        (*t).sched.record_voluntary_switch();
    }
}

pub fn wake_ipc_tid(tid: usize) {
    if tid == IDLE_TID || tid >= MAX_THREADS {
        return;
    }
    unsafe {
        let t = thread_ptr_mut(tid);
        if (*t).state == ThreadState::WaitingIpc {
            (*t).state = ThreadState::Ready;
            (*t).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
        }
        (*t).sleep_until = 0;
    }
}

pub fn wake_pipe_reader_tid(tid: usize) {
    if tid == IDLE_TID || !is_thread_live(tid) {
        return;
    }
    unsafe {
        let t = thread_ptr_mut(tid);
        if (*t).state == ThreadState::BlockedPipeRead {
            (*t).state = ThreadState::Ready;
            (*t).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
        }
        (*t).sleep_until = 0;
    }
}

pub fn wake_pipe_writer_tid(tid: usize) {
    if tid == IDLE_TID || !is_thread_live(tid) {
        return;
    }
    unsafe {
        let t = thread_ptr_mut(tid);
        if (*t).state == ThreadState::BlockedPipeWrite {
            (*t).state = ThreadState::Ready;
            (*t).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
        }
        (*t).sleep_until = 0;
    }
}

pub fn set_sleep_until_tid(tid: usize, deadline: u64) {
    if tid != IDLE_TID && is_thread_live(tid) {
        unsafe {
            let t = thread_ptr_mut(tid);
            (*t).sleep_until = deadline;
            (*t).sched.record_voluntary_switch();
        }
    }
}

pub fn clear_sleep_until_proc(pid: usize) {
    if pid == IDLE_PID || !is_alive(pid) {
        return;
    }
    unsafe {
        for tid in 1..MAX_THREADS {
            let t = thread_ptr_mut(tid);
            if (*t).pid as usize == pid && (*t).state == ThreadState::Ready {
                (*t).sleep_until = 0;
            }
        }
    }
}

pub fn wake_all_sleepers() {
    for tid in 1..MAX_THREADS {
        unsafe {
            let t = thread_ptr_mut(tid);
            if (*t).state == ThreadState::Ready && (*t).sleep_until != 0 {
                (*t).sleep_until = 0;
            }
        }
    }
}

pub fn earliest_sleep_deadline(now: u64) -> Option<u64> {
    let mut min_deadline: Option<u64> = None;
    for tid in 1..MAX_THREADS {
        unsafe {
            let t = thread_ptr(tid);
            if matches!(
                (*t).state,
                ThreadState::Ready | ThreadState::BlockedIrq | ThreadState::BlockedFutex
            ) && (*t).sleep_until != 0
            {
                let dl = (*t).sleep_until.max(now);
                min_deadline = Some(match min_deadline {
                    Some(cur) => cur.min(dl),
                    None => dl,
                });
            }
        }
    }
    min_deadline
}

/// 绑定或解绑外部中断号 `irq`（`1..MAX_IRQS`）至用户态驱动 `owner_pid`（`0` = 解绑）。
pub fn irq_bind(irq: usize, owner_pid: usize) -> Result<bool, Error> {
    if irq == 0 || irq >= shared::MAX_IRQS {
        return Err(Error::InvalidArg);
    }
    unsafe {
        let prev = IRQ_OWNER[irq] as usize;
        if prev != IDLE_PID && prev != owner_pid && prev < MAX_PROCS && is_alive(prev) {
            for tid in 1..MAX_THREADS {
                let t = thread_ptr_mut(tid);
                if (*t).pid as usize == prev
                    && (*t).state == ThreadState::BlockedIrq
                    && WAIT_IRQ_TID[tid] as usize == irq
                {
                    WAIT_IRQ_TID[tid] = 0;
                    (*t).frame.regs[10] = Error::InvalidArg as usize;
                    (*t).frame.regs[11] = 0;
                    (*t).sleep_until = 0;
                    (*t).state = ThreadState::Ready;
                    (*t).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
                }
            }
        }
        if owner_pid == 0 {
            IRQ_OWNER[irq] = 0;
            IRQ_PENDING &= !(1u64 << irq);
            return Ok(false);
        }
        if owner_pid == IDLE_PID || owner_pid >= MAX_PROCS || !is_alive(owner_pid) {
            return Err(Error::InvalidPid);
        }
        IRQ_OWNER[irq] = owner_pid as u8;
        IRQ_PENDING &= !(1u64 << irq);
        Ok(true)
    }
}

#[inline]
pub fn irq_is_owner(irq: usize, pid: usize) -> bool {
    irq > 0
        && irq < shared::MAX_IRQS
        && pid != IDLE_PID
        && unsafe { IRQ_OWNER[irq] as usize == pid }
}

#[inline]
pub fn irq_clear_pending(irq: usize, pid: usize) -> bool {
    if !irq_is_owner(irq, pid) {
        return false;
    }
    unsafe {
        IRQ_PENDING &= !(1u64 << irq);
    }
    true
}

/// 等待当前线程所属进程已绑定的外部中断 `irq`。
pub fn irq_wait(
    tid: usize,
    irq: usize,
    timeout_ticks: u64,
    now: u64,
) -> Result<IrqWaitOutcome, Error> {
    let pid = pid_of_tid(tid);
    if !irq_is_owner(irq, pid) {
        return Err(Error::CapDenied);
    }
    let bit = 1u64 << irq;
    unsafe {
        if (IRQ_PENDING & bit) != 0 {
            IRQ_PENDING &= !bit;
            return Ok(IrqWaitOutcome::Ready);
        }
        let t = thread_ptr_mut(tid);
        WAIT_IRQ_TID[tid] = irq as u8;
        (*t).state = ThreadState::BlockedIrq;
        (*t).sleep_until = if timeout_ticks == 0 {
            0
        } else {
            now.saturating_add(timeout_ticks)
        };
        (*t).sched.record_voluntary_switch();
        Ok(IrqWaitOutcome::Blocked)
    }
}

/// 分发从 HS `WS_OP_IRQ_CONSUME` 取回的 64 位外设中断掩码：唤醒属主驱动进程中等待该 IRQ 的线程或置位 `IRQ_PENDING`。
pub fn on_external_irq_mask(mask: u64) -> bool {
    let mut woke = false;
    let mut rem = mask & !1u64;
    unsafe {
        while rem != 0 {
            let irq = rem.trailing_zeros() as usize;
            rem &= rem - 1;
            if irq >= shared::MAX_IRQS {
                break;
            }
            let owner = IRQ_OWNER[irq] as usize;
            if owner == IDLE_PID || owner >= MAX_PROCS || !is_alive(owner) {
                continue;
            }
            let mut found_tid = None;
            for tid in 1..MAX_THREADS {
                let t = thread_ptr(tid);
                if (*t).pid as usize == owner
                    && (*t).state == ThreadState::BlockedIrq
                    && WAIT_IRQ_TID[tid] as usize == irq
                {
                    found_tid = Some(tid);
                    break;
                }
            }
            if let Some(tid) = found_tid {
                let t = thread_ptr_mut(tid);
                WAIT_IRQ_TID[tid] = 0;
                (*t).frame.regs[10] = Error::Success as usize;
                (*t).frame.regs[11] = 1;
                (*t).sleep_until = 0;
                (*t).state = ThreadState::Ready;
                (*t).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
                woke = true;
            } else {
                IRQ_PENDING |= 1u64 << irq;
            }
        }
    }
    woke
}

// ---------------------------------------------------------------------------
// ADR-T10：线程原语（SPAWN / EXIT / JOIN / SELF / CTL）与物理地址索引 Futex
// ---------------------------------------------------------------------------

#[inline]
unsafe fn read_u32_gpa(gpa: usize) -> u32 {
    const SSTATUS_SUM: usize = 1 << 18;
    csr::write_sstatus(csr::read_sstatus() | SSTATUS_SUM);
    let val = core::ptr::read_volatile(gpa as *const u32);
    csr::write_sstatus(csr::read_sstatus() & !SSTATUS_SUM);
    val
}

pub fn futex_wait(
    cur_tid: usize,
    u32_va: usize,
    expected: u32,
    timeout_ticks: u64,
    now: u64,
) -> Result<FutexWaitOutcome, Error> {
    if cur_tid == IDLE_TID || (u32_va & 3) != 0 {
        return Err(Error::InvalidArg);
    }
    let cur_pid = pid_of_tid(cur_tid);
    let Some(gpa) = mmu::translate_user(cur_pid, u32_va) else {
        return Err(Error::InvalidArg);
    };
    unsafe {
        let actual = read_u32_gpa(gpa);
        if actual != expected {
            return Ok(FutexWaitOutcome::Mismatch);
        }
        let t = thread_ptr_mut(cur_tid);
        (*t).state = ThreadState::BlockedFutex;
        (*t).futex_gpa = gpa;
        (*t).wait_seq = alloc_wait_seq();
        (*t).sleep_until = if timeout_ticks == 0 {
            0
        } else {
            now.saturating_add(timeout_ticks)
        };
        (*t).sched.record_voluntary_switch();
        Ok(FutexWaitOutcome::Blocked)
    }
}

pub fn futex_wake_gpa(gpa: usize, max_wake: usize) -> usize {
    if gpa == 0 || max_wake == 0 {
        return 0;
    }
    let mut woken = 0usize;
    unsafe {
        while woken < max_wake {
            let mut best: Option<(usize, u32, u64)> = None;
            for tid in 1..MAX_THREADS {
                let t = thread_ptr(tid);
                if (*t).state == ThreadState::BlockedFutex && (*t).futex_gpa == gpa {
                    let w = (*t).sched.effective_weight();
                    let seq = (*t).wait_seq;
                    let replace = match best {
                        None => true,
                        Some((_, bw, bseq)) => w > bw || (w == bw && seq < bseq),
                    };
                    if replace {
                        best = Some((tid, w, seq));
                    }
                }
            }
            let Some((tid, _, _)) = best else {
                break;
            };
            let t = thread_ptr_mut(tid);
            (*t).futex_gpa = 0;
            (*t).sleep_until = 0;
            (*t).frame.regs[10] = Error::Success as usize;
            (*t).frame.regs[11] = FUTEX_WAIT_WOKEN;
            (*t).state = ThreadState::Ready;
            (*t).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
            woken += 1;
        }
    }
    woken
}

pub fn futex_wake(cur_pid: usize, u32_va: usize, max_wake: usize) -> Result<usize, Error> {
    if (u32_va & 3) != 0 {
        return Err(Error::InvalidArg);
    }
    let Some(gpa) = mmu::translate_user(cur_pid, u32_va) else {
        return Err(Error::InvalidArg);
    };
    Ok(futex_wake_gpa(gpa, max_wake))
}

pub fn futex_requeue(
    cur_pid: usize,
    src_va: usize,
    dst_va: usize,
    wake_n: usize,
    move_n: usize,
) -> Result<usize, Error> {
    if (src_va & 3) != 0 || (dst_va & 3) != 0 {
        return Err(Error::InvalidArg);
    }
    let Some(src_gpa) = mmu::translate_user(cur_pid, src_va) else {
        return Err(Error::InvalidArg);
    };
    let Some(dst_gpa) = mmu::translate_user(cur_pid, dst_va) else {
        return Err(Error::InvalidArg);
    };
    let woken = futex_wake_gpa(src_gpa, wake_n);
    if src_gpa != dst_gpa && move_n > 0 {
        unsafe {
            let mut moved = 0usize;
            while moved < move_n {
                let mut oldest: Option<(usize, u64)> = None;
                for tid in 1..MAX_THREADS {
                    let t = thread_ptr(tid);
                    if (*t).state == ThreadState::BlockedFutex && (*t).futex_gpa == src_gpa {
                        let seq = (*t).wait_seq;
                        if oldest.is_none_or(|(_, oseq)| seq < oseq) {
                            oldest = Some((tid, seq));
                        }
                    }
                }
                let Some((tid, _)) = oldest else {
                    break;
                };
                let t = thread_ptr_mut(tid);
                (*t).futex_gpa = dst_gpa;
                (*t).sleep_until = 0;
                (*t).wait_seq = alloc_wait_seq();
                moved += 1;
            }
        }
    }
    Ok(woken)
}

pub fn thread_self_packed(cur_tid: usize) -> usize {
    unsafe {
        let t = thread_ptr(cur_tid);
        (((*t).pid as usize) << 24) | pack_tref(cur_tid, (*t).tid_gen)
    }
}

pub fn thread_spawn(
    cur_tid: usize,
    entry_va: usize,
    stack_sp: usize,
    tls_tp: usize,
    arg0: usize,
    flags_and_isa: usize,
) -> Result<usize, Error> {
    let cur_pid = pid_of_tid(cur_tid);
    if cur_pid == IDLE_PID || !is_alive(cur_pid) {
        return Err(Error::InvalidPid);
    }
    let flags = flags_and_isa & 0xFF;
    let isa_raw = (flags_and_isa >> 8) & 0xFF;
    if (flags_and_isa >> 16) != 0 || (flags & !THREAD_FLAGS_ALL) != 0 || isa_raw > ISA_TAG_MAX as usize
    {
        return Err(Error::InvalidArg);
    }
    if (entry_va & 1) != 0
        || !(mmu::USER_VBASE..mmu::USER_VEND).contains(&entry_va)
        || mmu::translate_user_exec(cur_pid, entry_va).is_none()
    {
        return Err(Error::InvalidArg);
    }
    if (stack_sp & 0xF) != 0
        || !(mmu::USER_VBASE + 16..=mmu::USER_VEND).contains(&stack_sp)
        || mmu::translate_user_write(cur_pid, stack_sp - 16).is_none()
    {
        return Err(Error::InvalidArg);
    }
    let clear_tid_va = if (flags & THREAD_FLAG_CLEAR_TID) != 0 {
        if tls_tp == 0
            || (tls_tp & 3) != 0
            || mmu::translate_user_write(cur_pid, tls_tp).is_none()
        {
            return Err(Error::InvalidArg);
        }
        tls_tp
    } else {
        0
    };

    unsafe {
        let p = proc_ptr_mut(cur_pid);
        if ((*p).tcb_slots as usize) >= MAX_THREADS_PER_PROC {
            return Err(Error::NoFreeSlot);
        }
        let Some(tid) = (1..MAX_THREADS).find(|&i| (*thread_ptr(i)).state == ThreadState::Vacant)
        else {
            return Err(Error::NoFreeSlot);
        };
        let parent_gp = (*thread_ptr(cur_tid)).frame.regs[3];
        let t = thread_ptr_mut(tid);
        let gen = next_generation((*t).tid_gen);
        t.write(Thread::vacant());
        (*t).state = ThreadState::Ready;
        (*t).pid = cur_pid as u8;
        (*t).isa_tag = isa_raw as u8;
        (*t).detached = (flags & THREAD_FLAG_DETACHED) != 0;
        (*t).join_waiter = TID_NONE;
        (*t).tid_gen = gen;
        (*t).clear_tid_va = clear_tid_va;
        (*t).sched = SchedState::new((*p).base_weight, GLOBAL_MIN_VTIME);
        (*t).frame.sepc = entry_va;
        (*t).frame.regs[2] = stack_sp;
        (*t).frame.regs[3] = parent_gp;
        (*t).frame.regs[4] = tls_tp;
        (*t).frame.regs[10] = arg0;

        (*p).live_threads = (*p).live_threads.saturating_add(1);
        (*p).tcb_slots = (*p).tcb_slots.saturating_add(1);
        Ok(pack_tref(tid, gen))
    }
}

pub fn thread_join(cur_tid: usize, target_tref: usize) -> Result<ThreadJoinOutcome, Error> {
    let cur_pid = pid_of_tid(cur_tid);
    let (target_tid, target_gen) = unpack_tref(target_tref);
    if target_tid == IDLE_TID || target_tid >= MAX_THREADS || target_tid == cur_tid {
        return Err(Error::InvalidArg);
    }
    if target_gen == 0 {
        return Err(Error::InvalidPid);
    }
    unsafe {
        let t = thread_ptr_mut(target_tid);
        if (*t).state == ThreadState::Vacant
            || (*t).tid_gen != target_gen
            || (*t).pid as usize != cur_pid
        {
            return Err(Error::InvalidPid);
        }
        if (*t).detached || (*t).join_waiter != TID_NONE {
            return Err(Error::InvalidArg);
        }
        if (*t).state == ThreadState::Zombie {
            let code = (*t).exit_code;
            reset_tcb_preserving_gen(target_tid);
            let p = proc_ptr_mut(cur_pid);
            (*p).tcb_slots = (*p).tcb_slots.saturating_sub(1);
            return Ok(ThreadJoinOutcome::Joined(code));
        }
        // 简单两线程死锁检测：拒绝互相 join。
        if (*t).state == ThreadState::BlockedJoin && (*thread_ptr(cur_tid)).join_waiter as usize == target_tid {
            return Err(Error::InvalidArg);
        }
        (*t).join_waiter = cur_tid as u8;
        let me = thread_ptr_mut(cur_tid);
        (*me).state = ThreadState::BlockedJoin;
        (*me).sched.record_voluntary_switch();
        Ok(ThreadJoinOutcome::Blocked)
    }
}

pub fn thread_exit(cur_tid: usize, exit_code: u32) -> ThreadExitOutcome {
    let cur_pid = pid_of_tid(cur_tid);
    if cur_pid == IDLE_PID || !is_alive(cur_pid) {
        return ThreadExitOutcome::ProcessExited;
    }
    unsafe {
        let p = proc_ptr_mut(cur_pid);
        if (*p).live_threads <= 1 {
            return ThreadExitOutcome::ProcessExited;
        }

        crate::pipe::on_thread_exit(cur_tid);
        WAIT_IRQ_TID[cur_tid] = 0;

        let clear_va = (*thread_ptr(cur_tid)).clear_tid_va;
        if clear_va != 0 && (clear_va & 3) == 0 {
            if let Some(gpa) = mmu::translate_user_write(cur_pid, clear_va) {
                core::ptr::write_volatile(gpa as *mut u32, 0u32);
                let _ = futex_wake_gpa(gpa, 1);
            }
        }

        (*p).live_threads = (*p).live_threads.saturating_sub(1);

        // 若退出的是原主线程槽，将 main_tid 迁移至本进程另一存活线程，保持进程状态查询连续有效。
        if (*p).main_tid as usize == cur_tid {
            if let Some(alt) = (1..MAX_THREADS).find(|&i| {
                i != cur_tid
                    && (*thread_ptr(i)).pid as usize == cur_pid
                    && !matches!((*thread_ptr(i)).state, ThreadState::Vacant | ThreadState::Zombie)
            }) {
                (*p).main_tid = alt as u8;
            }
        }

        // 若本线程曾有未被等待方处理的 join_waiter（即另一线程正在 join 本线程），立即唤醒交付退出码并回收 TCB。
        let jw = (*thread_ptr(cur_tid)).join_waiter;
        let detached = (*thread_ptr(cur_tid)).detached;
        if jw != TID_NONE && (jw as usize) < MAX_THREADS {
            let waiter = thread_ptr_mut(jw as usize);
            if (*waiter).pid as usize == cur_pid && (*waiter).state == ThreadState::BlockedJoin {
                (*waiter).frame.regs[10] = Error::Success as usize;
                (*waiter).frame.regs[11] = exit_code as usize;
                (*waiter).sleep_until = 0;
                (*waiter).state = ThreadState::Ready;
                (*waiter).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
                reset_tcb_preserving_gen(cur_tid);
                (*p).tcb_slots = (*p).tcb_slots.saturating_sub(1);
                return ThreadExitOutcome::SwitchNext;
            }
        }

        if detached {
            reset_tcb_preserving_gen(cur_tid);
            (*p).tcb_slots = (*p).tcb_slots.saturating_sub(1);
        } else {
            let t = thread_ptr_mut(cur_tid);
            (*t).exit_code = exit_code;
            (*t).futex_gpa = 0;
            (*t).sleep_until = 0;
            (*t).state = ThreadState::Zombie;
        }
        ThreadExitOutcome::SwitchNext
    }
}

pub fn thread_ctl(
    cur_tid: usize,
    target_arg: usize,
    ctl_cmd: usize,
    val: usize,
) -> Result<usize, Error> {
    let cur_pid = pid_of_tid(cur_tid);
    let is_priv = has_kernel_cap(cur_pid, KCAP_PROC);

    let target_tid = if target_arg == 0 {
        cur_tid
    } else {
        let (tid, gen) = unpack_tref(target_arg);
        if tid == IDLE_TID && gen == 0 && is_priv && ctl_cmd == THREAD_CTL_GET_INFO {
            IDLE_TID
        } else if tid >= MAX_THREADS {
            return Err(Error::InvalidPid);
        } else if gen == 0 && is_priv && ctl_cmd == THREAD_CTL_GET_INFO {
            // 允许持 KCAP_PROC 的根服务（service-pm）按裸槽位 `tid = 0..MAX_THREADS` 枚举全工作区线程表。
            tid
        } else {
            if gen == 0 {
                return Err(Error::InvalidPid);
            }
            unsafe {
                let t = thread_ptr(tid);
                if (*t).state == ThreadState::Vacant || (*t).tid_gen != gen {
                    return Err(Error::InvalidPid);
                }
                if (*t).pid as usize != cur_pid && !is_priv {
                    return Err(Error::CapDenied);
                }
            }
            tid
        }
    };

    unsafe {
        let t = thread_ptr_mut(target_tid);
        if (*t).state == ThreadState::Vacant {
            return Err(Error::InvalidPid);
        }
        let owner_pid = (*t).pid as usize;
        if owner_pid != cur_pid && !is_priv {
            return Err(Error::CapDenied);
        }
        match ctl_cmd {
            THREAD_CTL_GET_INFO => {
                let snap = ThreadInfoSnap {
                    tid: target_tid as u8,
                    pid: (*t).pid,
                    state: (*t).state as u8,
                    isa_tag: (*t).isa_tag,
                    eff_weight: (*t).sched.effective_weight().min(u16::MAX as u32) as u16,
                    tid_gen: (*t).tid_gen,
                };
                Ok(snap.pack() as usize)
            }
            THREAD_CTL_SET_ISA => {
                if target_tid == IDLE_TID || val > ISA_TAG_MAX as usize {
                    return Err(Error::InvalidArg);
                }
                (*t).isa_tag = val as u8;
                Ok(val)
            }
            THREAD_CTL_SET_WEIGHT => {
                if target_tid == IDLE_TID
                    || !(WEIGHT_PROC_MIN as usize..=WEIGHT_PROC_MAX as usize).contains(&val)
                {
                    return Err(Error::InvalidArg);
                }
                let proc_cap = (*proc_ptr(owner_pid)).base_weight as usize;
                let applied = if is_priv { val } else { val.min(proc_cap) };
                (*t).sched.set_base_weight(applied as u32);
                Ok((*t).sched.effective_weight() as usize)
            }
            _ => Err(Error::InvalidArg),
        }
    }
}

#[inline]
pub fn record_syscall(pid: usize) {
    if pid != IDLE_PID && is_alive(pid) {
        unsafe {
            let m = &mut (*proc_ptr_mut(pid)).metrics;
            m.syscalls = m.syscalls.saturating_add(1);
        }
    }
}

#[inline]
pub fn record_ipc_send(pid: usize, len: u64) {
    if pid != IDLE_PID && is_alive(pid) {
        unsafe {
            let m = &mut (*proc_ptr_mut(pid)).metrics;
            m.ipc_sent = m.ipc_sent.saturating_add(1);
            m.ipc_bytes = m.ipc_bytes.saturating_add(len);
        }
    }
}

#[inline]
pub fn record_ipc_recv(pid: usize, len: u64) {
    if pid != IDLE_PID && is_alive(pid) {
        unsafe {
            let m = &mut (*proc_ptr_mut(pid)).metrics;
            m.ipc_recv = m.ipc_recv.saturating_add(1);
            m.ipc_bytes = m.ipc_bytes.saturating_add(len);
        }
    }
}

#[inline]
pub fn record_page_fault(pid: usize) {
    if pid != IDLE_PID && is_alive(pid) {
        unsafe {
            let m = &mut (*proc_ptr_mut(pid)).metrics;
            m.page_faults = m.page_faults.saturating_add(1);
        }
    }
}

pub fn metrics(pid: usize) -> Option<(ProcMetrics, u32)> {
    if pid == IDLE_PID || !is_alive(pid) {
        return None;
    }
    unsafe {
        let p = proc_ptr(pid);
        let mt = (*p).main_tid as usize;
        let st = (*thread_ptr(mt)).state as u32;
        let packed_state = (st & 0xFF) | (((*p).live_threads as u32) << 8);
        Some(((*p).metrics, packed_state))
    }
}

/// 将触发弹性栈缺页的运行态线程挂起为 `Faulted`（完整保留 `sepc` 与全部寄存器），返回其进程存活观察者 PID。
pub fn park_page_fault_tid(tid: usize) -> Option<usize> {
    if tid == IDLE_TID || tid >= MAX_THREADS {
        return None;
    }
    unsafe {
        let t = thread_ptr_mut(tid);
        if (*t).state != ThreadState::Running {
            return None;
        }
        let pid = (*t).pid as usize;
        if pid == IDLE_PID || !is_alive(pid) {
            return None;
        }
        let w = (*proc_ptr(pid)).watcher;
        if w == WATCHER_NONE {
            return None;
        }
        let watcher = w as usize;
        if watcher == IDLE_PID || watcher == pid || !is_alive(watcher) {
            return None;
        }
        (*t).state = ThreadState::Faulted;
        Some(watcher)
    }
}

/// 处理用户态 pager 对 `Faulted` 线程的缺页回复（`target = pid | (tid << 16)`；高 16 位为 0 时向后兼容匹配该进程首个 `Faulted` 线程）。
pub fn fault_reply(target: usize, action: usize) -> Result<FaultReplyOutcome, Error> {
    let pid = target & 0xFFFF;
    let tid_hint = target >> 16;
    if pid == IDLE_PID || pid >= MAX_PROCS || !is_alive(pid) {
        return Err(Error::InvalidPid);
    }
    unsafe {
        let fault_tid = if tid_hint != 0 {
            if tid_hint >= MAX_THREADS {
                return Err(Error::InvalidArg);
            }
            let t = thread_ptr(tid_hint);
            if (*t).pid as usize != pid || (*t).state != ThreadState::Faulted {
                return Err(Error::InvalidArg);
            }
            tid_hint
        } else {
            let mt = (*proc_ptr(pid)).main_tid as usize;
            if (*thread_ptr(mt)).pid as usize == pid && (*thread_ptr(mt)).state == ThreadState::Faulted {
                mt
            } else if let Some(found) = (1..MAX_THREADS).find(|&i| {
                (*thread_ptr(i)).pid as usize == pid && (*thread_ptr(i)).state == ThreadState::Faulted
            }) {
                found
            } else {
                return Err(Error::InvalidArg);
            }
        };

        if action == FAULT_ACTION_RESUME as usize {
            let t = thread_ptr_mut(fault_tid);
            (*t).state = ThreadState::Ready;
            (*t).sleep_until = 0;
            (*t).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
            Ok(FaultReplyOutcome::Resumed)
        } else if action == FAULT_ACTION_KILL as usize {
            Ok(FaultReplyOutcome::Kill(pid))
        } else {
            Err(Error::InvalidArg)
        }
    }
}

/// 线程级注意力 `vtime` 调度选择：在非休眠 `Ready` 用户线程 `1..MAX_THREADS` 中
/// 选择最小 `vtime`（同值取最高 `effective_weight()`，再取最小 TID），并单调推进 `GLOBAL_MIN_VTIME`；
/// 同时自动到期唤醒超时的 `BlockedIrq` 与 `BlockedFutex` 线程；无就绪线程时回退至 `IDLE_TID(0)`。
pub fn pick_next_ready(_after_tid: usize, now: u64) -> usize {
    unsafe {
        let cur_min_v = GLOBAL_MIN_VTIME;
        for tid in 1..MAX_THREADS {
            let t = thread_ptr_mut(tid);
            if (*t).sleep_until != 0 && (*t).sleep_until <= now {
                match (*t).state {
                    ThreadState::BlockedIrq => {
                        WAIT_IRQ_TID[tid] = 0;
                        (*t).frame.regs[10] = Error::NoData as usize;
                        (*t).frame.regs[11] = 0;
                        (*t).sleep_until = 0;
                        (*t).state = ThreadState::Ready;
                        (*t).sched.clamp_on_wake(cur_min_v);
                    }
                    ThreadState::BlockedFutex => {
                        (*t).futex_gpa = 0;
                        (*t).frame.regs[10] = Error::NoData as usize;
                        (*t).frame.regs[11] = 0;
                        (*t).sleep_until = 0;
                        (*t).state = ThreadState::Ready;
                        (*t).sched.clamp_on_wake(cur_min_v);
                    }
                    _ => {}
                }
            }
        }
        let mut new_min_v = cur_min_v;
        let picked = sched::pick_next_vtime(MAX_THREADS, &mut new_min_v, |tid| {
            let t = thread_ptr_mut(tid);
            if (*t).state == ThreadState::Ready && (*t).sleep_until <= now {
                if (*t).sleep_until != 0 {
                    (*t).sleep_until = 0;
                    (*t).sched.clamp_on_wake(cur_min_v);
                }
                Some(&(*t).sched)
            } else {
                None
            }
        });
        GLOBAL_MIN_VTIME = new_min_v;
        if picked != IDLE_TID {
            (*thread_ptr_mut(picked)).sleep_until = 0;
            picked
        } else {
            IDLE_TID
        }
    }
}

pub fn switch_to_tid(tid: usize) {
    let now = csr::rdtime() as u64;
    unsafe {
        CURRENT_TID = tid;
        let t = thread_ptr_mut(tid);
        let pid = (*t).pid as usize;
        (*t).state = ThreadState::Running;
        if tid != IDLE_TID {
            (*t).sched.mark_start(now);
        }
        CURRENT_CTX = (&raw mut (*t).frame) as usize;
        CURRENT_ADDRESS_SPACE_SATP = mmu::proc_satp(pid);
        CURRENT_KERNEL_STACK_TOP = (TRAP_STACK.0.get() as usize) + TRAP_STACK_SIZE;
    }
}

/// 创建新用户进程及其主线程：
/// - `size > 0`：兼容 2MiB 大页镜像创建并立即进入 `Ready`；
/// - `size == 0 && gpa == 0`：创建空白用户地址空间的 `Suspended` 主线程，供用户态装载器按 4KiB W^X 页映射后再经 `start_process` 原子启动。
pub fn create_process(gpa: usize, size: usize, va: usize) -> Result<usize, Error> {
    create_process_with_caps(gpa, size, va, 0)
}

pub fn create_process_with_caps(
    gpa: usize,
    size: usize,
    va: usize,
    init_caps: u8,
) -> Result<usize, Error> {
    let empty_space = size == 0 && gpa == 0;
    let perm = if gpa >= mmu::CACHE_VBASE && gpa < mmu::CACHE_VBASE + mmu::CACHE_VSIZE {
        0b101
    } else {
        0b111
    };
    let writable = (perm & 0b010) != 0;
    let executable = (perm & 0b100) != 0;
    if empty_space {
        if (va & 1) != 0 || !(mmu::USER_VBASE..mmu::USER_VEND).contains(&va) {
            return Err(Error::InvalidArg);
        }
    } else if size == 0
        || size > mmu::MEGAPAGE
        || mmu::gpa_valid(gpa, writable, executable, false).is_err()
        || va % mmu::MEGAPAGE != 0
        || !(mmu::USER_VBASE..mmu::USER_VEND).contains(&va)
    {
        return Err(Error::InvalidArg);
    }

    let pid = (1..MAX_PROCS)
        .find(|&i| !is_alive(i))
        .ok_or(Error::NoFreeSlot)?;
    let main_tid = unsafe {
        (1..MAX_THREADS)
            .find(|&i| (*thread_ptr(i)).state == ThreadState::Vacant)
            .ok_or(Error::NoFreeSlot)?
    };

    let mut qslots = [usize::MAX; MAX_QUEUE_CAP];
    if !pool_alloc(IPC_QUEUE_INIT_CAP, &mut qslots) {
        return Err(Error::QueueFull);
    }

    unsafe {
        mmu::init_proc_root(pid);
        let base_w = sched::default_base_weight(pid);

        let p = proc_ptr_mut(pid);
        let prev_pgen = (*p).generation;
        let pgen = next_generation(prev_pgen);
        p.write(Process::vacant());
        (*p).alive = true;
        (*p).generation = pgen;
        (*p).kernel_caps = init_caps;
        (*p).main_tid = main_tid as u8;
        (*p).live_threads = 1;
        (*p).tcb_slots = 1;
        (*p).base_weight = base_w;
        {
            let q = &mut (*p).queue;
            q.slots[..IPC_QUEUE_INIT_CAP].copy_from_slice(&qslots[..IPC_QUEUE_INIT_CAP]);
            q.cap = IPC_QUEUE_INIT_CAP;
        }

        let t = thread_ptr_mut(main_tid);
        let prev_tgen = (*t).tid_gen;
        let tgen = next_generation(prev_tgen);
        t.write(Thread::vacant());
        (*t).pid = pid as u8;
        (*t).tid_gen = tgen;
        (*t).isa_tag = ISA_TAG_RV64GC;
        (*t).sched = SchedState::new(base_w, GLOBAL_MIN_VTIME);
        (*t).state = if empty_space {
            ThreadState::Suspended
        } else {
            ThreadState::Ready
        };
        (*t).frame.sepc = va;

        if !empty_space {
            let err = mmu::map_block(pid, va, gpa, perm, false);
            if err != Error::Success {
                pool_free_slice(&qslots[..IPC_QUEUE_INIT_CAP]);
                t.write(Thread::vacant());
                (*t).tid_gen = prev_tgen;
                p.write(Process::vacant());
                (*p).generation = prev_pgen;
                mmu::teardown_proc_root(pid);
                return Err(err);
            }
        }
    }
    Ok(pid)
}

/// 将已完成 4KiB 段/栈装载的 `Suspended` 进程主线程切换至 `Ready`，并可原子设置初始用户栈指针 `sp`。
pub fn start_process(pid: usize, entry_va: usize, user_sp: usize) -> Error {
    if pid == IDLE_PID || !is_alive(pid) {
        return Error::InvalidPid;
    }
    if (entry_va & 1) != 0 || !(mmu::USER_VBASE..mmu::USER_VEND).contains(&entry_va) {
        return Error::InvalidArg;
    }
    if user_sp != 0
        && ((user_sp & 0xF) != 0 || !(mmu::USER_VBASE..=mmu::USER_VEND).contains(&user_sp))
    {
        return Error::InvalidArg;
    }
    unsafe {
        let mtid = (*proc_ptr(pid)).main_tid as usize;
        let t = thread_ptr_mut(mtid);
        if (*t).pid as usize != pid || (*t).state != ThreadState::Suspended {
            return Error::InvalidArg;
        }
        (*t).frame.sepc = entry_va;
        if user_sp != 0 {
            (*t).frame.regs[2] = user_sp;
        }
        (*t).state = ThreadState::Ready;
        (*t).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
    }
    Error::Success
}

/// 中止并原子回收非当前运行用户进程及其名下全部子线程：
/// 禁止中止 `IDLE_PID`、当前运行进程或持微内核根能力的根服务。
pub fn abort_process(pid: usize) -> Error {
    if pid == IDLE_PID || pid >= MAX_PROCS || !is_alive(pid) {
        return Error::InvalidPid;
    }
    if pid == current_pid() {
        return Error::InvalidArg;
    }
    if unsafe { (*proc_ptr(pid)).kernel_caps } != 0 {
        return Error::CapDenied;
    }
    let any_running = unsafe {
        (1..MAX_THREADS)
            .any(|tid| (*thread_ptr(tid)).pid as usize == pid && (*thread_ptr(tid)).state == ThreadState::Running)
    };
    if any_running {
        return Error::InvalidArg;
    }
    exit_process(pid);
    Error::Success
}

/// 若存在受监控的非根前台用户子进程（`pid > FIRST_NON_SERVICE_PID`，且基础权重 `>= WEIGHT_PROC_FG`），
/// 返回其存活观察者 PID（用于投递前台 `Ctrl-C` 中断）。
pub fn watched_child_watcher() -> Option<usize> {
    for pid in (shared::FIRST_NON_SERVICE_PID + 1)..MAX_PROCS {
        if !is_alive(pid) {
            continue;
        }
        unsafe {
            let p = proc_ptr(pid);
            if (*p).kernel_caps != 0 || (*p).base_weight < WEIGHT_PROC_FG {
                continue;
            }
            let w = (*p).watcher;
            if w != WATCHER_NONE {
                let watcher = w as usize;
                if watcher != IDLE_PID && watcher != pid && is_alive(watcher) {
                    return Some(watcher);
                }
            }
        }
    }
    None
}

/// 整进程原子收敛：无条件清理该 `pid` 名下全部存活/僵尸线程、管道读写端、外设中断绑定、IPC 队列与页表根。
pub fn exit_process(pid: usize) {
    if pid == IDLE_PID || !is_alive(pid) {
        return;
    }
    crate::pipe::on_process_exit(pid);
    unsafe {
        for tid in 1..MAX_THREADS {
            if (*thread_ptr(tid)).pid as usize == pid && (*thread_ptr(tid)).state != ThreadState::Vacant {
                WAIT_IRQ_TID[tid] = 0;
                reset_tcb_preserving_gen(tid);
            }
        }
        for irq in 1..shared::MAX_IRQS {
            if IRQ_OWNER[irq] as usize == pid {
                IRQ_OWNER[irq] = 0;
                IRQ_PENDING &= !(1u64 << irq);
            }
        }
        let p = proc_ptr_mut(pid);
        loop {
            let Some(msg) = ({
                let q = &mut (*p).queue;
                if q.is_empty() {
                    None
                } else {
                    Some(q.pop())
                }
            }) else {
                break;
            };
            pool_usage_dec(msg.sender as usize);
        }
        let cap = (*p).queue.cap;
        let slots = (*p).queue.slots;
        let cur_gen = (*p).generation;
        pool_free_slice(&slots[..cap]);
        p.write(Process::vacant());
        (*p).generation = cur_gen;
        mmu::teardown_proc_root(pid);

        for i in 0..MAX_PROCS {
            let other = proc_ptr_mut(i);
            if (*other).watcher as usize == pid {
                (*other).watcher = WATCHER_NONE;
            }
        }
        wake_all_sleepers();
    }
}

pub fn watcher(pid: usize) -> u8 {
    if !is_alive(pid) {
        return WATCHER_NONE;
    }
    unsafe { (*proc_ptr(pid)).watcher }
}

pub fn watch(pid: usize, op: usize, caller: usize) -> Error {
    if op != WATCH_OP_REGISTER as usize && op != WATCH_OP_CLEAR as usize {
        return Error::InvalidArg;
    }
    if pid == IDLE_PID || pid == caller || !is_alive(pid) {
        return Error::InvalidPid;
    }
    unsafe {
        let target = proc_ptr_mut(pid);
        if op == WATCH_OP_REGISTER as usize {
            (*target).watcher = caller as u8;
            Error::Success
        } else if (*target).watcher == WATCHER_NONE {
            Error::Success
        } else if (*target).watcher as usize == caller {
            (*target).watcher = WATCHER_NONE;
            Error::Success
        } else {
            Error::InvalidArg
        }
    }
}

/// 在 `caller` 的句柄表中铸造指向当前存活 `target_pid` 的能力句柄。
pub fn handle_mint(caller: usize, target_pid: usize, rights: usize) -> Result<usize, Error> {
    if caller == IDLE_PID || !is_alive(caller) {
        return Err(Error::InvalidPid);
    }
    if target_pid == IDLE_PID || !is_alive(target_pid) {
        return Err(Error::InvalidPid);
    }
    if rights == 0 || (rights & !HANDLE_RIGHTS_ALL) != 0 {
        return Err(Error::InvalidArg);
    }
    unsafe {
        let target_gen = (*proc_ptr(target_pid)).generation;
        insert_handle_into(
            caller,
            CapHandle {
                target_pid: target_pid as u8,
                rights: rights as u8,
                generation: target_gen,
            },
        )
    }
}

/// 校验能力句柄的有效性、权限位与目标进程代数（防止 PID 槽位复用 ABA）。
pub fn handle_resolve(caller: usize, slot: usize, need_send: bool) -> Result<usize, Error> {
    if caller == IDLE_PID || !is_alive(caller) {
        return Err(Error::InvalidPid);
    }
    if slot >= MAX_HANDLES {
        return Err(Error::InvalidArg);
    }
    unsafe {
        let p = proc_ptr_mut(caller);
        let h = (*p).handles[slot];
        if h.generation == 0 {
            return Err(Error::InvalidPid);
        }
        if need_send && (h.rights as usize & HANDLE_RIGHT_SEND) == 0 {
            return Err(Error::CapDenied);
        }
        let target_pid = h.target_pid as usize;
        if target_pid == IDLE_PID
            || !is_alive(target_pid)
            || (*proc_ptr(target_pid)).generation != h.generation
        {
            (*p).handles[slot] = CapHandle::VACANT;
            return Err(Error::InvalidPid);
        }
        Ok(target_pid)
    }
}

/// 将 `caller` 持有的能力句柄按单调收窄权限转授给 `dst_pid`。
pub fn handle_grant(
    caller: usize,
    slot: usize,
    dst_pid: usize,
    new_rights: usize,
) -> Result<usize, Error> {
    if caller == IDLE_PID || !is_alive(caller) || dst_pid == IDLE_PID || !is_alive(dst_pid) {
        return Err(Error::InvalidPid);
    }
    if slot >= MAX_HANDLES || new_rights == 0 || (new_rights & !HANDLE_RIGHTS_ALL) != 0 {
        return Err(Error::InvalidArg);
    }
    unsafe {
        let src = proc_ptr_mut(caller);
        let h = (*src).handles[slot];
        if h.generation == 0 {
            return Err(Error::InvalidPid);
        }
        if (h.rights as usize & HANDLE_RIGHT_GRANT) == 0
            || (new_rights & !(h.rights as usize)) != 0
        {
            return Err(Error::CapDenied);
        }
        let target_pid = h.target_pid as usize;
        if target_pid == IDLE_PID
            || !is_alive(target_pid)
            || (*proc_ptr(target_pid)).generation != h.generation
        {
            (*src).handles[slot] = CapHandle::VACANT;
            return Err(Error::InvalidPid);
        }
        insert_handle_into(
            dst_pid,
            CapHandle {
                target_pid: h.target_pid,
                rights: new_rights as u8,
                generation: h.generation,
            },
        )
    }
}

pub fn handle_drop(caller: usize, slot: usize) -> Error {
    if caller == IDLE_PID || !is_alive(caller) {
        return Error::InvalidPid;
    }
    if slot >= MAX_HANDLES {
        return Error::InvalidArg;
    }
    unsafe {
        (*proc_ptr_mut(caller)).handles[slot] = CapHandle::VACANT;
    }
    Error::Success
}

unsafe fn insert_handle_into(owner: usize, item: CapHandle) -> Result<usize, Error> {
    let handles = &mut (*proc_ptr_mut(owner)).handles;
    if let Some(existing) = handles.iter().position(|&h| h == item) {
        return Ok(existing);
    }
    let idx = handles
        .iter()
        .position(|h| h.generation == 0)
        .ok_or(Error::NoFreeSlot)?;
    handles[idx] = item;
    Ok(idx)
}

pub fn pool_usage_inc(sender: usize) {
    if sender < MAX_PROCS {
        unsafe {
            let p = proc_ptr_mut(sender);
            (*p).pool_attributed = (*p).pool_attributed.saturating_add(1);
        }
    }
}

pub fn pool_usage_dec(sender: usize) {
    if sender < MAX_PROCS {
        unsafe {
            let p = proc_ptr_mut(sender);
            (*p).pool_attributed = (*p).pool_attributed.saturating_sub(1);
        }
    }
}

pub fn pool_free_total() -> usize {
    unsafe { (&*POOL_USED.0.get()).iter().filter(|&&u| !u).count() }
}

fn pool_alloc(need: usize, out: &mut [usize; MAX_QUEUE_CAP]) -> bool {
    if need == 0 {
        return true;
    }
    unsafe {
        let used = &mut *POOL_USED.0.get();
        if used.iter().filter(|&&u| !u).count() < need {
            return false;
        }
        let mut got = 0usize;
        for (i, u) in used.iter_mut().enumerate() {
            if !*u {
                *u = true;
                out[got] = i;
                got += 1;
                if got == need {
                    break;
                }
            }
        }
        true
    }
}

fn pool_free_slice(slots: &[usize]) {
    unsafe {
        let used = &mut *POOL_USED.0.get();
        for &s in slots {
            if s < IPC_POOL_TOTAL {
                used[s] = false;
            }
        }
    }
}

pub fn print_boot_summary(created: usize) {
    klog_str("[sos-kernel] ready: ");
    klog_dec(created);
    klog_str(" bootstrap services, ");
    klog_dec(MAX_THREADS);
    klog_str(" TCB slots, elastic IPC pool = ");
    klog_dec(IPC_POOL_TOTAL);
    klog_str(" slots\n");
}
