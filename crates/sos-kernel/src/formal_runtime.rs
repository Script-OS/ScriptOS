//! Formal SoS artifact 的 Process/Thread publication 与唯一 runtime storage。
//!
//! 这里不携带 legacy PID、per-Process message queue、watcher、ABI selector 或场景分支。
//! `FormalProcessPublication` 是不可复制的窄 token，只能投影本 artifact 的 exact
//! Process/Thread/HandleTable storage，以及同一个 [`ProductionRuntimeAuthority`] 内的
//! [`ProductionWaitCore`]。因此 StartCommit 不会制造第二张表，scheduler 也不能从调用者
//! payload 补造 current identity。
//!
//! dispatcher 按 exact current root 路由 bootstrap、Ready、普通 IPC 与 D90。M1 的调度
//! 仍使用固定 Thread 槽和原 WaitCore，不提供 generic scheduler 或 ThreadExit。
//! 已激活 ServicePager 的用户缺页在同一 gate 捕获到原 FaultWait，将 Thread 置为
//! FaultBlocked，并发布 MM Endpoint 的 fault readiness。MM 分类后，C4 可安装已承诺的
//! 匿名页并从原 PC 重试；Reject/Fail/Cancel 先冻结原 D90 目标，再消费该 fault。
//! PM 终态走整代屏障，MM 自身和 BootWired 不变量故障继续走既有 fatal 路由。

use core::{
    cell::UnsafeCell,
    mem::MaybeUninit,
    sync::atomic::{AtomicU8, Ordering},
};

use shared::kernel_abi::{ExecutionClass, HandleType, KernelStatus, TrapResultWords};

use crate::{
    capability::{HandleTable, ObjectRef, MAX_HANDLES_PER_PROCESS},
    ipc_core::{InvokeStartResult, PreparedBoundedReceive, ReplyCommit},
    lifecycle::{
        CurrentExecutionProjection, CurrentHartExecutionProjection, CurrentUserRangePermit,
        InitialThreadPublication, PreparedProcessThreadFreeze, ProcessHandleTableAccess,
        ProcessPublication, ProcessPublicationAccess, PublicationThreadFreezeState, StartFact,
    },
    production_runtime::{
        ProductionRuntimeAuthority, ProductionWaitCore, PRODUCTION_PROCESS_SLOTS,
        PRODUCTION_THREAD_SLOTS,
    },
    wait::{
        PreparedReadinessBatch, PreparedWaitResult, ReadinessPreviewWake, ThreadKey, WaitId,
        WakeBatch,
    },
};

#[cfg(any(test, target_arch = "riscv64"))]
use crate::production_runtime::{
    PreparedFormalActiveProviderReceive, PreparedFormalActiveProviderReply,
    PreparedFormalOrdinaryInvocationCancel,
};
#[cfg(feature = "formal-m1")]
use crate::ipc_core::PreparedPeerReply;

#[cfg(target_arch = "riscv64")]
use crate::{
    boot_generation::BootRootPolicy, formal_bootstrap::RelocatedBootstrapReceipt,
    lifecycle::FormalFirstVuExecution,
};
// Quiescent VS handlers retain the same RV64 UXL field as the D126 entry.
#[cfg(target_arch = "riscv64")]
use shared::boot_kernel::KERNEL_BOOTSTRAP_ENTRY_VSSTATUS;
#[cfg(target_arch = "riscv64")]
use shared::kernel_abi::{
    pack_wait_observation, ENDPOINT_OPERATION_RECEIVE, INVOCATION_RESULT_ENVELOPE_REVISION,
    RECEIVED_INVOCATION_ENVELOPE_REVISION, REPLY_OPERATION_COMMIT,
    START_PERMIT_READY_COMMIT_ELIGIBLE, START_PERMIT_READY_TERMINAL,
};

#[cfg(target_arch = "riscv64")]
extern "C" {
    fn formal_trap_entry() -> !;
    fn formal_dispatch_entry() -> !;
    fn formal_terminal_entry() -> !;
    fn formal_pm_terminal_entry(plan: *mut PreparedFormalPmTerminal) -> !;
    fn formal_restore_leaf() -> !;
    fn formal_kernel_idle_entry() -> !;
    fn formal_resumable_idle_entry() -> !;
    static __formal_text_start: u8;
    static __formal_text_bytes: u8;
}

const INVALID_SLOT: usize = usize::MAX;
#[cfg(not(feature = "c4-memory-import"))]
pub const FORMAL_RUNTIME_KERNEL_STACK_BYTES: usize = 256 * 1024;
/// The C4 resident/leaf profile increases the complete D130 reclaim scan's live depth.
/// Thread and idle storage use this same size; bootstrap and Native VU stacks are independent.
#[cfg(feature = "c4-memory-import")]
pub const FORMAL_RUNTIME_KERNEL_STACK_BYTES: usize = 512 * 1024;
pub const FORMAL_NON_IPC_STACK_RESERVE_BYTES: usize = 16 * 1024;
pub const FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES: usize =
    FORMAL_RUNTIME_KERNEL_STACK_BYTES - FORMAL_NON_IPC_STACK_RESERVE_BYTES;
const KERNEL_STACK_BYTES: usize = FORMAL_RUNTIME_KERNEL_STACK_BYTES;
const FORMAL_IPC_LIVE_SET_LIMIT_BYTES: usize = FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES;
const FORMAL_IPC_LIVE_SET_BYTES: usize =
    core::mem::size_of::<PreparedBoundedReceive<4, 6, PRODUCTION_THREAD_SLOTS>>()
        + core::mem::size_of::<PreparedFormalFutureWakeBatch>()
        + core::mem::size_of::<CurrentUserRangePermit<'static>>();
const FORMAL_TERMINAL_PUBLICATION_LIVE_SET_BYTES: usize =
    core::mem::size_of::<PreparedFormalTerminalPublication>();
#[cfg(any(test, feature = "formal-c3", feature = "formal-m1"))]
pub const FORMAL_TERMINAL_PHASE_A_LIVE_TOKEN_BYTES: usize =
    crate::boot_start::ORDINARY_D90_TERMINAL_TOKEN_SET_BYTES;
#[cfg(any(test, feature = "formal-c3", feature = "formal-m1"))]
pub const FORMAL_TERMINAL_PHASE_B_LIVE_TOKEN_BYTES: usize =
    crate::boot_start::ORDINARY_D90_COMMIT_PHASE_BYTES;

const _: () = {
    assert!(PRODUCTION_THREAD_SLOTS == 32);
    assert!(FORMAL_IPC_LIVE_SET_BYTES <= FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES);
    assert!(FORMAL_TERMINAL_PHASE_A_LIVE_TOKEN_BYTES <= FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES);
    assert!(FORMAL_TERMINAL_PHASE_B_LIVE_TOKEN_BYTES <= FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES);
    assert!(
        FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES + FORMAL_NON_IPC_STACK_RESERVE_BYTES
            <= FORMAL_RUNTIME_KERNEL_STACK_BYTES
    );
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum ProcessState {
    Vacant = 0,
    Reserved = 1,
    Live = 2,
    Retired = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum ThreadState {
    Vacant = 0,
    Reserved = 1,
    Ready = 2,
    Running = 3,
    /// WaitCore-backed wait. Formal B3e treats this as production `WaitingWaitCore`;
    /// this table has no legacy IPC wait.
    Waiting = 4,
    Frozen = 5,
    Retired = 7,
    /// Original FaultWait owns the fault identity; this state has no WaitId or queue.
    FaultBlocked = 8,
}

/// Formal Native RV64 trap frame。AddressSpace/satp 与 kernel stack 都不是用户寄存器，
/// 因而只保存在 scheduler publication 中。
#[derive(Clone, Copy)]
#[repr(C)]
pub struct NativeTrapFrame {
    pub regs: [usize; 32],
    pub sepc: usize,
    pub scause: usize,
    pub stval: usize,
}

impl NativeTrapFrame {
    const fn vacant() -> Self {
        Self {
            regs: [0; 32],
            sepc: 0,
            scause: 0,
            stval: 0,
        }
    }
}

const _: () = {
    assert!(core::mem::offset_of!(NativeTrapFrame, regs) == 0);
    assert!(core::mem::offset_of!(NativeTrapFrame, sepc) == 0x100);
    assert!(core::mem::offset_of!(NativeTrapFrame, scause) == 0x108);
    assert!(core::mem::offset_of!(NativeTrapFrame, stval) == 0x110);
    assert!(core::mem::size_of::<NativeTrapFrame>() == 0x118);
    assert!(core::mem::align_of::<NativeTrapFrame>() == 8);
};

pub const fn formal_trap_register_offset(register: usize) -> usize {
    assert!(register < 32);
    core::mem::offset_of!(NativeTrapFrame, regs) + register * core::mem::size_of::<usize>()
}

pub const FORMAL_TRAP_SEPC_OFFSET: usize = core::mem::offset_of!(NativeTrapFrame, sepc);
pub const FORMAL_TRAP_SCAUSE_OFFSET: usize = core::mem::offset_of!(NativeTrapFrame, scause);
pub const FORMAL_TRAP_STVAL_OFFSET: usize = core::mem::offset_of!(NativeTrapFrame, stval);

struct Process {
    state: ProcessState,
    generation: u32,
    address_space_satp: usize,
    handles: HandleTable<MAX_HANDLES_PER_PROCESS>,
    initial_thread: usize,
    live_threads: u16,
}

impl Process {
    const fn vacant() -> Self {
        Self {
            state: ProcessState::Vacant,
            generation: 0,
            address_space_satp: 0,
            handles: HandleTable::new(),
            initial_thread: INVALID_SLOT,
            live_threads: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct Thread {
    state: ThreadState,
    /// The sole kernel-owned wait identity for a blocked formal Thread.  A Waiting publication
    /// always carries the exact WaitCore identity; every runnable/terminal state clears it.
    wait: Option<WaitId>,
    generation: u32,
    process: usize,
    execution_class: ExecutionClass,
    frame: NativeTrapFrame,
}

impl Thread {
    const fn vacant() -> Self {
        Self {
            state: ThreadState::Vacant,
            wait: None,
            generation: 0,
            process: INVALID_SLOT,
            execution_class: ExecutionClass::None,
            frame: NativeTrapFrame::vacant(),
        }
    }
}

#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct KernelStack([u8; FORMAL_RUNTIME_KERNEL_STACK_BYTES]);

#[derive(Clone, Copy)]
struct LaunchReservation {
    process_slot: usize,
    process_generation: u32,
    thread_slot: usize,
    thread_generation: u32,
}

/// One exact Running publication captured before a terminal D90 mutates lifecycle and freezes the
/// Thread. It is not an exit authority; it only permits the post-D90 scheduler/VM edge to clear
/// the same current tuple after the exact Frozen publication is visible.
struct PreparedFormalTerminalDeschedule {
    process: ObjectRef,
    thread: ObjectRef,
    address_space_satp: usize,
    frame: usize,
    kernel_stack_top: usize,
    virtual_hart: u8,
    kernel_idle_satp: usize,
}

/// Move-only publication proof for the resumable MM wait edge.  Unlike the terminal token it
/// leaves the Process live: the exact Thread becomes Waiting with its WaitCore identity while the
/// scheduler current tuple is cleared for the idle address space.
struct PreparedFormalResumableDeschedule {
    process: ObjectRef,
    thread: ObjectRef,
    address_space_satp: usize,
    frame: usize,
    kernel_stack_top: usize,
    virtual_hart: u8,
    kernel_idle_satp: usize,
}

/// Fixed publication proof for the canonical idle-resume target.  The target is selected from the
/// fully preflighted WakeBatch; its exact WaitId remains owned by the Waiting Thread and batch.
#[derive(Clone, Copy)]
struct PreparedFormalResumableResume {
    target: PreparedFormalReadyTarget,
    virtual_hart: u8,
}

/// Move-only publication half of the first PM -> SYSTEM MM scheduler edge.
/// All slot/frame/stack identities are fixed before WaitCore may enter Registering.
struct PreparedFormalWaitSwitch {
    target_start: StartFact,
    from_process: ObjectRef,
    from_thread: ObjectRef,
    from_satp: usize,
    from_frame: usize,
    from_stack_top: usize,
    target_process: ObjectRef,
    target_thread: ObjectRef,
    target_satp: usize,
    target_frame: usize,
    target_stack_top: usize,
    virtual_hart: u8,
}

/// Move-only publication proof for the one MM-Ready handoff.  Unlike the PM -> MM wait token,
/// the source is still current and the target is already Waiting on the exact permit source.
/// It cannot be reused for idle resume or another scheduler edge.
struct PreparedFormalMmReadySwitch {
    mm_process: ObjectRef,
    mm_thread: ObjectRef,
    mm_satp: usize,
    mm_frame: usize,
    mm_stack_top: usize,
    pm_process: ObjectRef,
    pm_thread: ObjectRef,
    pm_satp: usize,
    pm_frame: usize,
    pm_stack_top: usize,
    pm_wait: WaitId,
    virtual_hart: u8,
}

/// Short-lived proof for one exact Native Ready publication. The scheduler derives every
/// field from the publication tables; callers cannot supply a frame, stack, or address space.
#[derive(Clone, Copy)]
struct PreparedFormalReadyTarget {
    process: ObjectRef,
    thread: ObjectRef,
    address_space_satp: usize,
    frame: usize,
    kernel_stack_top: usize,
    virtual_hart: u8,
}

impl PreparedFormalReadyTarget {
    pub(crate) const fn process(&self) -> ObjectRef {
        self.process
    }

    pub(crate) const fn thread(&self) -> ObjectRef {
        self.thread
    }

    pub(crate) const fn address_space_satp(&self) -> usize {
        self.address_space_satp
    }

    pub(crate) const fn frame(&self) -> usize {
        self.frame
    }

    pub(crate) const fn kernel_stack_top(&self) -> usize {
        self.kernel_stack_top
    }

    pub(crate) const fn virtual_hart(&self) -> u8 {
        self.virtual_hart
    }
}

/// Move-only proof for the generic Running -> Ready -> Running scheduler edge. Source and
/// target satp remain visible in the token for the later B2 VM/hardware composite.
struct PreparedFormalYield {
    source_process: ObjectRef,
    source_thread: ObjectRef,
    source_satp: usize,
    source_frame: usize,
    source_stack_top: usize,
    target: PreparedFormalReadyTarget,
}

impl PreparedFormalYield {
    pub(crate) const fn source_process(&self) -> ObjectRef {
        self.source_process
    }

    pub(crate) const fn source_thread(&self) -> ObjectRef {
        self.source_thread
    }

    pub(crate) const fn source_satp(&self) -> usize {
        self.source_satp
    }

    pub(crate) const fn source_frame(&self) -> usize {
        self.source_frame
    }

    pub(crate) const fn source_stack_top(&self) -> usize {
        self.source_stack_top
    }

    pub(crate) const fn target(&self) -> &PreparedFormalReadyTarget {
        &self.target
    }
}

struct PreparedFormalWake {
    wait: PreparedWaitResult,
    predicted: crate::wait::WaitResult,
    process: ObjectRef,
    thread: ObjectRef,
    address_space_satp: usize,
    frame: usize,
    kernel_stack_top: usize,
}

pub(crate) struct PreparedFormalFutureWake {
    preview: ReadinessPreviewWake,
    process: ObjectRef,
    thread: ObjectRef,
    address_space_satp: usize,
    frame: usize,
    kernel_stack_top: usize,
}

pub(crate) struct PreparedFormalFutureWakeBatch {
    entries: [MaybeUninit<PreparedFormalFutureWake>; PRODUCTION_THREAD_SLOTS],
    count: usize,
    wakes: WakeBatch<PRODUCTION_THREAD_SLOTS>,
}

impl PreparedFormalFutureWakeBatch {
    pub(crate) const fn wakes(&self) -> &WakeBatch<PRODUCTION_THREAD_SLOTS> {
        &self.wakes
    }
}

#[derive(Clone, Copy)]
struct PreparedFormalTerminalThread {
    key: ThreadKey,
    process: usize,
    execution_class: ExecutionClass,
    state: ThreadState,
    wait: Option<WaitId>,
}

enum PreparedFormalTerminalSuccessor {
    Ready(PreparedFormalReadyTarget),
    FutureWake {
        target: PreparedFormalReadyTarget,
        wait: WaitId,
    },
    ResumableIdle {
        kernel_idle_satp: usize,
    },
}

/// Short-lived publication proof for one ordinary SYSTEM-root terminal edge.  It fixes the D90
/// ThreadKey set, the current-relative successor decision and the complete future-wake preview;
/// no scheduler identity is rediscovered after the outer transaction begins mutating state.
#[must_use = "a formal terminal publication preview must be consumed under the same mutation gate"]
pub(crate) struct PreparedFormalTerminalPublication {
    process: ObjectRef,
    current_thread: ObjectRef,
    current_context: usize,
    current_address_space_satp: usize,
    current_kernel_stack_top: usize,
    virtual_hart: u8,
    anchor: usize,
    exiting: [Option<PreparedFormalTerminalThread>; PRODUCTION_THREAD_SLOTS],
    exiting_count: usize,
    threads_frozen: bool,
    // The batch is initialized directly in its final publication slot.  The bool is the
    // linear-consumption marker; the payload is intentionally left un-dropped after consume.
    future_wakes: MaybeUninit<PreparedFormalFutureWakeBatch>,
    future_wakes_present: bool,
    successor: PreparedFormalTerminalSuccessor,
}

/// Last-gate address-space proof for an ordinary terminal edge. It is intentionally separate
/// from the publication token so the expensive VM switch reservation is created only after all
/// D90, wake, current-execution, handle and trap checks have passed.
pub(crate) struct PreparedFormalOrdinaryTerminalAddressSpace {
    address_space: crate::lifecycle::PreparedAddressSpaceSwitch,
    exact_hardware_target_satp: usize,
}

/// PM's short-lived transaction stays on the suspended source stack until the idle-stack
/// continuation consumes it. Kernel stacks have independent, retained backing throughout D90.
#[repr(C, align(16))]
pub(crate) struct PreparedFormalPmTerminal {
    d90: MaybeUninit<crate::production_runtime::ProductionPreparedBootPmD90>,
    future_wakes: MaybeUninit<PreparedFormalFutureWakeBatch>,
    publication: MaybeUninit<PreparedFormalTerminalDeschedule>,
    address_space: MaybeUninit<crate::lifecycle::PreparedAddressSpaceSwitch>,
    fault_terminal: Option<crate::fault::PreparedFaultTerminal>,
}

fn pm_terminal_plan_within_source_stack(plan: usize, stack_top: usize) -> bool {
    let Some(bottom) = stack_top.checked_sub(KERNEL_STACK_BYTES) else {
        return false;
    };
    let Some(end) = plan.checked_add(core::mem::size_of::<PreparedFormalPmTerminal>()) else {
        return false;
    };
    plan != 0
        && plan % core::mem::align_of::<PreparedFormalPmTerminal>() == 0
        && plan >= bottom
        && end <= stack_top
}

/// Short-lived D90 storage shared by non-PM terminal edges and current-PM target Stop. The
/// state gate prevents either transaction from reusing an unfinished plan.
#[repr(C, align(16))]
pub(crate) struct FormalTerminalScratch {
    state: AtomicU8,
    _state_padding: [u8; 15],
    d90: MaybeUninit<crate::production_runtime::PreparedGenerationD90>,
    publication: MaybeUninit<PreparedFormalTerminalPublication>,
    address_space: MaybeUninit<PreparedFormalOrdinaryTerminalAddressSpace>,
}

const TERMINAL_SCRATCH_EMPTY: u8 = 0;
const TERMINAL_SCRATCH_WRITING: u8 = 1;
const TERMINAL_SCRATCH_ARMED: u8 = 2;
const TERMINAL_SCRATCH_CONSUMING: u8 = 3;

impl FormalTerminalScratch {
    unsafe fn init_in_place(target: *mut Self) {
        unsafe {
            core::ptr::addr_of_mut!((*target).state).write(AtomicU8::new(TERMINAL_SCRATCH_EMPTY));
            core::ptr::addr_of_mut!((*target)._state_padding).write([0; 15]);
        }
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    unsafe fn claim_writing(target: *mut Self) {
        if unsafe { &*core::ptr::addr_of!((*target).state) }
            .compare_exchange(
                TERMINAL_SCRATCH_EMPTY,
                TERMINAL_SCRATCH_WRITING,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            #[cfg(target_arch = "riscv64")]
            formal_runtime_stop();
            #[cfg(not(target_arch = "riscv64"))]
            panic!("formal terminal scratch lifecycle");
        }
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    unsafe fn arm(target: *mut Self) {
        if unsafe { &*core::ptr::addr_of!((*target).state) }
            .compare_exchange(
                TERMINAL_SCRATCH_WRITING,
                TERMINAL_SCRATCH_ARMED,
                Ordering::Release,
                Ordering::Acquire,
            )
            .is_err()
        {
            #[cfg(target_arch = "riscv64")]
            formal_runtime_stop();
            #[cfg(not(target_arch = "riscv64"))]
            panic!("formal terminal scratch lifecycle");
        }
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    unsafe fn claim_consuming(target: *mut Self) {
        if unsafe { &*core::ptr::addr_of!((*target).state) }
            .compare_exchange(
                TERMINAL_SCRATCH_ARMED,
                TERMINAL_SCRATCH_CONSUMING,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            #[cfg(target_arch = "riscv64")]
            formal_runtime_stop();
            #[cfg(not(target_arch = "riscv64"))]
            panic!("formal terminal scratch lifecycle");
        }
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    unsafe fn empty(target: *mut Self) {
        if unsafe { &*core::ptr::addr_of!((*target).state) }.load(Ordering::Acquire)
            != TERMINAL_SCRATCH_CONSUMING
        {
            #[cfg(target_arch = "riscv64")]
            formal_runtime_stop();
            #[cfg(not(target_arch = "riscv64"))]
            panic!("formal terminal scratch lifecycle");
        }
        // All plans have been consumed in place and no payload reference is used again. Erase
        // the MaybeUninit backing, including inactive wake entries and padding, before Empty
        // permits another terminal edge to reuse it. This does not drop or reconstruct a token.
        let bytes = target.cast::<u8>();
        for offset in core::mem::offset_of!(Self, d90)..core::mem::size_of::<Self>() {
            unsafe { bytes.add(offset).write_volatile(0) };
        }
        unsafe { &*core::ptr::addr_of!((*target).state) }
            .store(TERMINAL_SCRATCH_EMPTY, Ordering::Release);
    }

    #[cfg(all(feature = "c4-memory-import", any(test, target_arch = "riscv64")))]
    unsafe fn discard_writing(target: *mut Self) {
        let state = &*core::ptr::addr_of!((*target).state);
        if state.load(Ordering::Acquire) != TERMINAL_SCRATCH_WRITING {
            #[cfg(target_arch = "riscv64")]
            formal_runtime_stop();
            #[cfg(not(target_arch = "riscv64"))]
            panic!("formal stop scratch lifecycle");
        }
        let bytes = target.cast::<u8>();
        for offset in core::mem::offset_of!(Self, d90)..core::mem::size_of::<Self>() {
            bytes.add(offset).write_volatile(0);
        }
        state.store(TERMINAL_SCRATCH_EMPTY, Ordering::Release);
    }

    #[cfg(all(feature = "c4-memory-import", any(test, target_arch = "riscv64")))]
    unsafe fn consume_inline(target: *mut Self) {
        let state = &*core::ptr::addr_of!((*target).state);
        if state.compare_exchange(TERMINAL_SCRATCH_WRITING, TERMINAL_SCRATCH_CONSUMING,
            Ordering::AcqRel, Ordering::Acquire).is_err() {
            #[cfg(target_arch = "riscv64")]
            formal_runtime_stop();
            #[cfg(not(target_arch = "riscv64"))]
            panic!("formal stop scratch lifecycle");
        }
        Self::empty(target);
    }
}

const _: () = {
    assert!(!core::mem::needs_drop::<
        crate::production_runtime::ProductionPreparedBootPmD90,
    >());
    assert!(!core::mem::needs_drop::<PreparedFormalTerminalDeschedule>());
    assert!(!core::mem::needs_drop::<
        crate::lifecycle::PreparedAddressSpaceSwitch,
    >());
    assert!(core::mem::size_of::<PreparedFormalPmTerminal>() <= FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES);
    assert!(core::mem::align_of::<FormalTerminalScratch>() == 16);
    assert!(core::mem::offset_of!(FormalTerminalScratch, state) == 0);
    assert!(!core::mem::needs_drop::<FormalTerminalScratch>());
    // MaybeUninit suppresses Drop, so the container assertion alone does not cover its payloads.
    assert!(!core::mem::needs_drop::<
        crate::production_runtime::ProductionPreparedBootRootD90,
    >());
    #[cfg(feature = "c4-memory-import")]
    assert!(!core::mem::needs_drop::<
        crate::production_runtime::ProductionPreparedOrdinaryDynamicD90,
    >());
    assert!(!core::mem::needs_drop::<PreparedFormalTerminalPublication>());
    assert!(!core::mem::needs_drop::<PreparedFormalFutureWakeBatch>());
    assert!(!core::mem::needs_drop::<PreparedFormalFutureWake>());
    assert!(!core::mem::needs_drop::<
        PreparedFormalOrdinaryTerminalAddressSpace,
    >());
};

/// Operation-local storage for the ordinary InvokeStart route. It keeps the prepared IPC/bulk start,
/// future wake batch and existing commit result in one same-trap linear container so the leaf does not
/// retain the large aggregate on its stack.
#[cfg(any(test, target_arch = "riscv64"))]
#[repr(C, align(16))]
struct FormalMmStartScratch {
    state: AtomicU8,
    _state_padding: [u8; 15],
    prepared: MaybeUninit<crate::production_runtime::PreparedFormalOrdinaryInvokeStart>,
    future_wakes: MaybeUninit<PreparedFormalFutureWakeBatch>,
    result: MaybeUninit<InvokeStartResult<PRODUCTION_THREAD_SLOTS>>,
}

/// One trap's BootServiceSet StartCommit workspace. It retains the original publication and
/// abort proofs without making them a second authority or a resumable journal.
#[cfg(any(test, target_arch = "riscv64"))]
#[repr(C, align(16))]
struct FormalBootStartScratch {
    state: AtomicU8,
    operation: MaybeUninit<
        crate::boot_start::BootStartScratch<
            { crate::production_runtime::PRODUCTION_PUBLICATION_PERMITS },
        >,
    >,
}

#[cfg(any(test, target_arch = "riscv64"))]
impl FormalBootStartScratch {
    unsafe fn init_in_place(target: *mut Self) {
        unsafe { core::ptr::addr_of_mut!((*target).state).write(AtomicU8::new(0)) };
    }

    unsafe fn claim(target: *mut Self) {
        assert_eq!(
            unsafe { &*core::ptr::addr_of!((*target).state) }.compare_exchange(
                0,
                1,
                Ordering::AcqRel,
                Ordering::Acquire
            ),
            Ok(0),
            "boot Start scratch reentry"
        );
        unsafe {
            crate::boot_start::BootStartScratch::init_in_place(&mut *core::ptr::addr_of_mut!(
                (*target).operation
            ));
        }
    }

    unsafe fn empty(target: *mut Self) {
        assert_eq!(
            unsafe { &*core::ptr::addr_of!((*target).state) }.load(Ordering::Acquire),
            1
        );
        // The call has returned and all original plans were consumed or discarded. The backing
        // is MaybeUninit, so erasing stale proof bytes never creates an invalid live Rust value.
        let bytes = unsafe { core::ptr::addr_of_mut!((*target).operation).cast::<u8>() };
        for offset in 0..core::mem::size_of::<
            crate::boot_start::BootStartScratch<
                { crate::production_runtime::PRODUCTION_PUBLICATION_PERMITS },
            >,
        >() {
            unsafe { bytes.add(offset).write_volatile(0) };
        }
        unsafe { &*core::ptr::addr_of!((*target).state) }.store(0, Ordering::Release);
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
const _: () = assert!(!core::mem::needs_drop::<
    crate::boot_start::BootStartScratch<
        { crate::production_runtime::PRODUCTION_PUBLICATION_PERMITS },
    >,
>());

const MM_START_SCRATCH_EMPTY: u8 = 0;
const MM_START_SCRATCH_WRITING: u8 = 1;

#[cfg(any(test, target_arch = "riscv64"))]
impl FormalMmStartScratch {
    unsafe fn init_in_place(target: *mut Self) {
        unsafe {
            core::ptr::addr_of_mut!((*target).state).write(AtomicU8::new(MM_START_SCRATCH_EMPTY));
            core::ptr::addr_of_mut!((*target)._state_padding).write([0; 15]);
        }
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    unsafe fn claim_writing(target: *mut Self) {
        if unsafe { &*core::ptr::addr_of!((*target).state) }
            .compare_exchange(
                MM_START_SCRATCH_EMPTY,
                MM_START_SCRATCH_WRITING,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            #[cfg(target_arch = "riscv64")]
            formal_runtime_stop();
            #[cfg(not(target_arch = "riscv64"))]
            panic!("formal MM Start scratch reentry");
        }
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    unsafe fn empty(target: *mut Self) {
        if unsafe { &*core::ptr::addr_of!((*target).state) }
            .compare_exchange(
                MM_START_SCRATCH_WRITING,
                MM_START_SCRATCH_EMPTY,
                Ordering::Release,
                Ordering::Acquire,
            )
            .is_err()
        {
            #[cfg(target_arch = "riscv64")]
            formal_runtime_stop();
            #[cfg(not(target_arch = "riscv64"))]
            panic!("formal MM Start scratch lifecycle");
        }
    }

    #[cfg(test)]
    fn state_for_test(&self) -> u8 {
        self.state.load(Ordering::Acquire)
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
const _: () = {
    assert!(core::mem::offset_of!(FormalMmStartScratch, state) == 0);
    assert!(core::mem::align_of::<FormalMmStartScratch>() == 16);
    assert!(core::mem::size_of::<FormalMmStartScratch>() % 16 == 0);
    assert!(!core::mem::needs_drop::<
        crate::production_runtime::PreparedFormalOrdinaryInvokeStart,
    >());
    assert!(!core::mem::needs_drop::<PreparedFormalFutureWakeBatch>());
    assert!(!core::mem::needs_drop::<
        InvokeStartResult<PRODUCTION_THREAD_SLOTS>,
    >());
    // A rejected Start has no initialized IPC token; its storage can hold the bounded failure
    // transaction until all future wakes are delivered in this same trap.
    assert!(
        core::mem::size_of::<
            crate::boot_generation_ledger::PreparedBootAuditCapacityFailure<
                PRODUCTION_THREAD_SLOTS,
            >,
        >() <= core::mem::size_of::<crate::production_runtime::PreparedFormalOrdinaryInvokeStart>()
    );
    assert!(
        core::mem::align_of::<
            crate::boot_generation_ledger::PreparedBootAuditCapacityFailure<
                PRODUCTION_THREAD_SLOTS,
            >,
        >() <= core::mem::align_of::<crate::production_runtime::PreparedFormalOrdinaryInvokeStart>(
        )
    );
    type MmReadyCommit = crate::boot_generation_ledger::BootGenerationWaitCommit<
        crate::boot_generation_ledger::BootGenerationHealth,
        PRODUCTION_THREAD_SLOTS,
    >;
    assert!(
        core::mem::size_of::<MmReadyCommit>()
            <= core::mem::size_of::<crate::production_runtime::PreparedFormalOrdinaryInvokeStart>()
    );
    assert!(
        core::mem::align_of::<MmReadyCommit>()
            <= core::mem::align_of::<crate::production_runtime::PreparedFormalOrdinaryInvokeStart>(
            )
    );
    assert!(!core::mem::needs_drop::<MmReadyCommit>());
    assert!(!core::mem::needs_drop::<FormalMmStartScratch>());
    assert!(!core::mem::needs_drop::<
        crate::boot_generation_ledger::PreparedBootAuditCapacityFailure<PRODUCTION_THREAD_SLOTS>,
    >());
};

/// Operation-local storage shared by provider Reply and caller Cancel. The authenticated attempt,
/// optional future-wake proof and existing commit result remain in one same-trap container from
/// prepare through trap-frame publication. No field is a recovery journal or cross-trap token.
#[cfg(any(test, target_arch = "riscv64"))]
const FORMAL_IPC_TERMINAL_PREPARED_BYTES: usize = {
    let reply = core::mem::size_of::<PreparedFormalActiveProviderReply>();
    let cancel = core::mem::size_of::<PreparedFormalOrdinaryInvocationCancel>();
    #[cfg(feature = "formal-m1")]
    let peer = core::mem::size_of::<PreparedPeerReply<PRODUCTION_THREAD_SLOTS>>();
    #[cfg(not(feature = "formal-m1"))]
    let peer = 0;
    let local = if reply > cancel { reply } else { cancel };
    if local > peer { local } else { peer }
};

#[cfg(any(test, target_arch = "riscv64"))]
#[repr(C, align(16))]
struct FormalProviderReplyScratch {
    state: AtomicU8,
    _state_padding: [u8; 15],
    prepared: MaybeUninit<[u8; FORMAL_IPC_TERMINAL_PREPARED_BYTES]>,
    future_wakes: MaybeUninit<PreparedFormalFutureWakeBatch>,
    result: MaybeUninit<ReplyCommit<PRODUCTION_THREAD_SLOTS>>,
}

const MM_REPLY_SCRATCH_EMPTY: u8 = 0;
const MM_REPLY_SCRATCH_WRITING: u8 = 1;

#[cfg(any(test, target_arch = "riscv64"))]
impl FormalProviderReplyScratch {
    unsafe fn init_in_place(target: *mut Self) {
        unsafe {
            core::ptr::addr_of_mut!((*target).state).write(AtomicU8::new(MM_REPLY_SCRATCH_EMPTY));
            core::ptr::addr_of_mut!((*target)._state_padding).write([0; 15]);
        }
    }

    unsafe fn claim_writing(target: *mut Self) {
        if unsafe { &*core::ptr::addr_of!((*target).state) }
            .compare_exchange(
                MM_REPLY_SCRATCH_EMPTY,
                MM_REPLY_SCRATCH_WRITING,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            #[cfg(target_arch = "riscv64")]
            formal_runtime_stop();
            #[cfg(not(target_arch = "riscv64"))]
            panic!("formal MM Reply scratch reentry");
        }
    }

    unsafe fn empty(target: *mut Self) {
        if unsafe { &*core::ptr::addr_of!((*target).state) }
            .compare_exchange(
                MM_REPLY_SCRATCH_WRITING,
                MM_REPLY_SCRATCH_EMPTY,
                Ordering::Release,
                Ordering::Acquire,
            )
            .is_err()
        {
            #[cfg(target_arch = "riscv64")]
            formal_runtime_stop();
            #[cfg(not(target_arch = "riscv64"))]
            panic!("formal MM Reply scratch lifecycle");
        }
    }

    #[cfg(test)]
    fn state_for_test(&self) -> u8 {
        self.state.load(Ordering::Acquire)
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
const _: () = {
    assert!(core::mem::offset_of!(FormalProviderReplyScratch, state) == 0);
    assert!(core::mem::align_of::<FormalProviderReplyScratch>() == 16);
    assert!(core::mem::size_of::<FormalProviderReplyScratch>() % 16 == 0);
    assert!(!core::mem::needs_drop::<PreparedFormalActiveProviderReply>());
    assert!(!core::mem::needs_drop::<
        PreparedFormalOrdinaryInvocationCancel,
    >());
    assert!(core::mem::align_of::<PreparedFormalOrdinaryInvocationCancel>() <= 16);
    assert!(core::mem::align_of::<PreparedFormalActiveProviderReply>() <= 16);
    #[cfg(feature = "formal-m1")]
    assert!(core::mem::align_of::<PreparedPeerReply<PRODUCTION_THREAD_SLOTS>>() <= 16);
    #[cfg(feature = "formal-m1")]
    assert!(!core::mem::needs_drop::<PreparedPeerReply<PRODUCTION_THREAD_SLOTS>>());
    assert!(core::mem::offset_of!(FormalProviderReplyScratch, prepared) % 16 == 0);
    assert!(
        core::mem::size_of::<crate::wait::WakeBatch<PRODUCTION_THREAD_SLOTS>>()
            <= core::mem::size_of::<ReplyCommit<PRODUCTION_THREAD_SLOTS>>()
    );
    assert!(
        core::mem::align_of::<crate::wait::WakeBatch<PRODUCTION_THREAD_SLOTS>>()
            <= core::mem::align_of::<ReplyCommit<PRODUCTION_THREAD_SLOTS>>()
    );
    assert!(!core::mem::needs_drop::<PreparedFormalFutureWakeBatch>());
    assert!(!core::mem::needs_drop::<ReplyCommit<PRODUCTION_THREAD_SLOTS>>());
    assert!(!core::mem::needs_drop::<FormalProviderReplyScratch>());
};

/// Operation-local storage for the active-MM Receive route.  It is same-trap scratch only: no
/// field is a journal or a cross-trap token, and the state must return to Empty before reply
/// handoff. The original Receive proof stays in place through effect-free revalidation and
/// commit, so the trap never recreates a large aggregate on the kernel stack.
#[cfg(any(test, target_arch = "riscv64"))]
#[repr(C, align(16))]
struct FormalProviderReceiveScratch {
    state: AtomicU8,
    _state_padding: [u8; 15],
    prepared: MaybeUninit<PreparedFormalActiveProviderReceive>,
    future_wakes: MaybeUninit<PreparedFormalFutureWakeBatch>,
    result: MaybeUninit<crate::ipc_core::BoundedReceiveCommitOutcome<PRODUCTION_THREAD_SLOTS>>,
}

const MM_RECEIVE_SCRATCH_EMPTY: u8 = 0;
const MM_RECEIVE_SCRATCH_WRITING: u8 = 1;

#[cfg(any(test, target_arch = "riscv64"))]
impl FormalProviderReceiveScratch {
    unsafe fn init_in_place(target: *mut Self) {
        unsafe {
            core::ptr::addr_of_mut!((*target).state).write(AtomicU8::new(MM_RECEIVE_SCRATCH_EMPTY));
            core::ptr::addr_of_mut!((*target)._state_padding).write([0; 15]);
        }
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    unsafe fn claim_writing(target: *mut Self) {
        if unsafe { &*core::ptr::addr_of!((*target).state) }
            .compare_exchange(
                MM_RECEIVE_SCRATCH_EMPTY,
                MM_RECEIVE_SCRATCH_WRITING,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            #[cfg(target_arch = "riscv64")]
            formal_runtime_stop();
            #[cfg(not(target_arch = "riscv64"))]
            panic!("formal MM Receive scratch reentry");
        }
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    unsafe fn empty(target: *mut Self) {
        if unsafe { &*core::ptr::addr_of!((*target).state) }
            .compare_exchange(
                MM_RECEIVE_SCRATCH_WRITING,
                MM_RECEIVE_SCRATCH_EMPTY,
                Ordering::Release,
                Ordering::Acquire,
            )
            .is_err()
        {
            #[cfg(target_arch = "riscv64")]
            formal_runtime_stop();
            #[cfg(not(target_arch = "riscv64"))]
            panic!("formal MM Receive scratch lifecycle");
        }
    }

    #[cfg(test)]
    fn state_for_test(&self) -> u8 {
        self.state.load(Ordering::Acquire)
    }
}

#[cfg(any(test, target_arch = "riscv64"))]
const _: () = {
    assert!(core::mem::offset_of!(FormalProviderReceiveScratch, state) == 0);
    assert!(core::mem::align_of::<FormalProviderReceiveScratch>() == 16);
    assert!(core::mem::size_of::<FormalProviderReceiveScratch>() % 16 == 0);
    assert!(!core::mem::needs_drop::<PreparedFormalActiveProviderReceive>());
    assert!(!core::mem::needs_drop::<PreparedFormalFutureWakeBatch>());
    assert!(!core::mem::needs_drop::<
        crate::ipc_core::BoundedReceiveCommitOutcome<PRODUCTION_THREAD_SLOTS>,
    >());
    assert!(!core::mem::needs_drop::<FormalProviderReceiveScratch>());
};

impl PreparedFormalOrdinaryTerminalAddressSpace {
    pub(crate) unsafe fn address_space_slot(
        output: *mut Self,
    ) -> *mut crate::lifecycle::PreparedAddressSpaceSwitch {
        core::ptr::addr_of_mut!((*output).address_space)
    }

    pub(crate) unsafe fn write_exact_hardware_target_satp(output: *mut Self, satp: usize) {
        assert!(satp != 0);
        core::ptr::addr_of_mut!((*output).exact_hardware_target_satp).write(satp);
    }

    pub(crate) const fn new(
        address_space: crate::lifecycle::PreparedAddressSpaceSwitch,
        exact_hardware_target_satp: usize,
    ) -> Self {
        assert!(exact_hardware_target_satp != 0);
        Self {
            address_space,
            exact_hardware_target_satp,
        }
    }

    pub(crate) const fn exact_hardware_target_satp(&self) -> usize {
        self.exact_hardware_target_satp
    }

    pub(crate) const fn resumes_idle(&self) -> bool {
        self.address_space.target_satp().is_none()
    }

    pub(crate) fn into_address_space(self) -> crate::lifecycle::PreparedAddressSpaceSwitch {
        self.address_space
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    unsafe fn commit_in_place(
        &mut self,
        runtime: *mut FormalRuntime,
        switch_hardware: impl FnOnce(Option<usize>),
    ) {
        unsafe {
            ProductionRuntimeAuthority::commit_formal_address_space_switch_in_place(
                runtime,
                &mut self.address_space,
                switch_hardware,
            )
        }
    }
}

impl PreparedFormalTerminalPublication {
    pub(crate) const fn successor_target(&self) -> Option<(ObjectRef, ObjectRef, usize)> {
        match self.successor {
            PreparedFormalTerminalSuccessor::Ready(target)
            | PreparedFormalTerminalSuccessor::FutureWake { target, .. } => {
                Some((target.process, target.thread, target.address_space_satp))
            }
            PreparedFormalTerminalSuccessor::ResumableIdle { .. } => None,
        }
    }

    pub(crate) const fn resumable_idle_satp(&self) -> Option<usize> {
        match self.successor {
            PreparedFormalTerminalSuccessor::ResumableIdle { kernel_idle_satp } => {
                Some(kernel_idle_satp)
            }
            _ => None,
        }
    }
}

struct PreparedFormalWakeBatch {
    entries: [MaybeUninit<PreparedFormalWake>; PRODUCTION_THREAD_SLOTS],
    count: usize,
}

impl PreparedFormalMmReadySwitch {
    const fn pm_wait(&self) -> WaitId {
        self.pm_wait
    }
}

impl PreparedFormalWaitSwitch {
    const fn target_start(&self) -> StartFact {
        self.target_start
    }
}

/// Formal artifact 的唯一 scheduler/publication 真值。它与 runtime aggregate 共处一块
/// 不移动的 static storage，但保持在 aggregate 外，允许 lifecycle 在持有 caller table 时
/// 只投影另一个 exact slot，而不制造覆盖整表的竞争 `&mut`。
struct FormalPublicationState {
    processes: [Process; PRODUCTION_PROCESS_SLOTS],
    threads: [Thread; PRODUCTION_THREAD_SLOTS],
    kernel_stacks: [KernelStack; PRODUCTION_THREAD_SLOTS],
    reservations: [Option<LaunchReservation>; PRODUCTION_PROCESS_SLOTS],
    current_thread: usize,
    current_context: usize,
    current_address_space_satp: usize,
    current_kernel_stack_top: usize,
    /// Immutable bootstrap ABI v1.1 route identity. It has no authority without a matching exact
    /// Running scheduler publication.
    virtual_hart: u8,
    /// Immutable D126 bootstrap/kernel-idle translation root. Only the verified relocated
    /// bootstrap receipt may initialize it, before First VU publishes a current execution.
    kernel_idle_satp: usize,
}

impl FormalPublicationState {
    fn preflight_formal_ready_target(
        &self,
        process: ObjectRef,
        thread: ObjectRef,
    ) -> Result<PreparedFormalReadyTarget, KernelStatus> {
        if process.kind != HandleType::Process || thread.kind != HandleType::Thread {
            return Err(KernelStatus::WrongHandleType);
        }
        let process_slot = process.slot as usize;
        let thread_slot = thread.slot as usize;
        if process_slot >= PRODUCTION_PROCESS_SLOTS || thread_slot >= PRODUCTION_THREAD_SLOTS {
            return Err(KernelStatus::InvalidHandle);
        }
        if self.virtual_hart == 0 || self.virtual_hart >= 64 {
            return Err(KernelStatus::OperationDenied);
        }
        let process_record = &self.processes[process_slot];
        let thread_record = &self.threads[thread_slot];
        if process_record.state != ProcessState::Live
            || process_record.generation != process.generation
            || process_record.live_threads == 0
            || process_record.address_space_satp == 0
            || process_record.initial_thread != thread_slot
            || thread_record.state != ThreadState::Ready
            || thread_record.wait.is_some()
            || thread_record.generation != thread.generation
            || thread_record.process != process_slot
            || thread_record.execution_class != ExecutionClass::NativeRv64Integer
        {
            return Err(KernelStatus::StalePermit);
        }
        let frame = core::ptr::addr_of!(thread_record.frame) as usize;
        let stack = unsafe {
            core::ptr::addr_of!(self.kernel_stacks)
                .cast::<KernelStack>()
                .add(thread_slot) as usize
        };
        let kernel_stack_top = stack
            .checked_add(KERNEL_STACK_BYTES)
            .ok_or(KernelStatus::ResourceExhausted)?;
        if frame == 0 || frame & 7 != 0 || kernel_stack_top & 15 != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedFormalReadyTarget {
            process,
            thread,
            address_space_satp: process_record.address_space_satp,
            frame,
            kernel_stack_top,
            virtual_hart: self.virtual_hart,
        })
    }

    /// Bounded, stateless Ready scan. A current thread starts strictly after its slot and wraps;
    /// an idle publication starts at slot zero. A Ready record that fails validation is rejected,
    /// rather than silently skipped as a different candidate.
    fn preflight_formal_next_ready_target(
        &self,
        mut admit: impl FnMut(&PreparedFormalReadyTarget) -> Result<bool, KernelStatus>,
    ) -> Result<PreparedFormalReadyTarget, KernelStatus> {
        let current = self.current_thread;
        if current < PRODUCTION_THREAD_SLOTS {
            if self.current_context == 0
                || self.current_address_space_satp == 0
                || self.current_kernel_stack_top == 0
            {
                return Err(KernelStatus::WrongState);
            }
        } else if self.current_context != 0
            || self.current_address_space_satp != 0
            || self.current_kernel_stack_top != 0
        {
            return Err(KernelStatus::WrongState);
        }
        let start = if current < PRODUCTION_THREAD_SLOTS {
            (current + 1) % PRODUCTION_THREAD_SLOTS
        } else {
            0
        };
        let count = if current < PRODUCTION_THREAD_SLOTS {
            PRODUCTION_THREAD_SLOTS - 1
        } else {
            PRODUCTION_THREAD_SLOTS
        };
        for offset in 0..count {
            let slot = (start + offset) % PRODUCTION_THREAD_SLOTS;
            let thread = &self.threads[slot];
            if thread.state != ThreadState::Ready {
                continue;
            }
            let process_slot = thread.process;
            if process_slot >= PRODUCTION_PROCESS_SLOTS {
                return Err(KernelStatus::StalePermit);
            }
            let process = &self.processes[process_slot];
            let process_ref =
                ObjectRef::new(HandleType::Process, process_slot as u32, process.generation)
                    .ok_or(KernelStatus::StalePermit)?;
            let thread_ref = ObjectRef::new(HandleType::Thread, slot as u32, thread.generation)
                .ok_or(KernelStatus::StalePermit)?;
            let target = self.preflight_formal_ready_target(process_ref, thread_ref)?;
            if admit(&target)? {
                return Ok(target);
            }
        }
        Err(KernelStatus::WouldBlock)
    }

    /// Canonical idle resume selection.  WakeBatch entries are still Waiting in publication
    /// until the commit tail, so they are treated as a bounded virtual Ready set here.  The
    /// lowest slot wins, exactly matching the idle Ready scan; no waiter identity is rediscovered
    /// from the ledger or from the timer trap payload.
    fn preflight_formal_next_ready_target_after_wake(
        &self,
        wakes: &PreparedFormalWakeBatch,
        mut admit: impl FnMut(&PreparedFormalReadyTarget) -> Result<bool, KernelStatus>,
    ) -> Result<PreparedFormalReadyTarget, KernelStatus> {
        if self.current_thread < PRODUCTION_THREAD_SLOTS
            || self.current_context != 0
            || self.current_address_space_satp != 0
            || self.current_kernel_stack_top != 0
        {
            return Err(KernelStatus::WrongState);
        }
        for slot in 0..PRODUCTION_THREAD_SLOTS {
            let waking = (0..wakes.count).find_map(|index| {
                // SAFETY: every entry below count is initialized by wake preflight.
                let entry = unsafe { wakes.entries[index].assume_init_ref() };
                (entry.thread.slot as usize == slot).then_some(entry)
            });
            let thread = &self.threads[slot];
            if let Some(entry) = waking {
                if thread.state != ThreadState::Waiting || thread.wait != Some(entry.wait.wait()) {
                    return Err(KernelStatus::StalePermit);
                }
                let target = PreparedFormalReadyTarget {
                    process: entry.process,
                    thread: entry.thread,
                    address_space_satp: entry.address_space_satp,
                    frame: entry.frame,
                    kernel_stack_top: entry.kernel_stack_top,
                    virtual_hart: self.virtual_hart,
                };
                if admit(&target)? {
                    return Ok(target);
                }
                continue;
            }
            if thread.state != ThreadState::Ready {
                continue;
            }
            let process_slot = thread.process;
            if process_slot >= PRODUCTION_PROCESS_SLOTS {
                return Err(KernelStatus::StalePermit);
            }
            let process = &self.processes[process_slot];
            let process_ref =
                ObjectRef::new(HandleType::Process, process_slot as u32, process.generation)
                    .ok_or(KernelStatus::StalePermit)?;
            let thread_ref = ObjectRef::new(HandleType::Thread, slot as u32, thread.generation)
                .ok_or(KernelStatus::StalePermit)?;
            let target = self.preflight_formal_ready_target(process_ref, thread_ref)?;
            if admit(&target)? {
                return Ok(target);
            }
        }
        Err(KernelStatus::WouldBlock)
    }

    /// Preview-aware sibling used by external-interrupt idle delivery. Future WaitCore wakes are
    /// still Waiting in the live publication, so the canonical lowest slot is selected from the
    /// immutable preview plus the existing Ready set before either authority mutates.
    fn preflight_formal_next_ready_target_after_future_wake(
        &self,
        wakes: &PreparedFormalFutureWakeBatch,
        admit: impl FnMut(&PreparedFormalReadyTarget) -> Result<bool, KernelStatus>,
    ) -> Result<PreparedFormalReadyTarget, KernelStatus> {
        if self.current_thread < PRODUCTION_THREAD_SLOTS
            || self.current_context != 0
            || self.current_address_space_satp != 0
            || self.current_kernel_stack_top != 0
        {
            return Err(KernelStatus::WrongState);
        }
        self.preflight_formal_ready_target_from_future_wakes(wakes, admit)
    }

    fn preflight_formal_ready_target_from_future_wakes(
        &self,
        wakes: &PreparedFormalFutureWakeBatch,
        mut admit: impl FnMut(&PreparedFormalReadyTarget) -> Result<bool, KernelStatus>,
    ) -> Result<PreparedFormalReadyTarget, KernelStatus> {
        for slot in 0..PRODUCTION_THREAD_SLOTS {
            let waking = (0..wakes.count).find_map(|index| {
                // SAFETY: every entry below count is initialized by future-wake preflight.
                let entry = unsafe { wakes.entries[index].assume_init_ref() };
                (entry.thread.slot as usize == slot).then_some(entry)
            });
            let thread = &self.threads[slot];
            if let Some(entry) = waking {
                if thread.state != ThreadState::Waiting || thread.wait != Some(entry.preview.wait())
                {
                    return Err(KernelStatus::StalePermit);
                }
                let target = PreparedFormalReadyTarget {
                    process: entry.process,
                    thread: entry.thread,
                    address_space_satp: entry.address_space_satp,
                    frame: entry.frame,
                    kernel_stack_top: entry.kernel_stack_top,
                    virtual_hart: self.virtual_hart,
                };
                if admit(&target)? {
                    return Ok(target);
                }
                continue;
            }
            if thread.state != ThreadState::Ready {
                continue;
            }
            let process_slot = thread.process;
            if process_slot >= PRODUCTION_PROCESS_SLOTS {
                return Err(KernelStatus::StalePermit);
            }
            let process = &self.processes[process_slot];
            let process_ref =
                ObjectRef::new(HandleType::Process, process_slot as u32, process.generation)
                    .ok_or(KernelStatus::StalePermit)?;
            let thread_ref = ObjectRef::new(HandleType::Thread, slot as u32, thread.generation)
                .ok_or(KernelStatus::StalePermit)?;
            let target = self.preflight_formal_ready_target(process_ref, thread_ref)?;
            if admit(&target)? {
                return Ok(target);
            }
        }
        Err(KernelStatus::WouldBlock)
    }

    /// Readiness-preemption selection for the future-wake batch the running root commits on
    /// this same edge.  The target is the lowest waking slot that is not the current thread;
    /// the batch is still Waiting in publication, so the caller must run the wake commit
    /// before consuming the target.  Already-Ready threads outside the batch never preempt
    /// this edge, and an empty or self-only batch yields `None` so the caller keeps its
    /// original restore.
    fn preflight_formal_readiness_preemption_target(
        &self,
        wakes: &PreparedFormalFutureWakeBatch,
        current_slot: usize,
        mut admit: impl FnMut(&PreparedFormalReadyTarget) -> Result<bool, KernelStatus>,
    ) -> Result<Option<PreparedFormalReadyTarget>, KernelStatus> {
        for slot in 0..PRODUCTION_THREAD_SLOTS {
            if slot == current_slot {
                continue;
            }
            let waking = (0..wakes.count).find_map(|index| {
                // SAFETY: every entry below count is initialized by future-wake preflight.
                let entry = unsafe { wakes.entries[index].assume_init_ref() };
                (entry.thread.slot as usize == slot).then_some(entry)
            });
            let Some(entry) = waking else {
                continue;
            };
            let target = PreparedFormalReadyTarget {
                process: entry.process,
                thread: entry.thread,
                address_space_satp: entry.address_space_satp,
                frame: entry.frame,
                kernel_stack_top: entry.kernel_stack_top,
                virtual_hart: self.virtual_hart,
            };
            if admit(&target)? {
                return Ok(Some(target));
            }
        }
        Ok(None)
    }

    /// Publication half of the readiness-preemption Yield edge.  The source tuple is the exact
    /// current Running root the caller already revalidated; `assert_formal_yield_commit_ready`
    /// re-runs every assertion inside the fail-stop tail before the first mutation.
    fn preflight_formal_readiness_preemption_yield(
        &self,
        target: PreparedFormalReadyTarget,
    ) -> Result<PreparedFormalYield, KernelStatus> {
        let source_slot = self.current_thread;
        if source_slot >= PRODUCTION_THREAD_SLOTS {
            return Err(KernelStatus::WrongState);
        }
        let source_thread_record = &self.threads[source_slot];
        let source_process_slot = source_thread_record.process;
        if source_process_slot >= PRODUCTION_PROCESS_SLOTS {
            return Err(KernelStatus::WrongState);
        }
        let source_process_record = &self.processes[source_process_slot];
        let source_process = ObjectRef::new(
            HandleType::Process,
            source_process_slot as u32,
            source_process_record.generation,
        )
        .ok_or(KernelStatus::WrongState)?;
        let source_thread = ObjectRef::new(
            HandleType::Thread,
            source_slot as u32,
            source_thread_record.generation,
        )
        .ok_or(KernelStatus::WrongState)?;
        Ok(PreparedFormalYield {
            source_process,
            source_thread,
            source_satp: self.current_address_space_satp,
            source_frame: self.current_context,
            source_stack_top: self.current_kernel_stack_top,
            target,
        })
    }

    /// Prepare the generic Yield edge, including the exact current Running tuple and the next
    /// target. If no other Ready thread exists, the current thread is the only legal self target.
    fn preflight_formal_yield(
        &self,
        admit: impl FnMut(&PreparedFormalReadyTarget) -> Result<bool, KernelStatus>,
    ) -> Result<PreparedFormalYield, KernelStatus> {
        if self.virtual_hart == 0 || self.virtual_hart >= 64 {
            return Err(KernelStatus::OperationDenied);
        }
        let current_slot = self.current_thread;
        if current_slot >= PRODUCTION_THREAD_SLOTS {
            return Err(KernelStatus::WrongState);
        }
        let current_thread_record = &self.threads[current_slot];
        let current_process_slot = current_thread_record.process;
        if current_process_slot >= PRODUCTION_PROCESS_SLOTS {
            return Err(KernelStatus::WrongState);
        }
        let current_process_record = &self.processes[current_process_slot];
        let current_process = ObjectRef::new(
            HandleType::Process,
            current_process_slot as u32,
            current_process_record.generation,
        )
        .ok_or(KernelStatus::WrongState)?;
        let current_thread = ObjectRef::new(
            HandleType::Thread,
            current_slot as u32,
            current_thread_record.generation,
        )
        .ok_or(KernelStatus::WrongState)?;
        let current_projection = CurrentExecutionProjection::from_scheduler_publication(
            current_process,
            current_thread,
            self.current_address_space_satp,
        )
        .ok_or(KernelStatus::WrongState)?;
        let current_frame = core::ptr::addr_of!(self.threads[current_slot].frame) as usize;
        let current = crate::lifecycle::FormalFirstVuExecution::new(
            current_projection.process(),
            current_projection.thread(),
            current_projection.address_space_satp(),
            current_frame,
            self.current_kernel_stack_top,
        );
        self.exact_current_handles(&current)?;
        let source_thread = current.thread();
        let source_process = current.process();
        let target = match self.preflight_formal_next_ready_target(admit) {
            Ok(target) => target,
            Err(KernelStatus::WouldBlock) => PreparedFormalReadyTarget {
                process: source_process,
                thread: source_thread,
                address_space_satp: current.address_space_satp(),
                frame: current.frame(),
                kernel_stack_top: current.kernel_stack_top(),
                virtual_hart: self.virtual_hart,
            },
            Err(status) => return Err(status),
        };
        Ok(PreparedFormalYield {
            source_process,
            source_thread,
            source_satp: current.address_space_satp(),
            source_frame: current.frame(),
            source_stack_top: current.kernel_stack_top(),
            target,
        })
    }

    fn assert_formal_yield_commit_ready(&self, prepared: &PreparedFormalYield) {
        let source_slot = prepared.source_thread.slot as usize;
        let target_slot = prepared.target.thread.slot as usize;
        assert_eq!(self.current_thread, source_slot);
        assert_eq!(self.current_context, prepared.source_frame);
        assert_eq!(self.current_address_space_satp, prepared.source_satp);
        assert_eq!(self.current_kernel_stack_top, prepared.source_stack_top);
        assert_eq!(self.virtual_hart, prepared.target.virtual_hart);
        assert_eq!(self.threads[source_slot].state, ThreadState::Running);
        assert_eq!(
            self.threads[source_slot].generation,
            prepared.source_thread.generation
        );
        assert_eq!(
            self.threads[source_slot].process,
            prepared.source_process.slot as usize
        );
        if target_slot != source_slot {
            assert_eq!(self.threads[target_slot].state, ThreadState::Ready);
            assert_eq!(self.threads[target_slot].wait, None);
        }
        assert_eq!(
            self.threads[target_slot].generation,
            prepared.target.thread.generation
        );
        assert_eq!(
            self.threads[target_slot].process,
            prepared.target.process.slot as usize
        );
        assert_eq!(
            self.processes[prepared.target.process.slot as usize].state,
            ProcessState::Live
        );
        assert_eq!(
            self.processes[prepared.target.process.slot as usize].generation,
            prepared.target.process.generation
        );
        assert_eq!(
            self.processes[prepared.target.process.slot as usize].address_space_satp,
            prepared.target.address_space_satp
        );
        assert_eq!(
            self.processes[prepared.target.process.slot as usize].initial_thread,
            target_slot
        );
        assert_eq!(
            core::ptr::addr_of!(self.threads[target_slot].frame) as usize,
            prepared.target.frame
        );
        assert_eq!(
            (core::ptr::addr_of!(self.kernel_stacks[target_slot]) as usize)
                .checked_add(KERNEL_STACK_BYTES)
                .expect("formal kernel stack is fixed-size"),
            prepared.target.kernel_stack_top
        );
    }

    /// First publication half. Every source/target assertion is deliberately before the first
    /// mutation; the lifecycle/VM composite may therefore consume its own prepared token next.
    fn commit_formal_yield_source_ready(&mut self, prepared: &PreparedFormalYield) {
        let source_slot = prepared.source_thread.slot as usize;
        self.threads[source_slot].state = ThreadState::Ready;
    }

    /// Final publication half. At this point the source is Ready and the target VM/hardware
    /// switch has already linearized; these checks are fail-stop assertions only.
    fn commit_formal_yield_target_running(
        &mut self,
        prepared: PreparedFormalYield,
    ) -> crate::lifecycle::FormalFirstVuExecution {
        let source_slot = prepared.source_thread.slot as usize;
        let target_slot = prepared.target.thread.slot as usize;
        assert_eq!(self.threads[source_slot].state, ThreadState::Ready);
        assert_eq!(self.current_thread, source_slot);
        assert_eq!(self.current_context, prepared.source_frame);
        assert_eq!(self.current_address_space_satp, prepared.source_satp);
        assert_eq!(self.current_kernel_stack_top, prepared.source_stack_top);
        if target_slot != source_slot {
            assert_eq!(self.threads[target_slot].state, ThreadState::Ready);
            assert_eq!(self.threads[target_slot].wait, None);
        }

        self.threads[target_slot].state = ThreadState::Running;
        self.current_thread = target_slot;
        self.current_context = prepared.target.frame;
        self.current_address_space_satp = prepared.target.address_space_satp;
        self.current_kernel_stack_top = prepared.target.kernel_stack_top;
        crate::lifecycle::FormalFirstVuExecution::new(
            prepared.target.process,
            prepared.target.thread,
            prepared.target.address_space_satp,
            prepared.target.frame,
            prepared.target.kernel_stack_top,
        )
    }

    fn commit_formal_yield(
        &mut self,
        prepared: PreparedFormalYield,
    ) -> crate::lifecycle::FormalFirstVuExecution {
        self.commit_formal_yield_source_ready(&prepared);
        self.commit_formal_yield_target_running(prepared)
    }

    /// Object release and byte I/O terminalize the original WaitCore registrations. Project
    /// those completed facts once, without retaining a second wake queue between trap gates.
    fn project_completed_waits(&mut self, waits: &mut ProductionWaitCore) -> Result<(), KernelStatus> {
        let mut wakes = WakeBatch::new();
        for thread in &self.threads {
            if thread.state != ThreadState::Waiting
                || thread.process >= PRODUCTION_PROCESS_SLOTS
                || self.processes[thread.process].state != ProcessState::Live { continue; }
            let wait = thread.wait.ok_or(KernelStatus::StalePermit)?;
            match waits.preflight_take_result(wait) {
                Ok(_) => wakes.push_for_projection(wait),
                Err(KernelStatus::WouldBlock) => {},
                Err(status) => return Err(status),
            }
        }
        if !wakes.as_slice().is_empty() {
            let prepared = self.preflight_formal_wake_batch(waits, &wakes)?;
            self.commit_formal_wake_batch(waits, prepared);
        }
        Ok(())
    }

    /// Active ecalls must also make timer progress while another root stays runnable.
    /// Reuse the original WaitCore terminal winner and the same completed-wait projection.
    fn progress_active_waits(
        &mut self,
        waits: &mut ProductionWaitCore,
        now: security::Deadline,
    ) -> Result<(), KernelStatus> {
        waits.expire_due(now);
        self.project_completed_waits(waits)
    }

    fn preflight_formal_wake_batch(
        &self,
        waits: &ProductionWaitCore,
        wakes: &WakeBatch<PRODUCTION_THREAD_SLOTS>,
    ) -> Result<PreparedFormalWakeBatch, KernelStatus> {
        let mut prepared = PreparedFormalWakeBatch {
            entries: [const { MaybeUninit::uninit() }; PRODUCTION_THREAD_SLOTS],
            count: 0,
        };
        for &wait in wakes.as_slice() {
            if wakes.as_slice()[..prepared.count]
                .iter()
                .any(|previous| *previous == wait || previous.thread == wait.thread)
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            prepared.count += 1;
        }
        prepared.count = 0;
        for &wait in wakes.as_slice() {
            let wait_prepared = waits.preflight_take_result(wait)?;
            if wait_prepared.owner() != wait.thread {
                return Err(KernelStatus::StalePermit);
            }
            let thread_slot = wait.thread.slot as usize;
            if thread_slot >= PRODUCTION_THREAD_SLOTS {
                return Err(KernelStatus::InvalidHandle);
            }
            let thread = &self.threads[thread_slot];
            let process_slot = thread.process;
            if thread.state != ThreadState::Waiting
                || thread.wait != Some(wait)
                || process_slot >= PRODUCTION_PROCESS_SLOTS
            {
                return Err(KernelStatus::StalePermit);
            }
            let process = &self.processes[process_slot];
            let process_ref =
                ObjectRef::new(HandleType::Process, process_slot as u32, process.generation)
                    .ok_or(KernelStatus::StalePermit)?;
            let thread_ref =
                ObjectRef::new(HandleType::Thread, thread_slot as u32, thread.generation)
                    .ok_or(KernelStatus::StalePermit)?;
            if process.state != ProcessState::Live
                || process.generation == 0
                || process.initial_thread != thread_slot
                || process.live_threads == 0
                || thread.generation != wait.thread.generation
                || thread.process != process_slot
                || thread.execution_class != ExecutionClass::NativeRv64Integer
            {
                return Err(KernelStatus::StalePermit);
            }
            let frame = core::ptr::addr_of!(thread.frame) as usize;
            let stack = unsafe {
                core::ptr::addr_of!(self.kernel_stacks)
                    .cast::<KernelStack>()
                    .add(thread_slot) as usize
            };
            let kernel_stack_top = stack
                .checked_add(KERNEL_STACK_BYTES)
                .ok_or(KernelStatus::ResourceExhausted)?;
            if process.address_space_satp == 0
                || frame == 0
                || frame & 7 != 0
                || kernel_stack_top & 15 != 0
            {
                return Err(KernelStatus::OperationDenied);
            }
            let predicted = wait_prepared.result();
            prepared.entries[prepared.count].write(PreparedFormalWake {
                wait: wait_prepared,
                predicted,
                process: process_ref,
                thread: thread_ref,
                address_space_satp: process.address_space_satp,
                frame,
                kernel_stack_top,
            });
            prepared.count += 1;
        }
        Ok(prepared)
    }

    /// Publication half of ordinary Ready preflight.  It consumes only the WaitCore shadow
    /// preview, so the live WaitCore may still be unchanged.  Actual PreparedWaitResult tokens
    /// are intentionally created only after the ledger/wait mutation gate commits.
    pub(crate) fn preflight_formal_future_wake_batch<const EVENTS: usize>(
        &self,
        preview: &PreparedReadinessBatch<PRODUCTION_THREAD_SLOTS, EVENTS>,
    ) -> Result<PreparedFormalFutureWakeBatch, KernelStatus> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            self.preflight_formal_future_wake_batch_into(preview, output.as_mut_ptr())?;
            Ok(output.assume_init())
        }
    }

    /// Direct-output future-wake producer. The final publication scratch owns the payload; no
    /// aggregate batch is returned through the formal terminal path.
    pub(crate) unsafe fn preflight_formal_future_wake_batch_into<const EVENTS: usize>(
        &self,
        preview: &PreparedReadinessBatch<PRODUCTION_THREAD_SLOTS, EVENTS>,
        output: *mut PreparedFormalFutureWakeBatch,
    ) -> Result<(), KernelStatus> {
        if preview.entries().count() != preview.wakes().as_slice().len() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        core::ptr::addr_of_mut!((*output).count).write(0);
        core::ptr::addr_of_mut!((*output).wakes).write(WakeBatch::new());
        (*core::ptr::addr_of_mut!((*output).wakes)).copy_from_exact(preview.wakes());
        let count = &mut *core::ptr::addr_of_mut!((*output).count);
        let entries = &mut *core::ptr::addr_of_mut!((*output).entries);
        for wake in preview.entries() {
            if preview.wakes().as_slice()[..*count]
                .iter()
                .any(|previous| *previous == wake.wait())
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let wait = wake.wait();
            if wake.owner() != wait.thread {
                return Err(KernelStatus::StalePermit);
            }
            let thread_slot = wait.thread.slot as usize;
            if thread_slot >= PRODUCTION_THREAD_SLOTS {
                return Err(KernelStatus::InvalidHandle);
            }
            let thread = &self.threads[thread_slot];
            let process_slot = thread.process;
            if thread.state != ThreadState::Waiting
                || thread.wait != Some(wait)
                || process_slot >= PRODUCTION_PROCESS_SLOTS
            {
                return Err(KernelStatus::StalePermit);
            }
            let process = &self.processes[process_slot];
            let process_ref =
                ObjectRef::new(HandleType::Process, process_slot as u32, process.generation)
                    .ok_or(KernelStatus::StalePermit)?;
            let thread_ref =
                ObjectRef::new(HandleType::Thread, thread_slot as u32, thread.generation)
                    .ok_or(KernelStatus::StalePermit)?;
            if process.state != ProcessState::Live
                || process.generation == 0
                || process.initial_thread != thread_slot
                || process.live_threads == 0
                || thread.generation != wait.thread.generation
                || thread.process != process_slot
                || thread.execution_class != ExecutionClass::NativeRv64Integer
            {
                return Err(KernelStatus::StalePermit);
            }
            let frame = core::ptr::addr_of!(thread.frame) as usize;
            let stack = unsafe {
                core::ptr::addr_of!(self.kernel_stacks)
                    .cast::<KernelStack>()
                    .add(thread_slot) as usize
            };
            let kernel_stack_top = stack
                .checked_add(KERNEL_STACK_BYTES)
                .ok_or(KernelStatus::ResourceExhausted)?;
            if process.address_space_satp == 0
                || frame == 0
                || frame & 7 != 0
                || kernel_stack_top & 15 != 0
            {
                return Err(KernelStatus::OperationDenied);
            }
            entries[*count].write(PreparedFormalFutureWake {
                preview: wake,
                process: process_ref,
                thread: thread_ref,
                address_space_satp: process.address_space_satp,
                frame,
                kernel_stack_top,
            });
            *count += 1;
        }
        if *count != preview.wakes().as_slice().len() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(())
    }

    fn validate_formal_terminal_current(
        &self,
        current: &crate::lifecycle::FormalFirstVuExecution,
    ) -> Result<(), KernelStatus> {
        let process_slot = current.process().slot as usize;
        let thread_slot = current.thread().slot as usize;
        if current.process().kind != HandleType::Process
            || current.thread().kind != HandleType::Thread
            || process_slot >= PRODUCTION_PROCESS_SLOTS
            || thread_slot >= PRODUCTION_THREAD_SLOTS
            || self.current_thread != thread_slot
            || self.current_context != current.frame()
            || self.current_address_space_satp != current.address_space_satp()
            || self.current_kernel_stack_top != current.kernel_stack_top()
        {
            return Err(KernelStatus::WrongState);
        }
        let process = &self.processes[process_slot];
        let thread = &self.threads[thread_slot];
        let stack = unsafe {
            core::ptr::addr_of!(self.kernel_stacks)
                .cast::<KernelStack>()
                .add(thread_slot) as usize
        };
        if process.state != ProcessState::Live
            || process.generation != current.process().generation
            || process.live_threads == 0
            || process.address_space_satp != current.address_space_satp()
            || thread.state != ThreadState::Running
            || thread.wait.is_some()
            || thread.generation != current.thread().generation
            || thread.process != process_slot
            || thread.execution_class != ExecutionClass::NativeRv64Integer
            || core::ptr::addr_of!(thread.frame) as usize != current.frame()
            || stack.checked_add(KERNEL_STACK_BYTES) != Some(current.kernel_stack_top())
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    fn preflight_formal_terminal_ready_target(
        &self,
        slot: usize,
    ) -> Result<PreparedFormalReadyTarget, KernelStatus> {
        if slot >= PRODUCTION_THREAD_SLOTS {
            return Err(KernelStatus::InvalidHandle);
        }
        let thread = &self.threads[slot];
        let process_slot = thread.process;
        if process_slot >= PRODUCTION_PROCESS_SLOTS {
            return Err(KernelStatus::StalePermit);
        }
        let process = &self.processes[process_slot];
        if thread.state != ThreadState::Ready
            || thread.wait.is_some()
            || thread.generation == 0
            || thread.execution_class != ExecutionClass::NativeRv64Integer
            || process.state != ProcessState::Live
            || process.generation == 0
            || process.live_threads == 0
            || process.address_space_satp == 0
        {
            return Err(KernelStatus::StalePermit);
        }
        let process_ref =
            ObjectRef::new(HandleType::Process, process_slot as u32, process.generation)
                .ok_or(KernelStatus::StalePermit)?;
        let thread_ref = ObjectRef::new(HandleType::Thread, slot as u32, thread.generation)
            .ok_or(KernelStatus::StalePermit)?;
        let frame = core::ptr::addr_of!(thread.frame) as usize;
        let stack = unsafe {
            core::ptr::addr_of!(self.kernel_stacks)
                .cast::<KernelStack>()
                .add(slot) as usize
        };
        let kernel_stack_top = stack
            .checked_add(KERNEL_STACK_BYTES)
            .ok_or(KernelStatus::ResourceExhausted)?;
        if frame == 0 || frame & 7 != 0 || kernel_stack_top & 15 != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedFormalReadyTarget {
            process: process_ref,
            thread: thread_ref,
            address_space_satp: process.address_space_satp,
            frame,
            kernel_stack_top,
            virtual_hart: self.virtual_hart,
        })
    }

    fn validate_formal_terminal_scheduler_shape(
        &self,
        current_slot: usize,
    ) -> Result<(), KernelStatus> {
        for (slot, thread) in self.threads.iter().enumerate() {
            if !matches!(
                thread.state,
                ThreadState::Ready
                    | ThreadState::Running
                    | ThreadState::Waiting
                    | ThreadState::FaultBlocked
            ) {
                continue;
            }
            if thread.process >= PRODUCTION_PROCESS_SLOTS
                || thread.generation == 0
                || thread.execution_class != ExecutionClass::NativeRv64Integer
                || (thread.state == ThreadState::Waiting) != thread.wait.is_some()
                || (thread.state == ThreadState::Running && slot != current_slot)
            {
                return Err(KernelStatus::StalePermit);
            }
            let process = &self.processes[thread.process];
            if process.state != ProcessState::Live
                || process.generation == 0
                || process.live_threads == 0
                || process.address_space_satp == 0
            {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(())
    }

    fn validate_formal_terminal_exiting_set(
        &self,
        process: ObjectRef,
        current_thread: ObjectRef,
        exiting: &[Option<PreparedFormalTerminalThread>; PRODUCTION_THREAD_SLOTS],
        exiting_count: usize,
    ) -> Result<(), KernelStatus> {
        if exiting_count == 0 || exiting_count > PRODUCTION_THREAD_SLOTS {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let process_slot = process.slot as usize;
        if process.kind != HandleType::Process || process_slot >= PRODUCTION_PROCESS_SLOTS {
            return Err(KernelStatus::WrongHandleType);
        }
        let process_record = &self.processes[process_slot];
        if process_record.state != ProcessState::Live
            || process_record.generation != process.generation
            || process_record.live_threads as usize != exiting_count
        {
            return Err(KernelStatus::StalePermit);
        }
        let mut contains_current = false;
        for index in 0..exiting_count {
            let entry = exiting[index].ok_or(KernelStatus::InvalidDescriptor)?;
            let slot = entry.key.slot as usize;
            if slot >= PRODUCTION_THREAD_SLOTS
                || exiting[..index]
                    .iter()
                    .flatten()
                    .any(|previous| previous.key.slot == entry.key.slot)
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let thread = &self.threads[slot];
            if thread.generation != entry.key.generation
                || thread.process != process_slot
                || thread.execution_class != ExecutionClass::NativeRv64Integer
                || thread.state != entry.state
                || thread.wait != entry.wait
                || !matches!(
                    thread.state,
                    ThreadState::Ready
                        | ThreadState::Running
                        | ThreadState::Waiting
                        | ThreadState::FaultBlocked
                )
                || (thread.state == ThreadState::Waiting) != thread.wait.is_some()
                || (thread.state == ThreadState::Running
                    && (entry.key.slot != current_thread.slot
                        || entry.key.generation != current_thread.generation))
            {
                return Err(KernelStatus::StalePermit);
            }
            contains_current |= entry.key.slot == current_thread.slot
                && entry.key.generation == current_thread.generation;
        }
        if !contains_current {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut found = 0usize;
        for (slot, thread) in self.threads.iter().enumerate() {
            if thread.process != process_slot
                || !matches!(
                    thread.state,
                    ThreadState::Ready
                        | ThreadState::Running
                        | ThreadState::Waiting
                        | ThreadState::FaultBlocked
                )
            {
                continue;
            }
            let present = exiting[..exiting_count].iter().flatten().any(|entry| {
                entry.key.slot as usize == slot && entry.key.generation == thread.generation
            });
            if !present {
                return Err(KernelStatus::StalePermit);
            }
            found += 1;
        }
        if found != exiting_count {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    fn validate_formal_terminal_future_wakes(
        &self,
        process: ObjectRef,
        future: &PreparedFormalFutureWakeBatch,
    ) -> Result<(), KernelStatus> {
        if future.count > PRODUCTION_THREAD_SLOTS || future.wakes.as_slice().len() != future.count {
            return Err(KernelStatus::InvalidDescriptor);
        }
        for index in 0..future.count {
            // SAFETY: preflight_formal_future_wake_batch initializes every entry below count.
            let entry = unsafe { future.entries[index].assume_init_ref() };
            let slot = entry.thread.slot as usize;
            if slot >= PRODUCTION_THREAD_SLOTS
                || entry.process.kind != HandleType::Process
                || entry.thread.kind != HandleType::Thread
                || entry.preview.owner() != entry.preview.wait().thread
                || entry.preview.wait().thread.slot != entry.thread.slot
                || entry.preview.wait().thread.generation != entry.thread.generation
                || !future.wakes.as_slice().contains(&entry.preview.wait())
                || (0..index).any(|previous| {
                    // SAFETY: every previous entry is initialized by the same preflight.
                    unsafe { future.entries[previous].assume_init_ref() }
                        .thread
                        .slot
                        == entry.thread.slot
                })
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            if entry.process == process {
                return Err(KernelStatus::OperationDenied);
            }
            let process_slot = entry.process.slot as usize;
            if process_slot >= PRODUCTION_PROCESS_SLOTS {
                return Err(KernelStatus::InvalidHandle);
            }
            let thread = &self.threads[slot];
            let process_record = &self.processes[process_slot];
            let stack = unsafe {
                core::ptr::addr_of!(self.kernel_stacks)
                    .cast::<KernelStack>()
                    .add(slot) as usize
            };
            if thread.state != ThreadState::Waiting
                || thread.wait != Some(entry.preview.wait())
                || thread.generation != entry.thread.generation
                || thread.process != process_slot
                || thread.execution_class != ExecutionClass::NativeRv64Integer
                || process_record.state != ProcessState::Live
                || process_record.generation != entry.process.generation
                || process_record.live_threads == 0
                || process_record.address_space_satp != entry.address_space_satp
                || core::ptr::addr_of!(thread.frame) as usize != entry.frame
                || stack.checked_add(KERNEL_STACK_BYTES) != Some(entry.kernel_stack_top)
            {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(())
    }

    fn preflight_formal_terminal_successor(
        &self,
        process: ObjectRef,
        anchor: usize,
        future: &PreparedFormalFutureWakeBatch,
        mut admit: impl FnMut(&PreparedFormalReadyTarget) -> Result<bool, KernelStatus>,
    ) -> Result<PreparedFormalTerminalSuccessor, KernelStatus> {
        self.validate_formal_terminal_scheduler_shape(anchor)?;
        self.validate_formal_terminal_future_wakes(process, future)?;
        for offset in 1..PRODUCTION_THREAD_SLOTS {
            let slot = (anchor + offset) % PRODUCTION_THREAD_SLOTS;
            let mut waking = None;
            for index in 0..future.count {
                // SAFETY: preflight_formal_future_wake_batch initializes every entry below count.
                let entry = unsafe { future.entries[index].assume_init_ref() };
                if entry.thread.slot as usize == slot {
                    if waking.is_some() {
                        return Err(KernelStatus::InvalidDescriptor);
                    }
                    waking = Some(entry);
                }
            }
            let thread = &self.threads[slot];
            if thread.process == process.slot as usize {
                if waking.is_some() {
                    return Err(KernelStatus::OperationDenied);
                }
                continue;
            }
            if let Some(entry) = waking {
                let target = PreparedFormalReadyTarget {
                    process: entry.process,
                    thread: entry.thread,
                    address_space_satp: entry.address_space_satp,
                    frame: entry.frame,
                    kernel_stack_top: entry.kernel_stack_top,
                    virtual_hart: self.virtual_hart,
                };
                if !admit(&target)? {
                    continue;
                }
                return Ok(PreparedFormalTerminalSuccessor::FutureWake {
                    target,
                    wait: entry.preview.wait(),
                });
            }
            if thread.state == ThreadState::Ready {
                let target = self.preflight_formal_terminal_ready_target(slot)?;
                if admit(&target)? {
                    return Ok(PreparedFormalTerminalSuccessor::Ready(target));
                }
            }
        }
        if self.kernel_idle_satp == 0
            || self.kernel_idle_satp == self.current_address_space_satp
            || self.virtual_hart == 0
            || self.virtual_hart >= 64
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedFormalTerminalSuccessor::ResumableIdle {
            kernel_idle_satp: self.kernel_idle_satp,
        })
    }

    fn same_formal_terminal_successor(
        left: &PreparedFormalTerminalSuccessor,
        right: &PreparedFormalTerminalSuccessor,
    ) -> bool {
        fn same_target(
            left: &PreparedFormalReadyTarget,
            right: &PreparedFormalReadyTarget,
        ) -> bool {
            left.process == right.process
                && left.thread == right.thread
                && left.address_space_satp == right.address_space_satp
                && left.frame == right.frame
                && left.kernel_stack_top == right.kernel_stack_top
                && left.virtual_hart == right.virtual_hart
        }
        match (left, right) {
            (
                PreparedFormalTerminalSuccessor::Ready(left),
                PreparedFormalTerminalSuccessor::Ready(right),
            ) => same_target(left, right),
            (
                PreparedFormalTerminalSuccessor::FutureWake {
                    target: left,
                    wait: left_wait,
                },
                PreparedFormalTerminalSuccessor::FutureWake {
                    target: right,
                    wait: right_wait,
                },
            ) => left_wait == right_wait && same_target(left, right),
            (
                PreparedFormalTerminalSuccessor::ResumableIdle {
                    kernel_idle_satp: left,
                },
                PreparedFormalTerminalSuccessor::ResumableIdle {
                    kernel_idle_satp: right,
                },
            ) => left == right,
            _ => false,
        }
    }

    pub(crate) fn preflight_formal_terminal_publication(
        &self,
        current: &crate::lifecycle::FormalFirstVuExecution,
        exact_threads: &[ThreadKey],
        future_wakes: PreparedFormalFutureWakeBatch,
        admit: impl FnMut(&PreparedFormalReadyTarget) -> Result<bool, KernelStatus>,
    ) -> Result<PreparedFormalTerminalPublication, KernelStatus> {
        self.validate_formal_terminal_current(current)?;
        if self.virtual_hart == 0
            || self.virtual_hart >= 64
            || exact_threads.is_empty()
            || exact_threads.len() > PRODUCTION_THREAD_SLOTS
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut exiting = [None; PRODUCTION_THREAD_SLOTS];
        for (index, key) in exact_threads.iter().copied().enumerate() {
            let slot = key.slot as usize;
            if slot >= PRODUCTION_THREAD_SLOTS
                || key.generation == 0
                || exact_threads[..index]
                    .iter()
                    .any(|previous| previous.slot == key.slot)
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let thread = &self.threads[slot];
            exiting[index] = Some(PreparedFormalTerminalThread {
                key,
                process: thread.process,
                execution_class: thread.execution_class,
                state: thread.state,
                wait: thread.wait,
            });
        }
        self.validate_formal_terminal_exiting_set(
            current.process(),
            current.thread(),
            &exiting,
            exact_threads.len(),
        )?;
        let successor = self.preflight_formal_terminal_successor(
            current.process(),
            current.thread().slot as usize,
            &future_wakes,
            admit,
        )?;
        Ok(PreparedFormalTerminalPublication {
            process: current.process(),
            current_thread: current.thread(),
            current_context: current.frame(),
            current_address_space_satp: current.address_space_satp(),
            current_kernel_stack_top: current.kernel_stack_top(),
            virtual_hart: self.virtual_hart,
            anchor: current.thread().slot as usize,
            exiting,
            exiting_count: exact_threads.len(),
            threads_frozen: false,
            future_wakes: MaybeUninit::new(future_wakes),
            future_wakes_present: true,
            successor,
        })
    }

    /// Direct-output terminal publication producer.  The future-wake payload and the exiting
    /// slots are initialized in the final publication slot before any complete publication
    /// reference is formed; this is the only producer used by the post-switch scratch route.
    pub(crate) unsafe fn preflight_formal_terminal_publication_into<const EVENTS: usize>(
        &self,
        current: &crate::lifecycle::FormalFirstVuExecution,
        exact_threads: &[ThreadKey],
        wait_preview: &PreparedReadinessBatch<PRODUCTION_THREAD_SLOTS, EVENTS>,
        output: *mut PreparedFormalTerminalPublication,
        admit: impl FnMut(&PreparedFormalReadyTarget) -> Result<bool, KernelStatus>,
    ) -> Result<(), KernelStatus> {
        self.validate_formal_terminal_current(current)?;
        if self.virtual_hart == 0
            || self.virtual_hart >= 64
            || exact_threads.is_empty()
            || exact_threads.len() > PRODUCTION_THREAD_SLOTS
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        core::ptr::addr_of_mut!((*output).exiting).write([None; PRODUCTION_THREAD_SLOTS]);
        for (index, key) in exact_threads.iter().copied().enumerate() {
            let slot = key.slot as usize;
            if slot >= PRODUCTION_THREAD_SLOTS
                || key.generation == 0
                || exact_threads[..index]
                    .iter()
                    .any(|previous| previous.slot == key.slot)
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let thread = &self.threads[slot];
            core::ptr::addr_of_mut!((*output).exiting[index]).write(Some(
                PreparedFormalTerminalThread {
                    key,
                    process: thread.process,
                    execution_class: thread.execution_class,
                    state: thread.state,
                    wait: thread.wait,
                },
            ));
        }
        let exiting = &*core::ptr::addr_of!((*output).exiting);
        self.validate_formal_terminal_exiting_set(
            current.process(),
            current.thread(),
            exiting,
            exact_threads.len(),
        )?;

        let future_slot = core::ptr::addr_of_mut!((*output).future_wakes).cast();
        self.preflight_formal_future_wake_batch_into(wait_preview, future_slot)?;
        let future = &*future_slot;
        let successor = self.preflight_formal_terminal_successor(
            current.process(),
            current.thread().slot as usize,
            future,
            admit,
        )?;

        core::ptr::addr_of_mut!((*output).process).write(current.process());
        core::ptr::addr_of_mut!((*output).current_thread).write(current.thread());
        core::ptr::addr_of_mut!((*output).current_context).write(current.frame());
        core::ptr::addr_of_mut!((*output).current_address_space_satp)
            .write(current.address_space_satp());
        core::ptr::addr_of_mut!((*output).current_kernel_stack_top)
            .write(current.kernel_stack_top());
        core::ptr::addr_of_mut!((*output).virtual_hart).write(self.virtual_hart);
        core::ptr::addr_of_mut!((*output).anchor).write(current.thread().slot as usize);
        core::ptr::addr_of_mut!((*output).exiting_count).write(exact_threads.len());
        core::ptr::addr_of_mut!((*output).threads_frozen).write(false);
        core::ptr::addr_of_mut!((*output).future_wakes_present).write(true);
        core::ptr::addr_of_mut!((*output).successor).write(successor);
        Ok(())
    }

    /// Last effect-free gate for the outer D90/ledger/WaitCore composite.  It may rescan while
    /// state is still immutable, but the commit tail below mutates only the exact saved slots.
    pub(crate) fn preflight_formal_terminal_publication_commit(
        &self,
        prepared: &PreparedFormalTerminalPublication,
        admit: impl FnMut(&PreparedFormalReadyTarget) -> Result<bool, KernelStatus>,
    ) -> Result<(), KernelStatus> {
        let current = crate::lifecycle::FormalFirstVuExecution::new(
            prepared.process,
            prepared.current_thread,
            prepared.current_address_space_satp,
            prepared.current_context,
            prepared.current_kernel_stack_top,
        );
        self.validate_formal_terminal_current(&current)?;
        if self.virtual_hart != prepared.virtual_hart
            || prepared.anchor != prepared.current_thread.slot as usize
            || prepared.threads_frozen
        {
            return Err(KernelStatus::StalePermit);
        }
        self.validate_formal_terminal_exiting_set(
            prepared.process,
            prepared.current_thread,
            &prepared.exiting,
            prepared.exiting_count,
        )?;
        if !prepared.future_wakes_present {
            return Err(KernelStatus::WrongState);
        }
        // SAFETY: the publication producer initializes this payload before setting the marker.
        let future = unsafe { prepared.future_wakes.assume_init_ref() };
        let successor = self.preflight_formal_terminal_successor(
            prepared.process,
            prepared.anchor,
            future,
            admit,
        )?;
        if !Self::same_formal_terminal_successor(&successor, &prepared.successor) {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Assert-only observation of the Frozen publication committed by lifecycle D90. The formal
    /// scheduler token never repairs the Thread table or owns the freeze transition.
    pub(crate) fn commit_formal_terminal_threads_frozen(
        &mut self,
        prepared: &mut PreparedFormalTerminalPublication,
    ) {
        assert!(!prepared.threads_frozen);
        for entry in prepared.exiting[..prepared.exiting_count].iter().flatten() {
            let thread = &mut self.threads[entry.key.slot as usize];
            assert_eq!(thread.generation, entry.key.generation);
            assert_eq!(thread.process, entry.process);
            assert_eq!(thread.execution_class, entry.execution_class);
            assert_eq!(thread.state, ThreadState::Frozen);
            assert_eq!(thread.wait, None);
        }
        prepared.threads_frozen = true;
    }

    pub(crate) fn commit_formal_terminal_future_wakes(
        &mut self,
        waits: &mut ProductionWaitCore,
        prepared: &mut PreparedFormalTerminalPublication,
    ) {
        assert!(prepared.threads_frozen);
        assert!(prepared.future_wakes_present);
        // SAFETY: the publication producer initialized the payload and the marker is still set.
        let future = unsafe { prepared.future_wakes.assume_init_read() };
        prepared.future_wakes_present = false;
        self.commit_formal_future_wake_batch(waits, future);
    }

    /// In-place future-wake commit for the post-switch continuation. Every wake is validated from
    /// the staged preview before the first result is consumed; the publication's `Option` is then
    /// cleared without moving the large future batch or constructing a second batch aggregate.
    pub(crate) fn commit_formal_terminal_future_wakes_in_place(
        &mut self,
        waits: &mut ProductionWaitCore,
        prepared: &mut PreparedFormalTerminalPublication,
    ) {
        assert!(prepared.threads_frozen);
        assert!(prepared.future_wakes_present);
        // SAFETY: the publication producer initialized the payload and the marker is still set.
        let future = unsafe { prepared.future_wakes.assume_init_mut() };
        assert!(future.count <= PRODUCTION_THREAD_SLOTS);
        assert_eq!(future.wakes.as_slice().len(), future.count);
        for index in 0..future.count {
            // SAFETY: every entry below count was initialized by the read-only preflight.
            let entry = unsafe { future.entries[index].assume_init_ref() };
            let slot = entry.thread.slot as usize;
            assert!(slot < PRODUCTION_THREAD_SLOTS);
            assert!(entry.process.kind == HandleType::Process);
            assert!(entry.thread.kind == HandleType::Thread);
            assert_eq!(entry.preview.owner(), entry.preview.wait().thread);
            assert_eq!(
                entry.preview.wait().thread,
                ThreadKey {
                    slot: entry.thread.slot,
                    generation: entry.thread.generation,
                }
            );
            assert!(future.wakes.as_slice().contains(&entry.preview.wait()));
            assert_eq!(self.threads[slot].state, ThreadState::Waiting);
            assert_eq!(self.threads[slot].wait, Some(entry.preview.wait()));
            assert_eq!(self.threads[slot].generation, entry.thread.generation);
            assert_eq!(self.threads[slot].process, entry.process.slot as usize);
            assert_eq!(
                self.processes[entry.process.slot as usize].state,
                ProcessState::Live
            );
            assert_eq!(
                self.processes[entry.process.slot as usize].generation,
                entry.process.generation
            );
            assert_eq!(
                self.processes[entry.process.slot as usize].address_space_satp,
                entry.address_space_satp
            );
            assert_eq!(
                core::ptr::addr_of!(self.threads[slot].frame) as usize,
                entry.frame
            );
            let stack = unsafe {
                core::ptr::addr_of!(self.kernel_stacks)
                    .cast::<KernelStack>()
                    .add(slot) as usize
            };
            assert_eq!(
                stack.checked_add(KERNEL_STACK_BYTES),
                Some(entry.kernel_stack_top)
            );
            let wait = waits.observe_terminal_snapshot(entry.preview);
            waits.assert_prepared_wait_result(&wait);
        }
        for entry in &mut future.entries[..future.count] {
            // SAFETY: the first pass proved the exact terminal snapshot and the entry is now
            // consumed once, directly into the final Ready projection.
            let entry = unsafe { entry.assume_init_read() };
            let wait = waits.observe_terminal_snapshot(entry.preview);
            let result = waits.commit_take_result(wait);
            assert_eq!(result, entry.preview.result());
            let slot = entry.thread.slot as usize;
            let frame = &mut self.threads[slot].frame;
            frame.regs[10] = result.status as u64 as usize;
            frame.regs[11] = result.user_key as usize;
            frame.regs[12] = result.readiness_sequence as usize;
            frame.regs[13] =
                shared::kernel_abi::pack_wait_observation(result.spec_index, result.readiness)
                    as usize;
            self.threads[slot].state = ThreadState::Ready;
            self.threads[slot].wait = None;
        }
        prepared.future_wakes_present = false;
    }

    pub(crate) fn commit_formal_terminal_successor(
        &mut self,
        mut prepared: PreparedFormalTerminalPublication,
    ) -> Option<crate::lifecycle::FormalFirstVuExecution> {
        self.commit_formal_terminal_successor_in_place(&mut prepared)
    }

    /// In-place successor publication used by the post-stack-switch continuation.  The
    /// publication token remains in its scratch slot and is linearly consumed by the
    /// `threads_frozen`/`future_wakes` assertions plus the scratch state transition.
    pub(crate) fn commit_formal_terminal_successor_in_place(
        &mut self,
        prepared: &mut PreparedFormalTerminalPublication,
    ) -> Option<crate::lifecycle::FormalFirstVuExecution> {
        assert!(prepared.threads_frozen);
        assert!(!prepared.future_wakes_present);
        assert_eq!(self.current_thread, prepared.anchor);
        assert_eq!(self.current_context, prepared.current_context);
        assert_eq!(
            self.current_address_space_satp,
            prepared.current_address_space_satp
        );
        assert_eq!(
            self.current_kernel_stack_top,
            prepared.current_kernel_stack_top
        );
        assert_eq!(self.virtual_hart, prepared.virtual_hart);
        assert_eq!(self.threads[prepared.anchor].state, ThreadState::Frozen);
        match &prepared.successor {
            PreparedFormalTerminalSuccessor::Ready(target)
            | PreparedFormalTerminalSuccessor::FutureWake { target, .. } => {
                let slot = target.thread.slot as usize;
                assert_eq!(self.threads[slot].state, ThreadState::Ready);
                assert_eq!(self.threads[slot].wait, None);
                assert_eq!(self.threads[slot].generation, target.thread.generation);
                assert_eq!(self.threads[slot].process, target.process.slot as usize);
                assert_ne!(target.process, prepared.process);
                assert_eq!(target.virtual_hart, prepared.virtual_hart);
                assert_eq!(
                    self.processes[target.process.slot as usize].state,
                    ProcessState::Live
                );
                assert_eq!(
                    self.processes[target.process.slot as usize].generation,
                    target.process.generation
                );
                assert_eq!(
                    self.processes[target.process.slot as usize].address_space_satp,
                    target.address_space_satp
                );
                assert_eq!(
                    core::ptr::addr_of!(self.threads[slot].frame) as usize,
                    target.frame
                );
                let stack = unsafe {
                    core::ptr::addr_of!(self.kernel_stacks)
                        .cast::<KernelStack>()
                        .add(slot) as usize
                };
                assert_eq!(
                    stack.checked_add(KERNEL_STACK_BYTES),
                    Some(target.kernel_stack_top)
                );
                self.threads[slot].state = ThreadState::Running;
                self.current_thread = slot;
                self.current_context = target.frame;
                self.current_address_space_satp = target.address_space_satp;
                self.current_kernel_stack_top = target.kernel_stack_top;
                Some(crate::lifecycle::FormalFirstVuExecution::new(
                    target.process,
                    target.thread,
                    target.address_space_satp,
                    target.frame,
                    target.kernel_stack_top,
                ))
            }
            PreparedFormalTerminalSuccessor::ResumableIdle { kernel_idle_satp } => {
                assert_eq!(self.kernel_idle_satp, *kernel_idle_satp);
                self.current_thread = INVALID_SLOT;
                self.current_context = 0;
                self.current_address_space_satp = 0;
                self.current_kernel_stack_top = 0;
                None
            }
        }
    }

    pub(crate) fn commit_formal_future_wake_batch(
        &mut self,
        waits: &mut ProductionWaitCore,
        mut prepared: PreparedFormalFutureWakeBatch,
    ) {
        self.commit_formal_future_wake_batch_in_place(waits, &mut prepared);
    }

    /// In-place future-wake commit for a caller-owned operation scratch.  It consumes each staged
    /// preview directly into the Ready projection and never constructs a second wake aggregate.
    pub(crate) fn commit_formal_future_wake_batch_in_place(
        &mut self,
        waits: &mut ProductionWaitCore,
        prepared: &mut PreparedFormalFutureWakeBatch,
    ) {
        assert!(prepared.count <= PRODUCTION_THREAD_SLOTS);
        assert_eq!(prepared.wakes.as_slice().len(), prepared.count);
        for index in 0..prepared.count {
            // SAFETY: every entry below count was initialized by the direct-output preflight.
            let entry = unsafe { prepared.entries[index].assume_init_ref() };
            let slot = entry.thread.slot as usize;
            assert!(slot < PRODUCTION_THREAD_SLOTS);
            assert!(entry.thread.generation != 0);
            assert!(entry.process.kind == HandleType::Process);
            assert!(entry.thread.kind == HandleType::Thread);
            assert_eq!(entry.preview.owner(), entry.preview.wait().thread);
            assert_eq!(
                entry.preview.wait().thread,
                ThreadKey {
                    slot: entry.thread.slot,
                    generation: entry.thread.generation,
                }
            );
            assert!(prepared.wakes.as_slice().contains(&entry.preview.wait()));
            assert_eq!(self.threads[slot].state, ThreadState::Waiting);
            assert_eq!(self.threads[slot].wait, Some(entry.preview.wait()));
            assert_eq!(self.threads[slot].generation, entry.thread.generation);
            assert_eq!(self.threads[slot].process, entry.process.slot as usize);
            let process_slot = entry.process.slot as usize;
            assert!(process_slot < PRODUCTION_PROCESS_SLOTS);
            assert_eq!(self.processes[process_slot].state, ProcessState::Live);
            assert_eq!(
                self.processes[process_slot].generation,
                entry.process.generation
            );
            assert_eq!(
                self.processes[process_slot].address_space_satp,
                entry.address_space_satp
            );
            assert_eq!(
                core::ptr::addr_of!(self.threads[slot].frame) as usize,
                entry.frame
            );
            let stack = unsafe {
                core::ptr::addr_of!(self.kernel_stacks)
                    .cast::<KernelStack>()
                    .add(slot) as usize
            };
            assert_eq!(
                stack.checked_add(KERNEL_STACK_BYTES),
                Some(entry.kernel_stack_top)
            );
            let wait = waits.observe_terminal_snapshot(entry.preview);
            waits.assert_prepared_wait_result(&wait);
        }
        for entry in &mut prepared.entries[..prepared.count] {
            // SAFETY: the first pass proved the exact terminal snapshot and this entry is
            // consumed exactly once into the final Ready projection.
            let entry = unsafe { entry.assume_init_read() };
            let wait = waits.observe_terminal_snapshot(entry.preview);
            let result = waits.commit_take_result(wait);
            assert_eq!(result, entry.preview.result());
            let slot = entry.thread.slot as usize;
            let frame = &mut self.threads[slot].frame;
            frame.regs[10] = result.status as u64 as usize;
            frame.regs[11] = result.user_key as usize;
            frame.regs[12] = result.readiness_sequence as usize;
            frame.regs[13] =
                shared::kernel_abi::pack_wait_observation(result.spec_index, result.readiness)
                    as usize;
            self.threads[slot].state = ThreadState::Ready;
            self.threads[slot].wait = None;
        }
        prepared.count = 0;
    }

    fn commit_formal_wake_batch(
        &mut self,
        waits: &mut ProductionWaitCore,
        prepared: PreparedFormalWakeBatch,
    ) {
        // All publication invariants are checked before the first WaitCore mutation. The second
        // loop is a fixed, infallible tail under the same mutation gate.
        for index in 0..prepared.count {
            // SAFETY: every entry below count was initialized by preflight_formal_wake_batch.
            let entry = unsafe { prepared.entries[index].assume_init_ref() };
            let slot = entry.thread.slot as usize;
            assert!(entry.thread.generation != 0);
            let owner = ThreadKey {
                slot: entry.thread.slot,
                generation: entry.thread.generation,
            };
            assert_eq!(entry.wait.owner(), owner);
            waits.assert_prepared_wait_result(&entry.wait);
            assert_eq!(self.threads[slot].state, ThreadState::Waiting);
            assert_eq!(self.threads[slot].wait, Some(entry.wait.wait()));
            assert_eq!(self.threads[slot].generation, entry.thread.generation);
            assert_eq!(self.threads[slot].process, entry.process.slot as usize);
            assert_eq!(
                self.processes[entry.process.slot as usize].state,
                ProcessState::Live
            );
            assert_eq!(
                self.processes[entry.process.slot as usize].generation,
                entry.process.generation
            );
            assert_eq!(
                self.processes[entry.process.slot as usize].address_space_satp,
                entry.address_space_satp
            );
            assert_eq!(
                core::ptr::addr_of!(self.threads[slot].frame) as usize,
                entry.frame
            );
            let stack = unsafe {
                core::ptr::addr_of!(self.kernel_stacks)
                    .cast::<KernelStack>()
                    .add(slot) as usize
            };
            assert_eq!(
                stack.checked_add(KERNEL_STACK_BYTES),
                Some(entry.kernel_stack_top)
            );
        }
        for index in 0..prepared.count {
            // SAFETY: every entry below count was initialized by preflight_formal_wake_batch.
            let entry = unsafe { prepared.entries[index].assume_init_read() };
            let result = waits.commit_take_result(entry.wait);
            assert_eq!(result, entry.predicted);
            let slot = entry.thread.slot as usize;
            let frame = &mut self.threads[slot].frame;
            frame.regs[10] = result.status as u64 as usize;
            frame.regs[11] = result.user_key as usize;
            frame.regs[12] = result.readiness_sequence as usize;
            frame.regs[13] =
                shared::kernel_abi::pack_wait_observation(result.spec_index, result.readiness)
                    as usize;
            self.threads[slot].state = ThreadState::Ready;
            self.threads[slot].wait = None;
        }
    }

    #[cfg(target_arch = "riscv64")]
    fn kernel_idle_satp(&self) -> usize {
        self.kernel_idle_satp
    }

    #[cfg(any(test, target_arch = "riscv64"))]
    fn resumable_idle_publication(&self) -> bool {
        self.current_thread == INVALID_SLOT
            && self.current_context == 0
            && self.current_address_space_satp == 0
            && self.current_kernel_stack_top == 0
            && self.kernel_idle_satp != 0
    }
    /// 大型表与 kernel stacks 必须直接写最终位置，禁止在 boot stack 上构造整个返回值。
    ///
    /// # Safety
    /// `target` 必须是一个对齐、未初始化且不会移动的唯一 storage；初始化返回前不得投影。
    unsafe fn init_in_place(target: *mut Self, virtual_hart: u8, kernel_idle_satp: usize) {
        assert!(virtual_hart != 0 && virtual_hart < 64);
        assert_ne!(kernel_idle_satp, 0);
        unsafe {
            let processes = core::ptr::addr_of_mut!((*target).processes).cast::<Process>();
            for slot in 0..PRODUCTION_PROCESS_SLOTS {
                processes.add(slot).write(Process::vacant());
            }

            let threads = core::ptr::addr_of_mut!((*target).threads).cast::<Thread>();
            for slot in 0..PRODUCTION_THREAD_SLOTS {
                threads.add(slot).write(Thread::vacant());
            }

            let stacks = core::ptr::addr_of_mut!((*target).kernel_stacks).cast::<u8>();
            stacks.write_bytes(
                0,
                core::mem::size_of::<KernelStack>() * PRODUCTION_THREAD_SLOTS,
            );

            let reservations =
                core::ptr::addr_of_mut!((*target).reservations).cast::<Option<LaunchReservation>>();
            for slot in 0..PRODUCTION_PROCESS_SLOTS {
                reservations.add(slot).write(None);
            }

            core::ptr::addr_of_mut!((*target).current_thread).write(INVALID_SLOT);
            core::ptr::addr_of_mut!((*target).current_context).write(0);
            core::ptr::addr_of_mut!((*target).current_address_space_satp).write(0);
            core::ptr::addr_of_mut!((*target).current_kernel_stack_top).write(0);
            core::ptr::addr_of_mut!((*target).virtual_hart).write(virtual_hart);
            core::ptr::addr_of_mut!((*target).kernel_idle_satp).write(kernel_idle_satp);
        }
    }

    fn preflight_formal_terminal_deschedule(
        &self,
        execution: &crate::lifecycle::FormalFirstVuExecution,
    ) -> Result<PreparedFormalTerminalDeschedule, KernelStatus> {
        self.exact_current_handles(execution)?;
        if self.virtual_hart == 0
            || self.virtual_hart >= 64
            || self.kernel_idle_satp == 0
            || self.kernel_idle_satp == execution.address_space_satp()
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedFormalTerminalDeschedule {
            process: execution.process(),
            thread: execution.thread(),
            address_space_satp: execution.address_space_satp(),
            frame: execution.frame(),
            kernel_stack_top: execution.kernel_stack_top(),
            virtual_hart: self.virtual_hart,
            kernel_idle_satp: self.kernel_idle_satp,
        })
    }

    /// Read-only publication half of a resumable Active-root WaitOne edge.  No wait registration
    /// or lifecycle effect is allowed until this exact Running tuple has been captured.
    fn preflight_formal_resumable_deschedule(
        &self,
        execution: &crate::lifecycle::FormalFirstVuExecution,
    ) -> Result<PreparedFormalResumableDeschedule, KernelStatus> {
        self.exact_current_handles(execution)?;
        let slot = execution.thread().slot as usize;
        if self.threads[slot].wait.is_some()
            || self.virtual_hart == 0
            || self.virtual_hart >= 64
            || self.kernel_idle_satp == 0
            || self.kernel_idle_satp == execution.address_space_satp()
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedFormalResumableDeschedule {
            process: execution.process(),
            thread: execution.thread(),
            address_space_satp: execution.address_space_satp(),
            frame: execution.frame(),
            kernel_stack_top: execution.kernel_stack_top(),
            virtual_hart: self.virtual_hart,
            kernel_idle_satp: self.kernel_idle_satp,
        })
    }

    /// Validate the idle scheduler state and bind the canonical post-expiry target.  The idle
    /// origin is intentionally not stored in publication; its only proof is the existing
    /// Waiting(Some(WaitId)) Thread record together with the terminal WakeBatch passed by the
    /// caller.
    fn preflight_formal_resumable_resume_target(
        &self,
        target: PreparedFormalReadyTarget,
        wakes: &PreparedFormalWakeBatch,
    ) -> Result<PreparedFormalResumableResume, KernelStatus> {
        if self.current_thread < PRODUCTION_THREAD_SLOTS
            || self.current_context != 0
            || self.current_address_space_satp != 0
            || self.current_kernel_stack_top != 0
            || self.virtual_hart == 0
            || self.virtual_hart >= 64
        {
            return Err(KernelStatus::WrongState);
        }
        let target_slot = target.thread.slot as usize;
        let process_slot = target.process.slot as usize;
        if process_slot >= PRODUCTION_PROCESS_SLOTS || target_slot >= PRODUCTION_THREAD_SLOTS {
            return Err(KernelStatus::InvalidHandle);
        }
        let thread = &self.threads[target_slot];
        let process = &self.processes[process_slot];
        let target_wake = (0..wakes.count).find_map(|index| {
            // SAFETY: every entry below count is initialized by wake preflight.
            let entry = unsafe { wakes.entries[index].assume_init_ref() };
            (entry.thread == target.thread).then_some(entry)
        });
        let target_wake_wait = target_wake.map(|entry| entry.wait.wait());
        if target.process.kind != HandleType::Process
            || target.thread.kind != HandleType::Thread
            || target.virtual_hart != self.virtual_hart
            || (target_wake.is_none()
                && (thread.state != ThreadState::Ready || thread.wait.is_some()))
            || (target_wake_wait.is_some()
                && (thread.state != ThreadState::Waiting || thread.wait != target_wake_wait))
            || thread.generation != target.thread.generation
            || thread.process != process_slot
            || process.state != ProcessState::Live
            || process.initial_thread != target_slot
            || process.generation != target.process.generation
            || process.address_space_satp != target.address_space_satp
            || thread.execution_class != ExecutionClass::NativeRv64Integer
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedFormalResumableResume {
            target,
            virtual_hart: self.virtual_hart,
        })
    }

    fn preflight_formal_resumable_resume_target_after_future_wake(
        &self,
        target: PreparedFormalReadyTarget,
        wakes: &PreparedFormalFutureWakeBatch,
    ) -> Result<PreparedFormalResumableResume, KernelStatus> {
        if self.current_thread < PRODUCTION_THREAD_SLOTS
            || self.current_context != 0
            || self.current_address_space_satp != 0
            || self.current_kernel_stack_top != 0
            || self.virtual_hart == 0
            || self.virtual_hart >= 64
        {
            return Err(KernelStatus::WrongState);
        }
        let target_slot = target.thread.slot as usize;
        let process_slot = target.process.slot as usize;
        if process_slot >= PRODUCTION_PROCESS_SLOTS || target_slot >= PRODUCTION_THREAD_SLOTS {
            return Err(KernelStatus::InvalidHandle);
        }
        let thread = &self.threads[target_slot];
        let process = &self.processes[process_slot];
        let target_wake = (0..wakes.count).find_map(|index| {
            // SAFETY: every entry below count is initialized by future-wake preflight.
            let entry = unsafe { wakes.entries[index].assume_init_ref() };
            (entry.thread == target.thread).then_some(entry)
        });
        let target_wake_wait = target_wake.map(|entry| entry.preview.wait());
        if target.process.kind != HandleType::Process
            || target.thread.kind != HandleType::Thread
            || target.virtual_hart != self.virtual_hart
            || (target_wake.is_none()
                && (thread.state != ThreadState::Ready || thread.wait.is_some()))
            || (target_wake_wait.is_some()
                && (thread.state != ThreadState::Waiting || thread.wait != target_wake_wait))
            || thread.generation != target.thread.generation
            || thread.process != process_slot
            || process.state != ProcessState::Live
            || process.initial_thread != target_slot
            || process.generation != target.process.generation
            || process.address_space_satp != target.address_space_satp
            || thread.execution_class != ExecutionClass::NativeRv64Integer
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedFormalResumableResume {
            target,
            virtual_hart: self.virtual_hart,
        })
    }

    /// Read-only scheduler/publication preflight for the exact Running PM and Ready MM pair.
    /// This must run before `WaitCore::prepare_wait` publishes Registering state.
    fn preflight_formal_wait_switch(
        &self,
        current: &crate::lifecycle::FormalFirstVuExecution,
        target: StartFact,
        target_satp: usize,
    ) -> Result<PreparedFormalWaitSwitch, KernelStatus> {
        self.exact_current_handles(current)?;
        if target.process.kind != HandleType::Process
            || target.thread.kind != HandleType::Thread
            || target.process == current.process()
            || target.thread == current.thread()
            || target_satp == 0
            || target_satp == current.address_space_satp()
            || self.virtual_hart == 0
            || self.virtual_hart >= 64
        {
            return Err(KernelStatus::OperationDenied);
        }
        let process_slot = target.process.slot as usize;
        let thread_slot = target.thread.slot as usize;
        if process_slot >= PRODUCTION_PROCESS_SLOTS || thread_slot >= PRODUCTION_THREAD_SLOTS {
            return Err(KernelStatus::InvalidHandle);
        }
        let process = &self.processes[process_slot];
        let thread = &self.threads[thread_slot];
        if process.state != ProcessState::Live
            || process.generation != target.process.generation
            || process.address_space_satp != target_satp
            || process.initial_thread != thread_slot
            || thread.state != ThreadState::Ready
            || thread.generation != target.thread.generation
            || thread.process != process_slot
            || thread.execution_class != ExecutionClass::NativeRv64Integer
        {
            return Err(KernelStatus::StalePermit);
        }
        let target_frame = core::ptr::addr_of!(thread.frame) as usize;
        let target_stack = core::ptr::addr_of!(self.kernel_stacks)
            .cast::<KernelStack>()
            .wrapping_add(thread_slot) as usize;
        let target_stack_top = target_stack
            .checked_add(KERNEL_STACK_BYTES)
            .ok_or(KernelStatus::ResourceExhausted)?;
        if target_frame == 0 || target_frame & 7 != 0 || target_stack_top & 15 != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedFormalWaitSwitch {
            target_start: target,
            from_process: current.process(),
            from_thread: current.thread(),
            from_satp: current.address_space_satp(),
            from_frame: current.frame(),
            from_stack_top: current.kernel_stack_top(),
            target_process: target.process,
            target_thread: target.thread,
            target_satp,
            target_frame,
            target_stack_top,
            virtual_hart: self.virtual_hart,
        })
    }

    /// Read-only scheduler preflight for an active wait.  The lifecycle half supplies the
    /// target StartFact, while the publication half supplies the independently selected Ready
    /// target; binding both here prevents a waited object from smuggling in a scheduler target.
    fn preflight_formal_active_wait_switch(
        &self,
        current: &crate::lifecycle::FormalFirstVuExecution,
        target: &PreparedFormalReadyTarget,
        target_start: StartFact,
        target_satp: usize,
    ) -> Result<PreparedFormalWaitSwitch, KernelStatus> {
        if target.process() != target_start.process
            || target.thread() != target_start.thread
            || target.address_space_satp() != target_satp
        {
            return Err(KernelStatus::StalePermit);
        }
        self.preflight_formal_wait_switch(current, target_start, target_satp)
    }

    /// Read-only scheduler/publication admission for MM first Ready.  The only permitted target
    /// is the PM reconstructed by the ledger/lifecycle preflight; this method obtains its exact
    /// kernel-owned `WaitId` without scanning the Thread table for a plausible waiter.
    fn preflight_formal_mm_ready_switch(
        &self,
        current: &crate::lifecycle::FormalFirstVuExecution,
        pm_start: StartFact,
        pm_satp: usize,
    ) -> Result<PreparedFormalMmReadySwitch, KernelStatus> {
        self.exact_current_handles(current)?;
        if pm_start.process.kind != HandleType::Process
            || pm_start.thread.kind != HandleType::Thread
            || pm_start.process == current.process()
            || pm_start.thread == current.thread()
            || pm_satp == 0
            || pm_satp == current.address_space_satp()
            || self.virtual_hart == 0
            || self.virtual_hart >= 64
        {
            return Err(KernelStatus::OperationDenied);
        }
        let pm_process_slot = pm_start.process.slot as usize;
        let pm_thread_slot = pm_start.thread.slot as usize;
        if pm_process_slot >= PRODUCTION_PROCESS_SLOTS || pm_thread_slot >= PRODUCTION_THREAD_SLOTS
        {
            return Err(KernelStatus::InvalidHandle);
        }
        let pm_process = &self.processes[pm_process_slot];
        let pm_thread = &self.threads[pm_thread_slot];
        let pm_wait = pm_thread.wait.ok_or(KernelStatus::StalePermit)?;
        if pm_process.state != ProcessState::Live
            || pm_process.generation != pm_start.process.generation
            || pm_process.address_space_satp != pm_satp
            || pm_process.initial_thread != pm_thread_slot
            || pm_thread.state != ThreadState::Waiting
            || pm_thread.generation != pm_start.thread.generation
            || pm_thread.process != pm_process_slot
            || pm_thread.execution_class != ExecutionClass::NativeRv64Integer
        {
            return Err(KernelStatus::StalePermit);
        }
        let pm_frame = core::ptr::addr_of!(pm_thread.frame) as usize;
        let pm_stack = core::ptr::addr_of!(self.kernel_stacks)
            .cast::<KernelStack>()
            .wrapping_add(pm_thread_slot) as usize;
        let pm_stack_top = pm_stack
            .checked_add(KERNEL_STACK_BYTES)
            .ok_or(KernelStatus::ResourceExhausted)?;
        if pm_frame == 0 || pm_frame & 7 != 0 || pm_stack_top & 15 != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedFormalMmReadySwitch {
            mm_process: current.process(),
            mm_thread: current.thread(),
            mm_satp: current.address_space_satp(),
            mm_frame: current.frame(),
            mm_stack_top: current.kernel_stack_top(),
            pm_process: pm_start.process,
            pm_thread: pm_start.thread,
            pm_satp,
            pm_frame,
            pm_stack_top,
            pm_wait,
            virtual_hart: self.virtual_hart,
        })
    }

    /// First non-fallible publication step after WaitCore committed `Waiting`.  The old current
    /// tuple remains pinned until hardware and VM truth switch, so no scheduler observer may run
    /// between this write and [`Self::commit_formal_wait_switch`].
    fn commit_formal_waiting(&mut self, prepared: &PreparedFormalWaitSwitch, wait: WaitId) {
        let slot = prepared.from_thread.slot as usize;
        assert_eq!(self.current_thread, slot);
        assert_eq!(self.current_context, prepared.from_frame);
        assert_eq!(self.current_address_space_satp, prepared.from_satp);
        assert_eq!(self.current_kernel_stack_top, prepared.from_stack_top);
        assert_eq!(self.threads[slot].state, ThreadState::Running);
        self.threads[slot].state = ThreadState::Waiting;
        self.threads[slot].wait = Some(wait);
    }

    /// First publication step after WaitCore has committed Waiting.  Keep the exact Running
    /// current tuple until the prepared MM -> idle VM/hardware edge has completed.
    fn commit_formal_resumable_wait_publish(
        &mut self,
        prepared: &PreparedFormalResumableDeschedule,
        wait: WaitId,
    ) {
        let slot = prepared.thread.slot as usize;
        assert_eq!(self.current_thread, slot);
        assert_eq!(self.current_context, prepared.frame);
        assert_eq!(self.current_address_space_satp, prepared.address_space_satp);
        assert_eq!(self.current_kernel_stack_top, prepared.kernel_stack_top);
        assert_eq!(self.virtual_hart, prepared.virtual_hart);
        assert_eq!(self.threads[slot].state, ThreadState::Running);
        assert_eq!(self.threads[slot].wait, None);
        assert_eq!(self.threads[slot].generation, prepared.thread.generation);
        assert_eq!(self.threads[slot].process, prepared.process.slot as usize);
        assert_eq!(
            self.processes[prepared.process.slot as usize].state,
            ProcessState::Live
        );
        assert_eq!(
            self.processes[prepared.process.slot as usize].generation,
            prepared.process.generation
        );
        assert_eq!(
            self.processes[prepared.process.slot as usize].address_space_satp,
            prepared.address_space_satp
        );
        self.threads[slot].state = ThreadState::Waiting;
        self.threads[slot].wait = Some(wait);
    }

    /// Final fixed publication step after the MM -> idle VM/hardware edge.  The proof token
    /// supplies every identity; this step only clears the four scheduler-current fields.
    fn commit_formal_resumable_wait_clear(
        &mut self,
        prepared: PreparedFormalResumableDeschedule,
        wait: WaitId,
    ) {
        let slot = prepared.thread.slot as usize;
        assert_eq!(self.current_thread, slot);
        assert_eq!(self.current_context, prepared.frame);
        assert_eq!(self.current_address_space_satp, prepared.address_space_satp);
        assert_eq!(self.current_kernel_stack_top, prepared.kernel_stack_top);
        assert_eq!(self.virtual_hart, prepared.virtual_hart);
        assert_eq!(self.threads[slot].state, ThreadState::Waiting);
        assert_eq!(self.threads[slot].wait, Some(wait));
        assert_eq!(self.threads[slot].generation, prepared.thread.generation);
        assert_eq!(self.threads[slot].process, prepared.process.slot as usize);
        assert_eq!(
            self.processes[prepared.process.slot as usize].state,
            ProcessState::Live
        );
        assert_eq!(
            self.processes[prepared.process.slot as usize].generation,
            prepared.process.generation
        );
        assert_eq!(
            self.processes[prepared.process.slot as usize].address_space_satp,
            prepared.address_space_satp
        );
        self.current_thread = INVALID_SLOT;
        self.current_context = 0;
        self.current_address_space_satp = 0;
        self.current_kernel_stack_top = 0;
    }

    fn commit_formal_fault_block_publish(&mut self, prepared: &PreparedFormalResumableDeschedule) {
        let slot = prepared.thread.slot as usize;
        assert_eq!(self.current_thread, slot);
        assert_eq!(self.current_context, prepared.frame);
        assert_eq!(self.current_address_space_satp, prepared.address_space_satp);
        assert_eq!(self.current_kernel_stack_top, prepared.kernel_stack_top);
        assert_eq!(self.threads[slot].state, ThreadState::Running);
        assert_eq!(self.threads[slot].generation, prepared.thread.generation);
        assert_eq!(self.threads[slot].process, prepared.process.slot as usize);
        assert_eq!(self.threads[slot].wait, None);
        // The trap already saved sepc. A memory fault must retry that exact instruction.
        self.threads[slot].state = ThreadState::FaultBlocked;
    }

    fn commit_formal_fault_block_clear(&mut self, prepared: PreparedFormalResumableDeschedule) {
        let slot = prepared.thread.slot as usize;
        assert_eq!(self.current_thread, slot);
        assert_eq!(self.current_context, prepared.frame);
        assert_eq!(self.current_address_space_satp, prepared.address_space_satp);
        assert_eq!(self.current_kernel_stack_top, prepared.kernel_stack_top);
        assert_eq!(self.threads[slot].state, ThreadState::FaultBlocked);
        assert_eq!(self.threads[slot].wait, None);
        self.current_thread = INVALID_SLOT;
        self.current_context = 0;
        self.current_address_space_satp = 0;
        self.current_kernel_stack_top = 0;
    }

    fn preflight_formal_fault_resume(
        &self,
        context: &crate::fault::FaultContext,
    ) -> Result<(), KernelStatus> {
        let slot = context.thread.slot as usize;
        let process_slot = context.process.slot as usize;
        let thread = self.threads.get(slot).ok_or(KernelStatus::InvalidHandle)?;
        let process = self
            .processes
            .get(process_slot)
            .ok_or(KernelStatus::InvalidHandle)?;
        if context.thread.kind != HandleType::Thread
            || context.process.kind != HandleType::Process
            || thread.generation != context.thread.generation
            || thread.process != process_slot
            || process.generation != context.process.generation
            || process.state != ProcessState::Live
            || process.initial_thread != slot
            || process.live_threads != 1
            || thread.state != ThreadState::FaultBlocked
            || thread.wait.is_some()
            || thread.execution_class != ExecutionClass::NativeRv64Integer
            || thread.frame.sepc as u64 != context.instruction_pc
            || self.current_thread == slot
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    fn commit_formal_fault_resume(&mut self, context: &crate::fault::FaultContext) {
        assert!(self.preflight_formal_fault_resume(context).is_ok());
        self.threads[context.thread.slot as usize].state = ThreadState::Ready;
    }

    /// Final idle-resume publication. The wake batch has already moved every expired waiter to
    /// Ready; this tail selects the preflighted canonical target and leaves any other woken
    /// thread Ready.
    fn commit_formal_resumable_target_running(
        &mut self,
        prepared: PreparedFormalResumableResume,
    ) -> crate::lifecycle::FormalFirstVuExecution {
        let target_slot = prepared.target.thread.slot as usize;
        assert_eq!(self.current_thread, INVALID_SLOT);
        assert_eq!(self.current_context, 0);
        assert_eq!(self.current_address_space_satp, 0);
        assert_eq!(self.current_kernel_stack_top, 0);
        assert_eq!(prepared.virtual_hart, self.virtual_hart);
        assert_eq!(self.threads[target_slot].state, ThreadState::Ready);
        assert_eq!(self.threads[target_slot].wait, None);
        assert_eq!(
            self.threads[target_slot].generation,
            prepared.target.thread.generation
        );
        assert_eq!(
            self.threads[target_slot].process,
            prepared.target.process.slot as usize
        );
        assert_eq!(
            self.processes[prepared.target.process.slot as usize].state,
            ProcessState::Live
        );
        assert_eq!(
            self.processes[prepared.target.process.slot as usize].generation,
            prepared.target.process.generation
        );
        assert_eq!(
            self.processes[prepared.target.process.slot as usize].address_space_satp,
            prepared.target.address_space_satp
        );
        assert_eq!(
            core::ptr::addr_of!(self.threads[target_slot].frame) as usize,
            prepared.target.frame
        );
        self.threads[target_slot].state = ThreadState::Running;
        self.current_thread = target_slot;
        self.current_context = prepared.target.frame;
        self.current_address_space_satp = prepared.target.address_space_satp;
        self.current_kernel_stack_top = prepared.target.kernel_stack_top;
        crate::lifecycle::FormalFirstVuExecution::new(
            prepared.target.process,
            prepared.target.thread,
            prepared.target.address_space_satp,
            prepared.target.frame,
            prepared.target.kernel_stack_top,
        )
    }

    /// Final fixed-size publication after hardware/VM truth names MM.  Until this method returns,
    /// the artifact's unique trap mutation gate excludes all scheduler observers.
    fn commit_formal_wait_switch(
        &mut self,
        prepared: PreparedFormalWaitSwitch,
    ) -> crate::lifecycle::FormalFirstVuExecution {
        let from_slot = prepared.from_thread.slot as usize;
        let target_slot = prepared.target_thread.slot as usize;
        assert_eq!(self.threads[from_slot].state, ThreadState::Waiting);
        assert_eq!(
            self.threads[from_slot].generation,
            prepared.from_thread.generation
        );
        assert_eq!(
            self.processes[prepared.from_process.slot as usize].generation,
            prepared.from_process.generation
        );
        assert_eq!(self.threads[target_slot].state, ThreadState::Ready);
        assert_eq!(self.threads[target_slot].wait, None);
        assert_eq!(
            self.threads[target_slot].generation,
            prepared.target_thread.generation
        );
        assert_eq!(
            self.threads[target_slot].process,
            prepared.target_process.slot as usize
        );
        assert_eq!(self.virtual_hart, prepared.virtual_hart);
        self.threads[target_slot].state = ThreadState::Running;
        self.threads[target_slot].wait = None;
        self.current_thread = target_slot;
        self.current_context = prepared.target_frame;
        self.current_address_space_satp = prepared.target_satp;
        self.current_kernel_stack_top = prepared.target_stack_top;
        crate::lifecycle::FormalFirstVuExecution::new(
            prepared.target_process,
            prepared.target_thread,
            prepared.target_satp,
            prepared.target_frame,
            prepared.target_stack_top,
        )
    }

    /// Infallible publication tail for the first MM Ready handoff.  The Ready edge is deliberately
    /// split so the one current MM becomes non-running before PM's exact saved wait is released;
    /// no ready queue or implicit waiter selection is introduced.
    fn commit_formal_mm_ready_mm_ready(&mut self, prepared: &PreparedFormalMmReadySwitch) {
        let slot = prepared.mm_thread.slot as usize;
        assert_eq!(self.current_thread, slot);
        assert_eq!(self.current_context, prepared.mm_frame);
        assert_eq!(self.current_address_space_satp, prepared.mm_satp);
        assert_eq!(self.current_kernel_stack_top, prepared.mm_stack_top);
        assert_eq!(self.threads[slot].state, ThreadState::Running);
        assert_eq!(self.threads[slot].wait, None);
        assert_eq!(self.threads[slot].generation, prepared.mm_thread.generation);
        assert_eq!(
            self.threads[slot].process,
            prepared.mm_process.slot as usize
        );
        self.threads[slot].state = ThreadState::Ready;
    }

    fn commit_formal_mm_ready_pm_ready(&mut self, prepared: &PreparedFormalMmReadySwitch) {
        let slot = prepared.pm_thread.slot as usize;
        assert_eq!(self.threads[slot].state, ThreadState::Waiting);
        assert_eq!(self.threads[slot].wait, Some(prepared.pm_wait));
        assert_eq!(self.threads[slot].generation, prepared.pm_thread.generation);
        assert_eq!(
            self.threads[slot].process,
            prepared.pm_process.slot as usize
        );
        self.threads[slot].state = ThreadState::Ready;
        self.threads[slot].wait = None;
    }

    fn commit_formal_mm_ready_pm_running(
        &mut self,
        prepared: PreparedFormalMmReadySwitch,
    ) -> crate::lifecycle::FormalFirstVuExecution {
        let mm_slot = prepared.mm_thread.slot as usize;
        let pm_slot = prepared.pm_thread.slot as usize;
        assert_eq!(self.threads[mm_slot].state, ThreadState::Ready);
        assert_eq!(self.threads[pm_slot].state, ThreadState::Ready);
        assert_eq!(self.threads[pm_slot].wait, None);
        assert_eq!(self.virtual_hart, prepared.virtual_hart);
        self.threads[pm_slot].state = ThreadState::Running;
        self.current_thread = pm_slot;
        self.current_context = prepared.pm_frame;
        self.current_address_space_satp = prepared.pm_satp;
        self.current_kernel_stack_top = prepared.pm_stack_top;
        crate::lifecycle::FormalFirstVuExecution::new(
            prepared.pm_process,
            prepared.pm_thread,
            prepared.pm_satp,
            prepared.pm_frame,
            prepared.pm_stack_top,
        )
    }

    /// Infallible half of the post-D90 scheduler transition. D90 and both preflight tokens have
    /// already proved the exact Frozen publication and VM ownership. The terminal tail therefore
    /// performs only the fixed current-publication clear; it cannot rediscover or validate state.
    fn commit_frozen_current_clear(&mut self, prepared: PreparedFormalTerminalDeschedule) {
        let _ = prepared;
        self.current_thread = INVALID_SLOT;
        self.current_context = 0;
        self.current_address_space_satp = 0;
        self.current_kernel_stack_top = 0;
    }

    fn assert_formal_fault_frozen(&self, context: &crate::fault::FaultContext) {
        let thread = &self.threads[context.thread.slot as usize];
        assert_eq!(thread.generation, context.thread.generation);
        assert_eq!(thread.process, context.process.slot as usize);
        assert_eq!(thread.state, ThreadState::Frozen);
        assert_eq!(thread.wait, None);
    }

    /// PM's committed barrier prevents user restoration. Keep the live pager Ready for the
    /// original generation teardown to freeze it later; its source stack is no longer running.
    fn commit_formal_pager_barrier_clear(&mut self, prepared: PreparedFormalTerminalDeschedule) {
        let slot = prepared.thread.slot as usize;
        assert_eq!(self.current_thread, slot);
        assert_eq!(self.current_context, prepared.frame);
        assert_eq!(self.current_address_space_satp, prepared.address_space_satp);
        assert_eq!(self.current_kernel_stack_top, prepared.kernel_stack_top);
        assert_eq!(self.threads[slot].state, ThreadState::Running);
        assert_eq!(self.threads[slot].generation, prepared.thread.generation);
        assert_eq!(self.threads[slot].process, prepared.process.slot as usize);
        assert_eq!(self.threads[slot].wait, None);
        self.threads[slot].state = ThreadState::Ready;
        self.commit_frozen_current_clear(prepared);
    }

    /// Project the exact current Process HandleTable without asking lifecycle publication to
    /// manufacture a second table reference. The production composite may read lifecycle facts
    /// while this shared reference is live, but it must not call `handles[_mut]` again.
    fn exact_current_handles(
        &self,
        execution: &crate::lifecycle::FormalFirstVuExecution,
    ) -> Result<&HandleTable<MAX_HANDLES_PER_PROCESS>, KernelStatus> {
        let thread_slot = execution.thread().slot as usize;
        let process_slot = execution.process().slot as usize;
        if thread_slot >= PRODUCTION_THREAD_SLOTS
            || process_slot >= PRODUCTION_PROCESS_SLOTS
            || self.current_thread != thread_slot
            || self.current_address_space_satp != execution.address_space_satp()
            || self.current_context != execution.frame()
            || self.current_kernel_stack_top != execution.kernel_stack_top()
        {
            return Err(KernelStatus::WrongState);
        }
        let thread = &self.threads[thread_slot];
        let process = &self.processes[process_slot];
        let frame = core::ptr::addr_of!(thread.frame) as usize;
        let stack = core::ptr::addr_of!(self.kernel_stacks)
            .cast::<KernelStack>()
            .wrapping_add(thread_slot) as usize;
        if thread.state != ThreadState::Running
            || thread.wait.is_some()
            || thread.generation != execution.thread().generation
            || thread.process != process_slot
            || thread.execution_class != ExecutionClass::NativeRv64Integer
            || process.state != ProcessState::Live
            || process.generation != execution.process().generation
            || process.initial_thread != thread_slot
            || process.address_space_satp != execution.address_space_satp()
            || frame != execution.frame()
            || stack.checked_add(KERNEL_STACK_BYTES) != Some(execution.kernel_stack_top())
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(&process.handles)
    }

    fn exact_current_handles_mut(
        &mut self,
        execution: &crate::lifecycle::FormalFirstVuExecution,
    ) -> Result<&mut HandleTable<MAX_HANDLES_PER_PROCESS>, KernelStatus> {
        let process_slot = execution.process().slot as usize;
        let thread_slot = execution.thread().slot as usize;
        if thread_slot >= PRODUCTION_THREAD_SLOTS || process_slot >= PRODUCTION_PROCESS_SLOTS {
            return Err(KernelStatus::WrongState);
        }
        let current_thread = self.current_thread;
        let current_context = self.current_context;
        let current_satp = self.current_address_space_satp;
        let current_stack_top = self.current_kernel_stack_top;
        if current_thread != thread_slot
            || current_context != execution.frame()
            || current_satp != execution.address_space_satp()
            || current_stack_top != execution.kernel_stack_top()
        {
            return Err(KernelStatus::WrongState);
        }
        let thread = &self.threads[thread_slot];
        let stack = core::ptr::addr_of!(self.kernel_stacks)
            .cast::<KernelStack>()
            .wrapping_add(thread_slot) as usize;
        let process = &mut self.processes[process_slot];
        let frame = core::ptr::addr_of!(thread.frame) as usize;
        if thread.state != ThreadState::Running
            || thread.wait.is_some()
            || thread.generation != execution.thread().generation
            || thread.process != process_slot
            || thread.execution_class != ExecutionClass::NativeRv64Integer
            || process.state != ProcessState::Live
            || process.generation != execution.process().generation
            || process.initial_thread != thread_slot
            || process.address_space_satp != execution.address_space_satp()
            || frame != execution.frame()
            || stack.checked_add(KERNEL_STACK_BYTES) != Some(execution.kernel_stack_top())
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(&mut process.handles)
    }
}

/// StartCommit 持有的不可复制 publication token。两个 raw pointer 只指向同一个
/// `FormalRuntimeStorage` 中不重叠、不会移动的字段。
struct FormalProcessPublication {
    state: *mut FormalPublicationState,
    waits: *mut ProductionWaitCore,
}

impl FormalProcessPublication {
    /// # Safety
    /// 两个指针必须来自同一个尚未发布、之后永不移动的 Formal runtime storage；调用方必须保证
    /// 整个 kernel incarnation 只有一个 token。
    unsafe fn new(state: *mut FormalPublicationState, waits: *mut ProductionWaitCore) -> Self {
        Self { state, waits }
    }

    unsafe fn process_ptr(&self, slot: usize) -> *mut Process {
        debug_assert!(slot < PRODUCTION_PROCESS_SLOTS);
        unsafe {
            core::ptr::addr_of_mut!((*self.state).processes)
                .cast::<Process>()
                .add(slot)
        }
    }

    unsafe fn thread_ptr(&self, slot: usize) -> *mut Thread {
        debug_assert!(slot < PRODUCTION_THREAD_SLOTS);
        unsafe {
            core::ptr::addr_of_mut!((*self.state).threads)
                .cast::<Thread>()
                .add(slot)
        }
    }

    fn valid_pair(process: ObjectRef, thread: ObjectRef) -> bool {
        process.kind == HandleType::Process
            && thread.kind == HandleType::Thread
            && (process.slot as usize) < PRODUCTION_PROCESS_SLOTS
            && (thread.slot as usize) < PRODUCTION_THREAD_SLOTS
            && shared::kernel_abi::RawHandle::new(process.slot, process.generation, process.kind)
                .is_some()
    }

    unsafe fn reservation_ptr(&self) -> *mut [Option<LaunchReservation>; PRODUCTION_PROCESS_SLOTS] {
        unsafe { core::ptr::addr_of_mut!((*self.state).reservations) }
    }

    unsafe fn make_ready(&self, thread_slot: usize) {
        let thread = unsafe { &mut *self.thread_ptr(thread_slot) };
        debug_assert_eq!(thread.state, ThreadState::Reserved);
        thread.state = ThreadState::Ready;
    }
}

impl ProcessHandleTableAccess<MAX_HANDLES_PER_PROCESS> for FormalProcessPublication {
    fn handles(&self, process_slot: usize) -> &HandleTable<MAX_HANDLES_PER_PROCESS> {
        assert!(process_slot < PRODUCTION_PROCESS_SLOTS);
        unsafe { &*core::ptr::addr_of!((*self.process_ptr(process_slot)).handles) }
    }

    fn handles_mut(&mut self, process_slot: usize) -> &mut HandleTable<MAX_HANDLES_PER_PROCESS> {
        assert!(process_slot < PRODUCTION_PROCESS_SLOTS);
        unsafe { &mut *core::ptr::addr_of_mut!((*self.process_ptr(process_slot)).handles) }
    }

    fn handle_pair_mut(
        &mut self,
        first_slot: usize,
        second_slot: usize,
    ) -> (
        &mut HandleTable<MAX_HANDLES_PER_PROCESS>,
        &mut HandleTable<MAX_HANDLES_PER_PROCESS>,
    ) {
        assert!(first_slot < PRODUCTION_PROCESS_SLOTS && second_slot < PRODUCTION_PROCESS_SLOTS);
        assert_ne!(first_slot, second_slot);
        unsafe {
            let first = core::ptr::addr_of_mut!((*self.process_ptr(first_slot)).handles);
            let second = core::ptr::addr_of_mut!((*self.process_ptr(second_slot)).handles);
            (&mut *first, &mut *second)
        }
    }
}

impl ProcessPublicationAccess for FormalProcessPublication {
    fn reserve_launch_slots(
        &mut self,
        process: ObjectRef,
        thread: ObjectRef,
    ) -> Result<(), KernelStatus> {
        if !Self::valid_pair(process, thread) {
            return if process.kind != HandleType::Process || thread.kind != HandleType::Thread {
                Err(KernelStatus::WrongHandleType)
            } else {
                Err(KernelStatus::InvalidHandle)
            };
        }

        let process_slot = process.slot as usize;
        let thread_slot = thread.slot as usize;
        unsafe {
            let target_process = self.process_ptr(process_slot);
            let target_thread = self.thread_ptr(thread_slot);
            if (*target_process).state != ProcessState::Vacant
                || (*target_thread).state != ThreadState::Vacant
                || !(*target_process).handles.is_quiescent()
            {
                return Err(KernelStatus::ResourceExhausted);
            }
            let expected_process_generation = (*target_process)
                .generation
                .checked_add(1)
                .ok_or(KernelStatus::ResourceExhausted)?;
            let expected_thread_generation = (*target_thread)
                .generation
                .checked_add(1)
                .ok_or(KernelStatus::ResourceExhausted)?;
            if process.generation != expected_process_generation
                || thread.generation != expected_thread_generation
            {
                return Err(KernelStatus::StalePermit);
            }

            let reservations = &mut *self.reservation_ptr();
            let Some(entry) = reservations.iter_mut().find(|entry| entry.is_none()) else {
                return Err(KernelStatus::ResourceExhausted);
            };
            (*target_process).state = ProcessState::Reserved;
            (*target_process).generation = process.generation;
            (*target_thread).state = ThreadState::Reserved;
            (*target_thread).generation = thread.generation;
            (*target_thread).process = process_slot;
            *entry = Some(LaunchReservation {
                process_slot,
                process_generation: process.generation,
                thread_slot,
                thread_generation: thread.generation,
            });
        }
        Ok(())
    }

    fn preflight_commit(
        &self,
        process: ObjectRef,
        thread: ObjectRef,
    ) -> Result<(), KernelStatus> {
        if !Self::valid_pair(process, thread) {
            return Err(KernelStatus::InvalidHandle);
        }
        unsafe {
            let found = (&*self.reservation_ptr()).iter().flatten().any(|entry| {
                entry.process_slot == process.slot as usize
                    && entry.process_generation == process.generation
                    && entry.thread_slot == thread.slot as usize
                    && entry.thread_generation == thread.generation
            });
            let process_record = &*self.process_ptr(process.slot as usize);
            let thread_record = &*self.thread_ptr(thread.slot as usize);
            if !found
                || process_record.state != ProcessState::Reserved
                || process_record.generation != process.generation
                || thread_record.state != ThreadState::Reserved
                || thread_record.generation != thread.generation
                || thread_record.process != process.slot as usize
            {
                return Err(KernelStatus::StalePermit);
            }
            let key = ThreadKey::new(thread.slot, thread.generation)
                .ok_or(KernelStatus::InvalidHandle)?;
            (&*self.waits).preflight_bind_thread(key)?;
        }
        Ok(())
    }

    fn commit_thread_ready(&mut self, publication: InitialThreadPublication) {
        let process_slot = publication.process.slot as usize;
        let thread_slot = publication.thread.slot as usize;
        debug_assert!(Self::valid_pair(publication.process, publication.thread));
        unsafe {
            let thread = &mut *self.thread_ptr(thread_slot);
            debug_assert_eq!(thread.state, ThreadState::Reserved);
            debug_assert_eq!(thread.generation, publication.thread.generation);
            debug_assert_eq!(thread.process, process_slot);
            assert_eq!(
                publication.execution_class,
                ExecutionClass::NativeRv64Integer,
                "formal publication accepts only the preflighted Native execution class"
            );
            *thread = Thread::vacant();
            thread.state = ThreadState::Reserved;
            thread.generation = publication.thread.generation;
            thread.process = process_slot;
            thread.execution_class = publication.execution_class;
            thread.frame.sepc = publication.entry_va as usize;
            thread.frame.regs[2] = publication.initial_sp as usize;
            thread.frame.regs[4] = publication.tls_tp.unwrap_or(0) as usize;
            thread.frame.regs[10] = publication.startup_data_va as usize;
            thread.frame.regs[11] = publication.startup_data_bytes as usize;
            thread.frame.regs[12] = publication.startup_abi_revision as usize;

            let key = ThreadKey::new(publication.thread.slot, publication.thread.generation)
                .expect("preflighted Thread identity must be valid");
            (&mut *self.waits).commit_bind_thread(key);
            self.make_ready(thread_slot);
        }
    }

    fn commit_process_live(&mut self, publication: ProcessPublication) {
        let process_slot = publication.fact.process.slot as usize;
        let thread_slot = publication.fact.thread.slot as usize;
        debug_assert!(Self::valid_pair(
            publication.fact.process,
            publication.fact.thread
        ));
        unsafe {
            let process = &mut *self.process_ptr(process_slot);
            debug_assert_eq!(process.state, ProcessState::Reserved);
            debug_assert_eq!(process.generation, publication.fact.process.generation);
            assert_ne!(
                publication.address_space_satp, 0,
                "StartCommit preflight must publish an exact nonzero Sv39 satp"
            );
            let thread = &*self.thread_ptr(thread_slot);
            debug_assert_eq!(thread.state, ThreadState::Reserved);
            debug_assert_eq!(thread.generation, publication.fact.thread.generation);
            debug_assert_eq!(thread.process, process_slot);
            process.state = ProcessState::Live;
            process.generation = publication.fact.process.generation;
            process.address_space_satp = publication.address_space_satp;
            process.initial_thread = thread_slot;
            process.live_threads = 1;

            let reservations = &mut *self.reservation_ptr();
            let entry = reservations
                .iter_mut()
                .find(|entry| {
                    entry.is_some_and(|entry| {
                        entry.process_slot == process_slot
                            && entry.process_generation == publication.fact.process.generation
                            && entry.thread_slot == thread_slot
                            && entry.thread_generation == publication.fact.thread.generation
                    })
                })
                .expect("StartCommit preflight fixed exact formal reservation");
            *entry = None;
        }
    }

    fn current_execution(&self) -> Option<CurrentExecutionProjection> {
        unsafe {
            let state = self.state;
            let thread_slot = (*state).current_thread;
            if thread_slot >= PRODUCTION_THREAD_SLOTS {
                return None;
            }
            let thread = &*self.thread_ptr(thread_slot);
            if thread.state != ThreadState::Running
                || thread.wait.is_some()
                || thread.execution_class != ExecutionClass::NativeRv64Integer
                || thread.process >= PRODUCTION_PROCESS_SLOTS
            {
                return None;
            }
            let process = &*self.process_ptr(thread.process);
            if process.state != ProcessState::Live
                || process.live_threads == 0
                || process.address_space_satp == 0
            {
                return None;
            }
            let frame = core::ptr::addr_of!(thread.frame) as usize;
            let stack = core::ptr::addr_of!((*state).kernel_stacks)
                .cast::<KernelStack>()
                .add(thread_slot) as usize;
            if (*state).current_context != frame
                || (*state).current_address_space_satp != process.address_space_satp
                || (*state).current_kernel_stack_top != stack + KERNEL_STACK_BYTES
            {
                return None;
            }
            let process_ref = ObjectRef::new(
                HandleType::Process,
                thread.process as u32,
                process.generation,
            )?;
            let thread_ref =
                ObjectRef::new(HandleType::Thread, thread_slot as u32, thread.generation)?;
            CurrentExecutionProjection::from_scheduler_publication(
                process_ref,
                thread_ref,
                process.address_space_satp,
            )
        }
    }

    fn current_formal_execution(
        &self,
    ) -> Result<crate::lifecycle::FormalFirstVuExecution, KernelStatus> {
        let current = self.current_execution().ok_or(KernelStatus::WrongState)?;
        unsafe {
            let thread = &*self.thread_ptr(current.thread().slot as usize);
            if thread.state != ThreadState::Running {
                return Err(KernelStatus::WrongState);
            }
            let frame = core::ptr::addr_of!(thread.frame) as usize;
            let stack = core::ptr::addr_of!((*self.state).kernel_stacks)
                .cast::<KernelStack>()
                .add(current.thread().slot as usize) as usize;
            let stack_top = stack
                .checked_add(KERNEL_STACK_BYTES)
                .ok_or(KernelStatus::OperationDenied)?;
            if (*self.state).current_context != frame
                || (*self.state).current_kernel_stack_top != stack_top
            {
                return Err(KernelStatus::StalePermit);
            }
            Ok(crate::lifecycle::FormalFirstVuExecution::new(
                current.process(),
                current.thread(),
                current.address_space_satp(),
                frame,
                stack_top,
            ))
        }
    }

    fn validate_formal_current_execution(
        &self,
        expected: &crate::lifecycle::FormalFirstVuExecution,
    ) -> Result<(), KernelStatus> {
        let current = self.current_execution().ok_or(KernelStatus::WrongState)?;
        unsafe {
            let thread = &*self.thread_ptr(current.thread().slot as usize);
            if thread.state != ThreadState::Running {
                return Err(KernelStatus::WrongState);
            }
            let frame = core::ptr::addr_of!(thread.frame) as usize;
            let stack = core::ptr::addr_of!((*self.state).kernel_stacks)
                .cast::<KernelStack>()
                .add(current.thread().slot as usize) as usize;
            let stack_top = stack
                .checked_add(KERNEL_STACK_BYTES)
                .ok_or(KernelStatus::OperationDenied)?;
            if current.process() != expected.process()
                || current.thread() != expected.thread()
                || current.address_space_satp() != expected.address_space_satp()
                || (*self.state).current_context != expected.frame()
                || (*self.state).current_context != frame
                || (*self.state).current_address_space_satp != expected.address_space_satp()
                || (*self.state).current_kernel_stack_top != expected.kernel_stack_top()
                || (*self.state).current_kernel_stack_top != stack_top
            {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(())
    }

    fn current_hart_execution(&self) -> Option<CurrentHartExecutionProjection> {
        // The formal runtime gate keeps the scheduler tuple and immutable vHart identity in one
        // snapshot. SMP must retain that atomicity rather than split these reads across locks.
        let execution = self.current_execution()?;
        let virtual_hart = unsafe { (*self.state).virtual_hart };
        CurrentHartExecutionProjection::from_scheduler_publication(execution, virtual_hart)
    }

    fn preflight_formal_running(
        &self,
        process: ObjectRef,
        thread: ObjectRef,
        address_space_satp: usize,
    ) -> Result<crate::lifecycle::FormalRunningPublication, KernelStatus> {
        if !Self::valid_pair(process, thread)
            || self.current_execution().is_some()
            || self.current_hart_execution().is_some()
        {
            return Err(KernelStatus::AlreadyCompleted);
        }
        unsafe {
            let process_record = &*self.process_ptr(process.slot as usize);
            let thread_record = &*self.thread_ptr(thread.slot as usize);
            if process_record.state != ProcessState::Live
                || process_record.generation != process.generation
                || process_record.address_space_satp != address_space_satp
                || process_record.initial_thread != thread.slot as usize
                || thread_record.state != ThreadState::Ready
                || thread_record.wait.is_some()
                || thread_record.generation != thread.generation
                || thread_record.process != process.slot as usize
                || thread_record.execution_class != ExecutionClass::NativeRv64Integer
            {
                return Err(KernelStatus::StalePermit);
            }
            let frame = core::ptr::addr_of!(thread_record.frame) as usize;
            let stack = core::ptr::addr_of!((*self.state).kernel_stacks)
                .cast::<KernelStack>()
                .add(thread.slot as usize) as usize;
            let stack_top = stack
                .checked_add(KERNEL_STACK_BYTES)
                .ok_or(KernelStatus::ResourceExhausted)?;
            if frame == 0 || frame & 7 != 0 || stack_top & 15 != 0 {
                return Err(KernelStatus::OperationDenied);
            }
            Ok(crate::lifecycle::FormalRunningPublication::new(
                process,
                thread,
                address_space_satp,
                frame,
                stack_top,
            ))
        }
    }

    fn commit_formal_running(&mut self, publication: crate::lifecycle::FormalRunningPublication) {
        let (process, thread, address_space_satp, frame, stack_top) = publication.into_parts();
        unsafe {
            let process_record = &*self.process_ptr(process.slot as usize);
            let thread_record = &mut *self.thread_ptr(thread.slot as usize);
            assert_eq!(process_record.state, ProcessState::Live);
            assert_eq!(process_record.generation, process.generation);
            assert_eq!(process_record.address_space_satp, address_space_satp);
            assert_eq!(process_record.initial_thread, thread.slot as usize);
            assert_eq!(thread_record.state, ThreadState::Ready);
            assert_eq!(thread_record.wait, None);
            assert_eq!(thread_record.generation, thread.generation);
            assert_eq!(thread_record.process, process.slot as usize);
            assert_eq!(
                thread_record.execution_class,
                ExecutionClass::NativeRv64Integer
            );
            thread_record.state = ThreadState::Running;
            thread_record.wait = None;
            (*self.state).current_thread = thread.slot as usize;
            (*self.state).current_context = frame;
            (*self.state).current_address_space_satp = address_space_satp;
            (*self.state).current_kernel_stack_top = stack_top;
        }
    }

    fn release_launch_slots(&mut self, process: ObjectRef, thread: ObjectRef) {
        if !Self::valid_pair(process, thread) {
            return;
        }
        unsafe {
            for entry in (&mut *self.reservation_ptr()).iter_mut() {
                if entry.is_some_and(|entry| {
                    entry.process_slot == process.slot as usize
                        && entry.process_generation == process.generation
                        && entry.thread_slot == thread.slot as usize
                        && entry.thread_generation == thread.generation
                }) {
                    debug_assert_eq!(
                        (*self.process_ptr(process.slot as usize)).generation,
                        process.generation
                    );
                    debug_assert_eq!(
                        (*self.thread_ptr(thread.slot as usize)).generation,
                        thread.generation
                    );
                    *entry = None;
                    break;
                }
            }
        }
    }

    fn preflight_abort_reserved_launch_slots(
        &mut self,
        process: ObjectRef,
        thread: ObjectRef,
    ) -> Result<(), KernelStatus> {
        if !Self::valid_pair(process, thread) {
            return Err(KernelStatus::InvalidHandle);
        }
        unsafe {
            let reservation = (&*self.reservation_ptr()).iter().flatten().any(|entry| {
                entry.process_slot == process.slot as usize
                    && entry.process_generation == process.generation
                    && entry.thread_slot == thread.slot as usize
                    && entry.thread_generation == thread.generation
            });
            let process_slot = &*self.process_ptr(process.slot as usize);
            let thread_slot = &*self.thread_ptr(thread.slot as usize);
            if !reservation
                || process_slot.state != ProcessState::Reserved
                || process_slot.generation != process.generation
                || !process_slot.handles.is_quiescent()
                || thread_slot.state != ThreadState::Reserved
                || thread_slot.generation != thread.generation
                || thread_slot.process != process.slot as usize
            {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(())
    }

    fn abort_reserved_launch_slots(&mut self, process: ObjectRef, thread: ObjectRef) {
        unsafe {
            let reservations = &mut *self.reservation_ptr();
            let entry = reservations
                .iter_mut()
                .find(|entry| {
                    entry.is_some_and(|entry| {
                        entry.process_slot == process.slot as usize
                            && entry.process_generation == process.generation
                            && entry.thread_slot == thread.slot as usize
                            && entry.thread_generation == thread.generation
                    })
                })
                .expect("abort preflight fixed exact formal reservation");
            *entry = None;

            let process_slot = &mut *self.process_ptr(process.slot as usize);
            let process_generation = process_slot.generation;
            *process_slot = Process::vacant();
            process_slot.generation = process_generation;
            if process_generation >= shared::kernel_abi::RawHandle::GENERATION_MASK as u32 {
                process_slot.state = ProcessState::Retired;
            }

            let thread_slot = &mut *self.thread_ptr(thread.slot as usize);
            let thread_generation = thread_slot.generation;
            *thread_slot = Thread::vacant();
            thread_slot.generation = thread_generation;
            if thread_generation == u32::MAX {
                thread_slot.state = ThreadState::Retired;
            }
        }
    }

    fn preflight_freeze_process_threads_exact<const COUNT: usize>(
        &self,
        process: ObjectRef,
        threads: &[ThreadKey],
    ) -> Result<PreparedProcessThreadFreeze<COUNT>, KernelStatus> {
        if process.kind != HandleType::Process
            || process.generation == 0
            || process.slot as usize >= PRODUCTION_PROCESS_SLOTS
            || threads.is_empty()
        {
            return Err(KernelStatus::InvalidHandle);
        }
        unsafe {
            let process_record = &*self.process_ptr(process.slot as usize);
            if process_record.generation != process.generation
                || process_record.state != ProcessState::Live
            {
                return Err(KernelStatus::StalePermit);
            }
            let mut prepared = PreparedProcessThreadFreeze::empty(process, false);
            for key in threads.iter().copied() {
                if key.generation == 0 || key.slot as usize >= PRODUCTION_THREAD_SLOTS {
                    return Err(KernelStatus::InvalidHandle);
                }
                let thread = &*self.thread_ptr(key.slot as usize);
                if thread.generation != key.generation
                    || thread.process != process.slot as usize
                    || thread.execution_class != ExecutionClass::NativeRv64Integer
                {
                    return Err(KernelStatus::StalePermit);
                }
                let state = match thread.state {
                    ThreadState::Ready if thread.wait.is_none() => {
                        PublicationThreadFreezeState::Ready
                    }
                    ThreadState::Running if thread.wait.is_none() => {
                        PublicationThreadFreezeState::Running
                    }
                    ThreadState::Waiting if thread.wait.is_some() => {
                        PublicationThreadFreezeState::Waiting
                    }
                    ThreadState::FaultBlocked if thread.wait.is_none() => {
                        PublicationThreadFreezeState::FaultBlocked
                    }
                    _ => return Err(KernelStatus::WrongState),
                };
                prepared.push(key, state, thread.wait)?;
            }
            for slot in 0..PRODUCTION_THREAD_SLOTS {
                let thread = &*self.thread_ptr(slot);
                if thread.process != process.slot as usize {
                    continue;
                }
                if matches!(thread.state, ThreadState::Reserved | ThreadState::Frozen) {
                    return Err(KernelStatus::StalePermit);
                }
                if !matches!(
                    thread.state,
                    ThreadState::Ready
                        | ThreadState::Running
                        | ThreadState::Waiting
                        | ThreadState::FaultBlocked
                ) {
                    continue;
                }
                if thread.execution_class != ExecutionClass::NativeRv64Integer {
                    return Err(KernelStatus::StalePermit);
                }
                let key = ThreadKey::new(slot as u32, thread.generation)
                    .ok_or(KernelStatus::StalePermit)?;
                if !threads.contains(&key) {
                    return Err(KernelStatus::StalePermit);
                }
            }
            Ok(prepared)
        }
    }

    fn observe_frozen_process_threads_exact<const COUNT: usize>(
        &self,
        process: ObjectRef,
        threads: &[ThreadKey],
    ) -> Result<PreparedProcessThreadFreeze<COUNT>, KernelStatus> {
        if process.kind != HandleType::Process
            || process.generation == 0
            || process.slot as usize >= PRODUCTION_PROCESS_SLOTS
            || threads.is_empty()
        {
            return Err(KernelStatus::InvalidHandle);
        }
        unsafe {
            let process_record = &*self.process_ptr(process.slot as usize);
            if process_record.generation != process.generation
                || process_record.state != ProcessState::Live
            {
                return Err(KernelStatus::StalePermit);
            }
            let mut prepared = PreparedProcessThreadFreeze::empty(process, true);
            for key in threads.iter().copied() {
                if key.generation == 0 || key.slot as usize >= PRODUCTION_THREAD_SLOTS {
                    return Err(KernelStatus::InvalidHandle);
                }
                let thread = &*self.thread_ptr(key.slot as usize);
                if thread.generation != key.generation
                    || thread.process != process.slot as usize
                    || thread.execution_class != ExecutionClass::NativeRv64Integer
                    || thread.state != ThreadState::Frozen
                    || thread.wait.is_some()
                {
                    return Err(KernelStatus::StalePermit);
                }
                prepared.push(key, PublicationThreadFreezeState::Frozen, None)?;
            }
            for slot in 0..PRODUCTION_THREAD_SLOTS {
                let thread = &*self.thread_ptr(slot);
                if thread.process != process.slot as usize {
                    continue;
                }
                if matches!(
                    thread.state,
                    ThreadState::Reserved
                        | ThreadState::Ready
                        | ThreadState::Running
                        | ThreadState::Waiting
                        | ThreadState::FaultBlocked
                ) {
                    return Err(KernelStatus::StalePermit);
                }
                if thread.state == ThreadState::Frozen {
                    let key = ThreadKey::new(slot as u32, thread.generation)
                        .ok_or(KernelStatus::StalePermit)?;
                    if !threads.contains(&key) {
                        return Err(KernelStatus::StalePermit);
                    }
                }
            }
            Ok(prepared)
        }
    }

    fn revalidate_process_threads_exact<const COUNT: usize>(
        &self,
        prepared: &PreparedProcessThreadFreeze<COUNT>,
    ) -> Result<(), KernelStatus> {
        let process = prepared.process();
        if process.slot as usize >= PRODUCTION_PROCESS_SLOTS {
            return Err(KernelStatus::StalePermit);
        }
        unsafe {
            let process_record = &*self.process_ptr(process.slot as usize);
            if process_record.generation != process.generation
                || process_record.state != ProcessState::Live
            {
                return Err(KernelStatus::StalePermit);
            }
            for saved in prepared.entries() {
                let thread = &*self.thread_ptr(saved.thread().slot as usize);
                let state = match thread.state {
                    ThreadState::Ready => PublicationThreadFreezeState::Ready,
                    ThreadState::Running => PublicationThreadFreezeState::Running,
                    ThreadState::Waiting => PublicationThreadFreezeState::Waiting,
                    ThreadState::FaultBlocked if thread.wait.is_none() => {
                        PublicationThreadFreezeState::FaultBlocked
                    }
                    ThreadState::Frozen => PublicationThreadFreezeState::Frozen,
                    _ => return Err(KernelStatus::StalePermit),
                };
                if thread.generation != saved.thread().generation
                    || thread.process != process.slot as usize
                    || thread.execution_class != ExecutionClass::NativeRv64Integer
                    || state != saved.state()
                    || thread.wait != saved.wait()
                {
                    return Err(KernelStatus::StalePermit);
                }
            }
            for slot in 0..PRODUCTION_THREAD_SLOTS {
                let thread = &*self.thread_ptr(slot);
                if thread.process != process.slot as usize {
                    continue;
                }
                let active = matches!(
                    thread.state,
                    ThreadState::Ready
                        | ThreadState::Running
                        | ThreadState::Waiting
                        | ThreadState::FaultBlocked
                        | ThreadState::Frozen
                );
                if !active {
                    if thread.state == ThreadState::Reserved {
                        return Err(KernelStatus::StalePermit);
                    }
                    continue;
                }
                if thread.execution_class != ExecutionClass::NativeRv64Integer {
                    return Err(KernelStatus::StalePermit);
                }
                let key = ThreadKey::new(slot as u32, thread.generation)
                    .ok_or(KernelStatus::StalePermit)?;
                if !prepared.contains_thread(key)
                    || (prepared.is_replay() && thread.state != ThreadState::Frozen)
                {
                    return Err(KernelStatus::StalePermit);
                }
            }
        }
        Ok(())
    }

    fn commit_freeze_process_threads_exact<const COUNT: usize>(
        &mut self,
        prepared: PreparedProcessThreadFreeze<COUNT>,
    ) {
        assert!(!prepared.is_replay());
        let process_slot = prepared.process().slot as usize;
        unsafe {
            for saved in prepared.entries() {
                let thread = &mut *self.thread_ptr(saved.thread().slot as usize);
                assert_eq!(thread.generation, saved.thread().generation);
                assert_eq!(thread.process, process_slot);
                assert_eq!(thread.execution_class, ExecutionClass::NativeRv64Integer);
                assert_eq!(thread.wait, saved.wait());
                assert_eq!(
                    thread.state,
                    match saved.state() {
                        PublicationThreadFreezeState::Ready => ThreadState::Ready,
                        PublicationThreadFreezeState::Running => ThreadState::Running,
                        PublicationThreadFreezeState::Waiting => ThreadState::Waiting,
                        PublicationThreadFreezeState::FaultBlocked => ThreadState::FaultBlocked,
                        PublicationThreadFreezeState::Frozen => ThreadState::Frozen,
                    }
                );
            }
            for saved in prepared.entries() {
                let thread = &mut *self.thread_ptr(saved.thread().slot as usize);
                thread.state = ThreadState::Frozen;
                thread.wait = None;
            }
        }
    }

    fn commit_freeze_process_threads_exact_in_place<const COUNT: usize>(
        &mut self,
        prepared: &mut PreparedProcessThreadFreeze<COUNT>,
    ) {
        assert!(!prepared.is_replay());
        let count = prepared.dense_count();
        assert!((0..count).all(|index| prepared.entry(index).is_some()));
        let process_slot = prepared.process().slot as usize;
        unsafe {
            for index in 0..count {
                let saved = prepared.entry(index).expect("prepared publication entry");
                let thread = &*self.thread_ptr(saved.thread().slot as usize);
                assert_eq!(thread.generation, saved.thread().generation);
                assert_eq!(thread.process, process_slot);
                assert_eq!(thread.execution_class, ExecutionClass::NativeRv64Integer);
                assert_eq!(thread.wait, saved.wait());
                assert_eq!(
                    thread.state,
                    match saved.state() {
                        PublicationThreadFreezeState::Ready => ThreadState::Ready,
                        PublicationThreadFreezeState::Running => ThreadState::Running,
                        PublicationThreadFreezeState::Waiting => ThreadState::Waiting,
                        PublicationThreadFreezeState::FaultBlocked => ThreadState::FaultBlocked,
                        PublicationThreadFreezeState::Frozen => ThreadState::Frozen,
                    }
                );
            }
            for index in 0..count {
                let saved = prepared.entry(index).expect("prepared publication entry");
                let thread = &mut *self.thread_ptr(saved.thread().slot as usize);
                thread.state = ThreadState::Frozen;
                thread.wait = None;
            }
        }
        for index in 0..count {
            let _ = prepared.take_entry(index);
        }
    }

    fn finalize_process_slots(&mut self, process: ObjectRef) {
        let process_slot = process.slot as usize;
        debug_assert!(process.kind == HandleType::Process);
        debug_assert!(process_slot < PRODUCTION_PROCESS_SLOTS);
        unsafe {
            let process_record = &mut *self.process_ptr(process_slot);
            assert_eq!(process_record.generation, process.generation);
            assert!(process_record.handles.is_quiescent());
            let start_failed = process_record.state == ProcessState::Reserved;
            let threads = core::ptr::addr_of_mut!((*self.state).threads).cast::<Thread>();
            let current = (*self.state).current_thread;
            assert!(
                current >= PRODUCTION_THREAD_SLOTS
                    || (*threads.add(current)).process != process_slot,
                "D90 finalize requires the scheduler to leave the Process first"
            );
            for slot in 0..PRODUCTION_THREAD_SLOTS {
                let thread = &mut *threads.add(slot);
                if thread.process != process_slot {
                    continue;
                }
                debug_assert!(matches!(
                    (start_failed, thread.state),
                    (false, ThreadState::Frozen) | (true, ThreadState::Reserved)
                ));
                let generation = thread.generation;
                *thread = Thread::vacant();
                thread.generation = generation;
                if generation == u32::MAX {
                    thread.state = ThreadState::Retired;
                }
            }

            let generation = process_record.generation;
            *process_record = Process::vacant();
            process_record.generation = generation;
            if generation >= shared::kernel_abi::RawHandle::GENERATION_MASK as u32 {
                process_record.state = ProcessState::Retired;
            }
        }
    }
}

type FormalRuntime = ProductionRuntimeAuthority<FormalProcessPublication>;

/// 一个 formal boot artifact 的完整不移动 storage：publication tables 与机制 owner 各一份。
struct FormalRuntimeStorage {
    publication: FormalPublicationState,
    runtime: FormalRuntime,
    // Gate-1-only storage for the existing linear transaction. The type's static lifetimes
    // describe capacity/alignment only; the composite creates and destroys shorter borrows.
    boot_transaction:
        MaybeUninit<crate::boot_generation_ledger::BootGenerationMaterialization<'static, 'static>>,
    terminal_scratch: FormalTerminalScratch,
    #[cfg(any(test, target_arch = "riscv64"))]
    mm_start_scratch: FormalMmStartScratch,
    #[cfg(any(test, target_arch = "riscv64"))]
    boot_start_scratch: FormalBootStartScratch,
    #[cfg(any(test, target_arch = "riscv64"))]
    mm_reply_scratch: FormalProviderReplyScratch,
    #[cfg(any(test, target_arch = "riscv64"))]
    mm_receive_scratch: FormalProviderReceiveScratch,
    kernel_idle_stack: KernelStack,
}

impl FormalRuntimeStorage {
    /// # Safety
    /// `target` 必须是唯一、对齐、未初始化且永久不移动的 kernel-private storage。
    unsafe fn init_in_place(target: *mut Self, virtual_hart: u8, kernel_idle_satp: usize) {
        unsafe {
            let publication = core::ptr::addr_of_mut!((*target).publication);
            FormalPublicationState::init_in_place(publication, virtual_hart, kernel_idle_satp);

            let runtime = core::ptr::addr_of_mut!((*target).runtime);
            let waits = FormalRuntime::waits_ptr(runtime);
            let token = FormalProcessPublication::new(publication, waits);
            FormalRuntime::init_in_place(runtime, token);
            core::ptr::addr_of_mut!((*target).boot_transaction).write(MaybeUninit::uninit());

            FormalTerminalScratch::init_in_place(core::ptr::addr_of_mut!(
                (*target).terminal_scratch
            ));

            #[cfg(any(test, target_arch = "riscv64"))]
            FormalMmStartScratch::init_in_place(core::ptr::addr_of_mut!(
                (*target).mm_start_scratch
            ));

            #[cfg(any(test, target_arch = "riscv64"))]
            FormalBootStartScratch::init_in_place(core::ptr::addr_of_mut!(
                (*target).boot_start_scratch
            ));

            #[cfg(any(test, target_arch = "riscv64"))]
            FormalProviderReplyScratch::init_in_place(core::ptr::addr_of_mut!(
                (*target).mm_reply_scratch
            ));

            #[cfg(any(test, target_arch = "riscv64"))]
            FormalProviderReceiveScratch::init_in_place(core::ptr::addr_of_mut!(
                (*target).mm_receive_scratch
            ));

            core::ptr::addr_of_mut!((*target).kernel_idle_stack)
                .cast::<u8>()
                .write_bytes(0, KERNEL_STACK_BYTES);
        }
    }
}

struct FormalRuntimeStorageCell(UnsafeCell<MaybeUninit<FormalRuntimeStorage>>);

// SAFETY: formal v1 只有一个 decision hart；初始化完成前没有 trap/scheduler projection。
// SMP 必须把同一 cell 提升为显式 runtime lock，不能复制 publication 或 owner。
unsafe impl Sync for FormalRuntimeStorageCell {}

#[no_mangle]
static FORMAL_RUNTIME_STORAGE: FormalRuntimeStorageCell =
    FormalRuntimeStorageCell(UnsafeCell::new(MaybeUninit::uninit()));

/// Offsets consumed by the formal-only trap assembly. They are derived from the one publication
/// storage rather than duplicating mutable current globals.
pub const FORMAL_CURRENT_THREAD_OFFSET: usize =
    core::mem::offset_of!(FormalRuntimeStorage, publication)
        + core::mem::offset_of!(FormalPublicationState, current_thread);
pub const FORMAL_CURRENT_CONTEXT_OFFSET: usize =
    core::mem::offset_of!(FormalRuntimeStorage, publication)
        + core::mem::offset_of!(FormalPublicationState, current_context);
pub const FORMAL_CURRENT_STACK_TOP_OFFSET: usize =
    core::mem::offset_of!(FormalRuntimeStorage, publication)
        + core::mem::offset_of!(FormalPublicationState, current_kernel_stack_top);
/// Exact top of the kernel-owned M1 single-vHart idle stack. Assembly consumes the derived
/// storage offset so the successful D90 tail cannot remain on the Frozen PM Thread's stack.
pub const FORMAL_KERNEL_IDLE_STACK_TOP_OFFSET: usize =
    core::mem::offset_of!(FormalRuntimeStorage, kernel_idle_stack) + KERNEL_STACK_BYTES;
pub const FORMAL_TERMINAL_SCRATCH_OFFSET: usize =
    core::mem::offset_of!(FormalRuntimeStorage, terminal_scratch);
pub const FORMAL_TERMINAL_SCRATCH_STATE_OFFSET: usize =
    FORMAL_TERMINAL_SCRATCH_OFFSET + core::mem::offset_of!(FormalTerminalScratch, state);
pub const FORMAL_TERMINAL_SCRATCH_BYTES: usize = core::mem::size_of::<FormalTerminalScratch>();
pub const FORMAL_TERMINAL_SCRATCH_ALIGN: usize = core::mem::align_of::<FormalTerminalScratch>();
pub const FORMAL_TERMINAL_SCRATCH_ARMED_STATE: u8 = TERMINAL_SCRATCH_ARMED;
#[cfg(any(test, target_arch = "riscv64"))]
pub const FORMAL_MM_START_SCRATCH_OFFSET: usize =
    core::mem::offset_of!(FormalRuntimeStorage, mm_start_scratch);
#[cfg(any(test, target_arch = "riscv64"))]
pub const FORMAL_MM_START_SCRATCH_STATE_OFFSET: usize =
    FORMAL_MM_START_SCRATCH_OFFSET + core::mem::offset_of!(FormalMmStartScratch, state);
#[cfg(any(test, target_arch = "riscv64"))]
pub const FORMAL_MM_START_SCRATCH_BYTES: usize = core::mem::size_of::<FormalMmStartScratch>();
#[cfg(any(test, target_arch = "riscv64"))]
pub const FORMAL_MM_START_SCRATCH_ALIGN: usize = core::mem::align_of::<FormalMmStartScratch>();
#[cfg(any(test, target_arch = "riscv64"))]
pub const FORMAL_MM_REPLY_SCRATCH_OFFSET: usize =
    core::mem::offset_of!(FormalRuntimeStorage, mm_reply_scratch);
#[cfg(any(test, target_arch = "riscv64"))]
pub const FORMAL_MM_REPLY_SCRATCH_STATE_OFFSET: usize =
    FORMAL_MM_REPLY_SCRATCH_OFFSET + core::mem::offset_of!(FormalProviderReplyScratch, state);
#[cfg(any(test, target_arch = "riscv64"))]
pub const FORMAL_MM_REPLY_SCRATCH_BYTES: usize = core::mem::size_of::<FormalProviderReplyScratch>();
#[cfg(any(test, target_arch = "riscv64"))]
pub const FORMAL_MM_REPLY_SCRATCH_ALIGN: usize =
    core::mem::align_of::<FormalProviderReplyScratch>();
#[cfg(any(test, target_arch = "riscv64"))]
pub const FORMAL_MM_RECEIVE_SCRATCH_OFFSET: usize =
    core::mem::offset_of!(FormalRuntimeStorage, mm_receive_scratch);
#[cfg(any(test, target_arch = "riscv64"))]
pub const FORMAL_MM_RECEIVE_SCRATCH_STATE_OFFSET: usize =
    FORMAL_MM_RECEIVE_SCRATCH_OFFSET + core::mem::offset_of!(FormalProviderReceiveScratch, state);
#[cfg(any(test, target_arch = "riscv64"))]
pub const FORMAL_MM_RECEIVE_SCRATCH_BYTES: usize =
    core::mem::size_of::<FormalProviderReceiveScratch>();
#[cfg(any(test, target_arch = "riscv64"))]
pub const FORMAL_MM_RECEIVE_SCRATCH_ALIGN: usize =
    core::mem::align_of::<FormalProviderReceiveScratch>();

const _: () = {
    assert!(FORMAL_TERMINAL_SCRATCH_ALIGN == 16);
    assert!(FORMAL_TERMINAL_SCRATCH_BYTES % FORMAL_TERMINAL_SCRATCH_ALIGN == 0);
    assert!(FORMAL_TERMINAL_SCRATCH_BYTES <= FORMAL_IPC_LIVE_TOKEN_LIMIT_BYTES);
    #[cfg(any(test, target_arch = "riscv64"))]
    {
        assert!(FORMAL_MM_START_SCRATCH_STATE_OFFSET == FORMAL_MM_START_SCRATCH_OFFSET);
        assert!(FORMAL_MM_START_SCRATCH_ALIGN == 16);
        assert!(FORMAL_MM_START_SCRATCH_BYTES % FORMAL_MM_START_SCRATCH_ALIGN == 0);
    }
    #[cfg(any(test, target_arch = "riscv64"))]
    {
        assert!(FORMAL_MM_REPLY_SCRATCH_STATE_OFFSET == FORMAL_MM_REPLY_SCRATCH_OFFSET);
        assert!(FORMAL_MM_REPLY_SCRATCH_ALIGN == 16);
        assert!(FORMAL_MM_REPLY_SCRATCH_BYTES % FORMAL_MM_REPLY_SCRATCH_ALIGN == 0);
        assert!(!core::mem::needs_drop::<FormalProviderReplyScratch>());
    }
    #[cfg(any(test, target_arch = "riscv64"))]
    {
        assert!(FORMAL_MM_RECEIVE_SCRATCH_STATE_OFFSET == FORMAL_MM_RECEIVE_SCRATCH_OFFSET);
        assert!(FORMAL_MM_RECEIVE_SCRATCH_ALIGN == 16);
        assert!(FORMAL_MM_RECEIVE_SCRATCH_BYTES % FORMAL_MM_RECEIVE_SCRATCH_ALIGN == 0);
        assert!(!core::mem::needs_drop::<FormalProviderReceiveScratch>());
    }
};

#[cfg(target_arch = "riscv64")]
#[inline(always)]
fn formal_kernel_idle_stack_top() -> usize {
    FORMAL_RUNTIME_STORAGE.0.get() as usize + FORMAL_KERNEL_IDLE_STACK_TOP_OFFSET
}

#[cfg(target_arch = "riscv64")]
#[inline(always)]
fn formal_terminal_scratch_ptr() -> *mut FormalTerminalScratch {
    FORMAL_RUNTIME_STORAGE
        .0
        .get()
        .cast::<FormalRuntimeStorage>()
        .wrapping_add(0)
        .cast::<u8>()
        .wrapping_add(FORMAL_TERMINAL_SCRATCH_OFFSET)
        .cast::<FormalTerminalScratch>()
}

/// The formal runtime and D90 scratch are fields of the same stationary storage. Host tests
/// pass their own storage instead of the production singleton.
#[cfg(all(feature = "c4-memory-import", any(test, target_arch = "riscv64")))]
unsafe fn formal_stop_scratch_for_runtime(runtime: *mut FormalRuntime) -> *mut FormalTerminalScratch {
    let storage = runtime.cast::<u8>()
        .sub(core::mem::offset_of!(FormalRuntimeStorage, runtime))
        .cast::<FormalRuntimeStorage>();
    core::ptr::addr_of_mut!((*storage).terminal_scratch)
}

#[cfg(target_arch = "riscv64")]
#[inline(always)]
fn formal_mm_start_scratch_ptr() -> *mut FormalMmStartScratch {
    FORMAL_RUNTIME_STORAGE
        .0
        .get()
        .cast::<FormalRuntimeStorage>()
        .wrapping_add(0)
        .cast::<u8>()
        .wrapping_add(FORMAL_MM_START_SCRATCH_OFFSET)
        .cast::<FormalMmStartScratch>()
}

#[cfg(target_arch = "riscv64")]
#[inline(always)]
fn formal_boot_start_scratch_ptr() -> *mut FormalBootStartScratch {
    FORMAL_RUNTIME_STORAGE
        .0
        .get()
        .cast::<u8>()
        .wrapping_add(core::mem::offset_of!(
            FormalRuntimeStorage,
            boot_start_scratch
        ))
        .cast::<FormalBootStartScratch>()
}

#[cfg(target_arch = "riscv64")]
#[inline(always)]
fn formal_provider_reply_scratch_ptr() -> *mut FormalProviderReplyScratch {
    FORMAL_RUNTIME_STORAGE
        .0
        .get()
        .cast::<FormalRuntimeStorage>()
        .wrapping_add(0)
        .cast::<u8>()
        .wrapping_add(FORMAL_MM_REPLY_SCRATCH_OFFSET)
        .cast::<FormalProviderReplyScratch>()
}

#[cfg(target_arch = "riscv64")]
#[inline(always)]
fn formal_provider_receive_scratch_ptr() -> *mut FormalProviderReceiveScratch {
    FORMAL_RUNTIME_STORAGE
        .0
        .get()
        .cast::<FormalRuntimeStorage>()
        .wrapping_add(0)
        .cast::<u8>()
        .wrapping_add(FORMAL_MM_RECEIVE_SCRATCH_OFFSET)
        .cast::<FormalProviderReceiveScratch>()
}

#[cfg(target_arch = "riscv64")]
#[inline(always)]
fn assert_formal_terminal_scratch_empty() {
    let scratch = formal_terminal_scratch_ptr();
    if unsafe { &*core::ptr::addr_of!((*scratch).state) }.load(Ordering::Acquire)
        != TERMINAL_SCRATCH_EMPTY
    {
        formal_runtime_stop();
    }
}
const _: () = {
    assert!(core::mem::align_of::<KernelStack>() == 16);
    assert!(FORMAL_KERNEL_IDLE_STACK_TOP_OFFSET % 16 == 0);
};

const INIT_EMPTY: u8 = 0;
const INIT_WRITING: u8 = 1;
const INIT_READY: u8 = 2;
static FORMAL_RUNTIME_INIT: AtomicU8 = AtomicU8::new(INIT_EMPTY);

fn single_vhart_domain(decision_vhart: u64) -> Result<(u8, u64), KernelStatus> {
    if decision_vhart == 0 {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let hart = u8::try_from(decision_vhart).map_err(|_| KernelStatus::InvalidDescriptor)?;
    let domain = 1u64
        .checked_shl(u32::from(hart))
        .ok_or(KernelStatus::InvalidDescriptor)?;
    Ok((hart, domain))
}

/// Initialize the one formal runtime storage while retaining the mutation gate. `INIT_READY` is
/// deliberately not published here: Gate 1 is ready only after raw materialization, Frozen and
/// PM StartCommit have all passed their execution-closed assertions.
fn initialize_runtime_storage(
    decision_vhart: u64,
    kernel_idle_satp: usize,
    supervisor_branch: crate::formal_bootstrap::BootstrapSupervisorBranchSeal,
) -> Result<*mut FormalRuntimeStorage, KernelStatus> {
    let (virtual_hart, schedulable_harts) = single_vhart_domain(decision_vhart)?;
    if kernel_idle_satp == 0 {
        return Err(KernelStatus::InvalidDescriptor);
    }
    FORMAL_RUNTIME_INIT
        .compare_exchange(
            INIT_EMPTY,
            INIT_WRITING,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .map_err(|_| KernelStatus::WrongState)?;
    let storage = unsafe {
        let storage = FORMAL_RUNTIME_STORAGE
            .0
            .get()
            .cast::<FormalRuntimeStorage>();
        FormalRuntimeStorage::init_in_place(storage, virtual_hart, kernel_idle_satp);
        (*FormalRuntime::lifecycle_ptr(core::ptr::addr_of_mut!((*storage).runtime)))
            .adopt_schedulable_harts(schedulable_harts)?;
        (*FormalRuntime::lifecycle_ptr(core::ptr::addr_of_mut!((*storage).runtime)))
            .adopt_bootstrap_supervisor_branch(supervisor_branch)?;
        storage
    };
    Ok(storage)
}

/// Materialize the exact C3 generation, freeze its source inventory, StartCommit PM, then publish
/// the first formal VU execution and enter it through the formal restore/trap path.
///
/// The fixed source aperture is opened only inside the production aggregate for the lifetime of
/// its live materialization transaction. The entry caller therefore cannot retain a source slice
/// after Freeze and cannot choose a source address or length.
#[cfg(target_arch = "riscv64")]
pub fn boot_to_formal_first_vu<P>(
    bootstrap: RelocatedBootstrapReceipt,
    presented_snapshot: &[u8; shared::boot_private_handoff::BOOT_PRIVATE_HANDOFF_PAGE_BYTES],
    policy: &P,
) -> !
where
    P: BootRootPolicy,
{
    let decision_vhart = bootstrap.decision_vhart();
    let bootstrap_vsatp = bootstrap.vsatp();
    let supervisor_branch = bootstrap.into_supervisor_branch_seal();
    let storage = initialize_runtime_storage(
        u64::from(decision_vhart),
        bootstrap_vsatp as usize,
        supervisor_branch,
    )
    .unwrap_or_else(|_| formal_runtime_stop());
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage).runtime) };
    // SAFETY: the initialization gate uniquely owns both disjoint fields. The composite must
    // destroy the transaction before returning or publishing runtime entry; no static borrow
    // is created and no source pointer survives the resident/rollback closure.
    let start = unsafe {
        FormalRuntime::boot_to_pm_active(
            runtime,
            presented_snapshot,
            policy,
            core::ptr::addr_of_mut!((*storage).boot_transaction).cast(),
        )
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    let lifecycle = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
    let publication = unsafe { &*core::ptr::addr_of!((*storage).publication) };
    if publication.virtual_hart != decision_vhart
        || publication.current_thread != INVALID_SLOT
        || publication.current_context != 0
        || publication.current_address_space_satp != 0
        || publication.current_kernel_stack_top != 0
        || !lifecycle.execution_closed()
        || lifecycle.start_fact(start.process) != Ok(start)
        || read_satp() != bootstrap_vsatp
        || read_sstatus() != KERNEL_BOOTSTRAP_ENTRY_VSSTATUS
        || read_stvec() != 0
        || read_sscratch() != 0
        || read_sie() != 0
    {
        formal_runtime_stop();
    }
    let text_start = (&raw const __formal_text_start) as *const u8 as u64;
    let text_bytes = (&raw const __formal_text_bytes) as *const u8 as u64;
    let trap_entry = formal_trap_entry as *const () as usize as u64;
    let restore_entry = formal_restore_leaf as *const () as usize as u64;
    let terminal_entry = formal_dispatch_entry as *const () as usize as u64;
    let storage_start = FORMAL_RUNTIME_STORAGE.0.get() as usize as u64;
    let storage_bytes = core::mem::size_of::<FormalRuntimeStorage>() as u64;
    let execution = unsafe {
        FormalRuntime::enter_formal_first_vu(
            runtime,
            start,
            decision_vhart,
            trap_entry,
            restore_entry,
            terminal_entry,
            text_start,
            text_bytes,
            storage_start,
            storage_bytes,
            &FORMAL_RUNTIME_INIT as *const _ as usize as u64,
            core::mem::size_of::<AtomicU8>() as u64,
            KERNEL_STACK_BYTES as u64,
            || FORMAL_RUNTIME_INIT.store(INIT_READY, Ordering::Release),
            |satp| {
                write_stvec(trap_entry);
                write_satp(satp as u64);
                core::arch::asm!("sfence.vma", options(nostack));
            },
        )
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    if execution.process() != start.process
        || execution.thread() != start.thread
        || execution.address_space_satp() == 0
        || execution.frame() == 0
    {
        formal_runtime_stop();
    }
    unsafe { formal_restore_leaf() }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn formal_runtime_stop() -> ! {
    // Invariant fail-stops are silent by default; the observer flips them into verdict
    // failures. Print the caller return address so the failing stop site is identifiable
    // from the serial log without a debugger. Raw SBI legacy console ecall, same mechanism
    // as the boot-hart console module (this lib has no shared console path).
    let caller: usize;
    unsafe { core::arch::asm!("mv {}, ra", out(reg) caller) };
    let mut put = |byte: u8| unsafe {
        core::arch::asm!(
            "li a7, 1", "mv a0, {0}", "ecall",
            in(reg) byte as usize,
            out("a0") _, out("a7") _,
        );
    };
    for byte in b"[krnl] formal-stop ra=0x" {
        put(*byte);
    }
    for shift in (0..usize::BITS).rev().step_by(4) {
        let nibble = ((caller >> shift) & 0xf) as u8;
        put(if nibble < 10 { b'0' + nibble } else { b'a' + nibble - 10 });
    }
    put(b'\n');
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(target_arch = "riscv64")]
fn read_satp() -> u64 {
    let value;
    unsafe {
        core::arch::asm!("csrr {value}, satp", value = out(reg) value, options(nomem, nostack));
    }
    value
}

#[cfg(target_arch = "riscv64")]
fn read_stvec() -> u64 {
    let value;
    unsafe {
        core::arch::asm!("csrr {value}, stvec", value = out(reg) value, options(nomem, nostack));
    }
    value
}

#[cfg(target_arch = "riscv64")]
fn read_sscratch() -> u64 {
    let value;
    unsafe {
        core::arch::asm!("csrr {value}, sscratch", value = out(reg) value, options(nomem, nostack));
    }
    value
}

#[cfg(target_arch = "riscv64")]
fn read_sie() -> u64 {
    let value;
    unsafe {
        core::arch::asm!("csrr {value}, sie", value = out(reg) value, options(nomem, nostack));
    }
    value
}

#[cfg(target_arch = "riscv64")]
#[inline(always)]
unsafe fn write_sie(value: u64) {
    unsafe { core::arch::asm!("csrw sie, {value}", value = in(reg) value, options(nostack)) };
}

const FORMAL_VS_STIE: u64 = 1u64 << 5;
const FORMAL_VS_SSIE: u64 = if cfg!(feature = "formal-m1") { 1u64 << 1 } else { 0 };
const FORMAL_VS_SEIE: u64 = 1u64 << 9;

pub(crate) const fn formal_active_sie_mask_from_blocked(interrupts_blocked: bool) -> u64 {
    if interrupts_blocked {
        0
    } else {
        FORMAL_VS_SEIE
    }
}

pub(crate) const fn formal_resumable_idle_sie_mask_from_blocked(interrupts_blocked: bool) -> u64 {
    FORMAL_VS_STIE | FORMAL_VS_SSIE | formal_active_sie_mask_from_blocked(interrupts_blocked)
}

#[cfg(target_arch = "riscv64")]
unsafe fn formal_active_sie_mask(runtime: *mut FormalRuntime) -> u64 {
    formal_active_sie_mask_from_blocked(unsafe {
        FormalRuntime::formal_device_interrupts_blocked(runtime)
    })
}

#[cfg(target_arch = "riscv64")]
unsafe fn formal_resumable_idle_sie_mask(runtime: *mut FormalRuntime) -> u64 {
    formal_resumable_idle_sie_mask_from_blocked(unsafe {
        FormalRuntime::formal_device_interrupts_blocked(runtime)
    })
}

/// Assembly restore consumes the original Device and private transport facts. The returned
/// mask is a machine projection only; it is not cached in scheduler or Device state.
#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn formal_active_sie_mask_rust() -> usize {
    if FORMAL_RUNTIME_INIT.load(Ordering::Acquire) != INIT_READY {
        formal_runtime_stop();
    }
    let storage = FORMAL_RUNTIME_STORAGE
        .0
        .get()
        .cast::<FormalRuntimeStorage>();
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage).runtime) };
    unsafe { formal_active_sie_mask(runtime) as usize }
}

#[cfg(target_arch = "riscv64")]
#[inline(always)]
unsafe fn write_stvec(value: u64) {
    unsafe { core::arch::asm!("csrw stvec, {value}", value = in(reg) value, options(nostack)) };
}

#[cfg(target_arch = "riscv64")]
#[inline(always)]
unsafe fn write_satp(value: u64) {
    unsafe { core::arch::asm!("csrw satp, {value}", value = in(reg) value, options(nostack)) };
}

fn formal_trap_failure(status: KernelStatus) -> TrapResultWords {
    TrapResultWords {
        words: [status as u64, 0, 0, 0],
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
fn formal_checked_sbi_time(expiry: u64) {
    // SBI TIME (EID 0x54494d45/FID 0) has no extension arguments beyond a0.  Keep a1
    // canonical zero and require a successful zero-valued SBI return; any platform deviation is
    // an invariant failure, never a recoverable wait result.
    let error: u64;
    let value: u64;
    unsafe {
        core::arch::asm!(
            "ecall",
            inlateout("a0") expiry => error,
            inlateout("a1") 0u64 => value,
            in("a6") 0u64,
            in("a7") 0x5449_4d45u64,
            options(nostack)
        );
    }
    if error != 0 || value != 0 {
        formal_runtime_stop();
    }
}

#[cfg(target_arch = "riscv64")]
unsafe fn formal_resume_wait(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    observed_generation: crate::lifecycle::BootGenerationId,
    wakes: WakeBatch<PRODUCTION_THREAD_SLOTS>,
) -> ! {
    let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
    // Expiry has already terminalized the exact WaitCore entries.  Before any scheduler
    // publication mutation, validate the complete batch, choose the canonical lowest-slot
    // Ready target (including newly woken entries), and prove its lifecycle/ledger/AS identity.
    unsafe {
        let wake_prepared = (&*publication)
            .preflight_formal_wake_batch(&*waits, &wakes)
            .unwrap_or_else(|_| formal_runtime_stop());
        let target = match (&*publication).preflight_formal_next_ready_target_after_wake(
            &wake_prepared,
            |target| unsafe {
                FormalRuntime::formal_scheduler_target_available(
                    runtime,
                    target.process,
                    target.thread,
                    None,
                    Some(observed_generation),
                )
            },
        ) {
            Ok(target) => target,
            Err(KernelStatus::WouldBlock) => {
                // Commit every exact wake even when all candidates are unavailable.
                // The original idle D90 composite owns their subsequent freeze.
                (&mut *publication).commit_formal_wake_batch(waits, wake_prepared);
                formal_resumable_idle_entry()
            }
            Err(_) => formal_runtime_stop(),
        };
        let prepared = (&*publication)
            .preflight_formal_resumable_resume_target(target, &wake_prepared)
            .unwrap_or_else(|_| formal_runtime_stop());
        let address_space =
            FormalRuntime::preflight_formal_resumable_wait_resume_after_idle_generation(
                runtime,
                observed_generation,
                prepared.target.process,
                prepared.target.thread,
                prepared.target.address_space_satp,
                prepared.target.virtual_hart,
            )
            .unwrap_or_else(|_| formal_runtime_stop());
        (&mut *publication).commit_formal_wake_batch(waits, wake_prepared);
        FormalRuntime::commit_formal_address_space_switch(runtime, address_space, |target_satp| {
            let target_satp = target_satp.unwrap_or_else(|| formal_runtime_stop());
            write_satp(target_satp as u64);
            core::arch::asm!("sfence.vma", options(nostack));
        });
        let execution = (&mut *publication).commit_formal_resumable_target_running(prepared);
        if read_satp() != execution.address_space_satp() as u64
            || read_stvec() != formal_trap_entry as *const () as usize as u64
            || read_sie() != 0
            || read_sstatus() & 0x2 != 0
        {
            formal_runtime_stop();
        }
        core::arch::asm!("csrw sscratch, zero", options(nostack));
        formal_restore_leaf()
    }
}

#[cfg(target_arch = "riscv64")]
unsafe fn preflight_formal_external_interrupt(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
) -> (
    crate::device::PreparedDeviceInterruptPublication<PRODUCTION_THREAD_SLOTS>,
    PreparedFormalFutureWakeBatch,
) {
    let prepared = unsafe { FormalRuntime::preflight_formal_device_interrupt_publication(runtime) }
        .unwrap_or_else(|_| formal_runtime_stop())
        .unwrap_or_else(|| formal_runtime_stop());
    let future = unsafe { &*publication }
        .preflight_formal_future_wake_batch(prepared.wait_preview())
        .unwrap_or_else(|_| formal_runtime_stop());
    if future.wakes().as_slice() != prepared.wait_preview().wakes().as_slice() {
        formal_runtime_stop();
    }
    (prepared, future)
}

/// Commit Device pending, WaitCore readiness, scheduler wakes, then the private owner journal.
/// Every fallible scheduler/VM decision must be complete before entering this tail.
#[cfg(target_arch = "riscv64")]
unsafe fn commit_formal_external_interrupt(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    prepared: crate::device::PreparedDeviceInterruptPublication<PRODUCTION_THREAD_SLOTS>,
    future: PreparedFormalFutureWakeBatch,
) -> crate::device::DeviceInterruptDelivery<PRODUCTION_THREAD_SLOTS> {
    let claim = prepared.claim();
    let predicted_wakes = *future.wakes();
    let delivery =
        unsafe { FormalRuntime::commit_formal_device_interrupt_readiness(runtime, prepared) };
    assert_eq!(delivery.wakes.as_slice(), predicted_wakes.as_slice());
    let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
    unsafe { &mut *publication }.commit_formal_future_wake_batch(waits, future);
    unsafe { FormalRuntime::commit_formal_device_interrupt_delivery(runtime, claim) };
    delivery
}

#[cfg(target_arch = "riscv64")]
unsafe fn formal_handle_active_external_interrupt(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    current_route: FormalCurrentRoute,
) -> ! {
    let (prepared, future) = unsafe { preflight_formal_external_interrupt(runtime, publication) };
    // Readiness preemption is decided entirely before `commit_formal_external_interrupt` runs
    // the wake commit.  Terminal-only routes stay inside their exact D90 restore and never
    // preempt; an empty batch keeps the exact previous restore-to-current-root behavior.
    let preemption = match current_route {
        #[cfg(feature = "c4-memory-import")]
        FormalCurrentRoute::Dynamic => unsafe {
            preflight_formal_readiness_preemption(runtime, publication, &execution, &future)
        },
        FormalCurrentRoute::MmArmed
        | FormalCurrentRoute::MmActive
        | FormalCurrentRoute::Pm
        | FormalCurrentRoute::Ordinary => unsafe {
            preflight_formal_readiness_preemption(runtime, publication, &execution, &future)
        },
        _ => None,
    };
    let _delivery =
        unsafe { commit_formal_external_interrupt(runtime, publication, prepared, future) };
    let after = match current_route {
        #[cfg(feature = "c4-memory-import")]
        FormalCurrentRoute::DynamicTerminalOnly => {
            let (after, terminal_only) = unsafe {
                FormalRuntime::validate_formal_current_ordinary_system_trap(runtime)
            }.unwrap_or_else(|_| formal_runtime_stop());
            if !terminal_only { formal_runtime_stop(); }
            after
        }
        FormalCurrentRoute::OrdinaryTerminalOnly => {
            unsafe {
                ProductionRuntimeAuthority::validate_formal_current_terminal_root_trap(runtime)
            }
            .unwrap_or_else(|_| formal_runtime_stop())
            .0
        }
        FormalCurrentRoute::PmTerminalOnly => {
            unsafe { ProductionRuntimeAuthority::validate_formal_unhealthy_pm_trap(runtime) }
                .unwrap_or_else(|_| formal_runtime_stop())
        }
        FormalCurrentRoute::MmTerminalOnly => {
            unsafe { ProductionRuntimeAuthority::validate_formal_unhealthy_mm_trap(runtime) }
                .unwrap_or_else(|_| formal_runtime_stop())
        }
        _ => unsafe { FormalRuntime::validate_formal_current_execution(runtime, &execution) }
            .unwrap_or_else(|_| formal_runtime_stop()),
    };
    if after.process() != execution.process()
        || after.thread() != execution.thread()
        || after.address_space_satp() != execution.address_space_satp()
        || after.frame() != execution.frame()
        || after.kernel_stack_top() != execution.kernel_stack_top()
        || unsafe { &*publication }
            .exact_current_handles(&after)
            .is_err()
        || !formal_trap_hardware_matches(&after, trapped_frame)
    {
        formal_runtime_stop();
    }
    if let Some((publication_token, active_token)) = preemption {
        unsafe {
            commit_formal_readiness_preemption(
                runtime,
                publication,
                publication_token,
                active_token,
            )
        }
    }
    unsafe { formal_restore_leaf() }
}

#[cfg(target_arch = "riscv64")]
unsafe fn formal_handle_idle_external_interrupt(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    observed_generation: crate::lifecycle::BootGenerationId,
) -> ! {
    let (prepared, future) = unsafe { preflight_formal_external_interrupt(runtime, publication) };
    let target = unsafe { &*publication }.preflight_formal_next_ready_target_after_future_wake(
        &future,
        |target| unsafe {
            FormalRuntime::formal_scheduler_target_available(
                runtime,
                target.process,
                target.thread,
                None,
                Some(observed_generation),
            )
        },
    );
    match target {
        Ok(target) => {
            let resume = unsafe { &*publication }
                .preflight_formal_resumable_resume_target_after_future_wake(target, &future)
                .unwrap_or_else(|_| formal_runtime_stop());
            let address_space = unsafe {
                FormalRuntime::preflight_formal_resumable_wait_resume_after_idle_generation(
                    runtime,
                    observed_generation,
                    resume.target.process,
                    resume.target.thread,
                    resume.target.address_space_satp,
                    resume.target.virtual_hart,
                )
            }
            .unwrap_or_else(|_| formal_runtime_stop());
            let _delivery =
                unsafe { commit_formal_external_interrupt(runtime, publication, prepared, future) };
            unsafe {
                FormalRuntime::commit_formal_address_space_switch(
                    runtime,
                    address_space,
                    |target_satp| {
                        let target_satp = target_satp.unwrap_or_else(|| formal_runtime_stop());
                        write_satp(target_satp as u64);
                        core::arch::asm!("sfence.vma", options(nostack));
                    },
                );
            }
            let execution =
                unsafe { &mut *publication }.commit_formal_resumable_target_running(resume);
            if read_satp() != execution.address_space_satp() as u64
                || read_stvec() != formal_trap_entry as *const () as usize as u64
                || read_sie() != 0
                || read_sstatus() & 0x2 != 0
            {
                formal_runtime_stop();
            }
            unsafe { core::arch::asm!("csrw sscratch, zero", options(nostack)) };
            unsafe { formal_restore_leaf() }
        }
        Err(KernelStatus::WouldBlock) => {
            let deadline = unsafe { &*FormalRuntime::waits_ptr(runtime) }
                .next_deadline()
                .unwrap_or_else(|_| formal_runtime_stop());
            if future.wakes().as_slice().is_empty() {
                preflight_formal_idle_external_reentry(true, deadline.is_some())
                    .unwrap_or_else(|_| formal_runtime_stop());
            }
            let _delivery =
                unsafe { commit_formal_external_interrupt(runtime, publication, prepared, future) };
            unsafe { formal_resumable_idle_entry() }
        }
        Err(_) => formal_runtime_stop(),
    }
}

/// A pending level may return to WFI only when the future-wake preview is empty and a finite
/// timer can make progress while SEIE remains masked. This is a read-only preflight gate.
fn preflight_formal_idle_external_reentry(
    future_wakes_empty: bool,
    has_finite_deadline: bool,
) -> Result<(), KernelStatus> {
    if !future_wakes_empty || !has_finite_deadline {
        return Err(KernelStatus::WrongState);
    }
    Ok(())
}

/// Rust half of an interrupt taken from resumable idle. The assembly gate has admitted only the
/// channel/timer/external causes; Rust validates the exact dynamic SIE projection before clearing it and
/// before either authority can mutate.
#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn formal_resumable_idle_trap_rust() -> ! {
    assert_formal_terminal_scratch_empty();
    let storage = FORMAL_RUNTIME_STORAGE
        .0
        .get()
        .cast::<FormalRuntimeStorage>();
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage).runtime) };
    let publication = unsafe { core::ptr::addr_of_mut!((*storage).publication) };
    let idle_stack_top = formal_kernel_idle_stack_top();
    let publication_ref = unsafe { &*publication };
    let trapped_status = read_sstatus();
    let cause = read_scause();
    let interrupt_bit = 1u64 << 63;
    let expected_sie = unsafe { formal_resumable_idle_sie_mask(runtime) };
    if !publication_ref.resumable_idle_publication() {
        formal_runtime_stop();
    }
    if trapped_status & 0x122 != 0x120
        || read_sie() != expected_sie
        || (cause != (interrupt_bit | 5) && cause != (interrupt_bit | 9)
            && !(FORMAL_VS_SSIE != 0 && cause == (interrupt_bit | 1)))
    {
        formal_runtime_stop();
    }
    unsafe { write_sie(0) };
    if read_sscratch() != idle_stack_top as u64
        || read_stval() != 0
        || read_satp() != publication_ref.kernel_idle_satp() as u64
    {
        formal_runtime_stop();
    }
    let observed_generation =
        unsafe { FormalRuntime::preflight_formal_resumable_idle_generation(runtime) }
            .unwrap_or_else(|_| formal_runtime_stop());
    if cause == (interrupt_bit | 1) {
        // The hint carries no authority. The original protected channel is polled again on
        // the reset idle stack; exact WaitCore deadlines stay armed independently.
        unsafe { core::arch::asm!("csrci sip, 2", options(nostack)) };
        unsafe { formal_resumable_idle_entry() }
    }
    if cause == (interrupt_bit | 9) {
        unsafe { formal_handle_idle_external_interrupt(runtime, publication, observed_generation) }
    }
    let now = unsafe { FormalRuntime::formal_boot_now(runtime) }
        .unwrap_or_else(|_| formal_runtime_stop());
    formal_checked_sbi_time(u64::MAX);
    let wakes = unsafe { &mut *FormalRuntime::waits_ptr(runtime) }.expire_due(now);
    if wakes.as_slice().is_empty() {
        // A spurious/early timer interrupt has no scheduler effect.  Re-enter the normal arm
        // path so it reprograms the exact next deadline and returns to WFI.
        unsafe { formal_resumable_idle_entry() }
    }
    unsafe { formal_resume_wait(runtime, publication, observed_generation, wakes) }
}

/// Arm the next exact WaitCore deadline while already on the derived idle stack.  Both an
/// already-expired deadline and a terminal wake use the same resume tail, so WFI is never entered
/// after a wake has been observed.
#[cfg(target_arch = "riscv64")]
#[no_mangle]
pub extern "C" fn formal_resumable_idle_arm_rust() -> usize {
    assert_formal_terminal_scratch_empty();
    let storage = FORMAL_RUNTIME_STORAGE
        .0
        .get()
        .cast::<FormalRuntimeStorage>();
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage).runtime) };
    let publication = unsafe { core::ptr::addr_of_mut!((*storage).publication) };
    let publication_ref = unsafe { &*publication };
    let idle_stack_top = formal_kernel_idle_stack_top();
    let idle_stack_bottom = idle_stack_top
        .checked_sub(KERNEL_STACK_BYTES)
        .unwrap_or_else(|| formal_runtime_stop());
    let current_sp = read_sp();
    if !publication_ref.resumable_idle_publication() {
        formal_runtime_stop();
    }
    if current_sp < idle_stack_bottom
        || current_sp >= idle_stack_top
        || current_sp & 15 != 0
        || read_sscratch() != 0
        || read_satp() != publication_ref.kernel_idle_satp() as u64
        || read_sie() != 0
        || read_sstatus() & 0x2 != 0
    {
        formal_runtime_stop();
    }
    if unsafe { FormalRuntime::generation_terminal_idle_required(runtime) }
        .unwrap_or_else(|_| formal_runtime_stop())
    {
        // The original terminal stack-reset loop owns progress; no timer or user resume is
        // needed to obtain the PM barrier of an already failed generation.
        unsafe { formal_kernel_idle_entry() }
    }
    let observed_generation =
        unsafe { FormalRuntime::preflight_formal_resumable_idle_generation(runtime) }
            .unwrap_or_else(|_| formal_runtime_stop());
    #[cfg(feature = "formal-m1")]
    {
        let pair = unsafe {
            FormalRuntime::refresh_formal_local_workspace_binding(runtime, observed_generation)
        }
        .unwrap_or_else(|_| formal_runtime_stop());
        if let Some(wakes) = unsafe {
            FormalRuntime::progress_formal_local_workspace_request(runtime, observed_generation, pair)
        }
        .unwrap_or_else(|_| formal_runtime_stop())
        {
            if !wakes.as_slice().is_empty() {
                unsafe { formal_resume_wait(runtime, publication, observed_generation, wakes) }
            }
        }
        unsafe { FormalRuntime::progress_formal_local_workspace_terminal(runtime, observed_generation) }
            .unwrap_or_else(|_| formal_runtime_stop());
        if let Some(wakes) = unsafe {
            FormalRuntime::progress_formal_local_workspace_source_terminal(runtime, observed_generation)
        }.unwrap_or_else(|_| formal_runtime_stop()) {
            if !wakes.as_slice().is_empty() {
                unsafe { formal_resume_wait(runtime, publication, observed_generation, wakes) }
            }
        }
    }
    #[cfg(feature = "formal-m1")]
    unsafe { formal_interrupt_peer_source_mm_wait(runtime, publication, observed_generation) }
        .unwrap_or_else(|_| formal_runtime_stop());
    if unsafe { progress_generation_root_d90(runtime, publication) }
        .unwrap_or_else(|_| formal_runtime_stop())
    {
        // Reset the original idle stack before the next bounded dependent-root D90.
        unsafe { formal_resumable_idle_entry() }
    }
    let now = unsafe { FormalRuntime::formal_boot_now(runtime) }
        .unwrap_or_else(|_| formal_runtime_stop());
    let resources_pending =
        match unsafe { progress_generation_resources(runtime, publication, now) } {
            Ok(true) => unsafe { formal_resumable_idle_entry() },
            Ok(false) => false,
            Err(KernelStatus::WouldBlock) => true,
            Err(_) => formal_runtime_stop(),
        };
    unsafe { (&mut *publication).project_completed_waits(&mut *FormalRuntime::waits_ptr(runtime)) }
        .unwrap_or_else(|_| formal_runtime_stop());
    match unsafe { &*publication }.preflight_formal_next_ready_target(|target| unsafe {
        FormalRuntime::formal_scheduler_target_available(
            runtime,
            target.process,
            target.thread,
            None,
            Some(observed_generation),
        )
    }) {
        Ok(_) => unsafe {
            formal_resume_wait(runtime, publication, observed_generation, WakeBatch::new())
        },
        Err(KernelStatus::WouldBlock) => {}
        Err(_) => formal_runtime_stop(),
    }
    let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
    let wakes = waits.expire_due(now);
    if !wakes.as_slice().is_empty() {
        formal_checked_sbi_time(u64::MAX);
        unsafe { formal_resume_wait(runtime, publication, observed_generation, wakes) }
    }
    if resources_pending {
        // Ready survivors and expired waits had their original scheduling opportunity. Retry
        // the retained operation on a reset idle stack before arming WFI: Stop can block SEIE
        // even when WaitCore has no finite deadline to provide another kernel entry.
        unsafe { formal_resumable_idle_entry() }
    }
    let deadline = waits
        .next_deadline()
        .unwrap_or_else(|_| formal_runtime_stop());
    let Some(deadline) = deadline else {
        let mask = unsafe { formal_resumable_idle_sie_mask(runtime) };
        if mask == FORMAL_VS_STIE {
            formal_runtime_stop();
        }
        formal_checked_sbi_time(u64::MAX);
        return mask as usize;
    };
    formal_checked_sbi_time(deadline.ticks);
    let after = unsafe { FormalRuntime::formal_boot_now(runtime) }
        .unwrap_or_else(|_| formal_runtime_stop());
    let wakes = waits.expire_due(after);
    if !wakes.as_slice().is_empty() {
        formal_checked_sbi_time(u64::MAX);
        unsafe { formal_resume_wait(runtime, publication, observed_generation, wakes) }
    }
    unsafe { formal_resumable_idle_sie_mask(runtime) as usize }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreparedFormalTrapContinuation {
    trapped_sepc: usize,
    continuation: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormalTrapCause {
    UserEcall,
    SupervisorExternal,
    SynchronousFatal { code: u64 },
    InvariantBreach,
}

#[cfg(target_arch = "riscv64")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormalCurrentRoute {
    MmArmed,
    MmActive,
    MmTerminalOnly,
    Pm,
    PmTerminalOnly,
    Ordinary,
    OrdinaryTerminalOnly,
    #[cfg(feature = "c4-memory-import")]
    Dynamic,
    #[cfg(feature = "c4-memory-import")]
    DynamicTerminalOnly,
}

/// Select ordinary object operations before their actual capability and publication gates.
/// Startup is already committed, and an Unhealthy child may only terminate itself.
#[cfg(feature = "c4-memory-import")]
fn formal_dynamic_request_failure(
    terminal_only: bool,
    decoded: Result<shared::kernel_abi::DecodedKernelRequest, KernelStatus>,
) -> Option<KernelStatus> {
    use shared::kernel_abi::{DecodedKernelRequest as Request, CurrentExecutionRequest as Execution};
    match decoded {
        Ok(Request::CurrentExecution(Execution::ThreadExit { .. }
            | Execution::ProcessExitDeclare { .. })) => None,
        Ok(Request::CurrentExecution(Execution::Yield)) if !terminal_only => None,
        _ if terminal_only => Some(KernelStatus::ProcessExiting),
        Err(status) => Some(status),
        Ok(Request::CurrentExecution(Execution::BootRootReady { .. }
            | Execution::BootRootReadyFailed { .. }
            | Execution::BootInstallFaultReplyKey { .. })) => Some(KernelStatus::OperationDenied),
        Ok(Request::CapInvoke(request)) if request.target.decode().is_some_and(|parts| parts.kind == HandleType::Endpoint)
            && (request.control.mode() == shared::kernel_abi::InvokeMode::Start
                || (request.control.mode() == shared::kernel_abi::InvokeMode::Receive
                    && request.control.operation() == shared::kernel_abi::ENDPOINT_OPERATION_RECEIVE)
                || (request.control.mode() == shared::kernel_abi::InvokeMode::Blocking
                    && matches!(request.control.operation(), shared::kernel_abi::META_OPERATION_DUPLICATE
                        | shared::kernel_abi::META_OPERATION_RESTRICT | shared::kernel_abi::META_OPERATION_CLOSE
                        | shared::kernel_abi::ENDPOINT_OPERATION_MINT_SERVICE_REFERENCE))) => None,
        Ok(Request::CapInvoke(request)) if request.target.decode()
            .is_some_and(|parts| parts.kind == HandleType::Device)
            && matches!(request.control.operation(),
                shared::kernel_abi::DEVICE_OPERATION_MAP_MMIO
                    | shared::kernel_abi::DEVICE_OPERATION_ACKNOWLEDGE_INTERRUPT) => None,
        Ok(Request::CapInvoke(request)) if request.control.operation() == shared::kernel_abi::CLOCK_OPERATION_NOW
            && request.target.decode().is_some_and(|parts| parts.kind == HandleType::Clock) => None,
        Ok(Request::CapInvoke(request)) if matches!(
            (request.target.decode().map(|parts| parts.kind), request.control.operation()),
            (Some(HandleType::ServiceReference), shared::kernel_abi::SERVICE_REFERENCE_OPERATION_RESOLVE
                | shared::kernel_abi::SERVICE_REFERENCE_OPERATION_REVOKE | shared::kernel_abi::SERVICE_REFERENCE_OPERATION_HANDOFF_USER_ADMISSION
                | shared::kernel_abi::SERVICE_REFERENCE_OPERATION_RESOLVE_ENVIRONMENT_VIEW
                | shared::kernel_abi::META_OPERATION_CLOSE | shared::kernel_abi::META_OPERATION_RESTRICT
                | shared::kernel_abi::META_OPERATION_DUPLICATE)
            | (Some(HandleType::Process), shared::kernel_abi::PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER
                | shared::kernel_abi::PROCESS_OPERATION_CREATE_BYTE_CHANNEL
                | shared::kernel_abi::PROCESS_OPERATION_OBSERVE_NORMAL_WORKSPACE
                | shared::kernel_abi::PROCESS_OPERATION_OBSERVE_INTERACTIVE_GATE
                | shared::kernel_abi::PROCESS_OPERATION_IMPORT_USER_ADMISSION)
            | (Some(HandleType::ByteSource | HandleType::ByteSink),
                shared::byte_stream::BYTE_SOURCE_OPERATION_READ | shared::kernel_abi::META_OPERATION_CLOSE)
            | (Some(HandleType::Namespace), shared::namespace::READ | shared::namespace::REPORT_HANDOFF
                | shared::namespace::LAUNCH_NODE | shared::namespace::STOP_NODE
                | shared::namespace::REPORT_NODE_READY
                | shared::namespace::OBSERVE_NODE
                | shared::namespace::USER_LOOKUP | shared::namespace::USER_LAUNCH | shared::namespace::USER_OBSERVE | shared::namespace::USER_STOP
                | shared::namespace::DESCRIBE_GRANT
                | shared::kernel_abi::META_OPERATION_CLOSE)
            | (Some(HandleType::Buffer), shared::kernel_abi::BUFFER_OPERATION_READ_CONTROL
                | shared::kernel_abi::BUFFER_OPERATION_DESCRIBE_LOCAL_WINDOW
                | shared::kernel_abi::META_OPERATION_CLOSE)
            | (Some(HandleType::Invocation), shared::kernel_abi::INVOCATION_OPERATION_TAKE_RESULT
                | shared::kernel_abi::INVOCATION_OPERATION_CANCEL
                | shared::kernel_abi::META_OPERATION_CLOSE)
            | (Some(HandleType::Reply), shared::kernel_abi::REPLY_OPERATION_COMMIT
                | shared::kernel_abi::REPLY_OPERATION_DESCRIBE_CALLER_SOURCE
                | shared::kernel_abi::REPLY_OPERATION_DESCRIBE_USER_SCOPE)
        ) => None,
        Ok(Request::WaitControl(request)) if matches!(request.arguments,
            shared::kernel_abi::WaitArguments::One { target, interests, .. }
                if request.control.operation() == shared::kernel_abi::WaitOperation::WaitOne
                    && request.control.spec_count() == 0
                    && target.decode().is_some_and(|parts| matches!(parts.kind,
                        HandleType::Endpoint | HandleType::Invocation | HandleType::ByteSource | HandleType::ByteSink
                            | HandleType::Device))
                    && interests != 0
        ) => None,
        Ok(Request::WaitControl(request)) if matches!(request.arguments,
            shared::kernel_abi::WaitArguments::Many { spec_count, spec_buffer }
                if spec_count != 0 && spec_buffer != shared::kernel_abi::RawHandle::INVALID
                    && request.control.operation() == shared::kernel_abi::WaitOperation::WaitMany
        ) => None,
        _ => Some(KernelStatus::UnsupportedOperation),
    }
}

fn classify_formal_trap_cause(frame: &NativeTrapFrame) -> FormalTrapCause {
    let interrupt_bit = 1usize << (usize::BITS - 1);
    if frame.scause & interrupt_bit != 0 {
        return if frame.scause == (interrupt_bit | 9) && frame.stval == 0 {
            FormalTrapCause::SupervisorExternal
        } else {
            FormalTrapCause::InvariantBreach
        };
    }
    match frame.scause as u64 {
        8 if frame.stval == 0 => FormalTrapCause::UserEcall,
        8 => FormalTrapCause::InvariantBreach,
        code => FormalTrapCause::SynchronousFatal { code },
    }
}

/// Validate the ordinary Native ABI continuation before any authority operation can mutate state.
fn preflight_formal_trap_continuation(
    frame: &NativeTrapFrame,
) -> Result<PreparedFormalTrapContinuation, KernelStatus> {
    let sepc = frame.sepc as u64;
    if sepc == 0 || sepc & 1 != 0 || !crate::vm::is_canonical_va(sepc) || (sepc >> 38) & 1 != 0 {
        return Err(KernelStatus::OperationDenied);
    }
    let continuation = sepc.checked_add(4).ok_or(KernelStatus::OperationDenied)?;
    if !crate::vm::is_canonical_va(continuation) || (continuation >> 38) & 1 != 0 {
        return Err(KernelStatus::OperationDenied);
    }
    Ok(PreparedFormalTrapContinuation {
        trapped_sepc: frame.sepc,
        continuation: continuation as usize,
    })
}

/// Commit one preflighted Native ABI return into the exact current Thread frame. Only a0..a3 and
/// the prepared continuation are changed; every other saved register remains byte-for-byte exact.
fn commit_formal_trap_reply(
    frame: &mut NativeTrapFrame,
    prepared: PreparedFormalTrapContinuation,
    result: TrapResultWords,
) {
    assert_eq!(frame.sepc, prepared.trapped_sepc);
    frame.regs[10] = result.words[0] as usize;
    frame.regs[11] = result.words[1] as usize;
    frame.regs[12] = result.words[2] as usize;
    frame.regs[13] = result.words[3] as usize;
    frame.sepc = prepared.continuation;
}

/// A blocked syscall has no result yet.  Its saved frame advances exactly once so a later wake
/// can install a0..a3 without replaying the ecall.
fn commit_formal_trap_block(frame: &mut NativeTrapFrame, prepared: PreparedFormalTrapContinuation) {
    assert_eq!(frame.sepc, prepared.trapped_sepc);
    frame.sepc = prepared.continuation;
}

#[cfg(target_arch = "riscv64")]
unsafe fn abort_prepared_wait<T>(prepared: *mut T) {
    unsafe { core::ptr::drop_in_place(prepared) };
}

#[cfg(target_arch = "riscv64")]
fn formal_trap_hardware_matches(
    execution: &crate::lifecycle::FormalFirstVuExecution,
    frame: &NativeTrapFrame,
) -> bool {
    if FORMAL_RUNTIME_INIT.load(Ordering::Acquire) != INIT_READY
        || read_satp() != execution.address_space_satp() as u64
        || read_stvec() != formal_trap_entry as *const () as usize as u64
        || read_sscratch() != 0
        || read_sie() != 0
        || read_stval() != frame.stval as u64
        || read_scause() != frame.scause as u64
        || read_sstatus() != KERNEL_BOOTSTRAP_ENTRY_VSSTATUS
        || read_sepc() != frame.sepc as u64
    {
        return false;
    }
    // A faulting user PC may be zero. Hardware/frame equality establishes provenance;
    // only a returning syscall needs the separate ABI continuation address checks.
    let Some(stack_bottom) = execution.kernel_stack_top().checked_sub(KERNEL_STACK_BYTES) else {
        return false;
    };
    let sp = read_sp();
    sp >= stack_bottom && sp < execution.kernel_stack_top() && sp & 15 == 0
}

#[cfg(target_arch = "riscv64")]
fn return_formal_reply(
    runtime: *mut FormalRuntime,
    execution: &crate::lifecycle::FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    result: TrapResultWords,
) -> ! {
    let after = unsafe { FormalRuntime::validate_formal_current_execution(runtime, execution) }
        .unwrap_or_else(|_| formal_runtime_stop());
    if after.process() != execution.process()
        || after.thread() != execution.thread()
        || after.address_space_satp() != execution.address_space_satp()
        || after.frame() != execution.frame()
        || after.kernel_stack_top() != execution.kernel_stack_top()
        || !formal_trap_hardware_matches(&after, trapped_frame)
    {
        formal_runtime_stop();
    }
    let frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
    commit_formal_trap_reply(frame, continuation, result);
    unsafe { formal_restore_leaf() }
}

/// `return_formal_reply` with the shared readiness-preemption tail: after the exact-current
/// validation and the source reply write, a batch-selected target takes over through
/// `commit_formal_readiness_preemption`; `None` restores the current root unchanged.
#[cfg(target_arch = "riscv64")]
unsafe fn return_formal_reply_with_readiness_preemption(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &crate::lifecycle::FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    result: TrapResultWords,
    preemption: Option<(
        PreparedFormalYield,
        crate::production_runtime::PreparedFormalActiveYield,
    )>,
) -> ! {
    let after = unsafe { FormalRuntime::validate_formal_current_execution(runtime, execution) }
        .unwrap_or_else(|_| formal_runtime_stop());
    if after.process() != execution.process()
        || after.thread() != execution.thread()
        || after.address_space_satp() != execution.address_space_satp()
        || after.frame() != execution.frame()
        || after.kernel_stack_top() != execution.kernel_stack_top()
        || !formal_trap_hardware_matches(&after, trapped_frame)
    {
        formal_runtime_stop();
    }
    let frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
    commit_formal_trap_reply(frame, continuation, result);
    if let Some((publication_token, active_token)) = preemption {
        unsafe {
            commit_formal_readiness_preemption(
                runtime,
                publication,
                publication_token,
                active_token,
            )
        }
    }
    unsafe { formal_restore_leaf() }
}
/// while the generation is Unhealthy. They retain the exact current-root and hardware proof.
#[cfg(target_arch = "riscv64")]
fn return_formal_ordinary_terminal_reply(
    runtime: *mut FormalRuntime,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    result: TrapResultWords,
) -> ! {
    #[cfg(feature = "c4-memory-import")]
    if let Ok((current, _terminal_only)) = unsafe { FormalRuntime::validate_formal_current_ordinary_system_trap(runtime) } {
        return_formal_revalidated_terminal_reply(execution, current, trapped_frame, continuation, result)
    }
    unsafe {
        FormalRuntime::validate_formal_current_terminal_root_trap_against(runtime, execution)
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    if !formal_trap_hardware_matches(execution, trapped_frame) {
        formal_runtime_stop();
    }
    let frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
    commit_formal_trap_reply(frame, continuation, result);
    unsafe { formal_restore_leaf() }
}

#[cfg(target_arch = "riscv64")]
fn write_formal_invocation_take_result_precommit(
    permit: &CurrentUserRangePermit<'_>,
    encoded: &[u8],
) -> Result<(), KernelStatus> {
    if encoded.len() < core::mem::size_of::<u32>() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    crate::uaccess::copy_to_current_user_part(permit, 0, &[0; 4])?;
    crate::uaccess::copy_to_current_user_part(permit, 4, &encoded[4..])
}

#[cfg(target_arch = "riscv64")]
fn write_formal_received_invocation_precommit(
    permit: &CurrentUserRangePermit<'_>,
    encoded: &[u8],
) -> Result<(), KernelStatus> {
    if encoded.len() < core::mem::size_of::<u32>() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    crate::uaccess::copy_to_current_user_part(permit, 0, &[0; 4])?;
    crate::uaccess::copy_to_current_user_part(permit, 4, &encoded[4..])
}

/// Return a terminal reply after the caller revalidated its role-specific current authority.
/// PM preserves its original StartCommit failure/exit path; Unhealthy MM receives rejection
/// without reopening capability work. Both retain the exact hardware and continuation proof.
#[cfg(all(target_arch = "riscv64", feature = "c4-memory-import"))]
fn return_formal_dynamic_terminal_reply(
    runtime: *mut FormalRuntime,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    result: TrapResultWords,
) -> ! {
    let (after, terminal_only) = unsafe {
        FormalRuntime::validate_formal_current_ordinary_system_trap(runtime)
    }.unwrap_or_else(|_| formal_runtime_stop());
    if !terminal_only { formal_runtime_stop(); }
    return_formal_revalidated_terminal_reply(execution, after, trapped_frame, continuation, result)
}

#[cfg(target_arch = "riscv64")]
fn return_formal_revalidated_terminal_reply(
    execution: &crate::lifecycle::FormalFirstVuExecution,
    after: crate::lifecycle::FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    result: TrapResultWords,
) -> ! {
    if after.process() != execution.process()
        || after.thread() != execution.thread()
        || after.address_space_satp() != execution.address_space_satp()
        || after.frame() != execution.frame()
        || after.kernel_stack_top() != execution.kernel_stack_top()
        || !formal_trap_hardware_matches(&after, trapped_frame)
    {
        formal_runtime_stop();
    }
    let frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
    commit_formal_trap_reply(frame, continuation, result);
    unsafe { formal_restore_leaf() }
}

/// PM's common source-stack gate. The complete D90 and future scheduler wake batch are
/// preflighted before transferring the source-owned plan to the idle-stack continuation.
#[cfg(target_arch = "riscv64")]
#[no_mangle]
#[inline(never)]
unsafe fn finish_formal_pm_terminal_preflight(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    cause: crate::lifecycle::TerminationCause,
    actor: crate::lifecycle::TerminationActor,
    status: u64,
    ready_failure_digest: Option<[u8; 32]>,
) -> ! {
    let mut storage = MaybeUninit::<PreparedFormalPmTerminal>::uninit();
    let plan = storage.as_mut_ptr();
    if !pm_terminal_plan_within_source_stack(plan as usize, execution.kernel_stack_top()) {
        formal_runtime_stop();
    }
    unsafe {
        FormalRuntime::prepare_formal_pm_termination_into(
            runtime,
            execution,
            cause,
            actor,
            status,
            ready_failure_digest,
            core::ptr::addr_of_mut!((*plan).d90).cast(),
        )
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    let d90 = unsafe { (*plan).d90.assume_init_ref() };
    let preview = d90.event_preview().unwrap_or_else(|| formal_runtime_stop());
    unsafe {
        (&*publication).preflight_formal_future_wake_batch_into(
            preview,
            core::ptr::addr_of_mut!((*plan).future_wakes).cast(),
        )
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    let prepared = unsafe { &*publication }
        .preflight_formal_terminal_deschedule(execution)
        .unwrap_or_else(|_| formal_runtime_stop());
    let frame = unsafe { &*(execution.frame() as *const NativeTrapFrame) };
    if !formal_trap_hardware_matches(execution, frame)
        || (cause == crate::lifecycle::TerminationCause::Fault
            && classify_formal_trap_cause(frame)
                != (FormalTrapCause::SynchronousFatal { code: status }))
    {
        formal_runtime_stop();
    }
    let address_space = unsafe {
        FormalRuntime::prepare_formal_pm_terminal_address_space_switch(runtime, execution)
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    unsafe {
        core::ptr::addr_of_mut!((*plan).publication).write(MaybeUninit::new(prepared));
        core::ptr::addr_of_mut!((*plan).address_space).write(MaybeUninit::new(address_space));
        core::ptr::addr_of_mut!((*plan).fault_terminal).write(None);
        formal_pm_terminal_entry(plan)
    }
}

/// Entered with interrupts masked on the idle stack. The source stack cannot be reused while
/// this synchronous, non-returning mutation gate still owns its prepared PM transaction.
#[cfg(target_arch = "riscv64")]
#[no_mangle]
#[inline(never)]
pub(crate) extern "C" fn formal_pm_terminal_continue_rust(
    plan: *mut PreparedFormalPmTerminal,
) -> ! {
    let storage = FORMAL_RUNTIME_STORAGE
        .0
        .get()
        .cast::<FormalRuntimeStorage>();
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage).runtime) };
    let publication = unsafe { core::ptr::addr_of_mut!((*storage).publication) };
    if !pm_terminal_plan_within_source_stack(plan as usize, unsafe {
        (*publication).current_kernel_stack_top
    }) {
        formal_runtime_stop();
    }
    let commit = unsafe {
        FormalRuntime::commit_prevalidated_formal_pm_termination_in_place(
            runtime,
            core::ptr::addr_of_mut!((*plan).d90).cast(),
        )
    };
    let fault_terminal = unsafe { core::ptr::addr_of_mut!((*plan).fault_terminal).read() };
    let pager_source = fault_terminal.is_some();
    if let Some(terminal) = fault_terminal {
        unsafe { &*publication }.assert_formal_fault_frozen(terminal.context());
        unsafe { &mut *FormalRuntime::fault_ptr(runtime) }
            .commit_fault_terminal_after_freeze(terminal);
    }
    let future = unsafe { (*plan).future_wakes.assume_init_mut() };
    assert_eq!(commit.wakes(), future.wakes());
    unsafe {
        (&mut *publication).commit_formal_future_wake_batch_in_place(
            &mut *FormalRuntime::waits_ptr(runtime),
            future,
        )
    };

    let prepared = unsafe {
        core::ptr::addr_of!((*plan).publication)
            .read()
            .assume_init()
    };
    let address_space = unsafe {
        core::ptr::addr_of!((*plan).address_space)
            .read()
            .assume_init()
    };
    for offset in 0..core::mem::size_of::<PreparedFormalPmTerminal>() {
        unsafe { plan.cast::<u8>().add(offset).write_volatile(0) };
    }
    if pager_source {
        let idle_satp = prepared.kernel_idle_satp;
        unsafe {
            FormalRuntime::commit_formal_address_space_switch(runtime, address_space, |_| {
                write_satp(idle_satp as u64);
                core::arch::asm!("sfence.vma", options(nostack));
            })
        };
        unsafe { &mut *publication }.commit_formal_pager_barrier_clear(prepared);
        unsafe { formal_kernel_idle_entry() }
    }
    unsafe { commit_formal_terminal_deschedule(runtime, publication, prepared, address_space) }
}

/// Establish the original PM barrier while all current execution/hardware is inactive.
/// The PM's exact publication/WaitCore freeze is checked before the first PM/child mutation.
#[cfg(any(test, target_arch = "riscv64"))]
#[inline(never)]
unsafe fn progress_generation_idle_pm_d90(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
) -> Result<bool, KernelStatus> {
    if !unsafe { &*publication }.resumable_idle_publication() {
        return Err(KernelStatus::WrongState);
    }
    let mut storage =
        MaybeUninit::<crate::production_runtime::ProductionPreparedBootPmD90>::uninit();
    let prepared = storage.as_mut_ptr();
    if !unsafe {
        FormalRuntime::prepare_inactive_generation_pm_termination_into(runtime, prepared)
    }? {
        return Ok(false);
    }
    let proof = unsafe { &*prepared };
    let pm = proof.pm_root().ok_or(KernelStatus::WrongState)?;
    let threads = proof.threads().ok_or(KernelStatus::WrongState)?;
    let wait_freeze = proof.wait_freeze().ok_or(KernelStatus::WrongState)?;
    let publisher =
        FormalProcessPublication::new(publication, unsafe { FormalRuntime::waits_ptr(runtime) });
    let frozen = publisher
        .preflight_freeze_process_threads_exact::<PRODUCTION_THREAD_SLOTS>(pm.process(), threads)?;
    for entry in frozen.entries() {
        if entry.wait() != wait_freeze.active_wait(entry.thread()) {
            return Err(KernelStatus::StalePermit);
        }
    }
    let mut future = unsafe { &*publication }.preflight_formal_future_wake_batch(
        proof.event_preview().ok_or(KernelStatus::WrongState)?,
    )?;
    publisher.revalidate_process_threads_exact(&frozen)?;
    let committed = unsafe {
        FormalRuntime::commit_prevalidated_formal_pm_termination_in_place(runtime, prepared)
    };
    assert_eq!(committed.wakes(), future.wakes());
    unsafe {
        (&mut *publication).commit_formal_future_wake_batch_in_place(
            &mut *FormalRuntime::waits_ptr(runtime),
            &mut future,
        )
    };
    assert!(unsafe { &*publication }.resumable_idle_publication());
    Ok(true)
}

/// One inactive ordinary-child freeze after actual PM death. The original enum is prepared
/// directly in operation-local storage; only its initialized preview is projected. This idle
/// path publishes exact wakes but never selects a user or needs a current terminal tuple.
#[cfg(all(feature = "c4-memory-import", any(test, target_arch = "riscv64")))]
#[inline(never)]
unsafe fn progress_generation_ordinary_system_d90(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
) -> Result<bool, KernelStatus> {
    if !unsafe { &*publication }.resumable_idle_publication() {
        return Err(KernelStatus::WrongState);
    }
    let mut storage = MaybeUninit::<crate::production_runtime::PreparedGenerationD90>::uninit();
    let prepared = storage.as_mut_ptr();
    if !unsafe { FormalRuntime::prepare_next_inactive_ordinary_system_d90_into(runtime, prepared) }? {
        return Ok(false);
    }
    let proof = unsafe { &*prepared };
    let mut future = MaybeUninit::<PreparedFormalFutureWakeBatch>::uninit();
    unsafe { (&*publication).preflight_formal_future_wake_batch_into(
        proof.event_preview(), future.as_mut_ptr()) }?;
    unsafe { FormalRuntime::revalidate_inactive_ordinary_system_d90(runtime, proof) }?;
    unsafe { FormalRuntime::commit_prevalidated_formal_d90_in_place(runtime, prepared) };
    unsafe { (&mut *publication).commit_formal_future_wake_batch_in_place(
        &mut *FormalRuntime::waits_ptr(runtime), future.assume_init_mut()) };
    assert!(unsafe { &*publication }.resumable_idle_publication());
    Ok(true)
}

/// One kernel-only D90 step. Preparing the scheduler projection before the root mutation
/// keeps Waiting/WaitCore publication consistent for the next root's own freeze. Ready frames
/// may receive their terminal wait result, but this path never selects or restores a user.
#[cfg(any(test, target_arch = "riscv64"))]
#[inline(never)]
unsafe fn progress_generation_root_d90(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
) -> Result<bool, KernelStatus> {
    if !unsafe { &*publication }.resumable_idle_publication() {
        return Err(KernelStatus::WrongState);
    }
    let Some(prepared) = (unsafe { FormalRuntime::prepare_next_generation_root_d90(runtime) })?
    else {
        return Ok(false);
    };
    let mut future =
        unsafe { &*publication }.preflight_formal_future_wake_batch(unsafe { prepared.event_preview() })?;
    let committed =
        unsafe { FormalRuntime::commit_prevalidated_generation_root_d90(runtime, prepared) };
    assert_eq!(committed.wakes(), future.wakes());
    unsafe {
        (&mut *publication).commit_formal_future_wake_batch_in_place(
            &mut *FormalRuntime::waits_ptr(runtime),
            &mut future,
        )
    };
    Ok(true)
}

/// Publish the selected provider's exact terminal wakes in the same active PM gate. This
/// stage keeps PM current and is shared by the actual Native ProgressReclaim dispatcher.
#[cfg(all(feature = "c4-memory-import", any(test, target_arch = "riscv64")))]
#[inline(never)]
unsafe fn progress_formal_ordinary_pm_provider_ipc(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &crate::lifecycle::FormalFirstVuExecution,
    raw: shared::kernel_abi::RawHandle,
    exit: crate::lifecycle::ExitOperationId,
    now: security::Deadline,
) -> Result<crate::lifecycle::D90IpcReclaimProgress<PRODUCTION_THREAD_SLOTS>, KernelStatus> {
    (&*publication).exact_current_handles(execution)?;
    let mut future = None;
    let progress = FormalRuntime::progress_formal_ordinary_pm_provider_ipc_reclaim(
        runtime, execution, raw, exit, now, |preview| {
            assert!(future.is_none());
            future = Some((&*publication).preflight_formal_future_wake_batch(preview)?);
            Ok(())
        },
    )?;
    if let Some(mut future) = future {
        assert_eq!(progress.wakes, *future.wakes());
        (&mut *publication).commit_formal_future_wake_batch_in_place(
            &mut *FormalRuntime::waits_ptr(runtime), &mut future,
        );
    } else {
        assert!(progress.wakes.as_slice().is_empty());
    }
    Ok(progress)
}

/// Actual Process Native dispatcher. Host tests replace only the timer read; all authority,
/// original owner, scheduler wake, VM, RP and typed backing consumers are shared.
#[cfg(all(feature = "c4-memory-import", any(test, target_arch = "riscv64")))]
#[inline(never)]
unsafe fn dispatch_formal_ordinary_pm_stop(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &crate::lifecycle::FormalFirstVuExecution,
    raw: shared::kernel_abi::RawHandle,
    expected_epoch: u64,
) -> Result<TrapResultWords, KernelStatus> {
    use crate::lifecycle::{OrdinaryReclaimTargetObservation as Observation,
        ProcessLifecycle, TerminationActor, TerminationCause, FORMAL_EXIT_OPERATION};
    let (phase, epoch, _) = FormalRuntime::observe_formal_ordinary_pm_reclaim_target(
        runtime, execution, raw)?;
    if epoch.raw() != expected_epoch { return Err(KernelStatus::StalePermit); }
    let reply = || TrapResultWords { words: [KernelStatus::Success as u64,
        FORMAL_EXIT_OPERATION.raw(), expected_epoch, 0] };
    if phase != ProcessLifecycle::Live {
        let life = &*FormalRuntime::lifecycle_ptr(runtime);
        let termination = match life.ordinary_reclaim_target_observation(execution.process(), raw)? {
            Observation::ExitPending(fact) | Observation::Reclaiming(fact) => fact,
            Observation::Completed(record) => &record.termination,
            _ => return Err(KernelStatus::WrongState),
        };
        return if termination.exit == FORMAL_EXIT_OPERATION
            && termination.lifecycle_epoch.raw() == expected_epoch
            && termination.cause == TerminationCause::Killed
            && termination.actor == TerminationActor::AuthorizedController
            && termination.status == KernelStatus::ProcessExiting as u64
        { Ok(reply()) } else { Err(KernelStatus::AlreadyCompleted) };
    }
    let scratch = formal_stop_scratch_for_runtime(runtime);
    FormalTerminalScratch::claim_writing(scratch);
    let d90 = core::ptr::addr_of_mut!((*scratch).d90)
        .cast::<crate::production_runtime::PreparedGenerationD90>();
    let publication_slot = core::ptr::addr_of_mut!((*scratch).publication)
        .cast::<PreparedFormalTerminalPublication>();
    let future_slot = core::ptr::addr_of_mut!((*publication_slot).future_wakes)
        .cast::<PreparedFormalFutureWakeBatch>();
    let preflight = (|| {
        FormalRuntime::prepare_formal_ordinary_pm_stop_into(
            runtime, execution, raw, expected_epoch, d90)?;
        let plan = &*d90;
        (&*publication).preflight_formal_future_wake_batch_into(
            plan.event_preview(), future_slot)?;
        FormalRuntime::observe_formal_ordinary_pm_reclaim_target(runtime, execution, raw)
            .and_then(|(phase, epoch, _)| if phase == ProcessLifecycle::Live
                && epoch.raw() == expected_epoch { Ok(()) } else { Err(KernelStatus::StalePermit) })?;
        FormalRuntime::revalidate_formal_d90(runtime, plan)?;
        (&*publication).exact_current_handles(execution)?;
        Ok::<(), KernelStatus>(())
    })();
    if let Err(status) = preflight {
        FormalTerminalScratch::discard_writing(scratch);
        return Err(status);
    }
    let plan = &*d90;
    let future = &mut *future_slot;
    let expected_wakes = plan.event_preview().wakes();
    if future.wakes() != expected_wakes {
        FormalTerminalScratch::discard_writing(scratch);
        return Err(KernelStatus::StalePermit);
    }
    FormalRuntime::commit_prevalidated_formal_d90_in_place(runtime, d90);
    (&mut *publication).commit_formal_future_wake_batch_in_place(
        &mut *FormalRuntime::waits_ptr(runtime), future);
    FormalTerminalScratch::consume_inline(scratch);
    Ok(reply())
}

#[cfg(all(feature = "c4-memory-import", any(test, target_arch = "riscv64")))]
#[inline(never)]
unsafe fn dispatch_formal_ordinary_pm_reclaim_with_io(
    runtime: *mut FormalRuntime, publication: *mut FormalPublicationState,
    execution: &crate::lifecycle::FormalFirstVuExecution, request: shared::kernel_abi::CapInvokeRequest,
    read_clock: impl FnOnce() -> Result<security::Deadline, KernelStatus>,
    mut copy: impl FnMut(&CurrentUserRangePermit<'_>, usize, &[u8]) -> Result<(), KernelStatus>,
) -> Result<TrapResultWords, KernelStatus> {
    use shared::kernel_abi::{ProcessReclaimRequest as Request, ProcessReclaimPhase as Phase,
        ProcessReclaimBlocker as Blocker, ProcessReclaimObservation as Observation};
    let (decoded, now) = FormalRuntime::preflight_formal_ordinary_pm_reclaim_request(
        runtime, execution, request, read_clock)?;
    (&*publication).exact_current_handles(execution)?;
    if let Request::Stop { lifecycle_epoch } = decoded {
        return dispatch_formal_ordinary_pm_stop(
            runtime, publication, execution, request.target, lifecycle_epoch);
    }
    if let Request::AckCompletion { exit } = decoded {
        let lifecycle = &*FormalRuntime::lifecycle_ptr(runtime);
        let outcome = if let Some(generation) = lifecycle.ordinary_completion_history_replacement(
            execution.process(), request.target)?
        {
            shared::kernel_abi::ProcessCompletionAckOutcome::HistoryReplaced { generation }
        } else {
            FormalRuntime::observe_formal_ordinary_pm_reclaim_target(runtime, execution, request.target)?;
            let completion = match lifecycle.ordinary_reclaim_target_observation(execution.process(), request.target)? {
                crate::lifecycle::OrdinaryReclaimTargetObservation::Completed(completion) => completion,
                _ => return Err(KernelStatus::WrongState),
            };
            if completion.exit.raw() != exit { return Err(KernelStatus::StalePermit); }
            let process = completion.process;
            let exit = completion.exit;
            (&mut *FormalRuntime::lifecycle_ptr(runtime)).acknowledge_completion(process, exit)?;
            shared::kernel_abi::ProcessCompletionAckOutcome::Acknowledged
        };
        let words = outcome.to_result_words();
        return Ok(TrapResultWords { words: [KernelStatus::Success as u64, words[0], words[1], words[2]] });
    }
    if let Request::ReadCompletion { exit, output_va } = decoded {
        let lifecycle = &*FormalRuntime::lifecycle_ptr(runtime);
        let completion = match lifecycle.ordinary_reclaim_target_observation(execution.process(), request.target)? {
            crate::lifecycle::OrdinaryReclaimTargetObservation::Completed(completion) => completion,
            _ => return Err(KernelStatus::WrongState),
        };
        if completion.exit.raw() != exit { return Err(KernelStatus::StalePermit); }
        let mut encoded = [0; shared::completion_record::COMPLETION_RECORD_BYTES];
        completion.encode_observation_into(&mut encoded)?;
        let current = lifecycle.start_fact(execution.process())?;
        let permit = lifecycle.prepare_current_completion_record_write(output_va)?;
        if permit.process() != current.process || permit.thread() != current.thread
            || permit.address_space() != current.address_space
            || permit.lifecycle_epoch() != current.lifecycle_epoch
            || permit.address_space_satp() != execution.address_space_satp()
        { return Err(KernelStatus::StalePermit); }
        // Publish magic last. Partial or failed copies cannot produce a canonical success.
        copy(&permit, 0, &[0; 8])?;
        copy(&permit, 8, &encoded[8..])?;
        copy(&permit, 0, &encoded[..8])?;
        return Ok(TrapResultWords { words: [KernelStatus::Success as u64, encoded.len() as u64,
            completion.process.slot as u64, completion.process.generation as u64] });
    }
    let (before, unsupported) = FormalRuntime::observe_formal_ordinary_pm_reclaim_wire(
        runtime, execution, request.target, Blocker::None)?;
    let reply = |observation: Observation| {
        let words = observation.to_result_words();
        TrapResultWords { words: [KernelStatus::Success as u64, words[0], words[1], words[2]] }
    };
    let Request::Progress { exit, expected_sequence } = decoded else { return Ok(reply(before)); };
    if matches!(before.phase(), Phase::Prepared | Phase::Live | Phase::StartFailed) {
        return Err(KernelStatus::WrongState);
    }
    // Check exact exit before future sequence. Stale requests and completed replay are read-only.
    if exit != before.exit() { return Err(KernelStatus::AlreadyCompleted); }
    if expected_sequence > before.sequence() { return Err(KernelStatus::InvalidDescriptor); }
    if expected_sequence < before.sequence() || before.phase() == Phase::Completed {
        return Ok(reply(before));
    }
    if unsupported {
        let blocked = FormalRuntime::observe_formal_ordinary_pm_reclaim_wire(
            runtime, execution, request.target, Blocker::Unsupported)?.0;
        return Ok(reply(blocked));
    }
    let exit = crate::lifecycle::ExitOperationId::new(exit).ok_or(KernelStatus::InvalidDescriptor)?;
    let progress = if before.pending() & Observation::PENDING_IPC != 0 {
        progress_formal_ordinary_pm_provider_ipc(runtime, publication, execution, request.target, exit, now)
            .map(|_| ())
    } else {
        let lifecycle = &*FormalRuntime::lifecycle_ptr(runtime);
        let term = match lifecycle.ordinary_reclaim_target_observation(execution.process(), request.target)? {
            crate::lifecycle::OrdinaryReclaimTargetObservation::ExitPending(term)
            | crate::lifecycle::OrdinaryReclaimTargetObservation::Reclaiming(term) => *term,
            _ => return Err(KernelStatus::WrongState),
        };
        let space = term.address_space.ok_or(KernelStatus::StalePermit)?;
        let object = crate::capability::ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation)
            .ok_or(KernelStatus::StalePermit)?;
        FormalRuntime::progress_ordinary_dynamic_reclaim_one(runtime, term, object).map(|_| ())
    };
    let blocker = match progress {
        Ok(()) => Blocker::None,
        Err(KernelStatus::WouldBlock) => Blocker::Pending,
        Err(KernelStatus::UnsupportedOperation) => Blocker::Unsupported,
        Err(status) => return Err(status),
    };
    let after = FormalRuntime::observe_formal_ordinary_pm_reclaim_wire(
        runtime, execution, request.target, blocker)?.0;
    if after.sequence() == before.sequence() && blocker == Blocker::None {
        return Ok(reply(FormalRuntime::observe_formal_ordinary_pm_reclaim_wire(
            runtime, execution, request.target, Blocker::Pending)?.0));
    }
    Ok(reply(after))
}

#[cfg(all(feature = "c4-memory-import", test))]
unsafe fn dispatch_formal_ordinary_pm_reclaim_with_clock(
    runtime: *mut FormalRuntime, publication: *mut FormalPublicationState,
    execution: &crate::lifecycle::FormalFirstVuExecution, request: shared::kernel_abi::CapInvokeRequest,
    read_clock: impl FnOnce() -> Result<security::Deadline, KernelStatus>,
) -> Result<TrapResultWords, KernelStatus> {
    dispatch_formal_ordinary_pm_reclaim_with_io(runtime, publication, execution, request, read_clock,
        |_, _, _| Err(KernelStatus::InvalidDescriptor))
}

#[cfg(all(feature = "c4-memory-import", target_arch = "riscv64"))]
#[inline(never)]
unsafe fn dispatch_formal_ordinary_pm_reclaim(
    runtime: *mut FormalRuntime, publication: *mut FormalPublicationState,
    execution: &crate::lifecycle::FormalFirstVuExecution, request: shared::kernel_abi::CapInvokeRequest,
) -> Result<TrapResultWords, KernelStatus> {
    dispatch_formal_ordinary_pm_reclaim_with_io(runtime, publication, execution, request,
        || FormalRuntime::formal_boot_now(runtime), |permit, offset, bytes| {
            crate::uaccess::copy_to_current_user_part(permit, offset, bytes)
        })
}

/// Reuse the original bounded resource pipeline. A selected seed can wake independent
/// survivors, so IPC and Device terminals prepare and publish their exact scheduler wakes.
#[cfg(any(test, target_arch = "riscv64"))]
#[inline(never)]
unsafe fn progress_generation_resources(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    now: security::Deadline,
) -> Result<bool, KernelStatus> {
    let mut future = None;
    let committed = unsafe {
        FormalRuntime::progress_generation_ipc_reclaim(runtime, now, |preview| {
            assert!(future.is_none());
            future = Some((&*publication).preflight_formal_future_wake_batch(preview)?);
            Ok(())
        })
    }?;
    if let Some(mut future) = future {
        assert_eq!(committed.wakes(), future.wakes());
        unsafe {
            (&mut *publication).commit_formal_future_wake_batch_in_place(
                &mut *FormalRuntime::waits_ptr(runtime),
                &mut future,
            )
        };
    } else {
        assert!(committed.wakes().as_slice().is_empty());
    }
    if *committed.value() {
        return Ok(true);
    }
    if unsafe {
        FormalRuntime::progress_generation_device_reclaim(
            runtime,
            |preview| (&*publication).preflight_formal_future_wake_batch(preview),
            |mut future, waits, wakes| {
                assert_eq!(wakes, future.wakes());
                (&mut *publication).commit_formal_future_wake_batch_in_place(waits, &mut future);
            },
        )
    }? {
        return Ok(true);
    }
    if unsafe { FormalRuntime::progress_generation_runtime_layout_reclaim(runtime) }? {
        return Ok(true);
    }
    #[cfg(feature = "c4-memory-import")]
    if unsafe { FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime) }? {
        return Ok(true);
    }
    #[cfg(feature = "c4-memory-import")]
    if unsafe { FormalRuntime::progress_ordinary_address_space_cleanup(runtime) }? {
        return Ok(true);
    }
    if unsafe { FormalRuntime::progress_generation_address_space_reclaim(runtime) }? {
        return Ok(true);
    }
    #[cfg(feature = "c4-memory-import")]
    if unsafe { FormalRuntime::progress_generation_source_reference_release(runtime) }? {
        return Ok(true);
    }
    unsafe { FormalRuntime::progress_generation_root_final_release(runtime) }
}

// An uncertain original resource operation keeps the kernel-only terminal loop active.
// The next assembly activation resets SP before retrying; other errors still fail-stop.
#[cfg(any(test, target_arch = "riscv64"))]
fn terminal_resource_progress(progress: Result<bool, KernelStatus>) -> Result<bool, KernelStatus> {
    match progress {
        Err(KernelStatus::WouldBlock) => Ok(true),
        other => other,
    }
}

/// Called once per terminal idle activation, with the stack reset by assembly. Committed
/// progress includes a root D90, a Pending Invocation terminal, a provider IPC receipt, or device
/// window revocation, hardware quiesce, attachment/pin release, Device closure, or runtime layout
/// scrub/release, MM import transport close/scrub, D130 address-space detach, resident scrub or
/// the prepared mixed-root final wave. Retained authority facts bound progress without a cursor.
/// True can also retry an original pending resource operation; no user thread is restored.
/// False observes the exact completed canonical root set; generation-owner retirement remains separate.
#[cfg(target_arch = "riscv64")]
#[no_mangle]
#[inline(never)]
pub(crate) extern "C" fn formal_progress_generation_exit_rust() -> bool {
    let storage = FORMAL_RUNTIME_STORAGE
        .0
        .get()
        .cast::<FormalRuntimeStorage>();
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage).runtime) };
    let publication = unsafe { core::ptr::addr_of_mut!((*storage).publication) };
    if read_sscratch() != 0
        || read_sie() != 0
        || read_sstatus() & 2 != 0
        || read_satp() != unsafe { &*publication }.kernel_idle_satp() as u64
    {
        formal_runtime_stop();
    }
    if unsafe { progress_generation_idle_pm_d90(runtime, publication) }
        .unwrap_or_else(|_| formal_runtime_stop())
    {
        return true;
    }
    #[cfg(feature = "c4-memory-import")]
    if unsafe { progress_generation_ordinary_system_d90(runtime, publication) }
        .unwrap_or_else(|_| formal_runtime_stop())
    {
        return true;
    }
    if unsafe { FormalRuntime::generation_root_reclaim_complete(runtime) }
        .unwrap_or_else(|_| formal_runtime_stop())
    {
        return false;
    }
    if unsafe { progress_generation_root_d90(runtime, publication) }
        .unwrap_or_else(|_| formal_runtime_stop())
    {
        return true;
    }
    let now = unsafe { FormalRuntime::formal_boot_now(runtime) }
        .unwrap_or_else(|_| formal_runtime_stop());
    terminal_resource_progress(unsafe { progress_generation_resources(runtime, publication, now) })
        .unwrap_or_else(|_| formal_runtime_stop())
}

/// The sole successful terminal tail. Both the PM exit declaration and a stamped PM fault use
/// the same already-prepared publication/AddressSpace tokens. D90 is complete before this
/// function is entered; the tail has no fallible observation, reply, or lifecycle lookup.
#[cfg(target_arch = "riscv64")]
unsafe fn commit_formal_terminal_deschedule(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    publication_token: PreparedFormalTerminalDeschedule,
    address_space: crate::lifecycle::PreparedAddressSpaceSwitch,
) -> ! {
    let kernel_idle_satp = publication_token.kernel_idle_satp;
    unsafe {
        FormalRuntime::commit_formal_address_space_switch(runtime, address_space, |_| {
            write_satp(kernel_idle_satp as u64);
            core::arch::asm!("sfence.vma", options(nostack));
        });
        (&mut *publication).commit_frozen_current_clear(publication_token);
        formal_kernel_idle_entry()
    }
}

/// Non-PM SYSTEM-root terminal tail. D90 and formal publication are fully prevalidated before
/// entry. It commits D90, consumes the exact wake batch, switches hardware/VM, then publishes
/// the successor's final Running/current tuple; an empty successor enters resumable idle.
#[cfg(target_arch = "riscv64")]
#[no_mangle]
#[inline(never)]
unsafe fn commit_formal_ordinary_terminal_in_place(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    scratch: *mut FormalTerminalScratch,
) -> ! {
    let scratch_ref = unsafe { &mut *scratch };
    let publication_ref = unsafe { &mut *publication };
    let d90 = core::ptr::addr_of_mut!(scratch_ref.d90)
        .cast::<crate::production_runtime::PreparedGenerationD90>();
    let publication_token = core::ptr::addr_of_mut!(scratch_ref.publication)
        .cast::<PreparedFormalTerminalPublication>();
    let address_space = core::ptr::addr_of_mut!(scratch_ref.address_space)
        .cast::<PreparedFormalOrdinaryTerminalAddressSpace>();
    let target_satp = unsafe { (&*address_space).exact_hardware_target_satp() };
    let resumes_idle = unsafe { (&*address_space).resumes_idle() };

    // D90 is the first irreversible operation after the continuation stack switch.
    unsafe {
        ProductionRuntimeAuthority::commit_prevalidated_formal_d90_in_place(runtime, d90);
    }
    unsafe { publication_ref.commit_formal_terminal_threads_frozen(&mut *publication_token) };
    let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
    unsafe {
        publication_ref
            .commit_formal_terminal_future_wakes_in_place(waits, &mut *publication_token);
    }

    // The AS token is the only value moved out of scratch; it is a small lifecycle proof, not an
    // aggregate terminal result. Hardware SATP/fence precedes the VM residency publication.
    unsafe {
        (&mut *address_space).commit_in_place(runtime, |prepared| {
            if resumes_idle {
                assert!(prepared.is_none());
            } else {
                assert_eq!(prepared, Some(target_satp));
            }
            write_satp(target_satp as u64);
            core::arch::asm!("sfence.vma", options(nostack));
        });
    }
    if read_satp() != target_satp as u64
        || read_stvec() != formal_trap_entry as *const () as usize as u64
        || read_sscratch() != 0
        || read_sie() != 0
        || read_sstatus() != KERNEL_BOOTSTRAP_ENTRY_VSSTATUS
    {
        formal_runtime_stop();
    }
    let next = unsafe {
        publication_ref.commit_formal_terminal_successor_in_place(&mut *publication_token)
    };
    if resumes_idle {
        assert!(next.is_none());
        if !publication_ref.resumable_idle_publication() {
            formal_runtime_stop();
        }
        unsafe { FormalTerminalScratch::empty(scratch) };
        unsafe { formal_resumable_idle_entry() }
    }
    let _next = next.unwrap_or_else(|| formal_runtime_stop());
    unsafe { FormalTerminalScratch::empty(scratch) };
    unsafe { formal_restore_leaf() }
}

/// Shared ordinary terminal outer gate, also used by Ready-MM fatal loss. The D90 preview is borrowed first, then the formal wake
/// and publication previews are fixed; only after the final current/handle/trap checks is the AS
/// switch token created. From that point onward every operation is an infallible mechanical tail.
#[cfg(target_arch = "riscv64")]
#[no_mangle]
#[inline(never)]
unsafe fn finish_formal_ordinary_terminal_after_d90(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    fatal_code: Option<u64>,
) -> ! {
    let scratch = formal_terminal_scratch_ptr();
    let scratch_ref = unsafe { &mut *scratch };
    let d90_ref = unsafe { (&*core::ptr::addr_of!(scratch_ref.d90)).assume_init_ref() };
    let prospective_loss = d90_ref.prospective_root();
    let events = unsafe { d90_ref.event_preview() };
    let expected_wakes = events.wakes();
    let publication_slot = unsafe { core::ptr::addr_of_mut!(scratch_ref.publication).cast() };
    unsafe {
        (&*publication).preflight_formal_terminal_publication_into(
            execution,
            d90_ref.threads(),
            events,
            publication_slot,
            |target| unsafe {
                FormalRuntime::formal_scheduler_target_available(
                    runtime,
                    target.process,
                    target.thread,
                    prospective_loss,
                    None,
                )
            },
        )
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    let publication_token = unsafe { (&*publication_slot).future_wakes.assume_init_ref() };
    if publication_token.wakes() != expected_wakes {
        formal_runtime_stop();
    }
    unsafe { ProductionRuntimeAuthority::revalidate_formal_d90(runtime, d90_ref) }
        .unwrap_or_else(|_| formal_runtime_stop());
    let publication_ref =
        unsafe { (&*core::ptr::addr_of!(scratch_ref.publication)).assume_init_ref() };
    unsafe { &*publication }
        .preflight_formal_terminal_publication_commit(publication_ref, |target| unsafe {
            FormalRuntime::formal_scheduler_target_available(
                runtime,
                target.process,
                target.thread,
                prospective_loss,
                None,
            )
        })
        .unwrap_or_else(|_| formal_runtime_stop());
    unsafe {
        ProductionRuntimeAuthority::validate_formal_terminal_current(
            runtime, &execution, d90_ref,
        )
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    if unsafe { &*publication }
        .exact_current_handles(&execution)
        .is_err()
    {
        formal_runtime_stop();
    }
    let address_space = core::ptr::addr_of_mut!(scratch_ref.address_space).cast();
    unsafe {
        ProductionRuntimeAuthority::prepare_formal_ordinary_terminal_address_space_into(
            runtime,
            &execution,
            publication_ref,
            prospective_loss,
            address_space,
        )
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    unsafe {
        ProductionRuntimeAuthority::validate_formal_terminal_current(
            runtime, &execution, d90_ref,
        )
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    if !formal_trap_hardware_matches(&execution, &trapped_frame) {
        formal_runtime_stop();
    }
    if let Some(expected_code) = fatal_code {
        if classify_formal_trap_cause(trapped_frame)
            != (FormalTrapCause::SynchronousFatal {
                code: expected_code,
            })
        {
            formal_runtime_stop();
        }
    }
    unsafe { FormalTerminalScratch::arm(scratch) };
    unsafe { formal_terminal_entry() }
}

/// Stable no-return continuation reached only after `formal_terminal_entry` has switched to the
/// kernel idle stack.  It validates the singleton scratch pointer and consumes every staged
/// proof in-place; no terminal aggregate is copied back onto this stack.
#[cfg(target_arch = "riscv64")]
#[no_mangle]
#[inline(never)]
pub(crate) extern "C" fn formal_terminal_continue_rust(scratch: *mut FormalTerminalScratch) -> ! {
    let expected = formal_terminal_scratch_ptr();
    if scratch != expected {
        formal_runtime_stop();
    }
    unsafe { FormalTerminalScratch::claim_consuming(scratch) };
    let storage = FORMAL_RUNTIME_STORAGE
        .0
        .get()
        .cast::<FormalRuntimeStorage>();
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage).runtime) };
    let publication = unsafe { core::ptr::addr_of_mut!((*storage).publication) };
    unsafe { commit_formal_ordinary_terminal_in_place(runtime, publication, scratch) }
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
#[inline(never)]
unsafe fn formal_handle_pm_terminal_fatal(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    code: u64,
) -> ! {
    unsafe { FormalRuntime::validate_formal_first_ready_pm_fatal(runtime, execution) }
        .unwrap_or_else(|_| formal_runtime_stop());
    unsafe {
        finish_formal_pm_terminal_preflight(
            runtime,
            publication,
            execution,
            crate::lifecycle::TerminationCause::Fault,
            crate::lifecycle::TerminationActor::Kernel,
            code,
            None,
        )
    }
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
#[inline(never)]
unsafe fn formal_handle_ordinary_terminal_fatal(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    code: u64,
) -> ! {
    let scratch = formal_terminal_scratch_ptr();
    unsafe { FormalTerminalScratch::claim_writing(scratch) };
    let prepared = unsafe {
        ProductionRuntimeAuthority::prepare_formal_ordinary_synchronous_fatal(
            runtime, execution, code,
        )
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    unsafe {
        (*scratch)
            .d90
            .write(crate::production_runtime::PreparedGenerationD90::Ordinary(prepared));
    }
    unsafe {
        finish_formal_ordinary_terminal_after_d90(
            runtime,
            publication,
            execution,
            trapped_frame,
            Some(code),
        )
    }
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
#[inline(never)]
unsafe fn formal_handle_ready_mm_terminal_fatal(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    code: u64,
) -> ! {
    let scratch = formal_terminal_scratch_ptr();
    unsafe { FormalTerminalScratch::claim_writing(scratch) };
    let prepared = unsafe {
        ProductionRuntimeAuthority::prepare_formal_ready_mm_synchronous_fatal(
            runtime, execution, code,
        )
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    unsafe {
        (*scratch).d90.write(prepared);
    }
    unsafe {
        finish_formal_ordinary_terminal_after_d90(
            runtime,
            publication,
            execution,
            trapped_frame,
            Some(code),
        )
    }
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
#[inline(never)]
unsafe fn formal_handle_pre_ready_mm_terminal_fatal(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    code: u64,
) -> ! {
    let scratch = formal_terminal_scratch_ptr();
    unsafe { FormalTerminalScratch::claim_writing(scratch) };
    let prepared = unsafe {
        ProductionRuntimeAuthority::prepare_formal_pre_ready_mm_synchronous_fatal(
            runtime, execution, code,
        )
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    unsafe {
        (*scratch).d90.write(prepared);
    }
    unsafe {
        finish_formal_ordinary_terminal_after_d90(
            runtime,
            publication,
            execution,
            trapped_frame,
            Some(code),
        )
    }
}

/// Dynamic children share the original operation-local terminal scratch and stack. Startup
/// already receives its a0/a1/a2 from StartCommit; this adds only Yield/exit/fatal routing.
#[cfg(all(target_arch = "riscv64", feature = "c4-memory-import"))]
#[no_mangle]
#[inline(never)]
unsafe fn formal_handle_dynamic_terminal(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    cause: crate::lifecycle::TerminationCause,
    actor: crate::lifecycle::TerminationActor,
    status: u64,
    fatal_code: Option<u64>,
) -> ! {
    let scratch = formal_terminal_scratch_ptr();
    unsafe { FormalTerminalScratch::claim_writing(scratch) };
    unsafe { FormalRuntime::prepare_formal_ordinary_system_d90_into(
        runtime, execution, cause, actor, status,
        core::ptr::addr_of_mut!((*scratch).d90).cast(),
    ) }.unwrap_or_else(|_| formal_runtime_stop());
    unsafe { finish_formal_ordinary_terminal_after_d90(
        runtime, publication, execution, trapped_frame, fatal_code,
    ) }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_terminal_fatal(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    current_route: FormalCurrentRoute,
    code: u64,
) -> ! {
    match current_route {
        #[cfg(feature = "c4-memory-import")]
        FormalCurrentRoute::Dynamic | FormalCurrentRoute::DynamicTerminalOnly => unsafe {
            formal_handle_dynamic_terminal(runtime, publication, execution, trapped_frame,
                crate::lifecycle::TerminationCause::Fault,
                crate::lifecycle::TerminationActor::Kernel, code, Some(code))
        },
        FormalCurrentRoute::Pm | FormalCurrentRoute::PmTerminalOnly => unsafe {
            formal_handle_pm_terminal_fatal(runtime, publication, execution, code)
        },
        FormalCurrentRoute::Ordinary | FormalCurrentRoute::OrdinaryTerminalOnly => unsafe {
            formal_handle_ordinary_terminal_fatal(
                runtime,
                publication,
                execution,
                trapped_frame,
                code,
            )
        },
        FormalCurrentRoute::MmActive | FormalCurrentRoute::MmTerminalOnly => unsafe {
            formal_handle_ready_mm_terminal_fatal(
                runtime,
                publication,
                execution,
                trapped_frame,
                code,
            )
        },
        FormalCurrentRoute::MmArmed => unsafe {
            formal_handle_pre_ready_mm_terminal_fatal(
                runtime,
                publication,
                execution,
                trapped_frame,
                code,
            )
        },
    }
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
#[inline(never)]
unsafe fn formal_handle_pm_process_exit(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    status: u32,
) -> ! {
    unsafe {
        finish_formal_pm_terminal_preflight(
            runtime,
            publication,
            execution,
            crate::lifecycle::TerminationCause::ExitDeclared,
            crate::lifecycle::TerminationActor::ProcessSelf,
            u64::from(status),
            None,
        )
    }
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
#[inline(never)]
unsafe fn formal_handle_ordinary_process_exit(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    status: u32,
) -> ! {
    let scratch = formal_terminal_scratch_ptr();
    unsafe { FormalTerminalScratch::claim_writing(scratch) };
    let prepared = unsafe {
        ProductionRuntimeAuthority::prepare_formal_ordinary_process_exit_declare(
            runtime,
            execution,
            u64::from(status),
        )
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    unsafe {
        (*scratch)
            .d90
            .write(crate::production_runtime::PreparedGenerationD90::Ordinary(prepared));
    }
    unsafe {
        finish_formal_ordinary_terminal_after_d90(
            runtime,
            publication,
            execution,
            trapped_frame,
            None,
        )
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_process_exit(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    current_route: FormalCurrentRoute,
    status: u32,
) -> ! {
    match current_route {
        #[cfg(feature = "c4-memory-import")]
        FormalCurrentRoute::Dynamic | FormalCurrentRoute::DynamicTerminalOnly => unsafe {
            formal_handle_dynamic_terminal(runtime, publication, execution, trapped_frame,
                crate::lifecycle::TerminationCause::ExitDeclared,
                crate::lifecycle::TerminationActor::ProcessSelf, u64::from(status), None)
        },
        FormalCurrentRoute::Pm | FormalCurrentRoute::PmTerminalOnly => unsafe {
            formal_handle_pm_process_exit(runtime, publication, execution, status)
        },
        FormalCurrentRoute::Ordinary | FormalCurrentRoute::OrdinaryTerminalOnly => unsafe {
            formal_handle_ordinary_process_exit(
                runtime,
                publication,
                execution,
                trapped_frame,
                status,
            )
        },
        _ => formal_runtime_stop(),
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_yield(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
) -> ! {
    let publication_plan = match unsafe { &*publication }.preflight_formal_yield(|target| unsafe {
        FormalRuntime::formal_scheduler_target_available(
            runtime,
            target.process,
            target.thread,
            None,
            None,
        )
    }) {
        Ok(plan) => plan,
        Err(status) => return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        ),
    };
    let target = publication_plan.target();
    let active_plan = match unsafe {
        FormalRuntime::preflight_formal_active_yield(
            runtime,
            execution,
            target.process(),
            target.thread(),
            target.address_space_satp(),
        )
    } {
        Ok(plan) => plan,
        Err(status) => return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        ),
    };
    unsafe {
        commit_formal_active_yield(
            runtime,
            publication,
            execution,
            continuation,
            publication_plan,
            active_plan,
        )
    }
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
#[inline(never)]
unsafe fn formal_handle_pm_ready_failed(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    status: u32,
    failure_digest: [u8; 32],
) -> ! {
    unsafe { FormalRuntime::validate_formal_pm_ready_failed(runtime, execution) }.unwrap_or_else(
        |status| {
            return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            )
        },
    );
    unsafe {
        finish_formal_pm_terminal_preflight(
            runtime,
            publication,
            execution,
            crate::lifecycle::TerminationCause::InitializationFailed,
            crate::lifecycle::TerminationActor::ProcessSelf,
            u64::from(status),
            Some(failure_digest),
        )
    }
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
#[inline(never)]
unsafe fn formal_handle_ordinary_ready_failed(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    status: u32,
    failure_digest: [u8; 32],
) -> ! {
    if failure_digest == [0; 32] {
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(KernelStatus::InvalidDescriptor),
        );
    }
    let scratch = formal_terminal_scratch_ptr();
    unsafe { FormalTerminalScratch::claim_writing(scratch) };
    let prepared = unsafe {
        ProductionRuntimeAuthority::prepare_formal_ordinary_ready_failed(
            runtime,
            execution,
            status,
            failure_digest,
        )
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    unsafe {
        (*scratch)
            .d90
            .write(crate::production_runtime::PreparedGenerationD90::Ordinary(prepared));
    }
    unsafe {
        finish_formal_ordinary_terminal_after_d90(
            runtime,
            publication,
            execution,
            trapped_frame,
            None,
        )
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_ready_failed(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    current_route: FormalCurrentRoute,
    status: u32,
    failure_digest: [u8; 32],
) -> ! {
    match current_route {
        FormalCurrentRoute::Pm | FormalCurrentRoute::PmTerminalOnly => unsafe {
            formal_handle_pm_ready_failed(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                status,
                failure_digest,
            )
        },
        FormalCurrentRoute::Ordinary | FormalCurrentRoute::OrdinaryTerminalOnly => unsafe {
            formal_handle_ordinary_ready_failed(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                status,
                failure_digest,
            )
        },
        _ => formal_runtime_stop(),
    }
}

/// Formal production dispatch

/// Resumable counterpart of the terminal tail.  It leaves the live MM Process and its exact
/// Waiting Thread in publication while current hardware names the idle root; wake/resume later
/// restores the saved frame without replaying the WaitOne ecall.
#[cfg(target_arch = "riscv64")]
unsafe fn commit_formal_resumable_wait_deschedule(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    publication_token: PreparedFormalResumableDeschedule,
    address_space: crate::lifecycle::PreparedAddressSpaceSwitch,
    wait: crate::wait::WaitId,
) -> ! {
    let kernel_idle_satp = publication_token.kernel_idle_satp;
    unsafe {
        (&mut *publication).commit_formal_resumable_wait_publish(&publication_token, wait);
        FormalRuntime::commit_formal_address_space_switch(runtime, address_space, |_| {
            write_satp(kernel_idle_satp as u64);
            core::arch::asm!("sfence.vma", options(nostack));
        });
        (&mut *publication).commit_formal_resumable_wait_clear(publication_token, wait);
        formal_resumable_idle_entry()
    }
}

/// Active formal Yield tail. All authority checks and both scheduler selections are prepared
/// before this function starts; after the source reply is written the remaining sequence is
/// fail-stop only and returns through the restore leaf.
#[cfg(target_arch = "riscv64")]
unsafe fn commit_formal_active_yield(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    continuation: PreparedFormalTrapContinuation,
    publication_token: PreparedFormalYield,
    active_token: crate::production_runtime::PreparedFormalActiveYield,
) -> ! {
    unsafe { &*publication }.assert_formal_yield_commit_ready(&publication_token);
    let source_frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
    commit_formal_trap_reply(
        source_frame,
        continuation,
        formal_trap_failure(KernelStatus::Success),
    );

    unsafe { &mut *publication }.commit_formal_yield_source_ready(&publication_token);
    unsafe { commit_formal_yield_address_space_switch(runtime, active_token) };
    let next = unsafe { &mut *publication }.commit_formal_yield_target_running(publication_token);
    if read_satp() != next.address_space_satp() as u64
        || read_stvec() != formal_trap_entry as *const () as usize as u64
        || read_sscratch() != 0
        || read_sie() != 0
        || read_sstatus() != KERNEL_BOOTSTRAP_ENTRY_VSSTATUS
        || unsafe { &*publication }
            .exact_current_handles(&next)
            .is_err()
    {
        formal_runtime_stop();
    }
    unsafe { formal_restore_leaf() }
}

/// Yield address-space linearization shared by the active Yield tail and the readiness-
/// preemption tail: the satp/sfence.vma pair runs only for a genuinely different target
/// address space, exactly as `commit_formal_active_yield` has always switched.
#[cfg(target_arch = "riscv64")]
unsafe fn commit_formal_yield_address_space_switch(
    runtime: *mut FormalRuntime,
    active_token: crate::production_runtime::PreparedFormalActiveYield,
) {
    let same_address_space = active_token.source_satp() == active_token.target_satp();
    if same_address_space {
        unsafe {
            FormalRuntime::commit_formal_active_yield_address_space(runtime, active_token, |_| {});
        }
    } else {
        unsafe {
            FormalRuntime::commit_formal_active_yield_address_space(
                runtime,
                active_token,
                |target_satp| {
                    let target_satp = target_satp.unwrap_or_else(|| formal_runtime_stop());
                    write_satp(target_satp as u64);
                    core::arch::asm!("sfence.vma", options(nostack));
                },
            );
        }
    }
}

/// Readiness-preemption tail for a running formal root that has just committed a non-empty
/// future wake batch on this same edge (ordinary InvokeStart, provider reply, provider receive
/// after its user copy, and the active external interrupt).  The source trap frame already
/// holds its exact resume state, so no reply is written here; the wake commit has already made
/// the batch-selected target Ready.  From the target gate onward this is the same fail-stop
/// Yield publication as `commit_formal_active_yield`, with no fallback to the source root.
#[cfg(target_arch = "riscv64")]
unsafe fn commit_formal_readiness_preemption(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    publication_token: PreparedFormalYield,
    active_token: crate::production_runtime::PreparedFormalActiveYield,
) -> ! {
    let publication_ref = unsafe { &*publication };
    let target_slot = publication_token.target().thread().slot as usize;
    if publication_ref.threads[target_slot].state != ThreadState::Ready
        || publication_ref.threads[target_slot].wait != None
    {
        formal_runtime_stop();
    }
    publication_ref.assert_formal_yield_commit_ready(&publication_token);
    unsafe { &mut *publication }.commit_formal_yield_source_ready(&publication_token);
    unsafe { commit_formal_yield_address_space_switch(runtime, active_token) };
    let next = unsafe { &mut *publication }.commit_formal_yield_target_running(publication_token);
    if read_satp() != next.address_space_satp() as u64
        || read_stvec() != formal_trap_entry as *const () as usize as u64
        || read_sscratch() != 0
        || read_sie() != 0
        || read_sstatus() != KERNEL_BOOTSTRAP_ENTRY_VSSTATUS
        || unsafe { &*publication }
            .exact_current_handles(&next)
            .is_err()
    {
        formal_runtime_stop();
    }
    unsafe { formal_restore_leaf() }
}

/// Read-only readiness-preemption decision for the edges that commit a future wake batch.  It
/// completes before the source reply write and the wake commit: the lowest waking slot that is
/// not the current thread, plus the joint lifecycle/VM Yield token for it.  `None` leaves the
/// caller on its original restore.  Once a target exists, any authority failure is fail-stop;
/// the kernel never silently falls back to the old restore.
#[cfg(target_arch = "riscv64")]
unsafe fn preflight_formal_readiness_preemption(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    future: &PreparedFormalFutureWakeBatch,
) -> Option<(
    PreparedFormalYield,
    crate::production_runtime::PreparedFormalActiveYield,
)> {
    let publication_ref = unsafe { &*publication };
    let target = publication_ref
        .preflight_formal_readiness_preemption_target(
            future,
            publication_ref.current_thread,
            |target| unsafe {
                FormalRuntime::formal_scheduler_target_available(
                    runtime,
                    target.process,
                    target.thread,
                    None,
                    None,
                )
            },
        )
        .unwrap_or_else(|_| formal_runtime_stop())?;
    let publication_token = publication_ref
        .preflight_formal_readiness_preemption_yield(target)
        .unwrap_or_else(|_| formal_runtime_stop());
    let active_token = unsafe {
        FormalRuntime::preflight_formal_active_yield(
            runtime,
            execution,
            publication_token.target.process,
            publication_token.target.thread,
            publication_token.target.address_space_satp,
        )
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    Some((publication_token, active_token))
}

/// Active WaitOne tail shared by PM permit and MM endpoint admission.  All authority, source,
/// target and VM observations are prepared before WaitCore can publish Registering; after the
/// first frame write this is a fail-stop-only sequence.
#[cfg(target_arch = "riscv64")]
unsafe fn commit_formal_active_wait(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    continuation: PreparedFormalTrapContinuation,
    publication_token: PreparedFormalWaitSwitch,
    address_space: crate::lifecycle::PreparedAddressSpaceSwitch,
    wait: crate::wait::WaitId,
) -> ! {
    let source_frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
    commit_formal_trap_block(source_frame, continuation);
    unsafe { &mut *publication }.commit_formal_waiting(&publication_token, wait);
    unsafe {
        FormalRuntime::commit_formal_address_space_switch(runtime, address_space, |target_satp| {
            let target_satp = target_satp.unwrap_or_else(|| formal_runtime_stop());
            write_satp(target_satp as u64);
            core::arch::asm!("sfence.vma", options(nostack));
        });
    }
    let next = unsafe { &mut *publication }.commit_formal_wait_switch(publication_token);
    if read_satp() != next.address_space_satp() as u64
        || read_stvec() != formal_trap_entry as *const () as usize as u64
        || read_sscratch() != 0
        || read_sie() != 0
        || read_sstatus() != KERNEL_BOOTSTRAP_ENTRY_VSSTATUS
        || unsafe { &*publication }
            .exact_current_handles(&next)
            .is_err()
    {
        formal_runtime_stop();
    }
    unsafe { formal_restore_leaf() }
}

/// §430: byte-granular store faults report the exact faulting byte address in `stval`,
/// while every kernel query on this path speaks in page bases (`query_perms`/`walk_read`
/// reject non-aligned VA as NonCanonical, and the pager pipeline names its input
/// `fault_page_gva` with `offset % PAGE_SIZE == 0` checks). Round the raw trap value down
/// to its page base exactly once at the handler entry; the trap frame itself keeps the raw
/// value for diagnostics and the hardware-match recheck.
#[cfg(any(test, target_arch = "riscv64"))]
pub(crate) fn formal_fault_page_base(stval: u64) -> u64 {
    stval & !(crate::vm::PAGE_SIZE - 1)
}

/// Capture and publish the original fault slot together with scheduler deschedule and the
/// canonical MM Endpoint event. All fallible checks precede the first visible state change.
#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_memory_fault(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    frame: &NativeTrapFrame,
    current_route: FormalCurrentRoute,
    code: u64,
) -> ! {
    use crate::fault::{AccessKind, DispatchDecision};
    let access = match code {
        12 => AccessKind::Execute,
        13 => AccessKind::Read,
        15 => AccessKind::Write,
        _ => formal_runtime_stop(),
    };
    // §430: the fault is classified and dispatched against the page base, never the raw
    // byte address; `frame.stval` stays unmodified for diagnostics/hardware recheck.
    let fault_page_gva = formal_fault_page_base(frame.stval as u64);
    let prepared = (|| {
        let lifecycle = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
        let start = lifecycle.start_fact(execution.process())?;
        if start.thread != execution.thread() {
            return Err(KernelStatus::StalePermit);
        }
        let kind = lifecycle.current_memory_fault_kind(start, fault_page_gva)?;
        let fault = unsafe { &*FormalRuntime::fault_ptr(runtime) };
        let capture = match fault.preflight_fault_capture(
            ThreadKey::new(execution.thread().slot, execution.thread().generation)
                .ok_or(KernelStatus::StalePermit)?,
            fault_page_gva,
            frame.sepc as u64,
            access,
            kind,
            false,
        ) {
            Ok(capture) => capture,
            Err(DispatchDecision::Captured(_)) => unreachable!(),
            Err(_) => return Err(KernelStatus::OperationDenied),
        };
        let now = unsafe { FormalRuntime::formal_boot_now(runtime) }?;
        let route = {
            let endpoints = crate::endpoint::EndpointAuthority::new(
                unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
                unsafe { &mut *FormalRuntime::waits_ptr(runtime) },
            );
            crate::boot_runtime::authorize_ready_boot_pager_binding(
                unsafe { &*FormalRuntime::boot_generation_ptr(runtime) },
                lifecycle,
                unsafe { &*FormalRuntime::memory_control_ptr(runtime) },
                &endpoints,
                start,
                now,
            )?
            .binding()
        };
        if capture.process() != start.process
            || capture.address_space() != start.address_space
            || capture.thread()
                != ThreadKey::new(start.thread.slot, start.thread.generation)
                    .ok_or(KernelStatus::StalePermit)?
            || capture.route() != route
        {
            return Err(KernelStatus::StalePermit);
        }
        let source = unsafe { &*FormalRuntime::endpoints_ptr(runtime) }.resolve_wait_source(
            route.endpoint,
            security::Rights::from_bits(
                shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE
                    | shared::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE,
            ),
            shared::kernel_abi::ENDPOINT_REQUEST_AVAILABLE,
        )?;
        let waits = unsafe { &*FormalRuntime::waits_ptr(runtime) };
        let readiness = waits.readiness_after_update(
            source,
            shared::kernel_abi::ENDPOINT_FAULT_AVAILABLE,
            shared::kernel_abi::ENDPOINT_FAULT_AVAILABLE,
        )?;
        let preview =
            waits.preflight_publish_readiness_batch::<1>(&[(source, readiness, false)])?;
        let future = unsafe { &*publication }.preflight_formal_future_wake_batch(&preview)?;
        let deschedule =
            unsafe { &*publication }.preflight_formal_resumable_deschedule(execution)?;
        let target = match unsafe { &*publication }.preflight_formal_ready_target_from_future_wakes(
            &future,
            |target| unsafe {
                FormalRuntime::formal_scheduler_target_available(
                    runtime,
                    target.process,
                    target.thread,
                    None,
                    None,
                )
            },
        ) {
            Ok(target) => Some(target),
            Err(KernelStatus::WouldBlock) => None,
            Err(error) => return Err(error),
        };
        let target_space = if let Some(target) = &target {
            let next = lifecycle.start_fact(target.process)?;
            if next.thread != target.thread {
                return Err(KernelStatus::StalePermit);
            }
            let observed = unsafe { FormalRuntime::preflight_formal_resumable_idle_generation(runtime) }?;
            if !unsafe { FormalRuntime::formal_scheduler_target_available(
                runtime, next.process, next.thread, None, Some(observed),
            ) }? {
                return Err(KernelStatus::OperationDenied);
            }
            Some(
                ObjectRef::new(
                    HandleType::AddressSpace,
                    next.address_space.slot,
                    next.address_space.generation,
                )
                .ok_or(KernelStatus::StalePermit)?,
            )
        } else {
            None
        };
        let old_space = ObjectRef::new(
            HandleType::AddressSpace,
            start.address_space.slot,
            start.address_space.generation,
        )
        .ok_or(KernelStatus::StalePermit)?;
        let switch = lifecycle.preflight_address_space_switch(
            Some(old_space),
            target_space,
            deschedule.virtual_hart,
        )?;
        if switch.target_satp() != target.as_ref().map(|next| next.address_space_satp)
            || !formal_trap_hardware_matches(execution, frame)
        {
            return Err(KernelStatus::StalePermit);
        }
        fault.validate_prepared_fault_capture(&capture)?;
        Ok((capture, preview, future, deschedule, target, switch))
    })();
    let (capture, preview, future, deschedule, target, switch) = match prepared {
        Ok(prepared) => prepared,
        Err(_) => {
            return unsafe {
                formal_handle_terminal_fatal(
                    runtime,
                    publication,
                    execution,
                    frame,
                    current_route,
                    code,
                )
            };
        }
    };
    let idle_satp = deschedule.kernel_idle_satp;
    let hart = deschedule.virtual_hart;
    unsafe { &mut *FormalRuntime::fault_ptr(runtime) }.commit_fault_capture(capture);
    unsafe { &mut *publication }.commit_formal_fault_block_publish(&deschedule);
    let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
    let wakes = waits.commit_publish_readiness_batch(preview);
    assert_eq!(wakes, *future.wakes());
    unsafe { &mut *publication }.commit_formal_future_wake_batch(waits, future);
    unsafe {
        FormalRuntime::commit_formal_address_space_switch(runtime, switch, |satp| {
            write_satp(satp.unwrap_or(idle_satp) as u64);
            core::arch::asm!("sfence.vma", options(nostack));
        })
    };
    unsafe { &mut *publication }.commit_formal_fault_block_clear(deschedule);
    if let Some(target) = target {
        unsafe { &mut *publication }.commit_formal_resumable_target_running(
            PreparedFormalResumableResume {
                target,
                virtual_hart: hart,
            },
        );
        unsafe { formal_restore_leaf() }
    } else {
        unsafe { formal_resumable_idle_entry() }
    }
}

/// Resolve only the current Ready MM's original, uniquely owned provider capability.
#[cfg(target_arch = "riscv64")]
unsafe fn formal_fault_pager_endpoint(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    target: shared::kernel_abi::RawHandle,
    now: security::Deadline,
) -> Result<ObjectRef, KernelStatus> {
    use crate::capability::{map_grant_use_error, ObjectAccess};
    let (current, is_mm) =
        unsafe { FormalRuntime::validate_formal_current_active_root_trap(runtime) }?;
    if !is_mm
        || current.process() != execution.process()
        || current.thread() != execution.thread()
        || current.frame() != execution.frame()
        || current.address_space_satp() != execution.address_space_satp()
        || current.kernel_stack_top() != execution.kernel_stack_top()
        || target != shared::system_boot::mm_system_memory_endpoint_handle()
    {
        return Err(KernelStatus::OperationDenied);
    }
    let table = unsafe { &*publication }.exact_current_handles(execution)?;
    let rights = security::Rights::from_bits(
        shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE
            | shared::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE,
    );
    let capability = *table.resolve(target, HandleType::Endpoint, rights)?;
    if capability.is_borrowed()
        || table.unique_occupied_handle_for_object(capability.object)? != Some((target, capability))
    {
        return Err(KernelStatus::OperationDenied);
    }
    let endpoints = crate::endpoint::EndpointAuthority::new(
        unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
        unsafe { &mut *FormalRuntime::waits_ptr(runtime) },
    );
    capability
        .grant
        .permits(
            rights,
            now,
            0,
            endpoints.current_revocation(capability.object)?,
        )
        .map_err(map_grant_use_error)?;
    let route = endpoints.route(capability.object)?;
    if route.provider != execution.process()
        || route.publication.interface_id != shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_ID
        || route.publication.interface_revision
            != shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION
        || route.publication.operation_set_id
            != shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_SET_ID
    {
        return Err(KernelStatus::StalePermit);
    }
    Ok(capability.object)
}

#[cfg(target_arch = "riscv64")]
unsafe fn formal_validate_fault_target(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    endpoint: ObjectRef,
    context: &crate::fault::FaultContext,
    now: security::Deadline,
) -> Result<StartFact, KernelStatus> {
    let lifecycle = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
    let start = lifecycle.start_fact(context.process)?;
    if start.thread != context.thread
        || start.address_space != context.address_space
        || start.lifecycle_epoch != context.lifecycle_epoch
    {
        return Err(KernelStatus::StalePermit);
    }
    let route = {
        let endpoints = crate::endpoint::EndpointAuthority::new(
            unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
            unsafe { &mut *FormalRuntime::waits_ptr(runtime) },
        );
        crate::boot_runtime::authorize_ready_boot_pager_binding(
            unsafe { &*FormalRuntime::boot_generation_ptr(runtime) },
            lifecycle,
            unsafe { &*FormalRuntime::memory_control_ptr(runtime) },
            &endpoints,
            start,
            now,
        )?
        .binding()
    };
    if route.endpoint != endpoint
        || route.pager != execution.process()
        || route.epoch != context.pager_epoch
    {
        return Err(KernelStatus::StalePermit);
    }
    unsafe { &*publication }.preflight_formal_fault_resume(context)?;
    Ok(start)
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_receive_fault(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    request: shared::kernel_abi::CapInvokeRequest,
) -> Result<TrapResultWords, KernelStatus> {
    use shared::kernel_abi::*;
    if request.control.operation() != ENDPOINT_OPERATION_FAULT_RECEIVE
        || request.control.mode() != InvokeMode::Receive
        || request.control.inline_count() != 2
        || request.control.attachment_count() != 0
        || request.deadline != AbsoluteDeadline::new(0, 0)
        || request.descriptor != RawHandle::INVALID
        || request.inline_words[1] != shared::fault_ipc::ReceivedFaultEnvelope::BYTE_LEN as u64
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let now = unsafe { FormalRuntime::formal_boot_now(runtime) }?;
    let endpoint = unsafe {
        formal_fault_pager_endpoint(runtime, publication, execution, request.target, now)
    }?;
    let fault = unsafe { &mut *FormalRuntime::fault_ptr(runtime) };
    let prepared = fault.preflight_next_fault_delivery(
        endpoint,
        execution.process(),
        crate::fault::PagerEpoch::new(1).unwrap(),
    )?;
    let context = *prepared.context();
    let _target = unsafe {
        formal_validate_fault_target(runtime, publication, execution, endpoint, &context, now)
    }?;
    let encoded = context.to_wire()?.encode()?;
    let source = unsafe { &*FormalRuntime::endpoints_ptr(runtime) }.resolve_wait_source(
        endpoint,
        security::Rights::from_bits(ENDPOINT_RIGHT_RECEIVE | ENDPOINT_RIGHT_WAIT_RECEIVE),
        ENDPOINT_REQUEST_AVAILABLE,
    )?;
    let remains = fault.fault_delivery_available(
        endpoint,
        execution.process(),
        context.pager_epoch,
        Some(context.fault),
    )?;
    let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
    let readiness = waits.readiness_after_update(
        source,
        ENDPOINT_FAULT_AVAILABLE,
        if remains { ENDPOINT_FAULT_AVAILABLE } else { 0 },
    )?;
    let preview = waits.preflight_publish_readiness_batch::<1>(&[(source, readiness, false)])?;
    let future = unsafe { &*publication }.preflight_formal_future_wake_batch(&preview)?;
    let lifecycle = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
    let mm = lifecycle.start_fact(execution.process())?;
    let permit = lifecycle.prepare_current_user_range(
        request.inline_words[0],
        encoded.len(),
        crate::lifecycle::CurrentUserAccess::Write,
    )?;
    if permit.process() != mm.process
        || permit.thread() != mm.thread
        || permit.address_space() != mm.address_space
        || permit.lifecycle_epoch() != mm.lifecycle_epoch
        || permit.address_space_satp() != execution.address_space_satp()
    {
        return Err(KernelStatus::StalePermit);
    }
    fault.validate_prepared_fault_delivery(&prepared)?;
    crate::uaccess::copy_to_current_user_part(&permit, 0, &[0; 4])?;
    crate::uaccess::copy_to_current_user_part(&permit, 4, &encoded[4..])?;
    crate::uaccess::copy_to_current_user_part(&permit, 0, &encoded[..4])?;
    // Current MM cannot run or issue a reply between revision publication and this gate tail.
    fault.commit_fault_delivery(prepared);
    let wakes = waits.commit_publish_readiness_batch(preview);
    assert_eq!(wakes, *future.wakes());
    unsafe { &mut *publication }.commit_formal_future_wake_batch(waits, future);
    Ok(TrapResultWords {
        words: [KernelStatus::Success as u64, encoded.len() as u64, 0, 0],
    })
}

#[cfg(target_arch = "riscv64")]
unsafe fn formal_read_fault_reply(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    request: shared::kernel_abi::CapInvokeRequest,
) -> Result<
    (
        ObjectRef,
        shared::fault_ipc::FaultReplyRequest,
        crate::fault::FaultContext,
        StartFact,
    ),
    KernelStatus,
> {
    use crate::capability::{map_grant_use_error, ObjectAccess, BUFFER_READ};
    use shared::kernel_abi::*;
    if request.control.operation() != ENDPOINT_OPERATION_FAULT_REPLY
        || request.control.mode() != InvokeMode::Blocking
        || request.control.inline_count() != 0
        || request.control.attachment_count() != 0
        || request.deadline != AbsoluteDeadline::new(0, 0)
        || request.descriptor == RawHandle::INVALID
        || request.inline_words != [0; 2]
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let now = unsafe { FormalRuntime::formal_boot_now(runtime) }?;
    let endpoint = unsafe {
        formal_fault_pager_endpoint(runtime, publication, execution, request.target, now)
    }?;
    let table = unsafe { &*publication }.exact_current_handles(execution)?;
    let descriptor = *table.resolve(request.descriptor, HandleType::Buffer, BUFFER_READ)?;
    if descriptor.is_borrowed() {
        return Err(KernelStatus::OperationDenied);
    }
    let objects = unsafe { &*FormalRuntime::objects_ptr(runtime) };
    descriptor
        .grant
        .permits(
            BUFFER_READ,
            now,
            0,
            objects.current_revocation(descriptor.object)?,
        )
        .map_err(map_grant_use_error)?;
    let mut bytes = [0; shared::fault_ipc::FaultReplyRequest::WORDS * 8];
    if objects.buffer_len(descriptor.object)? != bytes.len() {
        return Err(KernelStatus::InvalidDescriptor);
    }
    objects.read_buffer_exact(descriptor.object, &mut bytes)?;
    let mut words = [0; shared::fault_ipc::FaultReplyRequest::WORDS];
    for (word, chunk) in words.iter_mut().zip(bytes.chunks_exact(8)) {
        *word = u64::from_le_bytes(chunk.try_into().unwrap());
    }
    let reply = shared::fault_ipc::FaultReplyRequest::from_words(words)?;
    let context = unsafe { &*FormalRuntime::fault_ptr(runtime) }.authenticated_reply_context(
        execution.process(),
        endpoint,
        crate::fault::FaultReplyHandle::from_wire(reply.reply),
        reply.expected_mapping_epoch,
    )?;
    let start = unsafe {
        formal_validate_fault_target(runtime, publication, execution, endpoint, &context, now)
    }?;
    Ok((endpoint, reply, context, start))
}

#[cfg(all(target_arch = "riscv64", feature = "c4-memory-import"))]
#[inline(never)]
unsafe fn formal_install_anonymous_fault(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    context: crate::fault::FaultContext,
    start: StartFact,
) -> Result<TrapResultWords, KernelStatus> {
    use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure;
    if context.kind != crate::fault::FaultKind::NotPresent
        || context.access == crate::fault::AccessKind::Execute
    {
        return Err(KernelStatus::OperationDenied);
    }
    unsafe { &*publication }.preflight_formal_fault_resume(&context)?;
    let ledger = unsafe { &*FormalRuntime::boot_generation_ptr(runtime) };
    let generation = ledger.active_runtime_generation()?;
    let lifecycle = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) };
    let control = unsafe { &*FormalRuntime::memory_control_ptr(runtime) };
    let resident = unsafe { &mut *FormalRuntime::resident_ptr(runtime) };
    if resident.initialized_generation() != Some(generation) {
        return Err(KernelStatus::StalePermit);
    }
    let resident = resident.authority_mut()?;
    let committed = control.committed_anonymous_page(
        lifecycle,
        resident,
        generation,
        start,
        context.fault_page_gva,
        |active| ledger.validate_active_memory_control(active),
    )?;
    let receipt = unsafe { &mut *FormalRuntime::boot_ptr(runtime) }
        .materialize_anonymous_page(ledger, committed)
        .map_err(|error| match error {
            WorkspaceMemoryExchangeFailure::NotSent(status) => status,
            WorkspaceMemoryExchangeFailure::Uncertain => KernelStatus::WouldBlock,
            WorkspaceMemoryExchangeFailure::Rejected(status) => match status {
                shared::workspace_memory_gateway::WorkspaceMemoryStatus::ResourceExhausted => {
                    KernelStatus::ResourceExhausted
                }
                shared::workspace_memory_gateway::WorkspaceMemoryStatus::InvalidRequest => {
                    KernelStatus::InvalidDescriptor
                }
                shared::workspace_memory_gateway::WorkspaceMemoryStatus::Stale => {
                    KernelStatus::StalePermit
                }
                shared::workspace_memory_gateway::WorkspaceMemoryStatus::Conflict => {
                    KernelStatus::AlreadyCompleted
                }
                shared::workspace_memory_gateway::WorkspaceMemoryStatus::WrongState => {
                    // The local source was Committed and unlocked. HS disagreement is not an
                    // ordinary uncommitted user page (reported as WrongState before exchange).
                    KernelStatus::OperationDenied
                }
                _ => KernelStatus::ProviderDead,
            },
        })?;
    let resolved = resident.bind_anonymous_backing(receipt)?;
    // The HS receipt consumed the first projection. Re-read the same retained journal after
    // binding; any failure leaves the Live backing and dormant leaf available for exact retry.
    let committed = control.committed_anonymous_page(
        lifecycle,
        resident,
        generation,
        start,
        context.fault_page_gva,
        |active| ledger.validate_active_memory_control(active),
    )?;
    let outcome = lifecycle.reply_anonymous_fault_install(
        unsafe { &mut *FormalRuntime::fault_ptr(runtime) },
        resident,
        execution.process(),
        start,
        context,
        &committed,
        resolved,
        |thread, outcome| {
            assert_eq!(thread, context.thread);
            assert_eq!(outcome, crate::fault::FaultReplyOutcome::Installed);
            unsafe { &mut *publication }.commit_formal_fault_resume(&context);
        },
    )?;
    assert_eq!(outcome, crate::fault::FaultReplyOutcome::Installed);
    Ok(TrapResultWords {
        words: [KernelStatus::Success as u64, 1, 0, 0],
    })
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_mm_fault_capability(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let result =
        if request.control.operation() == shared::kernel_abi::ENDPOINT_OPERATION_FAULT_RECEIVE {
            unsafe { formal_receive_fault(runtime, publication, execution, request) }
        } else {
            match unsafe { formal_read_fault_reply(runtime, publication, execution, request) } {
                Err(status) => Err(status),
                Ok((endpoint, reply, context, start)) => {
                    if reply.action != shared::fault_ipc::FaultReplyAction::InstallAnonymous {
                        return unsafe {
                            formal_handle_fault_terminal(
                                runtime,
                                publication,
                                execution,
                                frame,
                                continuation,
                                endpoint,
                                reply,
                            )
                        };
                    }
                    #[cfg(feature = "c4-memory-import")]
                    {
                        unsafe {
                            formal_install_anonymous_fault(
                                runtime,
                                publication,
                                execution,
                                context,
                                start,
                            )
                        }
                    }
                    #[cfg(not(feature = "c4-memory-import"))]
                    {
                        let _ = (context, start);
                        Err(KernelStatus::UnsupportedOperation)
                    }
                }
            }
        };
    return_formal_reply(
        runtime,
        execution,
        frame,
        continuation,
        result.unwrap_or_else(formal_trap_failure),
    );
}

#[cfg(target_arch = "riscv64")]
fn fault_terminal_result(outcome: crate::fault::FaultReplyOutcome) -> TrapResultWords {
    use crate::fault::{FaultFailReason, FaultReplyOutcome, MemoryViolationReason};
    let (outcome, detail) = match outcome {
        FaultReplyOutcome::Rejected(MemoryViolationReason::PagerRejected) => (2, 0),
        FaultReplyOutcome::Failed(FaultFailReason::BackingUnavailable) => (3, 1),
        FaultReplyOutcome::Failed(FaultFailReason::IntegrityViolation) => (3, 2),
        FaultReplyOutcome::Cancelled => (4, 0),
        _ => formal_runtime_stop(),
    };
    TrapResultWords {
        words: [KernelStatus::Success as u64, outcome, detail, 0],
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_fault_terminal(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    endpoint: ObjectRef,
    request: shared::fault_ipc::FaultReplyRequest,
) -> ! {
    let terminal = unsafe { &*FormalRuntime::fault_ptr(runtime) }
        .preflight_fault_terminal(execution.process(), endpoint, request)
        .unwrap_or_else(|status| {
            return_formal_reply(
                runtime,
                execution,
                frame,
                continuation,
                formal_trap_failure(status),
            )
        });
    let context = *terminal.context();
    let now = unsafe { FormalRuntime::formal_boot_now(runtime) }
        .unwrap_or_else(|_| formal_runtime_stop());
    unsafe {
        formal_validate_fault_target(runtime, publication, execution, endpoint, &context, now)
    }
    .unwrap_or_else(|status| {
        return_formal_reply(
            runtime,
            execution,
            frame,
            continuation,
            formal_trap_failure(status),
        )
    });
    let (is_pm, is_mm) = unsafe { &*FormalRuntime::boot_generation_ptr(runtime) }
        .root_is_pm_or_mm(context.process)
        .unwrap_or_else(|_| formal_runtime_stop());
    if is_mm {
        formal_runtime_stop();
    }
    let status = match context.access {
        crate::fault::AccessKind::Execute => 12,
        crate::fault::AccessKind::Read => 13,
        crate::fault::AccessKind::Write => 15,
    };
    if is_pm {
        return unsafe {
            formal_handle_pager_pm_terminal(
                runtime,
                publication,
                execution,
                frame,
                continuation,
                terminal,
                status,
            )
        };
    }
    let prepared = (|| {
        let endpoints = crate::endpoint::EndpointAuthority::new(
            unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
            unsafe { &mut *FormalRuntime::waits_ptr(runtime) },
        );
        let d90 = crate::boot_start::prepare_ordinary_boot_root_exit_d90(
            unsafe { &*FormalRuntime::boot_generation_ptr(runtime) },
            unsafe { &*FormalRuntime::lifecycle_ptr(runtime) },
            &endpoints,
            unsafe { &*FormalRuntime::fault_ptr(runtime) },
            context.process,
            crate::lifecycle::FORMAL_EXIT_OPERATION,
            crate::lifecycle::TerminationCause::Fault,
            crate::lifecycle::TerminationActor::Kernel,
            status,
        )
        .map_err(|error| match error {
            crate::boot_start::BootRootExitError::AuthorityRejected(status) => status,
            _ => KernelStatus::StalePermit,
        })?;
        let future =
            unsafe { &*publication }.preflight_formal_future_wake_batch(d90.wait_event_batch())?;
        unsafe { FormalRuntime::revalidate_formal_ordinary_boot_root_d90(runtime, &d90) }?;
        unsafe { &*publication }.exact_current_handles(execution)?;
        if !formal_trap_hardware_matches(execution, frame) {
            return Err(KernelStatus::StalePermit);
        }
        Ok((d90, future))
    })();
    let (d90, future) = prepared.unwrap_or_else(|status| {
        return_formal_reply(
            runtime,
            execution,
            frame,
            continuation,
            formal_trap_failure(status),
        )
    });
    let result = fault_terminal_result(terminal.outcome());
    let commit =
        unsafe { FormalRuntime::commit_prevalidated_formal_ordinary_boot_root_d90(runtime, d90) };
    assert_eq!(commit.wakes(), future.wakes());
    unsafe { &*publication }.assert_formal_fault_frozen(&context);
    unsafe { &mut *FormalRuntime::fault_ptr(runtime) }.commit_fault_terminal_after_freeze(terminal);
    unsafe { &mut *publication }.commit_formal_future_wake_batch(
        unsafe { &mut *FormalRuntime::waits_ptr(runtime) },
        future,
    );
    // The target's original D90 is complete. An independent MM remains Active after seed
    // loss; a Foundation loss retains the original Unhealthy terminal-only MM reply route.
    unsafe { FormalRuntime::validate_formal_terminal_source(runtime, execution, true) }
        .unwrap_or_else(|_| formal_runtime_stop());
    let after = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
        .current_formal_execution()
        .unwrap_or_else(|_| formal_runtime_stop());
    return_formal_revalidated_terminal_reply(execution, after, frame, continuation, result);
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_pager_pm_terminal(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    terminal: crate::fault::PreparedFaultTerminal,
    status: u64,
) -> ! {
    let mut storage = MaybeUninit::<PreparedFormalPmTerminal>::uninit();
    let plan = storage.as_mut_ptr();
    if !pm_terminal_plan_within_source_stack(plan as usize, execution.kernel_stack_top()) {
        formal_runtime_stop();
    }
    unsafe {
        FormalRuntime::prepare_formal_fault_pm_termination_into(
            runtime,
            execution,
            terminal.context(),
            status,
            core::ptr::addr_of_mut!((*plan).d90).cast(),
        )
    }
    .unwrap_or_else(|status| {
        return_formal_reply(
            runtime,
            execution,
            frame,
            continuation,
            formal_trap_failure(status),
        )
    });
    let preview = unsafe { (*plan).d90.assume_init_ref() }
        .event_preview()
        .unwrap_or_else(|| formal_runtime_stop());
    unsafe { &*publication }
        .preflight_formal_future_wake_batch_into(preview, unsafe {
            core::ptr::addr_of_mut!((*plan).future_wakes).cast()
        })
        .unwrap_or_else(|_| formal_runtime_stop());
    let source = unsafe { &*publication }
        .preflight_formal_terminal_deschedule(execution)
        .unwrap_or_else(|_| formal_runtime_stop());
    let lifecycle = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
    let mm_start = lifecycle
        .start_fact(execution.process())
        .unwrap_or_else(|_| formal_runtime_stop());
    let old_space = ObjectRef::new(
        HandleType::AddressSpace,
        mm_start.address_space.slot,
        mm_start.address_space.generation,
    )
    .unwrap();
    let switch = lifecycle
        .preflight_address_space_switch(Some(old_space), None, source.virtual_hart)
        .unwrap_or_else(|_| formal_runtime_stop());
    if !formal_trap_hardware_matches(execution, frame) {
        formal_runtime_stop();
    }
    unsafe {
        core::ptr::addr_of_mut!((*plan).publication).write(MaybeUninit::new(source));
        core::ptr::addr_of_mut!((*plan).address_space).write(MaybeUninit::new(switch));
        core::ptr::addr_of_mut!((*plan).fault_terminal).write(Some(terminal));
        formal_pm_terminal_entry(plan)
    }
}

/// Formal production dispatch for the current M1 slice. Every invocation re-derives the exact
/// active-root execution and HandleTable, validates hardware state before and after the
/// synchronous authority operation, commits one canonical reply, then returns only through
/// `formal_restore_leaf`.

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_mm_capability(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    current_route: FormalCurrentRoute,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let mm_armed = matches!(current_route, FormalCurrentRoute::MmArmed);
    if current_route == FormalCurrentRoute::MmActive
        && request.target == shared::system_boot::mm_system_memory_endpoint_handle()
        && matches!(
            request.control.operation(),
            shared::kernel_abi::ENDPOINT_OPERATION_FAULT_RECEIVE
                | shared::kernel_abi::ENDPOINT_OPERATION_FAULT_REPLY
        )
    {
        return unsafe {
            formal_handle_mm_fault_capability(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                request,
            )
        };
    }

    if !mm_armed
        && request.target == shared::system_boot::mm_system_memory_endpoint_handle()
        && request.control.operation() == ENDPOINT_OPERATION_RECEIVE
    {
        return unsafe {
            formal_handle_provider_capability_receive(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                current_route,
                request,
            )
        };
    }
    if !mm_armed
        && request.control.operation() == REPLY_OPERATION_COMMIT
        && request
            .target
            .decode()
            .is_some_and(|parts| parts.kind == HandleType::Reply)
    {
        return unsafe {
            formal_handle_provider_capability_reply(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                current_route,
                request,
            )
        };
    }
    unsafe {
        formal_handle_mm_capability_basic(
            runtime,
            publication,
            execution,
            trapped_frame,
            continuation,
            current_route,
            request,
        )
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_mm_capability_basic(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    current_route: FormalCurrentRoute,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let pm_current = matches!(
        current_route,
        FormalCurrentRoute::Pm | FormalCurrentRoute::PmTerminalOnly
    );
    let mm_current = matches!(
        current_route,
        FormalCurrentRoute::MmArmed | FormalCurrentRoute::MmActive
    );
    let mm_armed = matches!(current_route, FormalCurrentRoute::MmArmed);
    let ordinary_current = matches!(
        current_route,
        FormalCurrentRoute::Ordinary | FormalCurrentRoute::OrdinaryTerminalOnly
    );
    let decoded: Result<_, KernelStatus> =
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request));
    let result = match decoded {
        #[cfg(feature = "c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if mm_current && !mm_armed
                && request.control.operation() == shared::kernel_abi::REPLY_OPERATION_DESCRIBE_CALLER_SOURCE
                && request.target.decode().is_some_and(|part| part.kind == HandleType::Reply) =>
        {
            FormalRuntime::dispatch_formal_reply_caller_source(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure)
        }
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if mm_current&&!mm_armed&&request.target.decode().is_some_and(|p|p.kind==HandleType::ServiceReference)
                &&request.control.operation()==shared::kernel_abi::SERVICE_REFERENCE_OPERATION_RESOLVE_ENVIRONMENT_VIEW=>{
            FormalRuntime::formal_boot_now(runtime).and_then(|now|FormalRuntime::dispatch_formal_service_reference(runtime,execution,request,now)).unwrap_or_else(formal_trap_failure)
        }
        #[cfg(feature="c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if mm_current&&!mm_armed&&request.target.decode().is_some_and(|p|p.kind==HandleType::Reply)
                &&request.control.operation()==shared::kernel_abi::REPLY_OPERATION_DESCRIBE_USER_SCOPE=>{
            FormalRuntime::dispatch_formal_reply_user_scope(runtime,execution,request).unwrap_or_else(formal_trap_failure)
        }
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if mm_current
                && request.target == shared::system_boot::mm_boot_memory_handoff_handle()
                && request.control.operation()
                    == shared::kernel_abi::BOOT_MEMORY_HANDOFF_OPERATION_IMPORT_WINDOW_DESCRIBE =>
        {
            let publication = unsafe { &*publication };
            let table = publication
                .exact_current_handles(execution)
                .unwrap_or_else(|_| formal_runtime_stop());
            unsafe {
                FormalRuntime::dispatch_formal_mm_import_window_describe(
                    runtime, execution, table, request,
                )
            }
        }
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if mm_current
                && request.target == shared::system_boot::mm_boot_clock_handle()
                && request.control.operation() == shared::kernel_abi::CLOCK_OPERATION_NOW =>
        {
            let publication = unsafe { &*publication };
            let table = publication
                .exact_current_handles(execution)
                .unwrap_or_else(|_| formal_runtime_stop());
            unsafe {
                FormalRuntime::dispatch_formal_mm_clock_now(runtime, execution, table, request)
            }
        }
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if ((mm_current
                && request.target == shared::system_boot::mm_process_self_handle())
                || (matches!(current_route, FormalCurrentRoute::Pm)
                    && request.target == shared::system_boot::pm_process_self_handle()))
                && request.control.operation()
                    == shared::kernel_abi::PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER =>
        {
            let lifecycle = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
            match ProductionRuntimeAuthority::prepare_formal_snapshot_control_buffer_source(
                lifecycle,
                execution,
                if mm_current {
                    shared::system_boot::mm_process_self_handle()
                } else {
                    shared::system_boot::pm_process_self_handle()
                },
                request,
            ) {
                Err(status) => formal_trap_failure(status),
                Ok(source) => {
                    let publication = unsafe { &mut *publication };
                    let table = publication
                        .exact_current_handles_mut(execution)
                        .unwrap_or_else(|_| formal_runtime_stop());
                    unsafe {
                        FormalRuntime::dispatch_formal_snapshot_control_buffer(
                            runtime, execution, table, request, source,
                        )
                    }
                }
            }
        }
        #[cfg(feature = "c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if mm_current && !mm_armed
                && request.target == shared::system_boot::mm_memory_control_handle()
                && request.control.operation() == shared::kernel_abi::MEMORY_CONTROL_OPERATION_ORDINARY_CREATOR =>
        {
            match unsafe { FormalRuntime::formal_boot_now(runtime) } {
                Ok(now) => unsafe { ProductionRuntimeAuthority::dispatch_ordinary_creator_memory_control(runtime, execution, request, now) },
                Err(status) => formal_trap_failure(status),
            }
        }
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if mm_current && !mm_armed
                && request.target.decode().is_some_and(|p|p.kind==HandleType::Buffer)
                && request.control.operation() == shared::kernel_abi::BUFFER_OPERATION_READ_CONTROL =>
        {
            let table = unsafe { &*publication }.exact_current_handles(execution)
                .unwrap_or_else(|_| formal_runtime_stop());
            unsafe { FormalRuntime::dispatch_formal_buffer_control_read(runtime, execution, table, request) }
                .unwrap_or_else(formal_trap_failure)
        }
        #[cfg(feature = "c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if mm_current && !mm_armed
                && request.target.decode().is_some_and(|p| p.kind == HandleType::Buffer)
                && request.control.operation()
                    == shared::kernel_abi::BUFFER_OPERATION_DESCRIBE_LOCAL_WINDOW =>
        {
            let table = unsafe { &*publication }.exact_current_handles(execution)
                .unwrap_or_else(|_| formal_runtime_stop());
            unsafe { FormalRuntime::dispatch_formal_mm_buffer_describe_local_window(
                runtime, execution, table, request,
            ) }
        }
        #[cfg(feature = "c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if mm_current && !mm_armed
                && request.target == shared::system_boot::mm_memory_control_handle()
                && request.control.operation() == shared::kernel_abi::MEMORY_CONTROL_OPERATION_SOURCE_FACTORY =>
        {
            match unsafe { FormalRuntime::formal_boot_now(runtime) } {
                Ok(now) => {
                    let result = unsafe { ProductionRuntimeAuthority::dispatch_source_memory_control(runtime, execution, request, now) };
                    // Import publishes the original local Invocation through the same WaitCore.
                    unsafe { (&mut *publication).project_completed_waits(&mut *FormalRuntime::waits_ptr(runtime)) }
                        .unwrap_or_else(|_| formal_runtime_stop());
                    result
                },
                Err(status) => formal_trap_failure(status),
            }
        }
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if mm_current
                && !mm_armed
                && request.target == shared::system_boot::mm_memory_control_handle()
                && request
                    .target
                    .decode()
                    .is_some_and(|parts| parts.kind == HandleType::MemoryControl)
                && (matches!(
                    request.control.operation(),
                    shared::kernel_abi::MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT
                        | shared::kernel_abi::MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT
                ) || (cfg!(feature = "c4-memory-import")
                    && request.control.operation()
                        == shared::kernel_abi::MEMORY_CONTROL_OPERATION_TRANSACT_ANONYMOUS)) =>
        {
            let now = match unsafe { FormalRuntime::formal_boot_now(runtime) } {
                Ok(now) => now,
                Err(status) => return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                ),
            };
            let publication = unsafe { &*publication };
            let table = publication
                .exact_current_handles(execution)
                .unwrap_or_else(|_| formal_runtime_stop());
            let lifecycle = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
            match lifecycle.start_fact(execution.process()) {
                Ok(fact)
                    if fact.process == execution.process()
                        && fact.context.process == execution.process()
                        && fact.thread == execution.thread() =>
                unsafe {
                    ProductionRuntimeAuthority::dispatch_layout_memory_control(
                        runtime, fact, table, request, now,
                    )
                },
                Ok(_) => formal_trap_failure(KernelStatus::StalePermit),
                Err(status) => formal_trap_failure(status),
            }
        }
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if mm_current
                && !mm_armed
                && request.target == shared::system_boot::mm_memory_control_handle()
                && request
                    .target
                    .decode()
                    .is_some_and(|parts| parts.kind == HandleType::MemoryControl)
                && request.control.operation()
                    == shared::kernel_abi::MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW =>
        {
            let now = match unsafe { FormalRuntime::formal_boot_now(runtime) } {
                Ok(now) => now,
                Err(status) => return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                ),
            };
            let publication = unsafe { &*publication };
            publication
                .exact_current_handles(execution)
                .unwrap_or_else(|_| formal_runtime_stop());
            let lifecycle = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
            match lifecycle.start_fact(execution.process()) {
                Ok(fact)
                    if fact.process == execution.process()
                        && fact.context.process == execution.process()
                        && fact.thread == execution.thread() =>
                unsafe {
                    ProductionRuntimeAuthority::dispatch_dma_memory_control(
                        runtime, fact, request, now,
                    )
                },
                Ok(_) => formal_trap_failure(KernelStatus::StalePermit),
                Err(status) => formal_trap_failure(status),
            }
        }
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if mm_current
                && !mm_armed
                && request.target == shared::system_boot::mm_memory_control_handle()
                && request
                    .target
                    .decode()
                    .is_some_and(|parts| parts.kind == HandleType::MemoryControl)
                && request.control.operation()
                    == shared::kernel_abi::MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW =>
        {
            let now = match unsafe { FormalRuntime::formal_boot_now(runtime) } {
                Ok(now) => now,
                Err(status) => return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                ),
            };
            let publication = unsafe { &*publication };
            publication
                .exact_current_handles(execution)
                .unwrap_or_else(|_| formal_runtime_stop());
            let lifecycle = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
            match lifecycle.start_fact(execution.process()) {
                Ok(fact)
                    if fact.process == execution.process()
                        && fact.context.process == execution.process()
                        && fact.thread == execution.thread() =>
                unsafe {
                    ProductionRuntimeAuthority::dispatch_bulk_memory_control(
                        runtime, fact, request, now,
                    )
                },
                Ok(_) => formal_trap_failure(KernelStatus::StalePermit),
                Err(status) => formal_trap_failure(status),
            }
        }
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if (mm_current || matches!(current_route, FormalCurrentRoute::Pm))
                && request.control.operation() == shared::kernel_abi::META_OPERATION_CLOSE
                && request
                    .target
                    .decode()
                    .is_some_and(|parts| parts.kind == HandleType::Buffer
                        || mm_current && cfg!(feature = "c4-memory-import")
                            && parts.kind == HandleType::AddressSpace) =>
        {
            let publication = unsafe { &mut *publication };
            let table = publication
                .exact_current_handles_mut(execution)
                .unwrap_or_else(|_| formal_runtime_stop());
            unsafe {
                FormalRuntime::dispatch_formal_buffer_close(runtime, execution, table, request)
            }
            .unwrap_or_else(formal_trap_failure)
        }
        #[cfg(feature = "c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if mm_current && !mm_armed
                && request.target.decode().is_some_and(|parts| parts.kind == HandleType::Source) =>
        {
            unsafe { dispatch_formal_source(runtime, publication, execution, request) }
                .unwrap_or_else(formal_trap_failure)
        }
        _ => formal_trap_failure(KernelStatus::UnsupportedOperation),
    };
    return_formal_reply(runtime, execution, trapped_frame, continuation, result)
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_provider_receive_path(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    current_route: FormalCurrentRoute,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let pm_current = matches!(
        current_route,
        FormalCurrentRoute::Pm | FormalCurrentRoute::PmTerminalOnly
    );
    let mm_current = matches!(
        current_route,
        FormalCurrentRoute::MmArmed | FormalCurrentRoute::MmActive
    );
    let mm_armed = matches!(current_route, FormalCurrentRoute::MmArmed);
    let ordinary_current = matches!(
        current_route,
        FormalCurrentRoute::Ordinary | FormalCurrentRoute::OrdinaryTerminalOnly
    );
    let decoded: Result<_, KernelStatus> =
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request));
    let result = match decoded {
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if ((mm_current && !mm_armed)
                || matches!(current_route, FormalCurrentRoute::Ordinary | FormalCurrentRoute::Dynamic)
                || (cfg!(feature = "c4-memory-import") && matches!(current_route, FormalCurrentRoute::Pm)))
                && request.control.operation() == ENDPOINT_OPERATION_RECEIVE =>
        {
            let scratch = formal_provider_receive_scratch_ptr();
            unsafe { FormalProviderReceiveScratch::claim_writing(scratch) };
            let prepared_slot = unsafe {
                core::ptr::addr_of_mut!((*scratch).prepared)
                    .cast::<PreparedFormalActiveProviderReceive>()
            };
            if let Err(status) = unsafe {
                FormalRuntime::preflight_formal_active_provider_receive_into(
                    runtime,
                    execution,
                    request,
                    prepared_slot,
                )
            } {
                unsafe { FormalProviderReceiveScratch::empty(scratch) };
                return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                );
            }
            if let Err(status) = unsafe {
                FormalRuntime::prepare_formal_provider_receive_bulk_terminal_in_place(
                    runtime,
                    prepared_slot,
                )
            } {
                unsafe {
                    FormalRuntime::abort_formal_active_provider_receive_in_place(
                        runtime,
                        prepared_slot,
                    );
                    FormalProviderReceiveScratch::empty(scratch);
                }
                return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                );
            }
            let prepared = unsafe { &*prepared_slot };
            let future_slot = unsafe {
                core::ptr::addr_of_mut!((*scratch).future_wakes)
                    .cast::<PreparedFormalFutureWakeBatch>()
            };
            if let Err(status) = unsafe {
                if let Some(preview) = prepared.bulk_terminal_wait_preview() {
                    (&*publication).preflight_formal_future_wake_batch_into(preview, future_slot)
                } else {
                    (&*publication).preflight_formal_future_wake_batch_into(
                        prepared.wait_preview(),
                        future_slot,
                    )
                }
            } {
                unsafe {
                    FormalRuntime::abort_formal_active_provider_receive_in_place(
                        runtime,
                        prepared_slot,
                    );
                    FormalProviderReceiveScratch::empty(scratch);
                }
                return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                );
            }
            let future = unsafe { &*future_slot };
            let delivered = matches!(
                prepared.outcome(),
                crate::ipc_core::PreparedBoundedReceiveOutcome::Delivered { .. }
            );
            let permit = if delivered {
                let lifecycle = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
                match lifecycle.prepare_current_user_range(
                    prepared.local_va(),
                    prepared.encoded_len(),
                    crate::lifecycle::CurrentUserAccess::Write,
                ) {
                    Ok(permit) => Some(permit),
                    Err(status) => {
                        unsafe {
                            FormalRuntime::abort_formal_active_provider_receive_in_place(
                                runtime,
                                prepared_slot,
                            );
                            FormalProviderReceiveScratch::empty(scratch);
                        }
                        return_formal_reply(
                            runtime,
                            execution,
                            trapped_frame,
                            continuation,
                            formal_trap_failure(status),
                        );
                    }
                }
            } else {
                None
            };
            if let Some(permit) = permit.as_ref() {
                if let Err(status) = prepared.validate_write_permit(execution, permit) {
                    unsafe {
                        FormalRuntime::abort_formal_active_provider_receive_in_place(
                            runtime,
                            prepared_slot,
                        );
                        FormalProviderReceiveScratch::empty(scratch);
                    }
                    return_formal_reply(
                        runtime,
                        execution,
                        trapped_frame,
                        continuation,
                        formal_trap_failure(status),
                    );
                }
                if let Err(status) = write_formal_received_invocation_precommit(
                    permit,
                    prepared
                        .encoded_envelope()
                        .unwrap_or_else(|| formal_runtime_stop()),
                ) {
                    unsafe {
                        FormalRuntime::abort_formal_active_provider_receive_in_place(
                            runtime,
                            prepared_slot,
                        );
                        FormalProviderReceiveScratch::empty(scratch);
                    }
                    return_formal_reply(
                        runtime,
                        execution,
                        trapped_frame,
                        continuation,
                        formal_trap_failure(status),
                    );
                }
            }
            let publication = unsafe { &mut *publication };
            let table = match publication.exact_current_handles_mut(execution) {
                Ok(table) => table,
                Err(status) => {
                    unsafe {
                        FormalRuntime::abort_formal_active_provider_receive_in_place(
                            runtime,
                            prepared_slot,
                        );
                        FormalProviderReceiveScratch::empty(scratch);
                    }
                    return_formal_reply(
                        runtime,
                        execution,
                        trapped_frame,
                        continuation,
                        formal_trap_failure(status),
                    );
                }
            };
            if let Err(status) = unsafe {
                FormalRuntime::revalidate_formal_active_provider_receive(
                    runtime, execution, table, prepared,
                )
            } {
                unsafe {
                    FormalRuntime::abort_formal_active_provider_receive_in_place(
                        runtime,
                        prepared_slot,
                    );
                    FormalProviderReceiveScratch::empty(scratch);
                }
                return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                );
            }
            let result_slot = unsafe {
                core::ptr::addr_of_mut!((*scratch).result)
                    .cast::<crate::ipc_core::BoundedReceiveCommitOutcome<PRODUCTION_THREAD_SLOTS>>()
            };
            unsafe {
                FormalRuntime::commit_formal_active_provider_receive_in_place(
                    runtime,
                    execution,
                    table,
                    prepared_slot,
                    result_slot,
                )
            };
            let committed = unsafe { &*result_slot };
            if committed.wakes() != future.wakes() {
                formal_runtime_stop();
            }
            // Readiness preemption is decided entirely before the wake commit.  The switch
            // itself only happens after the user copyout and the source reply below, both of
            // which must stay in the source address space.
            let preemption = unsafe {
                preflight_formal_readiness_preemption(runtime, publication, execution, future)
            };
            let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
            unsafe {
                (&mut *publication)
                    .commit_formal_future_wake_batch_in_place(waits, &mut *future_slot);
            }
            if committed.delivered() {
                // The host-only `ReceiveResult::Delivered` projection is deliberately avoided:
                // formal transport consumes this compact outcome directly from scratch.
                let reply = committed.reply();
                let envelope_bytes = committed.envelope_bytes();
                crate::uaccess::copy_to_current_user_part(
                    permit.as_ref().unwrap_or_else(|| formal_runtime_stop()),
                    0,
                    &RECEIVED_INVOCATION_ENVELOPE_REVISION.to_le_bytes(),
                )
                .unwrap_or_else(|_| formal_runtime_stop());
                unsafe { FormalProviderReceiveScratch::empty(scratch) };
                return_formal_reply_with_readiness_preemption(
                    runtime,
                    publication,
                    execution,
                    trapped_frame,
                    continuation,
                    TrapResultWords {
                        words: [
                            KernelStatus::Success as u64,
                            reply.raw(),
                            envelope_bytes as u64,
                            0,
                        ],
                    },
                    preemption,
                )
            } else {
                // The host-only `ReceiveResult::WouldBlock` projection is likewise not built in
                // the formal route; only its status is transported after wake publication.
                unsafe { FormalProviderReceiveScratch::empty(scratch) };
                return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(KernelStatus::WouldBlock),
                )
            }
        }
        _ => formal_trap_failure(KernelStatus::UnsupportedOperation),
    };
    return_formal_reply(runtime, execution, trapped_frame, continuation, result)
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_provider_capability_receive(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    current_route: FormalCurrentRoute,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    unsafe {
        formal_provider_receive_path(
            runtime,
            publication,
            execution,
            trapped_frame,
            continuation,
            current_route,
            request,
        )
    }
}

#[cfg(target_arch = "riscv64")]
unsafe fn abort_formal_provider_reply(
    runtime: *mut FormalRuntime,
    scratch: *mut FormalProviderReplyScratch,
    prepared: *mut PreparedFormalActiveProviderReply,
    peer_reply: bool,
) {
    if !peer_reply {
        unsafe { FormalRuntime::abort_formal_active_provider_reply_in_place(runtime, prepared) };
    }
    unsafe { FormalProviderReplyScratch::empty(scratch) };
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_provider_capability_reply(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    current_route: FormalCurrentRoute,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let mm_current = matches!(
        current_route,
        FormalCurrentRoute::MmArmed | FormalCurrentRoute::MmActive
    );
    let mm_armed = matches!(current_route, FormalCurrentRoute::MmArmed);
    let active_provider =
        (mm_current && !mm_armed) || matches!(current_route, FormalCurrentRoute::Ordinary | FormalCurrentRoute::Dynamic)
            || (cfg!(feature = "c4-memory-import") && matches!(current_route, FormalCurrentRoute::Pm));
    if !active_provider
        || request.control.operation() != REPLY_OPERATION_COMMIT
        || !request
            .target
            .decode()
            .is_some_and(|parts| parts.kind == HandleType::Reply)
    {
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(KernelStatus::UnsupportedOperation),
        );
    }

    let scratch = formal_provider_reply_scratch_ptr();
    unsafe { FormalProviderReplyScratch::claim_writing(scratch) };
    let prepared_slot = unsafe {
        core::ptr::addr_of_mut!((*scratch).prepared).cast::<PreparedFormalActiveProviderReply>()
    };
    #[cfg(feature = "formal-m1")]
    let peer_slot = unsafe {
        core::ptr::addr_of_mut!((*scratch).prepared).cast::<PreparedPeerReply<PRODUCTION_THREAD_SLOTS>>()
    };
    #[cfg(feature = "formal-m1")]
    let peer_reply = match unsafe {
        FormalRuntime::preflight_formal_peer_reply_into(runtime, execution, request, peer_slot)
    } {
        Ok(peer_reply) => peer_reply,
        Err(status) => {
            unsafe { FormalProviderReplyScratch::empty(scratch) };
            return_formal_reply(
                runtime, execution, trapped_frame, continuation, formal_trap_failure(status),
            );
        }
    };
    #[cfg(not(feature = "formal-m1"))]
    let peer_reply = false;
    if !peer_reply {
        if let Err(status) = unsafe {
            FormalRuntime::preflight_formal_active_provider_reply_into(
                runtime, execution, request, prepared_slot,
            )
        } {
            unsafe { FormalProviderReplyScratch::empty(scratch) };
            return_formal_reply(
                runtime, execution, trapped_frame, continuation, formal_trap_failure(status),
            );
        }
    }

    if !peer_reply {
        if let Err(status) = unsafe {
            FormalRuntime::prepare_formal_provider_reply_bulk_terminal_in_place(runtime, prepared_slot)
        } {
            unsafe { abort_formal_provider_reply(runtime, scratch, prepared_slot, peer_reply) };
            return_formal_reply(
                runtime, execution, trapped_frame, continuation, formal_trap_failure(status),
            );
        }
    }

    #[cfg(feature = "formal-m1")]
    let terminal_won = if peer_reply {
        unsafe { &*peer_slot }.terminal_won()
    } else {
        unsafe { &*prepared_slot }.terminal_won()
    };
    #[cfg(not(feature = "formal-m1"))]
    let terminal_won = unsafe { &*prepared_slot }.terminal_won();
    let future_slot = unsafe {
        core::ptr::addr_of_mut!((*scratch).future_wakes).cast::<PreparedFormalFutureWakeBatch>()
    };
    #[cfg(feature = "formal-m1")]
    let preview = if peer_reply {
        unsafe { &*peer_slot }.terminal_wait_preview()
    } else {
        unsafe { &*prepared_slot }.terminal_wait_preview()
    };
    #[cfg(not(feature = "formal-m1"))]
    let preview = unsafe { &*prepared_slot }.terminal_wait_preview();
    if let Some(preview) = preview {
        if let Err(status) =
            unsafe { &*publication }.preflight_formal_future_wake_batch_into(preview, future_slot)
        {
            unsafe { abort_formal_provider_reply(runtime, scratch, prepared_slot, peer_reply) };
            return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            );
        }
    } else if terminal_won {
        formal_runtime_stop();
    }

    let current = unsafe { FormalRuntime::validate_formal_current_execution(runtime, execution) };
    let current_is_exact = current.as_ref().is_ok_and(|current| {
        current.process() == execution.process()
            && current.thread() == execution.thread()
            && current.address_space_satp() == execution.address_space_satp()
            && current.frame() == execution.frame()
            && current.kernel_stack_top() == execution.kernel_stack_top()
            && formal_trap_hardware_matches(current, trapped_frame)
            && unsafe { &*publication }
                .exact_current_handles(current)
                .is_ok()
    });
    if !current_is_exact {
        unsafe { abort_formal_provider_reply(runtime, scratch, prepared_slot, peer_reply) };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(KernelStatus::StalePermit),
        );
    }

    #[cfg(feature = "formal-m1")]
    let revalidated = if peer_reply {
        unsafe { FormalRuntime::revalidate_formal_peer_reply(runtime, execution, &*peer_slot) }
    } else {
        unsafe { FormalRuntime::revalidate_formal_active_provider_reply(runtime, execution, &*prepared_slot) }
    };
    #[cfg(not(feature = "formal-m1"))]
    let revalidated = unsafe {
        FormalRuntime::revalidate_formal_active_provider_reply(runtime, execution, &*prepared_slot)
    };
    if let Err(status) = revalidated {
        unsafe { abort_formal_provider_reply(runtime, scratch, prepared_slot, peer_reply) };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }

    let result_slot = unsafe {
        core::ptr::addr_of_mut!((*scratch).result).cast::<ReplyCommit<PRODUCTION_THREAD_SLOTS>>()
    };
    #[cfg(feature = "formal-m1")]
    if peer_reply {
        unsafe {
            FormalRuntime::commit_formal_peer_reply_in_place(
                runtime, execution, peer_slot, result_slot,
            )
        };
    } else {
        unsafe {
            FormalRuntime::commit_formal_active_provider_reply_in_place(
                runtime, prepared_slot, result_slot,
            )
        };
    }
    #[cfg(not(feature = "formal-m1"))]
    unsafe {
        FormalRuntime::commit_formal_active_provider_reply_in_place(
            runtime, prepared_slot, result_slot,
        )
    };
    let committed = unsafe { &*result_slot };
    if terminal_won {
        if committed.wakes != *unsafe { &*future_slot }.wakes() {
            formal_runtime_stop();
        }
    } else if !committed.wakes.as_slice().is_empty() {
        formal_runtime_stop();
    }
    // Readiness preemption is decided entirely before the source reply write and the wake
    // commit; only a terminal-won reply commits a future wake batch on this edge, so every
    // other reply keeps the exact previous restore-to-caller behavior.
    let preemption = if terminal_won {
        unsafe {
            preflight_formal_readiness_preemption(runtime, publication, execution, unsafe {
                &*future_slot
            })
        }
    } else {
        None
    };

    let current_frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
    commit_formal_trap_reply(
        current_frame,
        continuation,
        TrapResultWords {
            words: [committed.native_reply_status() as u64, 0, 0, 0],
        },
    );
    if terminal_won {
        let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
        unsafe { &mut *publication }
            .commit_formal_future_wake_batch_in_place(waits, unsafe { &mut *future_slot });
    }

    let after = unsafe { FormalRuntime::validate_formal_current_execution(runtime, execution) }
        .unwrap_or_else(|_| formal_runtime_stop());
    if after.process() != execution.process()
        || after.thread() != execution.thread()
        || after.address_space_satp() != execution.address_space_satp()
        || after.frame() != execution.frame()
        || after.kernel_stack_top() != execution.kernel_stack_top()
        || !formal_trap_hardware_matches(&after, trapped_frame)
        || unsafe { &*publication }
            .exact_current_handles(&after)
            .is_err()
    {
        formal_runtime_stop();
    }
    unsafe { FormalProviderReplyScratch::empty(scratch) };
    if let Some((publication_token, active_token)) = preemption {
        unsafe {
            commit_formal_readiness_preemption(
                runtime,
                publication,
                publication_token,
                active_token,
            )
        }
    }
    unsafe { formal_restore_leaf() }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_ordinary_invocation_cancel(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let scratch = formal_provider_reply_scratch_ptr();
    unsafe { FormalProviderReplyScratch::claim_writing(scratch) };
    let prepared_slot = unsafe {
        core::ptr::addr_of_mut!((*scratch).prepared)
            .cast::<PreparedFormalOrdinaryInvocationCancel>()
    };
    if let Err(status) = unsafe {
        FormalRuntime::preflight_formal_ordinary_invocation_cancel_into(
            runtime,
            execution,
            request,
            prepared_slot,
        )
    } {
        unsafe { FormalProviderReplyScratch::empty(scratch) };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }

    if let Err(status) = unsafe {
        FormalRuntime::prepare_formal_ordinary_cancel_bulk_terminal_in_place(runtime, prepared_slot)
    } {
        unsafe {
            FormalRuntime::abort_formal_ordinary_invocation_cancel_in_place(runtime, prepared_slot);
            FormalProviderReplyScratch::empty(scratch);
        }
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }

    let future_slot = unsafe {
        core::ptr::addr_of_mut!((*scratch).future_wakes).cast::<PreparedFormalFutureWakeBatch>()
    };
    let preview = unsafe { &*prepared_slot }.wait_preview();
    if let Err(status) =
        unsafe { &*publication }.preflight_formal_future_wake_batch_into(preview, future_slot)
    {
        unsafe {
            FormalRuntime::abort_formal_ordinary_invocation_cancel_in_place(runtime, prepared_slot);
            FormalProviderReplyScratch::empty(scratch);
        }
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }

    let current = unsafe { FormalRuntime::validate_formal_current_execution(runtime, execution) };
    let current_is_exact = current.as_ref().is_ok_and(|current| {
        current.process() == execution.process()
            && current.thread() == execution.thread()
            && current.address_space_satp() == execution.address_space_satp()
            && current.frame() == execution.frame()
            && current.kernel_stack_top() == execution.kernel_stack_top()
            && formal_trap_hardware_matches(current, trapped_frame)
            && unsafe { &*publication }
                .exact_current_handles(current)
                .is_ok()
    });
    if !current_is_exact {
        unsafe {
            FormalRuntime::abort_formal_ordinary_invocation_cancel_in_place(runtime, prepared_slot);
            FormalProviderReplyScratch::empty(scratch);
        }
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(KernelStatus::StalePermit),
        );
    }

    if let Err(status) = unsafe {
        FormalRuntime::revalidate_formal_ordinary_invocation_cancel(runtime, unsafe {
            &*prepared_slot
        })
    } {
        unsafe {
            FormalRuntime::abort_formal_ordinary_invocation_cancel_in_place(runtime, prepared_slot);
            FormalProviderReplyScratch::empty(scratch);
        }
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }

    let result_slot = unsafe {
        core::ptr::addr_of_mut!((*scratch).result)
            .cast::<crate::wait::WakeBatch<PRODUCTION_THREAD_SLOTS>>()
    };
    unsafe {
        FormalRuntime::commit_formal_ordinary_invocation_cancel_in_place(
            runtime,
            prepared_slot,
            result_slot,
        )
    };
    let committed = unsafe { &*result_slot };
    if committed != unsafe { &*future_slot }.wakes() {
        formal_runtime_stop();
    }

    let current_frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
    commit_formal_trap_reply(
        current_frame,
        continuation,
        TrapResultWords {
            words: [KernelStatus::Success as u64, 0, 0, 0],
        },
    );
    let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
    unsafe { &mut *publication }
        .commit_formal_future_wake_batch_in_place(waits, unsafe { &mut *future_slot });

    let after = unsafe { FormalRuntime::validate_formal_current_execution(runtime, execution) }
        .unwrap_or_else(|_| formal_runtime_stop());
    if after.process() != execution.process()
        || after.thread() != execution.thread()
        || after.address_space_satp() != execution.address_space_satp()
        || after.frame() != execution.frame()
        || after.kernel_stack_top() != execution.kernel_stack_top()
        || !formal_trap_hardware_matches(&after, trapped_frame)
        || unsafe { &*publication }
            .exact_current_handles(&after)
            .is_err()
    {
        formal_runtime_stop();
    }
    unsafe { FormalProviderReplyScratch::empty(scratch) };
    unsafe { formal_restore_leaf() }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_ordinary_capability(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    current_route: FormalCurrentRoute,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let ordinary_current = matches!(
        current_route,
        FormalCurrentRoute::Ordinary | FormalCurrentRoute::OrdinaryTerminalOnly
    );
    #[cfg(feature = "c4-memory-import")]
    let ordinary_current = ordinary_current || (current_route == FormalCurrentRoute::Dynamic
        && formal_dynamic_request_failure(false,
            Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))).is_none());
    if !ordinary_current {
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(KernelStatus::UnsupportedOperation),
        );
    }
    match (
        request.control.operation(),
        request.target.decode().map(|parts| parts.kind),
    ) {
        #[cfg(feature = "formal-m1")]
        (shared::kernel_abi::SERVICE_REFERENCE_OPERATION_HANDOFF_USER_ADMISSION, Some(HandleType::ServiceReference)) => {
            let result=FormalRuntime::dispatch_formal_user_admission_handoff(runtime,execution,request)
                .unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime,execution,trapped_frame,continuation,result)
        }
        #[cfg(feature = "formal-m1")]
        (shared::kernel_abi::PROCESS_OPERATION_IMPORT_USER_ADMISSION, Some(HandleType::Process)) => {
            let result=FormalRuntime::dispatch_formal_user_admission_import(runtime,execution,request)
                .unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime,execution,trapped_frame,continuation,result)
        }
        (shared::kernel_abi::ENDPOINT_OPERATION_MINT_SERVICE_REFERENCE, Some(HandleType::Endpoint))
        | (_, Some(HandleType::ServiceReference)) => {
            let now = if matches!(request.control.operation(), shared::kernel_abi::META_OPERATION_CLOSE
                | shared::kernel_abi::SERVICE_REFERENCE_OPERATION_REVOKE) {
                Ok(security::Deadline::new(0, 0))
            } else { FormalRuntime::formal_boot_now(runtime) };
            let result = now.and_then(|now|
                FormalRuntime::dispatch_formal_service_reference(runtime, execution, request, now))
                .unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        (shared::kernel_abi::META_OPERATION_DUPLICATE | shared::kernel_abi::META_OPERATION_RESTRICT
            | shared::kernel_abi::META_OPERATION_CLOSE, Some(HandleType::Endpoint)) => {
            let result = FormalRuntime::formal_boot_now(runtime).and_then(|now|
                FormalRuntime::dispatch_formal_endpoint_meta(runtime, execution, request, now))
                .unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        #[cfg(feature = "formal-m1")]
        (shared::kernel_abi::PROCESS_OPERATION_BOOT_CHECKPOINT, Some(HandleType::Process)) => {
            let result = FormalRuntime::dispatch_formal_boot_checkpoint(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        #[cfg(feature = "formal-m1")]
        (shared::kernel_abi::PROCESS_OPERATION_OBSERVE_INTERACTIVE_GATE, Some(HandleType::Process)) => {
            let result = FormalRuntime::dispatch_formal_observe_interactive_gate(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        #[cfg(feature = "formal-m1")]
        (shared::kernel_abi::PROCESS_OPERATION_OBSERVE_NORMAL_WORKSPACE, Some(HandleType::Process)) => {
            let result = FormalRuntime::dispatch_formal_observe_normal_workspace(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        (shared::kernel_abi::PROCESS_OPERATION_CREATE_BYTE_CHANNEL, Some(HandleType::Process)) => {
            let result = FormalRuntime::dispatch_formal_create_byte_channel(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        (_, Some(HandleType::ByteSource | HandleType::ByteSink)) => {
            let result = FormalRuntime::dispatch_formal_byte_io(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure);
            (&mut *publication).project_completed_waits(&mut *FormalRuntime::waits_ptr(runtime))
                .unwrap_or_else(|_| formal_runtime_stop());
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        #[cfg(feature = "c4-memory-import")]
        (shared::kernel_abi::START_PERMIT_OPERATION_CREATE_ENDPOINT, Some(HandleType::StartPermit))
            if current_route == FormalCurrentRoute::Ordinary => {
            let result = FormalRuntime::dispatch_formal_endpoint_birth(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        #[cfg(feature = "c4-memory-import")]
        (shared::kernel_abi::START_PERMIT_OPERATION_CREATE_NAMESPACE, Some(HandleType::StartPermit))
            if current_route == FormalCurrentRoute::Ordinary => {
            let result = FormalRuntime::dispatch_formal_namespace_birth(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        #[cfg(feature = "c4-memory-import")]
        (shared::namespace::DESCRIBE_GRANT | shared::namespace::DESCRIBE_BINDING, Some(HandleType::Namespace))
            if matches!(current_route, FormalCurrentRoute::Ordinary | FormalCurrentRoute::Dynamic) => {
            let result = FormalRuntime::dispatch_formal_namespace_metadata(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        #[cfg(feature = "c4-memory-import")]
        (shared::namespace::READ | shared::namespace::REPORT_HANDOFF | shared::namespace::LAUNCH_NODE
            | shared::namespace::STOP_NODE | shared::namespace::REPORT_NODE_READY
            | shared::namespace::OBSERVE_NODE | shared::namespace::USER_LOOKUP | shared::namespace::USER_LAUNCH | shared::namespace::USER_OBSERVE | shared::namespace::USER_STOP,
            Some(HandleType::Namespace))
            if current_route == FormalCurrentRoute::Dynamic => {
            formal_handle_ordinary_invoke_start(runtime, publication, execution,
                trapped_frame, continuation, request)
        }
        #[cfg(feature = "c4-memory-import")]
        (shared::kernel_abi::META_OPERATION_CLOSE, Some(HandleType::Namespace)) => {
            let result = FormalRuntime::dispatch_formal_namespace_close(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        (_, Some(HandleType::LaunchAuthority)) if matches!(current_route, FormalCurrentRoute::Ordinary) => {
            let result = unsafe { FormalRuntime::dispatch_formal_system_launch_authority(runtime, execution, request) }
                .unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        (
            shared::kernel_abi::PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
            Some(HandleType::Process),
        ) => unsafe {
            formal_handle_ordinary_snapshot_control_buffer(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                request,
            )
        },
        (ENDPOINT_OPERATION_RECEIVE, Some(HandleType::Endpoint))
            if request.control.mode() == shared::kernel_abi::InvokeMode::Receive =>
        unsafe {
            formal_handle_provider_capability_receive(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                current_route,
                request,
            )
        },
        #[cfg(feature = "c4-memory-import")]
        (shared::kernel_abi::REPLY_OPERATION_DESCRIBE_USER_SCOPE, Some(HandleType::Reply)) => {
            let result=FormalRuntime::dispatch_formal_reply_user_scope(runtime,execution,request).unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime,execution,trapped_frame,continuation,result)
        },
        #[cfg(feature="c4-memory-import")]
        (shared::kernel_abi::REPLY_OPERATION_DESCRIBE_CALLER_SOURCE, Some(HandleType::Reply)) => {
            let result = FormalRuntime::dispatch_formal_reply_caller_source(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        },
        (REPLY_OPERATION_COMMIT, Some(HandleType::Reply)) => unsafe {
            formal_handle_provider_capability_reply(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                current_route,
                request,
            )
        },
        (_, Some(HandleType::Endpoint))
            if request.control.mode() == shared::kernel_abi::InvokeMode::Start =>
        unsafe {
            formal_handle_ordinary_invoke_start(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                request,
            )
        },
        (shared::kernel_abi::INVOCATION_OPERATION_CANCEL, Some(HandleType::Invocation)) => unsafe {
            formal_handle_ordinary_invocation_cancel(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                request,
            )
        },
        (shared::kernel_abi::INVOCATION_OPERATION_TAKE_RESULT, Some(HandleType::Invocation)) => unsafe {
            formal_handle_ordinary_invocation_take_result(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                request,
            )
        },
        (shared::kernel_abi::META_OPERATION_CLOSE, Some(HandleType::Invocation)) => unsafe {
            formal_handle_ordinary_invocation_close(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                request,
            )
        },
        (shared::kernel_abi::BUFFER_OPERATION_DESCRIBE_LOCAL_WINDOW | shared::kernel_abi::BUFFER_OPERATION_READ_CONTROL, Some(HandleType::Buffer)) => unsafe {
            formal_handle_ordinary_buffer_describe_local_window(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                request,
            )
        },
        #[cfg(feature = "c4-memory-import")]
        (shared::kernel_abi::META_OPERATION_CLOSE, Some(HandleType::AddressSpace)) => unsafe {
            formal_handle_ordinary_buffer_close(
                runtime, publication, execution, trapped_frame, continuation, request,
            )
        },
        (shared::kernel_abi::META_OPERATION_CLOSE, Some(HandleType::Buffer)) => unsafe {
            formal_handle_ordinary_buffer_close(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                request,
            )
        },
        #[cfg(feature = "c4-memory-import")]
        (_, Some(HandleType::Source)) => unsafe {
            formal_handle_ordinary_source(
                runtime, publication, execution, trapped_frame, continuation, request,
            )
        },
        (shared::kernel_abi::CLOCK_OPERATION_NOW, Some(HandleType::Clock)) => unsafe {
            formal_handle_ordinary_clock_now(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                request,
            )
        },
        (_, Some(HandleType::AuditStream)) => unsafe {
            formal_handle_audit_stream(runtime, execution, trapped_frame, continuation, request)
        },
        (
            shared::kernel_abi::PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT,
            Some(HandleType::Process),
        ) => unsafe {
            formal_handle_ordinary_describe_boot_context(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                request,
            )
        },
        (_, Some(HandleType::Device)) => unsafe {
            formal_handle_ordinary_device_request(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                request,
            )
        },
        _ => return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(KernelStatus::UnsupportedOperation),
        ),
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_audit_stream(
    runtime: *mut FormalRuntime,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let result =
        match unsafe { FormalRuntime::dispatch_formal_audit_stream(runtime, execution, request) } {
            Ok([a1, a2, a3]) => TrapResultWords {
                words: [KernelStatus::Success as u64, a1, a2, a3],
            },
            Err(status) => formal_trap_failure(status),
        };
    return_formal_reply(runtime, execution, trapped_frame, continuation, result)
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_ordinary_snapshot_control_buffer(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let lifecycle = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
    #[cfg(feature = "c4-memory-import")]
    let target_result = FormalRuntime::formal_content_snapshot_target(runtime, execution, request);
    #[cfg(not(feature = "c4-memory-import"))]
    let target_result = FormalRuntime::rebind_formal_current_ordinary_root(runtime, execution)
        .map(|(_, _, target)| target);
    let expected_target =
        match target_result {
            Ok(expected_target) => expected_target,
            Err(status) => {
                return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                );
            }
        };
    let result = match ProductionRuntimeAuthority::prepare_formal_snapshot_control_buffer_source(
        lifecycle,
        execution,
        expected_target,
        request,
    ) {
        Err(status) => formal_trap_failure(status),
        Ok(source) => {
            let publication = unsafe { &mut *publication };
            let table = publication
                .exact_current_handles_mut(execution)
                .unwrap_or_else(|_| formal_runtime_stop());
            unsafe {
                FormalRuntime::dispatch_formal_snapshot_control_buffer(
                    runtime, execution, table, request, source,
                )
            }
        }
    };
    return_formal_reply(runtime, execution, trapped_frame, continuation, result)
}

/// The unsuccessful Start owns no Invocation. Reuse its same-trap scratch for the generation
/// consequence, and preflight every scheduler wake before publishing the first failure.
#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_audit_capacity_failure(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    failure: crate::invocation::AuditCapacityFailure,
) -> ! {
    let scratch = formal_mm_start_scratch_ptr();
    let prepared = unsafe { core::ptr::addr_of_mut!((*scratch).prepared) }
        .cast::<crate::boot_generation_ledger::PreparedBootAuditCapacityFailure<
        PRODUCTION_THREAD_SLOTS,
    >>();
    let future = unsafe { core::ptr::addr_of_mut!((*scratch).future_wakes) }
        .cast::<PreparedFormalFutureWakeBatch>();
    let ledger = unsafe { FormalRuntime::boot_generation_ptr(runtime) };
    let waits = unsafe { FormalRuntime::waits_ptr(runtime) };
    let admission = (|| -> Result<(), KernelStatus> {
        unsafe {
            FormalRuntime::revalidate_formal_audit_capacity_failure(runtime, execution, &failure)
        }?;
        unsafe { &*ledger }
            .preflight_audit_capacity_failure_with_wait_into(failure, unsafe { &*waits }, prepared)
            .map_err(|_| KernelStatus::StalePermit)?;
        unsafe { &*publication }.preflight_formal_future_wake_batch_into(
            unsafe { &*prepared }.wait_preview(),
            future,
        )?;
        unsafe {
            FormalRuntime::revalidate_formal_audit_capacity_failure(runtime, execution, &failure)
        }?;
        if !formal_trap_hardware_matches(execution, trapped_frame)
            || unsafe { &*publication }
                .exact_current_handles(execution)
                .is_err()
        {
            return Err(KernelStatus::StalePermit);
        }
        unsafe { &*ledger }
            .revalidate_audit_capacity_failure_commit(unsafe { &*prepared }, unsafe { &*waits })
            .map_err(|_| KernelStatus::StalePermit)?;
        Ok(())
    })();
    if let Err(status) = admission {
        unsafe { FormalMmStartScratch::empty(scratch) };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    let committed = unsafe { &mut *ledger }
        .commit_audit_capacity_failure_in_place(unsafe { &mut *prepared }, unsafe { &mut *waits });
    let (_, wakes) = committed.into_parts();
    if wakes != *unsafe { &*future }.wakes() {
        formal_runtime_stop();
    }
    unsafe { &mut *publication }
        .commit_formal_future_wake_batch_in_place(unsafe { &mut *waits }, unsafe { &mut *future });
    unsafe { FormalMmStartScratch::empty(scratch) };
    return_formal_ordinary_terminal_reply(
        runtime,
        execution,
        trapped_frame,
        continuation,
        formal_trap_failure(KernelStatus::AuditUnavailable),
    )
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_ordinary_invoke_start(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    #[cfg(feature = "c4-memory-import")]
    match unsafe { FormalRuntime::is_formal_local_workspace_peer_start(runtime, execution, request) } {
        Ok(true) => {
            let current = unsafe { FormalRuntime::validate_formal_current_execution(runtime, execution) };
            let exact = current.as_ref().is_ok_and(|current| {
                current.process() == execution.process()
                    && current.thread() == execution.thread()
                    && current.address_space_satp() == execution.address_space_satp()
                    && current.frame() == execution.frame()
                    && current.kernel_stack_top() == execution.kernel_stack_top()
                    && formal_trap_hardware_matches(current, trapped_frame)
                    && unsafe { &*publication }.exact_current_handles(current).is_ok()
            });
            if !exact {
                return_formal_reply(runtime, execution, trapped_frame, continuation,
                    formal_trap_failure(KernelStatus::StalePermit));
            }
            let result = unsafe {
                FormalRuntime::submit_formal_local_workspace_peer_start(runtime, execution, request)
            };
            return_formal_reply(runtime, execution, trapped_frame, continuation,
                match result {
                    Ok(handle) => TrapResultWords {
                        words: [KernelStatus::Success as u64, handle.raw(), 0, 0],
                    },
                    Err(status) => formal_trap_failure(status),
                });
        }
        Ok(false) => {}
        Err(status) => return_formal_reply(runtime, execution, trapped_frame, continuation,
            formal_trap_failure(status)),
    }
    let scratch = formal_mm_start_scratch_ptr();
    unsafe { FormalMmStartScratch::claim_writing(scratch) };
    let prepared_slot = unsafe {
        core::ptr::addr_of_mut!((*scratch).prepared)
            .cast::<crate::production_runtime::PreparedFormalOrdinaryInvokeStart>()
    };
    let mut audit_failure = None;
    if let Err(status) = unsafe {
        FormalRuntime::preflight_formal_ordinary_invoke_start_into(
            runtime,
            execution,
            request,
            &mut audit_failure,
            prepared_slot,
        )
    } {
        if let Some(failure) = audit_failure {
            if status != KernelStatus::AuditUnavailable {
                formal_runtime_stop();
            }
            unsafe {
                formal_handle_audit_capacity_failure(
                    runtime,
                    publication,
                    execution,
                    trapped_frame,
                    continuation,
                    failure,
                )
            }
        }
        unsafe { FormalMmStartScratch::empty(scratch) };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    if let Err(status) = unsafe {
        FormalRuntime::prepare_formal_ordinary_invoke_bulk_publication_in_place(
            runtime,
            prepared_slot,
        )
    } {
        unsafe {
            FormalRuntime::abort_formal_ordinary_invoke_start_in_place(runtime, prepared_slot);
            FormalMmStartScratch::empty(scratch);
        }
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    let future_slot = unsafe {
        core::ptr::addr_of_mut!((*scratch).future_wakes).cast::<PreparedFormalFutureWakeBatch>()
    };
    if let Err(status) = unsafe { &*publication }.preflight_formal_future_wake_batch_into(
        unsafe { &*prepared_slot }.wait_preview(),
        future_slot,
    ) {
        unsafe {
            FormalRuntime::abort_formal_ordinary_invoke_start_in_place(runtime, prepared_slot)
        };
        unsafe { FormalMmStartScratch::empty(scratch) };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    let current = unsafe { FormalRuntime::validate_formal_current_execution(runtime, execution) };
    let current_is_exact = current.as_ref().is_ok_and(|current| {
        current.process() == execution.process()
            && current.thread() == execution.thread()
            && current.address_space_satp() == execution.address_space_satp()
            && current.frame() == execution.frame()
            && current.kernel_stack_top() == execution.kernel_stack_top()
            && formal_trap_hardware_matches(current, trapped_frame)
            && unsafe { &*publication }
                .exact_current_handles(current)
                .is_ok()
    });
    if !current_is_exact {
        unsafe {
            FormalRuntime::abort_formal_ordinary_invoke_start_in_place(runtime, prepared_slot)
        };
        unsafe { FormalMmStartScratch::empty(scratch) };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(KernelStatus::StalePermit),
        );
    }
    if let Err(status) = unsafe {
        FormalRuntime::refresh_formal_ordinary_invoke_start_admission(runtime, unsafe {
            &mut *prepared_slot
        })
    } {
        unsafe {
            FormalRuntime::abort_formal_ordinary_invoke_start_in_place(runtime, prepared_slot)
        };
        unsafe { FormalMmStartScratch::empty(scratch) };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    let result_slot = unsafe {
        core::ptr::addr_of_mut!((*scratch).result)
            .cast::<crate::ipc_core::InvokeStartResult<PRODUCTION_THREAD_SLOTS>>()
    };
    unsafe {
        FormalRuntime::commit_formal_ordinary_invoke_start_in_place(
            runtime,
            prepared_slot,
            result_slot,
        );
    }
    let started = unsafe { &*result_slot };
    let future = unsafe { &*future_slot };
    if started.wakes != *future.wakes() {
        formal_runtime_stop();
    }
    // Readiness preemption is decided entirely before the source reply write and the wake
    // commit; `None` keeps the exact previous restore-to-caller behavior.
    let preemption =
        unsafe { preflight_formal_readiness_preemption(runtime, publication, execution, future) };
    let current_frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
    commit_formal_trap_reply(
        current_frame,
        continuation,
        TrapResultWords {
            words: [KernelStatus::Success as u64, started.invocation.raw(), 0, 0],
        },
    );
    let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
    unsafe { &mut *publication }
        .commit_formal_future_wake_batch_in_place(waits, unsafe { &mut *future_slot });
    let after = unsafe { FormalRuntime::validate_formal_current_execution(runtime, execution) }
        .unwrap_or_else(|_| formal_runtime_stop());
    if after.process() != execution.process()
        || after.thread() != execution.thread()
        || after.address_space_satp() != execution.address_space_satp()
        || after.frame() != execution.frame()
        || after.kernel_stack_top() != execution.kernel_stack_top()
        || !formal_trap_hardware_matches(&after, trapped_frame)
        || unsafe { &*publication }
            .exact_current_handles(&after)
            .is_err()
    {
        formal_runtime_stop();
    }
    unsafe { FormalMmStartScratch::empty(scratch) };
    if let Some((publication_token, active_token)) = preemption {
        unsafe {
            commit_formal_readiness_preemption(
                runtime,
                publication,
                publication_token,
                active_token,
            )
        }
    }
    unsafe { formal_restore_leaf() }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_ordinary_invocation_take_result(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    #[cfg(feature = "formal-m1")]
    match unsafe {
        FormalRuntime::is_formal_local_workspace_peer_invocation(runtime, execution, request.target)
    } {
        Ok(true) => unsafe {
            formal_handle_peer_invocation_take_result(
                runtime, publication, execution, trapped_frame, continuation, request,
            )
        },
        Ok(false) => {}
        Err(status) => return_formal_reply(runtime, execution, trapped_frame, continuation,
            formal_trap_failure(status)),
    }
    let mut storage = MaybeUninit::<
        crate::production_runtime::PreparedFormalOrdinaryInvocationTakeResult,
    >::uninit();
    let prepared_slot = storage.as_mut_ptr();
    if let Err(status) = unsafe {
        FormalRuntime::preflight_formal_ordinary_invocation_take_result_into(
            runtime,
            execution,
            request,
            prepared_slot,
        )
    } {
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    let prepared = unsafe { &*prepared_slot };
    let lifecycle = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
    let permit = match lifecycle.prepare_current_user_range(
        prepared.local_va(),
        prepared.encoded_len(),
        crate::lifecycle::CurrentUserAccess::Write,
    ) {
        Ok(permit) => permit,
        Err(status) => {
            unsafe {
                FormalRuntime::abort_formal_ordinary_invocation_take_result_in_place(
                    runtime,
                    prepared_slot,
                )
            };
            return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            )
        }
    };
    if let Err(status) = prepared.validate_write_permit(execution, &permit) {
        unsafe {
            FormalRuntime::abort_formal_ordinary_invocation_take_result_in_place(
                runtime,
                prepared_slot,
            )
        };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    if let Err(status) = write_formal_invocation_take_result_precommit(&permit, prepared.encoded())
    {
        unsafe {
            FormalRuntime::abort_formal_ordinary_invocation_take_result_in_place(
                runtime,
                prepared_slot,
            )
        };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    let publication = unsafe { &mut *publication };
    let table = match publication.exact_current_handles_mut(execution) {
        Ok(table) => table,
        Err(status) => {
            unsafe {
                FormalRuntime::abort_formal_ordinary_invocation_take_result_in_place(
                    runtime,
                    prepared_slot,
                )
            };
            return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            )
        }
    };
    if let Err(status) = unsafe {
        FormalRuntime::revalidate_formal_ordinary_invocation_take_result(
            runtime, execution, table, prepared,
        )
    } {
        unsafe {
            FormalRuntime::abort_formal_ordinary_invocation_take_result_in_place(
                runtime,
                prepared_slot,
            )
        };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    let encoded_len = unsafe {
        FormalRuntime::commit_formal_ordinary_invocation_take_result_in_place(
            runtime,
            execution,
            table,
            prepared_slot,
        )
    };
    crate::uaccess::copy_to_current_user_part(
        &permit,
        0,
        &INVOCATION_RESULT_ENVELOPE_REVISION.to_le_bytes(),
    )
    .unwrap_or_else(|_| formal_runtime_stop());
    return_formal_reply(
        runtime,
        execution,
        trapped_frame,
        continuation,
        TrapResultWords {
            words: [KernelStatus::Success as u64, encoded_len as u64, 0, 0],
        },
    )
}

#[cfg(all(target_arch = "riscv64", feature = "formal-m1"))]
#[inline(never)]
unsafe fn formal_handle_peer_invocation_take_result(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let prepared = match unsafe {
        FormalRuntime::preflight_formal_peer_take_result(runtime, execution, request)
    } {
        Ok(prepared) => prepared,
        Err(status) => return_formal_reply(runtime, execution, trapped_frame, continuation,
            formal_trap_failure(status)),
    };
    let lifecycle = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
    let permit = match lifecycle.prepare_current_user_range(
        prepared.local_va(), prepared.encoded_len(),
        crate::lifecycle::CurrentUserAccess::Write,
    ) {
        Ok(permit) => permit,
        Err(status) => return_formal_reply(runtime, execution, trapped_frame, continuation,
            formal_trap_failure(status)),
    };
    if let Err(status) = prepared.validate_write_permit(execution, &permit) {
        return_formal_reply(runtime, execution, trapped_frame, continuation,
            formal_trap_failure(status));
    }
    if let Err(status) = write_formal_invocation_take_result_precommit(&permit, prepared.encoded()) {
        return_formal_reply(runtime, execution, trapped_frame, continuation,
            formal_trap_failure(status));
    }
    let table = match unsafe { &mut *publication }.exact_current_handles_mut(execution) {
        Ok(table) => table,
        Err(status) => return_formal_reply(runtime, execution, trapped_frame, continuation,
            formal_trap_failure(status)),
    };
    if let Err(status) = unsafe {
        FormalRuntime::revalidate_formal_peer_take_result(runtime, execution, table, &prepared)
    } {
        return_formal_reply(runtime, execution, trapped_frame, continuation,
            formal_trap_failure(status));
    }
    let encoded_len = unsafe {
        FormalRuntime::commit_formal_peer_take_result(runtime, table, prepared)
    };
    crate::uaccess::copy_to_current_user_part(
        &permit, 0, &INVOCATION_RESULT_ENVELOPE_REVISION.to_le_bytes(),
    ).unwrap_or_else(|_| formal_runtime_stop());
    return_formal_reply(runtime, execution, trapped_frame, continuation,
        TrapResultWords { words: [KernelStatus::Success as u64, encoded_len as u64, 0, 0] })
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_ordinary_invocation_close(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let prepared = match unsafe {
        FormalRuntime::preflight_formal_ordinary_invocation_close(runtime, execution, request)
    } {
        Ok(prepared) => prepared,
        Err(status) => {
            return_formal_ordinary_terminal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            );
        }
    };
    let publication = unsafe { &mut *publication };
    let table = match publication.exact_current_handles_mut(execution) {
        Ok(table) => table,
        Err(status) => {
            unsafe { FormalRuntime::abort_formal_ordinary_invocation_close(runtime, prepared) };
            return_formal_ordinary_terminal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            )
        }
    };
    if let Err(status) = unsafe {
        FormalRuntime::revalidate_formal_ordinary_invocation_close(
            runtime, execution, table, &prepared,
        )
    } {
        unsafe { FormalRuntime::abort_formal_ordinary_invocation_close(runtime, prepared) };
        return_formal_ordinary_terminal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    unsafe {
        FormalRuntime::commit_formal_ordinary_invocation_close(runtime, execution, table, prepared)
    };
    return_formal_ordinary_terminal_reply(
        runtime,
        execution,
        trapped_frame,
        continuation,
        TrapResultWords {
            words: [KernelStatus::Success as u64, 0, 0, 0],
        },
    )
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_ordinary_buffer_describe_local_window(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let publication = unsafe { &*publication };
    let table = publication
        .exact_current_handles(execution)
        .unwrap_or_else(|_| formal_runtime_stop());
    let result = if request.control.operation() == shared::kernel_abi::BUFFER_OPERATION_READ_CONTROL {
        #[cfg(feature = "c4-memory-import")]
        let current = unsafe { FormalRuntime::validate_formal_current_content_execution(runtime, execution) };
        #[cfg(not(feature = "c4-memory-import"))]
        let current = unsafe { FormalRuntime::rebind_formal_current_ordinary_root(runtime, execution) }
            .map(|(start, _, _)| start);
        current.and_then(|_| unsafe { FormalRuntime::dispatch_formal_buffer_control_read(runtime, execution, table, request) })
            .unwrap_or_else(formal_trap_failure)
    } else {
        unsafe { FormalRuntime::dispatch_formal_ordinary_buffer_describe_local_window(
            runtime, execution, table, request,
        ) }
    };
    return_formal_reply(runtime, execution, trapped_frame, continuation, result)
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_ordinary_buffer_close(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    #[cfg(feature = "c4-memory-import")]
    let current = unsafe { FormalRuntime::validate_formal_current_content_execution(runtime, execution) };
    #[cfg(not(feature = "c4-memory-import"))]
    let current = unsafe { FormalRuntime::rebind_formal_current_ordinary_root(runtime, execution) }
        .map(|(start, _, _)| start);
    let result =
        match current {
            Ok(_) => {
                let publication = unsafe { &mut *publication };
                let table = publication
                    .exact_current_handles_mut(execution)
                    .unwrap_or_else(|_| formal_runtime_stop());
                unsafe {
                    FormalRuntime::dispatch_formal_buffer_close(runtime, execution, table, request)
                }
                .unwrap_or_else(formal_trap_failure)
            }
            Err(status) => formal_trap_failure(status),
        };
    return_formal_reply(runtime, execution, trapped_frame, continuation, result)
}

/// One Source route with the table borrow selected by the operation's actual effects.
#[cfg(all(target_arch = "riscv64", feature = "c4-memory-import"))]
unsafe fn dispatch_formal_source(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    request: shared::kernel_abi::CapInvokeRequest,
) -> Result<shared::kernel_abi::TrapResultWords, KernelStatus> {
    if matches!(request.control.operation(), shared::sealed_object::SOURCE_OPERATION_READ_OBSERVATION
        | shared::sealed_object::SOURCE_OPERATION_READ_CONTENT) {
        let table = unsafe { &*publication }.exact_current_handles(execution)
            .unwrap_or_else(|_| formal_runtime_stop());
        if request.control.operation() == shared::sealed_object::SOURCE_OPERATION_READ_CONTENT {
            unsafe { FormalRuntime::dispatch_formal_source_content(runtime, execution, table, request) }
        } else {
            unsafe { FormalRuntime::dispatch_formal_source_observation(runtime, execution, table, request) }
        }
    } else {
        let table = unsafe { &mut *publication }.exact_current_handles_mut(execution)
            .unwrap_or_else(|_| formal_runtime_stop());
        unsafe { FormalRuntime::dispatch_formal_source_meta(runtime, table, request) }
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
#[cfg(feature = "c4-memory-import")]
unsafe fn formal_handle_ordinary_source(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let closing = request.control.operation() == shared::kernel_abi::META_OPERATION_CLOSE;
    let current = if closing {
        unsafe { FormalRuntime::validate_formal_current_terminal_root_trap_against(runtime, execution) }
    } else {
        unsafe { FormalRuntime::rebind_formal_current_ordinary_root(runtime, execution) }.map(|_| ())
    };
    let result = match current {
        Ok(()) => {
            unsafe { dispatch_formal_source(runtime, publication, execution, request) }
                .unwrap_or_else(formal_trap_failure)
        }
        Err(status) => formal_trap_failure(status),
    };
    if closing {
        return_formal_ordinary_terminal_reply(runtime, execution, trapped_frame, continuation, result)
    } else {
        return_formal_reply(runtime, execution, trapped_frame, continuation, result)
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_ordinary_clock_now(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let publication = unsafe { &*publication };
    let table = publication
        .exact_current_handles(execution)
        .unwrap_or_else(|_| formal_runtime_stop());
    let result = unsafe {
        FormalRuntime::dispatch_formal_ordinary_clock_now(runtime, execution, table, request)
    };
    return_formal_reply(runtime, execution, trapped_frame, continuation, result)
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_boot_fault_key_install(
    runtime: *mut FormalRuntime,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    source: u64,
) -> ! {
    let status = unsafe {
        FormalRuntime::dispatch_formal_boot_fault_key_install(runtime, execution, source)
    }
    .err()
    .unwrap_or(KernelStatus::Success);
    return_formal_reply(
        runtime,
        execution,
        trapped_frame,
        continuation,
        TrapResultWords {
            words: [status as u64, 0, 0, 0],
        },
    )
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_ordinary_describe_boot_context(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let publication = unsafe { &*publication };
    let table = publication
        .exact_current_handles(execution)
        .unwrap_or_else(|_| formal_runtime_stop());
    let result = unsafe {
        FormalRuntime::dispatch_formal_ordinary_describe_boot_context(
            runtime, execution, table, request,
        )
    };
    return_formal_reply(runtime, execution, trapped_frame, continuation, result)
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_ordinary_device_request(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let publication = unsafe { &*publication };
    let table = publication
        .exact_current_handles(execution)
        .unwrap_or_else(|_| formal_runtime_stop());
    let result = unsafe {
        FormalRuntime::dispatch_formal_driver_device_request(runtime, execution, table, request)
    };
    return_formal_reply(runtime, execution, trapped_frame, continuation, result)
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_pm_capability(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    current_route: FormalCurrentRoute,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let pm_current = matches!(
        current_route,
        FormalCurrentRoute::Pm | FormalCurrentRoute::PmTerminalOnly
    );
    let mm_current = matches!(
        current_route,
        FormalCurrentRoute::MmArmed | FormalCurrentRoute::MmActive
    );
    let mm_armed = matches!(current_route, FormalCurrentRoute::MmArmed);
    let ordinary_current = matches!(
        current_route,
        FormalCurrentRoute::Ordinary | FormalCurrentRoute::OrdinaryTerminalOnly
    );
    let decoded: Result<_, KernelStatus> =
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request));
    let result = match decoded {
        #[cfg(feature = "c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if pm_current && request.target.decode().is_some_and(|parts| parts.kind == HandleType::Process)
                && matches!(request.control.operation(), shared::kernel_abi::PROCESS_OPERATION_OBSERVE_RECLAIM
                    | shared::kernel_abi::PROCESS_OPERATION_PROGRESS_RECLAIM
                    | shared::kernel_abi::PROCESS_OPERATION_READ_COMPLETION
                    | shared::kernel_abi::PROCESS_OPERATION_ACK_COMPLETION
                    | shared::kernel_abi::PROCESS_OPERATION_STOP) => {
            dispatch_formal_ordinary_pm_reclaim(runtime, publication, execution, request)
                .unwrap_or_else(formal_trap_failure)
        },
        #[cfg(feature = "c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if pm_current && request.target.decode().is_some_and(|parts| parts.kind == HandleType::StartPermit)
                && matches!(request.control.operation(), shared::kernel_abi::START_PERMIT_OPERATION_STAGE_HANDLES
                    | shared::kernel_abi::START_PERMIT_OPERATION_STAGE_PROCESS_SELF) => {
            let result = FormalRuntime::dispatch_formal_ordinary_pm_start_stage(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure);
            if let Ok(after) = FormalRuntime::validate_formal_unhealthy_pm_trap(runtime) {
                return_formal_revalidated_terminal_reply(execution, after, trapped_frame, continuation, result);
            }
            result
        },
        #[cfg(feature = "c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if pm_current && matches!((request.target.decode().map(|parts| parts.kind), request.control.operation()),
                (Some(HandleType::StartPermit), shared::kernel_abi::START_PERMIT_OPERATION_ACQUIRE_TARGET_PROCESS)
                | (Some(HandleType::Process), shared::kernel_abi::META_OPERATION_CLOSE)) => {
            let result = FormalRuntime::dispatch_formal_ordinary_pm_target_process(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure);
            if let Ok(after) = FormalRuntime::validate_formal_unhealthy_pm_trap(runtime) {
                return_formal_revalidated_terminal_reply(execution, after, trapped_frame, continuation, result);
            }
            result
        },
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if pm_current
                && request.control.operation() == shared::kernel_abi::CLOCK_OPERATION_NOW
                && request
                    .target
                    .decode()
                    .is_some_and(|parts| parts.kind == HandleType::Clock) =>
        {
            let publication = unsafe { &*publication };
            let table = publication
                .exact_current_handles(execution)
                .unwrap_or_else(|_| formal_runtime_stop());
            unsafe { FormalRuntime::dispatch_formal_clock_now(runtime, execution, table, request) }
        }
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if pm_current
                && request.control.operation()
                    == shared::kernel_abi::START_PERMIT_OPERATION_COMMIT
                && request
                    .target
                    .decode()
                    .is_some_and(|parts| parts.kind == HandleType::StartPermit) =>
        unsafe {
            formal_handle_pm_start_commit(runtime, execution, trapped_frame, continuation, request)
        },
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if pm_current
                && request.control.operation() == shared::kernel_abi::META_OPERATION_CLOSE
                && request
                    .target
                    .decode()
                    .is_some_and(|parts| parts.kind == HandleType::StartPermit) =>
        {
            let scratch = formal_boot_start_scratch_ptr();
            unsafe { FormalBootStartScratch::claim(scratch) };
            let dispatched = unsafe {
                FormalRuntime::dispatch_formal_permit_close(
                    runtime,
                    execution,
                    request,
                    (*scratch).operation.assume_init_mut(),
                )
            };
            unsafe { FormalBootStartScratch::empty(scratch) };
            let result = dispatched.unwrap_or_else(formal_trap_failure);
            if let Ok(after) = unsafe { FormalRuntime::validate_formal_unhealthy_pm_trap(runtime) }
            {
                return_formal_revalidated_terminal_reply(
                    execution,
                    after,
                    trapped_frame,
                    continuation,
                    result,
                );
            }
            result
        }
        #[cfg(feature = "c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if pm_current && request.control.operation() == shared::kernel_abi::META_OPERATION_CLOSE
                && request.target.decode().is_some_and(|parts| parts.kind == HandleType::Reply) => {
            let result = FormalRuntime::dispatch_formal_ordinary_pm_reply_close(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure);
            if let Ok(after) = FormalRuntime::validate_formal_unhealthy_pm_trap(runtime) {
                return_formal_revalidated_terminal_reply(
                    execution, after, trapped_frame, continuation, result,
                );
            }
            result
        },
        #[cfg(feature = "c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if pm_current && request.control.operation() == shared::kernel_abi::META_OPERATION_CLOSE
                && request.target.decode().is_some_and(|parts| parts.kind == HandleType::Namespace) => {
            FormalRuntime::dispatch_formal_namespace_close(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure)
        },
        #[cfg(feature = "c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if pm_current && request.control.operation() == shared::kernel_abi::META_OPERATION_CLOSE
                && request.target.decode().is_some_and(|parts| parts.kind == HandleType::Endpoint) => {
            FormalRuntime::dispatch_formal_endpoint_meta(runtime, execution, request, security::Deadline::new(0, 0))
                .unwrap_or_else(formal_trap_failure)
        },
        #[cfg(feature = "c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if pm_current && request.control.operation() == shared::kernel_abi::META_OPERATION_CLOSE
                && request.target.decode().is_some_and(|parts| matches!(parts.kind, HandleType::ByteSource | HandleType::ByteSink)) => {
            let result = FormalRuntime::dispatch_formal_byte_io(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure);
            (&mut *publication).project_completed_waits(&mut *FormalRuntime::waits_ptr(runtime))
                .unwrap_or_else(|_| formal_runtime_stop());
            result
        },
        #[cfg(feature = "c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if pm_current && request.control.operation() == ENDPOINT_OPERATION_RECEIVE
                && request.target.decode().is_some_and(|parts| parts.kind == HandleType::Endpoint) => {
            formal_handle_provider_capability_receive(runtime, publication, execution, trapped_frame,
                continuation, current_route, request)
        },
        #[cfg(feature = "c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
            if pm_current && request.control.operation() == REPLY_OPERATION_COMMIT
                && request.target.decode().is_some_and(|parts| parts.kind == HandleType::Reply) => {
            formal_handle_provider_capability_reply(runtime, publication, execution, trapped_frame,
                continuation, current_route, request)
        },
        _ if matches!(current_route, FormalCurrentRoute::Pm) => unsafe {
            formal_handle_mm_capability_basic(
                runtime, publication, execution, trapped_frame, continuation, current_route, request,
            )
        },
        _ => formal_trap_failure(KernelStatus::UnsupportedOperation),
    };
    return_formal_reply(runtime, execution, trapped_frame, continuation, result)
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_pm_start_commit(
    runtime: *mut FormalRuntime,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    match unsafe { FormalRuntime::classify_formal_pm_start_commit(runtime, execution, request) } {
        #[cfg(feature = "c4-memory-import")]
        Ok(crate::production_runtime::FormalStartPermitRoute::Ordinary) => {
            let result = FormalRuntime::dispatch_formal_ordinary_pm_start_commit(runtime, execution, request)
                .unwrap_or_else(formal_trap_failure);
            if let Ok(after) = FormalRuntime::validate_formal_unhealthy_pm_trap(runtime) {
                return_formal_revalidated_terminal_reply(execution, after, trapped_frame, continuation, result);
            }
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        },
        Ok(crate::production_runtime::FormalStartPermitRoute::PostMm) => unsafe {
            formal_handle_pm_post_mm_start_commit(
                runtime,
                execution,
                trapped_frame,
                continuation,
                request,
            )
        },
        Ok(crate::production_runtime::FormalStartPermitRoute::Mm) => {
            let scratch = formal_boot_start_scratch_ptr();
            unsafe { FormalBootStartScratch::claim(scratch) };
            let dispatched = unsafe {
                FormalRuntime::dispatch_formal_mm_start_commit(
                    runtime,
                    execution,
                    request,
                    (*scratch).operation.assume_init_mut(),
                )
            };
            unsafe { FormalBootStartScratch::empty(scratch) };
            let result = match dispatched {
                Ok(result) => {
                    if let Ok(after) =
                        unsafe { FormalRuntime::validate_formal_unhealthy_pm_trap(runtime) }
                    {
                        return_formal_revalidated_terminal_reply(
                            execution,
                            after,
                            trapped_frame,
                            continuation,
                            result,
                        );
                    }
                    result
                }
                Err(status) => {
                    if let Ok((after, termination)) =
                        unsafe { FormalRuntime::validate_formal_mm_start_failed_pm_trap(runtime) }
                    {
                        let reply_status =
                            crate::production_runtime::formal_mm_start_failure_status(termination)
                                .unwrap_or_else(|_| formal_runtime_stop());
                        return_formal_revalidated_terminal_reply(
                            execution,
                            after,
                            trapped_frame,
                            continuation,
                            formal_trap_failure(reply_status),
                        );
                    }
                    formal_trap_failure(status)
                }
            };
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        Err(status) => {
            if let Ok((after, termination)) =
                unsafe { FormalRuntime::validate_formal_mm_start_failed_pm_trap(runtime) }
            {
                let reply_status =
                    crate::production_runtime::formal_mm_start_failure_status(termination)
                        .unwrap_or_else(|_| formal_runtime_stop());
                return_formal_revalidated_terminal_reply(
                    execution,
                    after,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(reply_status),
                );
            }
            return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            )
        }
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_pm_post_mm_start_commit(
    runtime: *mut FormalRuntime,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::CapInvokeRequest,
) -> ! {
    let scratch = formal_boot_start_scratch_ptr();
    unsafe { FormalBootStartScratch::claim(scratch) };
    let dispatched = unsafe {
        FormalRuntime::dispatch_formal_post_mm_start_commit(
            runtime,
            execution,
            request,
            (*scratch).operation.assume_init_mut(),
        )
    };
    unsafe { FormalBootStartScratch::empty(scratch) };
    let result = match dispatched {
        Ok(result) => {
            if let Ok(after) = unsafe { FormalRuntime::validate_formal_unhealthy_pm_trap(runtime) }
            {
                return_formal_revalidated_terminal_reply(
                    execution,
                    after,
                    trapped_frame,
                    continuation,
                    result,
                );
            }
            result
        }
        Err(status) => {
            if let Ok(after) = unsafe { FormalRuntime::validate_formal_unhealthy_pm_trap(runtime) }
            {
                return_formal_revalidated_terminal_reply(
                    execution,
                    after,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                );
            }
            formal_trap_failure(status)
        }
    };
    return_formal_reply(runtime, execution, trapped_frame, continuation, result)
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_wait(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    current_route: FormalCurrentRoute,
    request: shared::kernel_abi::WaitControlRequest,
) -> ! {
    if matches!(
        current_route,
        FormalCurrentRoute::OrdinaryTerminalOnly
            | FormalCurrentRoute::PmTerminalOnly
            | FormalCurrentRoute::MmTerminalOnly
    ) {
        formal_runtime_stop();
    }

    match FormalRuntime::formal_wait_uses_local_io(runtime, execution, request) {
        Ok(true) => formal_handle_byte_wait(runtime, publication, execution, trapped_frame,
            continuation, request),
        Ok(false) => {},
        Err(status) => return_formal_reply(runtime, execution, trapped_frame, continuation,
            formal_trap_failure(status)),
    }

    let active_sleep = matches!(
        request.arguments,
        shared::kernel_abi::WaitArguments::Many {
            spec_count: 0,
            spec_buffer,
        } if request.control.operation() == shared::kernel_abi::WaitOperation::WaitMany
            && request.control.spec_count() == 0
            && spec_buffer == shared::kernel_abi::RawHandle::INVALID
    );
    if active_sleep {
        return unsafe {
            formal_handle_active_sleep_wait(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                request,
            )
        };
    }

    match current_route {
        #[cfg(feature = "c4-memory-import")]
        FormalCurrentRoute::Dynamic => {
            if matches!(request.arguments, shared::kernel_abi::WaitArguments::One { target, .. }
                if target.decode().is_some_and(|parts| parts.kind == HandleType::Endpoint)) {
                formal_handle_active_endpoint_wait(runtime, publication, execution,
                    trapped_frame, continuation, request)
            } else {
                formal_handle_ordinary_invocation_wait(runtime, publication, execution,
                    trapped_frame, continuation, request)
            }
        },
        #[cfg(feature = "c4-memory-import")]
        FormalCurrentRoute::DynamicTerminalOnly => return_formal_dynamic_terminal_reply(
            runtime, execution, trapped_frame, continuation,
            formal_trap_failure(KernelStatus::ProcessExiting),
        ),
        FormalCurrentRoute::Ordinary => {
            if matches!(
                request.arguments,
                shared::kernel_abi::WaitArguments::Many {
                    spec_count: 2,
                    spec_buffer,
                } if request.control.operation() == shared::kernel_abi::WaitOperation::WaitMany
                    && request.control.spec_count() == 2
                    && spec_buffer != shared::kernel_abi::RawHandle::INVALID
            ) {
                // Production admission proves the exact Entropy or SYSTEM Audit pair.
                // Both use the same atomic wait and scheduling continuation.
                return unsafe {
                    formal_handle_ordinary_invocation_wait(
                        runtime,
                        publication,
                        execution,
                        trapped_frame,
                        continuation,
                        request,
                    )
                };
            }
            let kind = match request.arguments {
                shared::kernel_abi::WaitArguments::One { target, .. }
                    if request.control.operation()
                        == shared::kernel_abi::WaitOperation::WaitOne
                        && request.control.spec_count() == 0 =>
                {
                    match target.decode() {
                        Some(parts) => parts.kind,
                        None => return_formal_reply(
                            runtime,
                            execution,
                            trapped_frame,
                            continuation,
                            formal_trap_failure(KernelStatus::InvalidHandle),
                        ),
                    }
                }
                _ => return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(KernelStatus::InvalidDescriptor),
                ),
            };
            match kind {
                HandleType::AuditStream => unsafe {
                    formal_handle_audit_wait(
                        runtime,
                        publication,
                        execution,
                        trapped_frame,
                        continuation,
                        request,
                    )
                },
                HandleType::Endpoint => unsafe {
                    formal_handle_active_endpoint_wait(
                        runtime,
                        publication,
                        execution,
                        trapped_frame,
                        continuation,
                        request,
                    )
                },
                HandleType::Invocation => unsafe {
                    formal_handle_ordinary_invocation_wait(
                        runtime,
                        publication,
                        execution,
                        trapped_frame,
                        continuation,
                        request,
                    )
                },
                HandleType::Device => unsafe {
                    formal_handle_ordinary_device_wait(
                        runtime,
                        publication,
                        execution,
                        trapped_frame,
                        continuation,
                        request,
                    )
                },
                _ => return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(KernelStatus::UnsupportedOperation),
                ),
            }
        }
        FormalCurrentRoute::MmArmed => unsafe {
            formal_handle_mm_pre_ready_wait(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                request,
            )
        },
        FormalCurrentRoute::MmActive => unsafe {
            formal_handle_active_endpoint_wait(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                request,
            )
        },
        FormalCurrentRoute::Pm => {
            #[cfg(feature = "c4-memory-import")]
            if matches!(request.arguments, shared::kernel_abi::WaitArguments::One { target, .. }
                if target.decode().is_some_and(|parts| parts.kind == HandleType::Endpoint))
            {
                // The shared leaf authenticates the exact current root and its machine-
                // approved provider route before publishing any WaitCore or VM effect.
                return unsafe { formal_handle_active_endpoint_wait(
                    runtime, publication, execution, trapped_frame, continuation, request,
                ) };
            }
            #[cfg(feature = "c4-memory-import")]
            if let shared::kernel_abi::WaitArguments::One { target, .. } = request.arguments {
                if target.decode().is_some_and(|parts| parts.kind == HandleType::StartPermit) {
                    match FormalRuntime::formal_pm_permit_is_ordinary(runtime, execution, target) {
                        Ok(true) => {
                            let result = FormalRuntime::dispatch_formal_ordinary_pm_permit_wait(runtime, execution, request)
                                .unwrap_or_else(formal_trap_failure);
                            return_formal_reply(runtime, execution, trapped_frame, continuation, result);
                        }
                        Ok(false) => {},
                        Err(status) => return_formal_reply(runtime, execution, trapped_frame, continuation,
                            formal_trap_failure(status)),
                    }
                }
            }
            let exact_mm_permit_wait = matches!(
                request.arguments,
                shared::kernel_abi::WaitArguments::One { target, .. }
                    if request.control.operation() == shared::kernel_abi::WaitOperation::WaitOne
                        && request.control.spec_count() == 0
                        && Some(target)
                            == shared::system_boot::pm_child_start_permit(
                                shared::system_boot::C3_MM_ROOT_INDEX,
                            )
            );
            if exact_mm_permit_wait {
                return unsafe {
                    formal_handle_pm_mm_permit_wait(
                        runtime,
                        publication,
                        execution,
                        trapped_frame,
                        continuation,
                        request,
                    )
                };
            }
            let post_mm = unsafe { FormalRuntime::formal_current_pm_is_post_mm(runtime) }
                .unwrap_or_else(|_| formal_runtime_stop());
            if post_mm {
                unsafe {
                    formal_handle_pm_active_child_wait(
                        runtime,
                        publication,
                        execution,
                        trapped_frame,
                        continuation,
                        request,
                    )
                }
            } else {
                unsafe {
                    formal_handle_pm_bootstrap_audit_wait(
                        runtime,
                        publication,
                        execution,
                        trapped_frame,
                        continuation,
                        request,
                    )
                }
            }
        }
        FormalCurrentRoute::PmTerminalOnly
        | FormalCurrentRoute::OrdinaryTerminalOnly
        | FormalCurrentRoute::MmTerminalOnly => formal_runtime_stop(),
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_active_sleep_wait(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::WaitControlRequest,
) -> ! {
    let target =
        match unsafe { &*publication }.preflight_formal_next_ready_target(|target| unsafe {
            FormalRuntime::formal_scheduler_target_available(
                runtime,
                target.process,
                target.thread,
                None,
                None,
            )
        }) {
            Ok(target) => Some(target),
            Err(KernelStatus::WouldBlock) => None,
            Err(status) => return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            ),
        };
    let scheduler_target = target.as_ref().map(|target| {
        (
            target.process(),
            target.thread(),
            target.address_space_satp(),
        )
    });
    let resumable_plan = if target.is_none() {
        Some(
            match unsafe { &*publication }.preflight_formal_resumable_deschedule(execution) {
                Ok(plan) => plan,
                Err(status) => return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                ),
            },
        )
    } else {
        None
    };
    let mut prepared = MaybeUninit::uninit();
    if let Err(status) = unsafe {
        FormalRuntime::preflight_formal_active_sleep_into(
            runtime,
            execution,
            request,
            scheduler_target,
            prepared.as_mut_ptr(),
        )
    } {
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    let prepared_target_start = unsafe { &*prepared.as_ptr() }.target_start();
    let publication_plan = match (&target, prepared_target_start) {
        (Some(target), Some(target_start)) => Some(
            match unsafe { &*publication }.preflight_formal_active_wait_switch(
                execution,
                target,
                target_start,
                target.address_space_satp(),
            ) {
                Ok(plan) => plan,
                Err(status) => {
                    unsafe { abort_prepared_wait(prepared.as_mut_ptr()) };
                    return_formal_reply(
                        runtime,
                        execution,
                        trapped_frame,
                        continuation,
                        formal_trap_failure(status),
                    )
                }
            },
        ),
        (None, _) => None,
        (Some(_), None) => {
            unsafe { abort_prepared_wait(prepared.as_mut_ptr()) };
            return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(KernelStatus::StalePermit),
            )
        }
    };
    if !formal_trap_hardware_matches(execution, trapped_frame) {
        unsafe { abort_prepared_wait(prepared.as_mut_ptr()) };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(KernelStatus::StalePermit),
        );
    }
    let commit = match unsafe {
        FormalRuntime::commit_formal_block_wait_in_place(runtime, prepared.as_mut_ptr())
    } {
        Err(status) => return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        ),
        Ok(commit) => commit,
    };
    match (publication_plan, commit) {
        (None, crate::production_runtime::FormalBootWaitCommit::Immediate(result)) => {
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        (
            None,
            crate::production_runtime::FormalBootWaitCommit::Waiting {
                wait,
                address_space: Some(address_space),
                target_start: None,
            },
        ) => {
            let publication_plan = resumable_plan.unwrap_or_else(|| formal_runtime_stop());
            let current_frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
            commit_formal_trap_block(current_frame, continuation);
            unsafe {
                commit_formal_resumable_wait_deschedule(
                    runtime,
                    publication,
                    publication_plan,
                    address_space,
                    wait,
                )
            }
        }
        (None, crate::production_runtime::FormalBootWaitCommit::Waiting { .. }) => {
            formal_runtime_stop()
        }
        (Some(publication_plan), commit) => match commit {
            crate::production_runtime::FormalBootWaitCommit::Immediate(result) => {
                return_formal_reply(runtime, execution, trapped_frame, continuation, result)
            }
            crate::production_runtime::FormalBootWaitCommit::Waiting {
                wait,
                address_space,
                target_start: committed_target,
            } => {
                let address_space = address_space.unwrap_or_else(|| formal_runtime_stop());
                assert_eq!(committed_target, prepared_target_start);
                unsafe {
                    commit_formal_active_wait(
                        runtime,
                        publication,
                        execution,
                        continuation,
                        publication_plan,
                        address_space,
                        wait,
                    )
                }
            }
        },
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_pm_mm_permit_wait(
    runtime: *mut FormalRuntime,
    _publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::WaitControlRequest,
) -> ! {
    let result =
        unsafe { FormalRuntime::dispatch_formal_mm_permit_wait(runtime, execution, request) }
            .unwrap_or_else(formal_trap_failure);
    return_formal_reply(runtime, execution, trapped_frame, continuation, result);
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_ordinary_invocation_wait(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::WaitControlRequest,
) -> ! {
    let target =
        match unsafe { &*publication }.preflight_formal_next_ready_target(|target| unsafe {
            FormalRuntime::formal_scheduler_target_available(
                runtime,
                target.process,
                target.thread,
                None,
                None,
            )
        }) {
            Ok(target) => Some(target),
            Err(KernelStatus::WouldBlock) => None,
            Err(status) => return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            ),
        };
    let scheduler_target = target.as_ref().map(|target| {
        (
            target.process(),
            target.thread(),
            target.address_space_satp(),
        )
    });
    let resumable_plan = if target.is_none() {
        Some(
            match unsafe { &*publication }.preflight_formal_resumable_deschedule(execution) {
                Ok(plan) => plan,
                Err(status) => return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                ),
            },
        )
    } else {
        None
    };
    #[cfg(feature = "formal-m1")]
    let peer_wait = match unsafe {
        FormalRuntime::is_formal_local_workspace_peer_wait(runtime, execution, request)
    } {
        Ok(peer) => peer,
        Err(status) => return_formal_reply(runtime, execution, trapped_frame, continuation,
            formal_trap_failure(status)),
    };
    #[cfg(not(feature = "formal-m1"))]
    let peer_wait = false;
    let (prepared_target_start, publication_plan, commit) = {
        #[cfg(feature = "formal-m1")]
        let peer_prepared = if peer_wait {
            Some(match unsafe { FormalRuntime::preflight_formal_peer_wait(
                runtime, execution, request, scheduler_target,
            ) } {
                Ok(prepared) => prepared,
                Err(status) => return_formal_reply(runtime, execution, trapped_frame,
                    continuation, formal_trap_failure(status)),
            })
        } else { None };
        let prepared = if peer_wait { None } else { Some(match unsafe {
            FormalRuntime::preflight_formal_ordinary_invocation_wait(
                runtime,
                execution,
                request,
                scheduler_target,
            )
        } {
            Ok(prepared) => prepared,
            Err(status) => return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            ),
        }) };
        let prepared_target_start = prepared.as_ref().and_then(|prepared| prepared.target_start());
        #[cfg(feature = "formal-m1")]
        let prepared_target_start = prepared_target_start
            .or_else(|| peer_prepared.as_ref().and_then(|prepared| prepared.target_start()));
        let publication_plan = match (&target, prepared_target_start) {
            (Some(target), Some(target_start)) => Some(
                match unsafe { &*publication }.preflight_formal_active_wait_switch(
                    execution,
                    target,
                    target_start,
                    target.address_space_satp(),
                ) {
                    Ok(plan) => plan,
                    Err(status) => return_formal_reply(
                        runtime,
                        execution,
                        trapped_frame,
                        continuation,
                        formal_trap_failure(status),
                    ),
                },
            ),
            (None, _) => None,
            (Some(_), None) => return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(KernelStatus::StalePermit),
            ),
        };
        #[cfg(feature = "formal-m1")]
        let commit_result = if let Some(prepared) = peer_prepared {
            unsafe { FormalRuntime::commit_formal_peer_wait(runtime, prepared) }
        } else {
            unsafe { FormalRuntime::commit_formal_ordinary_invocation_wait(
                runtime, prepared.expect("ordinary route has its preflight"),
            ) }
        };
        #[cfg(not(feature = "formal-m1"))]
        let commit_result = unsafe { FormalRuntime::commit_formal_ordinary_invocation_wait(
            runtime, prepared.expect("ordinary route has its preflight"),
        ) };
        let commit = match commit_result {
            Ok(commit) => commit,
            Err(status) => return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            ),
        };
        (prepared_target_start, publication_plan, commit)
    };
    match (publication_plan, commit) {
        (None, crate::production_runtime::FormalOrdinaryWaitCommit::Immediate(result)) => {
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        (
            None,
            crate::production_runtime::FormalOrdinaryWaitCommit::Waiting {
                wait,
                address_space: Some(address_space),
                target_start: None,
            },
        ) => {
            let publication_plan = resumable_plan.unwrap_or_else(|| formal_runtime_stop());
            let current_frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
            commit_formal_trap_block(current_frame, continuation);
            unsafe {
                commit_formal_resumable_wait_deschedule(
                    runtime,
                    publication,
                    publication_plan,
                    address_space,
                    wait,
                )
            }
        }
        (None, crate::production_runtime::FormalOrdinaryWaitCommit::Waiting { .. }) => {
            formal_runtime_stop()
        }
        (Some(publication_plan), commit) => match commit {
            crate::production_runtime::FormalOrdinaryWaitCommit::Immediate(result) => {
                return_formal_reply(runtime, execution, trapped_frame, continuation, result)
            }
            crate::production_runtime::FormalOrdinaryWaitCommit::Waiting {
                wait,
                address_space,
                target_start: Some(committed_target),
            } => {
                if Some(committed_target) != prepared_target_start {
                    formal_runtime_stop();
                }
                unsafe {
                    commit_formal_active_wait(
                        runtime,
                        publication,
                        execution,
                        continuation,
                        publication_plan,
                        address_space.unwrap_or_else(|| formal_runtime_stop()),
                        wait,
                    )
                }
            }
            crate::production_runtime::FormalOrdinaryWaitCommit::Waiting {
                target_start: None,
                ..
            } => formal_runtime_stop(),
        },
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_ordinary_device_wait(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::WaitControlRequest,
) -> ! {
    let now = match unsafe { FormalRuntime::formal_boot_now(runtime) } {
        Ok(now) => now,
        Err(status) => return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        ),
    };
    if let Err(status) =
        crate::production_runtime::validate_formal_object_wait_deadline(now, request)
    {
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }

    let target =
        match unsafe { &*publication }.preflight_formal_next_ready_target(|target| unsafe {
            FormalRuntime::formal_scheduler_target_available(
                runtime,
                target.process,
                target.thread,
                None,
                None,
            )
        }) {
            Ok(target) => Some(target),
            Err(KernelStatus::WouldBlock) => None,
            Err(status) => return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            ),
        };
    let scheduler_target = target.as_ref().map(|target| {
        (
            target.process(),
            target.thread(),
            target.address_space_satp(),
        )
    });
    let resumable_plan = if target.is_none() {
        Some(
            match unsafe { &*publication }.preflight_formal_resumable_deschedule(execution) {
                Ok(plan) => plan,
                Err(status) => return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                ),
            },
        )
    } else {
        None
    };
    let (prepared_target_start, publication_plan, commit) = {
        let prepared = match unsafe {
            FormalRuntime::preflight_formal_ordinary_device_wait(
                runtime,
                execution,
                request,
                scheduler_target,
            )
        } {
            Ok(prepared) => prepared,
            Err(status) => return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            ),
        };
        let prepared_target_start = prepared.target_start();
        let publication_plan = match (&target, prepared_target_start) {
            (Some(target), Some(target_start)) => Some(
                match unsafe { &*publication }.preflight_formal_active_wait_switch(
                    execution,
                    target,
                    target_start,
                    target.address_space_satp(),
                ) {
                    Ok(plan) => plan,
                    Err(status) => return_formal_reply(
                        runtime,
                        execution,
                        trapped_frame,
                        continuation,
                        formal_trap_failure(status),
                    ),
                },
            ),
            (None, _) => None,
            (Some(_), None) => return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(KernelStatus::StalePermit),
            ),
        };
        let commit =
            match unsafe { FormalRuntime::commit_formal_ordinary_device_wait(runtime, prepared) } {
                Ok(commit) => commit,
                Err(status) => return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                ),
            };
        (prepared_target_start, publication_plan, commit)
    };
    match (publication_plan, commit) {
        (None, crate::production_runtime::FormalOrdinaryWaitCommit::Immediate(result)) => {
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        (
            None,
            crate::production_runtime::FormalOrdinaryWaitCommit::Waiting {
                wait,
                address_space: Some(address_space),
                target_start: None,
            },
        ) => {
            let publication_plan = resumable_plan.unwrap_or_else(|| formal_runtime_stop());
            let current_frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
            commit_formal_trap_block(current_frame, continuation);
            unsafe {
                commit_formal_resumable_wait_deschedule(
                    runtime,
                    publication,
                    publication_plan,
                    address_space,
                    wait,
                )
            }
        }
        (None, crate::production_runtime::FormalOrdinaryWaitCommit::Waiting { .. }) => {
            formal_runtime_stop()
        }
        (Some(publication_plan), commit) => match commit {
            crate::production_runtime::FormalOrdinaryWaitCommit::Immediate(result) => {
                return_formal_reply(runtime, execution, trapped_frame, continuation, result)
            }
            crate::production_runtime::FormalOrdinaryWaitCommit::Waiting {
                wait,
                address_space,
                target_start: Some(committed_target),
            } => {
                if Some(committed_target) != prepared_target_start {
                    formal_runtime_stop();
                }
                unsafe {
                    commit_formal_active_wait(
                        runtime,
                        publication,
                        execution,
                        continuation,
                        publication_plan,
                        address_space.unwrap_or_else(|| formal_runtime_stop()),
                        wait,
                    )
                }
            }
            crate::production_runtime::FormalOrdinaryWaitCommit::Waiting {
                target_start: None,
                ..
            } => formal_runtime_stop(),
        },
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_audit_wait(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::WaitControlRequest,
) -> ! {
    let now = match unsafe { FormalRuntime::formal_boot_now(runtime) } {
        Ok(now) => now,
        Err(status) => return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        ),
    };
    if let Err(status) =
        crate::production_runtime::validate_formal_object_wait_deadline(now, request)
    {
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }

    let target =
        match unsafe { &*publication }.preflight_formal_next_ready_target(|target| unsafe {
            FormalRuntime::formal_scheduler_target_available(
                runtime,
                target.process,
                target.thread,
                None,
                None,
            )
        }) {
            Ok(target) => Some(target),
            Err(KernelStatus::WouldBlock) => None,
            Err(status) => return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            ),
        };
    let scheduler_target = target.as_ref().map(|target| {
        (
            target.process(),
            target.thread(),
            target.address_space_satp(),
        )
    });
    let resumable_plan = if target.is_none() {
        Some(
            match unsafe { &*publication }.preflight_formal_resumable_deschedule(execution) {
                Ok(plan) => plan,
                Err(status) => return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                ),
            },
        )
    } else {
        None
    };
    let (prepared_target_start, publication_plan, commit) = {
        let prepared = match unsafe {
            FormalRuntime::preflight_formal_audit_wait(
                runtime,
                execution,
                request,
                scheduler_target,
            )
        } {
            Ok(prepared) => prepared,
            Err(status) => return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            ),
        };
        let prepared_target_start = prepared.target_start();
        let publication_plan = match (&target, prepared_target_start) {
            (Some(target), Some(target_start)) => Some(
                match unsafe { &*publication }.preflight_formal_active_wait_switch(
                    execution,
                    target,
                    target_start,
                    target.address_space_satp(),
                ) {
                    Ok(plan) => plan,
                    Err(status) => return_formal_reply(
                        runtime,
                        execution,
                        trapped_frame,
                        continuation,
                        formal_trap_failure(status),
                    ),
                },
            ),
            (None, _) => None,
            (Some(_), None) => return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(KernelStatus::StalePermit),
            ),
        };
        let commit = match unsafe { FormalRuntime::commit_formal_audit_wait(runtime, prepared) } {
            Ok(commit) => commit,
            Err(status) => return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            ),
        };
        (prepared_target_start, publication_plan, commit)
    };
    match (publication_plan, commit) {
        (None, crate::production_runtime::FormalOrdinaryWaitCommit::Immediate(result)) => {
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        (
            None,
            crate::production_runtime::FormalOrdinaryWaitCommit::Waiting {
                wait,
                address_space: Some(address_space),
                target_start: None,
            },
        ) => {
            let publication_plan = resumable_plan.unwrap_or_else(|| formal_runtime_stop());
            let current_frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
            commit_formal_trap_block(current_frame, continuation);
            unsafe {
                commit_formal_resumable_wait_deschedule(
                    runtime,
                    publication,
                    publication_plan,
                    address_space,
                    wait,
                )
            }
        }
        (None, crate::production_runtime::FormalOrdinaryWaitCommit::Waiting { .. }) => {
            formal_runtime_stop()
        }
        (Some(publication_plan), commit) => match commit {
            crate::production_runtime::FormalOrdinaryWaitCommit::Immediate(result) => {
                return_formal_reply(runtime, execution, trapped_frame, continuation, result)
            }
            crate::production_runtime::FormalOrdinaryWaitCommit::Waiting {
                wait,
                address_space,
                target_start: Some(committed_target),
            } => {
                if Some(committed_target) != prepared_target_start {
                    formal_runtime_stop();
                }
                unsafe {
                    commit_formal_active_wait(
                        runtime,
                        publication,
                        execution,
                        continuation,
                        publication_plan,
                        address_space.unwrap_or_else(|| formal_runtime_stop()),
                        wait,
                    )
                }
            }
            crate::production_runtime::FormalOrdinaryWaitCommit::Waiting {
                target_start: None,
                ..
            } => formal_runtime_stop(),
        },
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_mm_pre_ready_wait(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::WaitControlRequest,
) -> ! {
    let publication_plan =
        match unsafe { &*publication }.preflight_formal_resumable_deschedule(execution) {
            Ok(plan) => plan,
            Err(status) => return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            ),
        };
    let mut prepared = MaybeUninit::uninit();
    if let Err(status) = unsafe {
        FormalRuntime::preflight_formal_mm_wait_into(
            runtime,
            execution,
            request,
            prepared.as_mut_ptr(),
        )
    } {
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    if !formal_trap_hardware_matches(execution, trapped_frame) {
        unsafe { abort_prepared_wait(prepared.as_mut_ptr()) };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(KernelStatus::StalePermit),
        );
    }
    match unsafe {
        FormalRuntime::commit_formal_endpoint_wait_in_place(runtime, prepared.as_mut_ptr())
    } {
        Err(status) => return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        ),
        Ok(crate::production_runtime::FormalEndpointWaitCommit::Immediate(result)) => {
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        Ok(crate::production_runtime::FormalEndpointWaitCommit::Waiting {
            wait,
            address_space,
            deadline: _,
            target_start: _,
        }) => {
            let mm_frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
            commit_formal_trap_block(mm_frame, continuation);
            unsafe {
                commit_formal_resumable_wait_deschedule(
                    runtime,
                    publication,
                    publication_plan,
                    address_space.unwrap_or_else(|| formal_runtime_stop()),
                    wait,
                )
            }
        }
    }
}

/// A runnable VM still consumes protected peer progress at its original ecall gate. Channel
/// payload copyin/copyout remains in Receive/TakeResult; this path uses only kernel-owned facts.
#[cfg(all(target_arch = "riscv64", feature = "formal-m1"))]
unsafe fn formal_interrupt_peer_source_mm_wait(
    runtime: *mut FormalRuntime, publication: *mut FormalPublicationState,
    generation: crate::lifecycle::BootGenerationId,
) -> Result<(), KernelStatus> {
    let Some((process, thread, source)) =
        FormalRuntime::peer_source_import_wait_target(runtime, generation)? else { return Ok(()); };
    let state = &mut *publication;
    let entry = state.threads.get(thread.slot as usize).ok_or(KernelStatus::StalePermit)?;
    if entry.generation != thread.generation || entry.process != process.slot as usize {
        return Err(KernelStatus::StalePermit);
    }
    if entry.state != ThreadState::Waiting { return Ok(()); }
    let wait = entry.wait.ok_or(KernelStatus::StalePermit)?;
    let interests = shared::kernel_abi::ENDPOINT_REQUEST_AVAILABLE
        | shared::kernel_abi::ENDPOINT_FAULT_AVAILABLE;
    let waits = &mut *FormalRuntime::waits_ptr(runtime);
    if waits.cancel_wait_if_waiting_on_source(wait, source, interests)? {
        state.project_completed_waits(waits)?;
    }
    Ok(())
}

#[cfg(all(target_arch = "riscv64", feature = "formal-m1"))]
unsafe fn formal_progress_active_local_workspace(
    runtime: *mut FormalRuntime, publication: *mut FormalPublicationState,
) -> Result<(), KernelStatus> {
    let ledger = &*FormalRuntime::boot_generation_ptr(runtime);
    if ledger.phase() != crate::boot_generation_ledger::BootGenerationPhase::Active
        || ledger.health().is_none_or(|health| health.unhealthy.is_some()) { return Ok(()); }
    let pending: usize;
    // Consume the authority-free hint without enabling SSIE. Retained calls must still
    // progress after Reply/Close even when the peer has no new notification to publish.
    core::arch::asm!("csrrc {pending}, sip, {ssip}", pending = out(reg) pending,
        ssip = in(reg) 2usize, options(nostack));
    let boot = &*FormalRuntime::boot_ptr(runtime);
    if pending & 2 == 0 && boot.local_workspace_source_call().is_none()
        && boot.local_workspace_peer_call().is_none() { return Ok(()); }
    let generation = ledger.preflight_user_execution_admission()?;
    let pair = FormalRuntime::refresh_formal_local_workspace_binding(runtime, generation)?;
    if let Some(wakes) = FormalRuntime::progress_formal_local_workspace_request(runtime, generation, pair)? {
        if !wakes.as_slice().is_empty() {
            let waits = &mut *FormalRuntime::waits_ptr(runtime);
            let prepared = (&*publication).preflight_formal_wake_batch(waits, &wakes)?;
            (&mut *publication).commit_formal_wake_batch(waits, prepared);
        }
    }
    FormalRuntime::progress_formal_local_workspace_terminal(runtime, generation)?;
    if let Some(wakes) = FormalRuntime::progress_formal_local_workspace_source_terminal(runtime, generation)? {
        if !wakes.as_slice().is_empty() {
            let waits = &mut *FormalRuntime::waits_ptr(runtime);
            let prepared = (&*publication).preflight_formal_wake_batch(waits, &wakes)?;
            (&mut *publication).commit_formal_wake_batch(waits, prepared);
        }
    }
    formal_interrupt_peer_source_mm_wait(runtime, publication, generation)?;
    Ok(())
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_byte_wait(
    runtime: *mut FormalRuntime, publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution, trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation, request: shared::kernel_abi::WaitControlRequest,
) -> ! {
    let failure = |status| -> ! { return_formal_reply(runtime, execution, trapped_frame, continuation,
        formal_trap_failure(status)) };
    let target = match (&*publication).preflight_formal_next_ready_target(|target|
        FormalRuntime::formal_scheduler_target_available(runtime, target.process, target.thread,
            None, None)) {
        Ok(target) => Some(target),
        Err(KernelStatus::WouldBlock) => None,
        Err(status) => failure(status),
    };
    let idle_plan = if target.is_none() {
        Some((&*publication).preflight_formal_resumable_deschedule(execution)
            .unwrap_or_else(|status| failure(status)))
    } else { None };
    let (target_start, address_space) = FormalRuntime::preflight_formal_byte_wait_target(
        runtime, execution, target.as_ref().map(|target|
            (target.process(), target.thread(), target.address_space_satp())))
        .unwrap_or_else(|status| failure(status));
    let publication_plan = match (&target, target_start) {
        (Some(target), Some(start)) => Some((&*publication).preflight_formal_active_wait_switch(
            execution, target, start, target.address_space_satp())
            .unwrap_or_else(|status| failure(status))),
        (None, None) => None,
        _ => formal_runtime_stop(),
    };
    if !formal_trap_hardware_matches(execution, trapped_frame) { formal_runtime_stop(); }
    match FormalRuntime::commit_formal_byte_wait(runtime, execution, request,
        target_start, address_space).unwrap_or_else(|status| failure(status)) {
        crate::production_runtime::FormalOrdinaryWaitCommit::Immediate(result) =>
            return_formal_reply(runtime, execution, trapped_frame, continuation, result),
        crate::production_runtime::FormalOrdinaryWaitCommit::Waiting { wait, address_space, target_start } => {
            let address_space = address_space.unwrap_or_else(|| formal_runtime_stop());
            if let Some(plan) = publication_plan {
                if target_start.is_none() { formal_runtime_stop(); }
                commit_formal_active_wait(runtime, publication, execution, continuation, plan,
                    address_space, wait)
            } else {
                if target_start.is_some() { formal_runtime_stop(); }
                commit_formal_trap_block(&mut *(execution.frame() as *mut NativeTrapFrame), continuation);
                commit_formal_resumable_wait_deschedule(runtime, publication,
                    idle_plan.unwrap_or_else(|| formal_runtime_stop()), address_space, wait)
            }
        }
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_active_endpoint_wait(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::WaitControlRequest,
) -> ! {
    let target =
        match unsafe { &*publication }.preflight_formal_next_ready_target(|target| unsafe {
            FormalRuntime::formal_scheduler_target_available(
                runtime,
                target.process,
                target.thread,
                None,
                None,
            )
        }) {
            Ok(target) => Some(target),
            Err(KernelStatus::WouldBlock) => None,
            Err(status) => return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            ),
        };
    let scheduler_target = target.as_ref().map(|target| {
        (
            target.process(),
            target.thread(),
            target.address_space_satp(),
        )
    });
    // Prepare the current->kernel-idle publication/AS edge before WaitCore can
    // enter Registering when no other Ready target exists.
    let resumable_plan = if target.is_none() {
        Some(
            match unsafe { &*publication }.preflight_formal_resumable_deschedule(execution) {
                Ok(plan) => plan,
                Err(status) => return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                ),
            },
        )
    } else {
        None
    };
    let mut prepared = MaybeUninit::uninit();
    if let Err(status) = unsafe {
        FormalRuntime::preflight_formal_active_endpoint_wait_into(
            runtime,
            execution,
            request,
            scheduler_target,
            prepared.as_mut_ptr(),
        )
    } {
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    let prepared_target_start = unsafe { &*prepared.as_ptr() }.target_start();
    let publication_plan = match (&target, prepared_target_start) {
        (Some(target), Some(target_start)) => Some(
            match unsafe { &*publication }.preflight_formal_active_wait_switch(
                execution,
                target,
                target_start,
                target.address_space_satp(),
            ) {
                Ok(plan) => plan,
                Err(status) => {
                    unsafe { abort_prepared_wait(prepared.as_mut_ptr()) };
                    return_formal_reply(
                        runtime,
                        execution,
                        trapped_frame,
                        continuation,
                        formal_trap_failure(status),
                    )
                }
            },
        ),
        (None, _) => None,
        (Some(_), None) => {
            unsafe { abort_prepared_wait(prepared.as_mut_ptr()) };
            return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(KernelStatus::StalePermit),
            )
        }
    };
    if !formal_trap_hardware_matches(execution, trapped_frame) {
        unsafe { abort_prepared_wait(prepared.as_mut_ptr()) };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(KernelStatus::StalePermit),
        );
    }
    let commit = match unsafe {
        FormalRuntime::commit_formal_endpoint_wait_in_place(runtime, prepared.as_mut_ptr())
    } {
        Err(status) => return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        ),
        Ok(crate::production_runtime::FormalEndpointWaitCommit::Immediate(result)) => {
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        Ok(commit) => commit,
    };
    match (publication_plan, commit) {
        (None, crate::production_runtime::FormalEndpointWaitCommit::Immediate(result)) => {
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        (
            None,
            crate::production_runtime::FormalEndpointWaitCommit::Waiting {
                wait,
                address_space: Some(address_space),
                deadline: _,
                target_start: None,
            },
        ) => {
            let publication_plan = resumable_plan.unwrap_or_else(|| formal_runtime_stop());
            let provider_frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
            commit_formal_trap_block(provider_frame, continuation);
            unsafe {
                commit_formal_resumable_wait_deschedule(
                    runtime,
                    publication,
                    publication_plan,
                    address_space,
                    wait,
                )
            }
        }
        (None, crate::production_runtime::FormalEndpointWaitCommit::Waiting { .. }) => {
            formal_runtime_stop()
        }
        (Some(publication_plan), commit) => match commit {
            crate::production_runtime::FormalEndpointWaitCommit::Immediate(result) => {
                return_formal_reply(runtime, execution, trapped_frame, continuation, result)
            }
            crate::production_runtime::FormalEndpointWaitCommit::Waiting {
                wait,
                address_space,
                deadline: _,
                target_start: Some(committed_target),
            } => {
                if Some(committed_target) != prepared_target_start {
                    formal_runtime_stop();
                }
                unsafe {
                    commit_formal_active_wait(
                        runtime,
                        publication,
                        execution,
                        continuation,
                        publication_plan,
                        address_space.unwrap_or_else(|| formal_runtime_stop()),
                        wait,
                    )
                }
            }
            crate::production_runtime::FormalEndpointWaitCommit::Waiting {
                target_start: None,
                ..
            } => formal_runtime_stop(),
        },
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_pm_active_child_wait(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::WaitControlRequest,
) -> ! {
    let target =
        match unsafe { &*publication }.preflight_formal_next_ready_target(|target| unsafe {
            FormalRuntime::formal_scheduler_target_available(
                runtime,
                target.process,
                target.thread,
                None,
                None,
            )
        }) {
            Ok(target) => Some(target),
            Err(KernelStatus::WouldBlock) => None,
            Err(status) => return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            ),
        };
    let scheduler_target = target.as_ref().map(|target| {
        (
            target.process(),
            target.thread(),
            target.address_space_satp(),
        )
    });
    // Active PM may also have no Ready target.  Reserve the same resumable
    // current->idle publication edge before WaitCore enters Registering.
    let resumable_plan = if target.is_none() {
        Some(
            match unsafe { &*publication }.preflight_formal_resumable_deschedule(execution) {
                Ok(plan) => plan,
                Err(status) => return_formal_reply(
                    runtime,
                    execution,
                    trapped_frame,
                    continuation,
                    formal_trap_failure(status),
                ),
            },
        )
    } else {
        None
    };
    let mut prepared = MaybeUninit::uninit();
    if let Err(status) = unsafe {
        FormalRuntime::preflight_formal_active_pm_wait_into(
            runtime,
            execution,
            request,
            scheduler_target,
            prepared.as_mut_ptr(),
        )
    } {
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    let prepared_target_start = unsafe { &*prepared.as_ptr() }.target_start();
    let publication_plan = match (&target, prepared_target_start) {
        (Some(target), Some(target_start)) => Some(
            match unsafe { &*publication }.preflight_formal_active_wait_switch(
                execution,
                target,
                target_start,
                target.address_space_satp(),
            ) {
                Ok(plan) => plan,
                Err(status) => {
                    unsafe { abort_prepared_wait(prepared.as_mut_ptr()) };
                    return_formal_reply(
                        runtime,
                        execution,
                        trapped_frame,
                        continuation,
                        formal_trap_failure(status),
                    )
                }
            },
        ),
        (None, _) => None,
        (Some(_), None) => {
            unsafe { abort_prepared_wait(prepared.as_mut_ptr()) };
            return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(KernelStatus::StalePermit),
            )
        }
    };
    if !formal_trap_hardware_matches(execution, trapped_frame) {
        unsafe { abort_prepared_wait(prepared.as_mut_ptr()) };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(KernelStatus::StalePermit),
        );
    }
    let commit = match unsafe {
        FormalRuntime::commit_formal_block_wait_in_place(runtime, prepared.as_mut_ptr())
    } {
        Err(status) => return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        ),
        Ok(commit) => commit,
    };
    match (publication_plan, commit) {
        (None, crate::production_runtime::FormalBootWaitCommit::Immediate(result)) => {
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        (
            None,
            crate::production_runtime::FormalBootWaitCommit::Waiting {
                wait,
                address_space: Some(address_space),
                target_start: None,
            },
        ) => {
            let publication_plan = resumable_plan.unwrap_or_else(|| formal_runtime_stop());
            let pm_frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
            commit_formal_trap_block(pm_frame, continuation);
            unsafe {
                commit_formal_resumable_wait_deschedule(
                    runtime,
                    publication,
                    publication_plan,
                    address_space,
                    wait,
                )
            }
        }
        (None, crate::production_runtime::FormalBootWaitCommit::Waiting { .. }) => {
            formal_runtime_stop()
        }
        (Some(publication_plan), commit) => match commit {
            crate::production_runtime::FormalBootWaitCommit::Immediate(result) => {
                return_formal_reply(runtime, execution, trapped_frame, continuation, result)
            }
            crate::production_runtime::FormalBootWaitCommit::Waiting {
                wait,
                address_space,
                target_start: committed_target,
            } => {
                let address_space = address_space.unwrap_or_else(|| formal_runtime_stop());
                assert_eq!(committed_target, prepared_target_start);
                unsafe {
                    commit_formal_active_wait(
                        runtime,
                        publication,
                        execution,
                        continuation,
                        publication_plan,
                        address_space,
                        wait,
                    )
                }
            }
        },
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_pm_bootstrap_audit_wait(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    request: shared::kernel_abi::WaitControlRequest,
) -> ! {
    let mut prepared = MaybeUninit::uninit();
    if let Err(status) = unsafe {
        FormalRuntime::preflight_formal_audit_wait_switch_into(
            runtime,
            execution,
            request,
            prepared.as_mut_ptr(),
        )
    } {
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    let prepared_target_start = unsafe { &*prepared.as_ptr() }
        .target_start()
        .unwrap_or_else(|| formal_runtime_stop());
    let publication_plan = unsafe { &*publication }.preflight_formal_wait_switch(
        execution,
        prepared_target_start,
        unsafe { &*prepared.as_ptr() }.target_satp(),
    );
    let publication_plan = match publication_plan {
        Ok(plan) => plan,
        Err(status) => {
            unsafe { abort_prepared_wait(prepared.as_mut_ptr()) };
            return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            )
        }
    };
    if !formal_trap_hardware_matches(execution, trapped_frame) {
        unsafe { abort_prepared_wait(prepared.as_mut_ptr()) };
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(KernelStatus::StalePermit),
        );
    }
    match unsafe {
        FormalRuntime::commit_formal_block_wait_in_place(runtime, prepared.as_mut_ptr())
    } {
        Ok(crate::production_runtime::FormalBootWaitCommit::Immediate(result)) => {
            return_formal_reply(runtime, execution, trapped_frame, continuation, result)
        }
        Err(status) => return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        ),
        Ok(crate::production_runtime::FormalBootWaitCommit::Waiting {
            wait,
            address_space: Some(address_space),
            target_start: Some(target_start),
        }) => {
            assert_eq!(target_start, publication_plan.target_start());
            let pm_frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
            commit_formal_trap_block(pm_frame, continuation);
            let publication = unsafe { &mut *publication };
            publication.commit_formal_waiting(&publication_plan, wait);
            unsafe {
                FormalRuntime::commit_formal_address_space_switch(
                    runtime,
                    address_space,
                    |target_satp| {
                        let target_satp = target_satp.unwrap_or_else(|| formal_runtime_stop());
                        write_satp(target_satp as u64);
                        core::arch::asm!("sfence.vma", options(nostack));
                    },
                )
            };
            let next = publication.commit_formal_wait_switch(publication_plan);
            if read_satp() != next.address_space_satp() as u64
                || read_stvec() != formal_trap_entry as *const () as usize as u64
                || read_sscratch() != 0
                || read_sie() != 0
                || read_sstatus() != KERNEL_BOOTSTRAP_ENTRY_VSSTATUS
                || publication.exact_current_handles(&next).is_err()
            {
                formal_runtime_stop();
            }
            unsafe { formal_restore_leaf() }
        }
        Ok(crate::production_runtime::FormalBootWaitCommit::Waiting { .. }) => {
            formal_runtime_stop()
        }
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_boot_root_ready(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    current_route: FormalCurrentRoute,
    ready_contract_digest: [u8; 32],
) -> ! {
    match current_route {
        #[cfg(feature = "c4-memory-import")]
        FormalCurrentRoute::Dynamic | FormalCurrentRoute::DynamicTerminalOnly => formal_runtime_stop(),
        FormalCurrentRoute::Ordinary => unsafe {
            formal_handle_ordinary_boot_root_ready(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                ready_contract_digest,
            )
        },
        FormalCurrentRoute::Pm => unsafe {
            formal_handle_pm_boot_root_ready(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                ready_contract_digest,
            )
        },
        FormalCurrentRoute::MmArmed => unsafe {
            formal_handle_mm_first_boot_root_ready(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                ready_contract_digest,
            )
        },
        FormalCurrentRoute::MmActive => unsafe {
            formal_handle_mm_replay_boot_root_ready(
                runtime,
                publication,
                execution,
                trapped_frame,
                continuation,
                ready_contract_digest,
            )
        },
        FormalCurrentRoute::PmTerminalOnly => formal_runtime_stop(),
        FormalCurrentRoute::OrdinaryTerminalOnly => formal_runtime_stop(),
        FormalCurrentRoute::MmTerminalOnly => formal_runtime_stop(),
    }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_ordinary_boot_root_ready(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    ready_contract_digest: [u8; 32],
) -> ! {
    let mut prepared = MaybeUninit::uninit();
    if let Err(status) = unsafe {
        FormalRuntime::preflight_formal_ordinary_boot_root_ready_into(
            runtime,
            execution,
            ready_contract_digest,
            prepared.as_mut_ptr(),
        )
    } {
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    let mut future = MaybeUninit::uninit();
    if let Err(status) = unsafe {
        (&*publication).preflight_formal_future_wake_batch_into(
            (&*prepared.as_ptr()).wait_preview(),
            future.as_mut_ptr(),
        )
    } {
        return_formal_reply(
            runtime,
            execution,
            trapped_frame,
            continuation,
            formal_trap_failure(status),
        );
    }
    let future = unsafe { future.assume_init_mut() };
    if unsafe { (&*prepared.as_ptr()).wakes() } != future.wakes() {
        formal_runtime_stop();
    }
    unsafe {
        FormalRuntime::commit_formal_ordinary_boot_root_ready_in_place(
            runtime,
            prepared.as_mut_ptr(),
        );
    }
    #[cfg(feature = "formal-m1")]
    {
        let generation = unsafe { FormalRuntime::preflight_formal_resumable_idle_generation(runtime) }
            .unwrap_or_else(|_| formal_runtime_stop());
        unsafe { FormalRuntime::refresh_formal_local_workspace_binding(runtime, generation) }
            .unwrap_or_else(|_| formal_runtime_stop());
    }
    let current_frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
    commit_formal_trap_reply(
        current_frame,
        continuation,
        formal_trap_failure(KernelStatus::Success),
    );
    let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
    unsafe { (&mut *publication).commit_formal_future_wake_batch_in_place(waits, future) };
    unsafe { formal_restore_leaf() }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_pm_boot_root_ready(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    ready_contract_digest: [u8; 32],
) -> ! {
    let publication = unsafe { &*publication };
    let table = publication
        .exact_current_handles(execution)
        .unwrap_or_else(|_| formal_runtime_stop());
    let result = match unsafe {
        FormalRuntime::dispatch_formal_pm_boot_root_ready(
            runtime,
            execution,
            table,
            ready_contract_digest,
        )
    } {
        Ok(wakes) => {
            if !wakes.as_slice().is_empty() {
                formal_runtime_stop();
            }
            drop(wakes);
            formal_trap_failure(KernelStatus::Success)
        }
        Err(status) => formal_trap_failure(status),
    };
    return_formal_reply(runtime, execution, trapped_frame, continuation, result)
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_mm_first_boot_root_ready(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    ready_contract_digest: [u8; 32],
) -> ! {
    unsafe { &*publication }
        .exact_current_handles(execution)
        .unwrap_or_else(|_| formal_runtime_stop());
    let target = unsafe { FormalRuntime::preflight_formal_mm_ready_target(runtime, execution) }
        .unwrap_or_else(|_| formal_runtime_stop());
    let publication_plan = unsafe { &*publication }
        .preflight_formal_mm_ready_switch(execution, target.pm_start, target.target_satp())
        .unwrap_or_else(|_| formal_runtime_stop());
    let wake = unsafe {
        FormalRuntime::preflight_formal_mm_ready_wait(
            runtime,
            target.pm_start,
            publication_plan.pm_wait(),
        )
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    if wake.pm_wait() != publication_plan.pm_wait() || wake.pm_start() != target.pm_start {
        formal_runtime_stop();
    }
    // First MM Ready has no concurrent Start transaction. Keep its health/wake result in the
    // existing same-trap scratch rather than retaining it across the deep handoff call graph.
    let scratch = formal_mm_start_scratch_ptr();
    unsafe { FormalMmStartScratch::claim_writing(scratch) };
    let commit_slot =
        unsafe { core::ptr::addr_of_mut!((*scratch).prepared) }.cast::<MaybeUninit<_>>();
    match unsafe {
        FormalRuntime::dispatch_formal_mm_boot_root_ready(
            runtime,
            execution,
            wake,
            ready_contract_digest,
            &mut *commit_slot,
        )
    } {
        Ok(()) => {}
        Err(crate::production_runtime::FormalMmReadyDispatchError::Retry { status, .. }) => {
            // A typed retry is the only recoverable first-MM result. The PM wait/publication
            // plans above were effect-free; do not take its result, publish readiness, or switch
            // address spaces. The same MM owns the retry and advances this ecall exactly once.
            unsafe { FormalMmStartScratch::empty(scratch) };
            return_formal_reply(
                runtime,
                execution,
                trapped_frame,
                continuation,
                formal_trap_failure(status),
            );
        }
        Err(crate::production_runtime::FormalMmReadyDispatchError::Fatal(_)) => {
            formal_runtime_stop()
        }
    }
    let commit = unsafe { (&*commit_slot).assume_init_ref() };
    if commit.wakes().as_slice() != [publication_plan.pm_wait()] {
        formal_runtime_stop();
    }
    unsafe { FormalMmStartScratch::empty(scratch) };
    let wait_result = unsafe {
        FormalRuntime::take_formal_mm_ready_wait_result(runtime, publication_plan.pm_wait())
    }
    .unwrap_or_else(|_| formal_runtime_stop());
    if wait_result.status != KernelStatus::Success
        || wait_result.spec_index != 0
        || wait_result.readiness & START_PERMIT_READY_COMMIT_ELIGIBLE == 0
        || wait_result.readiness & START_PERMIT_READY_TERMINAL != 0
    {
        formal_runtime_stop();
    }
    // MM is the syscall author: it receives its one Success reply before the
    // current AS changes.  PM receives the saved wait result without advancing its
    // old WaitOne `sepc` a second time.
    let mm_frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
    commit_formal_trap_reply(
        mm_frame,
        continuation,
        formal_trap_failure(KernelStatus::Success),
    );
    let publication_mut = unsafe { &mut *publication };
    publication_mut.commit_formal_mm_ready_mm_ready(&publication_plan);
    let pm_frame = unsafe { &mut *(publication_plan.pm_frame as *mut NativeTrapFrame) };
    pm_frame.regs[10] = wait_result.status as usize;
    pm_frame.regs[11] = wait_result.user_key as usize;
    pm_frame.regs[12] = wait_result.readiness_sequence as usize;
    pm_frame.regs[13] =
        pack_wait_observation(wait_result.spec_index, wait_result.readiness) as usize;
    publication_mut.commit_formal_mm_ready_pm_ready(&publication_plan);
    unsafe {
        FormalRuntime::commit_formal_address_space_switch(
            runtime,
            target.address_space,
            |target_satp| {
                let target_satp = target_satp.unwrap_or_else(|| formal_runtime_stop());
                write_satp(target_satp as u64);
                core::arch::asm!("sfence.vma", options(nostack));
            },
        )
    };
    let next = publication_mut.commit_formal_mm_ready_pm_running(publication_plan);
    if read_satp() != next.address_space_satp() as u64
        || read_stvec() != formal_trap_entry as *const () as usize as u64
        || read_sscratch() != 0
        || read_sie() != 0
        || read_sstatus() != KERNEL_BOOTSTRAP_ENTRY_VSSTATUS
        || publication_mut.exact_current_handles(&next).is_err()
    {
        formal_runtime_stop();
    }
    unsafe { formal_restore_leaf() }
}

#[cfg(target_arch = "riscv64")]
#[inline(never)]
unsafe fn formal_handle_mm_replay_boot_root_ready(
    runtime: *mut FormalRuntime,
    publication: *mut FormalPublicationState,
    execution: &FormalFirstVuExecution,
    trapped_frame: &NativeTrapFrame,
    continuation: PreparedFormalTrapContinuation,
    ready_contract_digest: [u8; 32],
) -> ! {
    let table = unsafe { &*publication }
        .exact_current_handles(execution)
        .unwrap_or_else(|_| formal_runtime_stop());
    let result = match unsafe {
        FormalRuntime::observe_formal_committed_mm_boot_root_ready(
            runtime,
            execution,
            table,
            ready_contract_digest,
        )
    } {
        Ok(_) => formal_trap_failure(KernelStatus::Success),
        Err(status) => formal_trap_failure(status),
    };
    return_formal_reply(runtime, execution, trapped_frame, continuation, result)
}

#[cfg(target_arch = "riscv64")]
#[no_mangle]
#[inline(never)]
pub extern "C" fn formal_runtime_dispatch_rust() -> ! {
    assert_formal_terminal_scratch_empty();
    let storage = FORMAL_RUNTIME_STORAGE
        .0
        .get()
        .cast::<FormalRuntimeStorage>();
    let runtime = unsafe { core::ptr::addr_of_mut!((*storage).runtime) };
    let (current_route, execution) = unsafe {
        match FormalRuntime::validate_formal_current_mm_trap(runtime) {
            Ok(execution) => (FormalCurrentRoute::MmArmed, execution),
            Err(_) => match FormalRuntime::validate_formal_current_committed_mm_trap(runtime) {
                Ok(execution) => (FormalCurrentRoute::MmActive, execution),
                Err(_) => match FormalRuntime::validate_formal_current_pm_trap(runtime) {
                    Ok(execution) => (FormalCurrentRoute::Pm, execution),
                    Err(_) => match FormalRuntime::validate_formal_unhealthy_pm_trap(runtime) {
                        Ok(execution) => (FormalCurrentRoute::PmTerminalOnly, execution),
                        Err(_) => {
                            match FormalRuntime::validate_formal_current_active_root_trap(runtime) {
                                Ok((execution, true)) => (FormalCurrentRoute::MmActive, execution),
                                Ok((execution, false)) => (FormalCurrentRoute::Ordinary, execution),
                                Err(_) => match ProductionRuntimeAuthority::
                                    validate_formal_current_terminal_root_trap(runtime)
                                {
                                    Ok((execution, _)) => {
                                        (FormalCurrentRoute::OrdinaryTerminalOnly, execution)
                                    }
                                    Err(_) => match FormalRuntime::validate_formal_unhealthy_mm_trap(runtime) {
                                        Ok(execution) => (FormalCurrentRoute::MmTerminalOnly, execution),
                                        Err(_) => {
                                            #[cfg(feature = "c4-memory-import")]
                                            {
                                                match FormalRuntime::validate_formal_current_ordinary_system_trap(runtime) {
                                                    Ok((execution, false)) => (FormalCurrentRoute::Dynamic, execution),
                                                    Ok((execution, true)) => (FormalCurrentRoute::DynamicTerminalOnly, execution),
                                                    Err(_) => formal_runtime_stop(),
                                                }
                                            }
                                            #[cfg(not(feature = "c4-memory-import"))]
                                            formal_runtime_stop()
                                        },
                                    },
                                },
                            }
                        }
                    },
                },
            },
        }
    };
    let pm_current = matches!(
        current_route,
        FormalCurrentRoute::Pm | FormalCurrentRoute::PmTerminalOnly
    );
    let mm_current = matches!(
        current_route,
        FormalCurrentRoute::MmArmed
            | FormalCurrentRoute::MmActive
            | FormalCurrentRoute::MmTerminalOnly
    );
    let mm_armed = matches!(current_route, FormalCurrentRoute::MmArmed);
    let pm_terminal_only = matches!(current_route, FormalCurrentRoute::PmTerminalOnly);
    let ordinary_current = matches!(
        current_route,
        FormalCurrentRoute::Ordinary | FormalCurrentRoute::OrdinaryTerminalOnly
    );
    let ordinary_terminal_only = matches!(current_route, FormalCurrentRoute::OrdinaryTerminalOnly);
    #[cfg(feature = "c4-memory-import")]
    let dynamic_current = matches!(current_route, FormalCurrentRoute::Dynamic | FormalCurrentRoute::DynamicTerminalOnly);
    #[cfg(not(feature = "c4-memory-import"))]
    let dynamic_current = false;
    let publication = unsafe { core::ptr::addr_of_mut!((*storage).publication) };
    let frame = unsafe { *(execution.frame() as *const NativeTrapFrame) };
    if !formal_trap_hardware_matches(&execution, &frame) {
        formal_runtime_stop();
    }
    match classify_formal_trap_cause(&frame) {
        FormalTrapCause::InvariantBreach => formal_runtime_stop(),
        FormalTrapCause::SupervisorExternal => unsafe {
            formal_handle_active_external_interrupt(
                runtime,
                publication,
                execution,
                &frame,
                current_route,
            )
        },
        FormalTrapCause::SynchronousFatal { code }
            if matches!(code, 12 | 13 | 15)
                && matches!(
                    current_route,
                    FormalCurrentRoute::Pm | FormalCurrentRoute::Ordinary
                ) =>
        unsafe {
            formal_handle_memory_fault(
                runtime,
                publication,
                &execution,
                &frame,
                current_route,
                code,
            )
        },
        FormalTrapCause::SynchronousFatal { code }
            if pm_current || ordinary_current || mm_current || dynamic_current =>
        unsafe {
            formal_handle_terminal_fatal(
                runtime,
                publication,
                &execution,
                &frame,
                current_route,
                code,
            )
        },
        FormalTrapCause::SynchronousFatal { .. } => formal_runtime_stop(),
        FormalTrapCause::UserEcall => {}
    }

    let continuation =
        preflight_formal_trap_continuation(&frame).unwrap_or_else(|_| formal_runtime_stop());
    #[cfg(feature = "formal-m1")]
    unsafe { formal_progress_active_local_workspace(runtime, publication) }
        .unwrap_or_else(|_| formal_runtime_stop());
    let wait_progress = match current_route {
        FormalCurrentRoute::MmTerminalOnly | FormalCurrentRoute::PmTerminalOnly
            | FormalCurrentRoute::OrdinaryTerminalOnly => unsafe {
                (&mut *publication).project_completed_waits(&mut *FormalRuntime::waits_ptr(runtime))
            },
        #[cfg(feature = "c4-memory-import")]
        FormalCurrentRoute::DynamicTerminalOnly => unsafe {
            (&mut *publication).project_completed_waits(&mut *FormalRuntime::waits_ptr(runtime))
        },
        _ => {
            let now = unsafe { FormalRuntime::formal_boot_now(runtime) }
                .unwrap_or_else(|_| formal_runtime_stop());
            unsafe { (&mut *publication).progress_active_waits(
                &mut *FormalRuntime::waits_ptr(runtime), now) }
        }
    };
    wait_progress.unwrap_or_else(|_| formal_runtime_stop());
    // The original MM service responds to a rejected operation by faulting through its
    // entry-contract failure path. No ecall, including malformed input, gains Active authority.
    if current_route == FormalCurrentRoute::MmTerminalOnly {
        let after = unsafe { FormalRuntime::validate_formal_unhealthy_mm_trap(runtime) }
            .unwrap_or_else(|_| formal_runtime_stop());
        return_formal_revalidated_terminal_reply(
            &execution,
            after,
            &frame,
            continuation,
            formal_trap_failure(KernelStatus::ProcessExiting),
        );
    }
    let words = shared::kernel_abi::TrapRequestWords {
        words: [
            frame.regs[10] as u64,
            frame.regs[11] as u64,
            frame.regs[12] as u64,
            frame.regs[13] as u64,
            frame.regs[14] as u64,
            frame.regs[15] as u64,
            frame.regs[16] as u64,
        ],
    };
    let decoded = shared::kernel_abi::decode_request(frame.regs[17] as u64, words);
    // Unhealthy PM may declare its own exit. Its in-flight bootstrap/idle code may first
    // request Clock, Wait or another capability: reject before dispatch so the original PM
    // error path can submit ProcessExitDeclare without reopening any Active operation.
    if pm_terminal_only
        && !(matches!(
            decoded,
            Ok(shared::kernel_abi::DecodedKernelRequest::CurrentExecution(
                shared::kernel_abi::CurrentExecutionRequest::ProcessExitDeclare { .. }
            ))
        ) || matches!(
            decoded,
            Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
                if request.target.decode().is_some_and(|parts| parts.kind == HandleType::StartPermit)
                    && (request.control.operation() == shared::kernel_abi::START_PERMIT_OPERATION_COMMIT
                        || request.control.operation() == shared::kernel_abi::START_PERMIT_OPERATION_ACQUIRE_TARGET_PROCESS
                        || request.control.operation() == shared::kernel_abi::META_OPERATION_CLOSE)
                    || request.target.decode().is_some_and(|parts| parts.kind == HandleType::Process)
                        && request.control.operation() == shared::kernel_abi::META_OPERATION_CLOSE
        ))
    {
        let after = unsafe { FormalRuntime::validate_formal_unhealthy_pm_trap(runtime) }
            .unwrap_or_else(|_| formal_runtime_stop());
        return_formal_revalidated_terminal_reply(
            &execution,
            after,
            &frame,
            continuation,
            formal_trap_failure(KernelStatus::ProcessExiting),
        );
    }
    // A live ordinary successor may still be in its original startup or service loop after
    // another root's loss. Reject nonterminal work without effects so its own failure path
    // can declare ReadyFailed/Exit; scheduling order does not grant Active authority.
    if ordinary_terminal_only
        && !matches!(
            decoded,
            Ok(shared::kernel_abi::DecodedKernelRequest::CurrentExecution(
                shared::kernel_abi::CurrentExecutionRequest::ProcessExitDeclare { .. }
            )) | Ok(shared::kernel_abi::DecodedKernelRequest::CurrentExecution(
                shared::kernel_abi::CurrentExecutionRequest::BootRootReadyFailed {
                    mm_stage: None,
                    ..
                }
            ))
        )
        && !matches!(
            decoded,
            Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))
                if crate::production_runtime::validate_formal_invocation_close_request(request)
                    .is_ok()
                    || {
                        #[cfg(feature = "c4-memory-import")]
                        { request.control.operation() == shared::kernel_abi::META_OPERATION_CLOSE
                            && crate::capability::validate_source_meta_request(request).is_ok() }
                        #[cfg(not(feature = "c4-memory-import"))]
                        { false }
                    }
        )
    {
        return_formal_ordinary_terminal_reply(
            runtime,
            &execution,
            &frame,
            continuation,
            formal_trap_failure(KernelStatus::ProcessExiting),
        );
    }
    #[cfg(feature = "c4-memory-import")]
    if dynamic_current {
        let terminal_only = current_route == FormalCurrentRoute::DynamicTerminalOnly;
        if let Some(status) = formal_dynamic_request_failure(terminal_only, decoded) {
            let result = formal_trap_failure(status);
            if terminal_only {
                return_formal_dynamic_terminal_reply(runtime, &execution, &frame, continuation, result);
            }
            return_formal_reply(runtime, &execution, &frame, continuation, result);
        }
    }
    match decoded {
        // The current launch contract publishes exactly one initial integer thread. Its
        // ThreadExit is the original single-thread 1 -> 0 Process D90 contract.
        Ok(shared::kernel_abi::DecodedKernelRequest::CurrentExecution(
            shared::kernel_abi::CurrentExecutionRequest::ThreadExit { status },
        )) if dynamic_current => unsafe {
            formal_handle_process_exit(runtime, publication, &execution, &frame, current_route, status)
        },
        Ok(shared::kernel_abi::DecodedKernelRequest::CurrentExecution(
            shared::kernel_abi::CurrentExecutionRequest::ProcessExitDeclare {
                status,
                requested_reason: _,
            },
        )) if pm_current || ordinary_current || dynamic_current => unsafe {
            formal_handle_process_exit(
                runtime,
                publication,
                &execution,
                &frame,
                current_route,
                status,
            )
        },
        Ok(shared::kernel_abi::DecodedKernelRequest::CurrentExecution(
            shared::kernel_abi::CurrentExecutionRequest::BootRootReadyFailed {
                status,
                mm_stage: None,
                failure_digest,
            },
        )) if pm_current => unsafe {
            formal_handle_ready_failed(
                runtime,
                publication,
                &execution,
                &frame,
                continuation,
                current_route,
                status,
                failure_digest,
            )
        },
        Ok(shared::kernel_abi::DecodedKernelRequest::CurrentExecution(
            shared::kernel_abi::CurrentExecutionRequest::BootRootReadyFailed {
                status,
                mm_stage: None,
                failure_digest,
            },
        )) if ordinary_current => unsafe {
            formal_handle_ready_failed(
                runtime,
                publication,
                &execution,
                &frame,
                continuation,
                current_route,
                status,
                failure_digest,
            )
        },
        Ok(shared::kernel_abi::DecodedKernelRequest::CurrentExecution(
            shared::kernel_abi::CurrentExecutionRequest::BootRootReadyFailed {
                mm_stage: Some(_),
                ..
            },
        )) if pm_current || ordinary_current => return_formal_reply(
            runtime,
            &execution,
            &frame,
            continuation,
            formal_trap_failure(KernelStatus::OperationDenied),
        ),
        Err(status) => return_formal_reply(
            runtime,
            &execution,
            &frame,
            continuation,
            formal_trap_failure(status),
        ),
        Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request)) => unsafe {
            match current_route {
                FormalCurrentRoute::MmArmed | FormalCurrentRoute::MmActive => {
                    formal_handle_mm_capability(
                        runtime,
                        publication,
                        &execution,
                        &frame,
                        continuation,
                        current_route,
                        request,
                    )
                }
                #[cfg(feature = "c4-memory-import")]
                FormalCurrentRoute::Dynamic => {
                    formal_handle_ordinary_capability(runtime, publication, &execution, &frame,
                        continuation, current_route, request)
                }
                FormalCurrentRoute::Ordinary | FormalCurrentRoute::OrdinaryTerminalOnly => {
                    formal_handle_ordinary_capability(
                        runtime,
                        publication,
                        &execution,
                        &frame,
                        continuation,
                        current_route,
                        request,
                    )
                }
                FormalCurrentRoute::Pm | FormalCurrentRoute::PmTerminalOnly => {
                    formal_handle_pm_capability(
                        runtime,
                        publication,
                        &execution,
                        &frame,
                        continuation,
                        current_route,
                        request,
                    )
                }
                _ => formal_runtime_stop(),
            }
        },
        Ok(shared::kernel_abi::DecodedKernelRequest::CurrentExecution(
            shared::kernel_abi::CurrentExecutionRequest::Yield,
        )) if pm_current || mm_current || ordinary_current || dynamic_current => unsafe {
            formal_handle_yield(runtime, publication, &execution, &frame, continuation)
        },
        #[cfg(feature = "c4-memory-import")]
        Ok(shared::kernel_abi::DecodedKernelRequest::CurrentExecution(
            shared::kernel_abi::CurrentExecutionRequest::PmDiscoverReclaimTarget {
                cursor,
                deadline,
            },
        )) if pm_current => unsafe {
            let result = FormalRuntime::dispatch_formal_ordinary_pm_discovery(
                runtime, &execution, cursor, deadline,
            )
            .unwrap_or_else(formal_trap_failure);
            return_formal_reply(runtime, &execution, &frame, continuation, result)
        },
        Ok(shared::kernel_abi::DecodedKernelRequest::WaitControl(request)) => unsafe {
            formal_handle_wait(
                runtime,
                publication,
                &execution,
                &frame,
                continuation,
                current_route,
                request,
            )
        },
        Ok(shared::kernel_abi::DecodedKernelRequest::CurrentExecution(
            shared::kernel_abi::CurrentExecutionRequest::BootInstallFaultReplyKey { source },
        )) if ordinary_current => unsafe {
            formal_handle_boot_fault_key_install(runtime, &execution, &frame, continuation, source)
        },
        Ok(shared::kernel_abi::DecodedKernelRequest::CurrentExecution(
            shared::kernel_abi::CurrentExecutionRequest::BootRootReady {
                ready_contract_digest,
            },
        )) => unsafe {
            formal_handle_boot_root_ready(
                runtime,
                publication,
                &execution,
                &frame,
                continuation,
                current_route,
                ready_contract_digest,
            )
        },
        Ok(_) => return_formal_reply(
            runtime,
            &execution,
            &frame,
            continuation,
            formal_trap_failure(KernelStatus::UnsupportedOperation),
        ),
    }
}

#[cfg(target_arch = "riscv64")]
fn read_scause() -> u64 {
    let value;
    unsafe {
        core::arch::asm!("csrr {value}, scause", value = out(reg) value, options(nomem, nostack));
    }
    value
}

#[cfg(target_arch = "riscv64")]
fn read_stval() -> u64 {
    let value;
    unsafe {
        core::arch::asm!("csrr {value}, stval", value = out(reg) value, options(nomem, nostack));
    }
    value
}

#[cfg(target_arch = "riscv64")]
fn read_sstatus() -> u64 {
    let value;
    unsafe {
        core::arch::asm!("csrr {value}, sstatus", value = out(reg) value, options(nomem, nostack));
    }
    value
}

#[cfg(target_arch = "riscv64")]
fn read_sepc() -> u64 {
    let value;
    unsafe {
        core::arch::asm!("csrr {value}, sepc", value = out(reg) value, options(nomem, nostack));
    }
    value
}

#[cfg(target_arch = "riscv64")]
fn read_sp() -> usize {
    let value;
    unsafe {
        core::arch::asm!("mv {value}, sp", value = out(reg) value, options(nomem, nostack));
    }
    value
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::boxed::Box;
    use std::format;

    use crate::lifecycle::FormalFirstVuExecution;

    use super::*;

    #[cfg(feature = "source-caller-host")]
    mod pm_current_tests { include!("formal_runtime_pm_current_tests.rs"); }

    struct PublicationFixture {
        state: MaybeUninit<FormalPublicationState>,
        waits: ProductionWaitCore,
    }

    impl PublicationFixture {
        fn new() -> Box<Self> {
            let mut fixture = Box::<Self>::new_uninit();
            unsafe {
                let target = fixture.as_mut_ptr();
                FormalPublicationState::init_in_place(
                    core::ptr::addr_of_mut!((*target).state).cast::<FormalPublicationState>(),
                    1,
                    0x8000_0000_0000_0042,
                );
                core::ptr::addr_of_mut!((*target).waits).write(ProductionWaitCore::new());
                fixture.assume_init()
            }
        }

        fn token(&mut self) -> FormalProcessPublication {
            unsafe { FormalProcessPublication::new(self.state.as_mut_ptr(), &mut self.waits) }
        }
    }

    fn object(kind: HandleType, slot: u32, generation: u32) -> ObjectRef {
        ObjectRef::new(kind, slot, generation).unwrap()
    }

    #[test]
    fn seed_dependency_d90_uses_actual_life_formal_publication_and_ledger() {
        use crate::wait::{WaitSpec, WaitStart};
        // Mechanical owner integration, not authenticated M1 boot or MM Ready/control evidence.
        // Only the scheduler cursor and saved Waiting continuations are test setup; canonical
        // Process/Thread/StartFact, handles, fault views and wait identities come from owners.
        let mut fixture = PublicationFixture::new();
        let state = fixture.state.as_mut_ptr();
        let waits = core::ptr::addr_of_mut!(fixture.waits);
        let token = fixture.token();
        let (mut ledger, mut life, mut fault, _resident, starts, plans, source) = unsafe {
            crate::boot_generation_ledger::runtime_gate_tests::scheduler_joint_owners(token, waits)
        };
        let admit = |target: &PreparedFormalReadyTarget, prospective| {
            let start = life.start_fact_ref(target.process)?;
            if start.thread != target.thread {
                return Err(KernelStatus::StalePermit);
            }
            ledger.preflight_started_root_execution_availability(start, prospective)
        };
        let dependent = unsafe { &*state }
            .preflight_formal_ready_target(starts[3].process, starts[3].thread)
            .unwrap();
        let independent = unsafe { &*state }
            .preflight_formal_ready_target(starts[4].process, starts[4].thread)
            .unwrap();
        assert_eq!(admit(&dependent, None), Ok(true));
        assert_eq!(admit(&dependent, Some(&plans[2])), Ok(false));
        assert_eq!(admit(&independent, Some(&plans[2])), Ok(true));
        assert_eq!(admit(&independent, Some(&plans[1])), Ok(false));
        // Read-only ring scan starting after the failed seed's actual frame. No VM activation
        // or running trap is claimed, and this cursor is restored before any D90 effect.
        unsafe {
            let publication = &mut *state;
            publication.current_thread = starts[2].thread.slot as usize;
            publication.current_context =
                core::ptr::addr_of!(publication.threads[2].frame) as usize;
            publication.current_address_space_satp = publication.processes[2].address_space_satp;
            publication.current_kernel_stack_top =
                core::ptr::addr_of!(publication.kernel_stacks[2]) as usize + KERNEL_STACK_BYTES;
            let next = publication
                .preflight_formal_next_ready_target(|target| admit(target, Some(&plans[2])))
                .unwrap();
            assert_eq!(
                (next.process, next.thread),
                (starts[4].process, starts[4].thread)
            );
            assert!(matches!(
                publication.preflight_formal_next_ready_target(|_| Err(KernelStatus::StalePermit)),
                Err(KernelStatus::StalePermit)
            ));
            publication.current_thread = INVALID_SLOT;
            publication.current_context = 0;
            publication.current_address_space_satp = 0;
            publication.current_kernel_stack_top = 0;
        }
        let mut ids = [None; 2];
        let observed_sequence = unsafe { &*waits }.source_snapshot(source).unwrap().0;
        for (offset, index) in [3, 4].into_iter().enumerate() {
            let key =
                ThreadKey::new(starts[index].thread.slot, starts[index].thread.generation).unwrap();
            let WaitStart::Prepared(id) = unsafe { &mut *waits }
                .prepare_wait(
                    key,
                    &[WaitSpec {
                        source,
                        interests: shared::kernel_abi::START_PERMIT_READY_TERMINAL,
                        observed_sequence,
                        user_key: index as u64,
                    }],
                    security::Deadline::new(100, 3),
                    security::Deadline::new(50, 3),
                )
                .unwrap()
            else {
                panic!("Prepared dependent permit has no terminal yet")
            };
            assert_eq!(
                unsafe { &mut *waits }.commit_wait(id, security::Deadline::new(51, 3)),
                Ok(crate::wait::WaitCommit::Waiting)
            );
            unsafe {
                (*state).threads[index].state = ThreadState::Waiting;
                (*state).threads[index].wait = Some(id);
            }
            ids[offset] = Some(id);
        }
        let mut arena = crate::endpoint::EndpointArena::<2, 2>::new();
        let mut endpoints =
            crate::endpoint::EndpointAuthority::new(&mut arena, unsafe { &mut *waits });
        let prepared = crate::boot_start::prepare_ordinary_boot_root_exit_d90(
            &ledger,
            life.as_ref(),
            &endpoints,
            &fault,
            starts[2].process,
            crate::lifecycle::ExitOperationId::new(70).unwrap(),
            crate::lifecycle::TerminationCause::Fault,
            crate::lifecycle::TerminationActor::Kernel,
            13,
        )
        .unwrap();
        assert_eq!(prepared.root_ref(), &plans[2]);
        let mut future = unsafe { &*state }
            .preflight_formal_future_wake_batch(prepared.wait_event_batch())
            .unwrap();
        assert_eq!(
            future.wakes().as_slice(),
            &[ids[0].unwrap(), ids[1].unwrap()]
        );
        let target = unsafe { &*state }
            .preflight_formal_readiness_preemption_target(&future, INVALID_SLOT, |target| {
                admit(target, Some(prepared.root_ref()))
            })
            .unwrap()
            .unwrap();
        assert_eq!(target.process, starts[4].process);
        let resume = unsafe { &*state }
            .preflight_formal_resumable_resume_target_after_future_wake(target, &future)
            .unwrap();
        let committed = crate::boot_start::commit_prevalidated_ordinary_boot_root_d90(
            &mut ledger,
            life.as_mut(),
            &mut endpoints,
            &mut fault,
            prepared,
        );
        assert_eq!(committed.wakes(), future.wakes());
        let termination = *committed.value();
        unsafe {
            (&mut *state)
                .commit_formal_future_wake_batch_in_place(endpoints.wait_core_mut(), &mut future)
        };
        assert_eq!(
            ledger.phase(),
            crate::boot_generation_ledger::BootGenerationPhase::Active
        );
        assert_eq!(life.termination_fact(starts[2].process), Ok(termination));
        assert_eq!(unsafe { (*state).threads[3].state }, ThreadState::Ready);
        assert_eq!(unsafe { (*state).threads[4].state }, ThreadState::Ready);
        assert_eq!(endpoints.wait_core().registration_count(), 0);
        for (offset, id) in ids.into_iter().flatten().enumerate() {
            assert!(matches!(
                endpoints.wait_core().preflight_take_result(id),
                Err(KernelStatus::StaleHandle)
            ));
            let frame = unsafe { &(*state).threads[offset + 3].frame };
            assert_eq!(frame.regs[10], KernelStatus::Success as usize);
            assert_eq!(frame.regs[11], offset + 3);
            assert_eq!(frame.regs[12], usize::MAX);
            assert_eq!(
                frame.regs[13],
                shared::kernel_abi::pack_wait_observation(
                    0,
                    shared::kernel_abi::START_PERMIT_READY_TERMINAL
                ) as usize
            );
        }
        let dependent = unsafe { &*state }
            .preflight_formal_ready_target(starts[3].process, starts[3].thread)
            .unwrap();
        let independent = unsafe { &*state }
            .preflight_formal_ready_target(starts[4].process, starts[4].thread)
            .unwrap();
        assert_eq!(
            ledger.preflight_started_root_execution_availability(
                life.start_fact_ref(dependent.process).unwrap(),
                None
            ),
            Ok(false)
        );
        assert_eq!(
            ledger.preflight_started_root_execution_availability(
                life.start_fact_ref(independent.process).unwrap(),
                None
            ),
            Ok(true)
        );
        assert_eq!(
            ledger.preflight_started_root_execution_availability(&starts[4], Some(&plans[2])),
            Err(KernelStatus::StalePermit)
        );
        let unavailable = ledger.next_unavailable_seed_root_d90().unwrap().unwrap();
        assert_eq!(unavailable.root_index(), 3);
        assert_eq!(unavailable.process(), starts[3].process);
        assert_eq!(
            ledger.pending_seed_root_reclaim_mask(),
            Err(KernelStatus::WrongState)
        );
        // Host owner halves of idle restore. The hardware callback records the exact SATP;
        // no supervisor trap closure or native hardware execution is claimed by this fixture.
        let space = ObjectRef::new(
            HandleType::AddressSpace,
            starts[4].address_space.slot,
            starts[4].address_space.generation,
        )
        .unwrap();
        assert_eq!(
            life.switch_address_space(None, Some(space), 1, |_| {
                panic!("an unbound hart domain cannot switch hardware");
            }),
            Err(KernelStatus::ProviderDead)
        );
        life.adopt_schedulable_harts(1 << 1).unwrap();
        life.switch_address_space(None, Some(space), 1, |satp| {
            assert_eq!(satp, Some(target.address_space_satp));
        })
        .unwrap();
        let running = unsafe { &mut *state }.commit_formal_resumable_target_running(resume);
        let observed = life.current_formal_execution().unwrap();
        assert_eq!(observed.process(), running.process());
        assert_eq!(observed.thread(), running.thread());
        assert_eq!(observed.address_space_satp(), running.address_space_satp());
        assert_eq!(observed.frame(), running.frame());
        assert_eq!(observed.kernel_stack_top(), running.kernel_stack_top());
        assert_eq!(life.validate_current_formal_execution(&running), Ok(()));
        assert_eq!(running.process(), starts[4].process);
        let prepared = crate::boot_start::prepare_ordinary_boot_root_exit_d90(
            &ledger,
            life.as_ref(),
            &endpoints,
            &fault,
            starts[3].process,
            crate::lifecycle::ExitOperationId::new(71).unwrap(),
            crate::lifecycle::TerminationCause::Fault,
            crate::lifecycle::TerminationActor::Kernel,
            13,
        )
        .unwrap();
        let mut future = unsafe { &*state }
            .preflight_formal_future_wake_batch(prepared.wait_event_batch())
            .unwrap();
        let committed = crate::boot_start::commit_prevalidated_ordinary_boot_root_d90(
            &mut ledger,
            life.as_mut(),
            &mut endpoints,
            &mut fault,
            prepared,
        );
        assert_eq!(committed.wakes(), future.wakes());
        unsafe {
            (&mut *state)
                .commit_formal_future_wake_batch_in_place(endpoints.wait_core_mut(), &mut future)
        };
        assert_eq!(ledger.next_unavailable_seed_root_d90().unwrap(), None);
        assert_eq!(
            ledger.pending_seed_root_reclaim_mask(),
            Ok((1 << 2) | (1 << 3))
        );
        assert_eq!(life.start_fact(starts[4].process), Ok(starts[4]));
        assert_eq!(life.start_fact(starts[1].process), Ok(starts[1]));
        assert_eq!(life.validate_current_formal_execution(&running), Ok(()));
        assert_eq!(ledger.health().unwrap().started_mask, 0b011111);
        assert_eq!(ledger.health().unwrap().ready_mask, 0b011101);
    }

    #[test]
    fn ready_mm_terminal_source_uses_original_handoff_control_after_seed_d90() {
        #[cfg(feature = "c4-memory-import")]
        use crate::wait::WaitObjectAccess;
        for foundation in [0b011, 0b111] {
            // Original production owners; finite bundle, policy and scripted resident gateway.
            // Host VM/publication halves do not prove a native trap or hardware boot closure.
            let mut storage = Box::<FormalRuntimeStorage>::new_uninit();
            let pointer = storage.as_mut_ptr();
            unsafe { FormalRuntimeStorage::init_in_place(pointer, 1, 0x8000_0000_0000_0042) };
            // Static owner model: this live fixture does not claim whole-generation teardown.
            let _storage = core::mem::ManuallyDrop::new(unsafe { storage.assume_init() });
            let runtime = unsafe { core::ptr::addr_of_mut!((*pointer).runtime) };
            let publication = unsafe { core::ptr::addr_of_mut!((*pointer).publication) };
            let starts = unsafe {
                crate::boot_generation::tests::prepare_formal_ready_mm_runtime(runtime, foundation)
            };
            let life = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) };
            life.adopt_schedulable_harts(1 << 1).unwrap();
            #[cfg(feature = "c4-memory-import")]
            {
                // The original HS-Committed anonymous boundary is a fixture input here, as in
                // anonymous_commit_publishes_with_ready_mm_then_captures_exact_fault. All later
                // fault, VM and publication transitions use these same production owners.
                let fault = unsafe { &mut *FormalRuntime::fault_ptr(runtime) };
                let request = crate::lifecycle::anonymous_test_request(starts[2]);
                let layout = life
                    .prepare_anonymous_layout(fault, starts[2], request)
                    .unwrap();
                life.commit_anonymous_layout(layout);
                let endpoints = crate::endpoint::EndpointAuthority::new(
                    unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
                    unsafe { &mut *FormalRuntime::waits_ptr(runtime) },
                );
                crate::boot_runtime::publish_ready_anonymous_layout(
                    unsafe { &*FormalRuntime::boot_generation_ptr(runtime) },
                    life,
                    unsafe { &*FormalRuntime::memory_control_ptr(runtime) },
                    &endpoints,
                    fault,
                    layout,
                    security::Deadline::new(1_002, 9),
                )
                .unwrap();
                let route = crate::boot_runtime::authorize_ready_boot_pager_binding(
                    unsafe { &*FormalRuntime::boot_generation_ptr(runtime) },
                    life,
                    unsafe { &*FormalRuntime::memory_control_ptr(runtime) },
                    &endpoints,
                    starts[2],
                    security::Deadline::new(1_002, 9),
                )
                .unwrap()
                .binding();
                let target = unsafe { &*publication }
                    .preflight_formal_ready_target(starts[2].process, starts[2].thread)
                    .unwrap();
                let blank = endpoints
                    .wait_core()
                    .preflight_publish_readiness_batch::<1>(&[])
                    .unwrap();
                let future = unsafe { &*publication }
                    .preflight_formal_future_wake_batch(&blank)
                    .unwrap();
                let resume = unsafe { &*publication }
                    .preflight_formal_resumable_resume_target_after_future_wake(target, &future)
                    .unwrap();
                let space = ObjectRef::new(
                    HandleType::AddressSpace,
                    starts[2].address_space.slot,
                    starts[2].address_space.generation,
                )
                .unwrap();
                life.switch_address_space(None, Some(space), 1, |satp| {
                    assert_eq!(satp, Some(target.address_space_satp));
                })
                .unwrap();
                let execution =
                    unsafe { &mut *publication }.commit_formal_resumable_target_running(resume);
                let frame = unsafe { &*(execution.frame() as *const NativeTrapFrame) };
                let capture = fault
                    .preflight_fault_capture(
                        ThreadKey::new(starts[2].thread.slot, starts[2].thread.generation).unwrap(),
                        request.gva,
                        frame.sepc as u64,
                        crate::fault::AccessKind::Read,
                        life.current_memory_fault_kind(starts[2], request.gva)
                            .unwrap(),
                        false,
                    )
                    .unwrap();
                assert_eq!(capture.route(), route);
                let source = endpoints
                    .resolve_wait_source(
                        route.endpoint,
                        security::Rights::from_bits(
                            shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE
                                | shared::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE,
                        ),
                        shared::kernel_abi::ENDPOINT_REQUEST_AVAILABLE,
                    )
                    .unwrap();
                let waits = endpoints.wait_core();
                let readiness = waits
                    .readiness_after_update(
                        source,
                        shared::kernel_abi::ENDPOINT_FAULT_AVAILABLE,
                        shared::kernel_abi::ENDPOINT_FAULT_AVAILABLE,
                    )
                    .unwrap();
                let preview = waits
                    .preflight_publish_readiness_batch::<1>(&[(source, readiness, false)])
                    .unwrap();
                let mut future = unsafe { &*publication }
                    .preflight_formal_future_wake_batch(&preview)
                    .unwrap();
                let deschedule = unsafe { &*publication }
                    .preflight_formal_resumable_deschedule(&execution)
                    .unwrap();
                let switch = life
                    .preflight_address_space_switch(Some(space), None, 1)
                    .unwrap();
                fault.validate_prepared_fault_capture(&capture).unwrap();
                fault.commit_fault_capture(capture);
                unsafe { &mut *publication }.commit_formal_fault_block_publish(&deschedule);
                drop(endpoints);
                let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
                let wakes = waits.commit_publish_readiness_batch(preview);
                assert_eq!(&wakes, future.wakes());
                unsafe {
                    (&mut *publication).commit_formal_future_wake_batch_in_place(waits, &mut future)
                };
                life.commit_address_space_switch(switch, |satp| assert_eq!(satp, None));
                unsafe { &mut *publication }.commit_formal_fault_block_clear(deschedule);
                assert!(unsafe { &*publication }.resumable_idle_publication());
                assert_eq!(fault.address_space_pending(starts[2].address_space), Ok(1));
            }
            let target = unsafe { &*publication }
                .preflight_formal_ready_target(starts[1].process, starts[1].thread)
                .unwrap();
            let blank = unsafe { &*FormalRuntime::waits_ptr(runtime) }
                .preflight_publish_readiness_batch::<1>(&[])
                .unwrap();
            let mut empty = unsafe { &*publication }
                .preflight_formal_future_wake_batch(&blank)
                .unwrap();
            let resume = unsafe { &*publication }
                .preflight_formal_resumable_resume_target_after_future_wake(target, &empty)
                .unwrap();
            let space = ObjectRef::new(
                HandleType::AddressSpace,
                starts[1].address_space.slot,
                starts[1].address_space.generation,
            )
            .unwrap();
            life.switch_address_space(None, Some(space), 1, |satp| {
                assert_eq!(satp, Some(target.address_space_satp));
            })
            .unwrap();
            let execution =
                unsafe { &mut *publication }.commit_formal_resumable_target_running(resume);
            assert_eq!(life.validate_current_formal_execution(&execution), Ok(()));
            assert_eq!(
                unsafe {
                    FormalRuntime::validate_formal_terminal_source(runtime, &execution, true)
                },
                Ok(())
            );
            assert!(matches!(
                unsafe { FormalRuntime::validate_formal_current_mm_trap(runtime) },
                Err(KernelStatus::WrongState)
            ));
            assert_eq!(
                unsafe {
                    FormalRuntime::validate_formal_terminal_source(runtime, &execution, false)
                },
                Err(KernelStatus::OperationDenied)
            );
            let ledger = unsafe { &mut *FormalRuntime::boot_generation_ptr(runtime) };
            let fault = unsafe { &mut *FormalRuntime::fault_ptr(runtime) };
            let mut endpoints = crate::endpoint::EndpointAuthority::new(
                unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
                unsafe { &mut *FormalRuntime::waits_ptr(runtime) },
            );
            #[cfg(feature = "c4-memory-import")]
            let (pager_terminal, pager_endpoint, pager_reply, pager_continuation) = {
                // Exact original MM table/route and authenticated FaultWait delivery. This host
                // control does not execute the RV64 CapInvoke/uaccess/trap-return wrapper.
                let table = unsafe { &*publication }
                    .exact_current_handles(&execution)
                    .unwrap();
                let handle = shared::system_boot::mm_system_memory_endpoint_handle();
                let capability = *table
                    .resolve(
                        handle,
                        HandleType::Endpoint,
                        security::Rights::from_bits(
                            shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE
                                | shared::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE,
                        ),
                    )
                    .unwrap();
                assert!(!capability.is_borrowed());
                assert_eq!(
                    table.unique_occupied_handle_for_object(capability.object),
                    Ok(Some((handle, capability)))
                );
                let binding = crate::boot_runtime::authorize_ready_boot_pager_binding(
                    ledger,
                    life,
                    unsafe { &*FormalRuntime::memory_control_ptr(runtime) },
                    &endpoints,
                    starts[2],
                    security::Deadline::new(1_002, 9),
                )
                .unwrap()
                .binding();
                assert_eq!(binding.endpoint, capability.object);
                assert_eq!(binding.pager, execution.process());
                let delivery = fault
                    .preflight_next_fault_delivery(
                        binding.endpoint,
                        execution.process(),
                        binding.epoch,
                    )
                    .unwrap();
                let context = *delivery.context();
                assert_eq!(context.process, starts[2].process);
                assert_eq!(context.thread, starts[2].thread);
                assert_eq!(context.address_space, starts[2].address_space);
                assert_eq!(context.lifecycle_epoch, starts[2].lifecycle_epoch);
                unsafe { &*publication }
                    .preflight_formal_fault_resume(&context)
                    .unwrap();
                let encoded = context.to_wire().unwrap().encode().unwrap();
                let wire = shared::fault_ipc::ReceivedFaultEnvelope::decode(&encoded).unwrap();
                assert_eq!(wire, context.to_wire().unwrap());
                assert!(fault
                    .authenticated_reply_context(
                        execution.process(),
                        binding.endpoint,
                        context.reply,
                        context.mapping_epoch,
                    )
                    .is_err());
                let source = endpoints
                    .resolve_wait_source(
                        binding.endpoint,
                        security::Rights::from_bits(
                            shared::kernel_abi::ENDPOINT_RIGHT_RECEIVE
                                | shared::kernel_abi::ENDPOINT_RIGHT_WAIT_RECEIVE,
                        ),
                        shared::kernel_abi::ENDPOINT_REQUEST_AVAILABLE,
                    )
                    .unwrap();
                assert_eq!(
                    fault.fault_delivery_available(
                        binding.endpoint,
                        execution.process(),
                        binding.epoch,
                        Some(context.fault),
                    ),
                    Ok(false)
                );
                let waits = endpoints.wait_core_mut();
                let readiness = waits
                    .readiness_after_update(source, shared::kernel_abi::ENDPOINT_FAULT_AVAILABLE, 0)
                    .unwrap();
                let preview = waits
                    .preflight_publish_readiness_batch::<1>(&[(source, readiness, false)])
                    .unwrap();
                let mut future = unsafe { &*publication }
                    .preflight_formal_future_wake_batch(&preview)
                    .unwrap();
                fault.validate_prepared_fault_delivery(&delivery).unwrap();
                fault.commit_fault_delivery(delivery);
                let wakes = waits.commit_publish_readiness_batch(preview);
                assert_eq!(&wakes, future.wakes());
                unsafe {
                    (&mut *publication).commit_formal_future_wake_batch_in_place(waits, &mut future)
                };
                assert_eq!(
                    fault.authenticated_reply_context(
                        starts[0].process,
                        binding.endpoint,
                        context.reply,
                        context.mapping_epoch,
                    ),
                    Err(KernelStatus::OperationDenied)
                );
                assert_eq!(
                    fault.authenticated_reply_context(
                        execution.process(),
                        binding.endpoint,
                        context.reply,
                        context.mapping_epoch + 1,
                    ),
                    Err(KernelStatus::StaleHandle)
                );
                let reply = shared::fault_ipc::FaultReplyRequest {
                    reply: wire.reply,
                    expected_mapping_epoch: context.mapping_epoch,
                    action: shared::fault_ipc::FaultReplyAction::Reject,
                };
                let reply =
                    shared::fault_ipc::FaultReplyRequest::from_words(reply.to_words().unwrap())
                        .unwrap();
                let terminal = fault
                    .preflight_fault_terminal(execution.process(), binding.endpoint, reply)
                    .unwrap();
                assert_eq!(*terminal.context(), context);
                assert_eq!(
                    terminal.outcome(),
                    crate::fault::FaultReplyOutcome::Rejected(
                        crate::fault::MemoryViolationReason::PagerRejected
                    )
                );
                let continuation = preflight_formal_trap_continuation(unsafe {
                    &*(execution.frame() as *const NativeTrapFrame)
                })
                .unwrap();
                (terminal, binding.endpoint, reply, continuation)
            };
            let prepared = crate::boot_start::prepare_ordinary_boot_root_exit_d90(
                ledger,
                life,
                &endpoints,
                fault,
                starts[2].process,
                crate::lifecycle::ExitOperationId::new(70).unwrap(),
                crate::lifecycle::TerminationCause::Fault,
                crate::lifecycle::TerminationActor::Kernel,
                13,
            )
            .unwrap();
            empty = unsafe { &*publication }
                .preflight_formal_future_wake_batch(prepared.wait_event_batch())
                .unwrap();
            let committed = crate::boot_start::commit_prevalidated_ordinary_boot_root_d90(
                ledger,
                life,
                &mut endpoints,
                fault,
                prepared,
            );
            assert_eq!(committed.wakes(), empty.wakes());
            #[cfg(feature = "c4-memory-import")]
            {
                let context = *pager_terminal.context();
                unsafe { &*publication }.assert_formal_fault_frozen(&context);
                fault.commit_fault_terminal_after_freeze(pager_terminal);
                assert_eq!(
                    fault
                        .preflight_fault_terminal(execution.process(), pager_endpoint, pager_reply,)
                        .err(),
                    Some(KernelStatus::AlreadyCompleted)
                );
                assert_eq!(fault.address_space_pending(context.address_space), Ok(0));
            }
            unsafe {
                (&mut *publication)
                    .commit_formal_future_wake_batch_in_place(endpoints.wait_core_mut(), &mut empty)
            };
            assert_eq!(
                ledger.phase(),
                if foundation == 0b011 {
                    crate::boot_generation_ledger::BootGenerationPhase::Active
                } else {
                    crate::boot_generation_ledger::BootGenerationPhase::Unhealthy
                }
            );
            assert_eq!(
                unsafe {
                    FormalRuntime::validate_formal_terminal_source(runtime, &execution, true)
                },
                Ok(())
            );
            assert_eq!(life.validate_current_formal_execution(&execution), Ok(()));
            if foundation == 0b011 {
                // Exercise the same Active MM gate used by the next dispatcher/return. Keep
                // the exact Running tuple, StartFact, ledger and committed handoff while a
                // single-factor control-owner counterfactual loses its Active phase.
                assert_eq!(
                    unsafe { FormalRuntime::validate_formal_current_active_root_trap(runtime) }
                        .map(|(_, is_mm)| is_mm),
                    Ok(true)
                );
                let control = unsafe { &mut *FormalRuntime::memory_control_ptr(runtime) };
                let original = core::mem::replace(
                    control,
                    crate::memory_control::MemoryControlAuthority::new(),
                );
                assert_eq!(
                    unsafe { FormalRuntime::validate_formal_current_active_root_trap(runtime) }
                        .map(|(_, is_mm)| is_mm),
                    Err(KernelStatus::WrongState)
                );
                *control = original;
                assert_eq!(
                    unsafe { FormalRuntime::validate_formal_current_active_root_trap(runtime) }
                        .map(|(_, is_mm)| is_mm),
                    Ok(true)
                );
                assert!(matches!(
                    unsafe { FormalRuntime::validate_formal_unhealthy_mm_trap(runtime) },
                    Err(KernelStatus::WrongState)
                ));
            } else {
                assert!(matches!(
                    unsafe { FormalRuntime::validate_formal_current_active_root_trap(runtime) },
                    Err(KernelStatus::UnsupportedOperation)
                ));
                let after = unsafe { FormalRuntime::validate_formal_unhealthy_mm_trap(runtime) }
                    .unwrap();
                assert_eq!(after.process(), execution.process());
                assert_eq!(after.thread(), execution.thread());
                assert_eq!(after.frame(), execution.frame());
                assert_eq!(after.address_space_satp(), execution.address_space_satp());
                assert_eq!(after.kernel_stack_top(), execution.kernel_stack_top());
            }

            #[cfg(feature = "c4-memory-import")]
            {
                let after = life.current_formal_execution().unwrap();
                assert_eq!(after.process(), execution.process());
                assert_eq!(after.thread(), execution.thread());
                assert_eq!(after.frame(), execution.frame());
                assert_eq!(after.address_space_satp(), execution.address_space_satp());
                assert_eq!(after.kernel_stack_top(), execution.kernel_stack_top());
                unsafe { &*publication }
                    .exact_current_handles(&after)
                    .unwrap();
                let frame = unsafe { &mut *(execution.frame() as *mut NativeTrapFrame) };
                let before = *frame;
                commit_formal_trap_reply(
                    frame,
                    pager_continuation,
                    TrapResultWords {
                        words: [0, 2, 0, 0],
                    },
                );
                assert_eq!(frame.sepc, before.sepc + 4);
                assert_eq!(&frame.regs[10..14], &[0, 2, 0, 0]);
                for index in 0..32 {
                    if !(10..14).contains(&index) {
                        assert_eq!(frame.regs[index], before.regs[index]);
                    }
                }
            }
            if foundation == 0b011 {
                // Preserve the original globally inactive execution gate. The idle owner
                // transition below retains a real independent MM wait and Active control.
                assert!(matches!(
                    unsafe {
                        FormalRuntime::progress_generation_ipc_reclaim(
                            runtime,
                            security::Deadline::new(1_002, 9),
                            |_| {
                                panic!("Running MM cannot enter idle resource reclamation");
                            },
                        )
                    },
                    Err(KernelStatus::WrongState)
                ));
                let deschedule = unsafe { &*publication }
                    .preflight_formal_resumable_deschedule(&execution)
                    .unwrap();
                let switch = life
                    .preflight_address_space_switch(Some(space), None, 1)
                    .unwrap();
                let source = endpoints.wait_core_mut().create_source().unwrap();
                let crate::wait::WaitStart::Prepared(wait) = endpoints
                    .wait_core_mut()
                    .prepare_wait(
                        ThreadKey::new(starts[1].thread.slot, starts[1].thread.generation).unwrap(),
                        &[crate::wait::WaitSpec {
                            source,
                            interests: 1,
                            observed_sequence: 0,
                            user_key: 81,
                        }],
                        security::Deadline::new(1_200, 9),
                        security::Deadline::new(1_002, 9),
                    )
                    .unwrap()
                else {
                    panic!("independent source is initially unavailable")
                };
                assert_eq!(
                    endpoints
                        .wait_core_mut()
                        .commit_wait(wait, security::Deadline::new(1_003, 9)),
                    Ok(crate::wait::WaitCommit::Waiting)
                );
                unsafe {
                    (&mut *publication).commit_formal_resumable_wait_publish(&deschedule, wait)
                };
                life.commit_address_space_switch(switch, |satp| assert_eq!(satp, None));
                unsafe { (&mut *publication).commit_formal_resumable_wait_clear(deschedule, wait) };
                assert!(unsafe { &*publication }.resumable_idle_publication());
                assert!(life.execution_inactive());
                drop(endpoints);
                let mut future = None;
                let progress = unsafe {
                    FormalRuntime::progress_generation_ipc_reclaim(
                        runtime,
                        security::Deadline::new(1_004, 9),
                        |preview| {
                            future =
                                Some((&*publication).preflight_formal_future_wake_batch(preview)?);
                            Ok(())
                        },
                    )
                }
                .unwrap();
                if let Some(mut future) = future {
                    assert_eq!(progress.wakes(), future.wakes());
                    unsafe {
                        (&mut *publication).commit_formal_future_wake_batch_in_place(
                            &mut *FormalRuntime::waits_ptr(runtime),
                            &mut future,
                        )
                    };
                } else {
                    assert!(progress.wakes().as_slice().is_empty());
                }
                assert!(*progress.value());
                let seed_term = life.termination_fact(starts[2].process).unwrap();
                assert_eq!(
                    life.exit_record_ipc_reclaim_complete(seed_term.process, seed_term.exit),
                    Ok(true)
                );
                let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
                assert_eq!(waits.registration_count(), 1);
                assert_eq!(
                    unsafe { (*publication).threads[1].state },
                    ThreadState::Waiting
                );
                assert_eq!(
                    unsafe { &*FormalRuntime::memory_control_ptr(runtime) }.phase(),
                    crate::memory_control::MemoryControlPhase::Active
                );
                assert_eq!(
                    unsafe { &*FormalRuntime::boot_ptr(runtime) }.handoff_phase(),
                    crate::boot_memory_handoff::BootMemoryHandoffPhase::Committed
                );
                assert_eq!(life.start_fact(starts[1].process), Ok(starts[1]));
                let preview = waits
                    .preflight_publish_readiness_batch::<1>(&[(source, 1, false)])
                    .unwrap();
                let mut future = unsafe { &*publication }
                    .preflight_formal_future_wake_batch(&preview)
                    .unwrap();
                let target = unsafe { &*publication }
                    .preflight_formal_next_ready_target_after_future_wake(&future, |target| {
                        ledger.preflight_started_root_execution_availability(
                            life.start_fact_ref(target.process)?,
                            None,
                        )
                    })
                    .unwrap();
                assert_eq!(target.process, starts[0].process);
                let resume = unsafe { &*publication }
                    .preflight_formal_resumable_resume_target_after_future_wake(target, &future)
                    .unwrap();
                let target_space = ObjectRef::new(
                    HandleType::AddressSpace,
                    starts[0].address_space.slot,
                    starts[0].address_space.generation,
                )
                .unwrap();
                let switch = life
                    .preflight_address_space_switch(None, Some(target_space), 1)
                    .unwrap();
                let wakes = waits.commit_publish_readiness_batch(preview);
                assert_eq!(&wakes, future.wakes());
                unsafe {
                    (&mut *publication).commit_formal_future_wake_batch_in_place(waits, &mut future)
                };
                life.commit_address_space_switch(switch, |satp| {
                    assert_eq!(satp, Some(target.address_space_satp))
                });
                let running =
                    unsafe { &mut *publication }.commit_formal_resumable_target_running(resume);
                assert_eq!(life.validate_current_formal_execution(&running), Ok(()));
                assert_eq!(waits.registration_count(), 0);
                assert!(matches!(
                    waits.preflight_take_result(wait),
                    Err(KernelStatus::StaleHandle)
                ));
                assert_eq!(
                    unsafe { (*publication).threads[1].state },
                    ThreadState::Ready
                );
                assert_eq!(
                    ledger.phase(),
                    crate::boot_generation_ledger::BootGenerationPhase::Active
                );
            } else {
                // Foundation loss keeps MM's exact terminal-source proof until the original PM
                // D90 barrier closes user execution. It does not authorize a new pager request.
                assert!(crate::boot_runtime::authorize_ready_boot_pager_binding(
                    ledger,
                    life,
                    unsafe { &*FormalRuntime::memory_control_ptr(runtime) },
                    &endpoints,
                    starts[0],
                    security::Deadline::new(1_004, 9),
                )
                .is_err());
                let mut plan =
                    Box::<crate::production_runtime::ProductionPreparedBootPmD90>::new_uninit();
                let boot = unsafe { &mut *FormalRuntime::boot_ptr(runtime) };
                let permits = unsafe { &mut *FormalRuntime::publication_permits_ptr(runtime) };
                let invocations = unsafe { &mut *FormalRuntime::invocations_ptr(runtime) };
                let control = unsafe { &mut *FormalRuntime::memory_control_ptr(runtime) };
                let objects = unsafe { &mut *FormalRuntime::objects_ptr(runtime) };
                let resident = unsafe { &mut *FormalRuntime::resident_ptr(runtime) };
                unsafe {
                    boot.prepare_production_pm_termination_into(
                        ledger,
                        life,
                        &mut endpoints,
                        permits,
                        invocations,
                        control,
                        objects.devices_mut(),
                        fault,
                        resident,
                        starts[0].process,
                        crate::lifecycle::ExitOperationId::new(71).unwrap(),
                        crate::lifecycle::TerminationCause::Fault,
                        crate::lifecycle::TerminationActor::Kernel,
                        13,
                        None,
                        plan.as_mut_ptr(),
                    )
                }
                .unwrap();
                let mut future = unsafe { &*publication }
                    .preflight_formal_future_wake_batch(
                        unsafe { plan.assume_init_ref() }.event_preview().unwrap(),
                    )
                    .unwrap();
                let deschedule = unsafe { &*publication }
                    .preflight_formal_terminal_deschedule(&execution)
                    .unwrap();
                let switch = life
                    .preflight_address_space_switch(Some(space), None, 1)
                    .unwrap();
                let commit = unsafe {
                    boot.commit_production_pm_termination_in_place(
                        ledger,
                        life,
                        &mut endpoints,
                        permits,
                        invocations,
                        control,
                        objects,
                        fault,
                        resident,
                        plan.as_mut_ptr(),
                    )
                };
                assert_eq!(commit.value().process, starts[0].process);
                assert_eq!(commit.wakes(), future.wakes());
                assert_eq!(
                    unsafe {
                        FormalRuntime::validate_formal_terminal_source(runtime, &execution, true)
                    },
                    Err(KernelStatus::ProcessExiting)
                );
                unsafe {
                    (&mut *publication).commit_formal_future_wake_batch_in_place(
                        endpoints.wait_core_mut(),
                        &mut future,
                    )
                };
                life.commit_address_space_switch(switch, |satp| assert_eq!(satp, None));
                unsafe { &mut *publication }.commit_formal_pager_barrier_clear(deschedule);
                assert!(life.execution_inactive());
                assert!(unsafe { &*publication }.resumable_idle_publication());
                assert_eq!(
                    unsafe { (*publication).threads[1].state },
                    ThreadState::Ready
                );
                assert_eq!(
                    control.phase(),
                    crate::memory_control::MemoryControlPhase::Active
                );
            }
        }
    }

    #[test]
    fn formal_ordinary_start_proofs_remain_in_same_trap_storage() {
        // These proofs live in FormalRuntimeStorage, not on the trap stack. The formal ELF
        // verifier measures the real Start call chain against the runtime live-token limit.
        assert!(!core::mem::needs_drop::<
            crate::production_runtime::PreparedFormalOrdinaryInvokeStart,
        >());
        assert!(!core::mem::needs_drop::<
            crate::lifecycle::PreparedBulkInvocationPublication,
        >());
        assert!(
            core::mem::size_of::<FormalMmStartScratch>()
                >= core::mem::size_of::<crate::production_runtime::PreparedFormalOrdinaryInvokeStart>(
                ) + core::mem::size_of::<PreparedFormalFutureWakeBatch>()
                    + core::mem::size_of::<InvokeStartResult<PRODUCTION_THREAD_SLOTS>>()
        );
    }

    #[test]
    fn formal_kernel_stack_and_ipc_live_set_profile_is_bounded() {
        #[cfg(not(feature = "c4-memory-import"))]
        assert_eq!(
            (KERNEL_STACK_BYTES, FORMAL_IPC_LIVE_SET_LIMIT_BYTES),
            (256 * 1024, 240 * 1024)
        );
        #[cfg(feature = "c4-memory-import")]
        assert_eq!(
            (KERNEL_STACK_BYTES, FORMAL_IPC_LIVE_SET_LIMIT_BYTES),
            (512 * 1024, 496 * 1024)
        );
        assert_eq!(core::mem::size_of::<KernelStack>(), KERNEL_STACK_BYTES);
        assert_eq!(PRODUCTION_THREAD_SLOTS, 32);
        assert_eq!(FORMAL_NON_IPC_STACK_RESERVE_BYTES, 16 * 1024);
        assert!(FORMAL_IPC_LIVE_SET_BYTES <= FORMAL_IPC_LIVE_SET_LIMIT_BYTES);
        assert_eq!(
            FORMAL_TERMINAL_PUBLICATION_LIVE_SET_BYTES,
            core::mem::size_of::<PreparedFormalTerminalPublication>()
        );
        assert!(FORMAL_TERMINAL_PUBLICATION_LIVE_SET_BYTES <= FORMAL_NON_IPC_STACK_RESERVE_BYTES);
        assert_eq!(
            FORMAL_IPC_LIVE_SET_LIMIT_BYTES + FORMAL_NON_IPC_STACK_RESERVE_BYTES,
            KERNEL_STACK_BYTES
        );
    }

    #[test]
    fn formal_reply_writes_only_result_registers_and_one_ecall_continuation() {
        let mut frame = NativeTrapFrame {
            regs: core::array::from_fn(|index| 0x1000 + index),
            sepc: 0x4002,
            scause: 8,
            stval: 0,
        };
        let before = frame;
        let continuation = preflight_formal_trap_continuation(&frame).unwrap();
        commit_formal_trap_reply(
            &mut frame,
            continuation,
            TrapResultWords {
                words: [0, 11, 12, 13],
            },
        );
        assert_eq!(frame.sepc, 0x4006);
        assert_eq!(&frame.regs[10..14], &[0, 11, 12, 13]);
        for index in 0..32 {
            if !(10..14).contains(&index) {
                assert_eq!(frame.regs[index], before.regs[index]);
            }
        }
    }

    #[test]
    fn formal_reply_rejects_invalid_pc_without_mutating_frame() {
        for sepc in [0, 0x4001, 0xffff_ffff_ffff_fffc] {
            let frame = NativeTrapFrame {
                regs: core::array::from_fn(|index| 0x2000 + index),
                sepc,
                scause: 8,
                stval: 0,
            };
            let before = frame;
            assert_eq!(
                preflight_formal_trap_continuation(&frame),
                Err(KernelStatus::OperationDenied)
            );
            assert_eq!(frame.regs, before.regs);
            assert_eq!(frame.sepc, before.sepc);
        }
    }

    #[test]
    fn formal_block_advances_only_sepc_and_cannot_replay_the_same_continuation() {
        let mut frame = NativeTrapFrame {
            regs: core::array::from_fn(|index| 0x3000 + index),
            sepc: 0x6000,
            scause: 8,
            stval: 0,
        };
        let registers = frame.regs;
        let continuation = preflight_formal_trap_continuation(&frame).unwrap();
        commit_formal_trap_block(&mut frame, continuation);
        assert_eq!(frame.regs, registers);
        assert_eq!(frame.sepc, 0x6004);
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            commit_formal_trap_block(&mut frame, continuation)
        }))
        .is_err());
    }

    #[test]
    #[should_panic]
    fn formal_reply_commit_rejects_sepc_drift_after_preflight() {
        let mut frame = NativeTrapFrame {
            regs: [0; 32],
            sepc: 0x4000,
            scause: 8,
            stval: 0,
        };
        let continuation = preflight_formal_trap_continuation(&frame).unwrap();
        frame.sepc = 0x5000;
        commit_formal_trap_reply(
            &mut frame,
            continuation,
            TrapResultWords {
                words: [KernelStatus::Success as u64, 0, 0, 0],
            },
        );
    }

    #[test]
    fn formal_trap_cause_uses_only_hardware_frame_facts() {
        let mut frame = NativeTrapFrame::vacant();
        frame.scause = 8;
        assert_eq!(
            classify_formal_trap_cause(&frame),
            FormalTrapCause::UserEcall
        );

        for code in [0, 2, 12, 13, 15, 63] {
            frame.scause = code;
            frame.stval = 0xfeed;
            assert_eq!(
                classify_formal_trap_cause(&frame),
                FormalTrapCause::SynchronousFatal { code: code as u64 }
            );
        }

        frame.scause = 8;
        assert_eq!(
            classify_formal_trap_cause(&frame),
            FormalTrapCause::InvariantBreach
        );
        frame.scause = 1usize << (usize::BITS - 1);
        frame.stval = 0;
        assert_eq!(
            classify_formal_trap_cause(&frame),
            FormalTrapCause::InvariantBreach
        );
        frame.scause = (1usize << (usize::BITS - 1)) | 9;
        assert_eq!(
            classify_formal_trap_cause(&frame),
            FormalTrapCause::SupervisorExternal
        );
        frame.stval = 1;
        assert_eq!(
            classify_formal_trap_cause(&frame),
            FormalTrapCause::InvariantBreach
        );
        frame.stval = 0;
        frame.scause = (1usize << (usize::BITS - 1)) | 5;
        assert_eq!(
            classify_formal_trap_cause(&frame),
            FormalTrapCause::InvariantBreach
        );
    }

    /// §430: byte-granular store faults trap with a non-page-aligned `stval`; the fault
    /// handler must query the pager pipeline with the page base while the trap frame keeps
    /// the raw value. 0x99252e80 is the guest-evidenced faulting address (page 0x99252000).
    #[test]
    fn formal_fault_page_base_aligns_byte_fault_stval_to_page_base() {
        assert_eq!(
            formal_fault_page_base(0x9925_2e80),
            0x9925_2000,
            "byte-level store fault stval must round down to its page base"
        );
        assert_eq!(formal_fault_page_base(0x9925_2001), 0x9925_2000);
        assert_eq!(formal_fault_page_base(0x9925_2fff), 0x9925_2000);
        assert_eq!(
            formal_fault_page_base(0x9925_2000),
            0x9925_2000,
            "page-aligned input must be unchanged"
        );
        assert_eq!(formal_fault_page_base(0), 0);
        assert_eq!(formal_fault_page_base(crate::vm::PAGE_SIZE - 1), 0);
        assert_eq!(
            formal_fault_page_base(u64::MAX),
            u64::MAX - (crate::vm::PAGE_SIZE - 1)
        );
    }

    #[test]
    fn formal_external_interrupt_tail_is_preflighted_and_never_commits_a_syscall() {
        let source = include_str!("formal_runtime.rs");
        let commit_start = source
            .find("unsafe fn commit_formal_external_interrupt(")
            .unwrap();
        let commit_end = commit_start
            + source[commit_start..]
                .find("\n}\n\n#[cfg(target_arch = \"riscv64\")]\nunsafe fn formal_handle_active_external_interrupt")
                .unwrap();
        let commit = &source[commit_start..commit_end];
        assert!(!commit.contains("Result<"));
        assert!(!commit.contains('?'));
        assert!(
            commit
                .find("commit_formal_device_interrupt_readiness")
                .unwrap()
                < commit.find("commit_formal_future_wake_batch").unwrap()
        );
        assert!(
            commit.find("commit_formal_future_wake_batch").unwrap()
                < commit
                    .find("commit_formal_device_interrupt_delivery")
                    .unwrap()
        );

        let active_start = source
            .find("unsafe fn formal_handle_active_external_interrupt(")
            .unwrap();
        let active_end = active_start
            + source[active_start..]
                .find("\n}\n\n#[cfg(target_arch = \"riscv64\")]\nunsafe fn formal_handle_idle_external_interrupt")
                .unwrap();
        let active = &source[active_start..active_end];
        assert!(active.contains("preflight_formal_external_interrupt"));
        assert!(active.contains("commit_formal_external_interrupt"));
        assert!(active.contains("validate_formal_current_execution"));
        assert!(active.contains("FormalCurrentRoute::OrdinaryTerminalOnly"));
        assert!(active.contains("FormalCurrentRoute::PmTerminalOnly"));
        assert!(active.contains("validate_formal_current_terminal_root_trap"));
        assert!(active.contains("validate_formal_unhealthy_pm_trap"));
        assert!(active.contains("formal_restore_leaf"));
        assert!(!active.contains("preflight_formal_trap_continuation"));
        assert!(!active.contains("commit_formal_trap_reply"));
        assert!(!active.contains("commit_formal_trap_block"));

        let idle_start = source
            .find("unsafe fn formal_handle_idle_external_interrupt(")
            .unwrap();
        let idle_end = idle_start
            + source[idle_start..]
                .find("\n}\n\n/// A pending level")
                .unwrap();
        let idle = &source[idle_start..idle_end];
        let target_preflight = idle
            .find("preflight_formal_next_ready_target_after_future_wake")
            .unwrap();
        let resume_preflight = idle
            .find("preflight_formal_resumable_resume_target_after_future_wake")
            .unwrap();
        let address_space_preflight = idle
            .find("preflight_formal_resumable_wait_resume_after_idle_generation")
            .unwrap();
        let first_commit = idle.find("commit_formal_external_interrupt").unwrap();
        assert!(target_preflight < resume_preflight);
        assert!(resume_preflight < address_space_preflight);
        assert!(address_space_preflight < first_commit);
    }

    #[test]
    fn resumable_idle_health_preflight_precedes_time_and_effects_without_resume_rescan() {
        let source = include_str!("formal_runtime.rs");

        let arm_start = source
            .find("pub extern \"C\" fn formal_resumable_idle_arm_rust()")
            .unwrap();
        let arm_end = arm_start
            + source[arm_start..]
                .find("\n}\n\n#[derive(Clone, Copy, Debug, PartialEq, Eq)]")
                .unwrap();
        let arm = &source[arm_start..arm_end];
        let arm_health = arm
            .find("preflight_formal_resumable_idle_generation")
            .unwrap();
        assert!(arm.find("read_sstatus()").unwrap() < arm_health);
        assert!(arm_health < arm.find("formal_boot_now").unwrap());
        assert!(arm_health < arm.find("expire_due").unwrap());
        let progress = arm.find("let resources_pending =").unwrap();
        let ready = arm.find("preflight_formal_next_ready_target").unwrap();
        let expiry = arm.find("expire_due").unwrap();
        let retry = arm.find("if resources_pending {").unwrap();
        let deadline = arm.find("next_deadline").unwrap();
        assert!(progress < ready && ready < expiry && expiry < retry && retry < deadline);
        assert!(arm[retry..deadline].contains("formal_resumable_idle_entry()"));

        let trap_start = source
            .find("pub extern \"C\" fn formal_resumable_idle_trap_rust()")
            .unwrap();
        let trap_end = trap_start
            + source[trap_start..]
                .find("\n}\n\n/// Arm the next exact WaitCore deadline")
                .unwrap();
        let trap = &source[trap_start..trap_end];
        let trap_health = trap
            .find("preflight_formal_resumable_idle_generation")
            .unwrap();
        assert!(trap.find("write_sie(0)").unwrap() < trap_health);
        assert!(trap.find("read_sscratch()").unwrap() < trap_health);
        assert!(trap.find("read_satp()").unwrap() < trap_health);
        assert!(trap_health < trap.find("formal_handle_idle_external_interrupt").unwrap());
        assert!(trap_health < trap.find("formal_boot_now").unwrap());
        assert!(trap_health < trap.find("expire_due").unwrap());

        let resume_start = source.find("unsafe fn formal_resume_wait(").unwrap();
        let resume_end = resume_start
            + source[resume_start..]
                .find("\n}\n\n#[cfg(target_arch = \"riscv64\")]\nunsafe fn preflight_formal_external_interrupt")
                .unwrap();
        let resume = &source[resume_start..resume_end];
        let local_rebind = resume
            .find("preflight_formal_resumable_wait_resume_after_idle_generation")
            .unwrap();
        let restore_branch = resume.find("let prepared =").unwrap();
        assert!(
            local_rebind
                < restore_branch
                    + resume[restore_branch..]
                        .find("commit_formal_wake_batch")
                        .unwrap()
        );
        let blocked_branch = resume.find("Err(KernelStatus::WouldBlock)").unwrap();
        let blocked_end = blocked_branch + resume[blocked_branch..].find("Err(_) =>").unwrap();
        let blocked = &resume[blocked_branch..blocked_end];
        assert!(resume.find("preflight_formal_wake_batch").unwrap() < blocked_branch);
        assert!(
            blocked.find("commit_formal_wake_batch").unwrap()
                < blocked.find("formal_resumable_idle_entry").unwrap()
        );
        assert!(!blocked.contains("formal_restore_leaf"));
        assert!(!resume.contains("preflight_formal_resumable_idle_generation"));
    }

    #[test]
    fn native_trap_frame_offsets_are_one_rust_owned_contract() {
        for register in 0..32 {
            assert_eq!(formal_trap_register_offset(register), register * 8);
        }
        assert_eq!(FORMAL_TRAP_SEPC_OFFSET, 0x100);
        assert_eq!(FORMAL_TRAP_SCAUSE_OFFSET, 0x108);
        assert_eq!(FORMAL_TRAP_STVAL_OFFSET, 0x110);
        assert_eq!(core::mem::size_of::<NativeTrapFrame>(), 0x118);
        assert_eq!(core::mem::align_of::<NativeTrapFrame>(), 8);
    }

    #[test]
    fn formal_trap_source_spills_only_supervisor_stack_before_identity_gates() {
        let source = include_str!("formal_trap.S");
        let spill_t0 = source.find("sd      t0, 0(sp)").unwrap();
        let spill_sp = source.find("sd      t0, 8(sp)").unwrap();
        let spp_gate = source.find("andi    t0, t0, 0x100").unwrap();
        let stack_gate = source.find("bne     sp, t0, .Lformal_trap_fail").unwrap();
        let context_gate = stack_gate
            + source[stack_gate..]
                .find("bnez    t0, .Lformal_trap_fail")
                .unwrap();
        let first_frame_store = source.find("sd      t1, {x6_offset}(t0)").unwrap();
        assert!(spill_t0 < spill_sp);
        assert!(spill_sp < spp_gate);
        assert!(spp_gate < stack_gate);
        assert!(stack_gate < context_gate);
        assert!(context_gate < first_frame_store);

        assert_eq!(source.matches("csrrw   sp, sscratch, sp").count(), 2);
        assert!(source.contains("addi    sp, sp, -1"));
        assert!(source.contains("beqz    sp, .Lformal_uaccess_fault"));
        assert!(source.contains("ori     sp, sp, 1"));
        assert!(source.contains(".Lformal_uaccess_fault:"));
        assert!(source.contains("beqz    sp, .Lformal_resumable_idle_trap"));
        assert!(source.contains("formal_resumable_idle_trap_rust"));
        let marker_branch = source.find("beqz    sp, .Lformal_uaccess_fault").unwrap();
        let marker_restore = source.find("ori     sp, sp, 1").unwrap();
        let marker_exchange = source[marker_restore..]
            .find("csrrw   sp, sscratch, sp")
            .map(|offset| marker_restore + offset)
            .unwrap();
        let checker_jump = source[marker_exchange..]
            .find("j       __scriptos_uaccess_fault_check")
            .map(|offset| marker_exchange + offset)
            .unwrap();
        let first_store = source.find("sd      t0, 0(sp)").unwrap();
        assert!(marker_branch < first_store);
        assert!(marker_restore < marker_exchange);
        assert!(marker_exchange < checker_jump);
        assert!(marker_exchange < first_store);
        assert!(source.contains("sd      t1, {x6_offset}(t0)"));
        assert!(source.contains("sd      t2, {x7_offset}(t0)"));
        assert!(source.contains("sd      t1, {stval_offset}(t0)"));
        assert!(source.contains("ld      t1, {x6_offset}(t0)"));
        assert!(source.contains("ld      t2, {x7_offset}(t0)"));
        assert!(source.contains("ld      t0, {x5_offset}(t0)"));
        assert!(!source.contains("csrw    stval"));
        assert!(!source.contains("csrw    scause"));
        let idle = source.find("formal_kernel_idle_entry:").unwrap();
        let idle_source = &source[idle..];
        assert!(idle_source.contains("csrw    sscratch, zero"));
        assert!(idle_source.contains("csrci   sstatus, 0x2"));
        assert!(
            idle_source.contains("lla     sp, FORMAL_RUNTIME_STORAGE + {idle_stack_top_offset}")
        );
        assert!(idle_source.contains("wfi"));
        assert!(!idle_source.contains("sret"));
        let resumable_idle = source.find("formal_resumable_idle_entry:").unwrap();
        let resumable_source = &source[resumable_idle..];
        assert!(resumable_source.contains("formal_resumable_idle_arm_rust"));
        assert!(resumable_source.contains("csrw    sie, a0"));
        assert!(!resumable_source.contains("li      t0, 0x20"));
        assert!(!resumable_source.contains("csrs    sie, t0"));
        assert!(resumable_source.contains("csrsi   sstatus, 0x2"));
        assert!(resumable_source.contains("wfi"));
        assert!(!resumable_source.contains("formal_kernel_idle_entry"));

        let normal = source.find(".Lformal_trap_normal:").unwrap();
        let dispatch = source[normal..]
            .find("call    formal_dispatch_entry")
            .map(|offset| normal + offset)
            .unwrap();
        let clear = source[normal..dispatch]
            .find("csrw    sie, zero")
            .map(|offset| normal + offset)
            .unwrap();
        assert!(clear < dispatch);
        let restore = source.find("formal_restore_leaf:").unwrap();
        let restore_end = source.find("formal_restore_leaf_end:").unwrap();
        let restore_source = &source[restore..restore_end];
        assert!(restore_source.contains("call    formal_active_sie_mask_rust"));
        assert!(restore_source.contains("csrw    sie, a0"));
    }

    #[test]
    fn pm_terminal_transaction_requires_complete_aligned_source_stack_storage() {
        let bottom = 0x100000;
        let top = bottom + KERNEL_STACK_BYTES;
        let size = core::mem::size_of::<PreparedFormalPmTerminal>();
        assert!(pm_terminal_plan_within_source_stack(bottom, top));
        assert!(pm_terminal_plan_within_source_stack(top - size, top));
        for pointer in [
            0,
            bottom - 16,
            bottom + 1,
            top - size + 16,
            top,
            usize::MAX - 15,
        ] {
            assert!(!pm_terminal_plan_within_source_stack(pointer, top));
        }
        assert!(!pm_terminal_plan_within_source_stack(bottom, 0));
    }

    #[test]
    fn formal_terminal_tail_has_only_prepared_switch_then_publication_clear() {
        let source = include_str!("formal_runtime.rs");
        let start = source
            .find("unsafe fn commit_formal_terminal_deschedule(")
            .unwrap();
        let end = start
            + source[start..]
                .find("\n}\n\n/// Non-PM SYSTEM-root terminal tail")
                .unwrap();
        let tail = &source[start..end];
        assert!(!tail.contains("Result<"));
        assert!(!tail.contains("formal_restore_leaf"));
        assert!(!tail.contains("validate_formal"));
        assert!(!tail.contains("assert!"));
        assert!(!tail.contains("["));
        assert!(
            tail.find("commit_formal_address_space_switch").unwrap()
                < tail.find("commit_frozen_current_clear").unwrap()
        );
        let future = source
            .find("pub(crate) fn commit_formal_terminal_future_wakes_in_place(")
            .unwrap();
        let future_end = source[future..]
            .find("pub(crate) fn commit_formal_terminal_successor(")
            .map(|offset| future + offset)
            .unwrap();
        let future_tail = &source[future..future_end];
        assert!(future_tail.contains("observe_terminal_snapshot"));
        assert!(future_tail.contains("commit_take_result"));
        assert!(!future_tail.contains("preflight_take_result"));
        assert!(!future_tail.contains("Result<"));
        let batch = source
            .find("pub(crate) fn commit_formal_future_wake_batch_in_place(")
            .unwrap();
        let batch_end = source[batch..]
            .find("fn commit_formal_wake_batch(")
            .map(|offset| batch + offset)
            .unwrap();
        let batch_tail = &source[batch..batch_end];
        assert!(batch_tail.contains("observe_terminal_snapshot"));
        assert!(batch_tail.contains("commit_take_result"));
        assert!(!batch_tail.contains("preflight_take_result"));
        assert!(tail.ends_with("formal_kernel_idle_entry()\n    }"));
        let clear_start = source.find("fn commit_frozen_current_clear(").unwrap();
        let clear_end = clear_start + source[clear_start..].find("\n    }").unwrap();
        let clear = &source[clear_start..clear_end];
        assert!(!clear.contains("Result<"));
        assert!(!clear.contains("assert!"));
        assert!(!clear.contains("["));
        assert!(!clear.contains("self.processes"));
        assert!(!clear.contains("self.threads"));
        assert!(!clear.contains("exact_current"));
    }

    #[test]
    fn formal_ordinary_terminal_tail_has_no_late_authority_or_ipc_work() {
        let source = include_str!("formal_runtime.rs");
        let start = source
            .find("unsafe fn commit_formal_ordinary_terminal_in_place(")
            .unwrap();
        let end = start
            + source[start..]
                .find("\n}\n\n/// Shared ordinary terminal outer gate")
                .unwrap();
        let tail = &source[start..end];
        assert!(!tail.contains("Result<"));
        assert!(!tail.contains('?'));
        assert!(!tail.contains("lookup"));
        assert!(!tail.contains("exact_current_handles"));
        assert!(!tail.contains("preflight"));
        assert!(!tail.contains("reclaim"));
        assert!(!tail.contains("formal_kernel_idle_entry"));
        assert!(
            tail.find("commit_formal_terminal_threads_frozen").unwrap()
                < tail
                    .find("commit_formal_terminal_future_wakes_in_place")
                    .unwrap()
        );
        assert!(
            tail.find("commit_formal_terminal_future_wakes_in_place")
                .unwrap()
                < tail
                    .find("(&mut *address_space).commit_in_place(runtime, |prepared|")
                    .unwrap()
        );
        assert!(
            tail.find("(&mut *address_space).commit_in_place(runtime, |prepared|")
                .unwrap()
                < tail
                    .find("commit_formal_terminal_successor_in_place")
                    .unwrap()
        );
    }

    #[test]
    fn formal_terminal_only_route_is_allowlisted_before_ordinary_dispatch() {
        let source = include_str!("formal_runtime.rs");
        let route = source
            .find("let ordinary_terminal_only = matches!(")
            .unwrap();
        let dispatcher = source
            .find("pub extern \"C\" fn formal_runtime_dispatch_rust()")
            .expect("formal dispatcher must exist");
        let decoded = source[dispatcher..]
            .find("let decoded = shared::kernel_abi::decode_request")
            .map(|offset| dispatcher + offset)
            .filter(|offset| *offset > route)
            .unwrap();
        let allowlist = &source[decoded..];
        let guard = allowlist
            .find("if ordinary_terminal_only")
            .map(|offset| decoded + offset)
            .unwrap();
        let guard_end = source[dispatcher..]
            .find("    match decoded {")
            .map(|offset| dispatcher + offset)
            .unwrap();
        let guard_source = &source[guard..guard_end];
        assert!(guard_source.contains("ProcessExitDeclare"));
        assert!(guard_source.contains("BootRootReadyFailed"));
        assert!(guard_source.contains("mm_stage: None"));
        assert!(guard_source.contains("return_formal_ordinary_terminal_reply"));
        assert!(guard_source.contains("KernelStatus::ProcessExiting"));
        assert!(!guard_source.contains("formal_runtime_stop()"));
        assert!(!guard_source.contains("ready_contract_digest"));
        assert!(guard < guard_end);
    }

    #[test]
    fn formal_unhealthy_pm_rejects_nonterminal_requests_before_dispatch() {
        let source = include_str!("formal_runtime.rs");
        let dispatcher = source
            .find("pub extern \"C\" fn formal_runtime_dispatch_rust()")
            .expect("formal dispatcher must exist");
        let decoded = source[dispatcher..]
            .find("let decoded = shared::kernel_abi::decode_request")
            .map(|offset| dispatcher + offset)
            .unwrap();
        let guard = source[decoded..]
            .find("if pm_terminal_only")
            .map(|offset| decoded + offset)
            .unwrap();
        let guard_end = source[guard..]
            .find("    if ordinary_terminal_only")
            .map(|offset| guard + offset)
            .unwrap();
        let guard_source = &source[guard..guard_end];
        assert!(guard_source.contains("ProcessExitDeclare"));
        assert!(guard_source.contains("validate_formal_unhealthy_pm_trap"));
        assert!(guard_source.contains("return_formal_revalidated_terminal_reply"));
        assert!(guard_source.contains("formal_trap_failure(KernelStatus::ProcessExiting)"));
        assert!(!guard_source.contains("ready_contract_digest"));
    }

    #[cfg(feature = "c4-memory-import")]
    struct GenuineRuntimeAllocation(*mut FormalRuntimeStorage, bool);

    #[cfg(feature = "c4-memory-import")]
    impl Drop for GenuineRuntimeAllocation {
        fn drop(&mut self) {
            // Reconstruct the Box only after the final raw owner use. Once init completed,
            // run the original resident/boot Drop implementations before deallocation.
            unsafe {
                if self.1 { drop(Box::from_raw(self.0)); }
                else { drop(Box::from_raw(self.0.cast::<MaybeUninit<FormalRuntimeStorage>>())); }
            }
        }
    }

    #[cfg(feature = "c4-memory-import")]
    fn genuine_dynamic_runtime(foundation: u16) -> (
        GenuineRuntimeAllocation, [StartFact; 3], StartFact,
        shared::kernel_abi::RawHandle, ObjectRef, impl FnOnce(),
    ) {
        genuine_dynamic_runtime_with_image_pages(foundation, 1)
    }

    #[cfg(feature = "c4-memory-import")]
    fn genuine_dynamic_runtime_with_image_pages(
        foundation: u16,
        image_pages: u64,
    ) -> (
        GenuineRuntimeAllocation,
        [StartFact; 3],
        StartFact,
        shared::kernel_abi::RawHandle,
        ObjectRef,
        impl FnOnce(),
    ) {
        genuine_dynamic_runtime_with_image_pages_and_harts(foundation, image_pages, 1 << 1)
    }

    #[cfg(feature = "c4-memory-import")]
    fn genuine_dynamic_runtime_with_image_pages_and_harts(
        foundation: u16,
        image_pages: u64,
        harts: u64,
    ) -> (
        GenuineRuntimeAllocation,
        [StartFact; 3],
        StartFact,
        shared::kernel_abi::RawHandle,
        ObjectRef,
        impl FnOnce(),
    ) {
        // Convert ownership before installing publication/wait pointers. Moving this raw
        // guard never retags the allocation; subsequent projections use only the raw base.
        let pointer = Box::into_raw(Box::<FormalRuntimeStorage>::new_uninit()).cast();
        let mut storage = GenuineRuntimeAllocation(pointer, false);
        unsafe { FormalRuntimeStorage::init_in_place(pointer, 1, 0x8000_0000_0000_0042) };
        storage.1 = true;
        let runtime = unsafe { core::ptr::addr_of_mut!((*pointer).runtime) };
        let starts = unsafe {
            crate::boot_generation::tests::prepare_formal_ready_mm_runtime(runtime, foundation)
        };
        let (fact, permit, authority, backings) = unsafe {
            crate::lifecycle::build_runtime_ordinary_child_pages_for_test(
                runtime,
                starts[2],
                image_pages,
            )
        };
        unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
            .adopt_schedulable_harts(harts)
            .unwrap();
        (storage, starts, fact, permit, authority, backings)
    }

    // Use the same observed idle gate, original VM owner and exact publication tuple as the
    // production resume tail. Only hardware SATP is observed by a Host callback.
    #[cfg(feature = "c4-memory-import")]
    unsafe fn resume_genuine_runtime_thread(
        runtime: *mut FormalRuntime, publication: *mut FormalPublicationState, fact: StartFact,
    ) -> crate::lifecycle::FormalFirstVuExecution {
        let target = unsafe { &*publication }.preflight_formal_ready_target(fact.process, fact.thread).unwrap();
        let generation = unsafe { &*FormalRuntime::boot_generation_ptr(runtime) }
            .preflight_user_execution_admission().unwrap();
        let mut switch = unsafe { FormalRuntime::preflight_formal_resumable_wait_resume_after_idle_generation(
            runtime, generation, fact.process, fact.thread, target.address_space_satp, 1,
        ) }.unwrap();
        let blank = unsafe { &*FormalRuntime::waits_ptr(runtime) }
            .preflight_publish_readiness_batch::<1>(&[]).unwrap();
        let future = unsafe { &*publication }.preflight_formal_future_wake_batch(&blank).unwrap();
        let resume = unsafe { &*publication }
            .preflight_formal_resumable_resume_target_after_future_wake(target, &future).unwrap();
        unsafe { FormalRuntime::commit_formal_address_space_switch_in_place(runtime, &mut switch, |satp| {
            assert_eq!(satp, Some(target.address_space_satp));
        }) };
        unsafe { &mut *publication }.commit_formal_resumable_target_running(resume)
    }

    #[cfg(feature = "c4-memory-import")]
    unsafe fn park_genuine_runtime_current(
        runtime: *mut FormalRuntime, publication: *mut FormalPublicationState,
        execution: &crate::lifecycle::FormalFirstVuExecution,
    ) -> (crate::wait::WaitSourceId, WaitId) {
        let token = unsafe { &*publication }.preflight_formal_resumable_deschedule(execution).unwrap();
        let space = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .start_fact(execution.process()).unwrap().address_space;
        let space = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
        let mut switch = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .preflight_address_space_switch(Some(space), None, 1).unwrap();
        let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
        let source = waits.create_source().unwrap();
        let key = ThreadKey::new(execution.thread().slot, execution.thread().generation).unwrap();
        let crate::wait::WaitStart::Prepared(wait) = waits.prepare_wait(key,
            &[crate::wait::WaitSpec { source, interests: 1, observed_sequence: 0, user_key: 0x51 }],
            security::Deadline::new(4_000, 9), security::Deadline::new(1_003, 9)).unwrap()
            else { panic!("fresh unavailable source") };
        assert_eq!(waits.commit_wait(wait, security::Deadline::new(1_003, 9)), Ok(crate::wait::WaitCommit::Waiting));
        unsafe { &mut *publication }.commit_formal_resumable_wait_publish(&token, wait);
        unsafe { FormalRuntime::commit_formal_address_space_switch_in_place(runtime, &mut switch,
            |satp| assert_eq!(satp, None)) };
        unsafe { &mut *publication }.commit_formal_resumable_wait_clear(token, wait);
        assert!(unsafe { &*publication }.resumable_idle_publication());
        (source, wait)
    }

    #[cfg(feature = "c4-memory-import")]
    unsafe fn yield_genuine_to(
        runtime: *mut FormalRuntime,
        publication: *mut FormalPublicationState,
        process: ObjectRef,
    ) -> crate::lifecycle::FormalFirstVuExecution {
        for _ in 0..PRODUCTION_THREAD_SLOTS {
            let current = (&*FormalRuntime::lifecycle_ptr(runtime))
                .current_formal_execution()
                .unwrap();
            if current.process() == process {
                return current;
            }
            let plan = (&*publication)
                .preflight_formal_yield(|target| {
                    FormalRuntime::formal_scheduler_target_available(
                        runtime,
                        target.process,
                        target.thread,
                        None,
                        None,
                    )
                })
                .unwrap();
            let target = plan.target();
            let switch = FormalRuntime::preflight_formal_active_yield(
                runtime,
                &current,
                target.process,
                target.thread,
                target.address_space_satp,
            )
            .unwrap();
            (&mut *publication).commit_formal_yield_source_ready(&plan);
            FormalRuntime::commit_formal_active_yield_address_space(runtime, switch, |_| {});
            (&mut *publication).commit_formal_yield_target_running(plan);
        }
        panic!("the original ready roster must reach this survivor")
    }

    #[cfg(feature = "c4-memory-import")]
    unsafe fn exit_genuine_bulk_owner(
        storage: *mut FormalRuntimeStorage,
        execution: &crate::lifecycle::FormalFirstVuExecution,
    ) {
        use crate::lifecycle::{TerminationActor as Actor, TerminationCause as Cause};
        let runtime = core::ptr::addr_of_mut!((*storage).runtime);
        let publication = core::ptr::addr_of_mut!((*storage).publication);
        let scratch = core::ptr::addr_of_mut!((*storage).terminal_scratch);
        FormalTerminalScratch::claim_writing(scratch);
        let d90 = core::ptr::addr_of_mut!((*scratch).d90).cast();
        FormalRuntime::prepare_formal_ordinary_system_d90_into(
            runtime,
            execution,
            Cause::ExitDeclared,
            Actor::ProcessSelf,
            7,
            d90,
        )
        .unwrap();
        let plan = &*d90;
        let publication_slot = core::ptr::addr_of_mut!((*scratch).publication).cast();
        (&*publication)
            .preflight_formal_terminal_publication_into(
                execution,
                plan.threads(),
                plan.event_preview(),
                publication_slot,
                |target| {
                    FormalRuntime::formal_scheduler_target_available(
                        runtime,
                        target.process,
                        target.thread,
                        plan.prospective_root(),
                        None,
                    )
                },
            )
            .unwrap();
        let publication_plan = &mut *publication_slot;
        FormalRuntime::revalidate_formal_d90(runtime, plan).unwrap();
        (&*publication)
            .preflight_formal_terminal_publication_commit(publication_plan, |target| {
                FormalRuntime::formal_scheduler_target_available(
                    runtime,
                    target.process,
                    target.thread,
                    plan.prospective_root(),
                    None,
                )
            })
            .unwrap();
        FormalRuntime::validate_formal_terminal_current(runtime, execution, plan).unwrap();
        let address_space = core::ptr::addr_of_mut!((*scratch).address_space).cast();
        FormalRuntime::prepare_formal_ordinary_terminal_address_space_into(
            runtime,
            execution,
            publication_plan,
            None,
            address_space,
        )
        .unwrap();
        let address_space = &mut *address_space;
        assert!(!address_space.resumes_idle());
        FormalTerminalScratch::arm(scratch);
        FormalTerminalScratch::claim_consuming(scratch);
        FormalRuntime::commit_prevalidated_formal_d90_in_place(runtime, d90);
        (&mut *publication).commit_formal_terminal_threads_frozen(publication_plan);
        (&mut *publication).commit_formal_terminal_future_wakes_in_place(
            &mut *FormalRuntime::waits_ptr(runtime),
            publication_plan,
        );
        address_space.commit_in_place(runtime, |_| {});
        assert!((&mut *publication)
            .commit_formal_terminal_successor_in_place(publication_plan)
            .is_some());
        FormalTerminalScratch::empty(scratch);
    }

    #[cfg(feature = "c4-memory-import")]
    unsafe fn freeze_genuine_bulk_provider(runtime: *mut FormalRuntime, provider: ObjectRef) {
        use crate::lifecycle::{TerminationActor as Actor, TerminationCause as Cause};
        let life = FormalRuntime::lifecycle_ptr(runtime);
        let fault = FormalRuntime::fault_ptr(runtime);
        let mut endpoints = crate::endpoint::EndpointAuthority::new(
            &mut *FormalRuntime::endpoints_ptr(runtime),
            &mut *FormalRuntime::waits_ptr(runtime),
        );
        // This generic Lifecycle VM test uses the original inactive non-Foundation Root D90;
        // it does not grant the ordinary PM coordinator permission to target a Root member.
        let frozen = crate::boot_start::prepare_ordinary_boot_root_exit_d90(
            &*FormalRuntime::boot_generation_ptr(runtime),
            &*life,
            &endpoints,
            &*fault,
            provider,
            crate::lifecycle::FORMAL_EXIT_OPERATION,
            Cause::Fault,
            Actor::Kernel,
            13,
        )
        .unwrap();
        crate::boot_start::commit_prevalidated_ordinary_boot_root_d90(
            &mut *FormalRuntime::boot_generation_ptr(runtime),
            &mut *life,
            &mut endpoints,
            &mut *fault,
            frozen,
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn genuine_terminal_bulk_reclaims_two_pages_with_current_peer_and_third_party() {
        use crate::buffer::BulkBufferCustodyPhase;
        use crate::invocation::InvocationTerminalCause;
        use crate::lifecycle::{PageShareMode, ProcessLifecycle};
        for mode in [PageShareMode::ReadBorrowed, PageShareMode::WriteTransferred] {
            for target_provider in [false, true] {
                for scenario in 0..3 {
                    let (storage, starts, child, permit, authority, _backings) =
                        genuine_dynamic_runtime_with_image_pages(0b011, 2);
                    unsafe {
                        let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
                        let publication = core::ptr::addr_of_mut!((*storage.0).publication);
                        let life = FormalRuntime::lifecycle_ptr(runtime);
                        let fault = FormalRuntime::fault_ptr(runtime);
                        let objects = FormalRuntime::objects_ptr(runtime);
                        let resident = (&mut *FormalRuntime::resident_ptr(runtime))
                            .authority_mut()
                            .unwrap() as *mut _;
                        let owner_current =
                            resume_genuine_runtime_thread(runtime, publication, child);
                        // Only MM binding and generic Invocation publication are finite inputs;
                        // both actual page owners, all views, current and VM are this one Runtime.
                        let (buffer, invocation, prepared) = (&mut *life)
                            .reserve_reclaim_bulk_for_test(
                                &mut *fault,
                                &mut *objects,
                                child,
                                starts[2],
                                mode,
                            );
                        let binding = (&*objects)
                            .bulk_buffer_for_request(
                                crate::lifecycle::BootGenerationId::new(9).unwrap(),
                                child.process,
                                19,
                            )
                            .unwrap()
                            .unwrap()
                            .1;
                        let original = (&*life).reclaim_bulk_ptes_for_test(binding);
                        assert_eq!(original.len(), 4);
                        assert!(original[..2]
                            .iter()
                            .all(|row| row.2.unwrap().write && row.3.is_some()));
                        assert!(original[2..].iter().all(|row| row.2.is_none()));
                        let prepared = (&mut *life)
                            .prepare_bulk_invocation_publication(
                                &prepared,
                                &mut *objects,
                                &*fault,
                                &mut *resident,
                            )
                            .unwrap()
                            .unwrap();
                        let lease = (&mut *life).commit_bulk_invocation_publication(
                            prepared,
                            &mut *objects,
                            &mut *resident,
                        );
                        // The finite Invocation seam has no provider handle/FIFO or waiter to publish.
                        (&mut *life).release_bulk_address_space_mutation(lease);
                        assert_eq!(
                            (&*objects).bulk_buffer_custody_phase(buffer),
                            Ok(BulkBufferCustodyPhase::Published)
                        );
                        let close = (&*life)
                            .preflight_ordinary_start_permit_owned_close(
                                starts[2].process,
                                permit,
                                KernelStatus::Cancelled,
                            )
                            .unwrap();
                        (&*life)
                            .revalidate_ordinary_start_permit_owned_close(&close)
                            .unwrap();
                        assert!((&mut *life)
                            .commit_ordinary_start_permit_owned_close(close, &mut *FormalRuntime::objects_ptr(runtime))
                            .is_none());
                        (&mut *life).revoke_launch_authority(authority).unwrap();
                        if target_provider {
                            freeze_genuine_bulk_provider(runtime, starts[2].process);
                        }
                        if !target_provider || scenario == 2 {
                            exit_genuine_bulk_owner(storage.0, &owner_current);
                        }
                        let current = if scenario == 1 {
                            let peer = if target_provider {
                                child.process
                            } else {
                                starts[2].process
                            };
                            yield_genuine_to(runtime, publication, peer)
                        } else {
                            if !target_provider && scenario == 2 {
                                freeze_genuine_bulk_provider(runtime, starts[2].process);
                            }
                            yield_genuine_to(runtime, publication, starts[0].process)
                        };
                        let target = if target_provider {
                            starts[2].process
                        } else {
                            child.process
                        };
                        let term = (&*life).termination_fact(target).unwrap();
                        let before = (&*life).reclaim_bulk_ptes_for_test(binding);
                        let snapshot = (
                            current.process(),
                            current.thread(),
                            current.address_space_satp(),
                            current.frame(),
                            current.kernel_stack_top(),
                        );
                        let terminal = (&mut *objects)
                            .prepare_bulk_buffer_terminal(
                                buffer,
                                invocation,
                                InvocationTerminalCause::Cancel,
                            )
                            .unwrap();
                        let (prepared, execution) = (&mut *life)
                            .prepare_bulk_mapping_terminal_for_reclaim_with_views(
                                &terminal,
                                &*fault,
                                &mut *resident,
                                &current,
                                target,
                                term.exit,
                            )
                            .unwrap();
                        assert_eq!((&*life).reclaim_bulk_ptes_for_test(binding), before);
                        (&*life)
                            .revalidate_reclaim_bulk_mapping_terminal(
                                &prepared, &terminal, execution, &current,
                            )
                            .unwrap();
                        (&mut *life).abort_bulk_mapping_terminal(prepared, &mut *resident);
                        (&mut *objects).abort_bulk_buffer_terminal(terminal);
                        assert_eq!(
                            (&*objects).bulk_buffer_custody_phase(buffer),
                            Ok(BulkBufferCustodyPhase::Published)
                        );
                        let terminal = (&mut *objects)
                            .prepare_bulk_buffer_terminal(
                                buffer,
                                invocation,
                                InvocationTerminalCause::Cancel,
                            )
                            .unwrap();
                        let (prepared, execution) = (&mut *life)
                            .prepare_bulk_mapping_terminal_for_reclaim_with_views(
                                &terminal,
                                &*fault,
                                &mut *resident,
                                &current,
                                target,
                                term.exit,
                            )
                            .unwrap();
                        (&*life)
                            .revalidate_reclaim_bulk_mapping_terminal(
                                &prepared, &terminal, execution, &current,
                            )
                            .unwrap();
                        let (receipt, lease) = (&mut *life).commit_bulk_mapping_terminal(
                            prepared,
                            &terminal,
                            &mut *resident,
                        );
                        let closed = (&mut *objects).commit_bulk_buffer_terminal(terminal, receipt);
                        (&*objects)
                            .preflight_close_bulk_buffer_terminal(&closed)
                            .unwrap();
                        (&mut *objects).close_bulk_buffer_terminal(closed);
                        (&mut *life).release_bulk_address_space_mutation(lease);
                        let after = (&*life).reclaim_bulk_ptes_for_test(binding);
                        for index in 0..2 {
                            assert_eq!(after[index].2, original[index].2);
                            assert_eq!(after[index].3, original[index].3);
                            assert_eq!(after[index].4, before[index].4);
                            assert_eq!(after[index + 2].2, None);
                            assert_eq!(after[index + 2].3, None);
                            assert_eq!(after[index + 2].4, before[index + 2].4);
                        }
                        let owner_view = if !target_provider || scenario == 2 {
                            (&*fault)
                                .frozen_view_observation(
                                    child.address_space,
                                    binding.owner_mapping().id,
                                )
                                .unwrap()
                        } else {
                            (&*fault)
                                .published_view_observation(
                                    child.address_space,
                                    binding.owner_mapping().id,
                                )
                                .unwrap()
                        };
                        assert!((&*resident).has_attachment(
                            child.address_space,
                            owner_view.mapping,
                            owner_view.epoch
                        ));
                        let provider_view = if !target_provider && scenario != 2 {
                            (&*fault)
                                .published_view_observation(
                                    starts[2].address_space,
                                    binding.provider_mapping().id,
                                )
                                .unwrap()
                        } else {
                            (&*fault)
                                .frozen_view_observation(
                                    starts[2].address_space,
                                    binding.provider_mapping().id,
                                )
                                .unwrap()
                        };
                        assert!(!(&*resident).has_attachment(
                            starts[2].address_space,
                            provider_view.mapping,
                            provider_view.epoch
                        ));
                        let actual = (&*life).current_formal_execution().unwrap();
                        assert_eq!(
                            (
                                actual.process(),
                                actual.thread(),
                                actual.address_space_satp(),
                                actual.frame(),
                                actual.kernel_stack_top()
                            ),
                            snapshot
                        );
                        assert_eq!((&*life).termination_fact(target), Ok(term));
                        assert_eq!(
                            (&*life).process_lifecycle(target),
                            Ok(ProcessLifecycle::ExitPending)
                        );
                        assert_eq!(
                            (&*objects).bulk_buffer_custody_phase(buffer),
                            Ok(BulkBufferCustodyPhase::CallerOwned)
                        );
                        // No D130/backing/journal/ACK, IPC Pending consumer or wake caller is asserted.
                    }
                }
            }
        }
    }

    #[cfg(feature = "c4-memory-import")]
    struct WrongFrozenBulkView<'a>(&'a crate::production_runtime::ProductionFaultAuthority);
    #[cfg(feature = "c4-memory-import")]
    impl crate::lifecycle::PublishedViewProvider for WrongFrozenBulkView<'_> {
        fn view_for_published(
            &self,
            space: crate::lifecycle::AddressSpaceId,
            record: crate::lifecycle::MappingRecord,
        ) -> Result<crate::fault::KernelMappingView, KernelStatus> {
            self.0.published_view_observation(space, record.id)
        }
    }
    #[cfg(feature = "c4-memory-import")]
    impl crate::lifecycle::FrozenViewProvider for WrongFrozenBulkView<'_> {
        fn view_for_frozen(
            &self,
            space: crate::lifecycle::AddressSpaceId,
            record: crate::lifecycle::MappingRecord,
        ) -> Result<crate::fault::KernelMappingView, KernelStatus> {
            let mut view = self.0.frozen_view_observation(space, record.id)?;
            view.object_page_base += 1; // Negative only; every positive uses actual Fault directly.
            Ok(view)
        }
    }
    #[cfg(feature = "c4-memory-import")]
    struct CountPublishedBulkViews<'a> {
        fault: &'a crate::production_runtime::ProductionFaultAuthority,
        calls: std::cell::Cell<usize>,
    }
    #[cfg(feature = "c4-memory-import")]
    impl crate::lifecycle::PublishedViewProvider for CountPublishedBulkViews<'_> {
        fn view_for_published(
            &self,
            space: crate::lifecycle::AddressSpaceId,
            record: crate::lifecycle::MappingRecord,
        ) -> Result<crate::fault::KernelMappingView, KernelStatus> {
            self.calls.set(self.calls.get() + 1);
            self.fault.published_view_observation(space, record.id)
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn genuine_terminal_bulk_rejects_torn_identity_and_rolls_back_before_exact_retry() {
        use crate::buffer::BulkBufferCustodyPhase;
        use crate::invocation::InvocationTerminalCause;
        use crate::lifecycle::{
            AddressSpaceId, ExitOperationId, FormalFirstVuExecution, LifecycleEpoch, PageShareMode,
        };
        // The extra admitted Host hart is used only to inject inconsistent VM active sets.
        // Every actual publication/current observation remains the original vHart 1, and no
        // production M1 profile or capacity is changed or accepted as a multi-hart route.
        let (storage, starts, child, permit, authority, _backings) =
            genuine_dynamic_runtime_with_image_pages_and_harts(0b011, 2, 0b110);
        unsafe {
            let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
            let publication = core::ptr::addr_of_mut!((*storage.0).publication);
            let life = FormalRuntime::lifecycle_ptr(runtime);
            let fault = FormalRuntime::fault_ptr(runtime);
            let objects = FormalRuntime::objects_ptr(runtime);
            let resident = (&mut *FormalRuntime::resident_ptr(runtime))
                .authority_mut()
                .unwrap() as *mut _;
            let owner_current = resume_genuine_runtime_thread(runtime, publication, child);
            let (buffer, invocation, prepared) = (&mut *life).reserve_reclaim_bulk_for_test(
                &mut *fault,
                &mut *objects,
                child,
                starts[2],
                PageShareMode::WriteTransferred,
            );
            let binding = (&*objects)
                .bulk_buffer_for_request(
                    crate::lifecycle::BootGenerationId::new(9).unwrap(),
                    child.process,
                    19,
                )
                .unwrap()
                .unwrap()
                .1;
            // A second CallerOwned window is reserved before D90 solely to exercise the old
            // publication entry with the new projection. No custody prepare escapes this gate.
            let (other_buffer, _, other_invocation) = (&mut *life).reserve_reclaim_bulk_for_test(
                &mut *fault,
                &mut *objects,
                child,
                starts[2],
                PageShareMode::WriteTransferred,
            );
            let prepared = (&mut *life)
                .prepare_bulk_invocation_publication(
                    &prepared,
                    &mut *objects,
                    &*fault,
                    &mut *resident,
                )
                .unwrap()
                .unwrap();
            let lease = (&mut *life).commit_bulk_invocation_publication(
                prepared,
                &mut *objects,
                &mut *resident,
            );
            (&mut *life).release_bulk_address_space_mutation(lease);
            let terminal = (&mut *objects)
                .prepare_bulk_buffer_terminal(buffer, invocation, InvocationTerminalCause::Cancel)
                .unwrap();
            assert!(
                (&mut *life)
                    .prepare_bulk_mapping_terminal_for_reclaim_with_views(
                        &terminal,
                        &*fault,
                        &mut *resident,
                        &owner_current,
                        child.process,
                        crate::lifecycle::FORMAL_EXIT_OPERATION
                    )
                    .is_err(),
                "Live is not a terminal target"
            );
            (&mut *objects).abort_bulk_buffer_terminal(terminal);
            let close = (&*life)
                .preflight_ordinary_start_permit_owned_close(
                    starts[2].process,
                    permit,
                    KernelStatus::Cancelled,
                )
                .unwrap();
            (&*life)
                .revalidate_ordinary_start_permit_owned_close(&close)
                .unwrap();
            assert!((&mut *life)
                .commit_ordinary_start_permit_owned_close(close, &mut *FormalRuntime::objects_ptr(runtime))
                .is_none());
            (&mut *life).revoke_launch_authority(authority).unwrap();
            exit_genuine_bulk_owner(storage.0, &owner_current);
            let current = yield_genuine_to(runtime, publication, starts[2].process);
            let term = (&*life).termination_fact(child.process).unwrap();
            let before = (&*life).reclaim_bulk_ptes_for_test(binding);
            let table = (&*life)
                .process_handle_table(current.process())
                .unwrap()
                .snapshot_id();
            let terminal = (&mut *objects)
                .prepare_bulk_buffer_terminal(buffer, invocation, InvocationTerminalCause::Cancel)
                .unwrap();
            let plain = (&*life)
                .current_bulk_execution_projection(current.process())
                .unwrap();
            assert_eq!(
                (&mut *life)
                    .prepare_bulk_address_space_mutation(
                        binding.owner(),
                        binding.owner_space(),
                        binding.provider(),
                        binding.provider_space(),
                        buffer,
                        invocation,
                        terminal.operation_sequence(),
                        plain
                    )
                    .err(),
                Some(KernelStatus::ProcessExiting),
                "the old Current still rejects Frozen"
            );
            for frame in [true, false] {
                let stale = FormalFirstVuExecution::new(
                    current.process(),
                    current.thread(),
                    current.address_space_satp(),
                    current.frame() + if frame { 8 } else { 0 },
                    current.kernel_stack_top() + if frame { 0 } else { 16 },
                );
                assert!((&*life)
                    .current_bulk_execution_projection(current.process())
                    .is_ok());
                assert!((&mut *life)
                    .prepare_bulk_mapping_terminal_for_reclaim_with_views(
                        &terminal,
                        &*fault,
                        &mut *resident,
                        &stale,
                        child.process,
                        term.exit
                    )
                    .is_err());
                assert_eq!((&*life).reclaim_bulk_ptes_for_test(binding), before);
            }
            for actual_frame in [true, false] {
                let field = if actual_frame {
                    core::ptr::addr_of_mut!((*publication).current_context)
                } else {
                    core::ptr::addr_of_mut!((*publication).current_kernel_stack_top)
                };
                let old = field.read();
                field.write(old + 16);
                assert!((&mut *life)
                    .prepare_bulk_mapping_terminal_for_reclaim_with_views(
                        &terminal,
                        &*fault,
                        &mut *resident,
                        &current,
                        child.process,
                        term.exit
                    )
                    .is_err());
                field.write(old);
                assert_eq!((&*life).reclaim_bulk_ptes_for_test(binding), before);
            }
            let wrong_process = ObjectRef::new(
                HandleType::Process,
                child.process.slot,
                child.process.generation + 1,
            )
            .unwrap();
            assert!((&mut *life)
                .prepare_bulk_mapping_terminal_for_reclaim_with_views(
                    &terminal,
                    &*fault,
                    &mut *resident,
                    &current,
                    wrong_process,
                    term.exit
                )
                .is_err());
            assert!((&mut *life)
                .prepare_bulk_mapping_terminal_for_reclaim_with_views(
                    &terminal,
                    &*fault,
                    &mut *resident,
                    &current,
                    child.process,
                    ExitOperationId::new(term.exit.raw() + 1).unwrap()
                )
                .is_err());
            assert!((&mut *life)
                .prepare_bulk_mapping_terminal_for_reclaim_with_views(
                    &terminal,
                    &WrongFrozenBulkView(&*fault),
                    &mut *resident,
                    &current,
                    child.process,
                    term.exit
                )
                .is_err());
            let digest = (&mut *life)
                .replace_reclaim_bulk_digest_for_test(binding.provider_reservation(), [0; 32]);
            assert_ne!(digest, [0; 32]);
            assert_eq!(
                (&mut *life)
                    .prepare_bulk_mapping_terminal_for_reclaim_with_views(
                        &terminal,
                        &*fault,
                        &mut *resident,
                        &current,
                        child.process,
                        term.exit
                    )
                    .err()
                    .map(|x| x),
                Some(KernelStatus::OperationDenied)
            );
            assert_eq!(
                (&mut *life)
                    .replace_reclaim_bulk_digest_for_test(binding.provider_reservation(), digest),
                [0; 32]
            );
            assert_eq!((&*life).reclaim_bulk_ptes_for_test(binding), before);
            let roots = (&mut *life).exhaust_reclaim_bulk_vm_for_test();
            assert!(!roots.is_empty());
            assert_eq!(
                (&mut *life)
                    .prepare_bulk_mapping_terminal_for_reclaim_with_views(
                        &terminal,
                        &*fault,
                        &mut *resident,
                        &current,
                        child.process,
                        term.exit
                    )
                    .err(),
                Some(KernelStatus::ResourceExhausted)
            );
            (&mut *life).release_reclaim_bulk_vm_for_test(roots);
            assert_eq!((&*life).reclaim_bulk_ptes_for_test(binding), before);
            let (prepared, execution) = (&mut *life)
                .prepare_bulk_mapping_terminal_for_reclaim_with_views(
                    &terminal,
                    &*fault,
                    &mut *resident,
                    &current,
                    child.process,
                    term.exit,
                )
                .unwrap();
            for frame in [true, false] {
                let stale = FormalFirstVuExecution::new(
                    current.process(),
                    current.thread(),
                    current.address_space_satp(),
                    current.frame() + if frame { 8 } else { 0 },
                    current.kernel_stack_top() + if frame { 0 } else { 16 },
                );
                assert!((&*life)
                    .revalidate_reclaim_bulk_mapping_terminal(
                        &prepared, &terminal, execution, &stale
                    )
                    .is_err());
            }
            for actual_frame in [true, false] {
                let field = if actual_frame {
                    core::ptr::addr_of_mut!((*publication).current_context)
                } else {
                    core::ptr::addr_of_mut!((*publication).current_kernel_stack_top)
                };
                let old = field.read();
                field.write(old + 16);
                assert!((&*life)
                    .revalidate_reclaim_bulk_mapping_terminal(
                        &prepared, &terminal, execution, &current
                    )
                    .is_err());
                field.write(old);
            }
            for epoch_drift in [true, false] {
                let epoch =
                    LifecycleEpoch::new(term.lifecycle_epoch.raw() + u64::from(epoch_drift))
                        .unwrap();
                let space = AddressSpaceId::new(
                    child.address_space.slot,
                    child.address_space.generation + u32::from(!epoch_drift),
                )
                .unwrap();
                let original = (&mut *life).replace_terminal_bulk_identity_for_test(
                    child.process,
                    epoch,
                    space,
                );
                assert_eq!(original, (term.lifecycle_epoch, Some(child.address_space)));
                assert!((&*life)
                    .revalidate_reclaim_bulk_mapping_terminal(
                        &prepared, &terminal, execution, &current
                    )
                    .is_err());
                assert_eq!(
                    (&mut *life).replace_terminal_bulk_identity_for_test(
                        child.process,
                        term.lifecycle_epoch,
                        child.address_space
                    ),
                    (epoch, Some(space))
                );
            }
            let counted = CountPublishedBulkViews {
                fault: &*fault,
                calls: std::cell::Cell::new(0),
            };
            assert_eq!(
                (&mut *life)
                    .prepare_bulk_mapping_terminal_with_views(
                        &terminal,
                        &counted,
                        &mut *resident,
                        execution
                    )
                    .err(),
                Some(KernelStatus::OperationDenied)
            );
            assert_eq!(
                counted.calls.get(),
                0,
                "the new mode is rejected before looking up a Frozen side as Published"
            );
            let custody = (&mut *objects)
                .prepare_bulk_buffer_custody(
                    other_buffer,
                    child.process,
                    child.address_space,
                    other_invocation.invocation(),
                    other_invocation.endpoint(),
                    other_invocation.endpoint_epoch(),
                    other_invocation.publication(),
                    starts[2].process,
                    starts[2].address_space,
                    other_invocation.bulk_terminal_disposition(),
                    other_invocation.deadline(),
                    other_invocation.now(),
                )
                .unwrap();
            assert_eq!(
                (&mut *life)
                    .prepare_bulk_mapping_publication_with_views(
                        &custody,
                        &counted,
                        &mut *resident,
                        execution
                    )
                    .err(),
                Some(KernelStatus::OperationDenied)
            );
            assert_eq!(counted.calls.get(), 0);
            (&mut *objects).abort_bulk_buffer_custody(custody).unwrap();
            (&*life)
                .revalidate_reclaim_bulk_mapping_terminal(&prepared, &terminal, execution, &current)
                .unwrap();
            (&mut *life).abort_bulk_mapping_terminal(prepared, &mut *resident);
            (&mut *objects).abort_bulk_buffer_terminal(terminal);
            assert_eq!((&*life).reclaim_bulk_ptes_for_test(binding), before);
            assert_eq!(
                (&*life)
                    .process_handle_table(current.process())
                    .unwrap()
                    .snapshot_id(),
                table
            );
            assert_eq!((&*life).termination_fact(child.process), Ok(term));
            assert_eq!(
                (&*objects).bulk_buffer_custody_phase(buffer),
                Ok(BulkBufferCustodyPhase::Published)
            );

            let peer_space = ObjectRef::new(
                HandleType::AddressSpace,
                starts[2].address_space.slot,
                starts[2].address_space.generation,
            )
            .unwrap();
            for third_party in [false, true] {
                let current = if third_party {
                    yield_genuine_to(runtime, publication, starts[0].process)
                } else {
                    (&*life).current_formal_execution().unwrap()
                };
                (&mut *life)
                    .switch_address_space(None, Some(peer_space), 2, |_| {})
                    .unwrap();
                let pressured = (&*life).reclaim_bulk_ptes_for_test(binding);
                let terminal = (&mut *objects)
                    .prepare_bulk_buffer_terminal(
                        buffer,
                        invocation,
                        InvocationTerminalCause::Cancel,
                    )
                    .unwrap();
                assert_eq!(
                    (&mut *life)
                        .prepare_bulk_mapping_terminal_for_reclaim_with_views(
                            &terminal,
                            &*fault,
                            &mut *resident,
                            &current,
                            child.process,
                            term.exit
                        )
                        .err(),
                    Some(KernelStatus::WouldBlock)
                );
                assert_eq!((&*life).reclaim_bulk_ptes_for_test(binding), pressured);
                (&mut *objects).abort_bulk_buffer_terminal(terminal);
                (&mut *life)
                    .switch_address_space(Some(peer_space), None, 2, |_| {})
                    .unwrap();
                let terminal = (&mut *objects)
                    .prepare_bulk_buffer_terminal(
                        buffer,
                        invocation,
                        InvocationTerminalCause::Cancel,
                    )
                    .unwrap();
                let (retry, projection) = (&mut *life)
                    .prepare_bulk_mapping_terminal_for_reclaim_with_views(
                        &terminal,
                        &*fault,
                        &mut *resident,
                        &current,
                        child.process,
                        term.exit,
                    )
                    .unwrap();
                (&*life)
                    .revalidate_reclaim_bulk_mapping_terminal(
                        &retry, &terminal, projection, &current,
                    )
                    .unwrap();
                (&mut *life).abort_bulk_mapping_terminal(retry, &mut *resident);
                (&mut *objects).abort_bulk_buffer_terminal(terminal);
            }
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn genuine_terminal_bulk_two_page_fixture_closes_the_original_private_window_after_all_pages() {
        let (storage, starts, child, permit, authority, backings) =
            genuine_dynamic_runtime_with_image_pages(0b011, 2);
        unsafe {
            let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
            let publication = core::ptr::addr_of_mut!((*storage.0).publication);
            let life = FormalRuntime::lifecycle_ptr(runtime);
            let close = (&*life)
                .preflight_ordinary_start_permit_owned_close(
                    starts[2].process,
                    permit,
                    KernelStatus::Cancelled,
                )
                .unwrap();
            (&*life)
                .revalidate_ordinary_start_permit_owned_close(&close)
                .unwrap();
            assert!((&mut *life)
                .commit_ordinary_start_permit_owned_close(close, &mut *FormalRuntime::objects_ptr(runtime))
                .is_none());
            (&mut *life).revoke_launch_authority(authority).unwrap();
            let current = resume_genuine_runtime_thread(runtime, publication, child);
            exit_genuine_bulk_owner(storage.0, &current);
            let current = (&*life).current_formal_execution().unwrap();
            park_genuine_runtime_current(runtime, publication, &current);
            assert!(
                FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime).unwrap()
            );
            backings(); // Real six-page D130 prefix; the two-page window ACKs only after both close.
            assert!(
                FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime).unwrap()
            );
            assert_eq!(
                (&*life).process_lifecycle(child.process),
                Ok(crate::lifecycle::ProcessLifecycle::Completed)
            );
            assert!(!(&*life)
                .completion_acknowledged(
                    child.process,
                    (&*life).termination_fact(child.process).unwrap().exit
                )
                .unwrap());
            // No bulk or Pending Invocation exists in this helper-only physical-tail check.
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn genuine_current_endpoint_duplicate_uses_original_reference_owner() {
        use crate::capability::ObjectAccess;
        use security::{Deadline, GrantBounds, GrantCeiling, Rights};
        use shared::kernel_abi::{AbsoluteDeadline, CapInvokeControl, CapInvokeRequest,
            GrantRestriction, InvokeMode, RawHandle, ENDPOINT_RIGHT_INVOKE,
            META_OPERATION_CLOSE, META_OPERATION_DUPLICATE};
        let (storage, starts, child, _, _, _backings) = genuine_dynamic_runtime(0b111);
        unsafe {
            let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
            let publication = core::ptr::addr_of_mut!((*storage.0).publication);
            let current = resume_genuine_runtime_thread(runtime, publication, child);
            let mut endpoints = crate::endpoint::EndpointAuthority::new(
                &mut *FormalRuntime::endpoints_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime));
            let endpoint = endpoints.create_unpublished(starts[1].process, 1).unwrap();
            let grant = GrantCeiling::new(GrantBounds::new(Rights::from_bits(ENDPOINT_RIGHT_INVOKE),
                Deadline::new(10_000, 9), 10, 0), endpoints.current_revocation(endpoint).unwrap());
            drop(endpoints);
            let life = FormalRuntime::lifecycle_ptr(runtime);
            let table = (&mut *life).process_handle_table_mut(child.process).unwrap();
            let original = table.issue(endpoint, grant).unwrap();
            let restriction = GrantRestriction { rights: ENDPOINT_RIGHT_INVOKE,
                deadline_ticks: 9_000, operation_budget_ceiling: 5, deadline_epoch: 9,
                delegation_depth: 0, reserved: [0; 3] };
            let objects = &mut *FormalRuntime::objects_ptr(runtime);
            let descriptor_object = objects.mint_buffer(&restriction.to_le_bytes()).unwrap();
            let descriptor = table.issue(descriptor_object, GrantCeiling::new(
                GrantBounds::new(crate::capability::BUFFER_READ, Deadline::new(10_000, 9), 10, 0),
                objects.current_revocation(descriptor_object).unwrap())).unwrap();
            let request = |operation, target, descriptor| CapInvokeRequest { target,
                control: CapInvokeControl::new(operation, InvokeMode::Blocking, 0, 0).unwrap(),
                deadline: AbsoluteDeadline::new(0, 0), inline_words: [0; 2], descriptor };
            let result = FormalRuntime::dispatch_formal_endpoint_meta(runtime, &current,
                request(META_OPERATION_DUPLICATE, original, descriptor), Deadline::new(1_000, 9)).unwrap();
            assert_eq!(result.words[0], KernelStatus::Success as u64);
            let duplicate = RawHandle::from_raw_unchecked(result.words[1]);
            assert_ne!(duplicate, original);
            let copied = (&*life).process_handle_table(child.process).unwrap()
                .resolve(duplicate, HandleType::Endpoint, Rights::from_bits(ENDPOINT_RIGHT_INVOKE)).unwrap();
            assert_eq!(copied.object, endpoint);
            assert_eq!(copied.grant.bounds.operation_budget_ceiling, 5);
            FormalRuntime::dispatch_formal_endpoint_meta(runtime, &current,
                request(META_OPERATION_CLOSE, original, RawHandle::INVALID), Deadline::new(0, 0)).unwrap();
            assert!(crate::endpoint::EndpointAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
                &mut *FormalRuntime::waits_ptr(runtime)).current_revocation(endpoint).is_ok());
            FormalRuntime::dispatch_formal_endpoint_meta(runtime, &current,
                request(META_OPERATION_CLOSE, duplicate, RawHandle::INVALID), Deadline::new(0, 0)).unwrap();
            assert!(crate::endpoint::EndpointAuthority::new(&mut *FormalRuntime::endpoints_ptr(runtime),
                &mut *FormalRuntime::waits_ptr(runtime)).current_revocation(endpoint).is_err());
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn genuine_byte_channel_creation_move_wait_and_final_close() {
        use crate::capability::{ObjectAccess, TransferRequest, prepare_request_attachments,
            publish_request_attachments, deliver_request_attachments};
        use shared::byte_stream::*;
        use shared::kernel_abi::{AbsoluteDeadline, CapInvokeControl, CapInvokeRequest, InvokeMode,
            RawHandle, TransferMode, WaitArguments, WaitControlRequest, WaitControlWord, WaitOperation};
        use security::{Deadline, GrantBounds, GrantCeiling, Rights};
        let (storage, starts, child, _, _, _backings) = genuine_dynamic_runtime(0b111);
        unsafe {
            let runtime = core::ptr::addr_of_mut!((*storage.0).runtime);
            let publication = core::ptr::addr_of_mut!((*storage.0).publication);
            let current = resume_genuine_runtime_thread(runtime, publication, child);
            let life = FormalRuntime::lifecycle_ptr(runtime);
            let objects = FormalRuntime::objects_ptr(runtime);
            let waits = FormalRuntime::waits_ptr(runtime);
            // The right is an explicit test grant; none of the existing boot defaults gain it.
            let creator = (&mut *life).process_handle_table_mut(child.process).unwrap().issue(child.process,
                GrantCeiling::new(GrantBounds::new(
                    Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_CREATE_BYTE_CHANNEL),
                    Deadline::new(10_000, 9), 1_000, 2),
                    (&*life).live_process_revocation(child.process).unwrap())).unwrap();
            let request = CapInvokeRequest { target: creator,
                control: CapInvokeControl::new(shared::kernel_abi::PROCESS_OPERATION_CREATE_BYTE_CHANNEL,
                    InvokeMode::Blocking, 0, 0).unwrap(),
                deadline: AbsoluteDeadline::new(0, 0), inline_words: [0; 2], descriptor: RawHandle::INVALID };
            let result = FormalRuntime::dispatch_formal_create_byte_channel_with_clock(
                runtime, &current, request, || Ok(Deadline::new(1_000, 9))).unwrap();
            let source = RawHandle::from_raw_unchecked(result.words[1]);
            let sink = RawHandle::from_raw_unchecked(result.words[2]);
            let (source_object, sink_object) = {
                let table = (&*life).process_handle_table(child.process).unwrap();
                (table.resolve(source, HandleType::ByteSource, Rights::NONE).unwrap().object,
                    table.resolve(sink, HandleType::ByteSink, Rights::NONE).unwrap().object)
            };
            let mut ipc = crate::ipc_core::IpcAuthority::new(
                &mut *FormalRuntime::endpoints_ptr(runtime), &mut *FormalRuntime::invocations_ptr(runtime),
                &mut *FormalRuntime::replies_ptr(runtime), &mut *waits);
            let invocation = object(HandleType::Invocation, 0, 900);
            let moved = {
                let (sender, receiver) = (&mut *life).live_tables_mut(child.process, starts[2].process).unwrap();
                let mut router = ipc.object_router(&mut *objects);
                let grant = sender.resolve(source, HandleType::ByteSource, Rights::NONE).unwrap().grant;
                prepare_request_attachments(sender, receiver, &[TransferRequest {
                    source, mode: TransferMode::Move, requested: grant.bounds,
                }], invocation, &mut router, Deadline::new(1_000, 9)).unwrap();
                publish_request_attachments(sender, receiver, invocation).unwrap();
                let mut handles = [RawHandle::INVALID];
                deliver_request_attachments(receiver, invocation, &mut handles, &router,
                    Deadline::new(1_000, 9)).unwrap();
                assert!(sender.resolve(source, HandleType::ByteSource, Rights::NONE).is_err());
                assert_eq!(receiver.resolve(handles[0], HandleType::ByteSource, Rights::NONE).unwrap().object,
                    source_object);
                handles[0]
            };
            let sequence = (&*objects).byte_channels().io_plan(source_object, 1).unwrap();
            assert_eq!(sequence.0, 0);
            let wait_request = WaitControlRequest {
                control: WaitControlWord::new(WaitOperation::WaitOne, 0).unwrap(),
                deadline: AbsoluteDeadline::new(9_000, 9),
                arguments: WaitArguments::One { target: moved, interests: BYTE_SOURCE_READABLE | BYTE_SOURCE_EOF,
                    expected: 0 },
            };
            let key = ThreadKey::new(starts[2].thread.slot, starts[2].thread.generation).unwrap();
            let wait = match ipc.prepare_wait_control((&*life).process_handle_table(starts[2].process).unwrap(),
                &*objects, key, wait_request, Deadline::new(1_000, 9)).unwrap() {
                crate::wait::WaitStart::Prepared(wait) => wait,
                _ => panic!("new empty stream must wait"),
            };
            assert_eq!(ipc.commit_wait(wait, Deadline::new(1_000, 9)), Ok(crate::wait::WaitCommit::Waiting));
            let waiter = &mut (*publication).threads[starts[2].thread.slot as usize];
            waiter.state = ThreadState::Waiting;
            waiter.wait = Some(wait);
            // This is the exact HandleTable final-close hook used by D90, after its outer
            // lifecycle/AS proofs. The test does not claim physical Process reclaim.
            (&mut *life).process_handle_table_mut(child.process).unwrap()
                .close_all(&mut ipc.object_router(&mut *objects)).unwrap();
            drop(ipc);
            assert!((&*objects).current_revocation(sink_object).is_err());
            (&mut *publication).project_completed_waits(&mut *waits).unwrap();
            let waiter = &(*publication).threads[starts[2].thread.slot as usize];
            assert_eq!(waiter.state, ThreadState::Ready);
            assert_eq!(waiter.wait, None);
            assert_eq!(waiter.frame.regs[10], KernelStatus::Success as usize);
            assert_eq!(waiter.frame.regs[12], 1);
            let (read, _) = (&mut *objects).byte_channels_mut().read(&mut *waits, source_object, 1,
                |_, _| panic!("EOF never copies user bytes")).unwrap();
            assert_eq!(read.kind, ByteIoOutcomeKind::EndOfFile);
            assert_eq!(read.readiness_sequence, 1);
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn genuine_dynamic_runtime_ready_owner_joins_original_mm_and_publication() {
        let (storage, starts, fact, permit, authority, _backings) = genuine_dynamic_runtime(0b011);
        let runtime = unsafe { core::ptr::addr_of_mut!((*storage.0).runtime) };
        let publication = unsafe { core::ptr::addr_of_mut!((*storage.0).publication) };
        let ledger = unsafe { &*FormalRuntime::boot_generation_ptr(runtime) };
        assert!(!ledger.root_membership(fact.process).unwrap());
        assert!(ledger.terminal_started_root_runtime_facts(fact).is_err());
        assert_eq!(unsafe { FormalRuntime::formal_scheduler_target_available(
            runtime, fact.process, fact.thread, None, None,
        ) }, Ok(true));
        let execution = unsafe { resume_genuine_runtime_thread(runtime, publication, fact) };
        let (current, terminal_only) = unsafe {
            FormalRuntime::validate_formal_current_ordinary_system_trap(runtime)
        }.unwrap();
        assert!(!terminal_only);
        assert_eq!(current.process(), execution.process());
        assert_eq!(current.thread(), execution.thread());
        assert_eq!(current.address_space_satp(), execution.address_space_satp());
        assert_eq!(current.frame(), execution.frame());
        assert_eq!(current.kernel_stack_top(), execution.kernel_stack_top());
        assert!(unsafe { FormalRuntime::validate_formal_current_execution(runtime, &execution) }.is_ok());
        assert!(unsafe { FormalRuntime::validate_formal_current_active_root_trap(runtime) }.is_err());
        assert!(unsafe { FormalRuntime::validate_formal_current_terminal_root_trap(runtime) }.is_err());

        // Real observation Close and LA revoke do not erase the committed ASOwned lease.
        let life = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) };
        let close = life.preflight_ordinary_start_permit_owned_close(starts[2].process, permit,
            KernelStatus::Cancelled).unwrap();
        life.revalidate_ordinary_start_permit_owned_close(&close).unwrap();
        assert!(life.commit_ordinary_start_permit_owned_close(close, unsafe { &mut *FormalRuntime::objects_ptr(runtime) }).is_none());
        life.revoke_launch_authority(authority).unwrap();
        assert!(unsafe { FormalRuntime::validate_formal_current_execution(runtime, &execution) }.is_ok());

        // Both active Yield directions use the actual source/target StartFact and VM proof.
        for next in [starts[0], starts[1], starts[2], fact] {
            let current = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.current_formal_execution().unwrap();
            let plan = unsafe { &*publication }.preflight_formal_yield(|target| unsafe {
                FormalRuntime::formal_scheduler_target_available(runtime, target.process,
                    target.thread, None, None)
            }).unwrap();
            assert_eq!(plan.target().process, next.process);
            let target = plan.target();
            let switch = unsafe { FormalRuntime::preflight_formal_active_yield(runtime, &current,
                target.process, target.thread, target.address_space_satp) }.unwrap();
            assert!(unsafe { FormalRuntime::preflight_formal_active_yield(runtime, &current,
                target.process, target.thread, target.address_space_satp ^ 1) }.is_err());
            let (_, wait_switch) = unsafe { FormalRuntime::preflight_formal_active_wait_target(
                runtime, &current, target.process, target.thread, target.address_space_satp) }.unwrap();
            assert_eq!(wait_switch.target_satp(), Some(target.address_space_satp));
            unsafe { &mut *publication }.commit_formal_yield_source_ready(&plan);
            unsafe { FormalRuntime::commit_formal_active_yield_address_space(runtime, switch,
                |satp| assert_eq!(satp, Some(target.address_space_satp))) };
            let resumed = unsafe { &mut *publication }.commit_formal_yield_target_running(plan);
            unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.validate_current_formal_execution(&resumed).unwrap();
            if next == fact {
                assert!(unsafe { FormalRuntime::validate_formal_current_execution(runtime, &resumed) }.is_ok());
            }
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn genuine_dynamic_runtime_idle_wake_rejoins_same_current_and_vm_owner() {
        let (storage, starts, fact, _, _, _backings) = genuine_dynamic_runtime(0b011);
        let runtime = unsafe { core::ptr::addr_of_mut!((*storage.0).runtime) };
        let publication = unsafe { core::ptr::addr_of_mut!((*storage.0).publication) };
        for root in starts {
            let current = unsafe { resume_genuine_runtime_thread(runtime, publication, root) };
            unsafe { park_genuine_runtime_current(runtime, publication, &current) };
        }
        let execution = unsafe { resume_genuine_runtime_thread(runtime, publication, fact) };
        let (source, wait) = unsafe { park_genuine_runtime_current(runtime, publication, &execution) };
        let generation = unsafe { &*FormalRuntime::boot_generation_ptr(runtime) }
            .preflight_user_execution_admission().unwrap();
        let wrong = crate::lifecycle::BootGenerationId::new(generation.raw() + 1).unwrap();
        for (generation, thread, satp) in [(wrong, fact.thread, execution.address_space_satp()),
            (generation, starts[0].thread, execution.address_space_satp()),
            (generation, fact.thread, execution.address_space_satp() ^ 1)]
        {
            assert!(unsafe { FormalRuntime::preflight_formal_resumable_wait_resume_after_idle_generation(
                runtime, generation, fact.process, thread, satp, 1) }.is_err());
        }
        let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
        let preview = waits.preflight_publish_readiness_batch::<1>(&[(source, 1, false)]).unwrap();
        let mut future = unsafe { &*publication }.preflight_formal_future_wake_batch(&preview).unwrap();
        assert_eq!(future.wakes().as_slice(), &[wait]);
        // The original roots are genuinely Waiting, so the unfiltered original scan selects
        // this waking System child through the same observed-generation policy gate.
        let target = unsafe { &*publication }.preflight_formal_next_ready_target_after_future_wake(
            &future, |target| unsafe { FormalRuntime::formal_scheduler_target_available(runtime,
                target.process, target.thread, None, Some(generation)) }).unwrap();
        assert_eq!(target.process, fact.process);
        let resume = unsafe { &*publication }
            .preflight_formal_resumable_resume_target_after_future_wake(target, &future).unwrap();
        let mut switch = unsafe { FormalRuntime::preflight_formal_resumable_wait_resume_after_idle_generation(
            runtime, generation, fact.process, fact.thread, target.address_space_satp, 1) }.unwrap();
        assert_eq!(waits.commit_publish_readiness_batch(preview).as_slice(), &[wait]);
        unsafe { &mut *publication }.commit_formal_future_wake_batch_in_place(waits, &mut future);
        unsafe { FormalRuntime::commit_formal_address_space_switch_in_place(runtime, &mut switch,
            |satp| assert_eq!(satp, Some(execution.address_space_satp()))) };
        let resumed = unsafe { &mut *publication }.commit_formal_resumable_target_running(resume);
        assert_eq!(resumed.process(), execution.process());
        assert_eq!(resumed.frame(), execution.frame());
        assert!(unsafe { FormalRuntime::validate_formal_current_execution(runtime, &resumed) }.is_ok());
        assert_eq!(waits.registration_count(), 3);
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn genuine_dynamic_runtime_terminal_scratch_commits_successor_and_idle() {
        use crate::lifecycle::{ProcessLifecycle, TerminationActor as Actor, TerminationCause as Cause};
        for (foundation, idle, fatal, mm_loss) in [(0b011, false, false, false),
            (0b111, false, true, false), (0b011, true, true, false), (0b011, false, true, true)] {
            let (storage, starts, fact, permit, authority, _backings) = genuine_dynamic_runtime(foundation);
            let runtime = unsafe { core::ptr::addr_of_mut!((*storage.0).runtime) };
            let publication = unsafe { core::ptr::addr_of_mut!((*storage.0).publication) };
            let life = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) };
            let close = life.preflight_ordinary_start_permit_owned_close(starts[2].process,
                permit, KernelStatus::Cancelled).unwrap();
            life.revalidate_ordinary_start_permit_owned_close(&close).unwrap();
            assert!(life.commit_ordinary_start_permit_owned_close(close, unsafe { &mut *FormalRuntime::objects_ptr(runtime) }).is_none());
            life.revoke_launch_authority(authority).unwrap();
            // Freeze the actual creator Root through its original D90 owner. The child lease
            // is already ASOwned and has no dependency on the creator's current LA/table.
            let mut endpoints = crate::endpoint::EndpointAuthority::new(
                unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
                unsafe { &mut *FormalRuntime::waits_ptr(runtime) });
            let prepared = crate::boot_start::prepare_ordinary_boot_root_exit_d90(
                unsafe { &*FormalRuntime::boot_generation_ptr(runtime) },
                unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }, &endpoints,
                unsafe { &*FormalRuntime::fault_ptr(runtime) }, starts[2].process,
                crate::lifecycle::FORMAL_EXIT_OPERATION, Cause::Fault, Actor::Kernel, 13).unwrap();
            crate::boot_start::commit_prevalidated_ordinary_boot_root_d90(
                unsafe { &mut *FormalRuntime::boot_generation_ptr(runtime) },
                unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }, &mut endpoints,
                unsafe { &mut *FormalRuntime::fault_ptr(runtime) }, prepared);
            drop(endpoints);
            if mm_loss {
                let endpoints = crate::endpoint::EndpointAuthority::new(
                    unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
                    unsafe { &mut *FormalRuntime::waits_ptr(runtime) });
                let prepared = crate::boot_start::prepare_boot_mm_exit_d90(
                    unsafe { &*FormalRuntime::boot_generation_ptr(runtime) },
                    unsafe { &*FormalRuntime::lifecycle_ptr(runtime) },
                    unsafe { &*FormalRuntime::memory_control_ptr(runtime) },
                    unsafe { &*FormalRuntime::objects_ptr(runtime) },
                    unsafe { &*FormalRuntime::boot_ptr(runtime) }.handoff_authority(),
                    &endpoints, unsafe { &*FormalRuntime::fault_ptr(runtime) }, starts[1].process,
                    crate::lifecycle::FORMAL_EXIT_OPERATION, Cause::Fault, Actor::Kernel, 13).unwrap();
                drop(endpoints);
                let mut prepared = MaybeUninit::new(crate::production_runtime::PreparedGenerationD90::Mm(prepared));
                unsafe { FormalRuntime::revalidate_formal_d90(runtime, prepared.assume_init_ref()) }.unwrap();
                unsafe { FormalRuntime::commit_prevalidated_formal_d90_in_place(runtime, prepared.as_mut_ptr()) };
                assert_eq!(unsafe { &*FormalRuntime::memory_control_ptr(runtime) }.phase(),
                    crate::memory_control::MemoryControlPhase::Revoking);
            }
            if idle {
                for root in &starts[..2] {
                    let current = unsafe { resume_genuine_runtime_thread(runtime, publication, *root) };
                    unsafe { park_genuine_runtime_current(runtime, publication, &current) };
                }
            }
            let execution = unsafe { resume_genuine_runtime_thread(runtime, publication, fact) };
            let (current, terminal_only) = unsafe {
                FormalRuntime::validate_formal_current_ordinary_system_trap(runtime)
            }.unwrap();
            assert_eq!(terminal_only, foundation == 0b111 || mm_loss);
            assert_eq!(current.process(), fact.process);
            assert_eq!(unsafe { FormalRuntime::validate_formal_current_execution(runtime, &execution) }.is_err(),
                terminal_only);
            let scratch = unsafe { core::ptr::addr_of_mut!((*storage.0).terminal_scratch) };
            unsafe { FormalTerminalScratch::claim_writing(scratch) };
            let d90 = unsafe { core::ptr::addr_of_mut!((*scratch).d90).cast() };
            let (cause, actor, status) = if fatal { (Cause::Fault, Actor::Kernel, 13) }
                else { (Cause::ExitDeclared, Actor::ProcessSelf, 7) };
            // Invalid fatal status cannot create a usable Dynamic payload or mutate Life.
            let mut invalid = MaybeUninit::uninit();
            assert_eq!(unsafe { FormalRuntime::prepare_formal_ordinary_system_d90_into(
                runtime, &execution, Cause::Fault, Actor::Kernel, 8, invalid.as_mut_ptr()) },
                Err(KernelStatus::OperationDenied));
            unsafe { FormalRuntime::prepare_formal_ordinary_system_d90_into(
                runtime, &execution, cause, actor, status, d90) }.unwrap();
            let plan = unsafe { &*d90 };
            assert!(plan.prospective_root().is_none());
            let expected = unsafe { *plan.expected_fact_ref() };
            assert_eq!(expected.process, fact.process);
            assert_eq!((expected.cause, expected.actor, expected.status), (cause, actor, status));
            let publication_slot = unsafe { core::ptr::addr_of_mut!((*scratch).publication).cast() };
            unsafe { (&*publication).preflight_formal_terminal_publication_into(
                &execution, plan.threads(), plan.event_preview(), publication_slot,
                |target| FormalRuntime::formal_scheduler_target_available(runtime, target.process,
                    target.thread, plan.prospective_root(), None)) }.unwrap();
            let publication_plan = unsafe { &mut *publication_slot };
            assert_eq!(publication_plan.successor_target().is_none(), idle);
            unsafe { FormalRuntime::revalidate_formal_d90(runtime, plan) }.unwrap();
            unsafe { &*publication }.preflight_formal_terminal_publication_commit(publication_plan,
                |target| unsafe { FormalRuntime::formal_scheduler_target_available(runtime,
                    target.process, target.thread, plan.prospective_root(), None) }).unwrap();
            unsafe { FormalRuntime::validate_formal_terminal_current(runtime, &execution, plan) }.unwrap();
            unsafe { &*publication }.exact_current_handles(&execution).unwrap();
            let address_space = unsafe { core::ptr::addr_of_mut!((*scratch).address_space).cast() };
            unsafe { FormalRuntime::prepare_formal_ordinary_terminal_address_space_into(
                runtime, &execution, publication_plan, None, address_space) }.unwrap();
            let address_space = unsafe { &mut *address_space };
            assert_eq!(address_space.resumes_idle(), idle);
            assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.process_lifecycle(fact.process),
                Ok(ProcessLifecycle::Live));
            unsafe {
                FormalTerminalScratch::arm(scratch);
                FormalTerminalScratch::claim_consuming(scratch);
                FormalRuntime::commit_prevalidated_formal_d90_in_place(runtime, d90);
            }
            assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.termination_fact(fact.process), Ok(expected));
            unsafe { &mut *publication }.commit_formal_terminal_threads_frozen(publication_plan);
            unsafe { &mut *publication }.commit_formal_terminal_future_wakes_in_place(
                unsafe { &mut *FormalRuntime::waits_ptr(runtime) }, publication_plan);
            let hardware = address_space.exact_hardware_target_satp();
            unsafe { address_space.commit_in_place(runtime, |satp|
                assert_eq!(satp, if idle { None } else { Some(hardware) })) };
            let next = unsafe { &mut *publication }.commit_formal_terminal_successor_in_place(publication_plan);
            assert_eq!(next.is_none(), idle);
            if let Some(next) = next {
                assert!(unsafe { FormalRuntime::formal_scheduler_target_available(runtime,
                    next.process(), next.thread(), None, None) }.unwrap());
            } else { assert!(unsafe { &*publication }.resumable_idle_publication()); }
            assert!(unsafe { FormalRuntime::formal_scheduler_target_available(runtime,
                fact.process, fact.thread, None, None) }.is_err());
            unsafe { FormalTerminalScratch::empty(scratch) };
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn genuine_dynamic_runtime_actual_pm_death_blocks_even_retained_live_child() {
        let (storage, starts, fact, permit, _, _backings) = genuine_dynamic_runtime(0b111);
        let runtime = unsafe { core::ptr::addr_of_mut!((*storage.0).runtime) };
        let life = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) };
        let close = life.preflight_ordinary_start_permit_owned_close(starts[2].process, permit,
            KernelStatus::Cancelled).unwrap();
        life.revalidate_ordinary_start_permit_owned_close(&close).unwrap();
        assert!(life.commit_ordinary_start_permit_owned_close(close, unsafe { &mut *FormalRuntime::objects_ptr(runtime) }).is_none());
        let mut endpoints = crate::endpoint::EndpointAuthority::new(
            unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
            unsafe { &mut *FormalRuntime::waits_ptr(runtime) });
        let loss = crate::boot_start::prepare_ordinary_boot_root_exit_d90(
            unsafe { &*FormalRuntime::boot_generation_ptr(runtime) }, life, &endpoints,
            unsafe { &*FormalRuntime::fault_ptr(runtime) }, starts[2].process,
            crate::lifecycle::FORMAL_EXIT_OPERATION, crate::lifecycle::TerminationCause::Fault,
            crate::lifecycle::TerminationActor::Kernel, 13).unwrap();
        crate::boot_start::commit_prevalidated_ordinary_boot_root_d90(
            unsafe { &mut *FormalRuntime::boot_generation_ptr(runtime) }, life, &mut endpoints,
            unsafe { &mut *FormalRuntime::fault_ptr(runtime) }, loss);
        drop(endpoints);
        assert_eq!(unsafe { FormalRuntime::formal_scheduler_target_available(runtime,
            fact.process, fact.thread, None, None) }, Ok(true));
        let mut pm = MaybeUninit::<crate::production_runtime::ProductionPreparedBootPmD90>::uninit();
        assert!(unsafe { FormalRuntime::prepare_inactive_generation_pm_termination_into(runtime,
            pm.as_mut_ptr()) }.unwrap());
        unsafe { FormalRuntime::commit_prevalidated_formal_pm_termination_in_place(runtime, pm.as_mut_ptr()) };
        assert_eq!(unsafe { FormalRuntime::formal_scheduler_target_available(runtime,
            fact.process, fact.thread, None, None) }, Err(KernelStatus::ProcessExiting));
        assert_eq!(unsafe { FormalRuntime::preflight_ordinary_live_runtime_owner(runtime, &fact, None) },
            Ok(crate::memory_control::MemoryControlPhase::Active));
        assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.process_lifecycle(fact.process),
            Ok(crate::lifecycle::ProcessLifecycle::Live), "inactive child freeze is the separate handoff 6 gate");
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn genuine_inactive_kernel_freezes_ready_and_waiting_dynamic_children_after_pm_d90() {
        use crate::lifecycle::{ProcessLifecycle, TerminationActor as Actor, TerminationCause as Cause};
        for (waiting, mm_loss, wake_drift) in [(false, false, false), (true, false, false),
            (false, true, false), (true, false, true)] {
            let (storage, starts, fact, permit, authority, _backings) = genuine_dynamic_runtime(0b111);
            let runtime = unsafe { core::ptr::addr_of_mut!((*storage.0).runtime) };
            let publication = unsafe { core::ptr::addr_of_mut!((*storage.0).publication) };
            let mut denied = MaybeUninit::uninit();
            assert_eq!(unsafe { FormalRuntime::prepare_next_inactive_ordinary_system_d90_into(
                runtime, denied.as_mut_ptr()) }, Err(KernelStatus::WrongState));
            let life = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) };
            let close = life.preflight_ordinary_start_permit_owned_close(starts[2].process, permit,
                KernelStatus::Cancelled).unwrap();
            life.revalidate_ordinary_start_permit_owned_close(&close).unwrap();
            assert!(life.commit_ordinary_start_permit_owned_close(close, unsafe { &mut *FormalRuntime::objects_ptr(runtime) }).is_none());
            life.revoke_launch_authority(authority).unwrap();
            let parked = if waiting {
                let current = unsafe { resume_genuine_runtime_thread(runtime, publication, fact) };
                assert_eq!(unsafe { progress_generation_ordinary_system_d90(runtime, publication) },
                    Err(KernelStatus::WrongState));
                let parked = unsafe { park_genuine_runtime_current(runtime, publication, &current) };
                assert_eq!(unsafe { &*FormalRuntime::waits_ptr(runtime) }.registration_count(), 1);
                Some(parked)
            } else { None };
            let mut endpoints = crate::endpoint::EndpointAuthority::new(
                unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
                unsafe { &mut *FormalRuntime::waits_ptr(runtime) });
            let loss = crate::boot_start::prepare_ordinary_boot_root_exit_d90(
                unsafe { &*FormalRuntime::boot_generation_ptr(runtime) },
                unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }, &endpoints,
                unsafe { &*FormalRuntime::fault_ptr(runtime) }, starts[2].process,
                crate::lifecycle::FORMAL_EXIT_OPERATION, Cause::Fault, Actor::Kernel, 13).unwrap();
            crate::boot_start::commit_prevalidated_ordinary_boot_root_d90(
                unsafe { &mut *FormalRuntime::boot_generation_ptr(runtime) },
                unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }, &mut endpoints,
                unsafe { &mut *FormalRuntime::fault_ptr(runtime) }, loss);
            drop(endpoints);
            // Foundation unavailability is insufficient: the PM is still actually Live.
            assert_eq!(unsafe { FormalRuntime::prepare_next_inactive_ordinary_system_d90_into(
                runtime, denied.as_mut_ptr()) }, Err(KernelStatus::WrongState));
            if mm_loss {
                let endpoints = crate::endpoint::EndpointAuthority::new(
                    unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
                    unsafe { &mut *FormalRuntime::waits_ptr(runtime) });
                let loss = crate::boot_start::prepare_boot_mm_exit_d90(
                    unsafe { &*FormalRuntime::boot_generation_ptr(runtime) },
                    unsafe { &*FormalRuntime::lifecycle_ptr(runtime) },
                    unsafe { &*FormalRuntime::memory_control_ptr(runtime) },
                    unsafe { &*FormalRuntime::objects_ptr(runtime) },
                    unsafe { &*FormalRuntime::boot_ptr(runtime) }.handoff_authority(), &endpoints,
                    unsafe { &*FormalRuntime::fault_ptr(runtime) }, starts[1].process,
                    crate::lifecycle::FORMAL_EXIT_OPERATION, Cause::Fault, Actor::Kernel, 13).unwrap();
                drop(endpoints);
                let mut loss = MaybeUninit::new(crate::production_runtime::PreparedGenerationD90::Mm(loss));
                unsafe { FormalRuntime::revalidate_formal_d90(runtime, loss.assume_init_ref()) }.unwrap();
                unsafe { FormalRuntime::commit_prevalidated_formal_d90_in_place(runtime, loss.as_mut_ptr()) };
            }
            assert!(unsafe { progress_generation_idle_pm_d90(runtime, publication) }.unwrap());
            assert_eq!(unsafe { FormalRuntime::formal_scheduler_target_available(runtime,
                fact.process, fact.thread, None, None) }, Err(KernelStatus::ProcessExiting));
            assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.process_lifecycle(fact.process),
                Ok(ProcessLifecycle::Live));
            if !mm_loss {
                assert_eq!(unsafe { FormalRuntime::prepare_next_generation_root_d90(runtime) }.err(),
                    Some(KernelStatus::WrongState), "MM D90 must wait for actual Live children to freeze");
            }
            if wake_drift {
                let mut old = MaybeUninit::uninit();
                assert!(unsafe { FormalRuntime::prepare_next_inactive_ordinary_system_d90_into(
                    runtime, old.as_mut_ptr()) }.unwrap());
                let (source, wait) = parked.unwrap();
                let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
                let preview = waits.preflight_publish_readiness_batch::<1>(&[(source, 1, false)]).unwrap();
                let mut future = unsafe { &*publication }.preflight_formal_future_wake_batch(&preview).unwrap();
                assert_eq!(waits.commit_publish_readiness_batch(preview).as_slice(), &[wait]);
                unsafe { &mut *publication }.commit_formal_future_wake_batch_in_place(waits, &mut future);
                assert!(unsafe { FormalRuntime::revalidate_inactive_ordinary_system_d90(
                    runtime, old.assume_init_ref()) }.is_err());
                assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.process_lifecycle(fact.process),
                    Ok(ProcessLifecycle::Live), "discard the stale preview before any D90 effect");
            }
            assert!(unsafe { progress_generation_ordinary_system_d90(runtime, publication) }.unwrap());
            let life = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
            let terminal = life.termination_fact(fact.process).unwrap();
            assert_eq!((terminal.cause, terminal.actor, terminal.status),
                (Cause::Killed, Actor::Kernel, KernelStatus::ProcessExiting as u64));
            assert_eq!(terminal.context, Some(fact.context));
            assert_eq!(life.process_lifecycle(fact.process), Ok(ProcessLifecycle::ExitPending));
            assert_eq!(unsafe { &*FormalRuntime::waits_ptr(runtime) }.registration_count(), 0);
            assert!(unsafe { &*publication }.resumable_idle_publication());
            assert!(!unsafe { progress_generation_ordinary_system_d90(runtime, publication) }.unwrap());
            assert!(!unsafe { &*FormalRuntime::boot_generation_ptr(runtime) }.root_membership(fact.process).unwrap());
            if !mm_loss {
                assert!(unsafe { progress_generation_root_d90(runtime, publication) }.unwrap());
                assert_eq!(unsafe { &*FormalRuntime::memory_control_ptr(runtime) }.phase(),
                    crate::memory_control::MemoryControlPhase::Revoking);
            }
            // Freeze is not reclaim. No dynamic IPC receipt/backing ACK/completion is invented.
            assert!(!unsafe { FormalRuntime::generation_root_reclaim_complete(runtime) }.unwrap());
            let ledger = unsafe { &*FormalRuntime::boot_generation_ptr(runtime) };
            let active = ledger.retained_mm_memory_control_fact().unwrap();
            let mm_terminal = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
                .termination_fact(starts[1].process).unwrap();
            let control = unsafe { &*FormalRuntime::memory_control_ptr(runtime) };
            assert!(!control.ordinary_creator_retirement_ready());
            assert_eq!(control.preflight_retire(active, &mm_terminal), Err(KernelStatus::WouldBlock),
                "the original unacknowledged lease barrier also blocks ExitPending child retirement");
        }
    }

    // Finite Host policy/identity input; Invocation/Endpoint/Wait/Life owners are the
    // actual Runtime arenas. This does not sign a production application gateway.
    #[cfg(feature = "c4-memory-import")]
    struct ReclaimTestPolicy;
    #[cfg(feature = "c4-memory-import")]
    impl crate::ipc_core::InterfacePolicyAccess for ReclaimTestPolicy {
        fn authorize(&self, _: crate::endpoint::EndpointPublication,
            _: crate::invocation::InvocationRequest, attachments: &[crate::capability::TransferRequest],
            _: shared::kernel_abi::InvokeMode, _: crate::ipc_core::InvocationCallKind,
        ) -> Result<crate::invocation::InvocationPolicyAuthorization, KernelStatus> {
            assert!(attachments.is_empty());
            Ok(crate::invocation::InvocationPolicyAuthorization {
                decision: crate::invocation::InvocationPolicyDecision {
                    operation_units: 2, maximum_call_ticks: 1_000,
                    reservation: crate::invocation::InvocationBudgetSet::new(10, 1, 64, 1),
                    per_origin_outstanding_limit: 8,
                    per_origin_budget_limit: crate::invocation::InvocationBudgetSet::new(80, 8, 512, 8),
                    maximum_delegation_depth: 4,
                    bulk_terminal_disposition: crate::invocation::BulkTerminalDisposition::NoBulk,
                },
                policy_set_digest: crate::invocation::PolicySetDigest::from_authority([0xa5; 32]),
            })
        }
    }
    #[cfg(feature = "c4-memory-import")]
    struct ReclaimTestCaller([crate::lifecycle::SealedCaller; 2]);
    #[cfg(feature = "c4-memory-import")]
    impl crate::lifecycle::CallerIdentityAccess for ReclaimTestCaller {
        fn sealed_caller(&self, process: ObjectRef) -> Result<crate::lifecycle::SealedCaller, KernelStatus> {
            self.0.iter().copied().find(|fact| fact.process == process).ok_or(KernelStatus::StalePermit)
        }
    }

    #[cfg(feature = "c4-memory-import")]
    unsafe fn freeze_genuine_reclaim_generation(runtime: *mut FormalRuntime,
        publication: *mut FormalPublicationState, starts: &[StartFact; 3]) {
        use crate::lifecycle::{TerminationActor as Actor, TerminationCause as Cause};
        let mut endpoints = crate::endpoint::EndpointAuthority::new(
            &mut *FormalRuntime::endpoints_ptr(runtime), &mut *FormalRuntime::waits_ptr(runtime));
        let loss = crate::boot_start::prepare_ordinary_boot_root_exit_d90(
            &*FormalRuntime::boot_generation_ptr(runtime), &*FormalRuntime::lifecycle_ptr(runtime),
            &endpoints, &*FormalRuntime::fault_ptr(runtime), starts[2].process,
            crate::lifecycle::FORMAL_EXIT_OPERATION, Cause::Fault, Actor::Kernel, 13).unwrap();
        crate::boot_start::commit_prevalidated_ordinary_boot_root_d90(
            &mut *FormalRuntime::boot_generation_ptr(runtime), &mut *FormalRuntime::lifecycle_ptr(runtime),
            &mut endpoints, &mut *FormalRuntime::fault_ptr(runtime), loss);
        drop(endpoints);
        assert!(progress_generation_idle_pm_d90(runtime, publication).unwrap());
        assert!(progress_generation_ordinary_system_d90(runtime, publication).unwrap());
        assert!(progress_generation_root_d90(runtime, publication).unwrap());
    }

    #[cfg(feature = "c4-memory-import")]
    unsafe fn assert_genuine_runtime_reclaim_closure(runtime: *mut FormalRuntime, fact: StartFact) {
        use crate::lifecycle::{AddressSpaceClosureKind, LifecycleEpoch};
        let terminal = (&*FormalRuntime::lifecycle_ptr(runtime)).termination_fact(fact.process).unwrap();
        assert!(FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime).unwrap());
        let completion = (&*FormalRuntime::lifecycle_ptr(runtime)).completion_record(fact.process).unwrap();
        assert_eq!(completion.termination, terminal);
        assert_eq!(completion.address_space_closure.kind(), AddressSpaceClosureKind::PublishedD90);
        assert_eq!(completion.address_space_closure.process(), fact.process);
        assert_eq!(completion.address_space_closure.exit(), terminal.exit);
        let object = ObjectRef::new(HandleType::AddressSpace, fact.address_space.slot, fact.address_space.generation).unwrap();
        assert!((&*FormalRuntime::memory_control_ptr(runtime)).ordinary_address_space_owner(object).unwrap().is_none());
        assert!((&*FormalRuntime::memory_control_ptr(runtime)).ordinary_creator_retirement_ready());
        assert_eq!(FormalRuntime::commit_published_d90_final_release(runtime, fact.process, terminal.exit), Ok(completion));
        assert!(!FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime).unwrap());
        let life = &mut *FormalRuntime::lifecycle_ptr(runtime);
        assert_eq!(life.completion_acknowledged(fact.process, terminal.exit), Ok(false));
        let next = life.allocate_draft(LifecycleEpoch::new(40_001).unwrap()).unwrap();
        assert_ne!(next.slot, fact.process.slot, "physical closure must retain PM's ACK backpressure");
        assert_eq!(life.completion_record(fact.process), Ok(completion));
        assert_eq!(life.completion_acknowledged(fact.process, terminal.exit), Ok(false));
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn genuine_dynamic_ipc_reclaim_requires_real_receipt_before_d130() {
        use crate::capability::ObjectAccess;
        use crate::endpoint::{EndpointAuthority, EndpointPublication, ENDPOINT_INVOKE, ENDPOINT_RECEIVE};
        use crate::invocation::{InvocationAuthority, InvocationRequest};
        use shared::kernel_abi::{OperationId, RawHandle};
        use security::{GrantBounds, GrantCeiling, RevocationStamp, Rights};
        for sticky in [true, false] {
            let (storage, starts, fact, permit, authority, _backings) = genuine_dynamic_runtime(0b111);
            let runtime = unsafe { core::ptr::addr_of_mut!((*storage.0).runtime) };
            let publication = unsafe { core::ptr::addr_of_mut!((*storage.0).publication) };
            let life = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) };
            let mut endpoints = EndpointAuthority::new(unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
                unsafe { &mut *FormalRuntime::waits_ptr(runtime) });
            let endpoint = endpoints.create_unpublished(fact.process, 2).unwrap();
            let stamp = endpoints.current_revocation(endpoint).unwrap();
            let grant = |rights| GrantCeiling::new(GrantBounds::new(rights, security::Deadline::new(10_000, 9), 1_000, 4), stamp);
            life.require_ipc_reclaim(fact.process).unwrap();
            let provider_handle = life.live_handles(fact.process).unwrap()
                .issue(endpoint, grant(ENDPOINT_RECEIVE)).unwrap();
            let invocation = if sticky {
                life.live_handles(fact.process).unwrap().close(provider_handle, &mut endpoints).unwrap();
                assert_eq!(endpoints.provider_endpoints(fact.process).unwrap().1, 0);
                None
            } else {
                endpoints.publish_fixture(endpoint, fact.process, EndpointPublication {
                    package_instance_id: [fact.context.package_instance.raw(), 0],
                    workspace_id: [fact.context.workspace.workspace.raw(), 0],
                    interface_id: [5, 6], interface_revision: 3, operation_set_id: 7, invocation_policy_id: 8,
                }).unwrap();
                let caller = starts[0].process;
                endpoints.retain(endpoint).unwrap();
                let caller_handle = life.live_handles(caller).unwrap().issue(endpoint, grant(ENDPOINT_INVOKE)).unwrap();
                let identity = ReclaimTestCaller([life.sealed_caller(caller).unwrap(),
                    life.sealed_caller(fact.process).unwrap()]);
                drop(endpoints);
                let mut ipc = crate::ipc_core::IpcAuthority::new(
                    unsafe { &mut *FormalRuntime::endpoints_ptr(runtime) },
                    unsafe { &mut *FormalRuntime::invocations_ptr(runtime) },
                    unsafe { &mut *FormalRuntime::replies_ptr(runtime) },
                    unsafe { &mut *FormalRuntime::waits_ptr(runtime) });
                let (caller_table, provider_table) = life.live_tables_mut(caller, fact.process).unwrap();
                let start = ipc.invoke_start(caller_table, provider_table,
                    unsafe { &mut *FormalRuntime::objects_ptr(runtime) }, &ReclaimTestPolicy, &identity,
                    crate::ipc_core::InvokeStartRequest { caller, endpoint: caller_handle,
                        request: InvocationRequest { expected_interface_revision: 3, operation: OperationId(42),
                            inline_count: 1, inline: [0xcafe, 0], descriptor_word_count: 0,
                            descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize], attachment_count: 0 },
                        descriptor: RawHandle::INVALID, deadline: security::Deadline::new(1_500, 9),
                        invocation_revocation: RevocationStamp::new(30, 70),
                    }, security::Deadline::new(1_000, 9)).unwrap();
                Some(caller_table.resolve(start.invocation, HandleType::Invocation, Rights::NONE).unwrap().object)
            };
            let life = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) };
            let close = life.preflight_ordinary_start_permit_owned_close(starts[2].process, permit,
                KernelStatus::Cancelled).unwrap();
            life.revalidate_ordinary_start_permit_owned_close(&close).unwrap();
            assert!(life.commit_ordinary_start_permit_owned_close(close, unsafe { &mut *FormalRuntime::objects_ptr(runtime) }).is_none());
            life.revoke_launch_authority(authority).unwrap();
            unsafe { freeze_genuine_reclaim_generation(runtime, publication, &starts) };
            let terminal = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.termination_fact(fact.process).unwrap();
            assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
                .exit_record_ipc_reclaim_complete(fact.process, terminal.exit), Ok(false));
            assert!(!unsafe { FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime) }.unwrap());
            let space = ObjectRef::new(HandleType::AddressSpace, fact.address_space.slot, fact.address_space.generation).unwrap();
            assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.address_space_phase(space),
                Ok(crate::lifecycle::AddressSpacePhase::Frozen));
            if sticky {
                // An eligible Root prefix must not conceal a bad later child or Root.
                let root = starts[2];
                for case in 0..3 {
                    let (process, mut context) = if case == 1 { (root.process, root.context) }
                        else { (fact.process, fact.context) };
                    match case {
                        0 => context.subject = root.context.subject,
                        1 => context.subject = crate::lifecycle::ExecutionSubject::System {
                            assembly: match fact.context.subject {
                                crate::lifecycle::ExecutionSubject::System { assembly, .. } => assembly,
                                _ => unreachable!(),
                            }, package_instance: context.package_instance,
                        },
                        2 => {
                            let package = crate::lifecycle::PackageInstanceId::new(context.package_instance.raw() + 1).unwrap();
                            context.package_instance = package;
                            if let crate::lifecycle::ExecutionSubject::System { package_instance, .. } = &mut context.subject {
                                *package_instance = package;
                            }
                        }
                        _ => unreachable!(),
                    }
                    let old = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }
                        .replace_terminal_context_for_test(process, context);
                    assert!(unsafe { FormalRuntime::progress_generation_ipc_reclaim(runtime,
                        security::Deadline::new(1_004, 9), |_| panic!("no effect before whole-set validation")) }.is_err());
                    assert!(unsafe { FormalRuntime::progress_generation_device_reclaim(runtime,
                        |_| Ok(()), |(), _, _| panic!("no effect before whole-set validation")) }.is_err());
                    assert!(unsafe { FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime) }.is_err());
                    unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }.replace_terminal_context_for_test(process, old);
                    for start in starts {
                        let life = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) };
                        let exit = life.termination_fact(start.process).unwrap().exit;
                        if life.reclaim_requires_ipc(start.process, exit).unwrap() {
                            assert!(!life.exit_record_ipc_reclaim_complete(start.process, exit).unwrap());
                        }
                    }
                }
            }
            let mut rejected = false;
            let mut steps = 0;
            while !unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
                .exit_record_ipc_reclaim_complete(fact.process, terminal.exit).unwrap() {
                assert!(steps < 16); steps += 1;
                let step = unsafe { FormalRuntime::progress_generation_ipc_reclaim(runtime,
                    security::Deadline::new(1_004, 9), |preview| {
                        assert!(preview.wakes().as_slice().is_empty());
                        if !sticky && !rejected { rejected = true; return Err(KernelStatus::ResourceExhausted); }
                        Ok(())
                    }) };
                if step.is_err() {
                    assert_eq!(step.err(), Some(KernelStatus::ResourceExhausted));
                    assert_eq!(InvocationAuthority::new(unsafe { &mut *FormalRuntime::invocations_ptr(runtime) },
                        unsafe { &mut *FormalRuntime::waits_ptr(runtime) }).result(invocation.unwrap()),
                        Err(KernelStatus::WouldBlock));
                    assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.termination_fact(fact.process), Ok(terminal));
                } else { assert!(*step.unwrap().value()); }
            }
            assert_eq!(rejected, !sticky);
            if let Some(invocation) = invocation {
                assert_eq!(InvocationAuthority::new(unsafe { &mut *FormalRuntime::invocations_ptr(runtime) },
                    unsafe { &mut *FormalRuntime::waits_ptr(runtime) }).result(invocation).unwrap().transport,
                    KernelStatus::ProviderDead);
            }
            assert!(unsafe { FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime) }.unwrap());
            assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.address_space_phase(space),
                Ok(crate::lifecycle::AddressSpacePhase::DetachedAwaitingScrub));
            assert!(!*unsafe { FormalRuntime::progress_generation_ipc_reclaim(runtime,
                security::Deadline::new(1_004, 9), |_| panic!("all typed receipts already complete")) }.unwrap().value());
            assert!(!unsafe { &*FormalRuntime::memory_control_ptr(runtime) }.ordinary_creator_retirement_ready());
            assert!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.completion_record(fact.process).is_err());
            _backings();
            unsafe { assert_genuine_runtime_reclaim_closure(runtime, fact) };
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn genuine_dynamic_device_reclaim_consumes_authority_receipt_before_d130() {
        use crate::device::{DeviceLeaseReceipt, DeviceReleasedReceipt};
        use crate::device_gateway::{DeviceGatewaySession, ProductionDeviceGatewayTransport, ProductionDmaControlPage};
        use security::{GrantBounds, GrantCeiling, RevocationStamp, Rights};
        use crate::boot_generation_ledger::DeviceGatewayOperationAuthority;
        use shared::device_gateway::{DeviceClass, DeviceLeaseId,
            DeviceWindowGrant, DmaIsolation, PhysicalDeviceId, PhysicalDeviceLeaseGrant,
            PhysicalDeviceQuiescedGrant, PhysicalDeviceReleasedGrant, PhysicalDeviceStoppedGrant,
            WorkspaceResourceIdentity};
        let (storage, starts, fact, permit, authority, _backings) = genuine_dynamic_runtime(0b111);
        let runtime = unsafe { core::ptr::addr_of_mut!((*storage.0).runtime) };
        let publication = unsafe { core::ptr::addr_of_mut!((*storage.0).publication) };
        // Controlled external HS grants, as in the original Device owner fixtures. These
        // exercise exact Device/Life receipt consumption; no hardware Stop is claimed.
        let grant = PhysicalDeviceLeaseGrant::new(PhysicalDeviceId::new(2, 1).unwrap(),
            DeviceLeaseId::new(2, 1).unwrap(), 7, 11, DeviceClass::Block,
            DmaIsolation::NoIommuBounce, WorkspaceResourceIdentity::new(23, 29).unwrap(), 1,
            [DeviceWindowGrant::new(0, 2, true).unwrap(), DeviceWindowGrant::unused(),
                DeviceWindowGrant::unused(), DeviceWindowGrant::unused()]).unwrap();
        let stamp = RevocationStamp::new(9, 1);
        let receipt = DeviceLeaseReceipt::from_gateway_grant(grant, fact.process,
            fact.lifecycle_epoch, fact.context.workspace.workspace, fact.address_space, 1, stamp).unwrap();
        let objects = unsafe { &mut *FormalRuntime::objects_ptr(runtime) };
        let device = objects.mint_device(receipt).unwrap();
        unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) }.install_device_live(fact.process,
            device, GrantCeiling::new(GrantBounds::new(Rights::NONE,
                security::Deadline::new(10_000, 9), 10, 1), stamp), security::Deadline::new(1_000, 9),
            objects).unwrap();
        let life = unsafe { &mut *FormalRuntime::lifecycle_ptr(runtime) };
        let close = life.preflight_ordinary_start_permit_owned_close(starts[2].process, permit,
            KernelStatus::Cancelled).unwrap();
        life.revalidate_ordinary_start_permit_owned_close(&close).unwrap();
        assert!(life.commit_ordinary_start_permit_owned_close(close, unsafe { &mut *FormalRuntime::objects_ptr(runtime) }).is_none());
        life.revoke_launch_authority(authority).unwrap();
        unsafe { freeze_genuine_reclaim_generation(runtime, publication, &starts) };
        let exit = unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.termination_fact(fact.process).unwrap().exit;
        for step in 0..16 {
            let result = unsafe { FormalRuntime::progress_generation_ipc_reclaim(runtime,
                security::Deadline::new(1_004, 9), |wakes| { assert!(wakes.wakes().as_slice().is_empty()); Ok(()) }) }.unwrap();
            if !*result.value() { break; }
            assert!(step < 15);
        }
        assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .exit_record_device_reclaim_state(fact.process, exit), Ok((true, false)));
        assert!(!unsafe { FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime) }.unwrap());
        let step = || unsafe { FormalRuntime::progress_generation_device_reclaim(runtime,
            |_| panic!("no interrupt sources in this fixture"), |_: (), _, _| panic!("no wakes")) };
        // The genuine candidate now reaches the original generation owner. A vacant
        // production transport refuses it before any Device effect; do not repair/mint a receipt.
        assert_eq!(step(), Err(KernelStatus::WrongState));
        let objects = unsafe { &mut *FormalRuntime::objects_ptr(runtime) };
        assert_eq!(objects.devices_mut().finish_driver_revoke(fact.process, exit), Err(KernelStatus::StalePermit));
        let generation = unsafe { &*FormalRuntime::boot_generation_ptr(runtime) }.generation().unwrap();
        let owner = unsafe { &mut *FormalRuntime::device_generation_ptr(runtime) };
        owner.arm(generation, DeviceGatewayOperationAuthority::from_floor_for_test(100).unwrap(),
            DeviceGatewaySession::new(ProductionDeviceGatewayTransport),
            ProductionDmaControlPage::for_generation(generation)).unwrap();
        owner.commit_started().unwrap();
        let devices = unsafe { &mut *FormalRuntime::objects_ptr(runtime) }.devices_mut();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(200).unwrap();
        let revoke = devices.begin_device_revoke(device, fact.process, exit, &mut operations).unwrap();
        assert_eq!(devices.finish_driver_revoke(fact.process, exit), Err(KernelStatus::StalePermit));
        devices.record_device_quiesced(device, fact.process, exit,
            PhysicalDeviceQuiescedGrant::new(revoke.physical_device, revoke.lease, revoke.lease_epoch,
                revoke.resource_revision, revoke.operation).unwrap()).unwrap();
        let released = DeviceReleasedReceipt::from_hivebase_grant(PhysicalDeviceReleasedGrant::new(
            PhysicalDeviceStoppedGrant::new(revoke.physical_device, revoke.lease, revoke.lease_epoch,
                revoke.resource_revision, revoke.operation).unwrap()), device, revoke.operation).unwrap();
        devices.record_device_released(device, released).unwrap();
        // Only DeviceAuthority can mint the typed driver/exit/count receipt. The actual
        // production closure branch consumes it, and replay has no remaining obligation.
        assert_eq!(step(), Ok(true));
        assert_eq!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }
            .exit_record_device_reclaim_state(fact.process, exit), Ok((true, true)));
        assert_eq!(step(), Ok(false));
        assert!(unsafe { FormalRuntime::progress_ordinary_dynamic_address_space_reclaim(runtime) }.unwrap());
        assert!(!unsafe { &*FormalRuntime::memory_control_ptr(runtime) }.ordinary_creator_retirement_ready());
        assert!(unsafe { &*FormalRuntime::lifecycle_ptr(runtime) }.completion_record(fact.process).is_err());
        _backings();
        unsafe { assert_genuine_runtime_reclaim_closure(runtime, fact) };
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn dynamic_native_service_calls_reach_the_original_object_gates() {
        use runtime_native::trap::TrapCall;
        use shared::kernel_abi::{decode_request, AbsoluteDeadline, RawHandle};
        let handle = |slot, kind| RawHandle::new(slot, 1, kind).unwrap();
        let endpoint = handle(3, HandleType::Endpoint);
        let buffer = handle(9, HandleType::Buffer);
        let reply = handle(10, HandleType::Reply);
        let invocation = handle(11, HandleType::Invocation);
        let end = AbsoluteDeadline::new(900, 1);
        let calls = [
            TrapCall::mm_system_memory_invoke_start(endpoint,
                shared::memory_service::MmSystemMemoryRequest::AcquireBulkBufferWindow {
                    request: shared::memory_service::MmSystemMemoryRequestId::new(1).unwrap(),
                    profile_key: shared::system_boot::IDENTITY_RAW_READ_PROFILE_KEY,
                }, RawHandle::INVALID, end).unwrap(),
            TrapCall::raw_store_service_invoke_start(endpoint,
                shared::raw_store_service::RawStoreEndpointRequest::DescribeCapacity,
                RawHandle::INVALID, end).unwrap(),
            TrapCall::random_service_invoke_start(endpoint,
                shared::random_service::RandomEndpointRequest::DescribeState,
                RawHandle::INVALID, end).unwrap(),
            TrapCall::endpoint_receive(endpoint, 0x4000,
                shared::kernel_abi::RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64, end).unwrap(),
            TrapCall::reply_commit(reply, 0, [0; 2], RawHandle::INVALID, 0).unwrap(),
            TrapCall::reply_describe_caller_source(reply, 0x5000, end).unwrap(),
            TrapCall::buffer_describe_local_window(buffer, end).unwrap(),
            TrapCall::invocation_cancel(invocation).unwrap(),
            TrapCall::invocation_take_result(invocation, 0x6000,
                shared::kernel_abi::INVOCATION_RESULT_ENVELOPE_MAX_BYTES as u64).unwrap(),
            TrapCall::close_invocation(invocation).unwrap(),
            TrapCall::wait_endpoint_request(endpoint, 0, end).unwrap(),
            TrapCall::wait_invocation_terminal(invocation, 0, end).unwrap(),
        ];
        for call in calls {
            let decoded = decode_request(call.call() as u64, call.words());
            assert!(decoded.is_ok(), "{call:?}");
            assert_eq!(formal_dynamic_request_failure(false, decoded), None, "{call:?}");
            assert_eq!(formal_dynamic_request_failure(true, decoded),
                Some(KernelStatus::ProcessExiting), "{call:?}");
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn dynamic_request_policy_keeps_boot_authority_out_of_normal_and_terminal_routes() {
        use shared::kernel_abi::{CurrentExecutionRequest as Execution, DecodedKernelRequest as Request};
        for request in [Execution::ThreadExit { status: 7 },
            Execution::ProcessExitDeclare { status: 9, requested_reason: u32::MAX }]
        {
            assert_eq!(formal_dynamic_request_failure(false, Ok(Request::CurrentExecution(request))), None);
            assert_eq!(formal_dynamic_request_failure(true, Ok(Request::CurrentExecution(request))), None);
        }
        assert_eq!(formal_dynamic_request_failure(false, Ok(Request::CurrentExecution(Execution::Yield))), None);
        assert_eq!(formal_dynamic_request_failure(true, Ok(Request::CurrentExecution(Execution::Yield))),
            Some(KernelStatus::ProcessExiting));
        for request in [
            Execution::BootRootReady { ready_contract_digest: [1; 32] },
            Execution::BootRootReadyFailed { status: 1, mm_stage: None, failure_digest: [2; 32] },
            Execution::BootRootReadyFailed { status: 1,
                mm_stage: Some(shared::kernel_abi::MmInitializationFailureStage::ImportWindowVerify), failure_digest: [2; 32] },
            Execution::BootInstallFaultReplyKey { source: 0x4000_0000 },
        ] {
            assert_eq!(formal_dynamic_request_failure(false, Ok(Request::CurrentExecution(request))),
                Some(KernelStatus::OperationDenied));
            assert_eq!(formal_dynamic_request_failure(true, Ok(Request::CurrentExecution(request))),
                Some(KernelStatus::ProcessExiting));
        }
        let boot_context = Request::CapInvoke(shared::kernel_abi::CapInvokeRequest {
            target: shared::kernel_abi::RawHandle::INVALID,
            control: shared::kernel_abi::CapInvokeControl::new(
                shared::kernel_abi::PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT,
                shared::kernel_abi::InvokeMode::Start, 0, 0).unwrap(),
            deadline: shared::kernel_abi::AbsoluteDeadline::new(0, 0),
            inline_words: [0; shared::kernel_abi::MAX_INLINE_WORDS as usize],
            descriptor: shared::kernel_abi::RawHandle::INVALID,
        });
        assert_eq!(formal_dynamic_request_failure(false, Ok(boot_context)), Some(KernelStatus::UnsupportedOperation));
        assert_eq!(formal_dynamic_request_failure(true, Ok(boot_context)), Some(KernelStatus::ProcessExiting));
        assert_eq!(formal_dynamic_request_failure(false, Err(KernelStatus::InvalidDescriptor)),
            Some(KernelStatus::InvalidDescriptor));
        assert_eq!(formal_dynamic_request_failure(true, Err(KernelStatus::InvalidDescriptor)),
            Some(KernelStatus::ProcessExiting));
    }

    #[test]
    fn formal_boot_root_ready_classifier_is_exhaustive_and_leaf_only() {
        let source = include_str!("formal_runtime.rs");
        let start = source
            .find("unsafe fn formal_handle_boot_root_ready(")
            .unwrap();
        let end = source[start..]
            .find("unsafe fn formal_handle_ordinary_boot_root_ready(")
            .map(|offset| start + offset)
            .unwrap();
        let classifier = &source[start..end];
        for route in [
            "FormalCurrentRoute::Ordinary =>",
            "FormalCurrentRoute::Pm =>",
            "FormalCurrentRoute::MmArmed =>",
            "FormalCurrentRoute::MmActive =>",
            "FormalCurrentRoute::PmTerminalOnly =>",
            "FormalCurrentRoute::OrdinaryTerminalOnly =>",
            "FormalCurrentRoute::MmTerminalOnly =>",
            "FormalCurrentRoute::Dynamic | FormalCurrentRoute::DynamicTerminalOnly =>",
        ] {
            assert_eq!(classifier.matches(route).count(), 1, "{route}");
        }
        for leaf in [
            "formal_handle_ordinary_boot_root_ready(",
            "formal_handle_pm_boot_root_ready(",
            "formal_handle_mm_first_boot_root_ready(",
            "formal_handle_mm_replay_boot_root_ready(",
        ] {
            assert_eq!(classifier.matches(leaf).count(), 1, "{leaf}");
        }
        assert_eq!(classifier.matches("formal_runtime_stop()").count(), 4);
        assert!(!classifier.contains("DecodedKernelRequest"));
        assert!(!classifier.contains("preflight_formal_"));
        assert!(!classifier.contains("dispatch_formal_"));
        assert!(!classifier.contains("commit_formal_"));
        assert!(!classifier.contains("return_formal_reply"));
        assert!(!classifier.contains("UnsupportedOperation"));
        for definition in [
            "#[inline(never)]\nunsafe fn formal_handle_ordinary_boot_root_ready(",
            "#[inline(never)]\nunsafe fn formal_handle_pm_boot_root_ready(",
            "#[inline(never)]\nunsafe fn formal_handle_mm_first_boot_root_ready(",
            "#[inline(never)]\nunsafe fn formal_handle_mm_replay_boot_root_ready(",
        ] {
            assert!(source.contains(definition), "{definition}");
        }
    }

    #[test]
    fn formal_ordinary_and_pm_ready_leaf_order_is_preserved() {
        let source = include_str!("formal_runtime.rs");
        let ordinary_start = source
            .find("unsafe fn formal_handle_ordinary_boot_root_ready(")
            .unwrap();
        let pm_start = source
            .find("unsafe fn formal_handle_pm_boot_root_ready(")
            .unwrap();
        let mm_first_start = source
            .find("unsafe fn formal_handle_mm_first_boot_root_ready(")
            .unwrap();
        let ordinary = &source[ordinary_start..pm_start];
        let ordinary_preflight = ordinary
            .find("preflight_formal_ordinary_boot_root_ready_into")
            .unwrap();
        let future_preflight = ordinary
            .find("preflight_formal_future_wake_batch_into")
            .unwrap();
        let wake_check = ordinary
            .find("if unsafe { (&*prepared.as_ptr()).wakes() } != future.wakes()")
            .unwrap();
        let ready_commit = ordinary
            .find("commit_formal_ordinary_boot_root_ready_in_place")
            .unwrap();
        let reply = ordinary.find("commit_formal_trap_reply(").unwrap();
        let future_commit = ordinary
            .find("commit_formal_future_wake_batch_in_place")
            .unwrap();
        let restore = ordinary.find("formal_restore_leaf()").unwrap();
        assert!(ordinary_preflight < future_preflight);
        assert!(future_preflight < wake_check);
        assert!(wake_check < ready_commit);
        assert!(ready_commit < reply);
        assert!(reply < future_commit);
        assert!(future_commit < restore);
        assert!(!ordinary.contains("preflight_formal_ordinary_boot_root_ready("));
        assert!(!ordinary.contains("commit_formal_ordinary_boot_root_ready(runtime"));

        let pm = &source[pm_start..mm_first_start];
        let handles = pm.find("exact_current_handles").unwrap();
        let dispatch = pm.find("dispatch_formal_pm_boot_root_ready").unwrap();
        let wakes = pm.find("if !wakes.as_slice().is_empty()").unwrap();
        let reply = pm.find("return_formal_reply").unwrap();
        assert!(handles < dispatch);
        assert!(dispatch < wakes);
        assert!(wakes < reply);
        assert!(!pm.contains("formal_mm_ready"));
    }

    #[test]
    fn formal_mm_first_and_replay_ready_leafs_are_isolated() {
        let source = include_str!("formal_runtime.rs");
        let first_start = source
            .find("unsafe fn formal_handle_mm_first_boot_root_ready(")
            .unwrap();
        let replay_start = source
            .find("unsafe fn formal_handle_mm_replay_boot_root_ready(")
            .unwrap();
        let dispatcher = source
            .find("pub extern \"C\" fn formal_runtime_dispatch_rust()")
            .unwrap();
        let first = &source[first_start..replay_start];
        let handles = first.find("exact_current_handles").unwrap();
        let target = first.find("preflight_formal_mm_ready_target").unwrap();
        let switch = first.find("preflight_formal_mm_ready_switch").unwrap();
        let wait = first.find("preflight_formal_mm_ready_wait").unwrap();
        let dispatch = first.find("dispatch_formal_mm_boot_root_ready").unwrap();
        let wake_check = first
            .find("if commit.wakes().as_slice() != [publication_plan.pm_wait()]")
            .unwrap();
        let take = first.find("take_formal_mm_ready_wait_result").unwrap();
        let reply = first.find("commit_formal_trap_reply(").unwrap();
        let mm_ready = first.find("commit_formal_mm_ready_mm_ready").unwrap();
        let pm_frame = first.find("pm_frame.regs[10]").unwrap();
        let pm_ready = first.find("commit_formal_mm_ready_pm_ready").unwrap();
        let address_switch = first.find("commit_formal_address_space_switch").unwrap();
        let pm_running = first.find("commit_formal_mm_ready_pm_running").unwrap();
        let postcheck = first.find("if read_satp()").unwrap();
        let restore = first.find("formal_restore_leaf()").unwrap();
        assert!(handles < target);
        assert!(target < switch);
        assert!(switch < wait);
        assert!(wait < dispatch);
        assert!(dispatch < wake_check);
        assert!(!first[dispatch..take].contains("validate_formal_current_committed_mm_trap"));
        assert!(wake_check < take);
        assert!(take < reply);
        assert!(reply < mm_ready);
        assert!(mm_ready < pm_frame);
        assert!(pm_frame < pm_ready);
        assert!(pm_ready < address_switch);
        assert!(address_switch < pm_running);
        assert!(pm_running < postcheck);
        assert!(postcheck < restore);
        let retry = first.find("FormalMmReadyDispatchError::Retry").unwrap();
        let retry_reply = first[retry..].find("return_formal_reply").unwrap() + retry;
        assert!(dispatch < retry);
        assert!(retry < retry_reply);
        assert!(retry_reply < take);
        let retry_branch = &first[retry..take];
        for forbidden in [
            "take_formal_mm_ready_wait_result",
            "commit_formal_mm_ready_mm_ready",
            "commit_formal_mm_ready_pm_ready",
            "commit_formal_address_space_switch",
        ] {
            assert!(!retry_branch.contains(forbidden), "{forbidden}");
        }
        assert!(!first.contains("FORMAL_TERMINAL_SCRATCH"));

        let replay = &source[replay_start..dispatcher];
        let handles = replay.find("exact_current_handles").unwrap();
        let observe = replay
            .find("observe_formal_committed_mm_boot_root_ready")
            .unwrap();
        let reply = replay.find("return_formal_reply").unwrap();
        assert!(handles < observe);
        assert!(observe < reply);
        assert!(!replay.contains("wakes.as_slice()"));
        assert!(!replay.contains("WakeBatch::new"));
        assert!(!replay.contains("preflight_formal_mm_ready_target"));
        assert!(!replay.contains("preflight_formal_mm_ready_wait"));
        assert!(!replay.contains("dispatch_formal_mm_boot_root_ready"));
        assert!(!replay.contains("validate_formal_c3_committed_mm_current"));
        assert!(!replay.contains("dispatch_production_boot_root_ready"));
        assert!(!replay.contains("commit_formal_address_space_switch"));

        let production = include_str!("production_runtime.rs");
        let observe_start = production
            .find("pub(crate) unsafe fn observe_formal_committed_mm_boot_root_ready(")
            .unwrap();
        let observe_end = production[observe_start..]
            .find("pub(crate) unsafe fn take_formal_mm_ready_wait_result(")
            .map(|offset| observe_start + offset)
            .unwrap();
        let observe = &production[observe_start..observe_end];
        assert!(observe.contains("validate_formal_current_committed_mm_trap"));
        assert!(observe.contains("preflight_formal_c3_committed_mm_canonical_handles"));
        assert_eq!(observe.matches("observe_committed_mm_ready(").count(), 1);
        for forbidden in [
            "dispatch_production_boot_root_ready",
            "validate_formal_c3_committed_mm_current",
            "resident",
            "waits",
            "materializer",
            "scrub",
            "gateway",
        ] {
            assert!(!observe.contains(forbidden), "{forbidden}");
        }
    }

    #[test]
    fn inactive_generation_pm_barrier_rejects_unpublished_generation_without_consuming_sleep() {
        let mut fixture = PublicationFixture::new();
        let mut runtime_storage = Box::<MaybeUninit<FormalRuntime>>::new_uninit();
        unsafe {
            FormalRuntime::init_in_place(
                runtime_storage.as_mut_ptr().cast::<FormalRuntime>(),
                fixture.token(),
            )
        };
        let runtime = runtime_storage.as_mut_ptr().cast::<FormalRuntime>();
        let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
        let waiter = ThreadKey::new(0, 1).unwrap();
        waits.bind_thread(waiter).unwrap();
        let sleep = match waits
            .prepare_wait(
                waiter,
                &[],
                security::Deadline::new(100_000_000_001, 1),
                security::Deadline::new(1, 1),
            )
            .unwrap()
        {
            crate::wait::WaitStart::Prepared(sleep) => sleep,
            crate::wait::WaitStart::Immediate(_) => panic!("sleep must remain pending"),
        };
        waits
            .commit_wait(sleep, security::Deadline::new(1, 1))
            .unwrap();
        let before = (
            waits.next_deadline().unwrap(),
            waits.registration_count(),
            unsafe { (&*FormalRuntime::boot_generation_ptr(runtime)).phase() },
            unsafe { (&*FormalRuntime::lifecycle_ptr(runtime)).execution_inactive() },
        );
        assert!(unsafe { &*fixture.state.as_ptr() }.resumable_idle_publication());
        assert_eq!(
            unsafe { progress_generation_idle_pm_d90(runtime, fixture.state.as_mut_ptr()) },
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            (
                waits.next_deadline().unwrap(),
                waits.registration_count(),
                unsafe { (&*FormalRuntime::boot_generation_ptr(runtime)).phase() },
                unsafe { (&*FormalRuntime::lifecycle_ptr(runtime)).execution_inactive() },
            ),
            before
        );
        assert!(unsafe { &*fixture.state.as_ptr() }.resumable_idle_publication());
    }

    #[test]
    fn inactive_generation_pm_barrier_rejects_running_publication_before_authority_access() {
        let mut fixture = PublicationFixture::new();
        let mut runtime_storage = Box::<MaybeUninit<FormalRuntime>>::new_uninit();
        unsafe {
            FormalRuntime::init_in_place(
                runtime_storage.as_mut_ptr().cast::<FormalRuntime>(),
                fixture.token(),
            )
        };
        let runtime = runtime_storage.as_mut_ptr().cast::<FormalRuntime>();
        let mut publication = unsafe {
            FormalProcessPublication::new(
                fixture.state.as_mut_ptr(),
                FormalRuntime::waits_ptr(runtime),
            )
        };
        let process = object(HandleType::Process, 0, 1);
        let thread = object(HandleType::Thread, 0, 1);
        publish_ready_thread(&mut publication, process, thread, 0x1001);
        make_running(&mut publication, process, thread, 0x1001);
        let before = unsafe {
            let state = &*fixture.state.as_ptr();
            (
                state.current_thread,
                state.current_context,
                (*publication.thread_ptr(0)).state,
                (*publication.thread_ptr(0)).wait,
                (&*FormalRuntime::boot_generation_ptr(runtime)).phase(),
            )
        };
        assert_eq!(
            unsafe { progress_generation_idle_pm_d90(runtime, fixture.state.as_mut_ptr()) },
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            unsafe {
                let state = &*fixture.state.as_ptr();
                (
                    state.current_thread,
                    state.current_context,
                    (*publication.thread_ptr(0)).state,
                    (*publication.thread_ptr(0)).wait,
                    (&*FormalRuntime::boot_generation_ptr(runtime)).phase(),
                )
            },
            before
        );
    }

    #[test]
    fn formal_pm_terminal_preflight_rejects_missing_current_without_consuming_waiters() {
        let mut publication_fixture = PublicationFixture::new();
        let mut runtime = Box::<MaybeUninit<FormalRuntime>>::new_uninit();
        let publication = publication_fixture.token();
        unsafe {
            FormalRuntime::init_in_place(runtime.as_mut_ptr().cast::<FormalRuntime>(), publication)
        };
        let runtime = runtime.as_mut_ptr().cast::<FormalRuntime>();

        let waits = unsafe { &mut *FormalRuntime::waits_ptr(runtime) };
        let waiter = crate::wait::ThreadKey::new(0, 1).unwrap();
        waits.bind_thread(waiter).unwrap();
        let source = waits.create_source().unwrap();
        let wait = match waits
            .prepare_wait(
                waiter,
                &[crate::wait::WaitSpec {
                    source,
                    interests: 1,
                    observed_sequence: 0,
                    user_key: 0,
                }],
                security::Deadline::new(10, 1),
                security::Deadline::new(1, 1),
            )
            .unwrap()
        {
            crate::wait::WaitStart::Prepared(wait) => wait,
            crate::wait::WaitStart::Immediate(_) => panic!("test wait unexpectedly ready"),
        };
        assert_eq!(
            waits.commit_wait(wait, security::Deadline::new(1, 1)),
            Ok(crate::wait::WaitCommit::Waiting)
        );
        assert_eq!(waits.registration_count(), 1);

        let phase_before = unsafe { (&*FormalRuntime::boot_generation_ptr(runtime)).phase() };
        let lifecycle_before = unsafe {
            (&*FormalRuntime::lifecycle_ptr(runtime))
                .current_formal_execution()
                .err()
        };
        let publication_before = unsafe {
            (
                (*publication_fixture.state.as_ptr()).current_thread,
                (*publication_fixture.state.as_ptr()).current_context,
            )
        };
        let execution = FormalFirstVuExecution::new(
            object(HandleType::Process, 0, 1),
            object(HandleType::Thread, 0, 1),
            0x8000_0000_0000_0123,
            0x4000,
            0x8000,
        );
        assert!(matches!(
            unsafe {
                FormalRuntime::prepare_formal_pm_terminal_address_space_switch(runtime, &execution)
            },
            Err(KernelStatus::WrongState)
        ));
        assert_eq!(waits.registration_count(), 1);
        assert_eq!(
            unsafe { (&*FormalRuntime::boot_generation_ptr(runtime)).phase() },
            phase_before
        );
        assert_eq!(
            unsafe {
                (&*FormalRuntime::lifecycle_ptr(runtime))
                    .current_formal_execution()
                    .err()
            },
            lifecycle_before
        );
        assert_eq!(
            unsafe {
                (
                    (*publication_fixture.state.as_ptr()).current_thread,
                    (*publication_fixture.state.as_ptr()).current_context,
                )
            },
            publication_before
        );
    }

    #[test]
    fn formal_pm_terminal_preflight_rejects_current_tuple_drift_before_vm_preflight() {
        let mut publication_fixture = PublicationFixture::new();
        let mut runtime = Box::<MaybeUninit<FormalRuntime>>::new_uninit();
        let publication = publication_fixture.token();
        unsafe {
            FormalRuntime::init_in_place(runtime.as_mut_ptr().cast::<FormalRuntime>(), publication)
        };
        let runtime = runtime.as_mut_ptr().cast::<FormalRuntime>();
        let waits_before = unsafe { (&*FormalRuntime::waits_ptr(runtime)).registration_count() };
        let phase_before = unsafe { (&*FormalRuntime::boot_generation_ptr(runtime)).phase() };
        let lifecycle_before = unsafe {
            (&*FormalRuntime::lifecycle_ptr(runtime))
                .current_formal_execution()
                .err()
        };
        let publication_before = unsafe {
            (
                (*publication_fixture.state.as_ptr()).current_thread,
                (*publication_fixture.state.as_ptr()).current_context,
            )
        };
        let execution = FormalFirstVuExecution::new(
            object(HandleType::Process, 0, 1),
            object(HandleType::Thread, 0, 1),
            0x8000_0000_0000_0123,
            0x4000,
            0x8000,
        );
        assert!(matches!(
            unsafe {
                FormalRuntime::prepare_formal_pm_terminal_address_space_switch(runtime, &execution)
            },
            Err(KernelStatus::WrongState)
        ));
        assert_eq!(
            unsafe { (&*FormalRuntime::waits_ptr(runtime)).registration_count() },
            waits_before
        );
        assert_eq!(
            unsafe { (&*FormalRuntime::boot_generation_ptr(runtime)).phase() },
            phase_before
        );
        assert_eq!(
            unsafe {
                (&*FormalRuntime::lifecycle_ptr(runtime))
                    .current_formal_execution()
                    .err()
            },
            lifecycle_before
        );
        assert_eq!(
            unsafe {
                (
                    (*publication_fixture.state.as_ptr()).current_thread,
                    (*publication_fixture.state.as_ptr()).current_context,
                )
            },
            publication_before
        );
    }

    #[test]
    fn formal_uaccess_checker_is_artifact_neutral_and_closes_spi() {
        let full_source = include_str!("uaccess.S");
        let checker = full_source.find("__scriptos_uaccess_fault_check:").unwrap();
        let source = &full_source[checker..];
        let spp_gate = source.find("csrr    t0, sstatus").unwrap();
        let cause_gate = source.find("csrr    t0, scause").unwrap();
        assert!(spp_gate < cause_gate);
        assert!(source.contains("andi    t0, t0, 0x100         # sstatus.SPP"));
        assert!(source.contains("lla     t1, __scriptos_uaccess_load_byte"));
        assert!(source.contains("lla     t1, __scriptos_uaccess_store_byte"));
        assert!(source.contains("lla     t0, __scriptos_uaccess_fault_resume"));
        assert!(full_source.contains(
            "csrc    sstatus, t0       # keep the kernel-domain SPIE/SIE gate closed after sret"
        ));
        assert!(full_source.contains("sd      t0, 0(sp)"));
        assert!(full_source.contains("csrw    sepc, t0"));
        assert!(full_source.contains("csrw    scause, t0"));
        assert!(full_source.contains("csrw    stval, t0"));
        assert!(source.contains("j       uaccess_fatal_hook"));
        assert!(!source.contains("_stack_top"));
        assert!(!source.contains("kernel_panic"));
        let wrapper = include_str!("uaccess.rs");
        assert!(wrapper.contains("outer_trap_is_ecall"));
        assert!(!wrapper.contains("save_outer_trap_csrs"));
        assert!(!wrapper.contains("restore_outer_trap_csrs"));
    }

    #[test]
    fn formal_mm_snapshot_prepares_user_permit_before_mutable_table_projection() {
        let source = include_str!("production_runtime.rs");
        let prepare = source
            .find("prepare_formal_snapshot_control_buffer_source")
            .unwrap();
        let dispatch = source
            .find("dispatch_formal_snapshot_control_buffer")
            .unwrap();
        assert!(prepare < dispatch);
        let end = dispatch
            + source[dispatch..]
                .find(
                    "\n    #[cfg(target_arch = \"riscv64\")]\n    pub(crate) unsafe fn dispatch_formal_buffer_close",
                )
                .unwrap();
        let body = &source[dispatch..end];
        assert!(!body.contains("validate_formal_current_mm_trap"));
        assert!(!body.contains("current_execution"));
        assert!(body.contains("mut source: FormalControlSnapshotSource"));
    }

    #[test]
    fn bootstrap_v1_admits_one_nonzero_virtual_hart_bit() {
        assert_eq!(single_vhart_domain(0), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(single_vhart_domain(1), Ok((1, 0b10)));
        assert_eq!(single_vhart_domain(63), Ok((63, 1u64 << 63)));
        assert_eq!(
            single_vhart_domain(64),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            single_vhart_domain(u64::MAX),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    fn start_fact(process: ObjectRef, thread: ObjectRef) -> crate::lifecycle::StartFact {
        use crate::lifecycle::{
            AddressSpaceId, AssemblyRevision, BoundExecutionContext, ExecutionSubject,
            InitialGrantDigest, LaunchOperationId, LifecycleEpoch, PackageInstanceId, PermitIssuer,
            UserId, WorkspaceId,
        };

        crate::lifecycle::StartFact {
            process,
            thread,
            launch: LaunchOperationId::new(1).unwrap(),
            lifecycle_epoch: LifecycleEpoch::new(1).unwrap(),
            initial_grant_digest: InitialGrantDigest::from_bytes([0x31; 32]),
            initial_layout_seal_digest: [0x41; 32],
            address_space: AddressSpaceId::new(0, 1).unwrap(),
            issuer: PermitIssuer::Assembler {
                assembly: AssemblyRevision::new(1).unwrap(),
            },
            context: BoundExecutionContext {
                subject: ExecutionSubject::User(UserId::new(1).unwrap()),
                workspace: crate::lifecycle::WorkspaceGeneration {
                    workspace: WorkspaceId::new(1).unwrap(),
                    generation: 1,
                },
                package_instance: PackageInstanceId::new(1).unwrap(),
                process,
            },
            abi_revision: shared::kernel_abi::KERNEL_ABI_REVISION,
            start_commit_sequence: 1,
        }
    }

    fn publish_ready_thread(
        publication: &mut FormalProcessPublication,
        process: ObjectRef,
        thread: ObjectRef,
        satp: usize,
    ) {
        publication.reserve_launch_slots(process, thread).unwrap();
        publication.preflight_commit(process, thread).unwrap();
        publication.commit_process_live(ProcessPublication {
            fact: start_fact(process, thread),
            address_space_satp: satp,
        });
        publication.commit_thread_ready(InitialThreadPublication {
            process,
            thread,
            execution_class: ExecutionClass::NativeRv64Integer,
            entry_va: 0x4000,
            initial_sp: 0x9000,
            tls_tp: Some(0xa000),
            startup_data_va: 0xb000,
            startup_data_bytes: 128,
            startup_abi_revision: 1,
        });
    }

    fn publish_ready_sibling_thread(
        publication: &mut FormalProcessPublication,
        process: ObjectRef,
        thread: ObjectRef,
    ) {
        let process_slot = process.slot as usize;
        let thread_slot = thread.slot as usize;
        let key = ThreadKey::new(thread.slot, thread.generation).unwrap();
        unsafe {
            let process_record = &mut *publication.process_ptr(process_slot);
            assert_eq!(process_record.state, ProcessState::Live);
            assert_eq!(process_record.generation, process.generation);
            let thread_record = &mut *publication.thread_ptr(thread_slot);
            assert_eq!(thread_record.state, ThreadState::Vacant);
            (&*publication.waits).preflight_bind_thread(key).unwrap();
            (&mut *publication.waits).commit_bind_thread(key);
            *thread_record = Thread::vacant();
            thread_record.state = ThreadState::Ready;
            thread_record.generation = thread.generation;
            thread_record.process = process_slot;
            thread_record.execution_class = ExecutionClass::NativeRv64Integer;
            thread_record.frame.sepc = 0x4000;
            process_record.live_threads += 1;
        }
    }

    fn preflight_empty_formal_future(
        publication: &FormalProcessPublication,
        waits: &ProductionWaitCore,
    ) -> PreparedFormalFutureWakeBatch {
        let preview = waits.preflight_publish_readiness_batch::<1>(&[]).unwrap();
        unsafe { &*publication.state }
            .preflight_formal_future_wake_batch(&preview)
            .unwrap()
    }

    fn commit_lifecycle_freeze(
        publication: &mut FormalProcessPublication,
        waits: &mut ProductionWaitCore,
        process: ObjectRef,
        threads: &[ThreadKey],
    ) {
        let publication_freeze = publication
            .preflight_freeze_process_threads_exact::<PRODUCTION_THREAD_SLOTS>(process, threads)
            .unwrap();
        let wait_freeze = waits
            .preflight_freeze_threads_exact::<PRODUCTION_THREAD_SLOTS>(threads)
            .unwrap();
        publication
            .revalidate_process_threads_exact(&publication_freeze)
            .unwrap();
        waits
            .revalidate_prepared_freeze_batch(&wait_freeze)
            .unwrap();
        waits.commit_prepared_freeze_batch(wait_freeze);
        publication.commit_freeze_process_threads_exact(publication_freeze);
    }

    fn make_running(
        publication: &mut FormalProcessPublication,
        process: ObjectRef,
        thread: ObjectRef,
        satp: usize,
    ) {
        let running = publication
            .preflight_formal_running(process, thread, satp)
            .unwrap();
        let (process, thread, satp, frame, stack_top) = running.into_parts();
        publication.commit_formal_running(crate::lifecycle::FormalRunningPublication::new(
            process, thread, satp, frame, stack_top,
        ));
    }

    #[test]
    fn formal_ready_scan_is_current_relative_and_idle_starts_at_lowest_slot() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let p1 = object(HandleType::Process, 1, 1);
        let t1 = object(HandleType::Thread, 5, 1);
        let p2 = object(HandleType::Process, 2, 1);
        let t2 = object(HandleType::Thread, 1, 1);
        let p3 = object(HandleType::Process, 3, 1);
        let t3 = object(HandleType::Thread, 9, 1);
        publish_ready_thread(&mut publication, p1, t1, 0x1001);
        publish_ready_thread(&mut publication, p2, t2, 0x1002);
        publish_ready_thread(&mut publication, p3, t3, 0x1003);
        make_running(&mut publication, p1, t1, 0x1001);
        let state = unsafe { &*publication.state };
        let target = state
            .preflight_formal_next_ready_target(|_| Ok(true))
            .unwrap();
        assert_eq!(target.thread, t3);
        let prepared = state.preflight_formal_yield(|_| Ok(true)).unwrap();
        unsafe { &mut *publication.state }.commit_formal_yield(prepared);
        let wrapped = unsafe { &*publication.state }
            .preflight_formal_next_ready_target(|_| Ok(true))
            .unwrap();
        assert_eq!(wrapped.thread, t2);

        let mut idle_fixture = PublicationFixture::new();
        let mut idle = idle_fixture.token();
        let low_process = object(HandleType::Process, 0, 1);
        let low_thread = object(HandleType::Thread, 7, 1);
        let high_process = object(HandleType::Process, 1, 1);
        let high_thread = object(HandleType::Thread, 3, 1);
        publish_ready_thread(&mut idle, low_process, low_thread, 0x2001);
        publish_ready_thread(&mut idle, high_process, high_thread, 0x2002);
        let target = unsafe { &*idle.state }
            .preflight_formal_next_ready_target(|_| Ok(true))
            .unwrap();
        assert_eq!(target.thread, high_thread); // slot 3 precedes slot 7 in idle order.
    }

    #[test]
    fn formal_scheduler_admission_skips_blocked_candidates_and_rejects_torn_identity() {
        // Publication contract control. The callback models the exact ledger availability
        // result; it does not manufacture Lifecycle D90 or claim native execution evidence.
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let source = object(HandleType::Process, 0, 1);
        let current = object(HandleType::Thread, 0, 1);
        let blocked = object(HandleType::Process, 1, 1);
        let low = object(HandleType::Thread, 1, 1);
        let independent = object(HandleType::Process, 2, 1);
        let high = object(HandleType::Thread, 9, 1);
        for (process, thread, satp) in [
            (source, current, 0x5101),
            (blocked, low, 0x5102),
            (independent, high, 0x5103),
        ] {
            publish_ready_thread(&mut publication, process, thread, satp);
        }
        make_running(&mut publication, source, current, 0x5101);
        let admit = |target: &PreparedFormalReadyTarget| Ok(target.process != blocked);
        let state = unsafe { &*publication.state };
        assert_eq!(
            state
                .preflight_formal_next_ready_target(admit)
                .unwrap()
                .thread,
            high
        );
        assert_eq!(
            state.preflight_formal_yield(admit).unwrap().target.thread,
            high
        );
        let future = preflight_empty_formal_future(&publication, &fixture.waits);
        let prepared = state
            .preflight_formal_terminal_publication(
                &publication.current_formal_execution().unwrap(),
                &[ThreadKey::new(current.slot, current.generation).unwrap()],
                future,
                admit,
            )
            .unwrap();
        assert_eq!(
            prepared.successor_target().map(|(_, thread, _)| thread),
            Some(high)
        );
        assert_eq!(
            state.preflight_formal_terminal_publication_commit(&prepared, admit),
            Ok(())
        );
        assert_eq!(
            state.preflight_formal_terminal_publication_commit(&prepared, |_| Ok(true)),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            state
                .preflight_formal_next_ready_target(|_| Ok(false))
                .err(),
            Some(KernelStatus::WouldBlock)
        );
        assert_eq!(
            state
                .preflight_formal_next_ready_target(|_| Err(KernelStatus::StalePermit))
                .err(),
            Some(KernelStatus::StalePermit)
        );
        // A false availability decision never hides a malformed publication record.
        unsafe { (*publication.thread_ptr(low.slot as usize)).generation = 0 };
        assert_eq!(
            unsafe { &*publication.state }
                .preflight_formal_next_ready_target(admit)
                .err(),
            Some(KernelStatus::StalePermit)
        );
        assert_eq!(publication.current_execution().unwrap().thread(), current);
    }

    #[test]
    fn formal_future_and_timer_wakes_filter_blocked_low_slot_without_losing_independent_wakes() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let blocked = object(HandleType::Process, 0, 1);
        let low = object(HandleType::Thread, 1, 1);
        let independent = object(HandleType::Process, 1, 1);
        let high = object(HandleType::Thread, 9, 1);
        let source = fixture.waits.create_source().unwrap();
        let mut ids = [None; 2];
        for (index, (process, thread, satp)) in
            [(blocked, low, 0x5201), (independent, high, 0x5202)]
                .into_iter()
                .enumerate()
        {
            publish_ready_thread(&mut publication, process, thread, satp);
            let key = ThreadKey::new(thread.slot, thread.generation).unwrap();
            let crate::wait::WaitStart::Prepared(wait) = fixture
                .waits
                .prepare_wait(
                    key,
                    &[crate::wait::WaitSpec {
                        source,
                        interests: 1,
                        observed_sequence: 0,
                        user_key: index as u64,
                    }],
                    security::Deadline::new(100, 1),
                    security::Deadline::new(1, 1),
                )
                .unwrap()
            else {
                panic!("source is initially unavailable")
            };
            assert_eq!(
                fixture
                    .waits
                    .commit_wait(wait, security::Deadline::new(2, 1)),
                Ok(crate::wait::WaitCommit::Waiting)
            );
            unsafe {
                (*publication.thread_ptr(thread.slot as usize)).state = ThreadState::Waiting;
                (*publication.thread_ptr(thread.slot as usize)).wait = Some(wait);
            }
            ids[index] = Some(wait);
        }
        let admit = |target: &PreparedFormalReadyTarget| Ok(target.process != blocked);
        let preview = fixture
            .waits
            .preflight_publish_readiness_batch::<1>(&[(source, 1, false)])
            .unwrap();
        let future = unsafe { &*publication.state }
            .preflight_formal_future_wake_batch(&preview)
            .unwrap();
        let state = unsafe { &*publication.state };
        assert_eq!(
            state
                .preflight_formal_next_ready_target_after_future_wake(&future, admit)
                .unwrap()
                .thread,
            high
        );
        assert_eq!(
            state
                .preflight_formal_readiness_preemption_target(
                    &future,
                    PRODUCTION_THREAD_SLOTS,
                    admit
                )
                .unwrap()
                .unwrap()
                .thread,
            high
        );
        assert!(state
            .preflight_formal_readiness_preemption_target(&future, PRODUCTION_THREAD_SLOTS, |_| Ok(
                false
            ))
            .unwrap()
            .is_none());
        assert!(state
            .preflight_formal_readiness_preemption_target(&future, high.slot as usize, admit)
            .unwrap()
            .is_none());
        assert_eq!(fixture.waits.registration_count(), 2);
        assert_eq!(fixture.waits.source_snapshot(source), Ok((0, 0)));
        let wakes = fixture.waits.expire_due(security::Deadline::new(100, 1));
        assert_eq!(wakes.as_slice(), &[ids[0].unwrap(), ids[1].unwrap()]);
        let prepared = state
            .preflight_formal_wake_batch(&fixture.waits, &wakes)
            .unwrap();
        let target = state
            .preflight_formal_next_ready_target_after_wake(&prepared, admit)
            .unwrap();
        assert_eq!(target.thread, high);
        let resume = state
            .preflight_formal_resumable_resume_target(target, &prepared)
            .unwrap();
        unsafe { &mut *publication.state }.commit_formal_wake_batch(&mut fixture.waits, prepared);
        let running =
            unsafe { &mut *publication.state }.commit_formal_resumable_target_running(resume);
        assert_eq!(running.process(), independent);
        assert_eq!(
            unsafe { (*publication.thread_ptr(low.slot as usize)).state },
            ThreadState::Ready
        );
        assert_eq!(fixture.waits.registration_count(), 0);
    }

    /// Host half of the readiness-preemption tail: the wake commit followed by the same
    /// Yield publication halves (the address-space switch is the riscv64-only leaf).
    #[test]
    fn formal_readiness_preemption_switches_to_lowest_waking_slot_not_current() {
        // Scenario 1: thread A Running, the batch wakes only Waiting B; the new tail hands
        // control to B and leaves A Ready.
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let process_a = object(HandleType::Process, 0, 1);
        let thread_a = object(HandleType::Thread, 2, 1);
        let process_b = object(HandleType::Process, 1, 1);
        let thread_b = object(HandleType::Thread, 5, 1);
        publish_ready_thread(&mut publication, process_a, thread_a, 0x5101);
        publish_ready_thread(&mut publication, process_b, thread_b, 0x5102);
        make_running(&mut publication, process_a, thread_a, 0x5101);
        let waiting_key = ThreadKey::new(thread_b.slot, thread_b.generation).unwrap();
        let wake_source = fixture.waits.create_source().unwrap();
        let wait = match fixture
            .waits
            .prepare_wait(
                waiting_key,
                &[crate::wait::WaitSpec {
                    source: wake_source,
                    interests: 1,
                    observed_sequence: 0,
                    user_key: 0x51,
                }],
                security::Deadline::new(100, 1),
                security::Deadline::new(1, 1),
            )
            .unwrap()
        {
            crate::wait::WaitStart::Prepared(wait) => wait,
            crate::wait::WaitStart::Immediate(_) => panic!("unexpected immediate wait"),
        };
        assert_eq!(
            fixture
                .waits
                .commit_wait(wait, security::Deadline::new(2, 1))
                .unwrap(),
            crate::wait::WaitCommit::Waiting
        );
        unsafe {
            (*publication.thread_ptr(thread_b.slot as usize)).state = ThreadState::Waiting;
            (*publication.thread_ptr(thread_b.slot as usize)).wait = Some(wait);
        }
        let preview = fixture
            .waits
            .preflight_publish_readiness_batch::<1>(&[(wake_source, 1, false)])
            .unwrap();
        let mut future = unsafe { &*publication.state }
            .preflight_formal_future_wake_batch(&preview)
            .unwrap();
        let state = unsafe { &*publication.state };
        let target = state
            .preflight_formal_readiness_preemption_target(&future, state.current_thread, |_| {
                Ok(true)
            })
            .unwrap()
            .unwrap();
        assert_eq!(target.thread, thread_b);
        let prepared = state
            .preflight_formal_readiness_preemption_yield(target)
            .unwrap();
        let wakes = fixture.waits.commit_publish_readiness_batch(preview);
        assert_eq!(wakes.as_slice(), &[wait]);
        let mut state = unsafe { &mut *publication.state };
        state.commit_formal_future_wake_batch_in_place(&mut fixture.waits, &mut future);
        state.assert_formal_yield_commit_ready(&prepared);
        state.commit_formal_yield(prepared);
        let state = unsafe { &*publication.state };
        assert_eq!(state.current_thread, thread_b.slot as usize);
        assert_eq!(
            unsafe { (*publication.thread_ptr(thread_b.slot as usize)).state },
            ThreadState::Running
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(thread_b.slot as usize)).wait },
            None
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(thread_a.slot as usize)).state },
            ThreadState::Ready
        );

        // Scenario 2: an empty wake batch never leaves the current root.
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let process_a = object(HandleType::Process, 0, 1);
        let thread_a = object(HandleType::Thread, 2, 1);
        publish_ready_thread(&mut publication, process_a, thread_a, 0x5201);
        make_running(&mut publication, process_a, thread_a, 0x5201);
        let future = preflight_empty_formal_future(&publication, &fixture.waits);
        let state = unsafe { &*publication.state };
        assert!(state
            .preflight_formal_readiness_preemption_target(&future, state.current_thread, |_| Ok(
                true
            ))
            .unwrap()
            .is_none());
        assert_eq!(state.current_thread, thread_a.slot as usize);
        assert_eq!(
            unsafe { (*publication.thread_ptr(thread_a.slot as usize)).state },
            ThreadState::Running
        );

        // Scenario 3: a smaller-slot thread that is already Ready but outside the batch cannot
        // jump the queue; the batch-selected B still wins over Ready C.
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let process_a = object(HandleType::Process, 0, 1);
        let thread_a = object(HandleType::Thread, 6, 1);
        let process_c = object(HandleType::Process, 1, 1);
        let thread_c = object(HandleType::Thread, 1, 1);
        let process_b = object(HandleType::Process, 2, 1);
        let thread_b = object(HandleType::Thread, 9, 1);
        publish_ready_thread(&mut publication, process_a, thread_a, 0x5301);
        publish_ready_thread(&mut publication, process_c, thread_c, 0x5302);
        publish_ready_thread(&mut publication, process_b, thread_b, 0x5303);
        make_running(&mut publication, process_a, thread_a, 0x5301);
        let waiting_key = ThreadKey::new(thread_b.slot, thread_b.generation).unwrap();
        let wake_source = fixture.waits.create_source().unwrap();
        let wait = match fixture
            .waits
            .prepare_wait(
                waiting_key,
                &[crate::wait::WaitSpec {
                    source: wake_source,
                    interests: 1,
                    observed_sequence: 0,
                    user_key: 0x53,
                }],
                security::Deadline::new(100, 1),
                security::Deadline::new(1, 1),
            )
            .unwrap()
        {
            crate::wait::WaitStart::Prepared(wait) => wait,
            crate::wait::WaitStart::Immediate(_) => panic!("unexpected immediate wait"),
        };
        assert_eq!(
            fixture
                .waits
                .commit_wait(wait, security::Deadline::new(2, 1))
                .unwrap(),
            crate::wait::WaitCommit::Waiting
        );
        unsafe {
            (*publication.thread_ptr(thread_b.slot as usize)).state = ThreadState::Waiting;
            (*publication.thread_ptr(thread_b.slot as usize)).wait = Some(wait);
        }
        let preview = fixture
            .waits
            .preflight_publish_readiness_batch::<1>(&[(wake_source, 1, false)])
            .unwrap();
        let mut future = unsafe { &*publication.state }
            .preflight_formal_future_wake_batch(&preview)
            .unwrap();
        let state = unsafe { &*publication.state };
        let target = state
            .preflight_formal_readiness_preemption_target(&future, state.current_thread, |_| {
                Ok(true)
            })
            .unwrap()
            .unwrap();
        assert_eq!(target.thread, thread_b);
        assert_ne!(target.thread, thread_c);
        let prepared = state
            .preflight_formal_readiness_preemption_yield(target)
            .unwrap();
        let wakes = fixture.waits.commit_publish_readiness_batch(preview);
        assert_eq!(wakes.as_slice(), &[wait]);
        let mut state = unsafe { &mut *publication.state };
        state.commit_formal_future_wake_batch_in_place(&mut fixture.waits, &mut future);
        state.assert_formal_yield_commit_ready(&prepared);
        state.commit_formal_yield(prepared);
        let state = unsafe { &*publication.state };
        assert_eq!(state.current_thread, thread_b.slot as usize);
        assert_ne!(state.current_thread, thread_c.slot as usize);
        assert_eq!(
            unsafe { (*publication.thread_ptr(thread_c.slot as usize)).state },
            ThreadState::Ready
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(thread_a.slot as usize)).state },
            ThreadState::Ready
        );
    }

    #[test]
    fn formal_terminal_publication_freezes_exact_threads_and_excludes_siblings() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let exiting_process = object(HandleType::Process, 0, 1);
        let current_thread = object(HandleType::Thread, 0, 1);
        let sibling_thread = object(HandleType::Thread, 1, 1);
        let target_process = object(HandleType::Process, 1, 1);
        let target_thread = object(HandleType::Thread, 2, 1);
        publish_ready_thread(&mut publication, exiting_process, current_thread, 0x3101);
        publish_ready_sibling_thread(&mut publication, exiting_process, sibling_thread);
        publish_ready_thread(&mut publication, target_process, target_thread, 0x3102);
        make_running(&mut publication, exiting_process, current_thread, 0x3101);
        let sibling_key = ThreadKey::new(sibling_thread.slot, sibling_thread.generation).unwrap();
        let sibling_source = fixture.waits.create_source().unwrap();
        let sibling_wait = match fixture
            .waits
            .prepare_wait(
                sibling_key,
                &[crate::wait::WaitSpec {
                    source: sibling_source,
                    interests: 1,
                    observed_sequence: 0,
                    user_key: 0x31,
                }],
                security::Deadline::new(100, 1),
                security::Deadline::new(1, 1),
            )
            .unwrap()
        {
            crate::wait::WaitStart::Prepared(wait) => wait,
            crate::wait::WaitStart::Immediate(_) => panic!("unexpected immediate wait"),
        };
        assert_eq!(
            fixture
                .waits
                .commit_wait(sibling_wait, security::Deadline::new(2, 1))
                .unwrap(),
            crate::wait::WaitCommit::Waiting
        );
        unsafe {
            (*publication.thread_ptr(sibling_thread.slot as usize)).state = ThreadState::Waiting;
            (*publication.thread_ptr(sibling_thread.slot as usize)).wait = Some(sibling_wait);
        }
        let current = publication.current_formal_execution().unwrap();
        let future = preflight_empty_formal_future(&publication, &fixture.waits);
        let mut prepared = unsafe { &*publication.state }
            .preflight_formal_terminal_publication(
                &current,
                &[
                    ThreadKey::new(current_thread.slot, current_thread.generation).unwrap(),
                    ThreadKey::new(sibling_thread.slot, sibling_thread.generation).unwrap(),
                ],
                future,
                |_| Ok(true),
            )
            .unwrap();
        assert_eq!(
            prepared
                .successor_target()
                .map(|(process, thread, _)| (process, thread)),
            Some((target_process, target_thread))
        );
        assert!(prepared.successor_target().is_some());
        unsafe { &*publication.state }
            .preflight_formal_terminal_publication_commit(&prepared, |_| Ok(true))
            .unwrap();
        commit_lifecycle_freeze(
            &mut publication,
            &mut fixture.waits,
            exiting_process,
            &[
                ThreadKey::new(current_thread.slot, current_thread.generation).unwrap(),
                sibling_key,
            ],
        );
        assert_eq!(
            fixture
                .waits
                .preflight_take_result(sibling_wait)
                .unwrap()
                .result()
                .status,
            KernelStatus::ProcessExiting
        );
        unsafe { &mut *publication.state }.commit_formal_terminal_threads_frozen(&mut prepared);
        assert_eq!(
            unsafe { (*publication.thread_ptr(current_thread.slot as usize)).state },
            ThreadState::Frozen
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(sibling_thread.slot as usize)).state },
            ThreadState::Frozen
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(sibling_thread.slot as usize)).wait },
            None
        );
        unsafe { &mut *publication.state }
            .commit_formal_terminal_future_wakes(&mut fixture.waits, &mut prepared);
        let next = unsafe { &mut *publication.state }
            .commit_formal_terminal_successor(prepared)
            .unwrap();
        assert_eq!(next.process(), target_process);
        assert_eq!(next.thread(), target_thread);
        assert_eq!(
            publication.current_formal_execution().unwrap().thread(),
            target_thread
        );
    }

    #[test]
    fn formal_terminal_freeze_requires_lifecycle_publication_commit() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let process = object(HandleType::Process, 0, 1);
        let thread = object(HandleType::Thread, 0, 1);
        publish_ready_thread(&mut publication, process, thread, 0x3111);
        make_running(&mut publication, process, thread, 0x3111);
        let current = publication.current_formal_execution().unwrap();
        let future = preflight_empty_formal_future(&publication, &fixture.waits);
        let mut prepared = unsafe { &*publication.state }
            .preflight_formal_terminal_publication(
                &current,
                &[ThreadKey::new(thread.slot, thread.generation).unwrap()],
                future,
                |_| Ok(true),
            )
            .unwrap();

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
            (&mut *publication.state).commit_formal_terminal_threads_frozen(&mut prepared);
        }));
        assert!(result.is_err());
        assert!(!prepared.threads_frozen);
        unsafe {
            assert_eq!(
                (*publication.thread_ptr(thread.slot as usize)).state,
                ThreadState::Running
            );
            assert_eq!((*publication.thread_ptr(thread.slot as usize)).wait, None);
        }
    }

    #[test]
    fn formal_terminal_freeze_rejects_identity_or_state_drift_without_repair() {
        for tamper_state in [false, true] {
            let mut fixture = PublicationFixture::new();
            let mut publication = fixture.token();
            let process = object(HandleType::Process, 0, 1);
            let thread = object(HandleType::Thread, 0, 1);
            publish_ready_thread(&mut publication, process, thread, 0x3121);
            make_running(&mut publication, process, thread, 0x3121);
            let current = publication.current_formal_execution().unwrap();
            let future = preflight_empty_formal_future(&publication, &fixture.waits);
            let mut prepared = unsafe { &*publication.state }
                .preflight_formal_terminal_publication(
                    &current,
                    &[ThreadKey::new(thread.slot, thread.generation).unwrap()],
                    future,
                    |_| Ok(true),
                )
                .unwrap();
            unsafe { &*publication.state }
                .preflight_formal_terminal_publication_commit(&prepared, |_| Ok(true))
                .unwrap();
            commit_lifecycle_freeze(
                &mut publication,
                &mut fixture.waits,
                process,
                &[ThreadKey::new(thread.slot, thread.generation).unwrap()],
            );
            unsafe {
                let thread_record = &mut *publication.thread_ptr(thread.slot as usize);
                if tamper_state {
                    thread_record.state = ThreadState::Ready;
                } else {
                    thread_record.process = 1;
                }
            }

            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                (&mut *publication.state).commit_formal_terminal_threads_frozen(&mut prepared);
            }));
            assert!(result.is_err());
            assert!(!prepared.threads_frozen);
            unsafe {
                let thread_record = &*publication.thread_ptr(thread.slot as usize);
                assert_eq!(
                    thread_record.state,
                    if tamper_state {
                        ThreadState::Ready
                    } else {
                        ThreadState::Frozen
                    }
                );
                assert_eq!(thread_record.process, if tamper_state { 0 } else { 1 });
            }
        }
    }

    #[test]
    fn formal_terminal_current_may_be_a_noninitial_thread() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let process = object(HandleType::Process, 0, 1);
        let initial_thread = object(HandleType::Thread, 0, 1);
        let current_thread = object(HandleType::Thread, 5, 1);
        let target_process = object(HandleType::Process, 1, 1);
        let target_thread = object(HandleType::Thread, 7, 1);
        publish_ready_thread(&mut publication, process, initial_thread, 0x3151);
        publish_ready_sibling_thread(&mut publication, process, current_thread);
        publish_ready_thread(&mut publication, target_process, target_thread, 0x3152);
        unsafe {
            let state = &mut *publication.state;
            let thread = &mut *publication.thread_ptr(current_thread.slot as usize);
            thread.state = ThreadState::Running;
            state.current_thread = current_thread.slot as usize;
            state.current_context = core::ptr::addr_of!(thread.frame) as usize;
            state.current_address_space_satp = 0x3151;
            state.current_kernel_stack_top = core::ptr::addr_of!(state.kernel_stacks)
                .cast::<KernelStack>()
                .add(current_thread.slot as usize)
                as usize
                + KERNEL_STACK_BYTES;
        }
        let current = publication.current_formal_execution().unwrap();
        let future = preflight_empty_formal_future(&publication, &fixture.waits);
        let prepared = unsafe { &*publication.state }
            .preflight_formal_terminal_publication(
                &current,
                &[
                    ThreadKey::new(initial_thread.slot, initial_thread.generation).unwrap(),
                    ThreadKey::new(current_thread.slot, current_thread.generation).unwrap(),
                ],
                future,
                |_| Ok(true),
            )
            .unwrap();
        assert_eq!(
            prepared.successor_target().map(|(_, thread, _)| thread),
            Some(target_thread)
        );
    }

    #[test]
    fn formal_terminal_exact_set_rejects_omission_duplicate_and_stale_without_mutation() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let process = object(HandleType::Process, 0, 1);
        let current_thread = object(HandleType::Thread, 0, 1);
        let sibling_thread = object(HandleType::Thread, 1, 1);
        publish_ready_thread(&mut publication, process, current_thread, 0x3201);
        publish_ready_sibling_thread(&mut publication, process, sibling_thread);
        make_running(&mut publication, process, current_thread, 0x3201);
        let current = publication.current_formal_execution().unwrap();
        let current_key = ThreadKey::new(current_thread.slot, current_thread.generation).unwrap();
        let sibling_key = ThreadKey::new(sibling_thread.slot, sibling_thread.generation).unwrap();

        let future = preflight_empty_formal_future(&publication, &fixture.waits);
        assert!(matches!(
            unsafe { &*publication.state }.preflight_formal_terminal_publication(
                &current,
                &[current_key],
                future,
                |_| Ok(true)
            ),
            Err(KernelStatus::StalePermit)
        ));
        let future = preflight_empty_formal_future(&publication, &fixture.waits);
        assert!(matches!(
            unsafe { &*publication.state }.preflight_formal_terminal_publication(
                &current,
                &[current_key, current_key],
                future,
                |_| Ok(true)
            ),
            Err(KernelStatus::InvalidDescriptor)
        ));
        let future = preflight_empty_formal_future(&publication, &fixture.waits);
        assert!(matches!(
            unsafe { &*publication.state }.preflight_formal_terminal_publication(
                &current,
                &[
                    current_key,
                    ThreadKey::new(sibling_key.slot, sibling_key.generation + 1).unwrap(),
                ],
                future,
                |_| Ok(true)
            ),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(
            publication.current_formal_execution().unwrap().thread(),
            current_thread
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(current_thread.slot as usize)).state },
            ThreadState::Running
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(sibling_thread.slot as usize)).state },
            ThreadState::Ready
        );
    }

    #[test]
    fn formal_terminal_rejects_future_wake_for_exiting_process() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let process = object(HandleType::Process, 0, 1);
        let current_thread = object(HandleType::Thread, 0, 1);
        let waiter_process = object(HandleType::Process, 1, 1);
        let waiter_thread = object(HandleType::Thread, 1, 1);
        publish_ready_thread(&mut publication, process, current_thread, 0x3251);
        publish_ready_thread(&mut publication, waiter_process, waiter_thread, 0x3252);
        make_running(&mut publication, process, current_thread, 0x3251);
        let waiter = ThreadKey::new(waiter_thread.slot, waiter_thread.generation).unwrap();
        let source = fixture.waits.create_source().unwrap();
        let wait = match fixture
            .waits
            .prepare_wait(
                waiter,
                &[crate::wait::WaitSpec {
                    source,
                    interests: 1,
                    observed_sequence: 0,
                    user_key: 0x32,
                }],
                security::Deadline::new(100, 1),
                security::Deadline::new(1, 1),
            )
            .unwrap()
        {
            crate::wait::WaitStart::Prepared(wait) => wait,
            crate::wait::WaitStart::Immediate(_) => panic!("unexpected immediate wait"),
        };
        assert_eq!(
            fixture
                .waits
                .commit_wait(wait, security::Deadline::new(2, 1))
                .unwrap(),
            crate::wait::WaitCommit::Waiting
        );
        unsafe {
            (*publication.thread_ptr(waiter_thread.slot as usize)).state = ThreadState::Waiting;
            (*publication.thread_ptr(waiter_thread.slot as usize)).wait = Some(wait);
        }
        let preview = fixture
            .waits
            .preflight_publish_readiness_batch::<1>(&[(source, 1, false)])
            .unwrap();
        let mut future = unsafe { &*publication.state }
            .preflight_formal_future_wake_batch(&preview)
            .unwrap();
        unsafe {
            future.entries[0].assume_init_mut().process = process;
        }
        let current = publication.current_formal_execution().unwrap();
        assert!(matches!(
            unsafe { &*publication.state }.preflight_formal_terminal_publication(
                &current,
                &[ThreadKey::new(current_thread.slot, current_thread.generation).unwrap()],
                future,
                |_| Ok(true)
            ),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(
            publication.current_formal_execution().unwrap().thread(),
            current_thread
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(waiter_thread.slot as usize)).state },
            ThreadState::Waiting
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(waiter_thread.slot as usize)).wait },
            Some(wait)
        );
    }

    #[test]
    fn formal_terminal_successor_is_current_relative_and_wraps() {
        for (with_after_anchor, expected_slot) in [(true, 7), (false, 1)] {
            let mut fixture = PublicationFixture::new();
            let mut publication = fixture.token();
            let exiting_process = object(HandleType::Process, 0, 1);
            let current_thread = object(HandleType::Thread, 5, 1);
            let wrapped_process = object(HandleType::Process, 1, 1);
            let wrapped_thread = object(HandleType::Thread, 1, 1);
            publish_ready_thread(&mut publication, exiting_process, current_thread, 0x3301);
            publish_ready_thread(&mut publication, wrapped_process, wrapped_thread, 0x3302);
            if with_after_anchor {
                publish_ready_thread(
                    &mut publication,
                    object(HandleType::Process, 2, 1),
                    object(HandleType::Thread, 7, 1),
                    0x3303,
                );
            }
            make_running(&mut publication, exiting_process, current_thread, 0x3301);
            let current = publication.current_formal_execution().unwrap();
            let future = preflight_empty_formal_future(&publication, &fixture.waits);
            let prepared = unsafe { &*publication.state }
                .preflight_formal_terminal_publication(
                    &current,
                    &[ThreadKey::new(current_thread.slot, current_thread.generation).unwrap()],
                    future,
                    |_| Ok(true),
                )
                .unwrap();
            assert_eq!(prepared.successor_target().unwrap().1.slot, expected_slot);
        }
    }

    #[test]
    fn formal_terminal_future_wake_precedes_existing_ready_candidate() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let exiting_process = object(HandleType::Process, 0, 1);
        let current_thread = object(HandleType::Thread, 0, 1);
        let waiter_process = object(HandleType::Process, 1, 1);
        let waiter_thread = object(HandleType::Thread, 2, 1);
        let ready_process = object(HandleType::Process, 2, 1);
        let ready_thread = object(HandleType::Thread, 3, 1);
        publish_ready_thread(&mut publication, exiting_process, current_thread, 0x3401);
        publish_ready_thread(&mut publication, waiter_process, waiter_thread, 0x3402);
        publish_ready_thread(&mut publication, ready_process, ready_thread, 0x3403);
        make_running(&mut publication, exiting_process, current_thread, 0x3401);
        let waiter = ThreadKey::new(waiter_thread.slot, waiter_thread.generation).unwrap();
        let source = fixture.waits.create_source().unwrap();
        let wait = match fixture
            .waits
            .prepare_wait(
                waiter,
                &[crate::wait::WaitSpec {
                    source,
                    interests: 1,
                    observed_sequence: 0,
                    user_key: 0x34,
                }],
                security::Deadline::new(100, 1),
                security::Deadline::new(1, 1),
            )
            .unwrap()
        {
            crate::wait::WaitStart::Prepared(wait) => wait,
            crate::wait::WaitStart::Immediate(_) => panic!("unexpected immediate wait"),
        };
        assert_eq!(
            fixture
                .waits
                .commit_wait(wait, security::Deadline::new(2, 1))
                .unwrap(),
            crate::wait::WaitCommit::Waiting
        );
        unsafe {
            (*publication.thread_ptr(waiter_thread.slot as usize)).state = ThreadState::Waiting;
            (*publication.thread_ptr(waiter_thread.slot as usize)).wait = Some(wait);
        }
        let preview = fixture
            .waits
            .preflight_publish_readiness_batch::<1>(&[(source, 7, false)])
            .unwrap();
        let future = unsafe { &*publication.state }
            .preflight_formal_future_wake_batch(&preview)
            .unwrap();
        let current = publication.current_formal_execution().unwrap();
        let mut prepared = unsafe { &*publication.state }
            .preflight_formal_terminal_publication(
                &current,
                &[ThreadKey::new(current_thread.slot, current_thread.generation).unwrap()],
                future,
                |_| Ok(true),
            )
            .unwrap();
        assert_eq!(
            prepared.successor_target().map(|(_, thread, _)| thread),
            Some(waiter_thread)
        );
        fixture.waits.commit_publish_readiness_batch(preview);
        unsafe { &*publication.state }
            .preflight_formal_terminal_publication_commit(&prepared, |_| Ok(true))
            .unwrap();
        commit_lifecycle_freeze(
            &mut publication,
            &mut fixture.waits,
            exiting_process,
            &[ThreadKey::new(current_thread.slot, current_thread.generation).unwrap()],
        );
        unsafe { &mut *publication.state }.commit_formal_terminal_threads_frozen(&mut prepared);
        unsafe { &mut *publication.state }
            .commit_formal_terminal_future_wakes(&mut fixture.waits, &mut prepared);
        let next = unsafe { &mut *publication.state }
            .commit_formal_terminal_successor(prepared)
            .unwrap();
        assert_eq!(next.thread(), waiter_thread);
        assert_eq!(
            unsafe { (*publication.thread_ptr(ready_thread.slot as usize)).state },
            ThreadState::Ready
        );
    }

    #[test]
    fn formal_terminal_no_candidate_selects_resumable_idle() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let process = object(HandleType::Process, 0, 1);
        let thread = object(HandleType::Thread, 0, 1);
        publish_ready_thread(&mut publication, process, thread, 0x3501);
        make_running(&mut publication, process, thread, 0x3501);
        let current = publication.current_formal_execution().unwrap();
        let future = preflight_empty_formal_future(&publication, &fixture.waits);
        let mut prepared = unsafe { &*publication.state }
            .preflight_formal_terminal_publication(
                &current,
                &[ThreadKey::new(thread.slot, thread.generation).unwrap()],
                future,
                |_| Ok(true),
            )
            .unwrap();
        assert!(prepared.successor_target().is_none());
        assert_eq!(prepared.successor_target(), None);
        assert_eq!(
            prepared.resumable_idle_satp(),
            Some(unsafe { (*publication.state).kernel_idle_satp })
        );
        unsafe { &*publication.state }
            .preflight_formal_terminal_publication_commit(&prepared, |_| Ok(true))
            .unwrap();
        commit_lifecycle_freeze(
            &mut publication,
            &mut fixture.waits,
            process,
            &[ThreadKey::new(thread.slot, thread.generation).unwrap()],
        );
        unsafe { &mut *publication.state }.commit_formal_terminal_threads_frozen(&mut prepared);
        unsafe { &mut *publication.state }
            .commit_formal_terminal_future_wakes(&mut fixture.waits, &mut prepared);
        assert!(unsafe { &mut *publication.state }
            .commit_formal_terminal_successor(prepared)
            .is_none());
        assert!(publication.current_execution().is_none());
    }

    #[test]
    fn formal_terminal_precommit_rejects_slot_drift_before_any_mutation() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let process = object(HandleType::Process, 0, 1);
        let thread = object(HandleType::Thread, 0, 1);
        let target_process = object(HandleType::Process, 1, 1);
        let target_thread = object(HandleType::Thread, 1, 1);
        publish_ready_thread(&mut publication, process, thread, 0x3601);
        publish_ready_thread(&mut publication, target_process, target_thread, 0x3602);
        make_running(&mut publication, process, thread, 0x3601);
        let current = publication.current_formal_execution().unwrap();
        let future = preflight_empty_formal_future(&publication, &fixture.waits);
        let prepared = unsafe { &*publication.state }
            .preflight_formal_terminal_publication(
                &current,
                &[ThreadKey::new(thread.slot, thread.generation).unwrap()],
                future,
                |_| Ok(true),
            )
            .unwrap();
        unsafe {
            (*publication.thread_ptr(target_thread.slot as usize)).state = ThreadState::Frozen;
        }
        assert!(matches!(
            unsafe { &*publication.state }
                .preflight_formal_terminal_publication_commit(&prepared, |_| Ok(true)),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(
            publication.current_formal_execution().unwrap().thread(),
            thread
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(thread.slot as usize)).state },
            ThreadState::Running
        );
    }

    #[test]
    fn formal_yield_selects_other_ready_or_self_and_rejects_drift_before_commit() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let current_process = object(HandleType::Process, 0, 1);
        let current_thread = object(HandleType::Thread, 5, 1);
        let target_process = object(HandleType::Process, 1, 1);
        let target_thread = object(HandleType::Thread, 2, 1);
        publish_ready_thread(&mut publication, current_process, current_thread, 0x3001);
        publish_ready_thread(&mut publication, target_process, target_thread, 0x3002);
        make_running(&mut publication, current_process, current_thread, 0x3001);
        let prepared = unsafe { &*publication.state }
            .preflight_formal_yield(|_| Ok(true))
            .unwrap();
        assert_eq!(prepared.source_satp, 0x3001);
        assert_eq!(prepared.target.address_space_satp, 0x3002);
        let target_frame_before = unsafe { (*publication.thread_ptr(2)).frame };
        unsafe { &mut *publication.state }.commit_formal_yield_source_ready(&prepared);
        assert_eq!(
            unsafe { (*publication.thread_ptr(5)).state },
            ThreadState::Ready
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(2)).state },
            ThreadState::Ready
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(2)).frame.regs },
            target_frame_before.regs
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(2)).frame.sepc },
            target_frame_before.sepc
        );
        let next = unsafe { &mut *publication.state }.commit_formal_yield_target_running(prepared);
        assert_eq!(next.thread(), target_thread);
        assert_eq!(
            unsafe { (*publication.thread_ptr(5)).state },
            ThreadState::Ready
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(2)).state },
            ThreadState::Running
        );

        let mut self_fixture = PublicationFixture::new();
        let mut self_publication = self_fixture.token();
        let process = object(HandleType::Process, 0, 1);
        let thread = object(HandleType::Thread, 0, 1);
        publish_ready_thread(&mut self_publication, process, thread, 0x3011);
        make_running(&mut self_publication, process, thread, 0x3011);
        let prepared = unsafe { &*self_publication.state }
            .preflight_formal_yield(|_| Ok(true))
            .unwrap();
        assert_eq!(prepared.target.thread, thread);
        unsafe { &mut *self_publication.state }.commit_formal_yield_source_ready(&prepared);
        assert_eq!(
            unsafe { (*self_publication.thread_ptr(0)).state },
            ThreadState::Ready
        );
        unsafe { &mut *self_publication.state }.commit_formal_yield_target_running(prepared);
        assert_eq!(
            self_publication.current_execution().unwrap().thread(),
            thread
        );

        let mut drift_fixture = PublicationFixture::new();
        let mut drift = drift_fixture.token();
        let source_process = object(HandleType::Process, 0, 1);
        let source_thread = object(HandleType::Thread, 0, 1);
        let other_process = object(HandleType::Process, 1, 1);
        let other_thread = object(HandleType::Thread, 1, 1);
        publish_ready_thread(&mut drift, source_process, source_thread, 0x3021);
        publish_ready_thread(&mut drift, other_process, other_thread, 0x3022);
        make_running(&mut drift, source_process, source_thread, 0x3021);
        unsafe {
            (*drift.state).processes[1].address_space_satp = 0;
        }
        let before = drift.current_formal_execution().unwrap();
        assert!(matches!(
            unsafe { &*drift.state }.preflight_formal_yield(|_| Ok(true)),
            Err(KernelStatus::StalePermit)
        ));
        let after = drift.current_formal_execution().unwrap();
        assert_eq!(after.process(), before.process());
        assert_eq!(after.thread(), before.thread());
        assert_eq!(after.address_space_satp(), before.address_space_satp());
        assert_eq!(after.frame(), before.frame());
        assert_eq!(after.kernel_stack_top(), before.kernel_stack_top());

        unsafe {
            (*drift.state).processes[1].address_space_satp = 0x3022;
            (*drift.state).processes[1].state = ProcessState::Reserved;
        }
        assert!(matches!(
            unsafe { &*drift.state }.preflight_formal_yield(|_| Ok(true)),
            Err(KernelStatus::StalePermit)
        ));
        unsafe {
            (*drift.state).processes[1].state = ProcessState::Live;
            (*drift.state).threads[1].state = ThreadState::Frozen;
        }
        assert!(matches!(
            unsafe { &*drift.state }.preflight_formal_ready_target(other_process, other_thread),
            Err(KernelStatus::StalePermit)
        ));
        unsafe {
            (*drift.state).threads[1].state = ThreadState::Ready;
            (*drift.state).current_context += 8;
        }
        assert!(matches!(
            unsafe { &*drift.state }.preflight_formal_yield(|_| Ok(true)),
            Err(KernelStatus::WrongState)
        ));
    }

    #[test]
    fn formal_active_wait_binds_lifecycle_target_to_independent_ready_scan() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let source_process = object(HandleType::Process, 0, 1);
        let source_thread = object(HandleType::Thread, 0, 1);
        let target_process = object(HandleType::Process, 1, 1);
        let target_thread = object(HandleType::Thread, 1, 1);
        publish_ready_thread(&mut publication, source_process, source_thread, 0x4011);
        publish_ready_thread(&mut publication, target_process, target_thread, 0x4012);
        make_running(&mut publication, source_process, source_thread, 0x4011);
        let target = unsafe { &*publication.state }
            .preflight_formal_next_ready_target(|_| Ok(true))
            .unwrap();
        assert_eq!(target.thread(), target_thread);
        let current_projection = publication.current_execution().unwrap();
        let (current_frame, current_stack) = unsafe {
            (
                (*publication.state).current_context,
                (*publication.state).current_kernel_stack_top,
            )
        };
        let current = FormalFirstVuExecution::new(
            current_projection.process(),
            current_projection.thread(),
            current_projection.address_space_satp(),
            current_frame,
            current_stack,
        );
        let target_start = start_fact(target_process, target_thread);
        let prepared = unsafe { &*publication.state }
            .preflight_formal_active_wait_switch(
                &current,
                &target,
                target_start,
                target.address_space_satp(),
            )
            .unwrap();
        let key = ThreadKey::new(source_thread.slot, source_thread.generation).unwrap();
        let source = fixture.waits.create_source().unwrap();
        let wait = match fixture
            .waits
            .prepare_wait(
                key,
                &[crate::wait::WaitSpec {
                    source,
                    interests: 1,
                    observed_sequence: 0,
                    user_key: 7,
                }],
                security::Deadline::new(100, 1),
                security::Deadline::new(1, 1),
            )
            .unwrap()
        {
            crate::wait::WaitStart::Prepared(wait) => wait,
            crate::wait::WaitStart::Immediate(_) => panic!("unexpected immediate wait"),
        };
        fixture
            .waits
            .commit_wait(wait, security::Deadline::new(2, 1))
            .unwrap();
        unsafe { &mut *publication.state }.commit_formal_waiting(&prepared, wait);
        let next = unsafe { &mut *publication.state }.commit_formal_wait_switch(prepared);
        assert_eq!(next.thread(), target_thread);
        assert_eq!(
            unsafe { (*publication.thread_ptr(0)).state },
            ThreadState::Waiting
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(1)).state },
            ThreadState::Running
        );

        let mut drift_fixture = PublicationFixture::new();
        let mut drift = drift_fixture.token();
        publish_ready_thread(&mut drift, source_process, source_thread, 0x4021);
        publish_ready_thread(&mut drift, target_process, target_thread, 0x4022);
        make_running(&mut drift, source_process, source_thread, 0x4021);
        let target = unsafe { &*drift.state }
            .preflight_formal_next_ready_target(|_| Ok(true))
            .unwrap();
        unsafe { (*drift.state).processes[1].address_space_satp = 0 }; // race after B1 scan
        let before_projection = drift.current_execution().unwrap();
        let (before_frame, before_stack) = unsafe {
            (
                (*drift.state).current_context,
                (*drift.state).current_kernel_stack_top,
            )
        };
        let before = FormalFirstVuExecution::new(
            before_projection.process(),
            before_projection.thread(),
            before_projection.address_space_satp(),
            before_frame,
            before_stack,
        );
        assert!(matches!(
            unsafe { &*drift.state }.preflight_formal_active_wait_switch(
                &before,
                &target,
                start_fact(target_process, target_thread),
                0x4022,
            ),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(drift.current_execution().unwrap(), before_projection);
        assert_eq!(
            unsafe { (*drift.state).threads[0].state },
            ThreadState::Running
        );
        assert_eq!(
            unsafe { (*drift.state).threads[1].state },
            ThreadState::Ready
        );
    }

    #[test]
    fn formal_external_future_wake_selects_idle_target_before_waitcore_mutation() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let high_process = object(HandleType::Process, 0, 1);
        let high_thread = object(HandleType::Thread, 5, 1);
        let low_process = object(HandleType::Process, 1, 1);
        let low_thread = object(HandleType::Thread, 1, 1);
        publish_ready_thread(&mut publication, high_process, high_thread, 0x4a01);
        publish_ready_thread(&mut publication, low_process, low_thread, 0x4a02);
        let source = fixture.waits.create_source().unwrap();
        let mut waits = [None, None];
        for (index, thread) in [high_thread, low_thread].into_iter().enumerate() {
            let owner = ThreadKey::new(thread.slot, thread.generation).unwrap();
            let wait = match fixture
                .waits
                .prepare_wait(
                    owner,
                    &[crate::wait::WaitSpec {
                        source,
                        interests: 1,
                        observed_sequence: 0,
                        user_key: 9 + index as u64,
                    }],
                    security::Deadline::new(100, 1),
                    security::Deadline::new(1, 1),
                )
                .unwrap()
            {
                crate::wait::WaitStart::Prepared(wait) => wait,
                crate::wait::WaitStart::Immediate(_) => panic!("unexpected immediate wait"),
            };
            assert_eq!(
                fixture
                    .waits
                    .commit_wait(wait, security::Deadline::new(2, 1)),
                Ok(crate::wait::WaitCommit::Waiting)
            );
            waits[index] = Some(wait);
        }
        let high_wait = waits[0].unwrap();
        let low_wait = waits[1].unwrap();
        unsafe {
            (*publication.thread_ptr(high_thread.slot as usize)).state = ThreadState::Waiting;
            (*publication.thread_ptr(high_thread.slot as usize)).wait = Some(high_wait);
            (*publication.thread_ptr(low_thread.slot as usize)).state = ThreadState::Waiting;
            (*publication.thread_ptr(low_thread.slot as usize)).wait = Some(low_wait);
        }

        let readiness = fixture
            .waits
            .preflight_publish_readiness_batch::<1>(&[(source, 1, false)])
            .unwrap();
        let future = unsafe { &*publication.state }
            .preflight_formal_future_wake_batch(&readiness)
            .unwrap();
        let target = unsafe { &*publication.state }
            .preflight_formal_next_ready_target_after_future_wake(&future, |_| Ok(true))
            .unwrap();
        assert_eq!(target.thread(), low_thread);
        let resume = unsafe { &*publication.state }
            .preflight_formal_resumable_resume_target_after_future_wake(target, &future)
            .unwrap();
        assert_eq!(fixture.waits.source_snapshot(source), Ok((0, 0)));
        assert_eq!(
            unsafe { (*publication.thread_ptr(high_thread.slot as usize)).state },
            ThreadState::Waiting
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(low_thread.slot as usize)).state },
            ThreadState::Waiting
        );
        assert!(publication.current_execution().is_none());

        let wakes = fixture.waits.commit_publish_readiness_batch(readiness);
        assert_eq!(wakes.as_slice(), &[high_wait, low_wait]);
        unsafe { &mut *publication.state }
            .commit_formal_future_wake_batch(&mut fixture.waits, future);
        let running =
            unsafe { &mut *publication.state }.commit_formal_resumable_target_running(resume);
        assert_eq!(running.thread(), low_thread);
        assert_eq!(
            unsafe { (*publication.thread_ptr(low_thread.slot as usize)).state },
            ThreadState::Running
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(high_thread.slot as usize)).state },
            ThreadState::Ready
        );
    }

    #[test]
    fn formal_external_empty_wake_preserves_active_frame_and_current_running() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let process = object(HandleType::Process, 0, 1);
        let thread = object(HandleType::Thread, 3, 1);
        publish_ready_thread(&mut publication, process, thread, 0x4b01);
        make_running(&mut publication, process, thread, 0x4b01);
        let before_current = publication.current_execution().unwrap();
        let frame = NativeTrapFrame {
            regs: core::array::from_fn(|index| 0x9000 + index),
            sepc: 0x7000,
            scause: (1usize << (usize::BITS - 1)) | 9,
            stval: 0,
        };
        let before_frame = frame;
        let readiness = fixture
            .waits
            .preflight_publish_readiness_batch::<1>(&[])
            .unwrap();
        let future = unsafe { &*publication.state }
            .preflight_formal_future_wake_batch(&readiness)
            .unwrap();
        let wakes = fixture.waits.commit_publish_readiness_batch(readiness);
        assert!(wakes.as_slice().is_empty());
        unsafe { &mut *publication.state }
            .commit_formal_future_wake_batch(&mut fixture.waits, future);

        assert_eq!(frame.regs, before_frame.regs);
        assert_eq!(frame.sepc, 0x7000);
        assert_eq!(frame.scause, before_frame.scause);
        assert_eq!(frame.stval, before_frame.stval);
        assert_eq!(&frame.regs[10..14], &before_frame.regs[10..14]);
        assert_eq!(publication.current_execution(), Some(before_current));
        assert_eq!(
            unsafe { (*publication.thread_ptr(thread.slot as usize)).state },
            ThreadState::Running
        );
    }

    #[test]
    fn formal_device_pending_masks_are_exact_and_idle_requires_timer_progress() {
        assert_eq!(formal_active_sie_mask_from_blocked(false), FORMAL_VS_SEIE);
        assert_eq!(formal_active_sie_mask_from_blocked(true), 0);
        assert_eq!(
            formal_resumable_idle_sie_mask_from_blocked(false),
            FORMAL_VS_STIE | FORMAL_VS_SEIE | FORMAL_VS_SSIE
        );
        assert_eq!(
            formal_resumable_idle_sie_mask_from_blocked(true),
            FORMAL_VS_STIE | FORMAL_VS_SSIE
        );
        assert_eq!(preflight_formal_idle_external_reentry(true, true), Ok(()));
        assert_eq!(
            preflight_formal_idle_external_reentry(false, true),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            preflight_formal_idle_external_reentry(true, false),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(
            preflight_formal_idle_external_reentry(false, false),
            Err(KernelStatus::WrongState)
        );
    }

    #[test]
    fn formal_wake_batch_is_whole_batch_atomic_and_exact() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let p1 = object(HandleType::Process, 0, 1);
        let t1 = object(HandleType::Thread, 0, 1);
        let p2 = object(HandleType::Process, 1, 1);
        let t2 = object(HandleType::Thread, 1, 1);
        publish_ready_thread(&mut publication, p1, t1, 0x4001);
        publish_ready_thread(&mut publication, p2, t2, 0x4002);
        let key1 = ThreadKey::new(t1.slot, t1.generation).unwrap();
        let key2 = ThreadKey::new(t2.slot, t2.generation).unwrap();
        let source1 = fixture.waits.create_source().unwrap();
        let source2 = fixture.waits.create_source().unwrap();
        let wait1 = match fixture.waits.prepare_wait(
            key1,
            &[crate::wait::WaitSpec {
                source: source1,
                interests: 1,
                observed_sequence: 0,
                user_key: 0x11,
            }],
            security::Deadline::new(100, 1),
            security::Deadline::new(1, 1),
        ) {
            Ok(crate::wait::WaitStart::Prepared(wait)) => wait,
            other => panic!("unexpected wait result: {other:?}"),
        };
        let wait2 = match fixture.waits.prepare_wait(
            key2,
            &[crate::wait::WaitSpec {
                source: source2,
                interests: 1,
                observed_sequence: 0,
                user_key: 0x22,
            }],
            security::Deadline::new(100, 1),
            security::Deadline::new(1, 1),
        ) {
            Ok(crate::wait::WaitStart::Prepared(wait)) => wait,
            other => panic!("unexpected wait result: {other:?}"),
        };
        assert_eq!(
            fixture
                .waits
                .commit_wait(wait1, security::Deadline::new(2, 1)),
            Ok(crate::wait::WaitCommit::Waiting)
        );
        assert_eq!(
            fixture
                .waits
                .commit_wait(wait2, security::Deadline::new(2, 1)),
            Ok(crate::wait::WaitCommit::Waiting)
        );
        unsafe {
            (*publication.thread_ptr(0)).state = ThreadState::Waiting;
            (*publication.thread_ptr(0)).wait = Some(wait1);
            (*publication.thread_ptr(1)).state = ThreadState::Waiting;
            (*publication.thread_ptr(1)).wait = Some(wait2);
        }
        let mut wakes = fixture.waits.publish_readiness(source1, 7).unwrap();
        wakes.extend(fixture.waits.publish_readiness(source2, 9).unwrap());
        let prepared = unsafe { &*publication.state }
            .preflight_formal_wake_batch(&fixture.waits, &wakes)
            .unwrap();
        unsafe { &mut *publication.state }.commit_formal_wake_batch(&mut fixture.waits, prepared);
        assert_eq!(
            unsafe { (*publication.thread_ptr(0)).state },
            ThreadState::Ready
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(1)).state },
            ThreadState::Ready
        );
        assert_eq!(unsafe { (*publication.thread_ptr(0)).frame.regs[10] }, 0);
        assert_eq!(unsafe { (*publication.thread_ptr(0)).frame.regs[11] }, 0x11);
        assert_eq!(unsafe { (*publication.thread_ptr(0)).frame.regs[12] }, 1);
        assert_eq!(
            unsafe { (*publication.thread_ptr(0)).frame.regs[13] },
            shared::kernel_abi::pack_wait_observation(0, 7) as usize
        );
        assert_eq!(unsafe { (*publication.thread_ptr(1)).frame.regs[11] }, 0x22);
        assert_eq!(unsafe { (*publication.thread_ptr(1)).frame.regs[12] }, 1);
        assert_eq!(
            unsafe { (*publication.thread_ptr(1)).frame.regs[13] },
            shared::kernel_abi::pack_wait_observation(0, 9) as usize
        );
        assert!(matches!(
            fixture.waits.preflight_take_result(wait1),
            Err(KernelStatus::StaleHandle)
        ));

        let mut duplicate = WakeBatch::new();
        duplicate.push_for_test(wait1);
        duplicate.push_for_test(wait1);
        assert!(matches!(
            unsafe { &*publication.state }.preflight_formal_wake_batch(&fixture.waits, &duplicate),
            Err(KernelStatus::InvalidDescriptor)
        ));
    }

    #[test]
    fn active_wait_progress_expires_sleep_without_descheduling_the_running_root() {
        for (now, expected) in [
            (security::Deadline::new(20, 1), KernelStatus::DeadlineExceeded),
            (security::Deadline::new(1, 2), KernelStatus::ClockEpochMismatch),
        ] {
            let mut fixture = PublicationFixture::new();
            let mut publication = fixture.token();
            for slot in 0..3 {
                publish_ready_thread(&mut publication, object(HandleType::Process, slot, 1),
                    object(HandleType::Thread, slot, 1), 0x4100 + slot as usize * 0x100);
            }
            make_running(&mut publication, object(HandleType::Process, 0, 1),
                object(HandleType::Thread, 0, 1), 0x4100);
            let mut sleeps = [None; 2];
            for slot in 1..3 {
                let thread = ThreadKey::new(slot, 1).unwrap();
                let wait = match fixture.waits.prepare_wait(thread, &[],
                    security::Deadline::new(if slot == 1 { 20 } else { 30 }, 1),
                    security::Deadline::new(1, 1)).unwrap() {
                    crate::wait::WaitStart::Prepared(wait) => wait,
                    _ => panic!("sleep must initially wait"),
                };
                assert_eq!(fixture.waits.commit_wait(wait, security::Deadline::new(1, 1)),
                    Ok(crate::wait::WaitCommit::Waiting));
                sleeps[slot as usize - 1] = Some(wait);
                unsafe {
                    (*publication.thread_ptr(slot as usize)).state = ThreadState::Waiting;
                    (*publication.thread_ptr(slot as usize)).wait = Some(wait);
                }
            }
            let state = unsafe { &mut *publication.state };
            let current = (state.current_thread, state.current_context,
                state.current_address_space_satp, state.current_kernel_stack_top);
            state.progress_active_waits(&mut fixture.waits, security::Deadline::new(19, 1)).unwrap();
            assert_eq!(state.threads[1].state, ThreadState::Waiting);
            assert_eq!(state.threads[2].state, ThreadState::Waiting);
            state.progress_active_waits(&mut fixture.waits, now).unwrap();
            assert_eq!(state.threads[1].state, ThreadState::Ready);
            assert_eq!(state.threads[1].wait, None);
            assert_eq!(state.threads[1].frame.regs[10], expected as usize);
            assert!(matches!(fixture.waits.preflight_take_result(sleeps[0].unwrap()),
                Err(KernelStatus::StaleHandle)));
            assert_eq!(state.threads[2].state, if now.clock_epoch == 1 {
                ThreadState::Waiting
            } else { ThreadState::Ready });
            assert_eq!((state.current_thread, state.current_context,
                state.current_address_space_satp, state.current_kernel_stack_top), current);
            assert_eq!(state.threads[0].state, ThreadState::Running);
            state.progress_active_waits(&mut fixture.waits, now).unwrap();
            assert_eq!(state.threads[1].frame.regs[10], expected as usize);
            let yielding = state.preflight_formal_yield(|_| Ok(true)).unwrap();
            assert_eq!(yielding.target().thread(), object(HandleType::Thread, 1, 1));
        }
    }

    #[test]
    fn formal_resumable_idle_selects_lowest_woken_target_not_idle_origin() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let origin_process = object(HandleType::Process, 0, 1);
        let origin_thread = object(HandleType::Thread, 0, 1);
        let early_process = object(HandleType::Process, 1, 1);
        let early_thread = object(HandleType::Thread, 1, 1);
        let late_process = object(HandleType::Process, 2, 1);
        let late_thread = object(HandleType::Thread, 2, 1);
        publish_ready_thread(&mut publication, origin_process, origin_thread, 0x4100);
        publish_ready_thread(&mut publication, early_process, early_thread, 0x4200);
        publish_ready_thread(&mut publication, late_process, late_thread, 0x4300);
        make_running(&mut publication, origin_process, origin_thread, 0x4100);

        let early_key = ThreadKey::new(early_thread.slot, early_thread.generation).unwrap();
        let late_key = ThreadKey::new(late_thread.slot, late_thread.generation).unwrap();
        let early_source = fixture.waits.create_source().unwrap();
        let late_source = fixture.waits.create_source().unwrap();
        let early_wait = match fixture.waits.prepare_wait(
            early_key,
            &[crate::wait::WaitSpec {
                source: early_source,
                interests: 1,
                observed_sequence: 0,
                user_key: 1,
            }],
            security::Deadline::new(2, 1),
            security::Deadline::new(1, 1),
        ) {
            Ok(crate::wait::WaitStart::Prepared(wait)) => wait,
            other => panic!("unexpected early wait result: {other:?}"),
        };
        let late_wait = match fixture.waits.prepare_wait(
            late_key,
            &[crate::wait::WaitSpec {
                source: late_source,
                interests: 1,
                observed_sequence: 0,
                user_key: 2,
            }],
            security::Deadline::new(3, 1),
            security::Deadline::new(1, 1),
        ) {
            Ok(crate::wait::WaitStart::Prepared(wait)) => wait,
            other => panic!("unexpected late wait result: {other:?}"),
        };
        assert_eq!(
            fixture
                .waits
                .commit_wait(early_wait, security::Deadline::new(0, 1)),
            Ok(crate::wait::WaitCommit::Waiting)
        );
        assert_eq!(
            fixture
                .waits
                .commit_wait(late_wait, security::Deadline::new(0, 1)),
            Ok(crate::wait::WaitCommit::Waiting)
        );
        unsafe {
            (*publication.thread_ptr(1)).state = ThreadState::Waiting;
            (*publication.thread_ptr(1)).wait = Some(early_wait);
            (*publication.thread_ptr(2)).state = ThreadState::Waiting;
            (*publication.thread_ptr(2)).wait = Some(late_wait);
        }

        let current = publication.current_execution().unwrap();
        let current_execution = unsafe {
            FormalFirstVuExecution::new(
                current.process(),
                current.thread(),
                current.address_space_satp(),
                (*publication.state).current_context,
                (*publication.state).current_kernel_stack_top,
            )
        };
        let origin = unsafe { &*publication.state }
            .preflight_formal_resumable_deschedule(&current_execution)
            .unwrap();
        let origin_wait = WaitId {
            thread: ThreadKey::new(origin_thread.slot, origin_thread.generation).unwrap(),
            generation: 99,
        };
        unsafe { &mut *publication.state }
            .commit_formal_resumable_wait_publish(&origin, origin_wait);
        unsafe { &mut *publication.state }.commit_formal_resumable_wait_clear(origin, origin_wait);

        let wakes = fixture.waits.expire_due(security::Deadline::new(2, 1));
        assert_eq!(wakes.as_slice(), &[early_wait]);
        let prepared = unsafe { &*publication.state }
            .preflight_formal_wake_batch(&fixture.waits, &wakes)
            .unwrap();
        let target = unsafe { &*publication.state }
            .preflight_formal_next_ready_target_after_wake(&prepared, |_| Ok(true))
            .unwrap();
        assert_eq!(target.thread(), early_thread);
        let resume = unsafe { &*publication.state }
            .preflight_formal_resumable_resume_target(target, &prepared)
            .unwrap();
        unsafe { &mut *publication.state }.commit_formal_wake_batch(&mut fixture.waits, prepared);
        let resumed =
            unsafe { &mut *publication.state }.commit_formal_resumable_target_running(resume);
        assert_eq!(resumed.thread(), early_thread);
        assert_eq!(
            unsafe { (*publication.thread_ptr(0)).state },
            ThreadState::Waiting
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(2)).state },
            ThreadState::Waiting
        );
    }

    #[test]
    fn formal_resumable_idle_publishes_same_deadline_batch_before_canonical_resume() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let origin_process = object(HandleType::Process, 0, 1);
        let origin_thread = object(HandleType::Thread, 0, 1);
        let first_process = object(HandleType::Process, 1, 1);
        let first_thread = object(HandleType::Thread, 1, 1);
        let second_process = object(HandleType::Process, 2, 1);
        let second_thread = object(HandleType::Thread, 2, 1);
        publish_ready_thread(&mut publication, origin_process, origin_thread, 0x5100);
        publish_ready_thread(&mut publication, first_process, first_thread, 0x5200);
        publish_ready_thread(&mut publication, second_process, second_thread, 0x5300);
        make_running(&mut publication, origin_process, origin_thread, 0x5100);

        let origin_key = ThreadKey::new(origin_thread.slot, origin_thread.generation).unwrap();
        let first_key = ThreadKey::new(first_thread.slot, first_thread.generation).unwrap();
        let second_key = ThreadKey::new(second_thread.slot, second_thread.generation).unwrap();
        let origin_source = fixture.waits.create_source().unwrap();
        let first_source = fixture.waits.create_source().unwrap();
        let second_source = fixture.waits.create_source().unwrap();
        let make_wait = |waits: &mut ProductionWaitCore, owner, source, ticks| {
            let prepared = match waits.prepare_wait(
                owner,
                &[crate::wait::WaitSpec {
                    source,
                    interests: 1,
                    observed_sequence: 0,
                    user_key: owner.slot as u64,
                }],
                security::Deadline::new(ticks, 1),
                security::Deadline::new(1, 1),
            ) {
                Ok(crate::wait::WaitStart::Prepared(wait)) => wait,
                other => panic!("unexpected wait result: {other:?}"),
            };
            assert_eq!(
                waits.commit_wait(prepared, security::Deadline::new(0, 1)),
                Ok(crate::wait::WaitCommit::Waiting)
            );
            prepared
        };
        let origin_wait = make_wait(&mut fixture.waits, origin_key, origin_source, 4);
        let first_wait = make_wait(&mut fixture.waits, first_key, first_source, 2);
        let second_wait = make_wait(&mut fixture.waits, second_key, second_source, 2);
        unsafe {
            (*publication.thread_ptr(1)).state = ThreadState::Waiting;
            (*publication.thread_ptr(1)).wait = Some(first_wait);
            (*publication.thread_ptr(2)).state = ThreadState::Waiting;
            (*publication.thread_ptr(2)).wait = Some(second_wait);
        }
        let current = publication.current_formal_execution().unwrap();
        let deschedule = unsafe { &*publication.state }
            .preflight_formal_resumable_deschedule(&current)
            .unwrap();
        unsafe { &mut *publication.state }
            .commit_formal_resumable_wait_publish(&deschedule, origin_wait);
        unsafe { &mut *publication.state }
            .commit_formal_resumable_wait_clear(deschedule, origin_wait);

        let wakes = fixture.waits.expire_due(security::Deadline::new(2, 1));
        assert_eq!(wakes.as_slice(), &[first_wait, second_wait]);
        let prepared = unsafe { &*publication.state }
            .preflight_formal_wake_batch(&fixture.waits, &wakes)
            .unwrap();
        let target = unsafe { &*publication.state }
            .preflight_formal_next_ready_target_after_wake(&prepared, |_| Ok(true))
            .unwrap();
        assert_eq!(target.thread(), first_thread);
        let resume = unsafe { &*publication.state }
            .preflight_formal_resumable_resume_target(target, &prepared)
            .unwrap();
        unsafe { &mut *publication.state }.commit_formal_wake_batch(&mut fixture.waits, prepared);
        let resumed =
            unsafe { &mut *publication.state }.commit_formal_resumable_target_running(resume);
        assert_eq!(resumed.thread(), first_thread);
        assert_eq!(
            unsafe { (*publication.thread_ptr(0)).state },
            ThreadState::Waiting
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(1)).state },
            ThreadState::Running
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(2)).state },
            ThreadState::Ready
        );
    }

    #[test]
    fn formal_future_ready_preview_commits_waiter_without_changing_current() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let current_process = object(HandleType::Process, 0, 1);
        let current_thread = object(HandleType::Thread, 0, 1);
        let waiter_process = object(HandleType::Process, 1, 1);
        let waiter_thread = object(HandleType::Thread, 1, 1);
        publish_ready_thread(&mut publication, current_process, current_thread, 0x4201);
        publish_ready_thread(&mut publication, waiter_process, waiter_thread, 0x4202);
        make_running(&mut publication, current_process, current_thread, 0x4201);
        let current_before = publication.current_execution().unwrap();
        let key = ThreadKey::new(waiter_thread.slot, waiter_thread.generation).unwrap();
        let source = fixture.waits.create_source().unwrap();
        let wait = match fixture
            .waits
            .prepare_wait(
                key,
                &[crate::wait::WaitSpec {
                    source,
                    interests: 1,
                    observed_sequence: 0,
                    user_key: 0x42,
                }],
                security::Deadline::new(100, 1),
                security::Deadline::new(1, 1),
            )
            .unwrap()
        {
            crate::wait::WaitStart::Prepared(wait) => wait,
            crate::wait::WaitStart::Immediate(_) => panic!("unexpected immediate wait"),
        };
        assert_eq!(
            fixture
                .waits
                .commit_wait(wait, security::Deadline::new(2, 1))
                .unwrap(),
            crate::wait::WaitCommit::Waiting
        );
        unsafe {
            (*publication.thread_ptr(waiter_thread.slot as usize)).state = ThreadState::Waiting;
            (*publication.thread_ptr(waiter_thread.slot as usize)).wait = Some(wait);
        }
        let preview = fixture
            .waits
            .preflight_publish_readiness_batch::<2>(&[(source, 7, false)])
            .unwrap();
        let future = unsafe { &*publication.state }
            .preflight_formal_future_wake_batch(&preview)
            .unwrap();
        let predicted = *future.wakes();
        let wakes = fixture.waits.commit_publish_readiness_batch(preview);
        assert_eq!(wakes, predicted);
        unsafe { &mut *publication.state }
            .commit_formal_future_wake_batch(&mut fixture.waits, future);
        assert_eq!(publication.current_execution().unwrap(), current_before);
        let waiter = unsafe { &*publication.thread_ptr(waiter_thread.slot as usize) };
        assert_eq!(waiter.state, ThreadState::Ready);
        assert_eq!(waiter.wait, None);
        assert_eq!(waiter.frame.regs[10], KernelStatus::Success as usize);
        assert_eq!(waiter.frame.regs[11], 0x42);
        assert_eq!(waiter.frame.regs[12], 1);
        assert_eq!(
            waiter.frame.regs[13],
            shared::kernel_abi::pack_wait_observation(0, 7) as usize
        );
    }

    #[test]
    fn formal_future_ready_preview_rejects_registering_without_publication_mutation() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let current_process = object(HandleType::Process, 0, 1);
        let current_thread = object(HandleType::Thread, 0, 1);
        let waiter_process = object(HandleType::Process, 1, 1);
        let waiter_thread = object(HandleType::Thread, 1, 1);
        publish_ready_thread(&mut publication, current_process, current_thread, 0x4301);
        publish_ready_thread(&mut publication, waiter_process, waiter_thread, 0x4302);
        make_running(&mut publication, current_process, current_thread, 0x4301);
        let current_before = publication.current_execution().unwrap();
        let waiter_before = unsafe { (*publication.thread_ptr(waiter_thread.slot as usize)).state };
        let waiter_frame_before = unsafe {
            (*publication.thread_ptr(waiter_thread.slot as usize))
                .frame
                .regs
        };
        let key = ThreadKey::new(waiter_thread.slot, waiter_thread.generation).unwrap();
        let source = fixture.waits.create_source().unwrap();
        let wait = match fixture
            .waits
            .prepare_wait(
                key,
                &[crate::wait::WaitSpec {
                    source,
                    interests: 1,
                    observed_sequence: 0,
                    user_key: 0x43,
                }],
                security::Deadline::new(100, 1),
                security::Deadline::new(1, 1),
            )
            .unwrap()
        {
            crate::wait::WaitStart::Prepared(wait) => wait,
            crate::wait::WaitStart::Immediate(_) => panic!("unexpected immediate wait"),
        };
        assert_eq!(fixture.waits.registration_count(), 1);
        assert!(matches!(
            fixture
                .waits
                .preflight_publish_readiness_batch::<2>(&[(source, 7, false)]),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(fixture.waits.registration_count(), 1);
        assert_eq!(publication.current_execution().unwrap(), current_before);
        let waiter = unsafe { &*publication.thread_ptr(waiter_thread.slot as usize) };
        assert_eq!(waiter.state, waiter_before);
        assert_eq!(waiter.wait, None);
        assert_eq!(waiter.frame.regs, waiter_frame_before);
        assert!(matches!(
            fixture
                .waits
                .commit_wait(wait, security::Deadline::new(2, 1)),
            Ok(crate::wait::WaitCommit::Waiting)
        ));
    }

    #[test]
    fn formal_active_yield_route_uses_only_the_formal_scheduler_composite() {
        let source = include_str!("formal_runtime.rs");
        let yield_arm = source
            .find("unsafe fn formal_handle_yield(")
            .expect("formal dispatcher has an active Yield arm");
        let route_end = source
            .find("\n#[cfg(target_arch = \"riscv64\")]\nfn read_scause")
            .unwrap();
        let route = &source[yield_arm..route_end];
        assert!(route.contains("preflight_formal_active_yield"));
        assert!(route.contains("commit_formal_active_yield"));
        assert!(source.contains("ordinary_current"));
        assert!(source.contains("FormalCurrentRoute::Ordinary"));
        assert!(source.contains("FormalCurrentRoute::MmActive"));
        let legacy_next = ["proc::next_", "ready_thread"].concat();
        let legacy_switch = ["proc::switch_", "to_thread"].concat();
        assert!(!route.contains(&legacy_next));
        assert!(!route.contains(&legacy_switch));
        assert!(!route.contains("crate::trap"));
    }

    #[test]
    fn formal_wait_classifier_only_selects_route_leaves() {
        let source = include_str!("formal_runtime.rs");
        let classifier_start = source
            .find("unsafe fn formal_handle_wait(")
            .expect("formal Wait classifier must exist");
        let classifier_end = source[classifier_start..]
            .find("unsafe fn formal_handle_active_sleep_wait(")
            .map(|offset| classifier_start + offset)
            .expect("active-sleep leaf must follow the classifier");
        let classifier = &source[classifier_start..classifier_end];

        let active_sleep = classifier
            .find("let active_sleep = matches!(")
            .expect("canonical zero-spec sleep classifier must exist");
        let terminal_reject = &classifier[..active_sleep];
        for route in [
            "FormalCurrentRoute::OrdinaryTerminalOnly",
            "FormalCurrentRoute::PmTerminalOnly",
            "FormalCurrentRoute::MmTerminalOnly",
        ] {
            assert!(terminal_reject.contains(route));
        }
        assert!(terminal_reject.contains("formal_runtime_stop();"));
        let route_match = classifier
            .find("match current_route")
            .expect("normal route classifier must follow active sleep");
        assert!(active_sleep < route_match);
        assert!(classifier.contains("formal_runtime_stop();"));
        assert!(classifier.contains("formal_handle_active_sleep_wait("));
        assert!(classifier.contains("formal_handle_pm_mm_permit_wait("));
        assert!(classifier.contains("formal_handle_ordinary_invocation_wait("));
        assert!(classifier.contains("formal_handle_ordinary_device_wait("));
        assert!(classifier.contains("formal_handle_mm_pre_ready_wait("));
        assert!(classifier.contains("formal_handle_active_endpoint_wait("));
        assert!(classifier.contains("formal_handle_pm_active_child_wait("));
        assert!(classifier.contains("formal_handle_pm_bootstrap_audit_wait("));
        assert!(classifier.contains("HandleType::Invocation"));
        assert!(classifier.contains("HandleType::Device"));
        assert!(classifier.contains("formal_current_pm_is_post_mm"));
        assert!(classifier.contains("C3_MM_ROOT_INDEX"));
        assert!(!classifier.contains("DecodedKernelRequest"));
        assert!(!classifier.contains("preflight_formal_"));
        assert!(!classifier.contains("commit_formal_"));
        assert!(!classifier.contains("dispatch_formal_mm_permit_wait"));
    }

    #[test]
    fn formal_active_sleep_leaf_keeps_ready_target_and_resumable_idle_tails() {
        let source = include_str!("formal_runtime.rs");
        let start = source
            .find("unsafe fn formal_handle_active_sleep_wait(")
            .expect("active-sleep Wait leaf must exist");
        let end = source[start..]
            .find("unsafe fn formal_handle_pm_mm_permit_wait(")
            .map(|offset| start + offset)
            .expect("active-sleep leaf must end before PM permit Wait");
        let leaf = &source[start..end];
        for required in [
            "preflight_formal_next_ready_target",
            "preflight_formal_resumable_deschedule",
            "preflight_formal_active_sleep_into",
            "commit_formal_block_wait_in_place",
            "formal_trap_hardware_matches",
            "commit_formal_active_wait",
            "commit_formal_resumable_wait_deschedule",
        ] {
            assert!(leaf.contains(required));
        }
        assert!(!leaf.contains("preflight_formal_active_pm_wait"));
        assert!(!leaf.contains("preflight_formal_active_endpoint_wait"));
        assert!(!leaf.contains("dispatch_formal_mm_permit_wait"));
    }

    #[test]
    fn formal_wait_leaves_are_inline_never_isolated_and_ordered() {
        let source = include_str!("formal_runtime.rs");
        let leaf = |name: &str, next: &str| {
            let signature = format!("unsafe fn {name}(");
            let start = source.find(&signature).expect("Wait leaf must exist");
            assert!(source[..start].ends_with("#[inline(never)]\n"));
            let end = source[start..]
                .find(&format!("unsafe fn {next}("))
                .map(|offset| start + offset)
                .expect("next Wait leaf must exist");
            let body = &source[start..end];
            assert!(body[..body.find("{\n").unwrap()].contains(") -> !"));
            body
        };

        let cases: [(&str, &str, &[&str], &[&str]); 8] = [
            (
                "formal_handle_active_sleep_wait",
                "formal_handle_pm_mm_permit_wait",
                &[
                    "preflight_formal_active_sleep_into",
                    "commit_formal_block_wait_in_place",
                    "formal_trap_hardware_matches",
                ],
                &[
                    "preflight_formal_active_pm_wait",
                    "preflight_formal_active_endpoint_wait",
                ],
            ),
            (
                "formal_handle_pm_mm_permit_wait",
                "formal_handle_ordinary_invocation_wait",
                &["dispatch_formal_mm_permit_wait"],
                &["preflight_formal_next_ready_target"],
            ),
            (
                "formal_handle_ordinary_invocation_wait",
                "formal_handle_ordinary_device_wait",
                &[
                    "preflight_formal_ordinary_invocation_wait",
                    "commit_formal_ordinary_invocation_wait",
                ],
                &["ordinary_device_wait"],
            ),
            (
                "formal_handle_ordinary_device_wait",
                "formal_handle_mm_pre_ready_wait",
                &[
                    "preflight_formal_ordinary_device_wait",
                    "commit_formal_ordinary_device_wait",
                ],
                &["ordinary_invocation_wait"],
            ),
            (
                "formal_handle_mm_pre_ready_wait",
                "formal_handle_active_endpoint_wait",
                &[
                    "preflight_formal_mm_wait_into",
                    "commit_formal_endpoint_wait_in_place",
                    "formal_trap_hardware_matches",
                ],
                &["preflight_formal_active_endpoint_wait"],
            ),
            (
                "formal_handle_active_endpoint_wait",
                "formal_handle_pm_active_child_wait",
                &[
                    "preflight_formal_active_endpoint_wait_into",
                    "commit_formal_endpoint_wait_in_place",
                    "formal_trap_hardware_matches",
                ],
                &["preflight_formal_active_pm_wait"],
            ),
            (
                "formal_handle_pm_active_child_wait",
                "formal_handle_pm_bootstrap_audit_wait",
                &[
                    "preflight_formal_active_pm_wait_into",
                    "commit_formal_block_wait_in_place",
                    "formal_trap_hardware_matches",
                ],
                &["preflight_formal_audit_wait_switch"],
            ),
            (
                "formal_handle_pm_bootstrap_audit_wait",
                "formal_handle_boot_root_ready",
                &[
                    "preflight_formal_audit_wait_switch_into",
                    "preflight_formal_wait_switch",
                    "commit_formal_block_wait_in_place",
                    "formal_trap_hardware_matches",
                ],
                &["preflight_formal_active_pm_wait"],
            ),
        ];
        for (name, next, required, forbidden) in cases {
            let body = leaf(name, next);
            assert!(required.iter().all(|needle| body.contains(needle)));
            assert!(forbidden.iter().all(|needle| !body.contains(needle)));
        }

        let device = leaf(
            "formal_handle_ordinary_device_wait",
            "formal_handle_mm_pre_ready_wait",
        );
        let deadline = device.find("validate_formal_object_wait_deadline").unwrap();
        let scheduler = device.find("preflight_formal_next_ready_target").unwrap();
        let wait = device
            .find("preflight_formal_ordinary_device_wait")
            .unwrap();
        let commit = device.find("commit_formal_ordinary_device_wait").unwrap();
        assert!(deadline < scheduler && scheduler < wait && wait < commit);

        let bootstrap = leaf(
            "formal_handle_pm_bootstrap_audit_wait",
            "formal_handle_boot_root_ready",
        );
        let wait = bootstrap
            .find("preflight_formal_audit_wait_switch_into")
            .unwrap();
        let publication = bootstrap.find("preflight_formal_wait_switch").unwrap();
        let hardware = bootstrap.find("formal_trap_hardware_matches").unwrap();
        let commit = bootstrap.find("commit_formal_block_wait_in_place").unwrap();
        assert!(wait < publication && publication < hardware && hardware < commit);
    }

    #[test]
    fn formal_ordinary_device_wait_revalidates_all_authority_before_waitcore_mutation() {
        let source = include_str!("production_runtime.rs");
        assert!(source.contains("pub(crate) struct PreparedFormalOrdinaryDeviceWait"));
        let preflight = source
            .find("pub(crate) unsafe fn preflight_formal_ordinary_device_wait(")
            .expect("Device wait must have one production preflight composite");
        let commit = source
            .find("pub(crate) unsafe fn commit_formal_ordinary_device_wait(")
            .expect("Device wait must have one production commit composite");
        let admission = &source[preflight..commit];
        let now = admission
            .find("formal_boot_now")
            .expect("Device wait must obtain the trusted current time");
        let deadline = admission
            .find("validate_formal_object_wait_deadline(now, request)")
            .expect("Device wait must resolve epoch and expiry immediately");
        let lifecycle = admission
            .find("let lifecycle")
            .expect("lifecycle admission follows the deadline gate");
        let root_rebind = admission
            .find("rebind_formal_current_driver_root")
            .expect("root admission follows the deadline gate");
        let scheduler = admission
            .find("match scheduler_target")
            .expect("scheduler admission follows the deadline gate");
        assert!(now < deadline && deadline < root_rebind);
        assert!(root_rebind < lifecycle && lifecycle < scheduler);
        let end = source[commit..]
            .find("pub(crate) unsafe fn dispatch_formal_ordinary_clock_now(")
            .map(|offset| commit + offset)
            .expect("Device wait commit must end before the ordinary clock route");
        let route = &source[commit..end];
        let execution = route
            .find("current_formal_execution")
            .expect("execution tuple must be revalidated");
        let generation = route
            .find("active_runtime_generation")
            .expect("active generation must be revalidated");
        let root = route
            .find("active_started_root_runtime_facts")
            .expect("root receipt and StartFact must be revalidated");
        let request = route
            .find("validate_formal_ordinary_device_wait_request")
            .expect("canonical request and handle must be revalidated");
        let table = route
            .find("table.snapshot_id() != current_table_snapshot")
            .expect("the exact HandleTable snapshot must be revalidated");
        let authority = route
            .find("resolve_formal_ordinary_device_wait_authority")
            .expect("Device binding, class, grant and source must be re-resolved");
        let wait_source = route
            .find("waits.source_snapshot(wait_source)")
            .expect("the saved WaitSource must remain live");
        let mutation = route
            .find("commit_formal_object_wait")
            .expect("the existing WaitCore composite must be the only mutation tail");
        assert!(execution < generation);
        assert!(generation < root);
        assert!(root < request);
        assert!(request < table);
        assert!(table < authority);
        assert!(authority < wait_source);
        assert!(wait_source < mutation);
        assert!(!route[..mutation].contains("prepare_wait_control("));
        assert!(!route[..mutation].contains("commit_wait("));
    }

    #[test]
    fn formal_mm_wait_revalidates_all_authority_before_waitcore_mutation() {
        let source = include_str!("production_runtime.rs");
        assert!(source.contains("struct FormalWaitTrapIdentity"));
        assert!(source.contains("waited_capability: Capability"));
        assert!(source.contains("wait_source: WaitSourceId"));
        let commit = source
            .find("pub(crate) unsafe fn commit_formal_endpoint_wait_in_place(")
            .expect("MM wait must commit in place");
        let end = source[commit..]
            .find("pub(crate) unsafe fn preflight_formal_mm_wait_resume(")
            .map(|offset| commit + offset)
            .expect("MM wait commit must end before resume preflight");
        let route = &source[commit..end];
        let trap = route
            .find("trap.revalidate(lifecycle, ledger)")
            .expect("MM wait must revalidate the saved trap identity");
        let table = route
            .find("table.snapshot_id() != trap.current_table_snapshot")
            .expect("MM wait must revalidate the HandleTable snapshot");
        let capability = route
            .find("live_capability != waited_capability")
            .expect("MM wait must revalidate the Endpoint capability");
        let source_id = route
            .find("live_source != wait_source")
            .expect("MM wait must revalidate the exact WaitSource");
        let revocation = route
            .find("live_revocation != waited_revocation")
            .expect("MM wait must revalidate Endpoint revocation");
        let prepare = route
            .find("ipc.prepare_wait_control(")
            .expect("WaitCore prepare remains the first mutation");
        assert!(trap < table);
        assert!(table < capability);
        assert!(capability < source_id);
        assert!(source_id < revocation);
        assert!(revocation < prepare);
        let commit_wait = route.find("ipc.commit_wait(wait, now)").unwrap();
        assert!(route[prepare..commit_wait].contains("current_thread, request, now)?;"));
        assert!(!route[prepare..commit_wait].contains("production_boot_fatal()"));
        assert!(route[commit_wait..].contains("production_boot_fatal()"));
        assert!(!route[..prepare].contains("prepare_wait_control("));
        assert!(!route[..prepare].contains("commit_wait("));
    }

    #[test]
    fn formal_boot_wait_revalidates_all_authority_before_waitcore_mutation() {
        let source = include_str!("production_runtime.rs");
        let commit = source
            .find("pub(crate) unsafe fn commit_formal_block_wait_in_place(")
            .expect("PM/sleep wait must commit in place");
        let end = source[commit..]
            .find("pub(crate) unsafe fn commit_formal_address_space_switch(")
            .map(|offset| commit + offset)
            .expect("boot wait commit must end before AddressSpace switch");
        let route = &source[commit..end];
        let trap = route
            .find("trap.revalidate(lifecycle, ledger)")
            .expect("boot wait must revalidate the saved trap identity");
        let table = route
            .find("table.snapshot_id() != trap.current_table_snapshot")
            .expect("boot wait must revalidate the HandleTable snapshot");
        let permit = route
            .find("Some(live_object) != waited_object")
            .expect("permit wait must revalidate the StartPermit object");
        let source_id = route
            .find("Some(live_source) != wait_source")
            .expect("permit wait must revalidate the exact WaitSource");
        let revocation = route
            .find("Some(live_revocation) != waited_revocation")
            .expect("permit wait must revalidate StartPermit revocation");
        let prepare = route
            .find("prepare_wait_control(table, &adapter, waits, current_thread, request, now)")
            .expect("WaitCore prepare remains the first mutation");
        assert!(trap < table);
        assert!(table < permit);
        assert!(permit < source_id);
        assert!(source_id < revocation);
        assert!(revocation < prepare);
        assert!(route[prepare..].contains("production_boot_fatal()"));
        assert!(!route[..prepare].contains("prepare_wait_control("));
        assert!(!route[..prepare].contains("commit_wait("));
    }

    #[test]
    fn formal_ordinary_capability_selector_routes_only_to_split_leaf_handlers() {
        let source = include_str!("formal_runtime.rs");
        let selector_start = source
            .find("unsafe fn formal_handle_ordinary_capability(")
            .expect("ordinary capability handler must exist");
        let selector_end = source[selector_start..]
            .find("unsafe fn formal_handle_ordinary_snapshot_control_buffer(")
            .map(|offset| selector_start + offset)
            .expect("selector must end before the first split leaf");
        let selector = &source[selector_start..selector_end];
        assert!(selector.contains("if !ordinary_current"));
        assert!(selector.contains("request.target.decode().map(|parts| parts.kind)"));
        assert!(selector.contains("formal_handle_ordinary_snapshot_control_buffer("));
        assert!(selector.contains("formal_handle_provider_capability_receive("));
        assert!(selector.contains("formal_handle_provider_capability_reply("));
        assert!(selector.contains("formal_handle_ordinary_invoke_start("));
        assert!(selector.contains("formal_handle_ordinary_invocation_take_result("));
        assert!(selector.contains("formal_handle_ordinary_invocation_close("));
        assert!(selector.contains("formal_handle_ordinary_buffer_close("));
        assert!(selector.contains("formal_handle_ordinary_clock_now("));
        assert!(selector.contains("formal_handle_ordinary_describe_boot_context("));
        assert!(selector.contains("formal_handle_ordinary_device_request("));
        assert!(
            selector.contains("request.control.mode() == shared::kernel_abi::InvokeMode::Start")
        );
        assert!(!selector.contains("preflight_formal_ordinary_invocation_take_result"));
        assert!(!selector.contains("dispatch_formal_snapshot_control_buffer("));
        let snapshot = selector
            .find("formal_handle_ordinary_snapshot_control_buffer(")
            .expect("selector must route snapshot first");
        let endpoint_start = selector
            .find("(_, Some(HandleType::Endpoint))")
            .expect("selector must route Endpoint Start separately from Namespace Read");
        let mm_start = endpoint_start + selector[endpoint_start..]
            .find("formal_handle_ordinary_invoke_start(")
            .expect("Endpoint Start must use the ordinary invocation leaf");
        let provider_receive = selector
            .find("formal_handle_provider_capability_receive(")
            .expect("selector must route provider Receive");
        let provider_reply = selector
            .find("formal_handle_provider_capability_reply(")
            .expect("selector must route provider Reply");
        let take_result = selector
            .find("formal_handle_ordinary_invocation_take_result(")
            .expect("selector must route TakeResult");
        let invocation_close = selector
            .find("formal_handle_ordinary_invocation_close(")
            .expect("selector must route Invocation close");
        let buffer_close = selector
            .find("formal_handle_ordinary_buffer_close(")
            .expect("selector must route Buffer close");
        let clock_now = selector
            .find("formal_handle_ordinary_clock_now(")
            .expect("selector must route ClockNow");
        let describe_boot = selector
            .find("formal_handle_ordinary_describe_boot_context(")
            .expect("selector must route DescribeBootContext");
        let device = selector
            .find("formal_handle_ordinary_device_request(")
            .expect("selector must route Device fallback");
        assert!(snapshot < mm_start);
        assert!(snapshot < provider_receive);
        assert!(provider_receive < provider_reply);
        assert!(provider_reply < mm_start);
        assert!(mm_start < take_result);
        assert!(take_result < invocation_close);
        assert!(invocation_close < buffer_close);
        assert!(buffer_close < clock_now);
        assert!(clock_now < describe_boot);
        assert!(describe_boot < device);
        assert!(!selector.contains("MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT"));
        assert!(!selector.contains("MM_SYSTEM_MEMORY_OPERATION_RELEASE_BULK_BUFFER_WINDOW"));
        assert!(!selector.contains("MM_SYSTEM_MEMORY_OPERATION_RELEASE_PINNED_DMA_WINDOW"));
    }

    #[test]
    fn formal_ordinary_snapshot_leaf_rebinds_prepares_then_dispatches_with_exact_table() {
        let source = include_str!("formal_runtime.rs");
        let leaf_start = source
            .find("unsafe fn formal_handle_ordinary_snapshot_control_buffer(")
            .expect("snapshot leaf must exist");
        let leaf_end = source[leaf_start..]
            .find("unsafe fn formal_handle_ordinary_invoke_start(")
            .map(|offset| leaf_start + offset)
            .expect("snapshot leaf must end before MM Start leaf");
        let leaf = &source[leaf_start..leaf_end];
        let rebind = leaf
            .find("rebind_formal_current_ordinary_root")
            .expect("snapshot leaf must rebind exact current root");
        let prepare = leaf
            .find("prepare_formal_snapshot_control_buffer_source")
            .expect("snapshot leaf must prepare the generic control-buffer source");
        let table = leaf
            .find("exact_current_handles_mut(execution)")
            .expect("snapshot leaf must project exact current handles");
        let dispatch = leaf
            .find("dispatch_formal_snapshot_control_buffer(")
            .expect("snapshot leaf must dispatch the generic snapshot helper");
        assert!(rebind < prepare);
        assert!(prepare < table);
        assert!(table < dispatch);
        assert!(!leaf.contains("dispatch_cap_invoke("));
        assert!(!leaf.contains("crate::proc::"));
    }

    #[test]
    fn formal_cancel_closes_bulk_before_terminal_and_future_wake_publication() {
        let source = include_str!("formal_runtime.rs");
        let start = source
            .find("unsafe fn formal_handle_ordinary_invocation_cancel(")
            .unwrap();
        let end = source[start..]
            .find("unsafe fn formal_handle_ordinary_capability(")
            .unwrap()
            + start;
        let leaf = &source[start..end];
        let steps = [
            "preflight_formal_ordinary_invocation_cancel_into",
            "prepare_formal_ordinary_cancel_bulk_terminal_in_place",
            "preflight_formal_future_wake_batch_into",
            "validate_formal_current_execution",
            "revalidate_formal_ordinary_invocation_cancel",
            "commit_formal_ordinary_invocation_cancel_in_place",
            "commit_formal_trap_reply",
            "commit_formal_future_wake_batch_in_place",
        ];
        for pair in steps.windows(2) {
            assert!(leaf.find(pair[0]).unwrap() < leaf.find(pair[1]).unwrap());
        }
        assert_eq!(
            leaf.matches("abort_formal_ordinary_invocation_cancel_in_place")
                .count(),
            4
        );
        let published = leaf
            .find("commit_formal_future_wake_batch_in_place")
            .unwrap();
        let tail = &leaf[published..];
        assert!(
            tail.find("FormalProviderReplyScratch::empty").unwrap()
                < tail.find("formal_restore_leaf").unwrap()
        );
        assert!(!leaf.contains("ipc.cancel("));
    }

    #[test]
    fn formal_ordinary_start_selector_and_leaf_remain_exact() {
        let source = include_str!("formal_runtime.rs");
        let selector_start = source
            .find("unsafe fn formal_handle_ordinary_capability(")
            .expect("ordinary capability handler must exist");
        let selector_end = source[selector_start..]
            .find("unsafe fn formal_handle_ordinary_snapshot_control_buffer(")
            .map(|offset| selector_start + offset)
            .expect("selector must end before the first split leaf");
        let selector = &source[selector_start..selector_end];
        assert!(selector.contains("Some(HandleType::Endpoint)"));
        assert!(
            selector.contains("request.control.mode() == shared::kernel_abi::InvokeMode::Start")
        );
        assert!(selector.contains("formal_handle_provider_capability_receive("));
        assert!(selector.contains("formal_handle_provider_capability_reply("));
        assert!(
            selector.contains("(shared::kernel_abi::CLOCK_OPERATION_NOW, Some(HandleType::Clock))")
        );
        assert!(selector.contains("Some(HandleType::Process)"));
        assert!(!selector.contains("MM_SYSTEM_MEMORY_OPERATION_RELEASE_DEVICE_LAYOUT"));
        assert!(!selector.contains("MM_SYSTEM_MEMORY_OPERATION_RELEASE_BULK_BUFFER_WINDOW"));
        assert!(!selector.contains("MM_SYSTEM_MEMORY_OPERATION_RELEASE_PINNED_DMA_WINDOW"));

        let leaf_start = source
            .find("unsafe fn formal_handle_ordinary_invoke_start(")
            .expect("ordinary Start leaf must exist");
        let leaf_end = source[leaf_start..]
            .find("unsafe fn formal_handle_ordinary_invocation_take_result(")
            .map(|offset| leaf_start + offset)
            .expect("ordinary Start leaf must end before TakeResult leaf");
        let leaf = &source[leaf_start..leaf_end];
        let preflight = leaf
            .find("preflight_formal_ordinary_invoke_start_into")
            .expect("ordinary Start leaf must preflight into scratch");
        let abort = leaf
            .find("abort_formal_ordinary_invoke_start_in_place")
            .expect("ordinary Start leaf must abort on bulk preflight failure");
        let bulk = leaf
            .find("prepare_formal_ordinary_invoke_bulk_publication_in_place")
            .expect("ordinary Start must prepare bulk before future wake validation");
        let future = leaf
            .find("preflight_formal_future_wake_batch_into")
            .expect("ordinary Start leaf must preflight future wakes");
        let current_gate = leaf[future..]
            .find("validate_formal_current_execution")
            .map(|offset| future + offset)
            .expect("ordinary Start leaf must rebind the current execution before commit");
        let commit = leaf
            .find("refresh_formal_ordinary_invoke_start_admission")
            .expect("ordinary Start leaf must revalidate before the commit tail");
        let commit_in_place = leaf
            .find("commit_formal_ordinary_invoke_start_in_place")
            .expect("ordinary Start leaf must commit the invocation start in place");
        let trap_reply = leaf
            .find("commit_formal_trap_reply(")
            .expect("ordinary Start leaf must publish the trap reply");
        let wake_commit = leaf
            .find("commit_formal_future_wake_batch_in_place")
            .expect("ordinary Start leaf must commit future wakes");
        let empty = leaf[wake_commit..]
            .find("FormalMmStartScratch::empty(scratch)")
            .map(|offset| wake_commit + offset)
            .expect("MM Start leaf must clear scratch before restore");
        let restore = leaf[empty..]
            .find("formal_restore_leaf()")
            .map(|offset| empty + offset)
            .expect("MM Start leaf must restore after clearing scratch");
        assert!(preflight < bulk);
        assert!(bulk < abort);
        assert!(abort < future);
        assert!(future < current_gate);
        assert!(current_gate < commit);
        assert!(commit < commit_in_place);
        assert!(commit_in_place < trap_reply);
        assert!(trap_reply < wake_commit);
        assert!(wake_commit < empty);
        assert!(empty < restore);
        assert_eq!(
            leaf.matches("abort_formal_ordinary_invoke_start_in_place")
                .count(),
            4,
            "every post-prepare recoverable failure must abort the invisible Start"
        );
        assert_eq!(
            leaf.matches("FormalMmStartScratch::empty(scratch)").count(),
            6,
            "every recoverable return and the successful restore must clear scratch"
        );
    }

    #[test]
    fn formal_ordinary_invocation_take_result_leaf_commits_before_final_revision() {
        let source = include_str!("formal_runtime.rs");
        let leaf_start = source
            .find("unsafe fn formal_handle_ordinary_invocation_take_result(")
            .expect("TakeResult leaf must exist");
        let leaf_end = source[leaf_start..]
            .find("unsafe fn formal_handle_ordinary_invocation_close(")
            .map(|offset| leaf_start + offset)
            .expect("TakeResult leaf must end before Invocation close leaf");
        let leaf = &source[leaf_start..leaf_end];
        let permit = leaf
            .find("prepare_current_user_range(")
            .expect("TakeResult leaf must prepare a write permit");
        let precommit = leaf
            .find("write_formal_invocation_take_result_precommit")
            .expect("TakeResult leaf must write the precommit envelope");
        let table = leaf
            .find("exact_current_handles_mut(execution)")
            .expect("TakeResult leaf must project exact current handles");
        let revalidate = leaf
            .find("revalidate_formal_ordinary_invocation_take_result")
            .expect("TakeResult leaf must revalidate before commit");
        let commit = leaf
            .find("commit_formal_ordinary_invocation_take_result")
            .expect("TakeResult leaf must commit before final revision");
        let final_revision = leaf
            .find("INVOCATION_RESULT_ENVELOPE_REVISION")
            .expect("TakeResult leaf must publish the final revision word");
        assert!(permit < precommit);
        assert!(precommit < table);
        assert!(table < revalidate);
        assert!(revalidate < commit);
        assert!(commit < final_revision);
        assert!(!leaf.contains("dispatch_cap_invoke("));
    }

    #[test]
    fn formal_ordinary_invocation_close_leaf_stays_typed_and_skips_generic_close() {
        let source = include_str!("formal_runtime.rs");
        let leaf_start = source
            .find("unsafe fn formal_handle_ordinary_invocation_close(")
            .expect("Invocation close leaf must exist");
        let leaf_end = source[leaf_start..]
            .find("unsafe fn formal_handle_ordinary_buffer_close(")
            .map(|offset| leaf_start + offset)
            .expect("Invocation close leaf must end before Buffer close leaf");
        let leaf = &source[leaf_start..leaf_end];
        let preflight = leaf
            .find("preflight_formal_ordinary_invocation_close")
            .expect("Invocation close leaf must preflight");
        let table = leaf
            .find("exact_current_handles_mut(execution)")
            .expect("Invocation close leaf must project exact current handles");
        let revalidate = leaf
            .find("revalidate_formal_ordinary_invocation_close")
            .expect("Invocation close leaf must revalidate");
        let commit = leaf
            .find("commit_formal_ordinary_invocation_close")
            .expect("Invocation close leaf must commit");
        assert!(preflight < table);
        assert!(table < revalidate);
        assert!(revalidate < commit);
        assert!(!leaf.contains("dispatch_cap_invoke("));
        assert!(!leaf.contains("HandleTable::close"));
    }

    #[test]
    fn formal_ordinary_buffer_close_and_device_leaves_remain_exact() {
        let source = include_str!("formal_runtime.rs");

        let buffer_start = source
            .find("unsafe fn formal_handle_ordinary_buffer_close(")
            .expect("Buffer close leaf must exist");
        let buffer_end = source[buffer_start..]
            .find("unsafe fn formal_handle_ordinary_clock_now(")
            .map(|offset| buffer_start + offset)
            .expect("Buffer close leaf must end before ClockNow leaf");
        let buffer_leaf = &source[buffer_start..buffer_end];
        let close_rebind = buffer_leaf
            .find("rebind_formal_current_ordinary_root")
            .expect("Buffer close leaf must rebind exact current root");
        let close_dispatch = buffer_leaf
            .find("dispatch_formal_buffer_close")
            .expect("Buffer close leaf must dispatch the generic buffer close helper");
        assert!(close_rebind < close_dispatch);
        assert!(!buffer_leaf.contains("crate::proc::"));

        let device_start = source
            .find("unsafe fn formal_handle_ordinary_device_request(")
            .expect("Device leaf must exist");
        let device_end = source[device_start..]
            .find("unsafe fn formal_handle_pm_capability(")
            .map(|offset| device_start + offset)
            .expect("Device leaf must end before PM capability handler");
        let device_leaf = &source[device_start..device_end];
        assert!(device_leaf.contains("dispatch_formal_driver_device_request("));
        assert!(!device_leaf.contains("dispatch_cap_invoke("));
        assert!(!device_leaf.contains("crate::proc::"));
    }

    #[test]
    fn formal_pm_clock_route_defers_slot_authority_to_current_publication() {
        let source = include_str!("formal_runtime.rs");
        let start = source
            .find("unsafe fn formal_handle_pm_capability(")
            .unwrap();
        let end = source[start..]
            .find("unsafe fn formal_handle_pm_start_commit(")
            .unwrap()
            + start;
        let route = &source[start..end];
        assert!(route.contains("parts.kind == HandleType::Clock"));
        assert!(!route.contains("pm_boot_clock_handle"));
        let table = route.find("exact_current_handles(execution)").unwrap();
        let dispatch = route
            .find("dispatch_formal_clock_now(runtime, execution, table, request)")
            .unwrap();
        assert!(table < dispatch);
    }

    #[test]
    fn formal_pm_post_mm_start_commit_is_a_dedicated_leaf() {
        let source = include_str!("formal_runtime.rs");
        let classifier = source
            .find("unsafe fn formal_handle_pm_start_commit(")
            .expect("PM StartCommit classifier must exist");
        let leaf = source
            .find("unsafe fn formal_handle_pm_post_mm_start_commit(")
            .expect("post-MM StartCommit leaf must exist");
        assert!(classifier < leaf);
        let classifier_body = &source[classifier..leaf];
        assert!(classifier_body.contains("formal_handle_pm_post_mm_start_commit("));
        assert!(!classifier_body.contains("dispatch_formal_post_mm_start_commit("));
        let leaf_end = source[leaf..]
            .find("unsafe fn formal_handle_wait(")
            .map(|offset| leaf + offset)
            .expect("post-MM StartCommit leaf must end before Wait");
        let leaf_body = &source[leaf..leaf_end];
        assert!(leaf_body.contains("dispatch_formal_post_mm_start_commit("));
        assert!(!leaf_body.contains("start_production_mm("));
        assert!(!leaf_body.contains("dispatch_formal_start_commit("));
    }

    #[test]
    fn formal_active_provider_receive_route_preflights_future_wakes_and_copyout_before_commit() {
        let source = include_str!("formal_runtime.rs");
        let receive_start = source
            .find("unsafe fn formal_provider_receive_path(")
            .expect("MM receive path must exist");
        let receive_arm = source[receive_start..]
            .find("request.control.operation() == ENDPOINT_OPERATION_RECEIVE")
            .map(|offset| receive_start + offset)
            .expect("formal dispatcher must route active-MM Receive");
        let reply_arm = source[receive_arm..]
            .find("unsafe fn formal_handle_provider_capability_receive(")
            .map(|offset| receive_arm + offset)
            .expect("Receive route must end before Reply route");
        let route = &source[receive_arm..reply_arm];
        let position = |needle| {
            route
                .find(needle)
                .expect("Receive step must remain explicit")
        };
        let claim = position("FormalProviderReceiveScratch::claim_writing");
        let preflight = position("preflight_formal_active_provider_receive_into");
        let wake_preflight = position("preflight_formal_future_wake_batch_into");
        let permit = position("prepare_current_user_range(");
        let permit_validation = position("prepared.validate_write_permit");
        let unpublished_copy = position("write_formal_received_invocation_precommit");
        let table = position("exact_current_handles_mut(execution)");
        let revalidate = position("revalidate_formal_active_provider_receive");
        let commit = position("commit_formal_active_provider_receive_in_place");
        let compact_result = position("let committed = unsafe { &*result_slot }");
        let wake_commit = position("commit_formal_future_wake_batch_in_place");
        let delivered = position("if committed.delivered()");
        let final_revision = position("RECEIVED_INVOCATION_ENVELOPE_REVISION");
        let delivered_empty = route[final_revision..]
            .find("FormalProviderReceiveScratch::empty(scratch)")
            .map(|offset| final_revision + offset)
            .expect("Delivered Receive must release operation scratch");
        let trap_reply = route[delivered_empty..]
            .find("return_formal_reply")
            .map(|offset| delivered_empty + offset)
            .expect("Delivered Receive must return only after scratch release");
        assert!(claim < preflight);
        assert!(preflight < wake_preflight);
        assert!(wake_preflight < permit);
        assert!(permit < permit_validation);
        assert!(permit_validation < unpublished_copy);
        assert!(unpublished_copy < table);
        assert!(table < revalidate);
        assert!(revalidate < commit);
        assert!(commit < compact_result);
        assert!(compact_result < wake_commit);
        assert!(wake_commit < delivered);
        assert!(delivered < final_revision);
        assert!(final_revision < delivered_empty);
        assert!(delivered_empty < trap_reply);
        let would_block = position("formal_trap_failure(KernelStatus::WouldBlock)");
        let would_block_route = &route[would_block..];
        assert!(!would_block_route.contains("prepare_current_user_range("));
        assert!(route[..would_block].contains("commit_formal_future_wake_batch_in_place"));
        assert!(route[..would_block].contains("FormalProviderReceiveScratch::empty(scratch)"));
        assert!(would_block_route.contains("KernelStatus::WouldBlock"));
        assert!(!route.contains("crate::ipc_core::ReceiveResult::"));
        assert!(!route.contains("dispatch_cap_invoke("));
        let generic_receive = source[reply_arm..]
            .find("ENDPOINT_OPERATION_RECEIVE")
            .map(|offset| reply_arm + offset);
        assert!(generic_receive.is_none_or(|generic| receive_arm < generic));
    }

    #[test]
    fn formal_active_mm_reply_route_revalidates_once_and_returns_consumed_reply_status() {
        let source = include_str!("formal_runtime.rs");
        let reply_arm = source
            .find("unsafe fn formal_handle_provider_capability_reply(")
            .expect("formal dispatcher must route active-MM Reply");
        let next_arm = source[reply_arm..]
            .find("unsafe fn formal_handle_ordinary_capability(")
            .map(|offset| reply_arm + offset)
            .expect("Reply route must end before ordinary driver snapshot route");
        let route = &source[reply_arm..next_arm];
        let position = |needle| route.find(needle).expect("Reply step must remain explicit");
        let claim = position("FormalProviderReplyScratch::claim_writing");
        let preflight = position("preflight_formal_active_provider_reply_into");
        let wake_preflight = position("preflight_formal_future_wake_batch_into");
        let hardware = position("formal_trap_hardware_matches");
        let revalidate = position("revalidate_formal_active_provider_reply");
        let commit = position("commit_formal_active_provider_reply_in_place");
        let trap_reply = position("commit_formal_trap_reply");
        let wake_commit = position("commit_formal_future_wake_batch_in_place");
        let postcheck = route[wake_commit..]
            .find("validate_formal_current_execution")
            .map(|offset| wake_commit + offset)
            .expect("Reply must revalidate current execution after wake publication");
        let empty = route[postcheck..]
            .find("FormalProviderReplyScratch::empty(scratch)")
            .map(|offset| postcheck + offset)
            .expect("Reply must clear scratch before restore");
        let restore = route[empty..]
            .find("formal_restore_leaf()")
            .map(|offset| empty + offset)
            .expect("Reply must restore only after scratch is empty");
        assert!(claim < preflight);
        assert!(preflight < wake_preflight);
        assert!(wake_preflight < hardware);
        assert!(hardware < revalidate);
        assert!(wake_preflight < revalidate);
        assert!(revalidate < commit);
        assert!(commit < trap_reply);
        assert!(trap_reply < wake_commit);
        assert!(wake_commit < postcheck);
        assert!(postcheck < empty);
        assert!(empty < restore);
        assert!(route.contains("committed.native_reply_status() as u64"));
        assert_eq!(
            route
                .matches("abort_formal_provider_reply(runtime, scratch, prepared_slot, peer_reply)")
                .count(),
            4,
            "every post-prepare recoverable failure must release the active Reply token"
        );
        assert!(source[..reply_arm].contains(
            "FormalRuntime::abort_formal_active_provider_reply_in_place(runtime, prepared)"
        ));
        assert!(!route.contains("exact_current_handles_mut(execution)"));
        assert!(!route.contains("dispatch_cap_invoke("));
        assert!(reply_arm < next_arm);
    }

    #[test]
    fn formal_active_mm_layout_and_dma_routes_are_exact_and_precede_op6_close_and_fallback() {
        let source = include_str!("formal_runtime.rs");
        let mm_start = source
            .find("unsafe fn formal_handle_mm_capability_basic(")
            .expect("MM capability handler must exist");
        let snapshot_arm = source[mm_start..]
            .find("PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER")
            .map(|offset| mm_start + offset)
            .expect("formal dispatcher must route MM SnapshotControlBuffer");
        let layout = source[snapshot_arm..]
            .find("MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT")
            .map(|offset| snapshot_arm + offset)
            .expect("formal dispatcher must route active-MM MemoryControl op1/op3");
        let pinned = source[layout..]
            .find("MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW")
            .map(|offset| layout + offset)
            .expect("formal dispatcher must route active-MM MemoryControl op5");
        let bulk = source[pinned..]
            .find("MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW")
            .map(|offset| pinned + offset)
            .expect("formal dispatcher must keep active-MM MemoryControl op6");
        let close_arm = source[bulk..]
            .find("META_OPERATION_CLOSE")
            .map(|offset| bulk + offset)
            .expect("MemoryControl routes must precede typed MM Buffer close");
        let fallback = source[bulk..]
            .find("Ok(_) => formal_trap_failure(KernelStatus::UnsupportedOperation)")
            .map(|offset| bulk + offset)
            .expect("generic fallback must remain explicit");

        let layout_start = source[..layout]
            .rfind("Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))")
            .expect("layout route must remain in an explicit CapInvoke arm");
        let layout_route = &source[layout_start..pinned];
        assert!(layout_route.contains("mm_current"));
        assert!(layout_route.contains("!mm_armed"));
        assert!(layout_route.contains("shared::system_boot::mm_memory_control_handle()"));
        assert!(layout_route.contains("parts.kind == HandleType::MemoryControl"));
        assert!(layout_route.contains("MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT"));
        assert!(layout_route.contains("MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT"));
        assert!(layout_route.contains("FormalRuntime::formal_boot_now(runtime)"));
        assert!(layout_route.contains(".exact_current_handles(execution)"));
        assert!(layout_route.contains("lifecycle.start_fact(execution.process())"));
        assert!(layout_route.contains("fact.context.process == execution.process()"));
        assert!(layout_route.contains("fact.thread == execution.thread()"));
        assert!(
            layout_route.contains("ProductionRuntimeAuthority::dispatch_layout_memory_control(")
        );
        assert!(!layout_route.contains("MEMORY_CONTROL_OPERATION_CANCEL_DEVICE_LAYOUT"));
        assert!(
            !layout_route.contains("MEMORY_CONTROL_OPERATION_ACKNOWLEDGE_DEVICE_LAYOUT_RELEASE")
        );
        assert!(!layout_route.contains("crate::proc::dispatch_current_memory_control("));
        assert!(!layout_route.contains("dispatch_cap_invoke("));

        let pinned_start = source[..pinned]
            .rfind("Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))")
            .expect("op5 route must remain in an explicit CapInvoke arm");
        let pinned_route = &source[pinned_start..bulk];
        assert!(pinned_route.contains("mm_current"));
        assert!(pinned_route.contains("!mm_armed"));
        assert!(pinned_route.contains("shared::system_boot::mm_memory_control_handle()"));
        assert!(pinned_route.contains("parts.kind == HandleType::MemoryControl"));
        assert!(pinned_route.contains("FormalRuntime::formal_boot_now(runtime)"));
        assert!(pinned_route.contains(".exact_current_handles(execution)"));
        assert!(pinned_route.contains("lifecycle.start_fact(execution.process())"));
        assert!(pinned_route.contains("fact.context.process == execution.process()"));
        assert!(pinned_route.contains("fact.thread == execution.thread()"));
        assert!(pinned_route.contains("ProductionRuntimeAuthority::dispatch_dma_memory_control("));
        assert!(!pinned_route.contains("crate::proc::dispatch_current_memory_control("));
        assert!(!pinned_route.contains("dispatch_cap_invoke("));

        assert!(snapshot_arm < layout);
        assert!(layout < pinned);
        assert!(pinned < bulk);
        assert!(bulk < close_arm);
        assert!(bulk < fallback);
    }

    #[test]
    fn formal_active_mm_bulk_publish_route_is_exact_and_precedes_generic_fallback() {
        let source = include_str!("formal_runtime.rs");
        let mm_start = source
            .find("unsafe fn formal_handle_mm_capability_basic(")
            .expect("MM capability handler must exist");
        let pinned_arm = source[mm_start..]
            .find("PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER")
            .map(|offset| mm_start + offset)
            .expect("formal dispatcher must route MM SnapshotControlBuffer");
        let publish_arm = source[pinned_arm..]
            .find("MEMORY_CONTROL_OPERATION_PUBLISH_BULK_BUFFER_WINDOW")
            .map(|offset| pinned_arm + offset)
            .expect("formal dispatcher must route active-MM MemoryControl op6");
        let route_start = source[..publish_arm]
            .rfind("Ok(shared::kernel_abi::DecodedKernelRequest::CapInvoke(request))")
            .expect("active-MM MemoryControl op6 must remain in an explicit CapInvoke arm");
        let close_arm = source[publish_arm..]
            .find("META_OPERATION_CLOSE")
            .map(|offset| publish_arm + offset)
            .expect("op6 route must precede typed MM Buffer close");
        let fallback = source[publish_arm..]
            .find("Ok(_) => formal_trap_failure(KernelStatus::UnsupportedOperation)")
            .map(|offset| publish_arm + offset)
            .expect("generic fallback must remain explicit");
        let route = &source[route_start..close_arm];
        assert!(route.contains("mm_current"));
        assert!(route.contains("!mm_armed"));
        assert!(route.contains("shared::system_boot::mm_memory_control_handle()"));
        assert!(route.contains("parts.kind == HandleType::MemoryControl"));
        assert!(route.contains("FormalRuntime::formal_boot_now(runtime)"));
        assert!(route.contains("lifecycle.start_fact(execution.process())"));
        assert!(route.contains("fact.context.process == execution.process()"));
        assert!(route.contains("fact.thread == execution.thread()"));
        assert!(route.contains("ProductionRuntimeAuthority::dispatch_bulk_memory_control("));
        assert!(route.contains(".exact_current_handles(execution)"));
        assert!(!route.contains("fact.address_space_satp"));
        assert!(!route.contains("fact.kernel_stack_top"));
        assert!(!route.contains("crate::proc::dispatch_current_memory_control("));
        assert!(!route.contains("MEMORY_CONTROL_OPERATION_PUBLISH_PINNED_DMA_WINDOW"));
        assert!(!route.contains("MEMORY_CONTROL_OPERATION_PROJECT_DEVICE_LAYOUT"));
        assert!(!route.contains("MEMORY_CONTROL_OPERATION_OBSERVE_DEVICE_LAYOUT"));
        assert!(!route.contains("dispatch_cap_invoke("));
        assert!(route_start < publish_arm);
        assert!(publish_arm < close_arm);
        assert!(publish_arm < fallback);
    }

    #[test]
    fn formal_ordinary_capability_split_leaves_are_inline_never_and_divergent() {
        let source = include_str!("formal_runtime.rs");
        for (leaf, needle) in [
            (
                "formal_handle_ordinary_snapshot_control_buffer",
                "#[inline(never)]\nunsafe fn formal_handle_ordinary_snapshot_control_buffer(",
            ),
            (
                "formal_handle_ordinary_invoke_start",
                "#[inline(never)]\nunsafe fn formal_handle_ordinary_invoke_start(",
            ),
            (
                "formal_handle_ordinary_invocation_cancel",
                "#[inline(never)]\nunsafe fn formal_handle_ordinary_invocation_cancel(",
            ),
            (
                "formal_handle_ordinary_invocation_take_result",
                "#[inline(never)]\nunsafe fn formal_handle_ordinary_invocation_take_result(",
            ),
            (
                "formal_handle_ordinary_invocation_close",
                "#[inline(never)]\nunsafe fn formal_handle_ordinary_invocation_close(",
            ),
            (
                "formal_handle_ordinary_buffer_describe_local_window",
                "#[inline(never)]\nunsafe fn formal_handle_ordinary_buffer_describe_local_window(",
            ),
            (
                "formal_handle_ordinary_buffer_close",
                "#[inline(never)]\nunsafe fn formal_handle_ordinary_buffer_close(",
            ),
            (
                "formal_handle_ordinary_clock_now",
                "#[inline(never)]\nunsafe fn formal_handle_ordinary_clock_now(",
            ),
            (
                "formal_handle_ordinary_describe_boot_context",
                "#[inline(never)]\nunsafe fn formal_handle_ordinary_describe_boot_context(",
            ),
            (
                "formal_handle_ordinary_device_request",
                "#[inline(never)]\nunsafe fn formal_handle_ordinary_device_request(",
            ),
        ] {
            let start = source
                .find(needle)
                .unwrap_or_else(|| panic!("{leaf} must be an inline(never) split leaf"));
            let signature_end = source[start..]
                .find('{')
                .map(|offset| start + offset + 1)
                .unwrap_or_else(|| panic!("{leaf} must retain a function body"));
            let signature = &source[start..signature_end];
            assert!(
                signature.contains(") -> ! {"),
                "{leaf} must remain a divergent leaf helper"
            );
        }
    }

    #[test]
    fn memory_manager_bulk_publish_flow_closes_only_temporary_control_buffers() {
        let source = include_str!("../../system-services/src/bin/memory-manager.rs");
        let invoke = source
            .find("fn invoke_bulk_buffer_window(")
            .expect("memory-manager must snapshot op6 control words");
        let bulk_call = source[invoke..]
            .find("TrapCall::memory_control_publish_bulk_buffer_window")
            .map(|offset| invoke + offset)
            .expect("memory-manager must invoke MemoryControl op6");
        let result = source[bulk_call..]
            .find("unsafe { invoke(call) }")
            .map(|offset| bulk_call + offset)
            .expect("memory-manager must invoke the op6 trap before cleanup");
        let close_request = source[result..]
            .find("close_control_buffer(snapshot)")
            .map(|offset| result + offset)
            .expect("request snapshot buffer must be closed after op6");
        let reply = source
            .find("fn commit_system_memory_reply(")
            .expect("memory-manager must materialize reply attachments");
        let descriptor_binding = source[reply..]
            .find("let descriptor = if let Some((address_space, metadata)) = prepared_pair {")
            .map(|offset| reply + offset)
            .expect("reply path must keep the Prepared pair separate from the optional bulk delegate");
        let bulk_source = source[descriptor_binding..]
            .find("response.result_attachment()")
            .map(|offset| descriptor_binding + offset)
            .expect("reply path must keep the op6 bulk source handle live");
        let snapshot_descriptor = source[bulk_source..]
            .find("snapshot_exact_delegate_descriptor(source)")
            .map(|offset| bulk_source + offset)
            .expect("reply path must snapshot the exact delegate descriptor from the bulk source");
        let descriptor_handle = source[snapshot_descriptor..]
            .find("let descriptor_handle = descriptor")
            .map(|offset| snapshot_descriptor + offset)
            .expect("reply path must derive one descriptor handle from the descriptor snapshot");
        let reply_commit = source[snapshot_descriptor..]
            .find("TrapCall::reply_commit(")
            .map(|offset| snapshot_descriptor + offset)
            .expect("reply path must issue ReplyCommit after descriptor snapshot");
        let close_descriptor = source[reply_commit..]
            .find("if let Some(snapshot) = descriptor {")
            .map(|offset| reply_commit + offset)
            .expect("reply path must close only the optional descriptor snapshot");
        let close_snapshot = source[close_descriptor..]
            .find("close_control_buffer(snapshot)")
            .map(|offset| close_descriptor + offset)
            .expect("reply descriptor snapshot buffer must be closed after ReplyCommit");
        let reply_route = &source[reply..];
        assert!(invoke < bulk_call);
        assert!(bulk_call < result);
        assert!(result < close_request);
        assert!(descriptor_binding <= bulk_source);
        assert!(bulk_source < snapshot_descriptor);
        assert!(snapshot_descriptor < descriptor_handle);
        assert!(snapshot_descriptor < reply_commit);
        assert!(reply_commit < close_descriptor);
        assert!(close_descriptor <= close_snapshot);
        assert!(!reply_route.contains("close_control_buffer(source)"));
        assert!(!reply_route.contains("close_control_buffer(response.result_attachment()"));
    }

    #[test]
    fn formal_wake_batch_rejects_second_drift_without_consuming_first() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let p1 = object(HandleType::Process, 0, 1);
        let t1 = object(HandleType::Thread, 0, 1);
        let p2 = object(HandleType::Process, 1, 1);
        let t2 = object(HandleType::Thread, 1, 1);
        publish_ready_thread(&mut publication, p1, t1, 0x4101);
        publish_ready_thread(&mut publication, p2, t2, 0x4102);
        let mut wakes = WakeBatch::new();
        for (key, slot, user_key) in [
            (ThreadKey::new(0, 1).unwrap(), 0usize, 1u64),
            (ThreadKey::new(1, 1).unwrap(), 1usize, 2u64),
        ] {
            let source = fixture.waits.create_source().unwrap();
            let wait = match fixture.waits.prepare_wait(
                key,
                &[crate::wait::WaitSpec {
                    source,
                    interests: 1,
                    observed_sequence: 0,
                    user_key,
                }],
                security::Deadline::new(100, 1),
                security::Deadline::new(1, 1),
            ) {
                Ok(crate::wait::WaitStart::Prepared(wait)) => wait,
                other => panic!("unexpected wait result: {other:?}"),
            };
            fixture
                .waits
                .commit_wait(wait, security::Deadline::new(2, 1))
                .unwrap();
            unsafe {
                (*publication.thread_ptr(slot)).state = ThreadState::Waiting;
                (*publication.thread_ptr(slot)).wait = Some(wait);
            }
            wakes.push_for_test(wait);
            fixture.waits.publish_readiness(source, 1).unwrap();
        }
        unsafe {
            (*publication.state).processes[1].address_space_satp = 0;
        }
        assert!(matches!(
            unsafe { &*publication.state }.preflight_formal_wake_batch(&fixture.waits, &wakes),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(
            fixture
                .waits
                .preflight_take_result(wakes.as_slice()[0])
                .is_ok(),
            true
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(0)).state },
            ThreadState::Waiting
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(1)).state },
            ThreadState::Waiting
        );
    }

    #[test]
    fn formal_wake_batch_rejects_registering_wait_without_mutation() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let process = object(HandleType::Process, 0, 1);
        let thread = object(HandleType::Thread, 0, 1);
        publish_ready_thread(&mut publication, process, thread, 0x4201);
        let key = ThreadKey::new(thread.slot, thread.generation).unwrap();
        let source = fixture.waits.create_source().unwrap();
        let wait = match fixture.waits.prepare_wait(
            key,
            &[crate::wait::WaitSpec {
                source,
                interests: 1,
                observed_sequence: 0,
                user_key: 3,
            }],
            security::Deadline::new(100, 1),
            security::Deadline::new(1, 1),
        ) {
            Ok(crate::wait::WaitStart::Prepared(wait)) => wait,
            other => panic!("unexpected wait result: {other:?}"),
        };
        unsafe {
            (*publication.thread_ptr(0)).state = ThreadState::Waiting;
            (*publication.thread_ptr(0)).wait = Some(wait);
        }
        let mut wakes = WakeBatch::new();
        wakes.push_for_test(wait);
        assert!(matches!(
            unsafe { &*publication.state }.preflight_formal_wake_batch(&fixture.waits, &wakes),
            Err(KernelStatus::WouldBlock)
        ));
        assert_eq!(fixture.waits.registration_count(), 1);
        assert_eq!(
            unsafe { (*publication.thread_ptr(0)).state },
            ThreadState::Waiting
        );
    }

    #[test]
    fn process_generation_formal_abort_and_finalize_retire_last_encodable_identity() {
        for abort in [true, false] {
            let mut fixture = PublicationFixture::new();
            let mut publication = fixture.token();
            let generation = shared::kernel_abi::RawHandle::GENERATION_MASK as u32;
            unsafe {
                (*publication.process_ptr(0)).generation = generation - 1;
            }
            let process = object(HandleType::Process, 0, generation);
            let thread = object(HandleType::Thread, 0, 1);
            publication.reserve_launch_slots(process, thread).unwrap();
            if abort {
                publication
                    .preflight_abort_reserved_launch_slots(process, thread)
                    .unwrap();
                publication.abort_reserved_launch_slots(process, thread);
            } else {
                publication.preflight_commit(process, thread).unwrap();
                publication.commit_process_live(ProcessPublication {
                    fact: start_fact(process, thread),
                    address_space_satp: 0x8000_0000_0000_0123,
                });
                publication.commit_thread_ready(InitialThreadPublication {
                    process,
                    thread,
                    execution_class: ExecutionClass::NativeRv64Integer,
                    entry_va: 0x4000,
                    initial_sp: 0x9000,
                    tls_tp: Some(0xa000),
                    startup_data_va: 0xb000,
                    startup_data_bytes: 128,
                    startup_abi_revision: 1,
                });
                let freeze = publication
                    .preflight_freeze_process_threads_exact::<1>(
                        process,
                        &[ThreadKey::new(0, 1).unwrap()],
                    )
                    .unwrap();
                publication.commit_freeze_process_threads_exact(freeze);
                fixture
                    .waits
                    .unbind_thread(ThreadKey::new(0, 1).unwrap())
                    .unwrap();
                publication.finalize_process_slots(process);
            }
            assert_eq!(
                publication.reserve_launch_slots(
                    object(HandleType::Process, 0, generation + 1),
                    object(HandleType::Thread, 0, 2),
                ),
                Err(KernelStatus::InvalidHandle)
            );
            unsafe {
                assert_eq!((*publication.process_ptr(0)).state, ProcessState::Retired);
                assert_eq!((*publication.process_ptr(0)).generation, generation);
                assert_eq!((*publication.thread_ptr(0)).state, ThreadState::Vacant);
                assert_eq!((*publication.thread_ptr(0)).generation, 1);
            }
            publication
                .reserve_launch_slots(
                    object(HandleType::Process, 1, 1),
                    object(HandleType::Thread, 0, 2),
                )
                .unwrap();
        }
    }

    #[test]
    fn formal_publication_uses_exact_native_slots_and_scheduler_projection() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let process = object(HandleType::Process, 0, 1);
        let thread = object(HandleType::Thread, 0, 1);

        publication.reserve_launch_slots(process, thread).unwrap();
        assert_eq!(
            publication.reserve_launch_slots(process, thread),
            Err(KernelStatus::ResourceExhausted)
        );
        publication.preflight_commit(process, thread).unwrap();

        publication.commit_process_live(ProcessPublication {
            fact: start_fact(process, thread),
            address_space_satp: 0x8000_0000_0000_0123,
        });
        publication.commit_thread_ready(InitialThreadPublication {
            process,
            thread,
            execution_class: ExecutionClass::NativeRv64Integer,
            entry_va: 0x4000,
            initial_sp: 0x9000,
            tls_tp: Some(0xa000),
            startup_data_va: 0xb000,
            startup_data_bytes: 128,
            startup_abi_revision: 1,
        });

        unsafe {
            let state = publication.state;
            let thread_record = &mut *publication.thread_ptr(0);
            assert_eq!(thread_record.state, ThreadState::Ready);
            thread_record.state = ThreadState::Running;
            (*state).current_thread = 0;
            (*state).current_context = core::ptr::addr_of!(thread_record.frame) as usize;
            (*state).current_address_space_satp = 0x8000_0000_0000_0123;
            let stack = core::ptr::addr_of!((*state).kernel_stacks).cast::<KernelStack>();
            (*state).current_kernel_stack_top = stack as usize + KERNEL_STACK_BYTES;
        }
        let current = CurrentExecutionProjection::from_scheduler_publication(
            process,
            thread,
            0x8000_0000_0000_0123,
        )
        .unwrap();
        assert_eq!(publication.current_execution(), Some(current));
        assert_eq!(
            publication.current_hart_execution(),
            CurrentHartExecutionProjection::from_scheduler_publication(current, 1)
        );

        let freeze = publication
            .preflight_freeze_process_threads_exact::<1>(
                process,
                &[ThreadKey::new(thread.slot, thread.generation).unwrap()],
            )
            .unwrap();
        publication.commit_freeze_process_threads_exact(freeze);
        assert_eq!(publication.current_execution(), None);
        assert_eq!(publication.current_hart_execution(), None);
        unsafe {
            let state = publication.state;
            (*state).current_thread = INVALID_SLOT;
            (*state).current_context = 0;
            (*state).current_address_space_satp = 0;
            (*state).current_kernel_stack_top = 0;
        }
        fixture
            .waits
            .unbind_thread(ThreadKey::new(0, 1).unwrap())
            .unwrap();
        publication.finalize_process_slots(process);

        let next_process = object(HandleType::Process, 0, 2);
        let next_thread = object(HandleType::Thread, 0, 2);
        publication
            .reserve_launch_slots(next_process, next_thread)
            .unwrap();
        publication
            .preflight_abort_reserved_launch_slots(next_process, next_thread)
            .unwrap();
        publication.abort_reserved_launch_slots(next_process, next_thread);
        assert_eq!(
            publication.reserve_launch_slots(process, thread),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn formal_running_preflight_uses_nonzero_thread_stack_and_exact_frame() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let process = object(HandleType::Process, 0, 1);
        let thread = object(HandleType::Thread, 3, 1);
        let satp = 0x8000_0000_0000_0123;
        publication.reserve_launch_slots(process, thread).unwrap();
        publication.preflight_commit(process, thread).unwrap();
        publication.commit_process_live(ProcessPublication {
            fact: start_fact(process, thread),
            address_space_satp: satp,
        });
        publication.commit_thread_ready(InitialThreadPublication {
            process,
            thread,
            execution_class: ExecutionClass::NativeRv64Integer,
            entry_va: 0x4000,
            initial_sp: 0x9000,
            tls_tp: Some(0xa000),
            startup_data_va: 0xb000,
            startup_data_bytes: 128,
            startup_abi_revision: 1,
        });

        let prepared = publication
            .preflight_formal_running(process, thread, satp)
            .unwrap();
        let (prepared_process, prepared_thread, prepared_satp, frame, stack_top) =
            prepared.into_parts();
        let expected_stack = unsafe {
            core::ptr::addr_of!((*publication.state).kernel_stacks)
                .cast::<KernelStack>()
                .add(3) as usize
                + KERNEL_STACK_BYTES
        };
        assert_eq!(
            (prepared_process, prepared_thread, prepared_satp),
            (process, thread, satp)
        );
        assert_eq!(frame, unsafe {
            core::ptr::addr_of!((*publication.thread_ptr(3)).frame) as usize
        });
        assert_eq!(stack_top, expected_stack);

        publication.commit_formal_running(crate::lifecycle::FormalRunningPublication::new(
            prepared_process,
            prepared_thread,
            prepared_satp,
            frame,
            stack_top,
        ));
        assert_eq!(publication.current_execution().unwrap().thread(), thread);
        assert_eq!(
            publication.current_formal_execution().unwrap().frame(),
            frame
        );
        assert_eq!(
            publication
                .current_formal_execution()
                .unwrap()
                .kernel_stack_top(),
            stack_top
        );

        let execution = publication.current_formal_execution().unwrap();
        let prepared_exit = unsafe { &*publication.state }
            .preflight_formal_terminal_deschedule(&execution)
            .unwrap();
        let freeze = publication
            .preflight_freeze_process_threads_exact::<1>(
                process,
                &[ThreadKey::new(thread.slot, thread.generation).unwrap()],
            )
            .unwrap();
        publication.commit_freeze_process_threads_exact(freeze);
        unsafe { (&mut *publication.state).commit_frozen_current_clear(prepared_exit) };
        assert_eq!(publication.current_execution(), None);
        unsafe {
            assert_eq!((*publication.state).current_thread, INVALID_SLOT);
            assert_eq!((*publication.state).current_context, 0);
            assert_eq!((*publication.state).current_address_space_satp, 0);
            assert_eq!((*publication.state).current_kernel_stack_top, 0);
        }
    }

    #[test]
    fn formal_exact_publication_freeze_covers_all_threads_and_revalidates_drift() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let process = object(HandleType::Process, 0, 1);
        let first = object(HandleType::Thread, 0, 1);
        publish_ready_thread(&mut publication, process, first, 0x4a01);
        let first_key = ThreadKey::new(0, 1).unwrap();
        let second_key = ThreadKey::new(1, 1).unwrap();
        fixture.waits.bind_thread(second_key).unwrap();
        let source = fixture.waits.create_source().unwrap();
        let wait = match fixture.waits.prepare_wait(
            second_key,
            &[crate::wait::WaitSpec {
                source,
                interests: 1,
                observed_sequence: 0,
                user_key: 0x4a02,
            }],
            security::Deadline::new(100, 1),
            security::Deadline::new(1, 1),
        ) {
            Ok(crate::wait::WaitStart::Prepared(wait)) => wait,
            other => panic!("unexpected wait result: {other:?}"),
        };
        fixture
            .waits
            .commit_wait(wait, security::Deadline::new(2, 1))
            .unwrap();
        unsafe {
            let second = &mut *publication.thread_ptr(1);
            second.state = ThreadState::Waiting;
            second.wait = Some(wait);
            second.generation = 1;
            second.process = 0;
            second.execution_class = ExecutionClass::NativeRv64Integer;
            (*publication.process_ptr(0)).live_threads = 2;
        }

        assert!(matches!(
            publication.preflight_freeze_process_threads_exact::<2>(process, &[first_key]),
            Err(KernelStatus::StalePermit)
        ));
        let prepared = publication
            .preflight_freeze_process_threads_exact::<2>(process, &[first_key, second_key])
            .unwrap();
        let wait_freeze = fixture
            .waits
            .preflight_freeze_threads_exact::<2>(&[first_key, second_key])
            .unwrap();
        unsafe {
            (*publication.thread_ptr(1)).generation = 2;
        }
        assert_eq!(
            publication.revalidate_process_threads_exact(&prepared),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(0)).state },
            ThreadState::Ready
        );
        unsafe {
            (*publication.thread_ptr(1)).generation = 1;
        }
        assert_eq!(
            publication.revalidate_process_threads_exact(&prepared),
            Ok(())
        );
        assert_eq!(
            fixture.waits.revalidate_prepared_freeze_batch(&wait_freeze),
            Ok(())
        );
        fixture.waits.commit_prepared_freeze_batch(wait_freeze);
        publication.commit_freeze_process_threads_exact(prepared);
        assert_eq!(
            unsafe { (*publication.thread_ptr(0)).state },
            ThreadState::Frozen
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(1)).state },
            ThreadState::Frozen
        );
        assert_eq!(unsafe { (*publication.thread_ptr(1)).wait }, None);
        assert_eq!(
            fixture
                .waits
                .preflight_take_result(wait)
                .unwrap()
                .result()
                .status,
            KernelStatus::ProcessExiting
        );

        let replay = publication
            .observe_frozen_process_threads_exact::<2>(process, &[first_key, second_key])
            .unwrap();
        unsafe {
            (*publication.thread_ptr(1)).state = ThreadState::Ready;
        }
        assert_eq!(
            publication.revalidate_process_threads_exact(&replay),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn formal_pm_wait_switch_is_preflighted_before_infallible_publication() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let pm_process = object(HandleType::Process, 0, 1);
        let pm_thread = object(HandleType::Thread, 0, 1);
        let mm_process = object(HandleType::Process, 1, 1);
        let mm_thread = object(HandleType::Thread, 1, 1);
        let pm_satp = 0x8000_0000_0000_0123;
        let mm_satp = 0x8000_0000_0000_0456;

        for (process, thread, satp) in [
            (pm_process, pm_thread, pm_satp),
            (mm_process, mm_thread, mm_satp),
        ] {
            publication.reserve_launch_slots(process, thread).unwrap();
            publication.preflight_commit(process, thread).unwrap();
            publication.commit_process_live(ProcessPublication {
                fact: start_fact(process, thread),
                address_space_satp: satp,
            });
            publication.commit_thread_ready(InitialThreadPublication {
                process,
                thread,
                execution_class: ExecutionClass::NativeRv64Integer,
                entry_va: 0x4000,
                initial_sp: 0x9000,
                tls_tp: Some(0xa000),
                startup_data_va: 0xb000,
                startup_data_bytes: 128,
                startup_abi_revision: 1,
            });
        }

        let running = publication
            .preflight_formal_running(pm_process, pm_thread, pm_satp)
            .unwrap();
        let (process, thread, satp, frame, stack_top) = running.into_parts();
        publication.commit_formal_running(crate::lifecycle::FormalRunningPublication::new(
            process, thread, satp, frame, stack_top,
        ));
        let current = publication.current_formal_execution().unwrap();
        let mm_start = start_fact(mm_process, mm_thread);

        assert!(matches!(
            unsafe { &*publication.state }.preflight_formal_wait_switch(
                &current,
                mm_start,
                mm_satp + 1,
            ),
            Err(KernelStatus::StalePermit)
        ));
        let unchanged = publication.current_formal_execution().unwrap();
        assert_eq!(unchanged.process(), current.process());
        assert_eq!(unchanged.thread(), current.thread());
        assert_eq!(unchanged.address_space_satp(), current.address_space_satp());
        assert_eq!(unchanged.frame(), current.frame());
        assert_eq!(unchanged.kernel_stack_top(), current.kernel_stack_top());
        assert_eq!(
            unsafe { (*publication.thread_ptr(1)).state },
            ThreadState::Ready
        );

        let prepared = unsafe { &*publication.state }
            .preflight_formal_wait_switch(&current, mm_start, mm_satp)
            .unwrap();
        let wait = WaitId {
            thread: ThreadKey::new(pm_thread.slot, pm_thread.generation).unwrap(),
            generation: 1,
        };
        unsafe { &mut *publication.state }.commit_formal_waiting(&prepared, wait);
        assert_eq!(
            unsafe { (*publication.thread_ptr(0)).state },
            ThreadState::Waiting
        );
        assert_eq!(unsafe { (*publication.thread_ptr(0)).wait }, Some(wait));
        assert_eq!(
            unsafe { (*publication.thread_ptr(1)).state },
            ThreadState::Ready
        );
        let next = unsafe { &mut *publication.state }.commit_formal_wait_switch(prepared);
        assert_eq!(next.process(), mm_process);
        assert_eq!(next.thread(), mm_thread);
        assert_eq!(next.address_space_satp(), mm_satp);
        let published = publication.current_formal_execution().unwrap();
        assert_eq!(published.process(), next.process());
        assert_eq!(published.thread(), next.thread());
        assert_eq!(published.address_space_satp(), next.address_space_satp());
        assert_eq!(published.frame(), next.frame());
        assert_eq!(published.kernel_stack_top(), next.kernel_stack_top());
        assert_eq!(
            unsafe { (*publication.thread_ptr(0)).state },
            ThreadState::Waiting
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(1)).state },
            ThreadState::Running
        );

        // The resumable edge preserves the exact MM WaitId while PM remains Waiting, then
        // consumes that identity through the explicit Waiting -> Ready -> Running publication
        // sequence.  This is publication-only evidence; WaitCore owns the actual result.
        let mm_execution = publication.current_formal_execution().unwrap();
        let resumable = unsafe { &*publication.state }
            .preflight_formal_resumable_deschedule(&mm_execution)
            .unwrap();
        let mm_wait = WaitId {
            thread: ThreadKey::new(mm_thread.slot, mm_thread.generation).unwrap(),
            generation: 7,
        };
        unsafe { &mut *publication.state }
            .commit_formal_resumable_wait_publish(&resumable, mm_wait);
        assert_eq!(unsafe { (*publication.thread_ptr(1)).wait }, Some(mm_wait));
        unsafe {
            let state = &*publication.state;
            assert_eq!(state.current_thread, mm_thread.slot as usize);
            assert_ne!(state.current_context, 0);
            assert_eq!(state.current_address_space_satp, mm_satp);
            assert_ne!(state.current_kernel_stack_top, 0);
        }
        unsafe { &mut *publication.state }.commit_formal_resumable_wait_clear(resumable, mm_wait);
        assert_eq!(publication.current_execution(), None);
    }

    #[test]
    fn formal_mm_ready_switch_wakes_only_the_receipt_selected_waiting_pm() {
        let mut fixture = PublicationFixture::new();
        let mut publication = fixture.token();
        let pm_process = object(HandleType::Process, 0, 1);
        let pm_thread = object(HandleType::Thread, 0, 1);
        let mm_process = object(HandleType::Process, 1, 1);
        let mm_thread = object(HandleType::Thread, 1, 1);
        let pm_satp = 0x8000_0000_0000_0123;
        let mm_satp = 0x8000_0000_0000_0456;
        for (process, thread, satp) in [
            (pm_process, pm_thread, pm_satp),
            (mm_process, mm_thread, mm_satp),
        ] {
            publication.reserve_launch_slots(process, thread).unwrap();
            publication.preflight_commit(process, thread).unwrap();
            publication.commit_process_live(ProcessPublication {
                fact: start_fact(process, thread),
                address_space_satp: satp,
            });
            publication.commit_thread_ready(InitialThreadPublication {
                process,
                thread,
                execution_class: ExecutionClass::NativeRv64Integer,
                entry_va: 0x4000,
                initial_sp: 0x9000,
                tls_tp: Some(0xa000),
                startup_data_va: 0xb000,
                startup_data_bytes: 128,
                startup_abi_revision: 1,
            });
        }
        let wait = WaitId {
            thread: ThreadKey::new(pm_thread.slot, pm_thread.generation).unwrap(),
            generation: 1,
        };
        unsafe {
            (*publication.thread_ptr(0)).state = ThreadState::Waiting;
            (*publication.thread_ptr(0)).wait = Some(wait);
        }
        let running = publication
            .preflight_formal_running(mm_process, mm_thread, mm_satp)
            .unwrap();
        let (process, thread, satp, frame, stack_top) = running.into_parts();
        publication.commit_formal_running(crate::lifecycle::FormalRunningPublication::new(
            process, thread, satp, frame, stack_top,
        ));
        let current = publication.current_formal_execution().unwrap();
        let prepared = unsafe { &*publication.state }
            .preflight_formal_mm_ready_switch(&current, start_fact(pm_process, pm_thread), pm_satp)
            .unwrap();
        assert_eq!(prepared.pm_wait(), wait);
        unsafe { &mut *publication.state }.commit_formal_mm_ready_mm_ready(&prepared);
        unsafe { &mut *publication.state }.commit_formal_mm_ready_pm_ready(&prepared);
        let next = unsafe { &mut *publication.state }.commit_formal_mm_ready_pm_running(prepared);
        assert_eq!(next.process(), pm_process);
        assert_eq!(next.thread(), pm_thread);
        assert_eq!(next.address_space_satp(), pm_satp);
        assert_eq!(
            unsafe { (*publication.thread_ptr(1)).state },
            ThreadState::Ready
        );
        assert_eq!(
            unsafe { (*publication.thread_ptr(0)).state },
            ThreadState::Running
        );
        assert_eq!(unsafe { (*publication.thread_ptr(0)).wait }, None);
    }

    #[test]
    fn complete_formal_storage_is_initialized_without_boot_stack_aggregate() {
        let mut storage = Box::<FormalRuntimeStorage>::new_uninit();
        unsafe {
            FormalRuntimeStorage::init_in_place(storage.as_mut_ptr(), 1, 0x8000_0000_0000_0042)
        };
        let base = storage.as_ptr() as usize;
        let end = base + core::mem::size_of::<FormalRuntimeStorage>();
        unsafe {
            let publication = core::ptr::addr_of!((*storage.as_ptr()).publication) as usize;
            let runtime = core::ptr::addr_of!((*storage.as_ptr()).runtime) as usize;
            let idle_stack = core::ptr::addr_of!((*storage.as_ptr()).kernel_idle_stack) as usize;
            assert!((base..end).contains(&publication));
            assert!((base..end).contains(&runtime));
            assert!((base..end).contains(&idle_stack));
            assert_ne!(publication, runtime);
            assert_eq!(idle_stack & 15, 0);
            assert_eq!(
                FORMAL_KERNEL_IDLE_STACK_TOP_OFFSET,
                idle_stack + KERNEL_STACK_BYTES - base
            );
            assert!((*storage.as_ptr())
                .kernel_idle_stack
                .0
                .iter()
                .all(|byte| *byte == 0));
        }
        drop(unsafe { storage.assume_init() });
    }

    #[test]
    fn formal_provider_receive_scratch_returns_empty_after_operation_shapes() {
        let mut scratch = Box::<FormalProviderReceiveScratch>::new_uninit();
        let pointer = scratch.as_mut_ptr();
        unsafe { FormalProviderReceiveScratch::init_in_place(pointer) };
        assert_eq!(
            unsafe { &*pointer }.state_for_test(),
            MM_RECEIVE_SCRATCH_EMPTY
        );

        // The same marker transition covers success, pre-mutation error, and replay-shaped
        // rejection; no payload or token is retained across any of these same-trap operations.
        for _ in 0..3 {
            unsafe { FormalProviderReceiveScratch::claim_writing(pointer) };
            assert_eq!(
                unsafe { &*pointer }.state_for_test(),
                MM_RECEIVE_SCRATCH_WRITING
            );
            unsafe { FormalProviderReceiveScratch::empty(pointer) };
            assert_eq!(
                unsafe { &*pointer }.state_for_test(),
                MM_RECEIVE_SCRATCH_EMPTY
            );
        }

        unsafe { FormalProviderReceiveScratch::claim_writing(pointer) };
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                FormalProviderReceiveScratch::claim_writing(pointer)
            }))
            .is_err()
        );
        unsafe { FormalProviderReceiveScratch::empty(pointer) };
        assert_eq!(
            unsafe { &*pointer }.state_for_test(),
            MM_RECEIVE_SCRATCH_EMPTY
        );
        drop(unsafe { scratch.assume_init() });
    }

    #[test]
    fn terminal_scratch_rejects_out_of_order_entry_and_erases_before_reuse() {
        let mut storage = Box::<FormalTerminalScratch>::new_uninit();
        let pointer = storage.as_mut_ptr();
        unsafe { FormalTerminalScratch::init_in_place(pointer) };
        let start = core::mem::offset_of!(FormalTerminalScratch, d90);
        let len = core::mem::size_of::<FormalTerminalScratch>() - start;
        let bytes = unsafe { pointer.cast::<u8>().add(start) };
        let rejects = |transition: unsafe fn(*mut FormalTerminalScratch)| {
            assert!(
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                    transition(pointer)
                }))
                .is_err()
            );
        };
        for _ in 0..2 {
            // Only MaybeUninit payloads and their padding are poisoned, never live typed proofs.
            unsafe { bytes.write_bytes(0xa5, len) };
            rejects(FormalTerminalScratch::claim_consuming);
            unsafe { FormalTerminalScratch::claim_writing(pointer) };
            rejects(FormalTerminalScratch::claim_writing);
            rejects(FormalTerminalScratch::empty);
            assert!(unsafe { core::slice::from_raw_parts(bytes, len) }
                .iter()
                .all(|b| *b == 0xa5));
            unsafe { FormalTerminalScratch::arm(pointer) };
            rejects(FormalTerminalScratch::arm);
            rejects(FormalTerminalScratch::empty);
            unsafe { FormalTerminalScratch::claim_consuming(pointer) };
            rejects(FormalTerminalScratch::claim_consuming);
            rejects(FormalTerminalScratch::claim_writing);
            unsafe { FormalTerminalScratch::empty(pointer) };
            assert_eq!(
                unsafe { &*pointer }.state.load(Ordering::Acquire),
                TERMINAL_SCRATCH_EMPTY
            );
            assert!(unsafe { core::slice::from_raw_parts(bytes, len) }
                .iter()
                .all(|b| *b == 0));
            rejects(FormalTerminalScratch::empty);
        }
    }

    #[test]
    fn boot_start_scratch_rejects_reentry_and_erases_before_reuse() {
        let mut storage = Box::<FormalBootStartScratch>::new_uninit();
        let pointer = storage.as_mut_ptr();
        unsafe { FormalBootStartScratch::init_in_place(pointer) };
        for _ in 0..2 {
            unsafe { FormalBootStartScratch::claim(pointer) };
            assert!(
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                    FormalBootStartScratch::claim(pointer)
                }))
                .is_err()
            );
            // The field is MaybeUninit and no operation is live: poison all backing bytes to
            // verify that Empty erases the whole workspace, including inactive token payloads.
            let slot = unsafe { &mut (*pointer).operation };
            let bytes = slot.as_mut_ptr().cast::<u8>();
            let len = core::mem::size_of_val(slot);
            unsafe { bytes.write_bytes(0xa5, len) };
            unsafe { FormalBootStartScratch::empty(pointer) };
            assert_eq!(unsafe { &*pointer }.state.load(Ordering::Acquire), 0);
            assert!(unsafe { core::slice::from_raw_parts(bytes, len) }
                .iter()
                .all(|b| *b == 0));
        }
    }

    #[test]
    fn formal_mm_start_scratch_returns_empty_after_operation_shapes() {
        let mut scratch = Box::<FormalMmStartScratch>::new_uninit();
        let pointer = scratch.as_mut_ptr();
        unsafe { FormalMmStartScratch::init_in_place(pointer) };
        assert_eq!(
            unsafe { &*pointer }.state_for_test(),
            MM_START_SCRATCH_EMPTY
        );

        for _ in 0..3 {
            unsafe { FormalMmStartScratch::claim_writing(pointer) };
            assert_eq!(
                unsafe { &*pointer }.state_for_test(),
                MM_START_SCRATCH_WRITING
            );
            unsafe { FormalMmStartScratch::empty(pointer) };
            assert_eq!(
                unsafe { &*pointer }.state_for_test(),
                MM_START_SCRATCH_EMPTY
            );
        }

        unsafe { FormalMmStartScratch::claim_writing(pointer) };
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                FormalMmStartScratch::claim_writing(pointer)
            }))
            .is_err()
        );
        unsafe { FormalMmStartScratch::empty(pointer) };
        assert_eq!(
            unsafe { &*pointer }.state_for_test(),
            MM_START_SCRATCH_EMPTY
        );
        drop(unsafe { scratch.assume_init() });
    }

    #[test]
    fn formal_provider_reply_scratch_returns_empty_after_operation_shapes() {
        let mut scratch = Box::<FormalProviderReplyScratch>::new_uninit();
        let pointer = scratch.as_mut_ptr();
        unsafe { FormalProviderReplyScratch::init_in_place(pointer) };
        assert_eq!(
            unsafe { &*pointer }.state_for_test(),
            MM_REPLY_SCRATCH_EMPTY
        );

        for _ in 0..3 {
            unsafe { FormalProviderReplyScratch::claim_writing(pointer) };
            assert_eq!(
                unsafe { &*pointer }.state_for_test(),
                MM_REPLY_SCRATCH_WRITING
            );
            unsafe { FormalProviderReplyScratch::empty(pointer) };
            assert_eq!(
                unsafe { &*pointer }.state_for_test(),
                MM_REPLY_SCRATCH_EMPTY
            );
        }

        unsafe { FormalProviderReplyScratch::claim_writing(pointer) };
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
                FormalProviderReplyScratch::claim_writing(pointer)
            }))
            .is_err()
        );
        unsafe { FormalProviderReplyScratch::empty(pointer) };
        assert_eq!(
            unsafe { &*pointer }.state_for_test(),
            MM_REPLY_SCRATCH_EMPTY
        );
        drop(unsafe { scratch.assume_init() });
    }

    mod formal_fault_tests {
        use super::*;

        fn fault_origin() -> crate::fault::FaultOrigin {
            crate::fault::FaultOrigin {
                subject: crate::lifecycle::ExecutionSubject::User(
                    crate::lifecycle::UserId::new(1).unwrap(),
                ),
                workspace: crate::lifecycle::WorkspaceId::new(1).unwrap(),
                package_instance: crate::lifecycle::PackageInstanceId::new(1).unwrap(),
            }
        }

        fn fault_context(
            process: ObjectRef,
            thread: ObjectRef,
            instruction_pc: u64,
        ) -> crate::fault::FaultContext {
            let mut bytes = [0u8; 24];
            bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
            let capability = shared::fault_ipc::FaultReplyCapability::from_bytes(bytes).unwrap();
            crate::fault::FaultContext {
                fault: crate::fault::FaultId {
                    slot: thread.slot,
                    generation: 1,
                },
                process,
                lifecycle_epoch: crate::lifecycle::LifecycleEpoch::new(1).unwrap(),
                thread,
                address_space: crate::lifecycle::AddressSpaceId::new(0, 1).unwrap(),
                pager_epoch: crate::fault::PagerEpoch::new(1).unwrap(),
                mapping: crate::lifecycle::MappingId::new(1).unwrap(),
                mapping_epoch: 1,
                fault_page_gva: 0x4000,
                instruction_pc,
                access: crate::fault::AccessKind::Read,
                kind: crate::fault::FaultKind::NotPresent,
                origin: fault_origin(),
                charge_owner: crate::lifecycle::ChargeOwner {
                    subject: fault_origin().subject,
                    workspace: fault_origin().workspace,
                    package_instance: fault_origin().package_instance,
                },
                reply: crate::fault::FaultReplyHandle::from_wire(capability),
            }
        }

        fn running_publication() -> (
            Box<PublicationFixture>,
            ObjectRef,
            ObjectRef,
            FormalFirstVuExecution,
        ) {
            let mut fixture = PublicationFixture::new();
            let mut publication = fixture.token();
            let process = object(HandleType::Process, 0, 1);
            let thread = object(HandleType::Thread, 0, 1);
            publish_ready_thread(&mut publication, process, thread, 0x1001);
            make_running(&mut publication, process, thread, 0x1001);
            let state = unsafe { &*publication.state };
            let execution = unsafe {
                FormalFirstVuExecution::new(
                    process,
                    thread,
                    state.current_address_space_satp,
                    state.current_context,
                    state.current_kernel_stack_top,
                )
            };
            (fixture, process, thread, execution)
        }

        #[test]
        fn fault_block_preserves_exact_pc_and_has_no_wait_id_then_resumes_exact_context() {
            let (mut fixture, process, thread, execution) = running_publication();
            let mut publication = fixture.token();
            let context = fault_context(
                process,
                thread,
                unsafe { &*publication.state }.threads[0].frame.sepc as u64,
            );
            let registers = unsafe { &*publication.state }.threads[0].frame.regs;
            let prepared = unsafe { &*publication.state }
                .preflight_formal_resumable_deschedule(&execution)
                .unwrap();
            unsafe { &mut *publication.state }.commit_formal_fault_block_publish(&prepared);
            let blocked = &unsafe { &*publication.state }.threads[0];
            assert_eq!(blocked.state, ThreadState::FaultBlocked);
            assert!(blocked.wait.is_none());
            assert_eq!(blocked.frame.sepc as u64, context.instruction_pc);
            assert_eq!(blocked.frame.regs, registers);
            assert!(matches!(
                unsafe { &*publication.state }.preflight_formal_next_ready_target(|_| Ok(true)),
                Err(KernelStatus::WouldBlock)
            ));
            unsafe { &mut *publication.state }.commit_formal_fault_block_clear(prepared);

            let mut stale_pc = context;
            stale_pc.instruction_pc += 4;
            assert!(unsafe { &*publication.state }
                .preflight_formal_fault_resume(&stale_pc)
                .is_err());
            let mut stale_thread = context;
            stale_thread.thread = ObjectRef::new(HandleType::Thread, 0, 2).unwrap();
            assert!(unsafe { &*publication.state }
                .preflight_formal_fault_resume(&stale_thread)
                .is_err());
            let mut stale_process = context;
            stale_process.process = ObjectRef::new(HandleType::Process, 0, 2).unwrap();
            assert!(unsafe { &*publication.state }
                .preflight_formal_fault_resume(&stale_process)
                .is_err());
            assert!(unsafe { &*publication.state }
                .preflight_formal_fault_resume(&context)
                .is_ok());
            unsafe { &mut *publication.state }.commit_formal_fault_resume(&context);
            assert_eq!(
                unsafe { &*publication.state }.threads[0].state,
                ThreadState::Ready
            );
            assert!(unsafe { &*publication.state }
                .preflight_formal_fault_resume(&context)
                .is_err());
        }

        #[test]
        fn fault_block_is_admitted_to_exact_lifecycle_freeze_but_cannot_resume_frozen_thread() {
            let (mut fixture, process, thread, execution) = running_publication();
            let mut publication = fixture.token();
            let context = fault_context(
                process,
                thread,
                unsafe { &*publication.state }.threads[0].frame.sepc as u64,
            );
            let prepared = unsafe { &*publication.state }
                .preflight_formal_resumable_deschedule(&execution)
                .unwrap();
            unsafe { &mut *publication.state }.commit_formal_fault_block_publish(&prepared);
            unsafe { &mut *publication.state }.commit_formal_fault_block_clear(prepared);
            commit_lifecycle_freeze(
                &mut publication,
                &mut fixture.waits,
                process,
                &[ThreadKey::new(0, 1).unwrap()],
            );
            assert_eq!(
                unsafe { &*publication.state }.threads[0].state,
                ThreadState::Frozen
            );
            assert!(unsafe { &*publication.state }
                .preflight_formal_fault_resume(&context)
                .is_err());
        }
    }
}
