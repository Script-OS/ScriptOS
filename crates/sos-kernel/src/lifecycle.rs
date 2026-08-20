//! StartCommit 五对象原子发布。
//!
//! LIFE-1 的 host-testable 启动提交点。它消费 AUTH-1 已有的 InitialHandleTable
//! staging，在同一个 authority gate 里把 GrantSnapshot、ExecutionContext、
//! AddressSpace、首 Thread 和 initial handles 一次发布为 Live。
//!
//! 内核绑定 ProcessId，PM 不能补填身份。StartPermit 只能由 Assembler 或
//! BootServiceSet 密封；permit 是内部 generational KernelPermit，不规定尚未定稿
//! 的外部 wire 位宽。production `create_process` 仍是迁移支架，不得自称走本路径。
//! D90 freeze/reclaim/finalize 是同一 authority 的下一提交点，也不接入生产
//! `exit_process`。freeze 可同时终结该进程的 WaitCore waiter。

use crate::capability::{
    abort_initial_handles, commit_initial_handles, prepare_initial_handles, HandleTable,
    ObjectAccess, ObjectRef, TransferRequest, MAX_HANDLES_PER_PROCESS,
};
use crate::wait::{ThreadKey, WaitCore};
use security::{Deadline, GrantCeiling};
use shared::kernel_abi::{
    HandleType, KernelStatus, RawHandle, KERNEL_ABI_REVISION, MAX_HANDLE_ATTACHMENTS,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserId(u64);

impl UserId {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspaceId(u64);

impl WorkspaceId {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackageInstanceId(u64);

impl PackageInstanceId {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssemblyRevision(u64);

impl AssemblyRevision {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootGenerationId(u64);

impl BootGenerationId {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaunchOperationId(u64);

impl LaunchOperationId {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LifecycleEpoch(u64);

impl LifecycleEpoch {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrantSnapshotId(u64);

impl GrantSnapshotId {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }
}

/// MM-1 之前的 sealed AddressSpace 令牌。不暴露物理或客户机物理地址，也不安装 PTE。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddressSpaceId {
    pub slot: u32,
    pub generation: u32,
}

impl AddressSpaceId {
    pub const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { slot, generation })
        }
    }
}

/// assembler/BootServiceSet 提交的身份。ProcessId 由内核在 Draft 槽上绑定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExecutionContext {
    pub user: UserId,
    pub workspace: WorkspaceId,
    pub package_instance: PackageInstanceId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermitIssuer {
    Assembler { assembly: AssemblyRevision },
    BootServiceSet { generation: BootGenerationId },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessLifecycle {
    Draft,
    Prepared,
    Live,
    StartFailed,
    ExitPending,
    Reclaiming,
    Completed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadLifecycle {
    Created,
    Ready,
    Frozen,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitOperationId(u64);

impl ExitOperationId {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminationCause {
    ExitDeclared,
    StartFailed,
    Fault,
    Killed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminationActor {
    ProcessSelf,
    Kernel,
    AuthorizedController,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReclaimDomain {
    HandleTable,
    AddressSpace,
    /// provider Endpoint 的注销。只能由 IPC 机制 `provider_died` 成功后记录，
    /// freeze/`exit_process` 不得自行签发。
    Ipc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminationFact {
    pub process: ObjectRef,
    pub exit: ExitOperationId,
    pub cause: TerminationCause,
    pub actor: TerminationActor,
    pub status: u64,
    pub lifecycle_epoch: LifecycleEpoch,
    pub grant_snapshot: Option<GrantSnapshotId>,
    pub address_space: Option<AddressSpaceId>,
    pub context: Option<BoundExecutionContext>,
    pub attachment_count: u8,
    pub attachments: [Option<ObjectRef>; MAX_HANDLES_PER_PROCESS],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FinalizedFact {
    pub process: ObjectRef,
    pub exit: ExitOperationId,
    pub threads_released: u8,
    pub handles_closed: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompletionRecord {
    pub process: ObjectRef,
    pub exit: ExitOperationId,
    pub termination: TerminationFact,
    pub finalized: FinalizedFact,
    pub handle_reclaimed: bool,
    pub address_space_reclaimed: bool,
    pub ipc_reclaimed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundExecutionContext {
    pub user: UserId,
    pub workspace: WorkspaceId,
    pub package_instance: PackageInstanceId,
    pub process: ObjectRef,
}

/// 内核盖章的调用主体。只能从 Live StartCommit 观察，不能由 payload 自报。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SealedCaller {
    pub process: ObjectRef,
    pub user: UserId,
    pub workspace: WorkspaceId,
    pub package_instance: PackageInstanceId,
    pub grant_snapshot: GrantSnapshotId,
    pub issuer: PermitIssuer,
}

/// IPC/dispatch 查询当前 Process 的可信身份。实现必须拒绝非 Live 和伪造 Process
/// ObjectRef；不得从 handle payload 或 well-known 槽位补填字段。
pub trait CallerIdentityAccess {
    fn sealed_caller(&self, process: ObjectRef) -> Result<SealedCaller, KernelStatus>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartFact {
    pub process: ObjectRef,
    pub thread: ObjectRef,
    pub launch: LaunchOperationId,
    pub lifecycle_epoch: LifecycleEpoch,
    pub grant_snapshot: GrantSnapshotId,
    pub address_space: AddressSpaceId,
    pub issuer: PermitIssuer,
    pub context: BoundExecutionContext,
    pub abi_revision: u32,
}

#[derive(Clone, Copy)]
struct PreparedImage {
    context: ExecutionContext,
    grant_snapshot: GrantSnapshotId,
    address_space: AddressSpaceId,
    thread: ObjectRef,
    abi_revision: u32,
}

#[derive(Clone, Copy)]
struct ExitRecord {
    operation: ExitOperationId,
    termination: TerminationFact,
    handle_receipt: bool,
    address_space_receipt: bool,
    ipc_receipt: bool,
    requires_address_space: bool,
    requires_ipc: bool,
}

#[derive(Clone, Copy)]
struct SlotTombstone {
    generation: u32,
    completion: Option<CompletionRecord>,
}

impl SlotTombstone {
    const fn empty() -> Self {
        Self {
            generation: 0,
            completion: None,
        }
    }
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
enum ProcessSlot {
    Vacant {
        next_generation: u32,
    },
    Draft {
        generation: u32,
        lifecycle_epoch: LifecycleEpoch,
    },
    Prepared {
        generation: u32,
        lifecycle_epoch: LifecycleEpoch,
        image: PreparedImage,
        permit: Option<ObjectRef>,
    },
    Live {
        generation: u32,
        fact: StartFact,
        ipc_reclaim_required: bool,
    },
    StartFailed {
        generation: u32,
        lifecycle_epoch: LifecycleEpoch,
        launch: Option<LaunchOperationId>,
        grant_snapshot: Option<GrantSnapshotId>,
        address_space: Option<AddressSpaceId>,
        context: Option<ExecutionContext>,
        thread: Option<ObjectRef>,
    },
    ExitPending {
        generation: u32,
        exit: ExitRecord,
    },
    Reclaiming {
        generation: u32,
        exit: ExitRecord,
    },
    Retired,
}

impl ProcessSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
enum ThreadSlot {
    Vacant { next_generation: u32 },
    Created { generation: u32, process: ObjectRef },
    Ready { generation: u32, process: ObjectRef },
    Frozen { generation: u32, process: ObjectRef },
    Retired,
}

impl ThreadSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

#[derive(Clone, Copy)]
#[allow(dead_code)] // abort receipt 留给 D90 StartFailed 对账
enum PermitSlot {
    Vacant {
        next_generation: u32,
    },
    Prepared {
        generation: u32,
        issuer: PermitIssuer,
        launch: LaunchOperationId,
        process: ObjectRef,
        lifecycle_epoch: LifecycleEpoch,
    },
    Consumed {
        generation: u32,
        fact: StartFact,
    },
    Aborted {
        generation: u32,
        process: ObjectRef,
        launch: LaunchOperationId,
    },
    Retired,
}

impl PermitSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// 固定容量的 StartCommit 权威。`P/T/R/H` 是实现参数，不是 ABI。
pub struct StartCommitAuthority<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
> {
    processes: [ProcessSlot; PROCESSES],
    threads: [ThreadSlot; THREADS],
    permits: [PermitSlot; PERMITS],
    tables: [HandleTable<HANDLES>; PROCESSES],
    tombstones: [SlotTombstone; PROCESSES],
}

impl<const PROCESSES: usize, const THREADS: usize, const PERMITS: usize, const HANDLES: usize>
    StartCommitAuthority<PROCESSES, THREADS, PERMITS, HANDLES>
{
    pub fn new() -> Self {
        Self {
            processes: [ProcessSlot::fresh(); PROCESSES],
            threads: [ThreadSlot::fresh(); THREADS],
            permits: [PermitSlot::fresh(); PERMITS],
            tables: core::array::from_fn(|_| HandleTable::new()),
            tombstones: [SlotTombstone::empty(); PROCESSES],
        }
    }
}

impl<const PROCESSES: usize, const THREADS: usize, const PERMITS: usize, const HANDLES: usize>
    Default for StartCommitAuthority<PROCESSES, THREADS, PERMITS, HANDLES>
{
    fn default() -> Self {
        Self::new()
    }
}

impl<const PROCESSES: usize, const THREADS: usize, const PERMITS: usize, const HANDLES: usize>
    CallerIdentityAccess for StartCommitAuthority<PROCESSES, THREADS, PERMITS, HANDLES>
{
    fn sealed_caller(&self, process: ObjectRef) -> Result<SealedCaller, KernelStatus> {
        StartCommitAuthority::sealed_caller(self, process)
    }
}

impl<const PROCESSES: usize, const THREADS: usize, const PERMITS: usize, const HANDLES: usize>
    StartCommitAuthority<PROCESSES, THREADS, PERMITS, HANDLES>
{
    pub fn allocate_draft(&mut self, epoch: LifecycleEpoch) -> Result<ObjectRef, KernelStatus> {
        let slot = self
            .processes
            .iter()
            .position(|item| matches!(item, ProcessSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.processes[slot] {
            ProcessSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected process slot must be vacant"),
        };
        self.processes[slot] = ProcessSlot::Draft {
            generation,
            lifecycle_epoch: epoch,
        };
        Ok(process_ref(slot as u32, generation))
    }

    pub fn prepare(
        &mut self,
        process: ObjectRef,
        context: ExecutionContext,
        grant_snapshot: GrantSnapshotId,
        address_space: AddressSpaceId,
        abi_revision: u32,
    ) -> Result<ObjectRef, KernelStatus> {
        let slot = self.locate_process(process)?;
        let (generation, epoch) = match self.processes[slot] {
            ProcessSlot::Draft {
                generation,
                lifecycle_epoch,
            } => (generation, lifecycle_epoch),
            ProcessSlot::Prepared { .. } | ProcessSlot::Live { .. } => {
                return Err(KernelStatus::AlreadyCompleted)
            }
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                return Err(KernelStatus::ProcessExiting)
            }
            ProcessSlot::StartFailed { .. } => return Err(KernelStatus::StalePermit),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        };
        let thread = self.allocate_thread(process)?;
        self.processes[slot] = ProcessSlot::Prepared {
            generation,
            lifecycle_epoch: epoch,
            image: PreparedImage {
                context,
                grant_snapshot,
                address_space,
                thread,
                abi_revision,
            },
            permit: None,
        };
        Ok(thread)
    }

    pub fn seal_permit(
        &mut self,
        issuer: PermitIssuer,
        launch: LaunchOperationId,
        process: ObjectRef,
    ) -> Result<ObjectRef, KernelStatus> {
        let slot = self.locate_process(process)?;
        let (generation, epoch, permit) = match self.processes[slot] {
            ProcessSlot::Prepared {
                generation,
                lifecycle_epoch,
                permit,
                ..
            } => (generation, lifecycle_epoch, permit),
            ProcessSlot::Live { .. } => return Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::Draft { .. } => return Err(KernelStatus::InvalidDescriptor),
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                return Err(KernelStatus::ProcessExiting)
            }
            ProcessSlot::StartFailed { .. } => return Err(KernelStatus::StalePermit),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        };
        if permit.is_some() {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let permit_slot = self
            .permits
            .iter()
            .position(|item| matches!(item, PermitSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let permit_generation = match self.permits[permit_slot] {
            PermitSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected permit slot must be vacant"),
        };
        let permit = ObjectRef::new(
            HandleType::KernelPermit,
            permit_slot as u32,
            permit_generation,
        )
        .expect("permit generation must be non-zero");
        self.permits[permit_slot] = PermitSlot::Prepared {
            generation: permit_generation,
            issuer,
            launch,
            process: process_ref(slot as u32, generation),
            lifecycle_epoch: epoch,
        };
        if let ProcessSlot::Prepared { permit: stored, .. } = &mut self.processes[slot] {
            *stored = Some(permit);
        }
        Ok(permit)
    }

    pub fn prepare_handles<O: ObjectAccess, const SOURCE: usize>(
        &mut self,
        source: &mut HandleTable<SOURCE>,
        process: ObjectRef,
        permit: ObjectRef,
        requests: &[TransferRequest],
        objects: &mut O,
    ) -> Result<usize, KernelStatus> {
        let slot = self.require_prepared_with_permit(process, permit)?;
        prepare_initial_handles(source, &mut self.tables[slot], requests, permit, objects)
    }

    pub fn start_commit<O: ObjectAccess, const SOURCE: usize>(
        &mut self,
        source: &mut HandleTable<SOURCE>,
        permit: ObjectRef,
        objects: &O,
        now: Deadline,
    ) -> Result<StartFact, KernelStatus> {
        let permit_slot = self.locate_permit(permit)?;
        match self.permits[permit_slot] {
            PermitSlot::Consumed { fact, .. } => return Ok(fact),
            PermitSlot::Aborted { .. } => return Err(KernelStatus::StalePermit),
            PermitSlot::Prepared { .. } => {}
            PermitSlot::Vacant { .. } | PermitSlot::Retired => unreachable!(),
        }
        let (issuer, launch, process, epoch) = match self.permits[permit_slot] {
            PermitSlot::Prepared {
                issuer,
                launch,
                process,
                lifecycle_epoch,
                ..
            } => (issuer, launch, process, lifecycle_epoch),
            _ => unreachable!("prepared permit still prepared"),
        };
        let process_slot = self.locate_process(process)?;
        let (generation, image) = match self.processes[process_slot] {
            ProcessSlot::Prepared {
                generation,
                lifecycle_epoch,
                image,
                permit: Some(found),
            } if lifecycle_epoch.0 == epoch.0 && found == permit => (generation, image),
            ProcessSlot::Prepared { .. } => return Err(KernelStatus::StalePermit),
            ProcessSlot::Live { fact, .. } => return Ok(fact),
            ProcessSlot::Draft { .. } => return Err(KernelStatus::InvalidDescriptor),
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                return Err(KernelStatus::ProcessExiting)
            }
            ProcessSlot::StartFailed { .. } => return Err(KernelStatus::StalePermit),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        };
        if image.abi_revision != KERNEL_ABI_REVISION {
            return Err(KernelStatus::AbiRevisionMismatch);
        }
        let thread_slot = self.locate_thread(image.thread)?;
        match self.threads[thread_slot] {
            ThreadSlot::Created { process: owner, .. } if owner == process => {}
            ThreadSlot::Ready { .. } => return Err(KernelStatus::AlreadyCompleted),
            ThreadSlot::Frozen { .. } => return Err(KernelStatus::ProcessExiting),
            _ => return Err(KernelStatus::StalePermit),
        }

        // AUTH-1 的 staging 收集把 count=0 当成“没有这次 operation”，空
        // InitialHandleTable 是合法 StartCommit，不能误报 StalePermit。
        if self.tables[process_slot].pending() != 0 {
            let mut published = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
            commit_initial_handles(
                source,
                &mut self.tables[process_slot],
                permit,
                &mut published,
                objects,
                now,
            )?;
        }

        let fact = StartFact {
            process,
            thread: image.thread,
            launch,
            lifecycle_epoch: epoch,
            grant_snapshot: image.grant_snapshot,
            address_space: image.address_space,
            issuer,
            context: BoundExecutionContext {
                user: image.context.user,
                workspace: image.context.workspace,
                package_instance: image.context.package_instance,
                process,
            },
            abi_revision: image.abi_revision,
        };
        self.threads[thread_slot] = ThreadSlot::Ready {
            generation: image.thread.generation,
            process,
        };
        self.processes[process_slot] = ProcessSlot::Live {
            generation,
            fact,
            ipc_reclaim_required: false,
        };
        self.permits[permit_slot] = PermitSlot::Consumed {
            generation: permit.generation,
            fact,
        };
        Ok(fact)
    }

    pub fn abort<O: ObjectAccess, const SOURCE: usize>(
        &mut self,
        source: &mut HandleTable<SOURCE>,
        process: ObjectRef,
        objects: &mut O,
    ) -> Result<usize, KernelStatus> {
        let slot = self.locate_process(process)?;
        match self.processes[slot] {
            ProcessSlot::Live { .. } => return Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::StartFailed { .. } => return Ok(0),
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                return Err(KernelStatus::ProcessExiting)
            }
            ProcessSlot::Draft {
                generation,
                lifecycle_epoch,
            } => {
                self.processes[slot] = ProcessSlot::StartFailed {
                    generation,
                    lifecycle_epoch,
                    launch: None,
                    grant_snapshot: None,
                    address_space: None,
                    context: None,
                    thread: None,
                };
                return Ok(0);
            }
            ProcessSlot::Prepared { .. } => {}
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
        let (generation, epoch, permit, launch, image) = match self.processes[slot] {
            ProcessSlot::Prepared {
                generation,
                lifecycle_epoch,
                image,
                permit,
            } => (
                generation,
                lifecycle_epoch,
                permit,
                permit.and_then(|item| self.launch_of(item)),
                image,
            ),
            _ => unreachable!("prepared process still prepared"),
        };
        let restored = if let Some(permit) = permit {
            if self.tables[slot].pending() == 0 {
                0
            } else {
                abort_initial_handles(source, &mut self.tables[slot], permit, objects)?
            }
        } else {
            0
        };
        self.processes[slot] = ProcessSlot::StartFailed {
            generation,
            lifecycle_epoch: epoch,
            launch,
            grant_snapshot: Some(image.grant_snapshot),
            address_space: Some(image.address_space),
            context: Some(image.context),
            thread: Some(image.thread),
        };
        if let Some(permit) = permit {
            if let Ok(permit_slot) = self.locate_permit(permit) {
                if let PermitSlot::Prepared {
                    generation,
                    launch,
                    process,
                    ..
                } = self.permits[permit_slot]
                {
                    self.permits[permit_slot] = PermitSlot::Aborted {
                        generation,
                        process,
                        launch,
                    };
                    self.recycle_permit_slot(permit_slot, generation);
                }
            }
        }
        Ok(restored)
    }

    pub fn process_lifecycle(&self, process: ObjectRef) -> Result<ProcessLifecycle, KernelStatus> {
        if self.completion_of(process).is_some() {
            return Ok(ProcessLifecycle::Completed);
        }
        match self.processes[self.locate_process(process)?] {
            ProcessSlot::Draft { .. } => Ok(ProcessLifecycle::Draft),
            ProcessSlot::Prepared { .. } => Ok(ProcessLifecycle::Prepared),
            ProcessSlot::Live { .. } => Ok(ProcessLifecycle::Live),
            ProcessSlot::StartFailed { .. } => Ok(ProcessLifecycle::StartFailed),
            ProcessSlot::ExitPending { .. } => Ok(ProcessLifecycle::ExitPending),
            ProcessSlot::Reclaiming { .. } => Ok(ProcessLifecycle::Reclaiming),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
    }

    pub fn thread_lifecycle(&self, thread: ObjectRef) -> Result<ThreadLifecycle, KernelStatus> {
        match self.threads[self.locate_thread(thread)?] {
            ThreadSlot::Created { .. } => Ok(ThreadLifecycle::Created),
            ThreadSlot::Ready { .. } => Ok(ThreadLifecycle::Ready),
            ThreadSlot::Frozen { .. } => Ok(ThreadLifecycle::Frozen),
            ThreadSlot::Vacant { .. } | ThreadSlot::Retired => unreachable!(),
        }
    }

    pub fn start_fact(&self, process: ObjectRef) -> Result<StartFact, KernelStatus> {
        match self.processes[self.locate_process(process)?] {
            ProcessSlot::Live { fact, .. } => Ok(fact),
            _ => Err(KernelStatus::InvalidHandle),
        }
    }

    pub fn sealed_caller(&self, process: ObjectRef) -> Result<SealedCaller, KernelStatus> {
        match self.process_lifecycle(process)? {
            ProcessLifecycle::Live => {
                let fact = self.start_fact(process)?;
                Ok(SealedCaller {
                    process,
                    user: fact.context.user,
                    workspace: fact.context.workspace,
                    package_instance: fact.context.package_instance,
                    grant_snapshot: fact.grant_snapshot,
                    issuer: fact.issuer,
                })
            }
            ProcessLifecycle::ExitPending | ProcessLifecycle::Reclaiming => {
                Err(KernelStatus::ProcessExiting)
            }
            ProcessLifecycle::Completed => Err(KernelStatus::StaleHandle),
            ProcessLifecycle::Draft
            | ProcessLifecycle::Prepared
            | ProcessLifecycle::StartFailed => Err(KernelStatus::OperationDenied),
        }
    }

    pub fn start_failed_launch(
        &self,
        process: ObjectRef,
    ) -> Result<Option<LaunchOperationId>, KernelStatus> {
        match self.processes[self.locate_process(process)?] {
            ProcessSlot::StartFailed { launch, .. } => Ok(launch),
            _ => Err(KernelStatus::InvalidHandle),
        }
    }

    pub fn handles(&self, process: ObjectRef) -> Result<&HandleTable<HANDLES>, KernelStatus> {
        let slot = self.locate_process(process)?;
        Ok(&self.tables[slot])
    }

    pub fn live_handles(
        &mut self,
        process: ObjectRef,
    ) -> Result<&mut HandleTable<HANDLES>, KernelStatus> {
        let slot = self.live_table_slot(process)?;
        Ok(&mut self.tables[slot])
    }

    fn live_table_slot(&self, process: ObjectRef) -> Result<usize, KernelStatus> {
        let slot = self.locate_process(process)?;
        match self.processes[slot] {
            ProcessSlot::Live { .. } => Ok(slot),
            ProcessSlot::Draft { .. } | ProcessSlot::Prepared { .. } => {
                Err(KernelStatus::OperationDenied)
            }
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                Err(KernelStatus::ProcessExiting)
            }
            ProcessSlot::StartFailed { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
    }

    /// 第一次作为 Endpoint provider 发布后调用。freeze 之后 PM 必须先完成
    /// `IpcAuthority::provider_died` 再记录 `ReclaimDomain::Ipc`；本方法不产生
    /// receipt，生产 `exit_process` 也不得代为记录。
    pub fn require_ipc_reclaim(&mut self, process: ObjectRef) -> Result<(), KernelStatus> {
        let slot = self.locate_process(process)?;
        match &mut self.processes[slot] {
            ProcessSlot::Live {
                ipc_reclaim_required,
                ..
            } => {
                *ipc_reclaim_required = true;
                Ok(())
            }
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                Err(KernelStatus::ProcessExiting)
            }
            ProcessSlot::Draft { .. }
            | ProcessSlot::Prepared { .. }
            | ProcessSlot::StartFailed { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
    }

    /// 两个 Live Process 的 handle table。InvokeStart 需要 caller/provider 两张表，
    /// 不能对同一 authority 连续 `live_handles`。
    pub fn live_tables_mut(
        &mut self,
        first: ObjectRef,
        second: ObjectRef,
    ) -> Result<(&mut HandleTable<HANDLES>, &mut HandleTable<HANDLES>), KernelStatus> {
        let first_slot = self.live_table_slot(first)?;
        let second_slot = self.live_table_slot(second)?;
        if first_slot == second_slot {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if first_slot < second_slot {
            let (left, right) = self.tables.split_at_mut(second_slot);
            Ok((&mut left[first_slot], &mut right[0]))
        } else {
            let (left, right) = self.tables.split_at_mut(first_slot);
            Ok((&mut right[0], &mut left[second_slot]))
        }
    }

    /// freeze 之后、finalize 之前供 IPC reclaim 清理 request reservation。
    pub fn reclaim_table(
        &mut self,
        process: ObjectRef,
    ) -> Result<&mut HandleTable<HANDLES>, KernelStatus> {
        let slot = self.locate_process(process)?;
        match self.processes[slot] {
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                Ok(&mut self.tables[slot])
            }
            ProcessSlot::Live { .. } => Err(KernelStatus::OperationDenied),
            ProcessSlot::Draft { .. }
            | ProcessSlot::Prepared { .. }
            | ProcessSlot::StartFailed { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
    }

    /// Live 之后的动态 attachment 安装。StartCommit 只关闭 Draft 初始窗口；
    /// 此后每次发布仍必须经过当前 lifecycle epoch。freeze 先提交则返回
    /// `ProcessExiting`，已安装项进入 TerminationFact snapshot。
    pub fn install_live(
        &mut self,
        process: ObjectRef,
        object: ObjectRef,
        grant: GrantCeiling,
    ) -> Result<RawHandle, KernelStatus> {
        self.live_handles(process)?.issue(object, grant)
    }

    pub fn declare_exit(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
    ) -> Result<TerminationFact, KernelStatus> {
        if let Some(completion) = self.completion_of(process) {
            return if completion.exit == exit {
                Ok(completion.termination)
            } else {
                Err(KernelStatus::AlreadyCompleted)
            };
        }
        let slot = self.locate_process(process)?;
        match self.processes[slot] {
            ProcessSlot::ExitPending { exit: record, .. }
            | ProcessSlot::Reclaiming { exit: record, .. } => {
                return if record.operation == exit {
                    Ok(record.termination)
                } else {
                    Err(KernelStatus::AlreadyCompleted)
                };
            }
            ProcessSlot::Draft { .. } | ProcessSlot::Prepared { .. } => {
                return Err(KernelStatus::StalePermit)
            }
            ProcessSlot::Live { .. } | ProcessSlot::StartFailed { .. } => {}
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
        if self.tables[slot].has_unpublished_staging() {
            return Err(KernelStatus::StalePermit);
        }
        let (generation, epoch, grant_snapshot, address_space, context, requires_ipc) =
            match self.processes[slot] {
                ProcessSlot::Live {
                    generation,
                    fact,
                    ipc_reclaim_required,
                } => {
                    if cause == TerminationCause::StartFailed {
                        return Err(KernelStatus::InvalidDescriptor);
                    }
                    (
                        generation,
                        fact.lifecycle_epoch,
                        Some(fact.grant_snapshot),
                        Some(fact.address_space),
                        Some(fact.context),
                        ipc_reclaim_required,
                    )
                }
                ProcessSlot::StartFailed {
                    generation,
                    lifecycle_epoch,
                    grant_snapshot,
                    address_space,
                    context,
                    ..
                } => {
                    if cause != TerminationCause::StartFailed {
                        return Err(KernelStatus::InvalidDescriptor);
                    }
                    (
                        generation,
                        lifecycle_epoch,
                        grant_snapshot,
                        address_space,
                        context.map(|item| BoundExecutionContext {
                            user: item.user,
                            workspace: item.workspace,
                            package_instance: item.package_instance,
                            process,
                        }),
                        false,
                    )
                }
                _ => unreachable!("exit source still live or start-failed"),
            };
        let mut attachments = [None; MAX_HANDLES_PER_PROCESS];
        let attachment_count = self.tables[slot].snapshot_attachments(&mut attachments);
        self.freeze_threads(process);
        let termination = TerminationFact {
            process,
            exit,
            cause,
            actor,
            status,
            lifecycle_epoch: epoch,
            grant_snapshot,
            address_space,
            context,
            attachment_count: attachment_count.min(MAX_HANDLES_PER_PROCESS) as u8,
            attachments,
        };
        self.processes[slot] = ProcessSlot::ExitPending {
            generation,
            exit: ExitRecord {
                operation: exit,
                termination,
                handle_receipt: false,
                address_space_receipt: false,
                ipc_receipt: false,
                requires_address_space: address_space.is_some(),
                requires_ipc,
            },
        };
        Ok(termination)
    }

    /// D90 freeze 与 WaitCore 同一提交点：先以 ProcessFrozen 终结该进程全部
    /// bound wait，且不把 Waiting Thread 放回 ready queue，再进入 ExitPending。
    pub fn declare_exit_with_waits<const WT: usize, const WS: usize, const WR: usize>(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
        waits: &mut WaitCore<WT, WS, WR>,
    ) -> Result<TerminationFact, KernelStatus> {
        let slot = self.locate_process(process)?;
        if self.tables[slot].has_unpublished_staging() {
            return Err(KernelStatus::StalePermit);
        }
        self.freeze_waiters(process, waits)?;
        self.declare_exit(process, exit, cause, actor, status)
    }

    /// finalize 前解开 exact Thread wait 绑定。未 bind 的 Thread 跳过。
    pub fn finalize_with_waits<
        O: ObjectAccess,
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        objects: &mut O,
        waits: &mut WaitCore<WT, WS, WR>,
    ) -> Result<FinalizedFact, KernelStatus> {
        self.unbind_waiters(process, waits)?;
        self.finalize(process, exit, objects)
    }

    pub fn freeze_waiters<const WT: usize, const WS: usize, const WR: usize>(
        &self,
        process: ObjectRef,
        waits: &mut WaitCore<WT, WS, WR>,
    ) -> Result<(), KernelStatus> {
        self.for_process_threads(process, |key| match waits.freeze_thread(key) {
            Ok(()) | Err(KernelStatus::StaleHandle) | Err(KernelStatus::InvalidHandle) => Ok(()),
            Err(error) => Err(error),
        })
    }

    pub fn unbind_waiters<const WT: usize, const WS: usize, const WR: usize>(
        &self,
        process: ObjectRef,
        waits: &mut WaitCore<WT, WS, WR>,
    ) -> Result<(), KernelStatus> {
        self.for_process_threads(process, |key| match waits.unbind_thread(key) {
            Ok(()) | Err(KernelStatus::StaleHandle) | Err(KernelStatus::InvalidHandle) => Ok(()),
            Err(error) => Err(error),
        })
    }

    pub fn begin_reclaim(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
    ) -> Result<(), KernelStatus> {
        if let Some(completion) = self.completion_of(process) {
            return if completion.exit == exit {
                Ok(())
            } else {
                Err(KernelStatus::AlreadyCompleted)
            };
        }
        let slot = self.locate_process(process)?;
        match self.processes[slot] {
            ProcessSlot::Reclaiming { exit: record, .. } if record.operation == exit => Ok(()),
            ProcessSlot::Reclaiming { .. } => Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::ExitPending {
                generation,
                exit: record,
            } if record.operation == exit => {
                self.processes[slot] = ProcessSlot::Reclaiming {
                    generation,
                    exit: record,
                };
                Ok(())
            }
            ProcessSlot::ExitPending { .. } => Err(KernelStatus::AlreadyCompleted),
            _ => Err(KernelStatus::StalePermit),
        }
    }

    pub fn record_reclaim_receipt(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        domain: ReclaimDomain,
    ) -> Result<(), KernelStatus> {
        if let Some(completion) = self.completion_of(process) {
            return if completion.exit == exit {
                Ok(())
            } else {
                Err(KernelStatus::AlreadyCompleted)
            };
        }
        let slot = self.locate_process(process)?;
        match &mut self.processes[slot] {
            ProcessSlot::Reclaiming { exit: record, .. } if record.operation == exit => {
                match domain {
                    ReclaimDomain::HandleTable => record.handle_receipt = true,
                    ReclaimDomain::AddressSpace => {
                        if !record.requires_address_space {
                            return Err(KernelStatus::InvalidDescriptor);
                        }
                        record.address_space_receipt = true;
                    }
                    ReclaimDomain::Ipc => {
                        if !record.requires_ipc {
                            return Err(KernelStatus::InvalidDescriptor);
                        }
                        record.ipc_receipt = true;
                    }
                }
                Ok(())
            }
            ProcessSlot::Reclaiming { .. } => Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::ExitPending { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Live { .. }
            | ProcessSlot::StartFailed { .. }
            | ProcessSlot::Draft { .. }
            | ProcessSlot::Prepared { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
    }

    pub fn finalize<O: ObjectAccess>(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        objects: &mut O,
    ) -> Result<FinalizedFact, KernelStatus> {
        if let Some(completion) = self.completion_of(process) {
            return if completion.exit == exit {
                Ok(completion.finalized)
            } else {
                Err(KernelStatus::AlreadyCompleted)
            };
        }
        let slot = self.locate_process(process)?;
        let (generation, record) = match self.processes[slot] {
            ProcessSlot::Reclaiming {
                generation,
                exit: record,
            } if record.operation == exit => (generation, record),
            ProcessSlot::Reclaiming { .. } => return Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::ExitPending { .. } => return Err(KernelStatus::StalePermit),
            _ => return Err(KernelStatus::StalePermit),
        };
        if !record.handle_receipt
            || (record.requires_address_space && !record.address_space_receipt)
            || (record.requires_ipc && !record.ipc_receipt)
        {
            return Err(KernelStatus::StalePermit);
        }
        let handles_closed = self.tables[slot].close_all(objects)?;
        let threads_released = self.release_threads(process);
        let finalized = FinalizedFact {
            process,
            exit,
            threads_released,
            handles_closed,
        };
        let completion = CompletionRecord {
            process,
            exit,
            termination: record.termination,
            finalized,
            handle_reclaimed: record.handle_receipt,
            address_space_reclaimed: record.address_space_receipt,
            ipc_reclaimed: record.ipc_receipt,
        };
        self.tombstones[slot] = SlotTombstone {
            generation,
            completion: Some(completion),
        };
        self.recycle_permits_of(process);
        self.processes[slot] = if generation == u32::MAX {
            ProcessSlot::Retired
        } else {
            ProcessSlot::Vacant {
                next_generation: generation + 1,
            }
        };
        Ok(finalized)
    }

    pub fn termination_fact(&self, process: ObjectRef) -> Result<TerminationFact, KernelStatus> {
        if let Some(completion) = self.completion_of(process) {
            return Ok(completion.termination);
        }
        match self.processes[self.locate_process(process)?] {
            ProcessSlot::ExitPending { exit, .. } | ProcessSlot::Reclaiming { exit, .. } => {
                Ok(exit.termination)
            }
            _ => Err(KernelStatus::InvalidHandle),
        }
    }

    pub fn completion_record(&self, process: ObjectRef) -> Result<CompletionRecord, KernelStatus> {
        self.completion_of(process)
            .ok_or(KernelStatus::InvalidHandle)
    }

    fn allocate_thread(&mut self, process: ObjectRef) -> Result<ObjectRef, KernelStatus> {
        let slot = self
            .threads
            .iter()
            .position(|item| matches!(item, ThreadSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.threads[slot] {
            ThreadSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected thread slot must be vacant"),
        };
        self.threads[slot] = ThreadSlot::Created {
            generation,
            process,
        };
        Ok(ObjectRef::new(HandleType::Thread, slot as u32, generation)
            .expect("thread generation must be non-zero"))
    }

    fn require_prepared_with_permit(
        &self,
        process: ObjectRef,
        permit: ObjectRef,
    ) -> Result<usize, KernelStatus> {
        let slot = self.locate_process(process)?;
        match self.processes[slot] {
            ProcessSlot::Prepared {
                permit: Some(found),
                ..
            } if found == permit => Ok(slot),
            ProcessSlot::Live { .. } => Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::Prepared { .. } | ProcessSlot::Draft { .. } => {
                Err(KernelStatus::StalePermit)
            }
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                Err(KernelStatus::ProcessExiting)
            }
            ProcessSlot::StartFailed { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
    }

    fn completion_of(&self, process: ObjectRef) -> Option<CompletionRecord> {
        if process.kind != HandleType::Process {
            return None;
        }
        let slot = process.slot as usize;
        if slot >= PROCESSES {
            return None;
        }
        let tomb = self.tombstones[slot];
        if tomb.generation == process.generation {
            tomb.completion
        } else {
            None
        }
    }

    fn for_process_threads(
        &self,
        process: ObjectRef,
        mut visit: impl FnMut(ThreadKey) -> Result<(), KernelStatus>,
    ) -> Result<(), KernelStatus> {
        for (slot, state) in self.threads.iter().enumerate() {
            let (generation, owner) = match *state {
                ThreadSlot::Created {
                    generation,
                    process: owner,
                }
                | ThreadSlot::Ready {
                    generation,
                    process: owner,
                }
                | ThreadSlot::Frozen {
                    generation,
                    process: owner,
                } => (generation, owner),
                ThreadSlot::Vacant { .. } | ThreadSlot::Retired => continue,
            };
            if owner != process {
                continue;
            }
            let key = ThreadKey::new(slot as u32, generation).ok_or(KernelStatus::InvalidHandle)?;
            visit(key)?;
        }
        Ok(())
    }

    fn freeze_threads(&mut self, process: ObjectRef) {
        for slot in &mut self.threads {
            match *slot {
                ThreadSlot::Created {
                    generation,
                    process: owner,
                }
                | ThreadSlot::Ready {
                    generation,
                    process: owner,
                } if owner == process => {
                    *slot = ThreadSlot::Frozen {
                        generation,
                        process,
                    };
                }
                _ => {}
            }
        }
    }

    fn release_threads(&mut self, process: ObjectRef) -> u8 {
        let mut released = 0u8;
        for slot in &mut self.threads {
            match *slot {
                ThreadSlot::Frozen {
                    generation,
                    process: owner,
                } if owner == process => {
                    *slot = if generation == u32::MAX {
                        ThreadSlot::Retired
                    } else {
                        ThreadSlot::Vacant {
                            next_generation: generation + 1,
                        }
                    };
                    released += 1;
                }
                _ => {}
            }
        }
        released
    }

    fn recycle_permits_of(&mut self, process: ObjectRef) {
        for slot in 0..PERMITS {
            match self.permits[slot] {
                PermitSlot::Consumed { generation, fact } if fact.process == process => {
                    self.recycle_permit_slot(slot, generation);
                }
                PermitSlot::Aborted {
                    generation,
                    process: owner,
                    ..
                } if owner == process => {
                    self.recycle_permit_slot(slot, generation);
                }
                _ => {}
            }
        }
    }

    fn recycle_permit_slot(&mut self, slot: usize, generation: u32) {
        self.permits[slot] = if generation == u32::MAX {
            PermitSlot::Retired
        } else {
            PermitSlot::Vacant {
                next_generation: generation + 1,
            }
        };
    }

    fn launch_of(&self, permit: ObjectRef) -> Option<LaunchOperationId> {
        let slot = self.locate_permit(permit).ok()?;
        match self.permits[slot] {
            PermitSlot::Prepared { launch, .. } | PermitSlot::Aborted { launch, .. } => {
                Some(launch)
            }
            PermitSlot::Consumed { fact, .. } => Some(fact.launch),
            PermitSlot::Vacant { .. } | PermitSlot::Retired => None,
        }
    }

    fn locate_process(&self, process: ObjectRef) -> Result<usize, KernelStatus> {
        locate_kind(process, HandleType::Process, PROCESSES)?;
        let slot = process.slot as usize;
        match self.processes[slot] {
            ProcessSlot::Vacant { next_generation: 1 } => Err(KernelStatus::InvalidHandle),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => Err(KernelStatus::StaleHandle),
            ProcessSlot::Draft { generation, .. }
            | ProcessSlot::Prepared { generation, .. }
            | ProcessSlot::Live { generation, .. }
            | ProcessSlot::StartFailed { generation, .. }
            | ProcessSlot::ExitPending { generation, .. }
            | ProcessSlot::Reclaiming { generation, .. }
                if generation == process.generation =>
            {
                Ok(slot)
            }
            _ => Err(KernelStatus::StaleHandle),
        }
    }

    fn locate_thread(&self, thread: ObjectRef) -> Result<usize, KernelStatus> {
        locate_kind(thread, HandleType::Thread, THREADS)?;
        let slot = thread.slot as usize;
        match self.threads[slot] {
            ThreadSlot::Vacant { next_generation: 1 } => Err(KernelStatus::InvalidHandle),
            ThreadSlot::Vacant { .. } | ThreadSlot::Retired => Err(KernelStatus::StaleHandle),
            ThreadSlot::Created { generation, .. }
            | ThreadSlot::Ready { generation, .. }
            | ThreadSlot::Frozen { generation, .. }
                if generation == thread.generation =>
            {
                Ok(slot)
            }
            _ => Err(KernelStatus::StaleHandle),
        }
    }

    fn locate_permit(&self, permit: ObjectRef) -> Result<usize, KernelStatus> {
        locate_kind(permit, HandleType::KernelPermit, PERMITS)?;
        let slot = permit.slot as usize;
        match self.permits[slot] {
            PermitSlot::Vacant { next_generation: 1 } => Err(KernelStatus::InvalidHandle),
            PermitSlot::Vacant { .. } | PermitSlot::Retired => Err(KernelStatus::StaleHandle),
            PermitSlot::Prepared { generation, .. }
            | PermitSlot::Consumed { generation, .. }
            | PermitSlot::Aborted { generation, .. }
                if generation == permit.generation =>
            {
                Ok(slot)
            }
            _ => Err(KernelStatus::StaleHandle),
        }
    }
}

fn process_ref(slot: u32, generation: u32) -> ObjectRef {
    ObjectRef::new(HandleType::Process, slot, generation)
        .expect("process generation must be non-zero")
}

fn locate_kind(object: ObjectRef, kind: HandleType, capacity: usize) -> Result<(), KernelStatus> {
    if object.kind != kind {
        return Err(KernelStatus::WrongHandleType);
    }
    if object.slot as usize >= capacity {
        return Err(KernelStatus::InvalidHandle);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wait::{WaitCommit, WaitCore, WaitStart};
    use security::{GrantBounds, GrantCeiling, RevocationStamp, Rights};
    use shared::kernel_abi::TransferMode;

    const READ: Rights = Rights::from_bits(1);
    const WRITE: Rights = Rights::from_bits(2);

    type Auth = StartCommitAuthority<2, 2, 2, 4>;

    struct FakeObjects {
        revocation: RevocationStamp,
        fail_retain: Option<ObjectRef>,
        retains: usize,
        releases: usize,
    }

    impl FakeObjects {
        fn new() -> Self {
            Self {
                revocation: RevocationStamp::new(11, 9),
                fail_retain: None,
                retains: 0,
                releases: 0,
            }
        }
    }

    impl ObjectAccess for FakeObjects {
        fn current_revocation(&self, _object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
            Ok(self.revocation)
        }

        fn buffer_len(&self, _object: ObjectRef) -> Result<usize, KernelStatus> {
            Err(KernelStatus::WrongHandleType)
        }

        fn read_buffer_exact(
            &self,
            _object: ObjectRef,
            _output: &mut [u8],
        ) -> Result<(), KernelStatus> {
            Err(KernelStatus::WrongHandleType)
        }

        fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
            if self.fail_retain == Some(object) {
                return Err(KernelStatus::ProviderDead);
            }
            self.retains += 1;
            Ok(())
        }

        fn release(&mut self, _object: ObjectRef) {
            self.releases += 1;
        }
    }

    fn epoch() -> LifecycleEpoch {
        LifecycleEpoch::new(3).unwrap()
    }

    fn context() -> ExecutionContext {
        ExecutionContext {
            user: UserId::new(10).unwrap(),
            workspace: WorkspaceId::new(20).unwrap(),
            package_instance: PackageInstanceId::new(30).unwrap(),
        }
    }

    fn snapshot() -> GrantSnapshotId {
        GrantSnapshotId::new(40).unwrap()
    }

    fn space() -> AddressSpaceId {
        AddressSpaceId::new(1, 2).unwrap()
    }

    fn launch() -> LaunchOperationId {
        LaunchOperationId::new(50).unwrap()
    }

    fn assembler() -> PermitIssuer {
        PermitIssuer::Assembler {
            assembly: AssemblyRevision::new(60).unwrap(),
        }
    }

    fn boot() -> PermitIssuer {
        PermitIssuer::BootServiceSet {
            generation: BootGenerationId::new(70).unwrap(),
        }
    }

    fn grant(rights: Rights, depth: u8) -> GrantCeiling {
        GrantCeiling::new(
            GrantBounds::new(rights, Deadline::new(100, 3), 64, depth),
            RevocationStamp::new(11, 9),
        )
    }

    fn bounds(rights: Rights, depth: u8) -> GrantBounds {
        GrantBounds::new(rights, Deadline::new(90, 3), 32, depth)
    }

    fn object(kind: HandleType, slot: u32, generation: u32) -> ObjectRef {
        ObjectRef::new(kind, slot, generation).unwrap()
    }

    fn prepared(auth: &mut Auth) -> (ObjectRef, ObjectRef, ObjectRef) {
        let process = auth.allocate_draft(epoch()).unwrap();
        let thread = auth
            .prepare(process, context(), snapshot(), space(), KERNEL_ABI_REVISION)
            .unwrap();
        let permit = auth.seal_permit(assembler(), launch(), process).unwrap();
        (process, thread, permit)
    }

    #[test]
    fn start_commit_publishes_five_objects_and_initial_handles_together() {
        let mut auth = Auth::new();
        let mut source: HandleTable<2> = HandleTable::new();
        let original = source
            .issue(
                object(HandleType::File, 7, 1),
                grant(Rights::from_bits(READ.bits() | WRITE.bits()), 1),
            )
            .unwrap();
        let (process, thread, permit) = prepared(&mut auth);
        let mut objects = FakeObjects::new();
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::Prepared)
        );
        assert_eq!(auth.thread_lifecycle(thread), Ok(ThreadLifecycle::Created));
        assert_eq!(auth.handles(process).unwrap().occupied(), 0);

        auth.prepare_handles(
            &mut source,
            process,
            permit,
            &[TransferRequest {
                source: original,
                mode: TransferMode::Move,
                requested: bounds(READ, 1),
            }],
            &mut objects,
        )
        .unwrap();
        assert_eq!(auth.handles(process).unwrap().occupied(), 0);
        assert_eq!(auth.handles(process).unwrap().pending(), 1);
        assert_eq!(
            source.resolve(original, HandleType::File, READ),
            Err(KernelStatus::OperationDenied)
        );

        let fact = auth
            .start_commit(&mut source, permit, &objects, Deadline::new(50, 3))
            .unwrap();
        assert_eq!(fact.process, process);
        assert_eq!(fact.thread, thread);
        assert_eq!(fact.launch, launch());
        assert_eq!(fact.grant_snapshot, snapshot());
        assert_eq!(fact.address_space, space());
        assert_eq!(fact.issuer, assembler());
        assert_eq!(fact.context.process, process);
        assert_eq!(fact.abi_revision, KERNEL_ABI_REVISION);
        assert_eq!(auth.process_lifecycle(process), Ok(ProcessLifecycle::Live));
        assert_eq!(auth.thread_lifecycle(thread), Ok(ThreadLifecycle::Ready));
        assert_eq!(auth.handles(process).unwrap().occupied(), 1);
        assert_eq!(auth.handles(process).unwrap().pending(), 0);
        assert_eq!(
            source.resolve(original, HandleType::File, READ),
            Err(KernelStatus::StaleHandle)
        );
        let live = auth.live_handles(process).unwrap();
        let published = RawHandle::new(0, 1, HandleType::File).unwrap();
        assert!(live.resolve(published, HandleType::File, READ).is_ok());
        assert_eq!(
            live.resolve(published, HandleType::File, WRITE),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn empty_handles_still_go_live() {
        let mut auth = Auth::new();
        let mut source: HandleTable<1> = HandleTable::new();
        let (process, thread, permit) = prepared(&mut auth);
        let objects = FakeObjects::new();
        let fact = auth
            .start_commit(&mut source, permit, &objects, Deadline::new(50, 3))
            .unwrap();
        assert_eq!(fact.thread, thread);
        assert_eq!(auth.process_lifecycle(process), Ok(ProcessLifecycle::Live));
        assert_eq!(auth.handles(process).unwrap().occupied(), 0);
        assert!(auth.handles(process).unwrap().is_quiescent());
    }

    #[test]
    fn abort_restores_move_and_does_not_reuse_process_slot() {
        let mut auth = Auth::new();
        let mut source: HandleTable<2> = HandleTable::new();
        let original = source
            .issue(object(HandleType::Directory, 9, 3), grant(READ, 1))
            .unwrap();
        let original_parts = original.decode().unwrap();
        let (process, thread, permit) = prepared(&mut auth);
        let mut objects = FakeObjects::new();
        auth.prepare_handles(
            &mut source,
            process,
            permit,
            &[TransferRequest {
                source: original,
                mode: TransferMode::Move,
                requested: bounds(READ, 1),
            }],
            &mut objects,
        )
        .unwrap();

        assert_eq!(auth.abort(&mut source, process, &mut objects), Ok(1));
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
        assert_eq!(auth.start_failed_launch(process), Ok(Some(launch())));
        assert_eq!(auth.thread_lifecycle(thread), Ok(ThreadLifecycle::Created));
        assert!(source
            .resolve(original, HandleType::Directory, READ)
            .is_ok());
        assert_eq!(original.decode().unwrap(), original_parts);
        assert_eq!(auth.handles(process).unwrap().occupied(), 0);
        assert_eq!(auth.handles(process).unwrap().pending(), 0);
        assert_eq!(auth.abort(&mut source, process, &mut objects), Ok(0));

        let second = auth.allocate_draft(epoch()).unwrap();
        assert_ne!(second.slot, process.slot);
        assert_eq!(
            auth.prepare(process, context(), snapshot(), space(), KERNEL_ABI_REVISION),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            auth.start_commit(&mut source, permit, &objects, Deadline::new(50, 3),),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn duplicate_commit_returns_original_start_fact() {
        let mut auth = Auth::new();
        let mut source: HandleTable<1> = HandleTable::new();
        let (process, _, permit) = prepared(&mut auth);
        let objects = FakeObjects::new();
        let first = auth
            .start_commit(&mut source, permit, &objects, Deadline::new(50, 3))
            .unwrap();
        let second = auth
            .start_commit(&mut source, permit, &objects, Deadline::new(50, 3))
            .unwrap();
        assert_eq!(first, second);
        assert_eq!(auth.start_fact(process), Ok(first));
        assert_eq!(
            auth.abort(&mut source, process, &mut FakeObjects::new()),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(auth.process_lifecycle(process), Ok(ProcessLifecycle::Live));
    }

    #[test]
    fn second_permit_for_same_epoch_is_rejected() {
        let mut auth = Auth::new();
        let (process, _, _) = prepared(&mut auth);
        assert_eq!(
            auth.seal_permit(boot(), LaunchOperationId::new(51).unwrap(), process),
            Err(KernelStatus::AlreadyCompleted)
        );
    }

    #[test]
    fn abi_mismatch_is_rejected_before_live() {
        let mut auth = Auth::new();
        let mut source: HandleTable<1> = HandleTable::new();
        let process = auth.allocate_draft(epoch()).unwrap();
        let thread = auth
            .prepare(process, context(), snapshot(), space(), 0)
            .unwrap();
        let permit = auth.seal_permit(assembler(), launch(), process).unwrap();
        let objects = FakeObjects::new();
        assert_eq!(
            auth.start_commit(&mut source, permit, &objects, Deadline::new(50, 3),),
            Err(KernelStatus::AbiRevisionMismatch)
        );
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::Prepared)
        );
        assert_eq!(auth.thread_lifecycle(thread), Ok(ThreadLifecycle::Created));
        assert!(auth.handles(process).unwrap().is_quiescent());
    }

    #[test]
    fn grant_recheck_failure_leaves_prepared_and_hidden_handles() {
        let mut auth = Auth::new();
        let mut source: HandleTable<1> = HandleTable::new();
        let delegated = source
            .issue(object(HandleType::Directory, 45, 1), grant(READ, 2))
            .unwrap();
        let (process, thread, permit) = prepared(&mut auth);
        let mut objects = FakeObjects::new();
        auth.prepare_handles(
            &mut source,
            process,
            permit,
            &[TransferRequest {
                source: delegated,
                mode: TransferMode::Delegate,
                requested: bounds(READ, 1),
            }],
            &mut objects,
        )
        .unwrap();
        objects.revocation = RevocationStamp::new(11, 10);
        assert_eq!(
            auth.start_commit(&mut source, permit, &objects, Deadline::new(50, 3),),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::Prepared)
        );
        assert_eq!(auth.thread_lifecycle(thread), Ok(ThreadLifecycle::Created));
        assert_eq!(auth.handles(process).unwrap().occupied(), 0);
        assert_eq!(auth.handles(process).unwrap().pending(), 1);
        assert!(source
            .resolve(delegated, HandleType::Directory, READ)
            .is_ok());
    }

    #[test]
    fn live_process_rejects_further_initial_handle_staging() {
        let mut auth = Auth::new();
        let mut source: HandleTable<2> = HandleTable::new();
        let extra = source
            .issue(object(HandleType::File, 1, 1), grant(READ, 1))
            .unwrap();
        let (process, _, permit) = prepared(&mut auth);
        let mut objects = FakeObjects::new();
        auth.start_commit(&mut source, permit, &objects, Deadline::new(50, 3))
            .unwrap();
        assert_eq!(
            auth.prepare_handles(
                &mut source,
                process,
                permit,
                &[TransferRequest {
                    source: extra,
                    mode: TransferMode::Move,
                    requested: bounds(READ, 1),
                }],
                &mut objects,
            ),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(source.occupied(), 1);
        assert_eq!(auth.handles(process).unwrap().occupied(), 0);
    }

    #[test]
    fn boot_issuer_is_recorded_and_cannot_be_rewritten_by_commit() {
        let mut auth = Auth::new();
        let mut source: HandleTable<1> = HandleTable::new();
        let process = auth.allocate_draft(epoch()).unwrap();
        auth.prepare(process, context(), snapshot(), space(), KERNEL_ABI_REVISION)
            .unwrap();
        let permit = auth.seal_permit(boot(), launch(), process).unwrap();
        let fact = auth
            .start_commit(
                &mut source,
                permit,
                &FakeObjects::new(),
                Deadline::new(50, 3),
            )
            .unwrap();
        assert_eq!(fact.issuer, boot());
        assert_eq!(auth.start_fact(process).unwrap().issuer, boot());
    }

    #[test]
    fn permit_cannot_commit_a_different_process() {
        let mut auth = Auth::new();
        let mut source: HandleTable<1> = HandleTable::new();
        let (first, _, permit) = prepared(&mut auth);
        let second = auth
            .allocate_draft(LifecycleEpoch::new(4).unwrap())
            .unwrap();
        auth.prepare(second, context(), snapshot(), space(), KERNEL_ABI_REVISION)
            .unwrap();
        let objects = FakeObjects::new();
        auth.start_commit(&mut source, permit, &objects, Deadline::new(50, 3))
            .unwrap();
        assert_eq!(auth.process_lifecycle(first), Ok(ProcessLifecycle::Live));
        assert_eq!(
            auth.process_lifecycle(second),
            Ok(ProcessLifecycle::Prepared)
        );
        assert_eq!(
            auth.thread_lifecycle(auth.start_fact(first).unwrap().thread)
                .unwrap(),
            ThreadLifecycle::Ready
        );
    }

    #[test]
    fn identity_and_address_space_tokens_reject_zero() {
        assert_eq!(UserId::new(0), None);
        assert_eq!(WorkspaceId::new(0), None);
        assert_eq!(PackageInstanceId::new(0), None);
        assert_eq!(GrantSnapshotId::new(0), None);
        assert_eq!(AddressSpaceId::new(0, 0), None);
        assert_eq!(LaunchOperationId::new(0), None);
        assert_eq!(LifecycleEpoch::new(0), None);
        assert_eq!(ExitOperationId::new(0), None);
    }

    fn exit_id() -> ExitOperationId {
        ExitOperationId::new(80).unwrap()
    }

    fn live_process(auth: &mut Auth) -> (ObjectRef, ObjectRef, HandleTable<2>) {
        let mut source: HandleTable<2> = HandleTable::new();
        let (process, thread, permit) = prepared(auth);
        auth.start_commit(
            &mut source,
            permit,
            &FakeObjects::new(),
            Deadline::new(50, 3),
        )
        .unwrap();
        (process, thread, source)
    }

    fn finish_reclaim(auth: &mut Auth, process: ObjectRef, exit: ExitOperationId) {
        auth.begin_reclaim(process, exit).unwrap();
        auth.record_reclaim_receipt(process, exit, ReclaimDomain::HandleTable)
            .unwrap();
        auth.record_reclaim_receipt(process, exit, ReclaimDomain::AddressSpace)
            .unwrap();
    }

    #[test]
    fn freeze_stops_threads_and_publishes_termination_fact() {
        let mut auth = Auth::new();
        let mut source: HandleTable<2> = HandleTable::new();
        let original = source
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let (process, thread, permit) = prepared(&mut auth);
        let mut objects = FakeObjects::new();
        auth.prepare_handles(
            &mut source,
            process,
            permit,
            &[TransferRequest {
                source: original,
                mode: TransferMode::Move,
                requested: bounds(READ, 1),
            }],
            &mut objects,
        )
        .unwrap();
        auth.start_commit(&mut source, permit, &objects, Deadline::new(50, 3))
            .unwrap();

        let fact = auth
            .declare_exit(
                process,
                exit_id(),
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                11,
            )
            .unwrap();
        assert_eq!(fact.status, 11);
        assert_eq!(fact.cause, TerminationCause::ExitDeclared);
        assert_eq!(fact.attachment_count, 1);
        assert_eq!(fact.attachments[0], Some(object(HandleType::File, 7, 1)));
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(auth.thread_lifecycle(thread), Ok(ThreadLifecycle::Frozen));
        assert_eq!(
            auth.live_handles(process).err(),
            Some(KernelStatus::ProcessExiting)
        );
        assert_eq!(
            auth.declare_exit(
                process,
                exit_id(),
                TerminationCause::Killed,
                TerminationActor::Kernel,
                99,
            ),
            Ok(fact)
        );
        assert_eq!(
            auth.declare_exit(
                process,
                ExitOperationId::new(81).unwrap(),
                TerminationCause::Killed,
                TerminationActor::Kernel,
                99,
            ),
            Err(KernelStatus::AlreadyCompleted)
        );
    }

    #[test]
    fn unpublished_staging_blocks_freeze() {
        let mut auth = Auth::new();
        let mut source: HandleTable<2> = HandleTable::new();
        let original = source
            .issue(object(HandleType::File, 8, 1), grant(READ, 1))
            .unwrap();
        let (process, _, permit) = prepared(&mut auth);
        let mut objects = FakeObjects::new();
        auth.prepare_handles(
            &mut source,
            process,
            permit,
            &[TransferRequest {
                source: original,
                mode: TransferMode::Move,
                requested: bounds(READ, 1),
            }],
            &mut objects,
        )
        .unwrap();
        assert_eq!(
            auth.declare_exit(
                process,
                exit_id(),
                TerminationCause::StartFailed,
                TerminationActor::Kernel,
                0,
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::Prepared)
        );
    }

    #[test]
    fn finalize_requires_receipts_then_reuses_slot_with_new_generation() {
        let mut auth = Auth::new();
        let (process, thread, source) = live_process(&mut auth);
        let mut objects = FakeObjects::new();
        let termination = auth
            .declare_exit(
                process,
                exit_id(),
                TerminationCause::Fault,
                TerminationActor::Kernel,
                1,
            )
            .unwrap();
        assert_eq!(
            auth.finalize(process, exit_id(), &mut objects),
            Err(KernelStatus::StalePermit)
        );
        auth.begin_reclaim(process, exit_id()).unwrap();
        auth.record_reclaim_receipt(process, exit_id(), ReclaimDomain::HandleTable)
            .unwrap();
        assert_eq!(
            auth.finalize(process, exit_id(), &mut objects),
            Err(KernelStatus::StalePermit)
        );
        finish_reclaim(&mut auth, process, exit_id());
        let finalized = auth.finalize(process, exit_id(), &mut objects).unwrap();
        assert_eq!(finalized.threads_released, 1);
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::Completed)
        );
        assert_eq!(
            auth.thread_lifecycle(thread),
            Err(KernelStatus::StaleHandle)
        );
        let completion = auth.completion_record(process).unwrap();
        assert_eq!(completion.termination, termination);
        assert_eq!(completion.finalized, finalized);
        assert_eq!(
            auth.finalize(process, exit_id(), &mut objects),
            Ok(finalized)
        );

        let again = auth.allocate_draft(epoch()).unwrap();
        assert_eq!(again.slot, process.slot);
        assert_ne!(again.generation, process.generation);
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::Completed)
        );
        assert_eq!(auth.process_lifecycle(again), Ok(ProcessLifecycle::Draft));
        let _ = source;
    }

    #[test]
    fn ipc_reclaim_receipt_is_required_only_after_provider_is_marked() {
        let mut auth = Auth::new();
        let (process, _, _) = live_process(&mut auth);
        auth.require_ipc_reclaim(process).unwrap();
        auth.require_ipc_reclaim(process).unwrap();
        auth.declare_exit(
            process,
            exit_id(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        assert_eq!(
            auth.require_ipc_reclaim(process),
            Err(KernelStatus::ProcessExiting)
        );
        assert_eq!(auth.reclaim_table(process).unwrap().occupied(), 0);
        auth.begin_reclaim(process, exit_id()).unwrap();
        auth.record_reclaim_receipt(process, exit_id(), ReclaimDomain::HandleTable)
            .unwrap();
        auth.record_reclaim_receipt(process, exit_id(), ReclaimDomain::AddressSpace)
            .unwrap();
        assert_eq!(
            auth.finalize(process, exit_id(), &mut FakeObjects::new()),
            Err(KernelStatus::StalePermit)
        );
        auth.record_reclaim_receipt(process, exit_id(), ReclaimDomain::Ipc)
            .unwrap();
        let finalized = auth
            .finalize(process, exit_id(), &mut FakeObjects::new())
            .unwrap();
        let completion = auth.completion_record(process).unwrap();
        assert_eq!(completion.finalized, finalized);
        assert!(completion.ipc_reclaimed);
        assert!(completion.handle_reclaimed);
        assert!(completion.address_space_reclaimed);
    }

    #[test]
    fn unmarked_process_rejects_an_ipc_receipt() {
        let mut auth = Auth::new();
        let (process, _, _) = live_process(&mut auth);
        auth.declare_exit(
            process,
            exit_id(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        auth.begin_reclaim(process, exit_id()).unwrap();
        assert_eq!(
            auth.record_reclaim_receipt(process, exit_id(), ReclaimDomain::Ipc),
            Err(KernelStatus::InvalidDescriptor)
        );
        finish_reclaim(&mut auth, process, exit_id());
        let completion = auth
            .finalize(process, exit_id(), &mut FakeObjects::new())
            .unwrap();
        assert!(!auth.completion_record(process).unwrap().ipc_reclaimed);
        let _ = completion;
    }

    #[test]
    fn freeze_detaches_waiting_thread_without_returning_it_to_ready() {
        let mut auth = Auth::new();
        let (process, thread, _) = live_process(&mut auth);
        let mut waits = WaitCore::<2, 4, 4>::new();
        let key = ThreadKey::new(thread.slot, thread.generation).unwrap();
        waits.bind_thread(key).unwrap();
        let WaitStart::Prepared(wait) = waits
            .prepare_wait(key, &[], Deadline::new(100, 3), Deadline::new(1, 3))
            .unwrap()
        else {
            panic!("sleep-until must register")
        };
        assert_eq!(
            waits.commit_wait(wait, Deadline::new(2, 3)),
            Ok(WaitCommit::Waiting)
        );
        auth.declare_exit_with_waits(
            process,
            exit_id(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
            &mut waits,
        )
        .unwrap();
        assert_eq!(
            waits.take_result(wait).unwrap().status,
            KernelStatus::ProcessExiting
        );
        assert_eq!(auth.thread_lifecycle(thread), Ok(ThreadLifecycle::Frozen));
        finish_reclaim(&mut auth, process, exit_id());
        auth.finalize_with_waits(process, exit_id(), &mut FakeObjects::new(), &mut waits)
            .unwrap();
    }

    #[test]
    fn start_failed_uses_the_same_d90_path() {
        let mut auth = Auth::new();
        let mut source: HandleTable<1> = HandleTable::new();
        let process = auth.allocate_draft(epoch()).unwrap();
        auth.abort(&mut source, process, &mut FakeObjects::new())
            .unwrap();
        let fact = auth
            .declare_exit(
                process,
                exit_id(),
                TerminationCause::StartFailed,
                TerminationActor::Kernel,
                0,
            )
            .unwrap();
        assert_eq!(fact.cause, TerminationCause::StartFailed);
        assert_eq!(fact.address_space, None);
        auth.begin_reclaim(process, exit_id()).unwrap();
        auth.record_reclaim_receipt(process, exit_id(), ReclaimDomain::HandleTable)
            .unwrap();
        assert_eq!(
            auth.record_reclaim_receipt(process, exit_id(), ReclaimDomain::AddressSpace),
            Err(KernelStatus::InvalidDescriptor)
        );
        let finalized = auth
            .finalize(process, exit_id(), &mut FakeObjects::new())
            .unwrap();
        assert_eq!(finalized.threads_released, 0);
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::Completed)
        );
    }

    #[test]
    fn freeze_closes_the_live_attachment_gate() {
        let mut auth = Auth::new();
        let (process, _, _source) = live_process(&mut auth);
        auth.declare_exit(
            process,
            exit_id(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        assert_eq!(
            auth.prepare(process, context(), snapshot(), space(), KERNEL_ABI_REVISION),
            Err(KernelStatus::ProcessExiting)
        );
        assert_eq!(
            auth.seal_permit(assembler(), launch(), process),
            Err(KernelStatus::ProcessExiting)
        );
        assert_eq!(
            auth.install_live(process, object(HandleType::File, 1, 1), grant(READ, 0)),
            Err(KernelStatus::ProcessExiting)
        );
    }

    #[test]
    fn live_install_wins_the_freeze_race_and_enters_the_snapshot() {
        let mut auth = Auth::new();
        let (process, _, _) = live_process(&mut auth);
        let attached = object(HandleType::File, 19, 4);
        let handle = auth
            .install_live(process, attached, grant(READ, 0))
            .unwrap();
        assert!(auth
            .handles(process)
            .unwrap()
            .resolve(handle, HandleType::File, READ)
            .is_ok());
        let fact = auth
            .declare_exit(
                process,
                exit_id(),
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
            )
            .unwrap();
        assert_eq!(fact.attachment_count, 1);
        assert_eq!(fact.attachments[0], Some(attached));
    }

    #[test]
    fn permit_slots_recycle_across_completed_generations() {
        let mut auth = StartCommitAuthority::<1, 1, 1, 1>::new();
        let mut source: HandleTable<1> = HandleTable::new();
        for cycle in 0..3 {
            let process = auth.allocate_draft(epoch()).unwrap();
            auth.prepare(process, context(), snapshot(), space(), KERNEL_ABI_REVISION)
                .unwrap();
            let permit = auth.seal_permit(assembler(), launch(), process).unwrap();
            auth.start_commit(
                &mut source,
                permit,
                &FakeObjects::new(),
                Deadline::new(50, 3),
            )
            .unwrap();
            let exit = ExitOperationId::new(90 + cycle).unwrap();
            auth.declare_exit(
                process,
                exit,
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
            )
            .unwrap();
            auth.begin_reclaim(process, exit).unwrap();
            auth.record_reclaim_receipt(process, exit, ReclaimDomain::HandleTable)
                .unwrap();
            auth.record_reclaim_receipt(process, exit, ReclaimDomain::AddressSpace)
                .unwrap();
            auth.finalize(process, exit, &mut FakeObjects::new())
                .unwrap();
        }
    }

    #[test]
    fn sealed_caller_comes_from_startcommit_and_rejects_payload_guesses() {
        let mut auth = Auth::new();
        let (process, _, _) = live_process(&mut auth);
        let sealed = auth.sealed_caller(process).unwrap();
        assert_eq!(sealed.process, process);
        assert_eq!(sealed.user, context().user);
        assert_eq!(sealed.workspace, context().workspace);
        assert_eq!(sealed.package_instance, context().package_instance);
        assert_eq!(sealed.grant_snapshot, snapshot());
        assert_eq!(sealed.issuer, assembler());
        assert_eq!(
            auth.sealed_caller(object(HandleType::Process, 9, 1)),
            Err(KernelStatus::InvalidHandle)
        );

        let prepared_only = auth.allocate_draft(epoch()).unwrap();
        auth.prepare(
            prepared_only,
            context(),
            snapshot(),
            space(),
            KERNEL_ABI_REVISION,
        )
        .unwrap();
        assert_eq!(
            auth.sealed_caller(prepared_only),
            Err(KernelStatus::OperationDenied)
        );

        auth.declare_exit(
            process,
            exit_id(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        assert_eq!(
            auth.sealed_caller(process),
            Err(KernelStatus::ProcessExiting)
        );
    }
}
