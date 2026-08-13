//! 最小进程表、上下文切换与 IPC 队列（C2：固定 2 进程 + 每进程定长队列）。
//!
//! ProcessContext 布局契约：entry.S 按字节偏移访问 regs/sepc/satp
//! （regs @ 0..256、sepc @ 0x100、satp @ 0x108），offset_of! 静态断言守护。
//! C2 新增 state/queue 字段位于 asm 不访问的尾部（offset >= 0x110）。

use core::cell::UnsafeCell;

/// IPC 队列容量（固定；QueueFull 语义的边界）。
pub const IPC_QUEUE_CAP: usize = 4;

/// 进程运行状态（调度语义：Blocked 不参与时间片轮转）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum ProcState {
    Running = 0,
    Blocked = 1,
}

/// 每进程固定容量消息队列（环形）。
#[derive(Clone, Copy)]
#[repr(C)]
pub struct MessageQueue {
    pub buf: [shared::Message; IPC_QUEUE_CAP],
    pub head: usize,
    pub count: usize,
}

impl MessageQueue {
    pub const fn new() -> Self {
        Self {
            buf: [shared::Message::new(); IPC_QUEUE_CAP],
            head: 0,
            count: 0,
        }
    }

    pub fn is_full(&self) -> bool {
        self.count >= IPC_QUEUE_CAP
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// 入队（调用方保证非满）。
    pub fn push(&mut self, msg: shared::Message) {
        let idx = (self.head + self.count) % IPC_QUEUE_CAP;
        self.buf[idx] = msg;
        self.count += 1;
    }

    /// 出队（调用方保证非空）。
    pub fn pop(&mut self) -> shared::Message {
        let msg = self.buf[self.head];
        self.head = (self.head + 1) % IPC_QUEUE_CAP;
        self.count -= 1;
        msg
    }
}

/// 进程上下文（含 satp：C2 两进程共享同一内核 Sv39 页表，值相同，
/// 但切换路径完整保存/恢复）。
#[derive(Clone, Copy)]
#[repr(C)]
pub struct ProcessContext {
    pub regs: [usize; 32],
    pub sepc: usize,
    pub satp: usize,
    /// 运行状态（Running/Blocked，C2）。
    pub state: ProcState,
    /// IPC 消息队列（C2）。
    pub queue: MessageQueue,
}

const _: () = {
    assert!(core::mem::offset_of!(ProcessContext, regs) == 0);
    assert!(core::mem::offset_of!(ProcessContext, sepc) == 256);
    assert!(core::mem::offset_of!(ProcessContext, satp) == 264);
    // state/queue 必须在 asm 不访问的尾部（>= 0x110）
    assert!(core::mem::offset_of!(ProcessContext, state) >= 0x110);
    assert!(core::mem::offset_of!(ProcessContext, queue) >= 0x110);
};

impl ProcessContext {
    pub const fn new() -> Self {
        Self {
            regs: [0; 32],
            sepc: 0,
            satp: 0,
            state: ProcState::Running,
            queue: MessageQueue::new(),
        }
    }
}

/// 固定进程数（C2：P1/P2 两个）。
pub const MAX_PROCS: usize = 2;

/// 单 hart 内核全局：进程表与当前 ctx 指针；`UnsafeCell` 包装承载
/// 运行期写入（`static` 要求 `Sync`，而 `UnsafeCell` 本身 `!Sync`）。
struct Procs(UnsafeCell<[ProcessContext; MAX_PROCS]>);
/// SAFETY：非 pub、单 hart 顺序执行（C1/C2 无多核、无并发路径）；
/// trap 入口/切换均在单一执行流内发生。
unsafe impl Sync for Procs {}

static PROCS: Procs = Procs(UnsafeCell::new([ProcessContext::new(); MAX_PROCS]));

/// 当前进程 ctx 指针（entry.S 按符号读写；Rust 侧经 .0.get() 访问）。
pub struct CurrentCtx(UnsafeCell<usize>);
/// SAFETY：同 Procs —— 单 hart 顺序执行。
unsafe impl Sync for CurrentCtx {}

#[no_mangle]
#[used]
pub static CURRENT_CTX: CurrentCtx = CurrentCtx(UnsafeCell::new(0));

/// 取进程上下文（可变）。
pub unsafe fn proc_ctx_mut(i: usize) -> &'static mut ProcessContext {
    // SAFETY：调用方保证无重叠借用（单 hart 顺序模型）。
    &mut (&mut *PROCS.0.get())[i]
}

/// 当前进程 ctx 指针（Rust 侧）。
pub fn current_ctx_ptr() -> usize {
    // SAFETY：单 hart 顺序执行。
    unsafe { *CURRENT_CTX.0.get() }
}

/// 切换当前进程（写 CURRENT_CTX；下一次 trap 返回按新 ctx 恢复）。
pub fn switch_to(i: usize) {
    // SAFETY：单 hart 顺序执行。
    unsafe {
        *CURRENT_CTX.0.get() = &(&*PROCS.0.get())[i] as *const ProcessContext as usize;
    }
}

/// 时间片轮转：找当前进程之后的第一个 Running 进程（Blocked 被跳过，
/// 不占时间片）。若没有任何 Running 进程（全部 Blocked = 调度死锁，
/// 属内核语义错误）返回 None，调用方打印诊断停机。
pub fn next_running(cur: usize) -> Option<usize> {
    unsafe {
        for step in 1..=MAX_PROCS {
            let p = (cur + step) % MAX_PROCS;
            if (&*PROCS.0.get())[p].state == ProcState::Running {
                return Some(p);
            }
        }
    }
    None
}
