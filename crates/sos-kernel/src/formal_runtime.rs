//! Formal SoS artifact 的 Process/Thread publication 与唯一 runtime storage。
//!
//! 这里不携带 legacy PID、per-Process message queue、watcher、ABI selector 或场景分支。
//! `FormalProcessPublication` 是不可复制的窄 token，只能投影本 artifact 的 exact
//! Process/Thread/HandleTable storage，以及同一个 [`ProductionRuntimeAuthority`] 内的
//! [`ProductionWaitCore`]。因此 StartCommit 不会制造第二张表，scheduler 也不能从调用者
//! payload 补造 current identity。
//!
//! 本模块只建立正式 production storage/publication gate。`formal-c3` 在 raw BootGeneration
//! producer 尚未接线前，初始化完成后仍然 fail closed；初始化本身不发布 Process、不启动 PM，
//! 也不开放 trap/interrupt route。

use core::{
    cell::UnsafeCell,
    mem::MaybeUninit,
    sync::atomic::{AtomicU8, Ordering},
};

use shared::kernel_abi::{ExecutionClass, HandleType, KernelStatus};

use crate::{
    capability::{HandleTable, ObjectRef, MAX_HANDLES_PER_PROCESS},
    lifecycle::{
        CurrentExecutionProjection, CurrentHartExecutionProjection, InitialThreadPublication,
        ProcessHandleTableAccess, ProcessPublication, ProcessPublicationAccess,
    },
    production_runtime::{
        ProductionRuntimeAuthority, ProductionWaitCore, PRODUCTION_PROCESS_SLOTS,
        PRODUCTION_THREAD_SLOTS,
    },
    wait::ThreadKey,
};

const INVALID_SLOT: usize = usize::MAX;
const KERNEL_STACK_BYTES: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum ProcessState {
    Vacant = 0,
    Reserved = 1,
    Live = 2,
    Retired = 3,
}

#[allow(dead_code)] // Waiting/Exited become reachable when the formal trap scheduler gate opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum ThreadState {
    Vacant = 0,
    Reserved = 1,
    Ready = 2,
    Running = 3,
    Waiting = 4,
    Frozen = 5,
    Exited = 6,
    Retired = 7,
}

/// Formal Native RV64 trap frame。AddressSpace/satp 与 kernel stack 都不是用户寄存器，
/// 因而只保存在 scheduler publication 中。
#[derive(Clone, Copy)]
#[repr(C)]
pub struct NativeTrapFrame {
    pub regs: [usize; 32],
    pub sepc: usize,
}

impl NativeTrapFrame {
    const fn vacant() -> Self {
        Self {
            regs: [0; 32],
            sepc: 0,
        }
    }
}

const _: () = {
    assert!(core::mem::offset_of!(NativeTrapFrame, regs) == 0);
    assert!(core::mem::offset_of!(NativeTrapFrame, sepc) == 0x100);
    assert!(core::mem::size_of::<NativeTrapFrame>() == 0x108);
};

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
    generation: u32,
    process: usize,
    execution_class: ExecutionClass,
    frame: NativeTrapFrame,
}

impl Thread {
    const fn vacant() -> Self {
        Self {
            state: ThreadState::Vacant,
            generation: 0,
            process: INVALID_SLOT,
            execution_class: ExecutionClass::None,
            frame: NativeTrapFrame::vacant(),
        }
    }
}

#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct KernelStack([u8; KERNEL_STACK_BYTES]);

#[derive(Clone, Copy)]
struct LaunchReservation {
    process_slot: usize,
    process_generation: u32,
    thread_slot: usize,
    thread_generation: u32,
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
}

impl FormalPublicationState {
    /// 大型表与 kernel stacks 必须直接写最终位置，禁止在 boot stack 上构造整个返回值。
    ///
    /// # Safety
    /// `target` 必须是一个对齐、未初始化且不会移动的唯一 storage；初始化返回前不得投影。
    unsafe fn init_in_place(target: *mut Self, virtual_hart: u8) {
        assert!(virtual_hart != 0 && virtual_hart < 64);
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
        }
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
        &mut self,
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

