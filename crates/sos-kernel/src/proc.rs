//! 进程表、TrapFrame、内核栈、弹性 IPC 队列池与抢占调度队列。
//!
//! 槽位约定：
//! - `pid = 0`：内核管理的最小 VU idle 上下文（仅在无任何活跃用户进程可运行时调度，不接收普通 IPC）；
//! - `pid = 1..MAX_PROCS`：全部用户态服务与应用进程（微内核不硬编码上层服务名，只提供通用进程槽）。

use core::cell::UnsafeCell;

use shared::sched::{self, SchedState};
use shared::{
    Error, Message, FAULT_ACTION_KILL, FAULT_ACTION_RESUME, HANDLE_RIGHTS_ALL, HANDLE_RIGHT_GRANT,
    HANDLE_RIGHT_SEND, WATCH_OP_CLEAR, WATCH_OP_REGISTER, WEIGHT_PROC_FG, WEIGHT_PROC_MAX,
    WEIGHT_PROC_MIN,
};

use crate::console::{klog_dec, klog_str};
use crate::csr;
use crate::mmu;

pub const MAX_PROCS: usize = shared::MAX_PROCS;
pub const IDLE_PID: usize = 0;
pub const MAX_HANDLES: usize = 16;

pub const IPC_QUEUE_INIT_CAP: usize = 4;
pub const MAX_QUEUE_CAP: usize = 32;
pub const PRE_EXPAND_MIN_CAP: usize = 8;
pub const IPC_POOL_TOTAL: usize = 512;

const KERNEL_STACK_SIZE: usize = 8192;
pub const WATCHER_NONE: u8 = u8::MAX;

