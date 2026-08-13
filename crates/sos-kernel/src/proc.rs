//! 最小进程表与上下文切换（C1：固定 2 进程，P1/P2）。
//!
//! ProcessContext 布局契约：entry.S 按字节偏移访问 regs/sepc/satp
//! （regs @ 0..256、sepc @ 0x100、satp @ 0x108），offset_of! 静态断言守护。

use core::cell::UnsafeCell;

/// 进程上下文（含 satp：C1 两进程共享同一内核 Sv39 页表，值相同，
/// 但切换路径完整保存/恢复，为 C2 每进程页表留边界）。
#[derive(Clone, Copy)]
#[repr(C)]
pub struct ProcessContext {
    pub regs: [usize; 32],
    pub sepc: usize,
    pub satp: usize,
}

const _: () = {
    assert!(core::mem::offset_of!(ProcessContext, regs) == 0);
    assert!(core::mem::offset_of!(ProcessContext, sepc) == 256);
    assert!(core::mem::offset_of!(ProcessContext, satp) == 264);
};

impl ProcessContext {
    pub const fn new() -> Self {
        Self { regs: [0; 32], sepc: 0, satp: 0 }
    }
}

/// 固定进程数（C1：P1/P2 两个）。
pub const MAX_PROCS: usize = 2;

/// 单 hart 内核全局：进程表与当前 ctx 指针；`UnsafeCell` 包装承载
/// 运行期写入（`static` 要求 `Sync`，而 `UnsafeCell` 本身 `!Sync`）。
struct Procs(UnsafeCell<[ProcessContext; MAX_PROCS]>);
/// SAFETY：非 pub、单 hart 顺序执行（C1 无多核、无并发路径）；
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