    fn current_hart_execution(&self) -> Option<CurrentHartExecutionProjection> {
        // The formal runtime gate keeps the scheduler tuple and immutable vHart identity in one
        // snapshot. SMP must retain that atomicity rather than split these reads across locks.
        let execution = self.current_execution()?;
        let virtual_hart = unsafe { (*self.state).virtual_hart };
        CurrentHartExecutionProjection::from_scheduler_publication(execution, virtual_hart)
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
            if process_generation == u32::MAX {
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

    fn freeze_process_threads(&mut self, process: ObjectRef) {
        if process.kind != HandleType::Process || process.slot as usize >= PRODUCTION_PROCESS_SLOTS
        {
            return;
        }
        unsafe {
            let process_record = &*self.process_ptr(process.slot as usize);
            if process_record.generation != process.generation
                || !matches!(
                    process_record.state,
                    ProcessState::Live | ProcessState::Reserved
                )
            {
                return;
            }
            let threads = core::ptr::addr_of_mut!((*self.state).threads).cast::<Thread>();
            for slot in 0..PRODUCTION_THREAD_SLOTS {
                let thread = &mut *threads.add(slot);
                if thread.process == process.slot as usize
                    && matches!(
                        thread.state,
                        ThreadState::Ready | ThreadState::Running | ThreadState::Waiting
                    )
                {
                    thread.state = ThreadState::Frozen;
                }
            }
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
                    (false, ThreadState::Frozen | ThreadState::Exited)
                        | (true, ThreadState::Reserved)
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
            if generation == u32::MAX {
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
}

impl FormalRuntimeStorage {
    /// # Safety
    /// `target` 必须是唯一、对齐、未初始化且永久不移动的 kernel-private storage。
    unsafe fn init_in_place(target: *mut Self, virtual_hart: u8) {
        unsafe {
            let publication = core::ptr::addr_of_mut!((*target).publication);
            FormalPublicationState::init_in_place(publication, virtual_hart);

            let runtime = core::ptr::addr_of_mut!((*target).runtime);
            let waits = FormalRuntime::waits_ptr(runtime);
            let token = FormalProcessPublication::new(publication, waits);
            FormalRuntime::init_in_place(runtime, token);
        }
    }
}

struct FormalRuntimeStorageCell(UnsafeCell<MaybeUninit<FormalRuntimeStorage>>);

// SAFETY: formal v1 只有一个 decision hart；初始化完成前没有 trap/scheduler projection。
// SMP 必须把同一 cell 提升为显式 runtime lock，不能复制 publication 或 owner。
unsafe impl Sync for FormalRuntimeStorageCell {}

static FORMAL_RUNTIME_STORAGE: FormalRuntimeStorageCell =
    FormalRuntimeStorageCell(UnsafeCell::new(MaybeUninit::uninit()));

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

/// 在 formal bootstrap root 已经激活、任何 trap/Process publication 之前，原地发布唯一 runtime。
///
/// `decision_vhart` 只能来自已通过 D126 全部 machine/plan/entry 复核的
/// `KernelBootstrapExecutionRecord`。bootstrap ABI v1.1 的 workspace CPU route 恰为这一个
/// virtual hart；它在 runtime 可见前一次安装为 VM 的不可变 hart domain。
/// BootGeneration/VU/IPC 只能绑定或使用该 ceiling，不能扩大它。未来多 hart
/// 必须由新 bootstrap ABI revision 的 canonical route descriptor 取代该单位规则。
/// 重入、非法 hart 或多 hart 竞争一律 fail closed，不提供 reset 或兼容 selector。
pub fn initialize_runtime_owner(decision_vhart: u64) -> Result<(), KernelStatus> {
    let (virtual_hart, schedulable_harts) = single_vhart_domain(decision_vhart)?;
    FORMAL_RUNTIME_INIT
        .compare_exchange(
            INIT_EMPTY,
            INIT_WRITING,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .map_err(|_| KernelStatus::WrongState)?;
    unsafe {
        let storage = FORMAL_RUNTIME_STORAGE
            .0
            .get()
            .cast::<FormalRuntimeStorage>();
        FormalRuntimeStorage::init_in_place(storage, virtual_hart);
        (*FormalRuntime::lifecycle_ptr(core::ptr::addr_of_mut!((*storage).runtime)))
            .adopt_schedulable_harts(schedulable_harts)?;
    }
    FORMAL_RUNTIME_INIT.store(INIT_READY, Ordering::Release);
    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::boxed::Box;

    use super::*;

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

        publication.freeze_process_threads(process);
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
    fn complete_formal_storage_is_initialized_without_boot_stack_aggregate() {
        let mut storage = Box::<FormalRuntimeStorage>::new_uninit();
        unsafe { FormalRuntimeStorage::init_in_place(storage.as_mut_ptr(), 1) };
        let base = storage.as_ptr() as usize;
        let end = base + core::mem::size_of::<FormalRuntimeStorage>();
        unsafe {
            let publication = core::ptr::addr_of!((*storage.as_ptr()).publication) as usize;
            let runtime = core::ptr::addr_of!((*storage.as_ptr()).runtime) as usize;
            assert!((base..end).contains(&publication));
            assert!((base..end).contains(&runtime));
            assert_ne!(publication, runtime);
        }
        drop(unsafe { storage.assume_init() });
    }
}