/// 微内核根能力位掩码（仅授予引导阶段启动的 3 个根服务；运行期新建进程恒为 0）。
pub const KCAP_PROC: u8 = 1 << 0;
pub const KCAP_MAP: u8 = 1 << 1;
pub const KCAP_DEV_MAP: u8 = 1 << 2;
pub const KCAP_MINT_GRANT: u8 = 1 << 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ProcState {
    Vacant = 0,
    Ready = 1,
    Running = 2,
    WaitingIpc = 3,
    Suspended = 4,
    Faulted = 5,
    BlockedPipeRead = 6,
    BlockedPipeWrite = 7,
    BlockedIrq = 8,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IrqWaitOutcome {
    Ready,
    Blocked,
}

/// 零分配进程级内核遥测计数（S3：通过 `SYSCALL_PROC_METRICS` 向持 `KCAP_PROC` 的根服务暴露）。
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
    Kill,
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

#[derive(Clone, Copy)]
pub struct Process {
    pub state: ProcState,
    pub generation: u16,
    pub kernel_caps: u8,
    pub frame: TrapFrame,
    pub queue: MessageQueue,
    pub handles: [CapHandle; MAX_HANDLES],
    pub watcher: u8,
    pub pool_attributed: usize,
    pub metrics: ProcMetrics,
    pub sched: SchedState,
    /// `SYSCALL_YIELD(a0 > 0)` 显式空闲等待截止时刻（0 表示立即可调度）。
    pub sleep_until: u64,
}

impl Process {
    const fn vacant() -> Self {
        Self {
            state: ProcState::Vacant,
            generation: 0,
            kernel_caps: 0,
            frame: TrapFrame::new(),
            queue: MessageQueue::new(),
            handles: [CapHandle::VACANT; MAX_HANDLES],
            watcher: WATCHER_NONE,
            pool_attributed: 0,
            metrics: ProcMetrics::ZERO,
            sched: SchedState::VACANT,
            sleep_until: 0,
        }
    }
}

struct Procs(UnsafeCell<[Process; MAX_PROCS]>);
unsafe impl Sync for Procs {}
static PROCS: Procs = Procs(UnsafeCell::new([Process::vacant(); MAX_PROCS]));

#[repr(align(16))]
struct KernelStacks(UnsafeCell<[[u8; KERNEL_STACK_SIZE]; MAX_PROCS]>);
unsafe impl Sync for KernelStacks {}
static KERNEL_STACKS: KernelStacks =
    KernelStacks(UnsafeCell::new([[0; KERNEL_STACK_SIZE]; MAX_PROCS]));

struct IpcPool(UnsafeCell<[Message; IPC_POOL_TOTAL]>);
unsafe impl Sync for IpcPool {}
static IPC_POOL: IpcPool = IpcPool(UnsafeCell::new([Message::new(); IPC_POOL_TOTAL]));

struct PoolUsed(UnsafeCell<[bool; IPC_POOL_TOTAL]>);
unsafe impl Sync for PoolUsed {}
static POOL_USED: PoolUsed = PoolUsed(UnsafeCell::new([false; IPC_POOL_TOTAL]));

static mut CURRENT_PID: usize = IDLE_PID;
static mut GLOBAL_MIN_VTIME: u64 = 0;
static mut IRQ_OWNER: [u8; shared::MAX_IRQS] = [0; shared::MAX_IRQS];
static mut IRQ_PENDING: u64 = 0;
static mut WAIT_IRQ: [u8; MAX_PROCS] = [0; MAX_PROCS];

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

pub fn init() {
    unsafe {
        for i in 0..MAX_PROCS {
            proc_ptr_mut(i).write(Process::vacant());
        }
        *POOL_USED.0.get() = [false; IPC_POOL_TOTAL];
        GLOBAL_MIN_VTIME = 0;
        IRQ_OWNER = [0; shared::MAX_IRQS];
        IRQ_PENDING = 0;
        WAIT_IRQ = [0; MAX_PROCS];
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
        let p = proc_ptr_mut(IDLE_PID);
        p.write(Process::vacant());
        (*p).state = ProcState::Ready;
        (*p).generation = 1;
        (*p).sched = SchedState::new(sched::default_base_weight(IDLE_PID), 0);
        (*p).frame.sepc = idle_va;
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

pub fn current_pid() -> usize {
    unsafe { CURRENT_PID }
}

pub fn is_alive(pid: usize) -> bool {
    pid < MAX_PROCS && unsafe { (*proc_ptr(pid)).state != ProcState::Vacant }
}

pub fn has_live_user_processes() -> bool {
    (1..MAX_PROCS).any(is_alive)
}

pub fn state(pid: usize) -> ProcState {
    unsafe { (*proc_ptr(pid)).state }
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
    unsafe { (*proc_ptr(pid)).sched.base_weight }
}

/// 查询或调节目标进程注意力权重（`weight == 0` 仅查询生效权重；`1..=10_000` 设置基础权重并返回生效权重）。
pub fn set_or_query_attention(pid: usize, weight: usize) -> Result<usize, Error> {
    if pid == IDLE_PID || !is_alive(pid) {
        return Err(Error::InvalidPid);
    }
    if weight == 0 {
        return Ok(unsafe { (*proc_ptr(pid)).sched.effective_weight() as usize });
    }
    if !(WEIGHT_PROC_MIN as usize..=WEIGHT_PROC_MAX as usize).contains(&weight) {
        return Err(Error::InvalidArg);
    }
    unsafe {
        let p = proc_ptr_mut(pid);
        (*p).sched.set_base_weight(weight as u32);
        Ok((*p).sched.effective_weight() as usize)
    }
}

/// 离核记账：将当前时间片已耗 ticks 按生效权重累加到 `vtime` 与 `sum_exec_ticks`。
pub fn charge_running(pid: usize, now: u64, force_min_step: bool) {
    if pid != IDLE_PID && is_alive(pid) {
        unsafe {
            (*proc_ptr_mut(pid)).sched.charge(now, force_min_step);
        }
    }
}

/// 同步 IPC / 管道注意力继承：将 `sender` 的生效权重瞬态捐赠给 `receiver`，消除优先级反转。
pub fn donate_attention(sender: usize, receiver: usize) {
    if sender == IDLE_PID || receiver == IDLE_PID || sender == receiver {
        return;
    }
    if !is_alive(sender) || !is_alive(receiver) {
        return;
    }
    unsafe {
        let s = proc_ptr(sender);
        let sender_eff = (*s).sched.effective_weight();
        let sender_vtime = (*s).sched.vtime;
        let min_v = GLOBAL_MIN_VTIME;
        (*proc_ptr_mut(receiver))
            .sched
            .inherit_from(sender_eff, sender_vtime, min_v);
    }
}

pub unsafe fn proc_mut(pid: usize) -> &'static mut Process {
    &mut *proc_ptr_mut(pid)
}

pub unsafe fn frame_mut(pid: usize) -> &'static mut TrapFrame {
    &mut (*proc_ptr_mut(pid)).frame
}

pub fn make_ready(pid: usize) {
    unsafe {
        let p = proc_ptr_mut(pid);
        if (*p).state == ProcState::Running {
            (*p).state = ProcState::Ready;
        }
    }
}

pub fn mark_waiting_ipc(pid: usize) {
    unsafe {
        let p = proc_ptr_mut(pid);
        (*p).state = ProcState::WaitingIpc;
        (*p).sched.on_ipc_block();
    }
}

pub fn mark_blocked_pipe_read(pid: usize) {
    unsafe {
        let p = proc_ptr_mut(pid);
        (*p).state = ProcState::BlockedPipeRead;
        (*p).sched.record_voluntary_switch();
    }
}

pub fn mark_blocked_pipe_write(pid: usize) {
    unsafe {
        let p = proc_ptr_mut(pid);
        (*p).state = ProcState::BlockedPipeWrite;
        (*p).sched.record_voluntary_switch();
    }
}

pub fn wake_ipc(pid: usize) {
    unsafe {
        let p = proc_ptr_mut(pid);
        if (*p).state == ProcState::WaitingIpc {
            (*p).state = ProcState::Ready;
            (*p).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
        }
        (*p).sleep_until = 0;
    }
}

pub fn wake_pipe_reader(pid: usize) {
    if pid == IDLE_PID || !is_alive(pid) {
        return;
    }
    unsafe {
        let p = proc_ptr_mut(pid);
        if (*p).state == ProcState::BlockedPipeRead {
            (*p).state = ProcState::Ready;
            (*p).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
        }
        (*p).sleep_until = 0;
    }
}

pub fn wake_pipe_writer(pid: usize) {
    if pid == IDLE_PID || !is_alive(pid) {
        return;
    }
    unsafe {
        let p = proc_ptr_mut(pid);
        if (*p).state == ProcState::BlockedPipeWrite {
            (*p).state = ProcState::Ready;
            (*p).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
        }
        (*p).sleep_until = 0;
    }
}

pub fn set_sleep_until(pid: usize, deadline: u64) {
    if pid != IDLE_PID && is_alive(pid) {
        unsafe {
            let p = proc_ptr_mut(pid);
            (*p).sleep_until = deadline;
            (*p).sched.record_voluntary_switch();
        }
    }
}

pub fn clear_sleep_until(pid: usize) {
    if pid != IDLE_PID && is_alive(pid) {
        unsafe {
            (*proc_ptr_mut(pid)).sleep_until = 0;
        }
    }
}

pub fn wake_all_sleepers() {
    for pid in 1..MAX_PROCS {
        unsafe {
            let p = proc_ptr_mut(pid);
            if (*p).state == ProcState::Ready && (*p).sleep_until != 0 {
                (*p).sleep_until = 0;
            }
        }
    }
}

pub fn earliest_sleep_deadline(now: u64) -> Option<u64> {
    let mut min_deadline: Option<u64> = None;
    for pid in 1..MAX_PROCS {
        unsafe {
            let p = proc_ptr(pid);
            if matches!((*p).state, ProcState::Ready | ProcState::BlockedIrq)
                && (*p).sleep_until != 0
            {
                let dl = (*p).sleep_until.max(now);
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
/// 返回 `Ok(true)` 表示已绑定到存活进程，调用方应通知 HS 确保 PLIC 取消遮罩。
pub fn irq_bind(irq: usize, owner_pid: usize) -> Result<bool, Error> {
    if irq == 0 || irq >= shared::MAX_IRQS {
        return Err(Error::InvalidArg);
    }
    unsafe {
        let prev = IRQ_OWNER[irq] as usize;
        if prev != IDLE_PID && prev != owner_pid && prev < MAX_PROCS && is_alive(prev) {
            let p = proc_ptr_mut(prev);
            if (*p).state == ProcState::BlockedIrq && WAIT_IRQ[prev] as usize == irq {
                WAIT_IRQ[prev] = 0;
                (*p).frame.regs[10] = Error::InvalidArg as usize;
                (*p).frame.regs[11] = 0;
                (*p).sleep_until = 0;
                (*p).state = ProcState::Ready;
                (*p).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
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

/// 确认外部中断前清理内核侧已缓存的同号挂起位（处理同步 DMA 完成与中断并发竞态）。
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

/// 等待当前进程已绑定的外部中断 `irq`（若已有挂起位则立即消费返回 `Ready`，否则阻塞为 `BlockedIrq`）。
pub fn irq_wait(
    pid: usize,
    irq: usize,
    timeout_ticks: u64,
    now: u64,
) -> Result<IrqWaitOutcome, Error> {
    if !irq_is_owner(irq, pid) {
        return Err(Error::CapDenied);
    }
    let bit = 1u64 << irq;
    unsafe {
        if (IRQ_PENDING & bit) != 0 {
            IRQ_PENDING &= !bit;
            return Ok(IrqWaitOutcome::Ready);
        }
        let p = proc_ptr_mut(pid);
        WAIT_IRQ[pid] = irq as u8;
        (*p).state = ProcState::BlockedIrq;
        (*p).sleep_until = if timeout_ticks == 0 {
            0
        } else {
            now.saturating_add(timeout_ticks)
        };
        (*p).sched.record_voluntary_switch();
        Ok(IrqWaitOutcome::Blocked)
    }
}

/// 分发从 HS `WS_OP_IRQ_CONSUME` 取回的 64 位外设中断掩码：直接唤醒阻塞中的属主驱动或置位 `IRQ_PENDING`。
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
            let p = proc_ptr_mut(owner);
            if (*p).state == ProcState::BlockedIrq && WAIT_IRQ[owner] as usize == irq {
                WAIT_IRQ[owner] = 0;
                (*p).frame.regs[10] = Error::Success as usize;
                (*p).frame.regs[11] = 1;
                (*p).sleep_until = 0;
                (*p).state = ProcState::Ready;
                (*p).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
                woke = true;
            } else {
                IRQ_PENDING |= 1u64 << irq;
            }
        }
    }
    woke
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
        Some(((*p).metrics, (*p).state as u32))
    }
}

/// 将触发弹性栈缺页的运行态进程挂起为 `Faulted`（完整保留 `sepc` 与全部寄存器），返回其存活观察者 PID。
pub fn park_page_fault(pid: usize) -> Option<usize> {
    if pid == IDLE_PID || pid >= MAX_PROCS {
        return None;
    }
    unsafe {
        let p = proc_ptr_mut(pid);
        if (*p).state != ProcState::Running {
            return None;
        }
        let w = (*p).watcher;
        if w == WATCHER_NONE {
            return None;
        }
        let watcher = w as usize;
        if watcher == IDLE_PID || watcher == pid || !is_alive(watcher) {
            return None;
        }
        (*p).state = ProcState::Faulted;
        Some(watcher)
    }
}

/// 处理用户态 pager 对 `Faulted` 进程的缺页回复（恢复执行或通知调用方执行死亡转换）。
pub fn fault_reply(pid: usize, action: usize) -> Result<FaultReplyOutcome, Error> {
    if pid == IDLE_PID || !is_alive(pid) {
        return Err(Error::InvalidPid);
    }
    unsafe {
        let p = proc_ptr_mut(pid);
        if (*p).state != ProcState::Faulted {
            return Err(Error::InvalidArg);
        }
        if action == FAULT_ACTION_RESUME as usize {
            (*p).state = ProcState::Ready;
            (*p).sleep_until = 0;
            (*p).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
            Ok(FaultReplyOutcome::Resumed)
        } else if action == FAULT_ACTION_KILL as usize {
            Ok(FaultReplyOutcome::Kill)
        } else {
            Err(Error::InvalidArg)
        }
    }
}

/// 进程级注意力 `vtime` 调度选择：在非休眠 `Ready` 用户进程 `1..MAX_PROCS` 中
/// 选择最小 `vtime`（同值取最高 `effective_weight()`，再取最小 PID），并单调推进 `GLOBAL_MIN_VTIME`；
/// 无就绪用户进程时回退至 `IDLE_PID(0)`。
pub fn pick_next_ready(_after_pid: usize, now: u64) -> usize {
    unsafe {
        let cur_min_v = GLOBAL_MIN_VTIME;
        for pid in 1..MAX_PROCS {
            let p = proc_ptr_mut(pid);
            if (*p).state == ProcState::BlockedIrq && (*p).sleep_until != 0 && (*p).sleep_until <= now {
                WAIT_IRQ[pid] = 0;
                (*p).frame.regs[10] = Error::NoData as usize;
                (*p).frame.regs[11] = 0;
                (*p).sleep_until = 0;
                (*p).state = ProcState::Ready;
                (*p).sched.clamp_on_wake(cur_min_v);
            }
        }
        let mut new_min_v = cur_min_v;
        let picked = sched::pick_next_vtime(MAX_PROCS, &mut new_min_v, |pid| {
            let p = proc_ptr_mut(pid);
            if (*p).state == ProcState::Ready && (*p).sleep_until <= now {
                if (*p).sleep_until != 0 {
                    (*p).sleep_until = 0;
                    (*p).sched.clamp_on_wake(cur_min_v);
                }
                Some(&(*p).sched)
            } else {
                None
            }
        });
        GLOBAL_MIN_VTIME = new_min_v;
        if picked != IDLE_PID {
            (*proc_ptr_mut(picked)).sleep_until = 0;
            picked
        } else {
            IDLE_PID
        }
    }
}

pub fn switch_to(pid: usize) {
    let now = csr::rdtime() as u64;
    unsafe {
        CURRENT_PID = pid;
        let p = proc_ptr_mut(pid);
        (*p).state = ProcState::Running;
        if pid != IDLE_PID {
            (*p).sched.mark_start(now);
        }
        CURRENT_CTX = (&raw mut (*p).frame) as usize;
        CURRENT_ADDRESS_SPACE_SATP = mmu::proc_satp(pid);
        let stack = (KERNEL_STACKS.0.get() as *const [u8; KERNEL_STACK_SIZE]).add(pid);
        CURRENT_KERNEL_STACK_TOP = (stack as usize) + KERNEL_STACK_SIZE;
    }
}

/// 创建新用户进程：
/// - `size > 0`：兼容 2MiB 大页镜像创建并立即进入 `Ready`；
/// - `size == 0 && gpa == 0`：创建空白用户地址空间的 `Suspended` 进程，供用户态装载器按 4KiB W^X 页映射后再经 `start_process` 原子启动。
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
    // 共享缓存区来源映射为只读可执行 R|X(5)，工作区内存块映射为 R|W|X(7)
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

    let mut qslots = [usize::MAX; MAX_QUEUE_CAP];
    if !pool_alloc(IPC_QUEUE_INIT_CAP, &mut qslots) {
        return Err(Error::QueueFull);
    }

    unsafe {
        mmu::init_proc_root(pid);
        let p = proc_ptr_mut(pid);
        let prev_gen = (*p).generation;
        let gen = next_generation(prev_gen);
        p.write(Process::vacant());
        (*p).generation = gen;
        (*p).kernel_caps = init_caps;
        (*p).sched = SchedState::new(sched::default_base_weight(pid), GLOBAL_MIN_VTIME);
        (*p).state = if empty_space {
            ProcState::Suspended
        } else {
            ProcState::Ready
        };
        (*p).frame.sepc = va;
        {
            let q = &mut (*p).queue;
            q.slots[..IPC_QUEUE_INIT_CAP].copy_from_slice(&qslots[..IPC_QUEUE_INIT_CAP]);
            q.cap = IPC_QUEUE_INIT_CAP;
        }

        if !empty_space {
            let err = mmu::map_block(pid, va, gpa, perm, false);
            if err != Error::Success {
                pool_free_slice(&qslots[..IPC_QUEUE_INIT_CAP]);
                p.write(Process::vacant());
                (*p).generation = prev_gen;
                mmu::teardown_proc_root(pid);
                return Err(err);
            }
        }
    }
    Ok(pid)
}

/// 将已完成 4KiB 段/栈装载的 `Suspended` 进程切换至 `Ready`，并可原子设置初始用户栈指针 `sp`。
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
        let p = proc_ptr_mut(pid);
        if (*p).state != ProcState::Suspended {
            return Error::InvalidArg;
        }
        (*p).frame.sepc = entry_va;
        if user_sp != 0 {
            (*p).frame.regs[2] = user_sp;
        }
        (*p).state = ProcState::Ready;
        (*p).sched.clamp_on_wake(GLOBAL_MIN_VTIME);
    }
    Error::Success
}

/// 中止并回收非运行态用户进程（`Suspended`/`Ready`/`WaitingIpc`/`Faulted`/`BlockedPipeRead`/`BlockedPipeWrite`）：
/// 禁止中止 `IDLE_PID`、当前运行进程或持微内核根能力的根服务；
/// 释放 IPC 队列槽、清理管道端点、watcher 与页表根，重置槽位为 `Vacant` 且保留 `generation`（防 PID 复用 ABA），不投递 `MAGIC_DEATH`。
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
    match state(pid) {
        ProcState::Suspended
        | ProcState::Ready
        | ProcState::WaitingIpc
        | ProcState::Faulted
        | ProcState::BlockedPipeRead
        | ProcState::BlockedPipeWrite
        | ProcState::BlockedIrq => {
            exit_process(pid);
            Error::Success
        }
        ProcState::Running | ProcState::Vacant => Error::InvalidArg,
    }
}

/// 若存在受监控的非根前台用户子进程（`pid > FIRST_NON_SERVICE_PID`，即 `pid >= 10`，且基础权重 `>= WEIGHT_PROC_FG`，不含后台 `&` 作业与嵌套子 Shell），
/// 返回其存活观察者 PID（用于投递前台 `Ctrl-C` 中断）。
pub fn watched_child_watcher() -> Option<usize> {
    for pid in (shared::FIRST_NON_SERVICE_PID + 1)..MAX_PROCS {
        if !is_alive(pid) {
            continue;
        }
        unsafe {
            let p = proc_ptr(pid);
            if (*p).kernel_caps != 0 || (*p).sched.base_weight < WEIGHT_PROC_FG {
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

pub fn exit_process(pid: usize) {
    if pid == IDLE_PID || !is_alive(pid) {
        return;
    }
    // 关键生命周期安全不变量：无条件剥离退出进程持有的全部内核流式管道读写端与外设中断绑定。
    crate::pipe::on_process_exit(pid);
    unsafe {
        WAIT_IRQ[pid] = 0;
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

        // 若其它进程曾将本进程注册为 watcher，一并清除悬空引用
        for i in 0..MAX_PROCS {
            let other = proc_ptr_mut(i);
            if (*other).watcher as usize == pid {
                (*other).watcher = WATCHER_NONE;
            }
        }
        // 唤醒可能正在等待本进程退出的休眠进程（如 shell::probe_exit），实现零延迟回收通知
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
        // 必须持有 GRANT 权且新权限严格为源权限子集（禁止权限放大）。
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
    klog_str(" bootstrap services, elastic IPC pool = ");
    klog_dec(IPC_POOL_TOTAL);
    klog_str(" slots\n");
}
