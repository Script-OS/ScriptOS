//! D113 启动事务：`LaunchAuthority → StartPrepare → StartPermit →
//! StartStageHandles → StartCommit → Process Live + Thread Ready → D90
//! freeze/reclaim/finalize` 的 host-testable 提交点。
//!
//! wire 唯一权威是 `docs/interfaces/kernel-abi/native-abi-v5.1.md` §4.3；本模块
//! 只实现其状态机，不重写 wire。StartPrepare 原子完成 AddressSpace
//! `sealed-unbound -> DraftBound`、分配 Draft Process/Thread、seal StartPermit
//! 并安装 a1=ProcessHandle / a2=StartPermit 到 caller table；StartCommit 拆成
//! `start_commit_preflight`（fallible：所有可失败步骤在任何 mutation 前完成，
//! 含 production reservation 校验、staged grant 重查、布局五查、digest 计算、
//! 序列号溢出检查；定位有效 permit 后的失效 = terminal abort）与
//! `commit_start`（infallible，不返回 `Result`：HandleTable 发布、Process
//! `Prepared -> Live`、Thread `Created -> Ready`、permit `Consumed`、StartFact
//! 在唯一线性化点一次完成，无中间可观察态）。ExecutionSubject/WorkspaceId/issuer
//! class/authority generation 一律从 target LaunchAuthority 派生。
//!
//! Process/Thread 真值只经 [`ProcessPublicationAccess`] 事务接口提交，进程
//! capability 只经 [`ProcessHandleTableAccess`] 访问：host fixture 与 production
//! 都只有一张进程本地 HandleTable，启动 staging、运行时调用和 D90 snapshot/
//! finalize 共享该真值，不存在需要同步的 authority shadow table。production 实现
//! （proc.rs `ProductionProcessPublication`，真实 PROCESSES/THREADS statics +
//! 私有 reservation 表）共用同一套 preflight/commit 接口；StartPrepare 经
//! `reserve_launch_slots` 预留唯一真实槽；abort 只撤下 reservation token，
//! StartFailed 槽保持占用到 D90 finalize 统一回收。
//!
//! C1 阶段 AddressSpace 的正式铸造入口仍是 `#[cfg(test)]` fixture（production
//! 铸造源是 C3 的 MM 服务），但 MM-1 起机制侧已升级为真实 4KiB Sv39 页表：
//! `Vacant/Reclaimed -> Building -> InitialLayoutSealed -> DraftBound -> Live
//! -> Frozen -> Reclaimed` 完整状态机、Building 期按 MappingRecord 逐 4KiB
//! map/unmap/protect、seal 后初始 mapping mutation 结构化拒绝、guard 区永久
//! 不可映射；页表页池/ASID/抽象帧由 authority 私有 `vm::VmCore` 持有
//! （AddressSpace 不进 ObjectAuthority）。formal 0/1/2 trap、production
//! Process/Thread publication、satp/entry/SP/TLS 与 current-execution D90 已接线；
//! production LaunchAuthority/BootGeneration/MM page authority/pager 输入仍待 C3–C6。
//! legacy create/exit 路径冻结保留到 C7，不新增新旧翻译桥。D90
//! freeze/reclaim/finalize 是同一 authority 的下一提交点，但不让 legacy
//! `exit_process` 代签 formal receipt；freeze 可同时终结该进程的 WaitCore waiter。

use core::{marker::PhantomData, mem::MaybeUninit};

use crate::boot_generation_ledger::BootRootStartPlan;
use crate::buffer::{
    BulkBufferBinding, BulkBufferCustodyPhase, BulkBufferMappingPublicationReceipt,
    BulkBufferMappingReturnReceipt, PreparedBulkBufferCustody, PreparedBulkBufferPublication,
    PreparedBulkBufferReturn,
};
use crate::capability::{
    commit_abort_initial_handles, commit_boot_initial_handles, dispatch_cap_invoke,
    for_each_staged_grant, map_grant_use_error, pin_boot_staged_start_permits,
    preflight_abort_boot_initial_handles, preflight_abort_initial_handles,
    preflight_boot_initial_handles, preflight_initial_handles, prepare_initial_handles_at,
    publish_boot_initial_handles, publish_initial_handles, read_invocation_descriptor,
    read_invocation_descriptor_variable, take_aborted_boot_initial_handles, HandleTable,
    HandleTableSnapshotId, ObjectAccess, ObjectRef, PreparedBootInitialHandle, TransferRequest,
    BUFFER_READ, BUFFER_READ_WRITE, MAX_HANDLES_PER_PROCESS,
};
use crate::device::{
    DeviceActivationPrincipal, DeviceAttachmentId, DeviceAttachmentKind, DeviceMappingId,
    DeviceObjectAccess, DeviceReclaimAccess, DriverDeviceReclaimReceipt,
};
use crate::fault::{
    reclaim_teardown_key_from_seed, PagerBinding, PreparedResidentBulkPublication,
    PreparedResidentBulkReturn, ResidentDetachDispositionKind, ResidentDetachFact,
    ResidentDetachOutcome, ResidentPageAuthority, ResidentReclaimAttachmentObservation,
    ResidentReclaimPageObservation, ResidentReclaimSite, ResidentScrubRequest,
    ScrubbedResidentReceipt,
};
use crate::ipc_core::{
    IpcAuthority, IpcReclaimReceipt, PreparedCallerInvocation, ReplyCommit, ReplyRequest,
};
use crate::objects::{BootMonotonicClockAccess, BulkBufferLocalWindowAccess, ObjectAuthority};
use crate::vm;
use crate::wait::{ThreadKey, WaitCore, WakeBatch};
use security::{Deadline, GrantBounds, GrantCeiling, RevocationStamp, Rights};
use shared::boot_root::MAX_INITIAL_HANDLE_ENTRIES;
use shared::kernel_abi::{
    AbsoluteDeadline, CapInvokeRequest, CurrentExecutionRequest, ExecutionClass, HandleType,
    InvokeMode, KernelStatus, MemoryControlDeviceLayoutObservation, MemoryControlDeviceLayoutPhase,
    ProcessBootContextObservation, RawHandle, TransferMode, TrapResultWords,
    VirtualLayoutReservationId, BUFFER_OPERATION_DESCRIBE_LOCAL_WINDOW, CLOCK_OPERATION_NOW,
    CLOCK_RIGHT_READ_NOW, KERNEL_ABI_REVISION,
    LAUNCH_AUTHORITY_OPERATION_START_PREPARE as OP_START_PREPARE, MAX_HANDLE_ATTACHMENTS,
    META_OPERATION_CLOSE, PROCESS_CONTROL_BUFFER_MAX_BYTES,
    PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT, PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT,
    START_PERMIT_OPERATION_COMMIT as OP_START_COMMIT,
    START_PERMIT_OPERATION_STAGE_HANDLES as OP_START_STAGE_HANDLES,
};
use shared::memory_security::MemorySecurityClass;
use shared::startup_abi::{
    STARTUP_ABI_REVISION, STARTUP_DATA_HEADER_BYTES, STARTUP_DATA_MAX_BYTES,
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

    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// BootServiceSet 中 generation-local 的稳定角色。它不是 PID、package id 或路径。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootRoleId(u64);

impl RootRoleId {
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

/// 内核密封的执行主体。Boot root 不得借用/保留一个 UserId；它的身份只在
/// exact BootGeneration + RootRole 内成立。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionSubject {
    User(UserId),
    BootRoot {
        generation: BootGenerationId,
        role: RootRoleId,
    },
}

/// 页计费归属。它由 MappingRecord 固定，不从当前 fault origin 临时推导，
/// 避免 handle transfer/share 把资源账单洗到另一身份。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChargeOwner {
    pub subject: ExecutionSubject,
    pub workspace: WorkspaceId,
    pub package_instance: PackageInstanceId,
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

    pub const fn raw(self) -> u64 {
        self.0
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

    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// LaunchAuthority 的世代。每次 scope 重签/撤销递增；permit 保存快照，
/// StartCommit 重查世代一致后才允许发布。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuthorityGeneration(u64);

impl AuthorityGeneration {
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

/// workspace 身份与其世代。StartPrepare 的 WorkspaceId 一律从此派生。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspaceGeneration {
    pub workspace: WorkspaceId,
    pub generation: u32,
}

/// entry/TLS/stack 的布局记录 id（非 ABI wire 类型）。stack reservation
/// 是 `MappingRecord::DownwardStack`（或 BootWired 的 fully-mapped Stack record）
/// 的语义，不再维护一套与 MappingId 数值相同却没有独立权威的裸编号。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MappingId(u64);

/// IDs below this boundary belong to ordinary SYSTEM MM mappings. Runtime layout projections
/// derive their MappingId from the exact VirtualLayoutReservationId and therefore occupy the
/// disjoint upper domain beginning at generation 1 / slot 0.
pub const ORDINARY_MAPPING_ID_LIMIT_EXCLUSIVE: u64 = 1u64 << 32;

impl MappingId {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 || raw >= ORDINARY_MAPPING_ID_LIMIT_EXCLUSIVE {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub(crate) const fn from_runtime_layout(reservation: VirtualLayoutReservationId) -> Self {
        // VirtualLayoutReservationId rejects generation zero, so its raw form is always in the
        // upper MappingId domain. Keeping the derivation exact removes a second allocator and
        // makes lost-success replay reconstruct the same provider MappingRecord identity.
        assert!(reservation.raw() >= ORDINARY_MAPPING_ID_LIMIT_EXCLUSIVE);
        Self(reservation.raw())
    }
}

/// AddressSpace 的 generation 身份。它不暴露 `gva`/`gpa`/`hpa`；PTE 机制
/// 只能经该对象所属的 lifecycle/MM gate 变更。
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
    pub subject: ExecutionSubject,
    pub workspace: WorkspaceGeneration,
    pub package_instance: PackageInstanceId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermitIssuer {
    Assembler { assembly: AssemblyRevision },
    BootServiceSet { generation: BootGenerationId },
}

/// LaunchAuthority 的 issuer class。StartPermit 的 issuer 一律从此派生：
/// Assembler 用 StartPrepare word2 的 assembly_revision_id，BootServiceSet 用
/// boot scope 的 generation。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssuerClass {
    Assembler,
    BootServiceSet,
}

/// LaunchAuthority 的不可变授权 scope。全部由 authority 持有者铸造；
/// wire 不接受调用者自报身份。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaunchAuthorityScope {
    pub issuer: IssuerClass,
    pub subject: ExecutionSubject,
    pub workspace: WorkspaceGeneration,
    /// 允许的 ABI revision；必须与 `KERNEL_ABI_REVISION` 完全一致。
    pub abi_revision: u32,
    pub execution_class: ExecutionClass,
    pub deadline: AbsoluteDeadline,
    /// 有界 draft budget：并发未 finalize 的 launch 上限（finalize 归还）。
    pub draft_budget: u32,
    /// 有界 resource budget：全部 outstanding draft 的累计 staged handle 上限。
    pub resource_budget: u32,
}

impl LaunchAuthorityScope {
    pub const fn is_well_formed(&self) -> bool {
        self.abi_revision == KERNEL_ABI_REVISION
            && self.workspace.generation != 0
            && self.deadline.is_well_formed()
            // 拒绝以 ExecutionClass::None 启动 Ready Thread。
            && matches!(self.execution_class, ExecutionClass::NativeRv64Integer)
            && match (self.issuer, self.subject) {
                (IssuerClass::Assembler, ExecutionSubject::User(_))
                | (IssuerClass::BootServiceSet, ExecutionSubject::BootRoot { .. }) => true,
                _ => false,
            }
    }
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

    pub const fn raw(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminationCause {
    ExitDeclared,
    StartFailed,
    InitializationFailed,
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminationFact {
    pub process: ObjectRef,
    pub exit: ExitOperationId,
    pub cause: TerminationCause,
    pub actor: TerminationActor,
    pub status: u64,
    pub lifecycle_epoch: LifecycleEpoch,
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
    pub device_reclaimed: bool,
}

/// One bounded D90 IPC reclaim step. Provider Endpoint closure and each Invocation terminal are
/// deliberately separate retry points: a single Process may own multiple bulk calls that cannot
/// simultaneously hold the same AddressSpace mutation lease. This is kernel-local progress, not
/// a wire status or a second lifecycle authority.
#[must_use = "D90 IPC reclaim wakes and completion must be consumed"]
pub(crate) struct D90IpcReclaimProgress<const THREADS: usize> {
    pub(crate) invalidated_endpoints: usize,
    pub(crate) terminalized_invocations: usize,
    pub(crate) drained_invocations: usize,
    pub(crate) wakes: WakeBatch<THREADS>,
    pub(crate) complete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundExecutionContext {
    pub subject: ExecutionSubject,
    pub workspace: WorkspaceGeneration,
    pub package_instance: PackageInstanceId,
    pub process: ObjectRef,
}

/// 内核盖章的调用主体。只能从 Live StartCommit 观察，不能由 payload 自报。
/// InitialGrantDigest 只进 StartFact 审计，不进入调用者身份（不做运行时授权
/// 判断）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SealedCaller {
    pub process: ObjectRef,
    pub subject: ExecutionSubject,
    pub workspace: WorkspaceGeneration,
    pub package_instance: PackageInstanceId,
    pub issuer: PermitIssuer,
}

/// IPC/dispatch 查询当前 Process 的可信身份。实现必须拒绝非 Live 和伪造 Process
/// ObjectRef；不得从 handle payload 或 well-known 槽位补填字段。
pub trait CallerIdentityAccess {
    fn sealed_caller(&self, process: ObjectRef) -> Result<SealedCaller, KernelStatus>;
}

/// StartFact：StartCommit 线性化点的审计事实。`initial_grant_digest` 是
/// domain-separated BLAKE3-256 的初始 grant digest（审计 only），
/// `initial_layout_seal_digest` 是该启动绑定的 InitialLayoutSeal digest
/// （StartPrepare 从 AS seal 记录取得；AddressSpace 回收复用后审计仍可恢复
/// 当时的 exact layout seal，对齐 startup-and-exit.md §2.18.3 第 5 步），
/// `start_commit_sequence` 是成功 commit 的单调序号（wire a2）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartFact {
    pub process: ObjectRef,
    pub thread: ObjectRef,
    pub launch: LaunchOperationId,
    pub lifecycle_epoch: LifecycleEpoch,
    pub initial_grant_digest: InitialGrantDigest,
    pub initial_layout_seal_digest: [u8; 32],
    pub address_space: AddressSpaceId,
    pub issuer: PermitIssuer,
    pub context: BoundExecutionContext,
    pub abi_revision: u32,
    pub start_commit_sequence: u64,
}

/// Production scheduler publication 对当前执行上下文的只读投影。
///
/// 这不是 capability，也不接受 Native wire 输入。lifecycle authority 只会经
/// [`ProcessPublicationAccess::current_execution`] 取得它，再反查自己的
/// Process/Thread/AddressSpace 真值；一个伪造的 projection 本身不能绕过这些核对。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CurrentExecutionProjection {
    process: ObjectRef,
    thread: ObjectRef,
    address_space_satp: usize,
}

impl CurrentExecutionProjection {
    /// 仅供可信 scheduler publication 实现构造。该值只是 observed fact，真正的
    /// authorization 仍由 lifecycle authority 对 Live slots/root/ASID 重查。
    pub const fn from_scheduler_publication(
        process: ObjectRef,
        thread: ObjectRef,
        address_space_satp: usize,
    ) -> Option<Self> {
        if !matches!(process.kind, HandleType::Process)
            || !matches!(thread.kind, HandleType::Thread)
            || address_space_satp == 0
        {
            None
        } else {
            Some(Self {
                process,
                thread,
                address_space_satp,
            })
        }
    }
}

/// Stronger scheduler publication required by cross-AddressSpace mutation. It binds the current
/// execution tuple and exact nonzero virtual hart in one observation; reading a route ceiling or
/// a hart number separately is insufficient. This is kernel-local and cannot be decoded from the
/// Native ABI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CurrentHartExecutionProjection {
    execution: CurrentExecutionProjection,
    virtual_hart: u8,
}

impl CurrentHartExecutionProjection {
    pub(crate) const fn from_scheduler_publication(
        execution: CurrentExecutionProjection,
        virtual_hart: u8,
    ) -> Option<Self> {
        if virtual_hart == 0 || virtual_hart >= 64 {
            None
        } else {
            Some(Self {
                execution,
                virtual_hart,
            })
        }
    }
}

/// 一次 immediate user-range 访问需要的方向。它是 kernel-local policy，不是
/// Native ABI enum，也不会被编码进 handle 或持久格式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurrentUserAccess {
    Read,
    Write,
}

/// [`CurrentUserRangePermit`] 对单个 4KiB leaf 固定的 exact fact。它不暴露
/// 任何物理地址；调用完成后不得保存为另一套 mapping ledger。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CurrentUserPageFact {
    mapping: MappingId,
    mapping_generation: u32,
    resident: vm::ResidentPageId,
    permissions: vm::PagePerms,
}

impl CurrentUserPageFact {
    pub const fn mapping(&self) -> MappingId {
        self.mapping
    }

    pub const fn mapping_generation(&self) -> u32 {
        self.mapping_generation
    }

    pub const fn resident(&self) -> vm::ResidentPageId {
        self.resident
    }

    pub const fn permissions(&self) -> vm::PagePerms {
        self.permissions
    }
}

/// current AddressSpace 中一次 bounded immediate copy 的 effect-free 线性证明。
///
/// 该值故意不实现 `Clone`/`Copy`。lifetime 借用 lifecycle authority，使安全
/// 代码在 permit 存活期间不能调用 map/unmap/protect/freeze/reclaim。production
/// 仍须让 scheduler publication、Process tables 与该 borrow 共用同一 runtime gate；
/// 未来 SMP 由同一显式锁维持这项约束。
#[must_use = "current user range must be copied before the lifecycle gate is released"]
pub struct CurrentUserRangePermit<'authority> {
    process: ObjectRef,
    thread: ObjectRef,
    lifecycle_epoch: LifecycleEpoch,
    address_space: AddressSpaceId,
    address_space_satp: usize,
    local_va: u64,
    bytes: usize,
    access: CurrentUserAccess,
    pages: [Option<CurrentUserPageFact>; 2],
    page_count: usize,
    _authority: PhantomData<&'authority ()>,
}

impl CurrentUserRangePermit<'_> {
    pub const fn process(&self) -> ObjectRef {
        self.process
    }

    pub const fn thread(&self) -> ObjectRef {
        self.thread
    }

    pub const fn lifecycle_epoch(&self) -> LifecycleEpoch {
        self.lifecycle_epoch
    }

    pub const fn address_space(&self) -> AddressSpaceId {
        self.address_space
    }

    pub const fn address_space_satp(&self) -> usize {
        self.address_space_satp
    }

    pub const fn local_va(&self) -> u64 {
        self.local_va
    }

    pub const fn bytes(&self) -> usize {
        self.bytes
    }

    pub const fn access(&self) -> CurrentUserAccess {
        self.access
    }

    pub const fn page_count(&self) -> usize {
        self.page_count
    }

    pub fn page(&self, index: usize) -> Option<CurrentUserPageFact> {
        self.pages.get(index).copied().flatten()
    }
}

/// StartFact 审计字段：domain-separated BLAKE3-256 的初始 grant digest。
/// 只进 StartFact，不成为 handle、不做运行时授权判断。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitialGrantDigest([u8; 32]);

impl InitialGrantDigest {
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

#[derive(Clone, Copy)]
struct PreparedImage {
    context: ExecutionContext,
    plan: InitialThreadPlan,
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
    device_receipt: bool,
    requires_address_space: bool,
    requires_ipc: bool,
    requires_device: bool,
}

/// Effect-free VM-only D130 reclaim seed minted only from an exact `ProcessSlot::Reclaiming`
/// record. This is not yet the final reclaim token: the resident attachment multiset and retained
/// owner proof must still be bound before lifecycle can treat the result as a complete D130 plan.
/// The seed is move-only, kernel-local and cannot be reconstructed from raw ids or serialized
/// state.
#[must_use = "prepared address-space reclaim must be consumed in the same lifecycle decision"]
pub(crate) struct PreparedAddressSpaceReclaimVmSeed {
    process: ObjectRef,
    exit: ExitOperationId,
    lifecycle_epoch: LifecycleEpoch,
    address_space: AddressSpaceId,
    asid: u16,
    root: vm::TableRef,
    initial_layout_seal_digest: [u8; 32],
    resident_vm_leaf_digest: [u8; 32],
    resident_vm_leaf_count: u32,
}

impl PreparedAddressSpaceReclaimVmSeed {
    pub(crate) const fn process(&self) -> ObjectRef {
        self.process
    }

    pub(crate) const fn exit(&self) -> ExitOperationId {
        self.exit
    }

    pub(crate) const fn lifecycle_epoch(&self) -> LifecycleEpoch {
        self.lifecycle_epoch
    }

    pub(crate) const fn address_space(&self) -> AddressSpaceId {
        self.address_space
    }

    pub(crate) const fn asid(&self) -> u16 {
        self.asid
    }

    pub(crate) const fn root(&self) -> vm::TableRef {
        self.root
    }

    pub(crate) const fn initial_layout_seal_digest(&self) -> [u8; 32] {
        self.initial_layout_seal_digest
    }

    pub(crate) const fn resident_vm_leaf_digest(&self) -> [u8; 32] {
        self.resident_vm_leaf_digest
    }

    pub(crate) const fn resident_vm_leaf_count(&self) -> u32 {
        self.resident_vm_leaf_count
    }

    #[cfg(test)]
    pub(crate) fn synthetic_for_resident_tests(
        process: ObjectRef,
        exit: ExitOperationId,
        lifecycle_epoch: LifecycleEpoch,
        address_space: AddressSpaceId,
        root: vm::TableRef,
    ) -> Self {
        Self {
            process,
            exit,
            lifecycle_epoch,
            address_space,
            asid: 1,
            root,
            initial_layout_seal_digest: [0x5a; 32],
            resident_vm_leaf_digest: [0x33; 32],
            resident_vm_leaf_count: 1,
        }
    }
}

/// Effect-free D130 detach plan for the currently closed zero-reference subset. It is minted only
/// after lifecycle/VM leaves and concrete resident attachments have been proven equal in both
/// directions. This is not an AddressSpace reclaim receipt: no PTE, attachment, backing, root or
/// ASID has changed yet. Retained-shared pages remain fail-closed until the foreign-owner proof is
/// added to the same prepare gate.
#[must_use = "prepared address-space reclaim must be consumed by the same mutation gate"]
pub(crate) struct PreparedAddressSpaceReclaim {
    seed: PreparedAddressSpaceReclaimVmSeed,
    page_set_digest: [u8; 32],
    prepare_digest: [u8; 32],
    leaf_count: u32,
    unique_page_count: u32,
    scrub_page_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AddressSpaceReclaimIdentity {
    teardown_key: crate::fault::ResidentTeardownKey,
    address_space: AddressSpaceId,
    asid: u16,
    root: vm::TableRef,
    root_gpa: u64,
    process: ObjectRef,
    exit: ExitOperationId,
    lifecycle_epoch: LifecycleEpoch,
    initial_layout_seal_digest: [u8; 32],
    page_set_digest: [u8; 32],
    prepare_digest: [u8; 32],
    leaf_count: u32,
    unique_page_count: u32,
    scrub_page_count: u32,
}

impl AddressSpaceReclaimIdentity {
    fn matches_termination(
        self,
        process: ObjectRef,
        exit: ExitOperationId,
        termination: TerminationFact,
    ) -> bool {
        self.process == process
            && self.exit == exit
            && self.lifecycle_epoch == termination.lifecycle_epoch
            && termination.process == process
            && termination.exit == exit
            && termination.address_space == Some(self.address_space)
            && self.teardown_key.process() == process
            && self.teardown_key.exit_operation() == exit
            && self.teardown_key.lifecycle_epoch() == self.lifecycle_epoch
            && self.teardown_key.address_space() == self.address_space
    }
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
    /// BootRootMaterializer 在任何 resident/page 发布前占住的真实槽。该状态没有
    /// ProcessHandle，也不能被普通 lifecycle 查询或启动路径使用。
    BootReserved {
        generation: u32,
        boot_generation: BootGenerationId,
        role: RootRoleId,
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
        device_reclaim_required: bool,
    },
    StartFailed {
        generation: u32,
        lifecycle_epoch: LifecycleEpoch,
        launch: Option<LaunchOperationId>,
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
    Vacant {
        next_generation: u32,
    },
    BootReserved {
        generation: u32,
        process: ObjectRef,
        boot_generation: BootGenerationId,
        role: RootRoleId,
    },
    Created {
        generation: u32,
        process: ObjectRef,
        execution_class: ExecutionClass,
    },
    Ready {
        generation: u32,
        process: ObjectRef,
        execution_class: ExecutionClass,
    },
    Frozen {
        generation: u32,
        process: ObjectRef,
        execution_class: ExecutionClass,
    },
    Retired,
}

impl ThreadSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// C1 的 sealed AddressSpace 布局固定上限（实现参数，不属于 Native ABI）。
pub const MAX_LAYOUT_MAPPINGS: usize = 8;

/// 一个 kernel authority 同时跟踪的 post-start SYSTEM MM runtime layout
/// reservations。Device MMIO 与普通 MM-backed Buffer 必须共享这一 slot/generation
/// 名字空间；它是 BootGeneration 联合核算的机制 ceiling，不进入 Native ABI。
pub const PRODUCTION_RUNTIME_LAYOUT_RESERVATIONS: usize =
    shared::system_boot::MM_RUNTIME_LAYOUT_MAX_RESERVATIONS;
/// 单次 Device MMIO 原子映射事务可覆盖的 4KiB 页数。当前值覆盖 QEMU virtio
/// 的单页 window；扩大 profile 必须同时核算页表 attachment、HiveBase aperture
/// 与 trap 栈预算。
pub const MAX_DEVICE_MAPPING_PAGES: usize = 16;
/// 单个 ordinary MM-backed Buffer view 的有界 4KiB 页数。它是 M1
/// resource profile，不是 Native ABI 长度上限。
pub const MAX_BULK_BUFFER_MAPPING_PAGES: usize = 16;

/// MM backing 对象的 exact identity。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemoryObjectId {
    pub slot: u32,
    pub generation: u32,
}

impl MemoryObjectId {
    pub const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { slot, generation })
        }
    }
}

/// MM 权威铸造的 security-scope identity；它与 workspace identity 分离。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SecurityScopeId(u64);

impl SecurityScopeId {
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
#[repr(u8)]
pub enum MappingObjectKind {
    Anonymous = 0,
    Stack = 1,
    SealedPackage = 2,
    FileRevision = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum PageShareMode {
    Private = 0,
    ReadBorrowed = 1,
    WriteTransferred = 2,
}

/// MappingRecord 固定的对象/安全域 binding；运行期 KernelMappingView 只是
/// 它的派生执行视图，不是第二份策略权威。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MappingObjectBinding {
    pub object: MemoryObjectId,
    pub object_page_base: u64,
    pub kind: MappingObjectKind,
    pub share: PageShareMode,
    pub security_scope: SecurityScopeId,
    pub workspace: WorkspaceId,
    pub security_class: MemorySecurityClass,
}

/// MappingRecord 的 PTE population contract。初始布局只允许 `FullyMapped` 或
/// `DownwardStack`；`CustodyLatent` 只允许 SYSTEM MM 的 runtime bulk composite
/// 使用，并明确表示 provisioning 时没有 provider PTE。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MappingPopulation {
    FullyMapped,
    /// 整段 GVA 被 stack reservation 占用，但 seal 时只映射高地址端非空
    /// committed range；其余页由 PAGER-2 从 frontier 向低地址逐页增长。
    DownwardStack {
        committed_size: u64,
    },
    /// provider 区间已经被 runtime layout ledger 保留，但只有 exact Endpoint
    /// Invocation custody 才能临时安装 PTE。它不能进入 InitialLayoutSeal。
    CustodyLatent,
}

/// 单个布局 mapping record。MM-1 起记录在 Building 期驱动真实 4KiB PTE
/// 安装，seal 后与 PTE 一起冻结（记录↔PTE 一致性是 invariant）；完整
/// MappingRecord 语义（backing/commitment/pager）由 MM-2 接入。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MappingRecord {
    pub id: MappingId,
    pub generation: u32,
    pub binding: MappingObjectBinding,
    /// 初始页与后续 fault 页必须沿用的计费身份；production charge plan 负责
    /// 授权这项选择，seal digest 负责固定选择。
    pub charge_owner: ChargeOwner,
    pub read: bool,
    pub write: bool,
    pub execute: bool,
    pub content_sealed: bool,
    pub base: u64,
    pub size: u64,
    pub population: MappingPopulation,
    /// SP/entry 对齐要求；0 = 无对齐约束。
    pub alignment: u64,
    /// 低/高地址两侧的永久 guard；0 = 该侧无 guard。Thread stack 必须
    /// 两侧都至少一页，普通 mapping 通常均为 0。
    pub guard_low_size: u64,
    pub guard_high_size: u64,
}

/// PTE release 的最小可信定位键。page authority 以 resident identity + exact
/// AddressSpace generation/GVA 查回自己保存的 MappingId/epoch/ChargeOwner；D90
/// 不需要、也不允许从外部重报这些 claims。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResidentReleaseSite {
    pub page: vm::ResidentPageId,
    pub address_space: AddressSpaceId,
    pub gva: u64,
}

/// AddressSpace 拆除与 backing/page authority 的 release gate。初始 attach 只能走
/// prepared mapping + ResidentPageAuthority + VM leaf 的正式 composite，不通过 trait
/// adapter 重新引入 slice immediate-commit。release 必须携带 exact AS generation/GVA。
pub trait ResidentPageLifecycle {
    fn preflight_release(&self, site: ResidentReleaseSite) -> Result<(), KernelStatus>;
    fn commit_release(&mut self, site: ResidentReleaseSite);
}

#[cfg(test)]
#[derive(Default)]
struct TestResidentPageLifecycle;

#[cfg(test)]
impl ResidentPageLifecycle for TestResidentPageLifecycle {
    fn preflight_release(&self, _site: ResidentReleaseSite) -> Result<(), KernelStatus> {
        Ok(())
    }

    fn commit_release(&mut self, _site: ResidentReleaseSite) {}
}

#[cfg(test)]
struct NoReleaseDuringExit;

#[cfg(test)]
impl ObjectAccess for NoReleaseDuringExit {
    fn current_revocation(&self, _object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        Err(KernelStatus::WrongHandleType)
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

    fn retain(&mut self, _object: ObjectRef) -> Result<(), KernelStatus> {
        panic!("exit fixture must provide an explicit object gate before retaining")
    }

    fn release(&mut self, _object: ObjectRef) {
        panic!("exit fixture must provide an explicit object gate before releasing")
    }
}

/// sealed AddressSpace 的初始分页模式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InitialPagerMode {
    /// PM/MM 等 BootServiceSet root 的 pager-exempt 初始闭包。该标记不授予
    /// resident page；boot generation ledger 必须在进入 seal 前已经逐页持有。
    BootWired {
        generation: BootGenerationId,
        role: RootRoleId,
    },
    /// 普通进程以及 MM Ready 后激活的动态 paging 绑定。
    ServicePager(PagerBinding),
}

impl InitialPagerMode {
    fn is_well_formed_for(self, address_space: AddressSpaceId) -> bool {
        match self {
            Self::BootWired { .. } => true,
            Self::ServicePager(binding) => {
                binding.is_well_formed() && binding.address_space == address_space
            }
        }
    }

    #[cfg(test)]
    fn bind_fixture_address_space(&mut self, address_space: AddressSpaceId) {
        if let Self::ServicePager(binding) = self {
            binding.address_space = address_space;
        }
    }
}

/// SYSTEM MM 启动导入窗口在不可变初始布局中的独立 transport projection。
///
/// 这不是 [`MappingRecord`]，也不授予普通 MemoryObject、fault、DMA 或运行期
/// 映射权。窗口只能属于 exact BootWired root；页面权限固定为 RO+NX，映射长度
/// 由 `exact_bytes` 向上取整得到。`transfer_digest` 绑定预启动即可确定的 canonical
/// memory substrate stream；StartFact/InitialHandleTable/handoff object 等晚于布局 seal
/// 才形成的事实由独立 window authority 在 StartCommit 时追加绑定，不能被预猜进这里。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootImportWindowProjection {
    pub(crate) generation: BootGenerationId,
    pub(crate) role: RootRoleId,
    pub(crate) gva: u64,
    pub(crate) exact_bytes: u64,
    pub(crate) schema_revision: u32,
    pub(crate) source_lease_epoch: u64,
    pub(crate) source_seal_epoch: u64,
    pub(crate) transfer_digest: [u8; 32],
}

impl BootImportWindowProjection {
    pub const fn generation(self) -> BootGenerationId {
        self.generation
    }

    pub const fn role(self) -> RootRoleId {
        self.role
    }

    pub const fn gva(self) -> u64 {
        self.gva
    }

    pub const fn exact_bytes(self) -> u64 {
        self.exact_bytes
    }

    pub const fn schema_revision(self) -> u32 {
        self.schema_revision
    }

    pub const fn source_lease_epoch(self) -> u64 {
        self.source_lease_epoch
    }

    pub const fn source_seal_epoch(self) -> u64 {
        self.source_seal_epoch
    }

    pub const fn transfer_digest(self) -> [u8; 32] {
        self.transfer_digest
    }

    pub fn mapped_bytes(self) -> Option<u64> {
        self.exact_bytes
            .checked_add(vm::PAGE_SIZE - 1)
            .map(|rounded| rounded & !(vm::PAGE_SIZE - 1))
    }

    fn validate_for(
        self,
        pager: InitialPagerMode,
        mappings: &[Option<MappingRecord>; MAX_LAYOUT_MAPPINGS],
    ) -> Result<(), KernelStatus> {
        if pager
            != (InitialPagerMode::BootWired {
                generation: self.generation,
                role: self.role,
            })
            || self.gva & (vm::PAGE_SIZE - 1) != 0
            || !vm::is_canonical_va(self.gva)
            || self.exact_bytes == 0
            || self.schema_revision == 0
            || self.source_lease_epoch == 0
            || self.source_seal_epoch == 0
            || self.transfer_digest.iter().all(|byte| *byte == 0)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mapped_bytes = self
            .mapped_bytes()
            .filter(|bytes| *bytes != 0)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        validate_boot_import_window_range(self.gva, mapped_bytes, mappings)
    }
}

/// InitialLayoutSeal：sealed AddressSpace 固定的不可变布局事实。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitialLayoutSeal {
    pub generation: u64,
    pub launch_operation: LaunchOperationId,
    pub assembly_revision: AssemblyRevision,
    /// kernel 对已安装 MappingRecord 集合重算的 canonical digest。C3 接入
    /// NativeLoadPlan 后以独立字段进入完整 seal digest，不能混入本字段冒充。
    pub mapping_set_digest: [u8; 32],
    /// assembler 的 ordinary launch 使用 exact SYSTEM MM binding；BootServiceSet
    /// root 使用 exact generation/role 的 BootWired。seal 事实安装，StartCommit
    /// 重查一致；应用不可替换。
    pub pager: InitialPagerMode,
    pub startup_abi_revision: u16,
    pub startup_mapping: Option<MappingId>,
    pub startup_data_offset: u32,
    pub startup_data_bytes: u32,
    pub env_mapping: Option<MappingId>,
    /// 仅 SYSTEM MM BootWired root 可存在的临时 RO+NX transport projection。
    /// canonical MappingSet/被导入 registry 明确排除它；完整 seal digest 独立绑定。
    pub boot_import_window: Option<BootImportWindowProjection>,
    /// 本 AddressSpace 唯一、generation-qualified 的用户虚拟布局窗口。初始
    /// MappingRecord（含 guard）与 SYSTEM MM 后续投影的动态布局都必须完全位于
    /// 该范围；它不是 mapping，也不预留一套独立的 device aperture。
    pub layout_window_start: u64,
    pub layout_window_end: u64,
    /// 当前 mapping generation；所有 record 的 generation 必须等于它。
    pub layout_generation: u32,
    pub entropy_quality: u32,
}

/// sealed-unbound AddressSpace 的 C1 布局快照。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SealedLayout {
    pub seal: InitialLayoutSeal,
    pub mappings: [Option<MappingRecord>; MAX_LAYOUT_MAPPINGS],
    /// 机械 PTE 生命周期，不属于 immutable seal 内容。Ready 或 typed teardown
    /// 完成 exact unmap+fence 后变为 false，seal 仍保留历史 projection。
    boot_import_window_open: bool,
}

/// StartPermit 内部保存的初始线程计划（StartPrepare 机械核对后的快照）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitialThreadPlan {
    pub entry: MappingId,
    pub entry_offset: u64,
    pub stack: MappingId,
    pub initial_sp_offset: u64,
    pub tls: Option<MappingId>,
    pub tls_offset: u64,
    pub execution_class: ExecutionClass,
    /// InitialLayoutSeal generation/digest 快照；Commit 重查一致。
    pub layout_seal_generation: u64,
    pub layout_seal_digest: [u8; 32],
    /// pager mode 快照（StartPrepare 从 seal 复制；Commit 重查与 bound
    /// AddressSpace 的 seal 事实完全一致）。
    pub pager: InitialPagerMode,
}

/// StartPrepare 的 11-word descriptor 解码结果（wire §4.3）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartPrepareDescriptor {
    pub package_instance: PackageInstanceId,
    pub launch_operation: LaunchOperationId,
    pub assembly_revision: AssemblyRevision,
    pub abi_revision: u32,
    pub execution_class: ExecutionClass,
    pub entry: MappingId,
    pub entry_offset: u64,
    pub stack: MappingId,
    pub initial_sp_offset: u64,
    pub tls: Option<MappingId>,
    pub tls_offset: u64,
}

/// StartPrepare 成功后安装到 caller table 的两个 handle（wire a1/a2）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreparedLaunch {
    pub process: RawHandle,
    pub permit: RawHandle,
}

/// StartCommit 的 Process/Thread 发布边界（内部事务接口，preflight/commit
/// 两段式）。
///
/// host fixture = [`StartCommitAuthority`] 自身（自带 slot/tables——host 上
/// authority 槽即唯一真值）；production = proc.rs 的真实
/// PROCESSES/THREADS statics + 私有 reservation 表。两个 impl 使用同一套
/// 接口：`reserve_launch_slots` 在 StartPrepare 预留唯一真实槽（commit 前
/// 校验 exact generation，旧 generation 的 reservation 不得提交），
/// `preflight_commit` 在 commit 前做最后校验，`commit_*` 不可失败发布，
/// `release_launch_slots` 在 abort 撤下 token，真实 StartFailed 槽由 finalize
/// 回收；production formal trap 使用同一接口，BootGeneration/MM 输入未就绪时
/// 不会凭旧 PID/镜像补造启动事实。
pub trait ProcessPublicationAccess {
    /// StartPrepare 预留唯一真实 Process/Thread 槽（kernel 私有 reservation，
    /// 不做 handle、不进 wire）。失败 = StartPrepare 原子失败，不留部分预留。
    fn reserve_launch_slots(
        &mut self,
        process: ObjectRef,
        thread: ObjectRef,
    ) -> Result<(), KernelStatus>;

    /// StartCommit preflight：校验 reservation exact generation 与槽状态
    /// （mutation 前，可失败）。
    fn preflight_commit(
        &mut self,
        process: ObjectRef,
        thread: ObjectRef,
    ) -> Result<(), KernelStatus>;

    /// 不可失败：Thread `Created -> Ready`，绑定 process 与 execution class，
    /// 并携带初始执行状态（entry VA / 初始 SP / 可选 TLS TP）。调用前必须通过
    /// [`Self::preflight_commit`]。
    fn commit_thread_ready(&mut self, publication: InitialThreadPublication);

    /// 不可失败：Process 发布为 Live（绑定 identity/AddressSpace/Thread，
    /// wire 第 3-4 步）。调用前必须通过 [`Self::preflight_commit`]。
    fn commit_process_live(&mut self, publication: ProcessPublication);

    /// 当前 scheduler publication 的 exact Running Thread/Live Process/satp。
    /// host/no-scheduler fixture 返回 `None`；production 实现必须从自己的只读
    /// current projections 派生，不能接受 trap payload 或调用者自报 identity。
    fn current_execution(&self) -> Option<CurrentExecutionProjection>;

    /// Strong current execution fact used only by cross-AddressSpace mutation. Legacy and
    /// no-scheduler publications must return `None`; a schedulable-hart ceiling by itself is not
    /// evidence that this trap is executing on one member.
    fn current_hart_execution(&self) -> Option<CurrentHartExecutionProjection>;

    /// 不可失败：abort 撤下 exact production reservation token（幂等），但
    /// StartFailed 的真实 Process/Thread 槽仍保持 Reserved 到 D90 finalize；
    /// Live finalize 时 reservation 已由 commit 消费。
    fn release_launch_slots(&mut self, process: ObjectRef, thread: ObjectRef);

    /// Boot capacity abort 的只读半段。只验证 exact reservation、Reserved 槽与
    /// quiescent InitialHandleTable；不得要求 StartCommit 才需要的 WaitCore bind 容量。
    fn preflight_abort_reserved_launch_slots(
        &mut self,
        process: ObjectRef,
        thread: ObjectRef,
    ) -> Result<(), KernelStatus>;

    /// Boot capacity abort：调用前已对 exact reservation 做完整 preflight，提交时同时
    /// 撤下 reservation 并把尚未进入 Prepared/StartFailed 的 production 槽恢复为 Vacant。
    /// 普通 launch abort 不得调用本入口，仍由 D90 finalize 回收 StartFailed 槽。
    fn abort_reserved_launch_slots(&mut self, process: ObjectRef, thread: ObjectRef);

    /// D90 exit 面：freeze 时把真值表的该 Process 全部 Thread 同步为
    /// Frozen（与 authority 槽一致；exit 后不得被调度器选中）。不可失败；
    /// Process 槽保持占用（finalize 前不复用）。
    fn freeze_process_threads(&mut self, process: ObjectRef);

    /// D90 receipts 全部闭合后的最终发布：回收真实 Process/Thread 槽。
    /// HandleTable、AddressSpace 与 WaitCore 已由 authority 在调用前清空/解绑；
    /// 实现只能机械推进 exact generation，不得代替 PM 伪造 receipt。
    fn finalize_process_slots(&mut self, process: ObjectRef);
}

/// Process-local capability 的唯一存储边界。调用方必须先经 lifecycle 状态和
/// generation 定位 Process；本 trait 只按已验证 slot 暴露同一张表。启动 staging、
/// formal trap、IPC 与 D90 都不得另存 shadow/copy。
pub trait ProcessHandleTableAccess<const HANDLES: usize> {
    fn handles(&self, process_slot: usize) -> &HandleTable<HANDLES>;
    fn handles_mut(&mut self, process_slot: usize) -> &mut HandleTable<HANDLES>;

    fn handle_pair_mut(
        &mut self,
        first_slot: usize,
        second_slot: usize,
    ) -> (&mut HandleTable<HANDLES>, &mut HandleTable<HANDLES>);
}

/// [`ProcessPublicationAccess::commit_thread_ready`] 的载荷。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitialThreadPublication {
    pub process: ObjectRef,
    pub thread: ObjectRef,
    pub execution_class: ExecutionClass,
    pub entry_va: u64,
    pub initial_sp: u64,
    /// Native RISC-V `tp` (x4)；无 PT_TLS 时为 None，发布器必须置 0。
    pub tls_tp: Option<u64>,
    /// EntryContract v1.1: `a0/a1/a2`。revision 只占 a2 low 32；high 32 必须为 0。
    pub startup_data_va: u64,
    pub startup_data_bytes: u32,
    pub startup_abi_revision: u16,
}

/// [`ProcessPublicationAccess::commit_process_live`] 的载荷：StartFact
/// （审计/身份/AddressSpace 绑定）。C2 接入真实 AddressSpace 后，生产实现经
/// fact.address_space 取得 satp/映射事实。`address_space_satp` 是 preflight
/// 捕获的 Sv39 编码（C2-B）：生产发布器把它写入 Process 真值，host 占位忽略。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessPublication {
    pub fact: StartFact,
    pub address_space_satp: usize,
}

/// host fixture 的 Process 发布器。scheduler projection 是 no-op，但 capability
/// table 不是占位：它是 fixture 中唯一的 Process-local 真值，语义与 production
/// `Process.handles` 完全同构。
pub struct NoopPublication<const PROCESSES: usize = 2, const HANDLES: usize = 4> {
    tables: [HandleTable<HANDLES>; PROCESSES],
}

impl<const PROCESSES: usize, const HANDLES: usize> NoopPublication<PROCESSES, HANDLES> {
    pub fn new() -> Self {
        Self {
            tables: core::array::from_fn(|_| HandleTable::new()),
        }
    }
}

impl<const PROCESSES: usize, const HANDLES: usize> Default for NoopPublication<PROCESSES, HANDLES> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const PROCESSES: usize, const HANDLES: usize> ProcessHandleTableAccess<HANDLES>
    for NoopPublication<PROCESSES, HANDLES>
{
    fn handles(&self, process_slot: usize) -> &HandleTable<HANDLES> {
        &self.tables[process_slot]
    }

    fn handles_mut(&mut self, process_slot: usize) -> &mut HandleTable<HANDLES> {
        &mut self.tables[process_slot]
    }

    fn handle_pair_mut(
        &mut self,
        first_slot: usize,
        second_slot: usize,
    ) -> (&mut HandleTable<HANDLES>, &mut HandleTable<HANDLES>) {
        assert_ne!(
            first_slot, second_slot,
            "one Process cannot be two table owners"
        );
        if first_slot < second_slot {
            let (left, right) = self.tables.split_at_mut(second_slot);
            (&mut left[first_slot], &mut right[0])
        } else {
            let (left, right) = self.tables.split_at_mut(first_slot);
            (&mut right[0], &mut left[second_slot])
        }
    }
}

impl<const PROCESSES: usize, const HANDLES: usize> ProcessPublicationAccess
    for NoopPublication<PROCESSES, HANDLES>
{
    fn reserve_launch_slots(
        &mut self,
        _process: ObjectRef,
        _thread: ObjectRef,
    ) -> Result<(), KernelStatus> {
        Ok(())
    }

    fn preflight_commit(
        &mut self,
        _process: ObjectRef,
        _thread: ObjectRef,
    ) -> Result<(), KernelStatus> {
        Ok(())
    }

    fn commit_thread_ready(&mut self, _publication: InitialThreadPublication) {}

    fn commit_process_live(&mut self, _publication: ProcessPublication) {}

    fn current_execution(&self) -> Option<CurrentExecutionProjection> {
        None
    }

    fn current_hart_execution(&self) -> Option<CurrentHartExecutionProjection> {
        None
    }

    fn release_launch_slots(&mut self, _process: ObjectRef, _thread: ObjectRef) {}

    fn preflight_abort_reserved_launch_slots(
        &mut self,
        _process: ObjectRef,
        _thread: ObjectRef,
    ) -> Result<(), KernelStatus> {
        Ok(())
    }

    fn abort_reserved_launch_slots(&mut self, _process: ObjectRef, _thread: ObjectRef) {}

    fn freeze_process_threads(&mut self, _process: ObjectRef) {}

    fn finalize_process_slots(&mut self, _process: ObjectRef) {}
}

/// `start_commit_preflight` 的输出：`commit_start` 的全部输入快照。
/// `commit_start` 不可失败（不返回 `Result`）——所有可失败校验（authority/
/// revocation/deadline/ABI/seal/布局五查/staged grant 重查/reservation 校验/
/// digest 计算/序列号溢出）已在 preflight 内、任何 mutation 之前完成。
/// `AlreadyCommitted` 承载 Consumed/Live permit 的幂等重复提交。
#[derive(Debug)]
pub(crate) struct CommitPlan {
    inner: CommitPlanInner,
}

/// BootServiceSet 的 source-less StartCommit 计划。boot initial handles 已经由 typed
/// producers 进入目标 Process 的 `BootStaged` table，因此这里不接受伪 coordinator
/// source table。PM 首次启动时 `coordinator=None`；其余 root 必须绑定已经 Live 的 PM
/// 及其 exact coordinator-pinned StartPermit observation。
#[must_use = "boot StartCommit preflight must commit inside the generation mutation gate"]
pub(crate) struct PreparedBootStartCommit {
    pending: PendingCommit,
    coordinator: Option<ObjectRef>,
    initial_handle_table: HandleTableSnapshotId,
    initial_objects: [Option<ObjectRef>; MAX_INITIAL_HANDLE_ENTRIES],
    initial_object_count: usize,
    published_permit_count: usize,
}

impl PreparedBootStartCommit {
    pub(crate) const fn process(&self) -> ObjectRef {
        self.pending.process
    }

    pub(crate) const fn context(&self) -> BoundExecutionContext {
        BoundExecutionContext {
            subject: self.pending.context.subject,
            workspace: self.pending.context.workspace,
            package_instance: self.pending.context.package_instance,
            process: self.pending.process,
        }
    }

    pub(crate) const fn lifecycle_epoch(&self) -> LifecycleEpoch {
        self.pending.epoch
    }

    pub(crate) const fn initial_handle_table(&self) -> HandleTableSnapshotId {
        self.initial_handle_table
    }

    pub(crate) fn initial_objects(&self) -> &[Option<ObjectRef>] {
        &self.initial_objects[..self.initial_object_count]
    }
}

/// Valid boot StartCommit rejection after the exact BootStaged table has been proven completely
/// reclaimable. Commit first consumes the typed table-abort plan in the outer composite, then this
/// token advances Prepared -> StartFailed -> ExitPending and emits the only D90 TerminationFact.
#[must_use = "boot StartCommit failure must become a D90 StartFailed fact"]
pub(crate) struct PreparedBootStartFailure {
    abort: AbortPlan,
    coordinator: Option<ObjectRef>,
}

/// Exact currently-Live BootRoot identity prepared for a service Ready declaration. The token is
/// non-Copy and has no wire constructor; the trap path must derive `process` from current
/// execution and consume this plan in the same lifecycle/generation gate.
#[must_use = "a prepared boot Ready caller must be consumed by the generation Ready gate"]
pub(crate) struct PreparedBootRootReady {
    fact: StartFact,
}

impl PreparedBootRootReady {
    pub(crate) fn into_start_fact(self) -> StartFact {
        self.fact
    }
}

#[derive(Debug)]
enum CommitPlanInner {
    AlreadyCommitted(StartFact),
    Pending(PendingCommit),
}

#[derive(Debug)]
struct PendingCommit {
    permit: ObjectRef,
    permit_slot: usize,
    process_slot: usize,
    process: ObjectRef,
    thread: ObjectRef,
    issuer: PermitIssuer,
    launch: LaunchOperationId,
    epoch: LifecycleEpoch,
    authority: ObjectRef,
    plan: InitialThreadPlan,
    address_space: AddressSpaceId,
    context: ExecutionContext,
    abi_revision: u32,
    staged_count: usize,
    digest: InitialGrantDigest,
    entry_va: u64,
    initial_sp: u64,
    tls_tp: Option<u64>,
    startup_data_va: u64,
    startup_data_bytes: u32,
    startup_abi_revision: u16,
    /// C2-B：preflight 捕获的 Sv39 satp 编码（commit 不可失败，见 preflight）。
    address_space_satp: usize,
}

/// post-StartCommit DeviceHandle 发布的无副作用本地计划。activation composite
/// 持有 lifecycle mutation gate 时先固定 exact Live slot/fact 与 HandleTable
/// capacity，HiveBase 往返后再执行不可失败 commit。
#[must_use = "a prepared DeviceHandle install must commit inside the same lifecycle gate"]
pub(crate) struct PreparedDeviceInstall {
    process_slot: usize,
    process: ObjectRef,
    lifecycle_epoch: LifecycleEpoch,
    workspace: WorkspaceId,
    address_space: AddressSpaceId,
    grant: GrantCeiling,
}

/// Prepared launch 的 abort 两阶段计划。所有 fallible state/table 校验先固定
/// exact generations 与 staging 数；commit 只做机械恢复、对象 release 和
/// lifecycle 状态推进。
#[derive(Clone, Copy)]
struct AbortPlan {
    process_slot: usize,
    process: ObjectRef,
    process_generation: u32,
    lifecycle_epoch: LifecycleEpoch,
    permit: ObjectRef,
    permit_slot: usize,
    launch: LaunchOperationId,
    authority: ObjectRef,
    image: PreparedImage,
    staged_count: usize,
}

#[derive(Clone, Copy)]
#[allow(dead_code)] // abort receipt 留给 D90 StartFailed 对账
enum PermitSlot {
    Vacant {
        next_generation: u32,
    },
    BootReserved {
        generation: u32,
        process: ObjectRef,
        boot_generation: BootGenerationId,
        role: RootRoleId,
    },
    Prepared {
        generation: u32,
        issuer: PermitIssuer,
        launch: LaunchOperationId,
        process: ObjectRef,
        lifecycle_epoch: LifecycleEpoch,
        authority: ObjectRef,
        authority_generation: AuthorityGeneration,
        revocation_epoch: u32,
        /// 普通 StartPrepare 不使用 boot observation；boot root permit 在 PM table
        /// 发布前后由这一状态保持唯一 ownership，不能靠 capability-table 猜测。
        boot_observation: BootPermitObservation,
        /// None = 首次 staging 前可线性 Move；Some = exact coordinator
        /// Process generation，直到 Commit/Abort 不得再次 transfer。
        coordinator: Option<ObjectRef>,
        plan: InitialThreadPlan,
        address_space: AddressSpaceId,
        context: ExecutionContext,
        abi_revision: u32,
    },
    Consumed {
        generation: u32,
        fact: StartFact,
        authority: ObjectRef,
    },
    Aborted {
        generation: u32,
        process: ObjectRef,
        launch: LaunchOperationId,
        authority: ObjectRef,
    },
    Retired,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BootPermitObservation {
    Ordinary,
    Unissued,
    Reserved { owner: ObjectRef },
    Published { owner: ObjectRef },
}

impl PermitSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// AddressSpace 状态机的公开观察相位（MM-1；测试与后续 PM 观察用，
/// 不进入 wire）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressSpacePhase {
    Building,
    InitialLayoutSealed,
    DraftBound,
    Live,
    Frozen,
    DetachPrepared,
    DetachedAwaitingScrub,
    /// D90-owned teardown state: construction and activation are closed; only exact removal and
    /// final reclaim remain legal.
    TerminalRollback,
    /// 已归还（页表已释放、全量 shootdown 已完成、generation 已推进）。
    Reclaimed,
}

#[derive(Clone, Copy)]
enum InitialMappingReservation {
    Vacant,
    Reserved {
        layout_generation: u32,
    },
    Prepared {
        record: MappingRecord,
        expected_pages: u32,
        prepared_pages: u32,
        committed_pages: u32,
    },
    LiveRemovalPrepared {
        record: MappingRecord,
        expected_pages: u32,
        prepared_pages: u32,
        committed_pages: u32,
    },
}

impl InitialMappingReservation {
    const fn record(&self) -> Option<&MappingRecord> {
        match self {
            Self::Prepared { record, .. } | Self::LiveRemovalPrepared { record, .. } => {
                Some(record)
            }
            Self::Vacant | Self::Reserved { .. } => None,
        }
    }
}

/// exact Building AddressSpace/canonical slot 的线性容量 token。它不包含 MappingRecord，
/// 因而可以在 object namespace/backing 产生前先锁住真实 lifecycle capacity。
#[must_use = "an initial mapping slot must be bound or aborted"]
pub(crate) struct PreparedMappingSlot {
    address_space: AddressSpaceId,
    root: vm::TableRef,
    layout_generation: u32,
    canonical_slot: usize,
}

impl PreparedMappingSlot {
    pub(crate) const fn address_space(&self) -> AddressSpaceId {
        self.address_space
    }

    pub(crate) const fn root(&self) -> vm::TableRef {
        self.root
    }
}

/// record 已绑定但尚未对 seal/query 暴露为 Live mapping 的线性 token。
#[must_use = "a prepared initial mapping must be finished or aborted"]
pub(crate) struct PreparedInitialMapping {
    address_space: AddressSpaceId,
    root: vm::TableRef,
    canonical_slot: usize,
    record: MappingRecord,
    initial_start: u64,
    expected_pages: u32,
}

impl PreparedInitialMapping {
    pub(crate) const fn address_space(&self) -> AddressSpaceId {
        self.address_space
    }

    pub(crate) const fn root(&self) -> vm::TableRef {
        self.root
    }

    pub(crate) const fn record(&self) -> MappingRecord {
        self.record
    }

    pub(crate) const fn initial_start(&self) -> u64 {
        self.initial_start
    }

    pub(crate) const fn page_count(&self) -> u32 {
        self.expected_pages
    }
}

/// 已发布 MappingRecord 的 exact canonical-slot 撤销 token。prepare 只将
/// mapping mutation gate 转为 LiveRemovalPrepared；record 和所有 PTE 在整批
/// resident-release/VM-unmap 预备完成前都仍然 live。它不实现 Copy/Clone。
#[must_use = "a prepared live initial mapping removal must be committed or aborted"]
pub(crate) struct PreparedInitialMappingRemoval {
    address_space: AddressSpaceId,
    root: vm::TableRef,
    canonical_slot: usize,
    record: MappingRecord,
    initial_start: u64,
    expected_pages: u32,
}

/// AddressSpace 仍处于 Building 时，对 exact InitialLayoutSeal 做完全部只读核对后的
/// 单次提交计划。它不预留第二份布局 authority；调用方必须在持有同一 lifecycle mutation
/// gate 时完成全批 prepare，再逐项 commit。
#[must_use = "a prepared initial layout seal must be committed inside the same mutation gate"]
pub(crate) struct PreparedInitialLayoutSeal {
    address_space: AddressSpaceId,
    root: vm::TableRef,
    seal: InitialLayoutSeal,
}

/// exact sealed MM AddressSpace 上 temporary import projection 的关闭 gate。
/// 它只固定 lifecycle 中不可变 projection 与当前 open 机械状态；每页 VM
/// unmap token 仍由同一 outer composite 逐项准备，全部成功后才能提交本 gate。
#[must_use = "a prepared boot import-window close must commit after every page unmap"]
pub(crate) struct PreparedBootImportWindowClose {
    address_space: AddressSpaceId,
    root: vm::TableRef,
    projection: BootImportWindowProjection,
}

/// VM 已清除 exact transport PTE 并完成 resident-hart translation closure 后的
/// move-only fact。resident backing recycle 必须消费它，不能只凭 scrub receipt 提前释放。
#[must_use = "a closed import-window page fact must retire its resident backing"]
pub(crate) struct BootImportWindowPageClosedFact {
    address_space: AddressSpaceId,
    gva: u64,
    page: vm::ResidentPageId,
    projection: Option<BootImportWindowProjection>,
}

impl BootImportWindowPageClosedFact {
    pub(crate) const fn address_space(&self) -> AddressSpaceId {
        self.address_space
    }

    pub(crate) const fn gva(&self) -> u64 {
        self.gva
    }

    pub(crate) const fn page(&self) -> vm::ResidentPageId {
        self.page
    }

    pub(crate) const fn projection(&self) -> Option<BootImportWindowProjection> {
        self.projection
    }
}

impl PreparedBootImportWindowClose {
    pub(crate) const fn address_space(&self) -> AddressSpaceId {
        self.address_space
    }

    pub(crate) const fn projection(&self) -> BootImportWindowProjection {
        self.projection
    }
}

impl PreparedInitialLayoutSeal {
    pub(crate) const fn address_space(&self) -> AddressSpaceId {
        self.address_space
    }

    pub(crate) const fn seal(&self) -> InitialLayoutSeal {
        self.seal
    }

    pub(crate) fn seal_digest(&self) -> [u8; 32] {
        initial_layout_seal_digest(&self.seal)
    }
}

/// 尚未交给 Draft Process 的 BootWired seal 的精确撤销计划。prepare 保持 sealed
/// 状态不变；commit 只把同一 mapping/PTE 集恢复为 Building，使既有 published-page
/// rollback 原语可以继续消费 exact mapping/PTE/resident authority。
#[must_use = "a prepared boot layout rollback must be committed inside the same mutation gate"]
pub(crate) struct PreparedBootLayoutRollback {
    address_space: AddressSpaceId,
    root: vm::TableRef,
    seal_digest: [u8; 32],
}

/// Exact D90-owned BootWired layout transition. Unlike unpublished rollback, this token binds the
/// frozen/StartFailed Process and ExitOperation and commits into a teardown-only AddressSpace
/// state; ordinary mapping construction can never use that state.
#[must_use = "a prepared terminal boot layout rollback must commit in the materializer gate"]
pub(crate) struct PreparedBootTerminalLayoutRollback {
    address_space: AddressSpaceId,
    root: vm::TableRef,
    process: ObjectRef,
    exit: ExitOperationId,
    seal_digest: [u8; 32],
}

/// All fallible D90 checks for one failed-generation BootRoot. Commit may mark the exact
/// HandleTable/AddressSpace obligations complete only because it closes both resources in the
/// same lifecycle gate; this token is not a caller-supplied reclaim receipt.
#[must_use = "a prepared terminal BootRoot finalize must commit in the same lifecycle gate"]
pub(crate) struct PreparedBootTerminalFinalize {
    process: ObjectRef,
    exit: ExitOperationId,
    address_space: AddressSpaceId,
    authority: ObjectRef,
    authority_slot: usize,
    boot_generation: BootGenerationId,
    role: RootRoleId,
}

/// Boot generation 对一个 root 的真实 lifecycle 容量预留。
///
/// token 只保存 move-only witness；Process/Thread/StartPermit/LaunchAuthority 与 production
/// publication 槽的唯一真值仍在 [`StartCommitAuthority`]。它不创建 RawHandle，也不向任何
/// synthetic caller table 安装观察权。
#[must_use = "boot launch capacity must be committed into a draft or explicitly aborted"]
pub(crate) struct PreparedBootLaunchCapacity {
    process_slot: usize,
    thread_slot: usize,
    permit_slot: usize,
    authority_slot: usize,
    process: ObjectRef,
    thread: ObjectRef,
    permit: ObjectRef,
    authority: ObjectRef,
    address_space: AddressSpaceId,
    boot_generation: BootGenerationId,
    role: RootRoleId,
    lifecycle_epoch: LifecycleEpoch,
}

impl PreparedBootLaunchCapacity {
    pub(crate) const fn process(&self) -> ObjectRef {
        self.process
    }

    pub(crate) const fn thread(&self) -> ObjectRef {
        self.thread
    }

    pub(crate) const fn permit(&self) -> ObjectRef {
        self.permit
    }

    pub(crate) const fn authority(&self) -> ObjectRef {
        self.authority
    }

    pub(crate) const fn address_space(&self) -> AddressSpaceId {
        self.address_space
    }

    pub(crate) const fn lifecycle_epoch(&self) -> LifecycleEpoch {
        self.lifecycle_epoch
    }

    pub(crate) const fn boot_generation(&self) -> BootGenerationId {
        self.boot_generation
    }

    pub(crate) const fn role(&self) -> RootRoleId {
        self.role
    }
}

/// BootRootMaterializer 从 signed plans、actual object registry、final layout 与 trusted
/// BootMonotonic snapshot 组成的 root launch 输入。它不含 caller、自报 ObjectRef 或
/// RawHandle；lifecycle 必须把每个字段重新绑定到 exact capacity/seal。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootRootLaunchSpec {
    pub(crate) context: BoundExecutionContext,
    pub(crate) launch: LaunchOperationId,
    pub(crate) assembly: AssemblyRevision,
    pub(crate) abi_revision: u32,
    pub(crate) execution_class: ExecutionClass,
    pub(crate) deadline: AbsoluteDeadline,
    pub(crate) entry: MappingId,
    pub(crate) entry_offset: u64,
    pub(crate) stack: MappingId,
    pub(crate) initial_sp_offset: u64,
    pub(crate) tls: Option<MappingId>,
    pub(crate) tls_offset: u64,
    pub(crate) initial_handle_count: u32,
}

/// 一个 root 的全部只读核对结果。materializer 必须先取得整代 canonical plan 集，
/// 才能消费任何 [`PreparedBootLaunchCapacity`]；commit 本身不可失败。
#[must_use = "all boot root launch plans must commit together or be discarded"]
pub(crate) struct PreparedBootRootLaunchPlan {
    process_slot: usize,
    thread_slot: usize,
    permit_slot: usize,
    authority_slot: usize,
    process: ObjectRef,
    thread: ObjectRef,
    permit: ObjectRef,
    authority: ObjectRef,
    address_space: AddressSpaceId,
    lifecycle_epoch: LifecycleEpoch,
    image: PreparedImage,
    issuer: PermitIssuer,
    launch: LaunchOperationId,
    scope: LaunchAuthorityScope,
}

/// `BootReserved -> Prepared` 后由 materializer journal 独占的 move-only witness。
/// 它不授予启动权，也不替代 lifecycle/production slot 真值。
#[must_use = "a boot root launch draft must reach StartCommit or typed prepublication handback"]
pub(crate) struct BootRootLaunchDraft {
    process_slot: usize,
    permit_slot: usize,
    process: ObjectRef,
    thread: ObjectRef,
    permit: ObjectRef,
    authority: ObjectRef,
    address_space: AddressSpaceId,
    boot_generation: BootGenerationId,
    role: RootRoleId,
    lifecycle_epoch: LifecycleEpoch,
    launch: LaunchOperationId,
    context: BoundExecutionContext,
}

/// 一个 root 的完整 typed producer set 与 exact unpublished Process table 已完成只读核对。
/// materializer 必须先取得整代 plan，再提交任何 root 的 BootStaged slots。
#[must_use = "all boot root initial-handle plans must commit together or be discarded"]
pub(crate) struct PreparedBootRootHandleStaging {
    process_slot: usize,
    authority_slot: usize,
    process: ObjectRef,
    permit: ObjectRef,
    authority: ObjectRef,
    expected_count: usize,
}

/// BootStaged table 的 prepublication abort 计划。commit 只撤 unpublished slots、释放
/// producer references 并归零该 root 的 staged budget，不推进 Process/Permit 生命周期。
#[must_use = "boot initial-handle abort must commit before launch handback"]
pub(crate) struct PreparedBootRootHandleAbort {
    process_slot: usize,
    authority_slot: usize,
    process: ObjectRef,
    permit: ObjectRef,
    expected_count: usize,
    initial_objects: [Option<ObjectRef>; MAX_INITIAL_HANDLE_ENTRIES],
}

/// D90 obligations that must become part of the Process Live fact before the production
/// publication and first Thread Ready. Keeping them typed avoids positional boolean call sites as
/// new boot-owned providers are added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootStartPublicationEffects {
    pub(crate) provides_ipc: bool,
    pub(crate) requires_device_reclaim: bool,
}

pub(crate) enum PreparedBootRootTerminalCleanup {
    Pending {
        table: PreparedBootRootHandleAbort,
        failure: PreparedBootStartFailure,
    },
    AlreadyTerminal,
}

/// PM D90 after its complete BootServiceSet child set and WaitCore binding were preflighted under
/// one generation-aware gate. Child cleanup is committed by the outer boot composite before this
/// token freezes PM; this token never invokes the ordinary source-table closure.
#[must_use = "a prepared boot PM exit must commit after every child cleanup plan"]
pub(crate) struct PreparedBootPmExit {
    root: BootRootStartPlan,
    start: StartFact,
    exit: ExitOperationId,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
}

/// D90 plan for an exact ledger-selected, already-started BootRoot. Ordinary assembler-issued
/// child launches remain part of the normal coordinator closure; BootServiceSet child permits are
/// rejected and belong exclusively to the PM-loss transaction.
#[must_use = "a prepared boot root exit must commit with its generation ledger plan"]
pub(crate) struct PreparedBootRootExit<const HANDLES: usize> {
    root: BootRootStartPlan,
    start: StartFact,
    abort_plans: [Option<AbortPlan>; HANDLES],
    abort_count: usize,
    exit: ExitOperationId,
    cause: TerminationCause,
    actor: TerminationActor,
    status: u64,
}

impl PreparedBootRootHandleAbort {
    pub(crate) fn initial_objects(&self) -> &[Option<ObjectRef>] {
        &self.initial_objects[..self.expected_count]
    }
}

impl BootRootLaunchDraft {
    pub(crate) const fn process(&self) -> ObjectRef {
        self.process
    }

    pub(crate) const fn thread(&self) -> ObjectRef {
        self.thread
    }

    pub(crate) const fn permit(&self) -> ObjectRef {
        self.permit
    }

    pub(crate) const fn authority(&self) -> ObjectRef {
        self.authority
    }

    pub(crate) const fn launch(&self) -> LaunchOperationId {
        self.launch
    }

    pub(crate) const fn address_space(&self) -> AddressSpaceId {
        self.address_space
    }

    pub(crate) const fn lifecycle_epoch(&self) -> LifecycleEpoch {
        self.lifecycle_epoch
    }

    pub(crate) const fn boot_generation(&self) -> BootGenerationId {
        self.boot_generation
    }

    pub(crate) const fn role(&self) -> RootRoleId {
        self.role
    }

    pub(crate) const fn context(&self) -> BoundExecutionContext {
        self.context
    }
}

/// prepublication handback 的无副作用计划。
#[must_use = "a prepared boot launch handback must commit in the same lifecycle gate"]
pub(crate) struct PreparedBootRootLaunchHandback {
    process: ObjectRef,
    thread: ObjectRef,
    permit: ObjectRef,
    authority: ObjectRef,
    address_space: AddressSpaceId,
    lifecycle_epoch: LifecycleEpoch,
    layout: SealedLayout,
    asid: u16,
    root: vm::TableRef,
    context: ExecutionContext,
}

/// DraftBound AS 已交回 materializer、Process 已进入 StartFailed 后的线性 witness。
/// 调用方必须完成正式 D90，之后再消费它关闭 root-specific idle authority。
#[must_use = "boot StartFailed handback must be finalized through D90 and close its authority"]
pub(crate) struct BootStartFailedHandback {
    process: ObjectRef,
    authority: ObjectRef,
    boot_generation: BootGenerationId,
    role: RootRoleId,
    lifecycle_epoch: LifecycleEpoch,
}

impl BootStartFailedHandback {
    pub(crate) const fn process(&self) -> ObjectRef {
        self.process
    }

    pub(crate) const fn rollback_exit_operation(&self) -> ExitOperationId {
        // LifecycleEpoch is non-zero and kernel-minted; within one Process generation it is an
        // exact, replay-stable rollback operation identity.
        ExitOperationId::new(self.lifecycle_epoch.raw())
            .expect("BootRootLaunchDraft lifecycle epoch is non-zero")
    }
}

impl PreparedInitialMappingRemoval {
    pub(crate) const fn address_space(&self) -> AddressSpaceId {
        self.address_space
    }

    pub(crate) const fn record(&self) -> MappingRecord {
        self.record
    }

    pub(crate) const fn initial_start(&self) -> u64 {
        self.initial_start
    }

    pub(crate) const fn page_count(&self) -> u32 {
        self.expected_pages
    }
}

/// AddressSpace arena 槽（MM-1 完整状态机：
/// `Vacant/Reclaimed -> Building -> InitialLayoutSealed -> DraftBound -> Live
/// -> Frozen -> DetachPrepared -> DetachedAwaitingScrub -> Reclaimed`；
/// `Retired` 是 generation 耗尽终态）。页表绑定事实
/// （ASID + 根页表句柄）自 Building 起随槽流转到 Reclaimed 释放（整树归还
/// 页池 + 全量 shootdown）。正式铸造源是 C3 的 MM 服务；本 authority 只
/// 拥有机制。
#[derive(Clone, Copy)]
#[allow(dead_code)]
enum AddressSpaceSlot {
    Vacant {
        next_generation: u32,
    },
    /// 布局构建期：按 MappingRecord 逐 4KiB map/unmap/protect。
    Building {
        generation: u32,
        asid: u16,
        root: vm::TableRef,
        layout_generation: u32,
        mappings: [Option<MappingRecord>; MAX_LAYOUT_MAPPINGS],
        initial_reservations: [InitialMappingReservation; MAX_LAYOUT_MAPPINGS],
    },
    /// InitialLayoutSealed / unbound：初始 mapping 集 + PTE 已冻结，任何
    /// mapping mutation 结构化拒绝。
    InitialLayoutSealed {
        generation: u32,
        asid: u16,
        root: vm::TableRef,
        layout: SealedLayout,
    },
    /// StartPrepare 成功后 Draft Process 所有；abort 不返还 assembler，
    /// D90 finalize 归还。
    DraftBound {
        generation: u32,
        asid: u16,
        root: vm::TableRef,
        layout: SealedLayout,
        process: ObjectRef,
    },
    /// StartCommit 唯一线性化点发布，并把 preflight 捕获的 satp 交给
    /// production Process publication。
    Live {
        generation: u32,
        asid: u16,
        root: vm::TableRef,
        layout: SealedLayout,
        process: ObjectRef,
    },
    /// D90 freeze commit：冻结后不可再变更，finalize 统一回收。
    Frozen {
        generation: u32,
        asid: u16,
        root: vm::TableRef,
        layout: SealedLayout,
        process: ObjectRef,
    },
    /// D130 short local detach has completed all fallible preflight and fixed the exact reclaim
    /// identity, but has not yet cleared resident leaves.
    DetachPrepared {
        reclaim: AddressSpaceReclaimIdentity,
    },
    /// D130 zero-reference local detach is complete: VM leaves are gone and exact resident pages
    /// sit in Detached slots awaiting bounded scrub progress.
    DetachedAwaitingScrub {
        reclaim: AddressSpaceReclaimIdentity,
        target_harts: u64,
        vm_leaf_digest: [u8; 32],
        resident_detach_digest: [u8; 32],
        detached_page_count: u32,
        detached_attachment_count: u32,
        next_scrub_page_slot: u32,
        scrubbed_page_count: u32,
        scrubbed_digest: [u8; 32],
        remaining_scrub_page_count: u32,
        retained_page_count: u32,
    },
    /// Failed BootGeneration teardown only. The exact Process is already in D90 and the original
    /// BootWired seal has been authority-checked. Only initial mapping removal and final D90
    /// reclaim accept this state; ordinary map/protect/seal/start paths reject it.
    TerminalRollback {
        generation: u32,
        asid: u16,
        root: vm::TableRef,
        layout: SealedLayout,
        process: ObjectRef,
        exit: ExitOperationId,
        initial_reservations: [InitialMappingReservation; MAX_LAYOUT_MAPPINGS],
    },
    /// finalize/放弃归还：页表已释放、全量 shootdown 已完成；generation 已
    /// 推进，可再次 Building。
    Reclaimed {
        next_generation: u32,
    },
    Retired,
}

impl AddressSpaceSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BulkAddressSpaceMutationIdentity {
    buffer: ObjectRef,
    invocation: ObjectRef,
    operation_sequence: u64,
}

#[derive(Clone, Copy)]
enum AddressSpaceMutationSlot {
    Idle,
    Bulk {
        generation: u32,
        peer: AddressSpaceId,
        identity: BulkAddressSpaceMutationIdentity,
    },
}

/// 两个Live AddressSpace的短生命联合mutation lease。prepare只在owner恰好由
/// current trap hart执行、provider完全inactive时成功，并阻止新的scheduler activation。
/// M1在同一全局runtime gate内消费；SMP扩展必须把此类型的prepare替换为rendezvous，
/// 不能删除lease后直接顺序发布多页PTE。
#[must_use = "a bulk address-space mutation lease must be released after the outer commit"]
pub(crate) struct PreparedBulkAddressSpaceMutation {
    owner: AddressSpaceId,
    owner_root: vm::TableRef,
    provider: AddressSpaceId,
    provider_root: vm::TableRef,
    identity: BulkAddressSpaceMutationIdentity,
}

/// Cross-AddressSpace mutation 时唯一可信的 scheduler execution 投影。
/// `Current` 只能由 current trap/scheduler fact 构造；`Quiescent` 只供已经证明
/// owner/provider 两侧均未运行的 terminal/D90 gate。它不是 wire type，也不保存
/// 调用者提交的 hart mask。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BulkAddressSpaceExecutionKind {
    Current { space: AddressSpaceId, hart: u8 },
    Quiescent,
}

/// Opaque scheduler/lifecycle execution fact for one cross-AddressSpace mutation. Production
/// callers cannot construct it from a raw hart number; the formal scheduler composite must mint
/// it after validating its exact Running Thread/current AddressSpace publication. Until that seam
/// exists, production bulk attachment handling remains structurally unavailable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BulkAddressSpaceExecutionProjection {
    kind: BulkAddressSpaceExecutionKind,
}

impl BulkAddressSpaceExecutionProjection {
    #[cfg(test)]
    const fn for_test_current(space: AddressSpaceId, hart: u8) -> Self {
        Self {
            kind: BulkAddressSpaceExecutionKind::Current { space, hart },
        }
    }

    #[cfg(test)]
    const fn for_test_quiescent() -> Self {
        Self {
            kind: BulkAddressSpaceExecutionKind::Quiescent,
        }
    }

    fn is_current_space(self, expected: AddressSpaceId) -> bool {
        matches!(
            self.kind,
            BulkAddressSpaceExecutionKind::Current { space, .. } if space == expected
        )
    }
}

impl PreparedBulkAddressSpaceMutation {
    pub(crate) const fn owner_root(&self) -> vm::TableRef {
        self.owner_root
    }

    pub(crate) const fn provider_root(&self) -> vm::TableRef {
        self.provider_root
    }
}

enum PreparedBulkOwnerPublication {
    ReadRestrict(vm::PreparedPageProtect),
    WriteUnmap(vm::PreparedPageUnmap),
}

struct PreparedBulkPublicationPage {
    owner: Option<PreparedBulkOwnerPublication>,
    resident: Option<PreparedResidentBulkPublication>,
    provider: Option<vm::PreparedPageMap>,
}

/// exact bulk runtime projection、双 AddressSpace execution lease、每页 VM reservation 与
/// resident custody reservation 的联合 prepare。所有字段均不可复制；调用方必须在同一
/// kernel mutation gate 内 commit 或 abort。
#[must_use = "a prepared bulk mapping publication must commit or abort"]
pub(crate) struct PreparedBulkMappingPublication {
    lease: PreparedBulkAddressSpaceMutation,
    slot: usize,
    projection: BulkVirtualLayoutReservation,
    mode: PageShareMode,
    pages: [Option<PreparedBulkPublicationPage>; MAX_BULK_BUFFER_MAPPING_PAGES],
    page_count: usize,
    resident_set_digest: [u8; 32],
}

/// Generic IPC attachment reservations plus the exact Buffer/VM/resident prepare have been
/// joined, while HandleTables, Endpoint FIFO and every PTE are still invisible. It is not a new
/// authority: all truth remains in Invocation/Object/Lifecycle/Resident ledgers, and this
/// move-only token only proves their generation-qualified prepare identities agree.
#[must_use = "a prepared bulk Invocation publication must commit or abort"]
pub(crate) struct PreparedBulkInvocationPublication {
    custody: PreparedBulkBufferCustody,
    mapping: PreparedBulkMappingPublication,
}

enum PreparedBulkOwnerReturn {
    ReadRestore(vm::PreparedPageProtect),
    WriteMap(vm::PreparedPageMap),
}

struct PreparedBulkReturnPage {
    provider: Option<vm::PreparedPageUnmap>,
    resident: Option<PreparedResidentBulkReturn>,
    owner: Option<PreparedBulkOwnerReturn>,
}

/// provider-side unmap、resident custody handback 与 owner-side restoration 的联合
/// prepare。provider 当前 trap hart 是唯一 active side，owner 必须 inactive。
#[must_use = "a prepared bulk mapping return must commit or abort"]
pub(crate) struct PreparedBulkMappingReturn {
    lease: PreparedBulkAddressSpaceMutation,
    slot: usize,
    mapping: BulkAddressMapping,
    pages: [Option<PreparedBulkReturnPage>; MAX_BULK_BUFFER_MAPPING_PAGES],
    page_count: usize,
}

/// SYSTEM MM `VirtualLayoutRegistry` 的 generation-qualified Device projection。
/// 这里不做 placement，也不铸造 reservation identity。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DeviceVirtualLayoutReservation {
    id: VirtualLayoutReservationId,
    space: AddressSpaceId,
    gva: u64,
    length: u64,
    writable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BulkAddressMapping {
    reservation: BulkVirtualLayoutReservation,
    identity: BulkAddressSpaceMutationIdentity,
    mode: PageShareMode,
    page_count: u32,
    resident_set_digest: [u8; 32],
}

/// 普通 MM-backed Buffer 的 provider-side runtime projection。它与 exact Buffer
/// generation 绑定；provider MappingRecord 是 SYSTEM MM placement 的 kernel-derived
/// view，不是调用 payload 提交的地址或权限。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BulkVirtualLayoutReservation {
    id: VirtualLayoutReservationId,
    buffer: ObjectRef,
    owner_space: AddressSpaceId,
    owner_mapping: MappingRecord,
    owner_window_offset: u64,
    provider_space: AddressSpaceId,
    provider_mapping: MappingRecord,
}

impl BulkVirtualLayoutReservation {
    pub(crate) const fn buffer(self) -> ObjectRef {
        self.buffer
    }

    pub(crate) const fn owner_space(self) -> AddressSpaceId {
        self.owner_space
    }

    pub(crate) const fn owner_mapping(self) -> MappingRecord {
        self.owner_mapping
    }

    pub(crate) const fn owner_window_offset(self) -> u64 {
        self.owner_window_offset
    }

    pub(crate) const fn provider_space(self) -> AddressSpaceId {
        self.provider_space
    }

    pub(crate) const fn provider_mapping(self) -> MappingRecord {
        self.provider_mapping
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RuntimeVirtualLayoutReservation {
    Device(DeviceVirtualLayoutReservation),
    Bulk(BulkVirtualLayoutReservation),
}

impl RuntimeVirtualLayoutReservation {
    const fn space(self) -> AddressSpaceId {
        match self {
            Self::Device(record) => record.space,
            Self::Bulk(record) => record.provider_space,
        }
    }

    const fn gva(self) -> u64 {
        match self {
            Self::Device(record) => record.gva,
            Self::Bulk(record) => record.provider_mapping.base,
        }
    }

    const fn length(self) -> u64 {
        match self {
            Self::Device(record) => record.length,
            Self::Bulk(record) => record.provider_mapping.size,
        }
    }

    fn touches_space(self, space: AddressSpaceId) -> bool {
        match self {
            Self::Device(record) => record.space == space,
            Self::Bulk(record) => record.owner_space == space || record.provider_space == space,
        }
    }
}

/// AddressSpace authority 保存的 device-only PTE binding。它与初始
/// MappingRecord 分域：普通 pager/MM mutation 永远看不到、也不能修改它。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DeviceAddressMapping {
    reservation: DeviceVirtualLayoutReservation,
    attachment: DeviceAttachmentId,
    mapping: DeviceMappingId,
    owner: vm::DevicePteOwner,
}

#[derive(Clone, Copy)]
enum RuntimeAddressMappingSlot {
    Vacant {
        next_generation: u32,
        last_release: Option<RuntimeVirtualLayoutReservation>,
    },
    /// SYSTEM MM 已完成 placement，kernel 只保存 exact generation projection。
    DeviceReserved(DeviceVirtualLayoutReservation),
    /// VS 页表路径与 leaf owner 槽已预留，但 PTE V 位尚未发布。
    Prepared(DeviceAddressMapping),
    /// HiveBase aperture 与 VS PTE 均已提交。
    DeviceLive(DeviceAddressMapping),
    /// VS PTE 已撤下并完成 sfence；必须等 HiveBase HS unmap/hfence receipt
    /// 后才能删除 record、允许 AddressSpace D90 回收。
    DeviceClosing(DeviceAddressMapping),
    /// SYSTEM MM 已投影并绑定 exact Buffer generation；provider PTE 尚未发布。
    BulkReserved(BulkVirtualLayoutReservation),
    /// owner restriction、resident attachment 与 provider PTE 已完成同一多页 closure；
    /// execution lease 仍由 outer IPC gate 持有，直到 provider handle 可见。
    BulkPublished(BulkAddressMapping),
    /// 对应用途的 mapping/attachment 已终止；SYSTEM MM 尚未确认观察，因此
    /// reservation generation、range 和 AddressSpace D90 仍不可复用。
    Released(RuntimeVirtualLayoutReservation),
    Retired(RuntimeVirtualLayoutReservation),
}

impl RuntimeAddressMappingSlot {
    const fn fresh() -> Self {
        Self::Vacant {
            next_generation: 1,
            last_release: None,
        }
    }

    const fn reservation(self) -> Option<RuntimeVirtualLayoutReservation> {
        match self {
            Self::DeviceReserved(reservation) => {
                Some(RuntimeVirtualLayoutReservation::Device(reservation))
            }
            Self::Prepared(record) | Self::DeviceLive(record) | Self::DeviceClosing(record) => {
                Some(RuntimeVirtualLayoutReservation::Device(record.reservation))
            }
            Self::BulkReserved(reservation) => {
                Some(RuntimeVirtualLayoutReservation::Bulk(reservation))
            }
            Self::BulkPublished(mapping) => {
                Some(RuntimeVirtualLayoutReservation::Bulk(mapping.reservation))
            }
            Self::Released(reservation) => Some(reservation),
            Self::Vacant { .. } | Self::Retired(_) => None,
        }
    }
}

fn mapping_observation(
    phase: MemoryControlDeviceLayoutPhase,
    record: DeviceAddressMapping,
) -> Option<MemoryControlDeviceLayoutObservation> {
    MemoryControlDeviceLayoutObservation::new(
        phase,
        Some(record.attachment.slot),
        Some(record.attachment.generation),
        Some(record.mapping.raw()),
    )
}

/// mutation gate 内的短生命事务计划。所有 VM leaf reservation 都由该值
/// 独占；只能 commit 或 abort 一次，不可跨 trap/gate 保存。
#[must_use = "prepared device mapping must be committed or aborted in the same mutation gate"]
pub(crate) struct PreparedAddressSpaceDeviceMap {
    slot: usize,
    record: DeviceAddressMapping,
    pages: [Option<vm::PreparedDevicePageMap>; MAX_DEVICE_MAPPING_PAGES],
    page_count: usize,
}

/// HiveBase 已提交 aperture 后的全部 guest-physical 解析结果。构造完成后 VS PTE 发布
/// 不再包含可失败步骤。
#[must_use = "resolved device aperture must be committed with its prepared mapping"]
pub(crate) struct ResolvedAddressSpaceDeviceMap {
    pages: [Option<vm::ResolvedDevicePage>; MAX_DEVICE_MAPPING_PAGES],
    page_count: usize,
}

/// VS-first revoke 的阶段回执。持有该值表示 PTE 已清除，但 HS aperture 尚未
/// 被确认撤销；丢失它不会解除 ledger/D90 gate。
#[derive(Clone, Copy)]
pub(crate) struct DeviceClosingAddressSpaceDeviceMap {
    slot: usize,
    record: DeviceAddressMapping,
}

/// Short-lived, effect-free proof that every device PTE still belongs to the exact attachment and
/// may be detached. It cannot cross the lifecycle mutation gate.
#[must_use = "a prepared device detach must commit inside the same mutation gate"]
pub(crate) struct PreparedAddressSpaceDeviceDetach {
    slot: usize,
    record: DeviceAddressMapping,
    root: Option<vm::TableRef>,
}

/// LaunchAuthority 槽：scope（不可变）+ revocation epoch 与用量（可变）。
#[derive(Clone, Copy)]
#[allow(dead_code)]
enum LaunchAuthoritySlot {
    Vacant {
        next_generation: u32,
    },
    BootReserved {
        generation: u32,
        boot_generation: BootGenerationId,
        role: RootRoleId,
    },
    Occupied {
        generation: u32,
        revocation_epoch: u32,
        drafts_remaining: u32,
        staged: u32,
        scope: LaunchAuthorityScope,
    },
    Retired,
}

impl LaunchAuthoritySlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// 固定容量的 StartCommit 权威。`P/T/R/H/AS/A` 是实现参数，不是 ABI；
/// `PUB` 是 Process/Thread 真值的 production 发布器（host 测试 =
/// [`NoopPublication`]，production = proc.rs `ProductionProcessPublication`）；
/// `VM_POOL` 是页表页池容量（MM-1；production 默认
/// `vm::PRODUCTION_VM_POOL_PAGES`，host 测试按槽位数取小容量）。
pub struct StartCommitAuthority<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    const VM_POOL: usize = { vm::PRODUCTION_VM_POOL_PAGES },
> {
    processes: [ProcessSlot; PROCESSES],
    threads: [ThreadSlot; THREADS],
    permits: [PermitSlot; PERMITS],
    tombstones: [SlotTombstone; PROCESSES],
    address_spaces: [AddressSpaceSlot; ADDRESS_SPACES],
    address_space_mutations: [AddressSpaceMutationSlot; ADDRESS_SPACES],
    runtime_mappings: [RuntimeAddressMappingSlot; PRODUCTION_RUNTIME_LAYOUT_RESERVATIONS],
    authorities: [LaunchAuthoritySlot; AUTHORITIES],
    /// kernel authority 铸造的下一 lifecycle epoch。0 不使用；每次成功
    /// StartPrepare 消费一个，失败/abort/finalize 都不回收，防止旧 attachment
    /// 与后续 Process launch 混淆。
    next_lifecycle_epoch: u64,
    /// 成功 StartCommit 的单调序号（wire a2 = start_commit_sequence）。
    start_commit_sequence: u64,
    /// 唯一 Process/Thread 真值的 production 发布器（经事务接口提交）。
    publication: PUB,
    /// MM-1：页表页池 + ASID authority。数据页的 ResidentPageId/`gpa`
    /// 由独立 page authority 解析后挂接，不进 ObjectAuthority/公共 wire。
    vm: vm::VmCore<VM_POOL>,
}

impl<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >
    StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >
{
    pub fn new(publication: PUB) -> Self {
        // host 测试路径：经 `init_into` 原地构造，栈上只留一个 authority 槽
        //（页池字段的按值临时会放大栈占用）。
        let mut out = MaybeUninit::<Self>::uninit();
        Self::init_into(&mut out, publication);
        unsafe { out.assume_init() }
    }

    /// 原地初始化：逐字段写 `out`，不经按值返回——调用者栈帧不构造整个
    /// authority 临时。production `LIFE_AUTHORITY` 位于 boot 栈路径，按值
    /// 构造（`new()`）会在 `proc::init()` 栈帧留出整个 authority 大小的
    /// sret 槽，C3 恢复 HANDLES 容量后曾溢出 boot 栈；逐字段写对容量不
    /// 敏感。字段集与 [`Self::new`] 完全一致；`new()` 保留给 host 测试等
    /// 非 boot 路径。
    pub fn init_into(out: &mut MaybeUninit<Self>, publication: PUB) {
        let this = out.as_mut_ptr();
        // SAFETY：只通过 raw place 写入尚未初始化的字段；全部字段恰写一次，
        // `VmCore::init_at` 返回后整个 Self 才成为有效值。这里绝不提前构造
        // `&mut Self`，也不会 drop 未初始化字段。
        unsafe {
            core::ptr::addr_of_mut!((*this).processes).write([ProcessSlot::fresh(); PROCESSES]);
            core::ptr::addr_of_mut!((*this).threads).write([ThreadSlot::fresh(); THREADS]);
            core::ptr::addr_of_mut!((*this).permits).write([PermitSlot::fresh(); PERMITS]);
            core::ptr::addr_of_mut!((*this).tombstones).write([SlotTombstone::empty(); PROCESSES]);
            core::ptr::addr_of_mut!((*this).address_spaces)
                .write([AddressSpaceSlot::fresh(); ADDRESS_SPACES]);
            core::ptr::addr_of_mut!((*this).address_space_mutations)
                .write([AddressSpaceMutationSlot::Idle; ADDRESS_SPACES]);
            core::ptr::addr_of_mut!((*this).runtime_mappings).write(
                [RuntimeAddressMappingSlot::fresh(); PRODUCTION_RUNTIME_LAYOUT_RESERVATIONS],
            );
            core::ptr::addr_of_mut!((*this).authorities)
                .write([LaunchAuthoritySlot::fresh(); AUTHORITIES]);
            core::ptr::addr_of_mut!((*this).next_lifecycle_epoch).write(1);
            core::ptr::addr_of_mut!((*this).start_commit_sequence).write(0);
            core::ptr::addr_of_mut!((*this).publication).write(publication);
            // 页池是本结构最大的字段：直接写目标 static/MaybeUninit 内存。
            vm::VmCore::init_at(core::ptr::addr_of_mut!((*this).vm));
        }
    }
}

impl<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES> + Default,
        const VM_POOL: usize,
    > Default
    for StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >
{
    fn default() -> Self {
        Self::new(PUB::default())
    }
}

impl<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    > CallerIdentityAccess
    for StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >
{
    fn sealed_caller(&self, process: ObjectRef) -> Result<SealedCaller, KernelStatus> {
        StartCommitAuthority::sealed_caller(self, process)
    }
}

/// host fixture：authority 自带 slot/tables 的 Process/Thread 发布实现。
/// `commit_start` 的发布步骤经本 trait 提交（host 上 authority 槽即真值），
/// 与生产实现（proc.rs `ProductionProcessPublication`）共用同一契约。
impl<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    > ProcessPublicationAccess
    for StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >
{
    fn reserve_launch_slots(
        &mut self,
        _process: ObjectRef,
        _thread: ObjectRef,
    ) -> Result<(), KernelStatus> {
        // host 上槽已在 start_prepare 预占（Vacant -> Prepared/Created），
        // 无需额外 reservation。
        Ok(())
    }

    fn preflight_commit(
        &mut self,
        process: ObjectRef,
        thread: ObjectRef,
    ) -> Result<(), KernelStatus> {
        // 槽状态与 exact generation 校验（commit 前最后一次可失败检查）。
        match self.processes[self.locate_process(process)?] {
            ProcessSlot::Prepared { .. } => {}
            ProcessSlot::Live { .. } => return Err(KernelStatus::AlreadyCompleted),
            _ => return Err(KernelStatus::StalePermit),
        }
        match self.threads[self.locate_thread(thread)?] {
            ThreadSlot::Created {
                generation,
                process: owner,
                ..
            } if generation == thread.generation && owner == process => {}
            ThreadSlot::Ready { .. } => return Err(KernelStatus::AlreadyCompleted),
            ThreadSlot::Frozen { .. } => return Err(KernelStatus::ProcessExiting),
            _ => return Err(KernelStatus::StalePermit),
        }
        Ok(())
    }

    fn commit_thread_ready(&mut self, publication: InitialThreadPublication) {
        let thread_slot = publication.thread.slot as usize;
        debug_assert!(thread_slot < THREADS, "preflight must bound thread slot");
        debug_assert!(
            matches!(
                self.threads[thread_slot],
                ThreadSlot::Created {
                    process: owner,
                    ..
                } if owner == publication.process
            ),
            "preflight must validate Created thread state"
        );
        self.threads[thread_slot] = ThreadSlot::Ready {
            generation: publication.thread.generation,
            process: publication.process,
            execution_class: publication.execution_class,
        };
    }

    fn commit_process_live(&mut self, publication: ProcessPublication) {
        let process = publication.fact.process;
        let slot = process.slot as usize;
        debug_assert!(slot < PROCESSES, "preflight must bound process slot");
        let generation = match self.processes[slot] {
            ProcessSlot::Prepared { generation, .. } => generation,
            _ => unreachable!("preflight must validate Prepared process state"),
        };
        self.processes[slot] = ProcessSlot::Live {
            generation,
            fact: publication.fact,
            ipc_reclaim_required: false,
            device_reclaim_required: false,
        };
    }

    fn current_execution(&self) -> Option<CurrentExecutionProjection> {
        None
    }

    fn current_hart_execution(&self) -> Option<CurrentHartExecutionProjection> {
        None
    }

    fn release_launch_slots(&mut self, _process: ObjectRef, _thread: ObjectRef) {
        // host 槽回收由 abort/finalize 的既有逻辑完成。
    }

    fn preflight_abort_reserved_launch_slots(
        &mut self,
        process: ObjectRef,
        thread: ObjectRef,
    ) -> Result<(), KernelStatus> {
        locate_kind(process, HandleType::Process, PROCESSES)?;
        locate_kind(thread, HandleType::Thread, THREADS)?;
        if matches!(
            self.processes[process.slot as usize],
            ProcessSlot::BootReserved { generation, .. } if generation == process.generation
        ) && matches!(
            self.threads[thread.slot as usize],
            ThreadSlot::BootReserved {
                generation,
                process: owner,
                ..
            } if generation == thread.generation && owner == process
        ) {
            Ok(())
        } else {
            Err(KernelStatus::StalePermit)
        }
    }

    fn abort_reserved_launch_slots(&mut self, _process: ObjectRef, _thread: ObjectRef) {
        // host 上 production projection 是空操作；authority 槽由 token commit 回收。
    }

    fn freeze_process_threads(&mut self, _process: ObjectRef) {
        // host 上真值 = authority 槽，已由 declare_exit 的 freeze_threads
        // 同步为 Frozen。
    }

    fn finalize_process_slots(&mut self, _process: ObjectRef) {
        // host 上 authority 槽由 finalize 本体回收。
    }
}

impl<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >
    StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >
{
    #[cfg(test)]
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

    /// 铸造 LaunchAuthority（scope 全部由持有者提供；wire 不接受 caller 自报
    /// 身份）。scope 不合法（ABI/issuer-boot 组合/deadline）→ InvalidDescriptor。
    pub fn mint_launch_authority(
        &mut self,
        scope: LaunchAuthorityScope,
    ) -> Result<ObjectRef, KernelStatus> {
        if !scope.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let slot = self
            .authorities
            .iter()
            .position(|item| matches!(item, LaunchAuthoritySlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.authorities[slot] {
            LaunchAuthoritySlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected authority slot must be vacant"),
        };
        self.authorities[slot] = LaunchAuthoritySlot::Occupied {
            generation,
            revocation_epoch: 0,
            drafts_remaining: scope.draft_budget,
            staged: 0,
            scope,
        };
        ObjectRef::new(HandleType::LaunchAuthority, slot as u32, generation)
            .ok_or(KernelStatus::ResourceExhausted)
    }

    /// 撤销 authority：slot 世代推进，所有 outstanding permit 的世代快照失效
    /// （commit 时 terminal abort）。
    pub fn revoke_launch_authority(&mut self, authority: ObjectRef) -> Result<(), KernelStatus> {
        let slot = self.locate_launch_authority(authority)?;
        let generation = match self.authorities[slot] {
            LaunchAuthoritySlot::Occupied { generation, .. } => generation,
            _ => unreachable!("located authority must be occupied"),
        };
        self.authorities[slot] = if generation == u32::MAX {
            LaunchAuthoritySlot::Retired
        } else {
            LaunchAuthoritySlot::Vacant {
                next_generation: generation + 1,
            }
        };
        Ok(())
    }

    /// 严格单调推进 authority 的 revocation epoch：outstanding permit 的
    /// epoch 快照失效（commit 时 terminal abort）。倒退或相等一律拒绝
    /// （`OperationDenied`），不赋旧值；推进到 `u32::MAX` 后该 authority
    /// generation 退役（Retired），不回绕。
    pub fn set_authority_revocation_epoch(
        &mut self,
        authority: ObjectRef,
        epoch: u32,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_launch_authority(authority)?;
        let (generation, current) = match self.authorities[slot] {
            LaunchAuthoritySlot::Occupied {
                generation,
                revocation_epoch,
                ..
            } => (generation, revocation_epoch),
            _ => unreachable!("located authority must be occupied"),
        };
        if epoch <= current {
            // 倒退或相等：epoch 必须严格单调，旧值不得重新匹配旧 permit 快照。
            return Err(KernelStatus::OperationDenied);
        }
        if epoch == u32::MAX {
            // 到达上限：epoch 空间耗尽，该 authority generation 退役，不回绕。
            self.authorities[slot] = if generation == u32::MAX {
                LaunchAuthoritySlot::Retired
            } else {
                LaunchAuthoritySlot::Vacant {
                    next_generation: generation + 1,
                }
            };
            return Ok(());
        }
        match &mut self.authorities[slot] {
            LaunchAuthoritySlot::Occupied {
                revocation_epoch, ..
            } => {
                *revocation_epoch = epoch;
                Ok(())
            }
            _ => unreachable!("located authority must remain occupied"),
        }
    }

    /// 观察 authority 用量（drafts_remaining, staged handles）。
    pub fn authority_usage(&self, authority: ObjectRef) -> Result<(u32, u32), KernelStatus> {
        let slot = self.locate_launch_authority(authority)?;
        match self.authorities[slot] {
            LaunchAuthoritySlot::Occupied {
                drafts_remaining,
                staged,
                ..
            } => Ok((drafts_remaining, staged)),
            _ => unreachable!("located authority must be occupied"),
        }
    }

    /// MM-1：开辟 Building AddressSpace（`Vacant/Reclaimed -> Building`）。
    /// 从 authority 私有页池分配根页表页并分配 ASID；不暴露物理帧身份。
    /// production 调用方是 C3 的 MM 服务；本方法只做机制，不铸造
    /// LaunchAuthority，也不接受调用方自报身份。
    pub fn address_space_begin(&mut self) -> Result<ObjectRef, KernelStatus> {
        let slot = self
            .address_spaces
            .iter()
            .position(|item| {
                matches!(
                    item,
                    AddressSpaceSlot::Vacant { .. } | AddressSpaceSlot::Reclaimed { .. }
                )
            })
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.address_spaces[slot] {
            AddressSpaceSlot::Vacant { next_generation }
            | AddressSpaceSlot::Reclaimed { next_generation } => next_generation,
            _ => unreachable!("selected address space slot must be allocatable"),
        };
        // 先做全部可失败分配（页池/ASID），再写槽：失败不留半开辟状态。
        let root = self.vm.alloc_root().map_err(vm_status)?;
        let asid = match self.vm.alloc_asid(root) {
            Ok(asid) => asid,
            Err(error) => {
                self.vm
                    .free_root(root)
                    .expect("fresh root has no resident attachments");
                return Err(vm_status(error));
            }
        };
        let object = match u32::try_from(slot)
            .ok()
            .and_then(|slot| ObjectRef::new(HandleType::AddressSpace, slot, generation))
        {
            Some(object) => object,
            None => {
                self.vm
                    .free_root(root)
                    .expect("fresh root has no resident attachments");
                self.vm
                    .release_asid(asid)
                    .expect("fresh ASID must still be owned");
                return Err(KernelStatus::ResourceExhausted);
            }
        };
        self.address_spaces[slot] = AddressSpaceSlot::Building {
            generation,
            asid,
            root,
            layout_generation: 1,
            mappings: [None; MAX_LAYOUT_MAPPINGS],
            initial_reservations: [InitialMappingReservation::Vacant; MAX_LAYOUT_MAPPINGS],
        };
        Ok(object)
    }

    /// 在任何 boot resident/page 发布前，为一个 exact BootRoot 占住真实
    /// Process/Thread/StartPermit/LaunchAuthority、目标 InitialHandleTable 与 production
    /// publication 槽。AddressSpace 保持 Building；该步骤不创建任何 RawHandle 或可见对象。
    pub(crate) fn reserve_boot_root_launch_capacity(
        &mut self,
        space: ObjectRef,
        boot_generation: BootGenerationId,
        role: RootRoleId,
        expected_initial_handles: u32,
    ) -> Result<PreparedBootLaunchCapacity, KernelStatus> {
        let address_space = AddressSpaceId::new(space.slot, space.generation)
            .filter(|_| space.kind == HandleType::AddressSpace)
            .ok_or(KernelStatus::WrongHandleType)?;
        let space_slot = self.locate_address_space(address_space)?;
        if !matches!(
            self.address_spaces[space_slot],
            AddressSpaceSlot::Building { .. }
        ) {
            return Err(KernelStatus::OperationDenied);
        }
        let required_handles = usize::try_from(expected_initial_handles)
            .map_err(|_| KernelStatus::ResourceExhausted)?;
        if required_handles > HANDLES {
            return Err(KernelStatus::HandleTableFull);
        }
        let process_slot = self
            .processes
            .iter()
            .position(|slot| matches!(slot, ProcessSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        if !self.publication.handles(process_slot).is_quiescent()
            || self.publication.handles(process_slot).available() < required_handles
        {
            return Err(KernelStatus::ResourceExhausted);
        }
        let thread_slot = self
            .threads
            .iter()
            .position(|slot| matches!(slot, ThreadSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let permit_slot = self
            .permits
            .iter()
            .position(|slot| matches!(slot, PermitSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let authority_slot = self
            .authorities
            .iter()
            .position(|slot| matches!(slot, LaunchAuthoritySlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let process_generation = match self.processes[process_slot] {
            ProcessSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected boot Process slot is vacant"),
        };
        let thread_generation = match self.threads[thread_slot] {
            ThreadSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected boot Thread slot is vacant"),
        };
        let permit_generation = match self.permits[permit_slot] {
            PermitSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected boot StartPermit slot is vacant"),
        };
        let authority_generation = match self.authorities[authority_slot] {
            LaunchAuthoritySlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected boot LaunchAuthority slot is vacant"),
        };
        let lifecycle_epoch = LifecycleEpoch::new(self.next_lifecycle_epoch)
            .ok_or(KernelStatus::ResourceExhausted)?;
        if self.next_lifecycle_epoch == u64::MAX {
            return Err(KernelStatus::ResourceExhausted);
        }
        let process = process_ref(process_slot as u32, process_generation);
        let thread = ObjectRef::new(HandleType::Thread, thread_slot as u32, thread_generation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let permit = ObjectRef::new(
            HandleType::StartPermit,
            permit_slot as u32,
            permit_generation,
        )
        .ok_or(KernelStatus::ResourceExhausted)?;
        let authority = ObjectRef::new(
            HandleType::LaunchAuthority,
            authority_slot as u32,
            authority_generation,
        )
        .ok_or(KernelStatus::ResourceExhausted)?;

        // 最后一个可失败动作是 production reservation；成功后全部本地状态推进不可失败。
        self.publication.reserve_launch_slots(process, thread)?;
        self.processes[process_slot] = ProcessSlot::BootReserved {
            generation: process_generation,
            boot_generation,
            role,
        };
        self.threads[thread_slot] = ThreadSlot::BootReserved {
            generation: thread_generation,
            process,
            boot_generation,
            role,
        };
        self.permits[permit_slot] = PermitSlot::BootReserved {
            generation: permit_generation,
            process,
            boot_generation,
            role,
        };
        self.authorities[authority_slot] = LaunchAuthoritySlot::BootReserved {
            generation: authority_generation,
            boot_generation,
            role,
        };
        self.next_lifecycle_epoch += 1;
        Ok(PreparedBootLaunchCapacity {
            process_slot,
            thread_slot,
            permit_slot,
            authority_slot,
            process,
            thread,
            permit,
            authority,
            address_space,
            boot_generation,
            role,
            lifecycle_epoch,
        })
    }

    /// 归还尚未形成 boot launch draft 的 exact 容量。全部 local/production 状态先只读
    /// 核对；commit 后四类对象 generation 同步推进，旧 token 不可重放，Building AS 仍由
    /// materializer 随后使用唯一地址空间回滚原语释放。
    pub(crate) fn abort_boot_root_launch_capacity(
        &mut self,
        prepared: PreparedBootLaunchCapacity,
    ) -> Result<(), (KernelStatus, PreparedBootLaunchCapacity)> {
        if let Err(status) = self.preflight_boot_root_launch_capacity_abort(&prepared) {
            return Err((status, prepared));
        }
        let PreparedBootLaunchCapacity {
            process_slot,
            thread_slot,
            permit_slot,
            authority_slot,
            process,
            thread,
            permit,
            authority,
            ..
        } = prepared;
        self.publication
            .abort_reserved_launch_slots(process, thread);
        self.processes[process_slot] = if process.generation == u32::MAX {
            ProcessSlot::Retired
        } else {
            ProcessSlot::Vacant {
                next_generation: process.generation + 1,
            }
        };
        self.threads[thread_slot] = if thread.generation == u32::MAX {
            ThreadSlot::Retired
        } else {
            ThreadSlot::Vacant {
                next_generation: thread.generation + 1,
            }
        };
        self.recycle_permit_slot(permit_slot, permit.generation);
        self.authorities[authority_slot] = if authority.generation == u32::MAX {
            LaunchAuthoritySlot::Retired
        } else {
            LaunchAuthoritySlot::Vacant {
                next_generation: authority.generation + 1,
            }
        };
        Ok(())
    }

    fn preflight_boot_root_launch_capacity_abort(
        &mut self,
        prepared: &PreparedBootLaunchCapacity,
    ) -> Result<(), KernelStatus> {
        let PreparedBootLaunchCapacity {
            process_slot,
            thread_slot,
            permit_slot,
            authority_slot,
            process,
            thread,
            permit,
            authority,
            address_space,
            boot_generation,
            role,
            ..
        } = *prepared;
        if self.address_space_phase(
            ObjectRef::new(
                HandleType::AddressSpace,
                address_space.slot,
                address_space.generation,
            )
            .expect("reserved boot AddressSpace generation is non-zero"),
        )? != AddressSpacePhase::Building
            || !matches!(
                self.processes[process_slot],
                ProcessSlot::BootReserved {
                    generation,
                    boot_generation: found_generation,
                    role: found_role,
                } if generation == process.generation
                    && found_generation == boot_generation
                    && found_role == role
            )
            || !matches!(
                self.threads[thread_slot],
                ThreadSlot::BootReserved {
                    generation,
                    process: owner,
                    boot_generation: found_generation,
                    role: found_role,
                } if generation == thread.generation
                    && owner == process
                    && found_generation == boot_generation
                    && found_role == role
            )
            || !matches!(
                self.permits[permit_slot],
                PermitSlot::BootReserved {
                    generation,
                    process: owner,
                    boot_generation: found_generation,
                    role: found_role,
                } if generation == permit.generation
                    && owner == process
                    && found_generation == boot_generation
                    && found_role == role
            )
            || !matches!(
                self.authorities[authority_slot],
                LaunchAuthoritySlot::BootReserved {
                    generation,
                    boot_generation: found_generation,
                    role: found_role,
                } if generation == authority.generation
                    && found_generation == boot_generation
                    && found_role == role
            )
            || !self.publication.handles(process_slot).is_quiescent()
        {
            return Err(KernelStatus::StalePermit);
        }
        self.publication
            .preflight_abort_reserved_launch_slots(process, thread)?;
        Ok(())
    }

    /// 对一个 exact sealed BootRoot 做无副作用 launch-draft 预检。调用方必须先为整代
    /// canonical roots 全部取得 plan；任一失败时仍可用原 capacity tokens 原样回滚。
    pub(crate) fn prepare_boot_root_launch_draft(
        &mut self,
        prepared: &PreparedBootLaunchCapacity,
        spec: BootRootLaunchSpec,
    ) -> Result<PreparedBootRootLaunchPlan, KernelStatus> {
        let PreparedBootLaunchCapacity {
            process_slot,
            thread_slot,
            permit_slot,
            authority_slot,
            process,
            thread,
            permit,
            authority,
            address_space,
            boot_generation,
            role,
            lifecycle_epoch,
        } = *prepared;
        if spec.context.process != process
            || spec.context.subject
                != (ExecutionSubject::BootRoot {
                    generation: boot_generation,
                    role,
                })
            || spec.context.workspace.generation == 0
            || spec.abi_revision != KERNEL_ABI_REVISION
            || spec.execution_class != ExecutionClass::NativeRv64Integer
            || !spec.deadline.is_well_formed()
            || usize::try_from(spec.initial_handle_count).map_or(true, |count| count > HANDLES)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let scope = LaunchAuthorityScope {
            issuer: IssuerClass::BootServiceSet,
            subject: spec.context.subject,
            workspace: spec.context.workspace,
            abi_revision: spec.abi_revision,
            execution_class: spec.execution_class,
            deadline: spec.deadline,
            draft_budget: 1,
            resource_budget: spec.initial_handle_count,
        };
        if !scope.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if !self.publication.handles(process_slot).is_quiescent()
            || self.publication.handles(process_slot).available()
                < spec.initial_handle_count as usize
        {
            return Err(KernelStatus::ResourceExhausted);
        }
        if !matches!(
            self.processes[process_slot],
            ProcessSlot::BootReserved {
                generation,
                boot_generation: found_generation,
                role: found_role,
            } if generation == process.generation
                && found_generation == boot_generation
                && found_role == role
        ) || !matches!(
            self.threads[thread_slot],
            ThreadSlot::BootReserved {
                generation,
                process: owner,
                boot_generation: found_generation,
                role: found_role,
            } if generation == thread.generation
                && owner == process
                && found_generation == boot_generation
                && found_role == role
        ) || !matches!(
            self.permits[permit_slot],
            PermitSlot::BootReserved {
                generation,
                process: owner,
                boot_generation: found_generation,
                role: found_role,
            } if generation == permit.generation
                && owner == process
                && found_generation == boot_generation
                && found_role == role
        ) || !matches!(
            self.authorities[authority_slot],
            LaunchAuthoritySlot::BootReserved {
                generation,
                boot_generation: found_generation,
                role: found_role,
            } if generation == authority.generation
                && found_generation == boot_generation
                && found_role == role
        ) {
            return Err(KernelStatus::StalePermit);
        }

        let space_slot = self.locate_address_space(address_space)?;
        let (root, layout) = match self.address_spaces[space_slot] {
            AddressSpaceSlot::InitialLayoutSealed { root, layout, .. } => (root, layout),
            AddressSpaceSlot::DraftBound { .. }
            | AddressSpaceSlot::Live { .. }
            | AddressSpaceSlot::Frozen { .. }
            | AddressSpaceSlot::DetachPrepared { .. }
            | AddressSpaceSlot::DetachedAwaitingScrub { .. }
            | AddressSpaceSlot::TerminalRollback { .. } => {
                return Err(KernelStatus::AlreadyCompleted)
            }
            AddressSpaceSlot::Building { .. } => return Err(KernelStatus::InvalidDescriptor),
            AddressSpaceSlot::Vacant { .. }
            | AddressSpaceSlot::Reclaimed { .. }
            | AddressSpaceSlot::Retired => unreachable!("located AddressSpace must be occupied"),
        };
        if layout.seal.launch_operation != spec.launch
            || layout.seal.assembly_revision != spec.assembly
            || layout.seal.pager
                != (InitialPagerMode::BootWired {
                    generation: boot_generation,
                    role,
                })
        {
            return Err(KernelStatus::OperationDenied);
        }
        let plan = InitialThreadPlan {
            entry: spec.entry,
            entry_offset: spec.entry_offset,
            stack: spec.stack,
            initial_sp_offset: spec.initial_sp_offset,
            tls: spec.tls,
            tls_offset: spec.tls_offset,
            execution_class: spec.execution_class,
            layout_seal_generation: layout.seal.generation,
            layout_seal_digest: initial_layout_seal_digest(&layout.seal),
            pager: layout.seal.pager,
        };
        self.validate_layout_snapshot(layout, root, &plan, spec.launch)?;
        self.publication
            .preflight_abort_reserved_launch_slots(process, thread)?;

        let context = ExecutionContext {
            subject: spec.context.subject,
            workspace: spec.context.workspace,
            package_instance: spec.context.package_instance,
        };
        Ok(PreparedBootRootLaunchPlan {
            process_slot,
            thread_slot,
            permit_slot,
            authority_slot,
            process,
            thread,
            permit,
            authority,
            address_space,
            lifecycle_epoch,
            image: PreparedImage {
                context,
                plan,
                address_space,
                thread,
                abi_revision: spec.abi_revision,
            },
            issuer: PermitIssuer::BootServiceSet {
                generation: boot_generation,
            },
            launch: spec.launch,
            scope,
        })
    }

    /// 整代 preflight 成功后的单 root 不可失败提交。调用者必须按 canonical root 顺序
    /// 消费每个 exact capacity token，且不得在中途离开 lifecycle gate。
    pub(crate) fn commit_boot_root_launch_draft(
        &mut self,
        prepared: PreparedBootLaunchCapacity,
        plan: PreparedBootRootLaunchPlan,
    ) -> BootRootLaunchDraft {
        assert_eq!(prepared.process_slot, plan.process_slot);
        assert_eq!(prepared.thread_slot, plan.thread_slot);
        assert_eq!(prepared.permit_slot, plan.permit_slot);
        assert_eq!(prepared.authority_slot, plan.authority_slot);
        assert_eq!(prepared.process, plan.process);
        assert_eq!(prepared.thread, plan.thread);
        assert_eq!(prepared.permit, plan.permit);
        assert_eq!(prepared.authority, plan.authority);
        assert_eq!(prepared.address_space, plan.address_space);
        assert_eq!(prepared.lifecycle_epoch, plan.lifecycle_epoch);

        let space_slot = prepared.address_space.slot as usize;
        let (generation, asid, root, layout) = match self.address_spaces[space_slot] {
            AddressSpaceSlot::InitialLayoutSealed {
                generation,
                asid,
                root,
                layout,
            } => (generation, asid, root, layout),
            _ => unreachable!("whole-generation preflight fixed sealed AddressSpace state"),
        };
        self.address_spaces[space_slot] = AddressSpaceSlot::DraftBound {
            generation,
            asid,
            root,
            layout,
            process: plan.process,
        };
        self.processes[plan.process_slot] = ProcessSlot::Prepared {
            generation: plan.process.generation,
            lifecycle_epoch: plan.lifecycle_epoch,
            image: plan.image,
            permit: Some(plan.permit),
        };
        self.threads[plan.thread_slot] = ThreadSlot::Created {
            generation: plan.thread.generation,
            process: plan.process,
            execution_class: plan.image.plan.execution_class,
        };
        self.permits[plan.permit_slot] = PermitSlot::Prepared {
            generation: plan.permit.generation,
            issuer: plan.issuer,
            launch: plan.launch,
            process: plan.process,
            lifecycle_epoch: plan.lifecycle_epoch,
            authority: plan.authority,
            authority_generation: AuthorityGeneration::new(plan.authority.generation as u64)
                .expect("reserved authority generation is non-zero"),
            revocation_epoch: 0,
            boot_observation: BootPermitObservation::Unissued,
            coordinator: None,
            plan: plan.image.plan,
            address_space: plan.address_space,
            context: plan.image.context,
            abi_revision: plan.image.abi_revision,
        };
        self.authorities[plan.authority_slot] = LaunchAuthoritySlot::Occupied {
            generation: plan.authority.generation,
            revocation_epoch: 0,
            drafts_remaining: 0,
            staged: 0,
            scope: plan.scope,
        };
        BootRootLaunchDraft {
            process_slot: plan.process_slot,
            permit_slot: plan.permit_slot,
            process: plan.process,
            thread: plan.thread,
            permit: plan.permit,
            authority: plan.authority,
            address_space: plan.address_space,
            boot_generation: prepared.boot_generation,
            role: prepared.role,
            lifecycle_epoch: plan.lifecycle_epoch,
            launch: plan.launch,
            context: BoundExecutionContext {
                subject: plan.image.context.subject,
                workspace: plan.image.context.workspace,
                package_instance: plan.image.context.package_instance,
                process: plan.process,
            },
        }
    }

    /// 从目标 root 自己的 exact lifecycle draft 产生 ProcessSelf observation。
    /// Process 的存在由 lifecycle/D90 拥有；该 reservation 只拥有一个观察引用。
    pub(crate) fn prepare_boot_process_self_handle(
        &self,
        draft: &BootRootLaunchDraft,
        target_slot: u32,
        bounds: GrantBounds,
    ) -> Result<PreparedBootInitialHandle, KernelStatus> {
        self.validate_boot_launch_draft(draft)?;
        if bounds.rights.bits() == 0
            || bounds.operation_budget_ceiling == 0
            || bounds.delegation_depth != 0
            || bounds.deadline.ticks == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let revocation = self.boot_process_revocation(draft.process, draft.lifecycle_epoch)?;
        PreparedBootInitialHandle::from_typed_producer(
            target_slot,
            draft.process,
            GrantCeiling::new(bounds, revocation),
        )
    }

    /// 为一个 non-PM root 的 exact Prepared StartPermit 建立唯一、尚未发布的 PM
    /// observation reservation。semantic verifier 已证明 target 是 PM、source 是 non-PM；
    /// lifecycle 在此重新绑定同代 exact drafts 和 owner Process。
    pub(crate) fn prepare_boot_root_start_permit_handle(
        &mut self,
        owner: &BootRootLaunchDraft,
        source: &BootRootLaunchDraft,
        target_slot: u32,
        bounds: GrantBounds,
    ) -> Result<PreparedBootInitialHandle, KernelStatus> {
        self.validate_boot_launch_draft(owner)?;
        self.validate_boot_launch_draft(source)?;
        if owner.boot_generation != source.boot_generation
            || owner.process == source.process
            || owner.permit == source.permit
            || bounds.rights != Rights::NONE
            || bounds.operation_budget_ceiling != 0
            || bounds.delegation_depth != 0
            || bounds.deadline.ticks == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let revocation = self.boot_permit_revocation(source.permit)?;
        let prepared = PreparedBootInitialHandle::from_typed_producer(
            target_slot,
            source.permit,
            GrantCeiling::new(bounds, revocation),
        )?;
        match &mut self.permits[source.permit_slot] {
            PermitSlot::Prepared {
                boot_observation: observation,
                ..
            } if *observation == BootPermitObservation::Unissued => {
                *observation = BootPermitObservation::Reserved {
                    owner: owner.process,
                };
            }
            _ => return Err(KernelStatus::OperationDenied),
        }
        Ok(prepared)
    }

    /// Whole-generation producer preflight 在 table staging 前失败时，把 lifecycle-owned
    /// observation 原样退回。非 lifecycle object 必须由其自己的 authority 处理，错误时
    /// token 原样返回，避免调用方误丢 owned reference。
    pub(crate) fn preflight_return_unstaged_boot_lifecycle_handle(
        &self,
        owner: &BootRootLaunchDraft,
        prepared: &PreparedBootInitialHandle,
    ) -> Result<(), KernelStatus> {
        let object = prepared.object();
        self.validate_boot_initial_handle_owner(owner.process, object)?;
        match object.kind {
            HandleType::Process | HandleType::StartPermit => Ok(()),
            _ => Err(KernelStatus::WrongHandleType),
        }
    }

    pub(crate) fn commit_return_unstaged_boot_lifecycle_handle(
        &mut self,
        owner: &BootRootLaunchDraft,
        prepared: PreparedBootInitialHandle,
    ) {
        match prepared.object().kind {
            HandleType::Process => {}
            HandleType::StartPermit => {
                self.return_boot_permit_observation(owner.process, prepared.object())
            }
            _ => unreachable!("return preflight fixed lifecycle handle kind"),
        }
    }

    /// BootStaged grant recheck 的 lifecycle 侧只读入口。调用方必须同时持有目标
    /// Process gate；owner 防止把另一 root 的 ProcessSelf 或已预留给另一 PM 的 permit
    /// 放进当前表。
    pub(crate) fn boot_lifecycle_current_revocation(
        &self,
        owner: ObjectRef,
        object: ObjectRef,
    ) -> Result<RevocationStamp, KernelStatus> {
        self.validate_boot_initial_handle_owner(owner, object)?;
        match object.kind {
            HandleType::Process => {
                let slot = self.locate_process(object)?;
                let lifecycle_epoch = match self.processes[slot] {
                    ProcessSlot::Prepared {
                        lifecycle_epoch, ..
                    } => lifecycle_epoch,
                    ProcessSlot::Live { fact, .. } => fact.lifecycle_epoch,
                    _ => return Err(KernelStatus::OperationDenied),
                };
                self.boot_process_revocation(object, lifecycle_epoch)
            }
            HandleType::StartPermit => self.boot_permit_revocation(object),
            _ => Err(KernelStatus::WrongHandleType),
        }
    }

    fn validate_boot_launch_draft(&self, draft: &BootRootLaunchDraft) -> Result<(), KernelStatus> {
        if !matches!(
            self.processes[draft.process_slot],
            ProcessSlot::Prepared {
                generation,
                lifecycle_epoch,
                image,
                permit: Some(permit),
            } if generation == draft.process.generation
                && lifecycle_epoch == draft.lifecycle_epoch
                && image.thread == draft.thread
                && image.address_space == draft.address_space
                && image.context.subject == draft.context.subject
                && image.context.workspace == draft.context.workspace
                && image.context.package_instance == draft.context.package_instance
                && draft.context.process == draft.process
                && permit == draft.permit
        ) || !matches!(
            self.permits[draft.permit_slot],
            PermitSlot::Prepared {
                generation,
                issuer: PermitIssuer::BootServiceSet { generation: boot },
                launch,
                process,
                lifecycle_epoch,
                authority,
                coordinator,
                address_space,
                boot_observation,
                ..
            } if generation == draft.permit.generation
                && boot == draft.boot_generation
                && launch == draft.launch
                && process == draft.process
                && lifecycle_epoch == draft.lifecycle_epoch
                && authority == draft.authority
                && address_space == draft.address_space
                && match (coordinator, boot_observation) {
                    (
                        None,
                        BootPermitObservation::Unissued
                        | BootPermitObservation::Reserved { .. },
                    ) => true,
                    (
                        Some(owner),
                        BootPermitObservation::Published {
                            owner: published_owner,
                        },
                    ) => owner == published_owner,
                    _ => false,
                }
        ) || !matches!(
            self.authorities[draft.authority.slot as usize],
            LaunchAuthoritySlot::Occupied {
                generation,
                scope: LaunchAuthorityScope {
                    issuer: IssuerClass::BootServiceSet,
                    subject: ExecutionSubject::BootRoot { generation: boot, role },
                    ..
                },
                ..
            } if generation == draft.authority.generation
                && boot == draft.boot_generation
                && role == draft.role
        ) {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    fn boot_launch_draft_from_ledger(
        &self,
        root: BootRootStartPlan,
    ) -> Result<BootRootLaunchDraft, KernelStatus> {
        let process = root.process();
        let thread = root.thread();
        let permit = root.permit();
        if process.kind != HandleType::Process
            || thread.kind != HandleType::Thread
            || permit.kind != HandleType::StartPermit
            || process.generation == 0
            || thread.generation == 0
            || permit.generation == 0
            || root.context().process != process
            || root.initial_handle_table().bytes() == [0; 32]
            || root.initial_layout_seal_digest() == [0; 32]
        {
            return Err(KernelStatus::StalePermit);
        }
        let process_slot = self.locate_process(process)?;
        let permit_slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        let (found_thread, found_address_space, found_context) = match self.processes[process_slot]
        {
            ProcessSlot::Prepared {
                generation,
                lifecycle_epoch,
                image,
                permit: Some(found_permit),
            } if generation == process.generation
                && lifecycle_epoch == root.lifecycle_epoch()
                && found_permit == permit =>
            {
                (image.thread, image.address_space, image.context)
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        if found_thread != thread
            || found_address_space != root.address_space()
            || found_context.subject != root.context().subject
            || found_context.workspace != root.context().workspace
            || found_context.package_instance != root.context().package_instance
        {
            return Err(KernelStatus::StalePermit);
        }
        let (authority, launch, thread_plan) = match self.permits[permit_slot] {
            PermitSlot::Prepared {
                generation,
                issuer: PermitIssuer::BootServiceSet { generation: boot },
                launch,
                process: found_process,
                lifecycle_epoch,
                authority,
                plan,
                address_space,
                ..
            } if generation == permit.generation
                && boot == root.generation()
                && found_process == process
                && lifecycle_epoch == root.lifecycle_epoch()
                && authority == root.launch_authority()
                && launch == root.launch_operation()
                && address_space == root.address_space() =>
            {
                (authority, launch, plan)
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        if thread_plan.layout_seal_digest != root.initial_layout_seal_digest() {
            return Err(KernelStatus::StalePermit);
        }
        let authority_slot = self.locate_launch_authority(authority)?;
        if !matches!(
            self.authorities[authority_slot],
            LaunchAuthoritySlot::Occupied {
                generation,
                scope: LaunchAuthorityScope {
                    issuer: IssuerClass::BootServiceSet,
                    subject: ExecutionSubject::BootRoot { generation: boot, role },
                    ..
                },
                ..
            } if generation == authority.generation
                && boot == root.generation()
                && role == root.role()
        ) {
            return Err(KernelStatus::StalePermit);
        }
        let draft = BootRootLaunchDraft {
            process_slot,
            permit_slot,
            process,
            thread,
            permit,
            authority,
            address_space: root.address_space(),
            boot_generation: root.generation(),
            role: root.role(),
            lifecycle_epoch: root.lifecycle_epoch(),
            launch,
            context: root.context(),
        };
        self.validate_boot_launch_draft(&draft)?;
        Ok(draft)
    }

    fn boot_process_revocation(
        &self,
        process: ObjectRef,
        expected_epoch: LifecycleEpoch,
    ) -> Result<RevocationStamp, KernelStatus> {
        let slot = self.locate_process(process)?;
        let found_epoch = match self.processes[slot] {
            ProcessSlot::Prepared {
                lifecycle_epoch, ..
            } => lifecycle_epoch,
            ProcessSlot::Live { fact, .. } => fact.lifecycle_epoch,
            ProcessSlot::ExitPending { .. }
            | ProcessSlot::Reclaiming { .. }
            | ProcessSlot::StartFailed { .. } => return Err(KernelStatus::ProcessExiting),
            ProcessSlot::Draft { .. } | ProcessSlot::BootReserved { .. } => {
                return Err(KernelStatus::OperationDenied)
            }
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        };
        if found_epoch != expected_epoch {
            return Err(KernelStatus::StaleHandle);
        }
        Ok(RevocationStamp::new(
            object_revocation_authority(process)?,
            expected_epoch.raw(),
        ))
    }

    fn boot_permit_revocation(&self, permit: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        let permit_slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        let (authority, authority_generation) = match self.permits[permit_slot] {
            PermitSlot::Prepared {
                authority,
                authority_generation,
                boot_observation:
                    BootPermitObservation::Unissued
                    | BootPermitObservation::Reserved { .. }
                    | BootPermitObservation::Published { .. },
                ..
            } => (authority, authority_generation),
            _ => return Err(KernelStatus::OperationDenied),
        };
        let authority_slot = self.locate_launch_authority(authority)?;
        let revocation_epoch = match self.authorities[authority_slot] {
            LaunchAuthoritySlot::Occupied {
                generation,
                revocation_epoch,
                ..
            } if AuthorityGeneration::new(generation as u64) == Some(authority_generation) => {
                revocation_epoch
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        Ok(RevocationStamp::new(
            object_revocation_authority(authority)?,
            u64::from(revocation_epoch),
        ))
    }

    /// 对一个 boot draft 的完整 typed InitialHandle set 做无副作用核对。这里不接受
    /// caller/source table，也不允许把控制该 root 的 exact permit 锁进自己的目标表。
    pub(crate) fn prepare_boot_root_handle_staging(
        &mut self,
        draft: &BootRootLaunchDraft,
        prepared: &[Option<PreparedBootInitialHandle>],
    ) -> Result<PreparedBootRootHandleStaging, KernelStatus> {
        let expected_count = prepared.len();
        let image = match self.processes[draft.process_slot] {
            ProcessSlot::Prepared {
                generation,
                lifecycle_epoch,
                image,
                permit: Some(permit),
            } if generation == draft.process.generation
                && lifecycle_epoch == draft.lifecycle_epoch
                && permit == draft.permit
                && image.thread == draft.thread
                && image.address_space == draft.address_space =>
            {
                image
            }
            ProcessSlot::Live { .. } => return Err(KernelStatus::AlreadyCompleted),
            _ => return Err(KernelStatus::StalePermit),
        };
        if image.context.subject
            != (ExecutionSubject::BootRoot {
                generation: draft.boot_generation,
                role: draft.role,
            })
            || prepared
                .iter()
                .flatten()
                .any(|item| item.object() == draft.permit)
        {
            return Err(KernelStatus::OperationDenied);
        }
        for item in prepared.iter().flatten() {
            self.validate_boot_initial_handle_owner(draft.process, item.object())?;
        }
        if !matches!(
            self.permits[draft.permit_slot],
            PermitSlot::Prepared {
                issuer: PermitIssuer::BootServiceSet { generation },
                process,
                lifecycle_epoch,
                authority,
                coordinator: None,
                ..
            } if generation == draft.boot_generation
                && process == draft.process
                && lifecycle_epoch == draft.lifecycle_epoch
                && authority == draft.authority
        ) {
            return Err(KernelStatus::StalePermit);
        }
        let authority_slot = self.locate_launch_authority(draft.authority)?;
        let expected_budget = match self.authorities[authority_slot] {
            LaunchAuthoritySlot::Occupied {
                generation,
                revocation_epoch: 0,
                drafts_remaining: 0,
                staged: 0,
                scope:
                    LaunchAuthorityScope {
                        issuer: IssuerClass::BootServiceSet,
                        subject:
                            ExecutionSubject::BootRoot {
                                generation: boot,
                                role,
                            },
                        resource_budget,
                        ..
                    },
            } if generation == draft.authority.generation
                && boot == draft.boot_generation
                && role == draft.role =>
            {
                resource_budget
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        if usize::try_from(expected_budget).ok() != Some(expected_count) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        preflight_boot_initial_handles(
            self.publication.handles(draft.process_slot),
            draft.permit,
            prepared,
        )?;
        Ok(PreparedBootRootHandleStaging {
            process_slot: draft.process_slot,
            authority_slot,
            process: draft.process,
            permit: draft.permit,
            authority: draft.authority,
            expected_count,
        })
    }

    /// 整代 preflight 后的单 root 不可失败提交。producer-owned reservations 只进入该
    /// Process 已预留的唯一 table，仍没有 RawHandle 或 coordinator observation。
    pub(crate) fn commit_boot_root_handle_staging(
        &mut self,
        draft: &BootRootLaunchDraft,
        plan: PreparedBootRootHandleStaging,
        prepared: &mut [Option<PreparedBootInitialHandle>],
    ) -> HandleTableSnapshotId {
        assert_eq!(draft.process_slot, plan.process_slot);
        assert_eq!(draft.process, plan.process);
        assert_eq!(draft.permit, plan.permit);
        assert_eq!(draft.authority, plan.authority);
        assert_eq!(prepared.len(), plan.expected_count);
        let committed = commit_boot_initial_handles(
            self.publication.handles_mut(plan.process_slot),
            plan.permit,
            prepared,
        );
        assert_eq!(committed, plan.expected_count);
        match &mut self.authorities[plan.authority_slot] {
            LaunchAuthoritySlot::Occupied { staged, .. } => {
                *staged = u32::try_from(committed)
                    .expect("boot handle plan is bounded by the authority resource budget")
            }
            _ => unreachable!("boot handle staging preflight fixed exact authority"),
        }
        let snapshot = self.publication.handles(plan.process_slot).snapshot_id();
        assert_ne!(
            snapshot.bytes(),
            [0; 32],
            "a committed BootStaged table must have a non-zero content identity"
        );
        snapshot
    }

    /// 返回 exact BootStaged table 的 content-addressed identity。零值不能进入 root receipt；
    /// 这只是 audit/provenance，不替代 live table 或 object authority recheck。
    pub(crate) fn boot_root_initial_handle_snapshot(
        &self,
        draft: &BootRootLaunchDraft,
    ) -> Result<HandleTableSnapshotId, KernelStatus> {
        let expected_count = match self.authorities[draft.authority.slot as usize] {
            LaunchAuthoritySlot::Occupied {
                generation,
                staged,
                scope:
                    LaunchAuthorityScope {
                        issuer: IssuerClass::BootServiceSet,
                        subject:
                            ExecutionSubject::BootRoot {
                                generation: boot,
                                role,
                            },
                        resource_budget,
                        ..
                    },
                ..
            } if generation == draft.authority.generation
                && boot == draft.boot_generation
                && role == draft.role
                && staged == resource_budget =>
            {
                staged as usize
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        preflight_abort_boot_initial_handles(
            self.publication.handles(draft.process_slot),
            draft.permit,
            expected_count,
        )?;
        let snapshot = self.publication.handles(draft.process_slot).snapshot_id();
        if snapshot.bytes() == [0; 32] {
            Err(KernelStatus::InvalidDescriptor)
        } else {
            Ok(snapshot)
        }
    }

    /// Boot prepublication handback 前先验证 target table 仍是 exact BootStaged set。
    pub(crate) fn prepare_boot_root_handle_abort(
        &mut self,
        draft: &BootRootLaunchDraft,
    ) -> Result<PreparedBootRootHandleAbort, KernelStatus> {
        let authority_slot = self.locate_launch_authority(draft.authority)?;
        let expected_count = match self.authorities[authority_slot] {
            LaunchAuthoritySlot::Occupied {
                generation,
                revocation_epoch: 0,
                drafts_remaining: 0,
                staged,
                scope:
                    LaunchAuthorityScope {
                        issuer: IssuerClass::BootServiceSet,
                        subject:
                            ExecutionSubject::BootRoot {
                                generation: boot,
                                role,
                            },
                        resource_budget,
                        ..
                    },
            } if generation == draft.authority.generation
                && boot == draft.boot_generation
                && role == draft.role
                && staged == resource_budget =>
            {
                staged as usize
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        preflight_abort_boot_initial_handles(
            self.publication.handles(draft.process_slot),
            draft.permit,
            expected_count,
        )?;
        let mut initial_objects = [None; MAX_INITIAL_HANDLE_ENTRIES];
        let mut initial_object_count = 0usize;
        for_each_staged_grant(
            self.publication.handles(draft.process_slot),
            draft.permit,
            |view| {
                self.validate_boot_initial_handle_owner(draft.process, view.capability.object)?;
                let target = initial_objects
                    .get_mut(initial_object_count)
                    .ok_or(KernelStatus::ResourceExhausted)?;
                *target = Some(view.capability.object);
                initial_object_count += 1;
                Ok(())
            },
        )?;
        if initial_object_count != expected_count {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedBootRootHandleAbort {
            process_slot: draft.process_slot,
            authority_slot,
            process: draft.process,
            permit: draft.permit,
            expected_count,
            initial_objects,
        })
    }

    pub(crate) fn prepare_boot_root_handle_abort_from_ledger(
        &mut self,
        root: BootRootStartPlan,
    ) -> Result<PreparedBootRootHandleAbort, KernelStatus> {
        let draft = self.boot_launch_draft_from_ledger(root)?;
        self.prepare_boot_root_handle_abort(&draft)
    }

    /// [`Self::prepare_boot_root_handle_abort`] 后的不可失败提交。完成后原有 launch
    /// handback 会再次要求 quiescent table，因而不能绕过本步骤直接进入 D90。
    pub(crate) fn commit_boot_root_handle_abort<O: ObjectAccess>(
        &mut self,
        plan: PreparedBootRootHandleAbort,
        objects: &mut O,
    ) -> usize {
        let mut released_objects = [None; HANDLES];
        let released = take_aborted_boot_initial_handles(
            self.publication.handles_mut(plan.process_slot),
            plan.permit,
            plan.expected_count,
            &mut released_objects,
        );
        for (index, object) in released_objects[..released]
            .iter()
            .flatten()
            .copied()
            .enumerate()
        {
            assert_eq!(
                plan.initial_objects[plan.expected_count - index - 1],
                Some(object),
                "boot handle abort must consume the preflighted object sequence in reverse slot order"
            );
            match object.kind {
                HandleType::Process => {
                    debug_assert_eq!(object, plan.process);
                    // ProcessSelf observation does not own Process lifetime.
                }
                HandleType::StartPermit => {
                    self.return_boot_permit_observation(plan.process, object);
                }
                _ => objects.release(object),
            }
        }
        match &mut self.authorities[plan.authority_slot] {
            LaunchAuthoritySlot::Occupied { staged, .. } => *staged = 0,
            _ => unreachable!("boot handle abort preflight fixed exact authority"),
        }
        released
    }

    fn validate_boot_initial_handle_owner(
        &self,
        owner: ObjectRef,
        object: ObjectRef,
    ) -> Result<(), KernelStatus> {
        match object.kind {
            HandleType::Process if object == owner => {
                let slot = self.locate_process(object)?;
                if matches!(
                    self.processes[slot],
                    ProcessSlot::Prepared { .. } | ProcessSlot::Live { .. }
                ) {
                    Ok(())
                } else {
                    Err(KernelStatus::OperationDenied)
                }
            }
            HandleType::Process => Err(KernelStatus::OperationDenied),
            HandleType::StartPermit => {
                let slot = self
                    .locate_permit(object)
                    .map_err(map_permit_locate_error)?;
                if matches!(
                    self.permits[slot],
                    PermitSlot::Prepared {
                        boot_observation: BootPermitObservation::Reserved { owner: found },
                        ..
                    } if found == owner
                ) {
                    Ok(())
                } else {
                    Err(KernelStatus::OperationDenied)
                }
            }
            _ => Ok(()),
        }
    }

    fn return_boot_permit_observation(&mut self, owner: ObjectRef, permit: ObjectRef) {
        let slot = permit.slot as usize;
        match &mut self.permits[slot] {
            PermitSlot::Prepared {
                generation,
                boot_observation,
                ..
            } if *generation == permit.generation
                && *boot_observation == BootPermitObservation::Reserved { owner } =>
            {
                *boot_observation = BootPermitObservation::Unissued;
            }
            _ => unreachable!("boot handle abort preflight fixed exact permit observation"),
        }
    }

    /// 只读核对尚未被任何外部观察/initial-handle staging/StartCommit 消费的 boot draft。
    pub(crate) fn prepare_boot_root_launch_handback(
        &mut self,
        draft: &BootRootLaunchDraft,
    ) -> Result<PreparedBootRootLaunchHandback, KernelStatus> {
        let image = match self.processes[draft.process_slot] {
            ProcessSlot::Prepared {
                generation,
                lifecycle_epoch,
                image,
                permit: Some(permit),
            } if generation == draft.process.generation
                && lifecycle_epoch == draft.lifecycle_epoch
                && permit == draft.permit
                && image.thread == draft.thread
                && image.address_space == draft.address_space =>
            {
                image
            }
            ProcessSlot::Live { .. } => return Err(KernelStatus::AlreadyCompleted),
            _ => return Err(KernelStatus::StalePermit),
        };
        let (layout, asid, root) = match self.address_spaces[draft.address_space.slot as usize] {
            AddressSpaceSlot::DraftBound {
                generation,
                asid,
                root,
                layout,
                process,
            } if generation == draft.address_space.generation && process == draft.process => {
                (layout, asid, root)
            }
            AddressSpaceSlot::Live { .. } | AddressSpaceSlot::Frozen { .. } => {
                return Err(KernelStatus::AlreadyCompleted)
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        if !matches!(
            self.permits[draft.permit_slot],
            PermitSlot::Prepared {
                issuer: PermitIssuer::BootServiceSet { generation },
                launch,
                process,
                lifecycle_epoch,
                authority,
                coordinator: None,
                address_space,
                boot_observation: BootPermitObservation::Unissued,
                ..
            } if generation == draft.boot_generation
                && launch == draft.launch
                && process == draft.process
                && lifecycle_epoch == draft.lifecycle_epoch
                && authority == draft.authority
                && address_space == draft.address_space
        ) || !matches!(
            self.authorities[draft.authority.slot as usize],
            LaunchAuthoritySlot::Occupied {
                generation,
                revocation_epoch: 0,
                drafts_remaining: 0,
                staged: 0,
                scope: LaunchAuthorityScope {
                    issuer: IssuerClass::BootServiceSet,
                    subject: ExecutionSubject::BootRoot { generation: boot, role },
                    draft_budget: 1,
                    ..
                },
            } if generation == draft.authority.generation
                && boot == draft.boot_generation
                && role == draft.role
        ) || !self.publication.handles(draft.process_slot).is_quiescent()
        {
            return Err(KernelStatus::StalePermit);
        }
        self.validate_layout_snapshot(layout, root, &image.plan, draft.launch)?;
        ProcessPublicationAccess::preflight_commit(self, draft.process, draft.thread)?;
        self.publication
            .preflight_commit(draft.process, draft.thread)?;
        Ok(PreparedBootRootLaunchHandback {
            process: draft.process,
            thread: draft.thread,
            permit: draft.permit,
            authority: draft.authority,
            address_space: draft.address_space,
            lifecycle_epoch: draft.lifecycle_epoch,
            layout,
            asid,
            root,
            context: image.context,
        })
    }

    /// handback 的不可失败提交：先把 AS 交回 sealed-unbound，再将 launch 送入正式
    /// StartFailed/D90 路径。页面与 mapping 在这里保持不变。
    pub(crate) fn commit_boot_root_launch_handback(
        &mut self,
        draft: BootRootLaunchDraft,
        prepared: PreparedBootRootLaunchHandback,
    ) -> BootStartFailedHandback {
        assert_eq!(draft.process, prepared.process);
        assert_eq!(draft.thread, prepared.thread);
        assert_eq!(draft.permit, prepared.permit);
        assert_eq!(draft.authority, prepared.authority);
        assert_eq!(draft.address_space, prepared.address_space);
        assert_eq!(draft.lifecycle_epoch, prepared.lifecycle_epoch);

        ProcessPublicationAccess::release_launch_slots(self, draft.process, draft.thread);
        self.publication
            .release_launch_slots(draft.process, draft.thread);
        self.address_spaces[draft.address_space.slot as usize] =
            AddressSpaceSlot::InitialLayoutSealed {
                generation: draft.address_space.generation,
                asid: prepared.asid,
                root: prepared.root,
                layout: prepared.layout,
            };
        self.processes[draft.process_slot] = ProcessSlot::StartFailed {
            generation: draft.process.generation,
            lifecycle_epoch: draft.lifecycle_epoch,
            launch: Some(draft.launch),
            address_space: None,
            context: Some(prepared.context),
            thread: Some(draft.thread),
        };
        self.permits[draft.permit_slot] = PermitSlot::Aborted {
            generation: draft.permit.generation,
            process: draft.process,
            launch: draft.launch,
            authority: draft.authority,
        };
        BootStartFailedHandback {
            process: draft.process,
            authority: draft.authority,
            boot_generation: draft.boot_generation,
            role: draft.role,
            lifecycle_epoch: draft.lifecycle_epoch,
        }
    }

    /// D90 已 finalize exact StartFailed Process 后关闭 root-specific idle authority。
    /// 失败返回原 token，使整代 rollback 可以在同一事实点重试。
    pub(crate) fn close_boot_start_failed_authority(
        &mut self,
        handback: BootStartFailedHandback,
    ) -> Result<(), (KernelStatus, BootStartFailedHandback)> {
        if self.completion_of(handback.process).is_none() {
            return Err((KernelStatus::StalePermit, handback));
        }
        let authority_slot = match self.locate_launch_authority(handback.authority) {
            Ok(slot) => slot,
            Err(status) => return Err((status, handback)),
        };
        if !matches!(
            self.authorities[authority_slot],
            LaunchAuthoritySlot::Occupied {
                generation,
                revocation_epoch: 0,
                drafts_remaining: 1,
                staged: 0,
                scope: LaunchAuthorityScope {
                    issuer: IssuerClass::BootServiceSet,
                    subject: ExecutionSubject::BootRoot { generation: boot, role },
                    draft_budget: 1,
                    ..
                },
            } if generation == handback.authority.generation
                && boot == handback.boot_generation
                && role == handback.role
        ) {
            return Err((KernelStatus::StalePermit, handback));
        }
        self.revoke_launch_authority(handback.authority)
            .expect("preflight fixed exact occupied root authority");
        Ok(())
    }

    /// boot handback 专用的 empty InitialHandleTable 回执门。普通 coordinator 不能只报一个
    /// `ReclaimDomain::HandleTable` 代签；这里同时核对 exact move-only handback、D90
    /// StartFailed 事实与 target table 的真实 quiescent 状态。
    pub(crate) fn record_boot_empty_handle_table_reclaim(
        &mut self,
        handback: &BootStartFailedHandback,
        exit: ExitOperationId,
    ) -> Result<(), KernelStatus> {
        if let Some(completion) = self.completion_of(handback.process) {
            return if completion.exit == exit
                && completion.termination.cause == TerminationCause::StartFailed
                && completion.termination.address_space.is_none()
                && completion.handle_reclaimed
            {
                Ok(())
            } else {
                Err(KernelStatus::AlreadyCompleted)
            };
        }
        let process_slot = self.locate_process(handback.process)?;
        if !self.publication.handles(process_slot).is_quiescent() {
            return Err(KernelStatus::StalePermit);
        }
        match &mut self.processes[process_slot] {
            ProcessSlot::Reclaiming { exit: record, .. }
                if record.operation == exit
                    && record.termination.cause == TerminationCause::StartFailed
                    && record.termination.address_space.is_none() =>
            {
                record.handle_receipt = true;
                Ok(())
            }
            ProcessSlot::Reclaiming { .. } => Err(KernelStatus::AlreadyCompleted),
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// BootRootMaterializer capacity 阶段占住 exact canonical MappingRecord slot。该状态
    /// 参与 AddressSpace mutation gate，但不发布 record，也不允许 seal。
    pub(crate) fn reserve_initial_mapping_slot(
        &mut self,
        space: ObjectRef,
        canonical_slot: usize,
    ) -> Result<PreparedMappingSlot, KernelStatus> {
        let slot = self.locate_address_space_object(space)?;
        let (generation, root, layout_generation, mappings, reservations) =
            match &mut self.address_spaces[slot] {
                AddressSpaceSlot::Building {
                    generation,
                    root,
                    layout_generation,
                    mappings,
                    initial_reservations,
                    ..
                } => (
                    *generation,
                    *root,
                    *layout_generation,
                    mappings,
                    initial_reservations,
                ),
                _ => return Err(KernelStatus::OperationDenied),
            };
        if canonical_slot >= MAX_LAYOUT_MAPPINGS {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if reservations.iter().any(|reservation| {
            matches!(
                reservation,
                InitialMappingReservation::LiveRemovalPrepared { .. }
            )
        }) {
            return Err(KernelStatus::OperationDenied);
        }
        if mappings[canonical_slot].is_some()
            || !matches!(
                reservations[canonical_slot],
                InitialMappingReservation::Vacant
            )
        {
            return Err(KernelStatus::AlreadyCompleted);
        }
        reservations[canonical_slot] = InitialMappingReservation::Reserved { layout_generation };
        Ok(PreparedMappingSlot {
            address_space: AddressSpaceId::new(space.slot, generation)
                .expect("located AddressSpace generation is non-zero"),
            root,
            layout_generation,
            canonical_slot,
        })
    }

    pub(crate) fn abort_initial_mapping_slot(&mut self, prepared: PreparedMappingSlot) {
        let slot = prepared.address_space.slot as usize;
        let AddressSpaceSlot::Building {
            generation,
            root,
            initial_reservations,
            ..
        } = &mut self.address_spaces[slot]
        else {
            unreachable!("mapping-slot token must own a Building AddressSpace")
        };
        assert_eq!(*generation, prepared.address_space.generation);
        assert_eq!(*root, prepared.root);
        assert!(matches!(
            initial_reservations[prepared.canonical_slot],
            InitialMappingReservation::Reserved { layout_generation }
                if layout_generation == prepared.layout_generation
        ));
        initial_reservations[prepared.canonical_slot] = InitialMappingReservation::Vacant;
    }

    /// 为仍由 exact mapping-slot token 占有的 canonical page 预留 VM path/leaf-ledger。
    /// 该入口不接受裸 root：调用方必须证明它仍持有同一 Building AddressSpace 的
    /// `PreparedMappingSlot`，因此 boot journal 不能把另一个 AS 的 leaf 混入事务。
    pub(crate) fn reserve_initial_mapping_leaf(
        &mut self,
        prepared: &PreparedMappingSlot,
        gva: u64,
        resident: vm::ResidentPageId,
        perms: vm::PagePerms,
    ) -> Result<vm::PreparedLeafReservation, KernelStatus> {
        let slot = prepared.address_space.slot as usize;
        let Some(AddressSpaceSlot::Building {
            generation,
            root,
            layout_generation,
            initial_reservations,
            ..
        }) = self.address_spaces.get(slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != prepared.address_space.generation
            || *root != prepared.root
            || !matches!(
                initial_reservations[prepared.canonical_slot],
                InitialMappingReservation::Reserved { layout_generation: found }
                    if found == prepared.layout_generation && found == *layout_generation
            )
        {
            return Err(KernelStatus::StaleHandle);
        }
        self.vm
            .reserve_resident_leaf(prepared.root, gva, resident, perms)
            .map_err(vm_status)
    }

    /// 只消费 exact VM reservation token；调用方随后仍须分别归还 resident 与 mapping
    /// token。顺序由唯一 BootRootMaterializer journal 固定，VM 不反向猜其它 authority。
    pub(crate) fn abort_initial_leaf_reservation(&mut self, prepared: vm::PreparedLeafReservation) {
        self.vm.abort_leaf_reservation(prepared);
    }

    pub(crate) fn bind_initial_mapping_leaf(
        &self,
        prepared: vm::PreparedLeafReservation,
        page: vm::ResolvedResidentPage,
    ) -> Result<vm::PreparedPageMap, (KernelStatus, vm::PreparedLeafReservation)> {
        self.vm
            .bind_resolved_page(prepared, page)
            .map_err(|(error, token)| (vm_status(error), token))
    }

    pub(crate) fn abort_initial_prepared_page_map(&mut self, prepared: vm::PreparedPageMap) {
        self.vm.abort_prepared_map(prepared);
    }

    pub(crate) fn commit_initial_prepared_page_map(&mut self, prepared: vm::PreparedPageMap) {
        self.vm.commit_prepared_map(prepared);
    }

    /// 为 SYSTEM MM 的专用 boot transport projection 预留一个 RO+NX resident leaf。
    /// 该入口不创建 MappingRecord；exact projection 由外层 window journal 保存，并在
    /// [`InitialLayoutSeal`] 中独立绑定。只有仍处 Building 且没有 mapping mutation token
    /// 的 exact AddressSpace 可用。
    pub(crate) fn reserve_boot_import_window_leaf(
        &mut self,
        space: ObjectRef,
        gva: u64,
        mapped_bytes: u64,
        page_index: u32,
        resident: vm::ResidentPageId,
    ) -> Result<vm::PreparedLeafReservation, KernelStatus> {
        let slot = self.locate_address_space_object(space)?;
        let (root, mappings, reservations) = match self.address_spaces[slot] {
            AddressSpaceSlot::Building {
                root,
                mappings,
                initial_reservations,
                ..
            } => (root, mappings, initial_reservations),
            _ => return Err(KernelStatus::OperationDenied),
        };
        if reservations
            .iter()
            .any(|reservation| !matches!(reservation, InitialMappingReservation::Vacant))
        {
            return Err(KernelStatus::OperationDenied);
        }
        validate_boot_import_window_range(gva, mapped_bytes, &mappings)?;
        let offset = u64::from(page_index)
            .checked_mul(vm::PAGE_SIZE)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if offset >= mapped_bytes {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let gva = gva
            .checked_add(offset)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        self.vm
            .reserve_resident_leaf(
                root,
                gva,
                resident,
                vm::PagePerms {
                    read: true,
                    write: false,
                    execute: false,
                },
            )
            .map_err(vm_status)
    }

    pub(crate) fn bind_boot_import_window_leaf(
        &self,
        prepared: vm::PreparedLeafReservation,
        page: vm::ResolvedResidentPage,
    ) -> Result<vm::PreparedPageMap, (KernelStatus, vm::PreparedLeafReservation)> {
        self.vm
            .bind_resolved_page(prepared, page)
            .map_err(|(error, token)| (vm_status(error), token))
    }

    pub(crate) fn abort_boot_import_window_leaf(&mut self, prepared: vm::PreparedLeafReservation) {
        self.vm.abort_leaf_reservation(prepared);
    }

    pub(crate) fn abort_boot_import_window_page_map(&mut self, prepared: vm::PreparedPageMap) {
        self.vm.abort_prepared_map(prepared);
    }

    pub(crate) fn commit_boot_import_window_page_map(&mut self, prepared: vm::PreparedPageMap) {
        self.vm.commit_prepared_map(prepared);
    }

    /// StartCommit arming/Describe 的 read-only projection check。immutable seal 必须
    /// 全等，且机械 window 尚未被 Ready/teardown close。
    pub(crate) fn verify_boot_import_window_open(
        &self,
        space: AddressSpaceId,
        projection: BootImportWindowProjection,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_address_space(space)?;
        let layout = match self.address_spaces[slot] {
            AddressSpaceSlot::InitialLayoutSealed { layout, .. }
            | AddressSpaceSlot::DraftBound { layout, .. }
            | AddressSpaceSlot::Live { layout, .. }
            | AddressSpaceSlot::Frozen { layout, .. }
            | AddressSpaceSlot::TerminalRollback { layout, .. } => layout,
            AddressSpaceSlot::DetachPrepared { .. }
            | AddressSpaceSlot::DetachedAwaitingScrub { .. } => {
                return Err(KernelStatus::StalePermit)
            }
            AddressSpaceSlot::Building { .. } => return Err(KernelStatus::StalePermit),
            AddressSpaceSlot::Vacant { .. }
            | AddressSpaceSlot::Reclaimed { .. }
            | AddressSpaceSlot::Retired => unreachable!("located AddressSpace must be occupied"),
        };
        if !layout.boot_import_window_open || layout.seal.boot_import_window != Some(projection) {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// 关闭 temporary window 的 effect-free lifecycle gate。调用者随后仍须为 exact
    /// canonical page set 逐页取得 VM unmap 与 resident detach+scrub token。
    pub(crate) fn prepare_boot_import_window_close(
        &self,
        space: AddressSpaceId,
        projection: BootImportWindowProjection,
    ) -> Result<PreparedBootImportWindowClose, KernelStatus> {
        self.verify_boot_import_window_open(space, projection)?;
        let slot = space.slot as usize;
        let root = match self.address_spaces[slot] {
            AddressSpaceSlot::InitialLayoutSealed { root, .. }
            | AddressSpaceSlot::DraftBound { root, .. }
            | AddressSpaceSlot::Live { root, .. }
            | AddressSpaceSlot::Frozen { root, .. }
            | AddressSpaceSlot::TerminalRollback { root, .. } => root,
            _ => unreachable!("open import projection must belong to a sealed AddressSpace"),
        };
        Ok(PreparedBootImportWindowClose {
            address_space: space,
            root,
            projection,
        })
    }

    pub(crate) fn prepare_boot_import_window_page_unmap(
        &mut self,
        gate: &PreparedBootImportWindowClose,
        page_index: u32,
        expected: vm::ResidentPageId,
    ) -> Result<vm::PreparedPageUnmap, KernelStatus> {
        self.verify_boot_import_window_open(gate.address_space, gate.projection)?;
        let mapped_bytes = gate
            .projection
            .mapped_bytes()
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let offset = u64::from(page_index)
            .checked_mul(vm::PAGE_SIZE)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if offset >= mapped_bytes {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let gva = gate
            .projection
            .gva
            .checked_add(offset)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if self.vm.query_perms(gate.root, gva).map_err(vm_status)?
            != Some(vm::PagePerms {
                read: true,
                write: false,
                execute: false,
            })
            || self.vm.query_resident(gate.root, gva).map_err(vm_status)? != Some(expected)
        {
            return Err(KernelStatus::OperationDenied);
        }
        self.vm
            .prepare_unmap_resident_4k(gate.root, gva, expected)
            .map_err(vm_status)
    }

    /// InitialLayoutSeal 尚未形成时的 terminal-only transport teardown。授权者必须是
    /// kernel-owned import-window journal；本 gate 只接受 exact Building AddressSpace、
    /// exact RO+NX leaf 与 resident identity，不产生或伪造 layout projection。
    pub(crate) fn prepare_boot_import_window_building_page_unmap(
        &mut self,
        space: AddressSpaceId,
        gva: u64,
        expected: vm::ResidentPageId,
    ) -> Result<vm::PreparedPageUnmap, KernelStatus> {
        let slot = self.locate_address_space(space)?;
        let root = match self.address_spaces[slot] {
            AddressSpaceSlot::Building { root, .. } => root,
            _ => return Err(KernelStatus::OperationDenied),
        };
        if self.vm.query_perms(root, gva).map_err(vm_status)?
            != Some(vm::PagePerms {
                read: true,
                write: false,
                execute: false,
            })
            || self.vm.query_resident(root, gva).map_err(vm_status)? != Some(expected)
        {
            return Err(KernelStatus::OperationDenied);
        }
        self.vm
            .prepare_unmap_resident_4k(root, gva, expected)
            .map_err(vm_status)
    }

    pub(crate) fn abort_boot_import_window_page_unmap(&mut self, prepared: vm::PreparedPageUnmap) {
        self.vm.abort_prepared_unmap(prepared);
    }

    pub(crate) fn commit_boot_import_window_page_unmap(
        &mut self,
        gate: &PreparedBootImportWindowClose,
        page_index: u32,
        prepared: vm::PreparedPageUnmap,
    ) -> BootImportWindowPageClosedFact {
        let gva = gate.projection.gva + u64::from(page_index) * vm::PAGE_SIZE;
        assert_eq!(prepared.va(), gva);
        let page = self.vm.commit_prepared_unmap(prepared);
        BootImportWindowPageClosedFact {
            address_space: gate.address_space,
            gva,
            page,
            projection: Some(gate.projection),
        }
    }

    pub(crate) fn commit_boot_import_window_building_page_unmap(
        &mut self,
        space: AddressSpaceId,
        gva: u64,
        prepared: vm::PreparedPageUnmap,
    ) -> BootImportWindowPageClosedFact {
        assert_eq!(prepared.va(), gva);
        let slot = self
            .locate_address_space(space)
            .expect("prepared building transport unmap retains AddressSpace");
        assert!(matches!(
            self.address_spaces[slot],
            AddressSpaceSlot::Building { .. }
        ));
        let page = self.vm.commit_prepared_unmap(prepared);
        BootImportWindowPageClosedFact {
            address_space: space,
            gva,
            page,
            projection: None,
        }
    }

    /// 所有 page unmap 已完成（每页 commit 内含 exact resident-hart fence）后的
    /// 不可失败机械状态提交。immutable seal 保留历史 projection，只有 open bit 关闭。
    pub(crate) fn commit_boot_import_window_close(
        &mut self,
        prepared: PreparedBootImportWindowClose,
    ) {
        let mapped_bytes = prepared
            .projection
            .mapped_bytes()
            .expect("prepared projection has representable mapped size");
        for offset in (0..mapped_bytes).step_by(vm::PAGE_SIZE as usize) {
            assert_eq!(
                self.vm
                    .query_perms(prepared.root, prepared.projection.gva + offset),
                Ok(None),
                "every import-window PTE must be closed before lifecycle commit"
            );
        }
        let slot = prepared.address_space.slot as usize;
        let layout = match &mut self.address_spaces[slot] {
            AddressSpaceSlot::InitialLayoutSealed { layout, .. }
            | AddressSpaceSlot::DraftBound { layout, .. }
            | AddressSpaceSlot::Live { layout, .. }
            | AddressSpaceSlot::Frozen { layout, .. }
            | AddressSpaceSlot::TerminalRollback { layout, .. } => layout,
            _ => unreachable!("prepared close must retain sealed AddressSpace state"),
        };
        assert_eq!(layout.seal.boot_import_window, Some(prepared.projection));
        assert!(layout.boot_import_window_open);
        layout.boot_import_window_open = false;
    }

    #[cfg(test)]
    pub(crate) fn test_translation_closures(&self) -> u32 {
        self.vm.test_translation_closures()
    }

    /// effect-free record binding validation。它同时检查 Live mappings 与其它 Prepared
    /// records，因此多 mapping prepare 不会各自在旧 snapshot 上通过 overlap/id 检查。
    pub(crate) fn preflight_initial_mapping_record(
        &self,
        prepared: &PreparedMappingSlot,
        record: MappingRecord,
    ) -> Result<(), KernelStatus> {
        self.preflight_initial_mapping_record_with_planned(prepared, record, core::iter::empty())
    }

    /// 全代 batch 的 effect-free variant。`planned` 是同一外层 materializer 已经固定、
    /// 但尚未写入 lifecycle state 的前序 record；因此所有 overlap/id/guard 检查可以在
    /// 第一条 `Reserved -> Prepared` mutation 之前完成。
    pub(crate) fn preflight_initial_mapping_record_with_planned<'a>(
        &'a self,
        prepared: &PreparedMappingSlot,
        record: MappingRecord,
        planned: impl Iterator<Item = &'a MappingRecord>,
    ) -> Result<(), KernelStatus> {
        let slot = prepared.address_space.slot as usize;
        let Some(AddressSpaceSlot::Building {
            generation,
            root,
            layout_generation,
            mappings,
            initial_reservations,
            ..
        }) = self.address_spaces.get(slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != prepared.address_space.generation
            || *root != prepared.root
            || *layout_generation != prepared.layout_generation
            || !matches!(
                initial_reservations[prepared.canonical_slot],
                InitialMappingReservation::Reserved { layout_generation }
                    if layout_generation == prepared.layout_generation
            )
        {
            return Err(KernelStatus::StaleHandle);
        }
        validate_new_mapping_record(
            &record,
            *layout_generation,
            mappings
                .iter()
                .flatten()
                .chain(initial_reservations.iter().filter_map(|item| item.record()))
                .chain(planned),
        )?;
        Ok(())
    }

    /// Reserved -> Prepared 的不可失败半段。record 尚未进入 `mappings[]`，普通 query、
    /// seal 与 layout digest 都看不到它。
    pub(crate) fn commit_initial_mapping_record(
        &mut self,
        prepared: PreparedMappingSlot,
        record: MappingRecord,
    ) -> PreparedInitialMapping {
        let (initial_start, initial_end) =
            initial_mapped_range(&record).expect("record preflight fixed initial population");
        let expected_pages = u32::try_from((initial_end - initial_start) / vm::PAGE_SIZE)
            .expect("MappingRecord size is bounded by canonical address-space range");
        let slot = prepared.address_space.slot as usize;
        let AddressSpaceSlot::Building {
            generation,
            root,
            layout_generation,
            initial_reservations,
            ..
        } = &mut self.address_spaces[slot]
        else {
            unreachable!("mapping-slot token must own Building state")
        };
        assert_eq!(*generation, prepared.address_space.generation);
        assert_eq!(*root, prepared.root);
        assert_eq!(*layout_generation, prepared.layout_generation);
        assert!(matches!(
            initial_reservations[prepared.canonical_slot],
            InitialMappingReservation::Reserved { layout_generation: found }
                if found == prepared.layout_generation
        ));
        initial_reservations[prepared.canonical_slot] = InitialMappingReservation::Prepared {
            record,
            expected_pages,
            prepared_pages: 0,
            committed_pages: 0,
        };
        PreparedInitialMapping {
            address_space: prepared.address_space,
            root: prepared.root,
            canonical_slot: prepared.canonical_slot,
            record,
            initial_start,
            expected_pages,
        }
    }

    /// resident/VM 两域 reserve 前的 effect-free canonical page check。
    pub(crate) fn preflight_initial_mapping_page(
        &self,
        prepared: &PreparedInitialMapping,
        gva: u64,
    ) -> Result<(), KernelStatus> {
        let slot = prepared.address_space.slot as usize;
        let Some(AddressSpaceSlot::Building {
            generation,
            root,
            initial_reservations,
            ..
        }) = self.address_spaces.get(slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        let InitialMappingReservation::Prepared {
            record,
            expected_pages,
            prepared_pages,
            committed_pages,
        } = initial_reservations[prepared.canonical_slot]
        else {
            return Err(KernelStatus::StaleHandle);
        };
        let expected_gva = prepared
            .initial_start
            .checked_add(prepared_pages as u64 * vm::PAGE_SIZE)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if *generation != prepared.address_space.generation
            || *root != prepared.root
            || record != prepared.record
            || expected_pages != prepared.expected_pages
            || prepared_pages >= expected_pages
            || committed_pages != 0
            || gva != expected_gva
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
    }

    /// resident slot + leaf reservation 已经同时进入 journal 后，记录一页 prepared。
    pub(crate) fn commit_initial_mapping_page_prepared(
        &mut self,
        prepared: &PreparedInitialMapping,
        gva: u64,
    ) {
        assert!(self.preflight_initial_mapping_page(prepared, gva).is_ok());
        let slot = prepared.address_space.slot as usize;
        let AddressSpaceSlot::Building {
            initial_reservations,
            ..
        } = &mut self.address_spaces[slot]
        else {
            unreachable!("prepared mapping must remain Building")
        };
        let InitialMappingReservation::Prepared { prepared_pages, .. } =
            &mut initial_reservations[prepared.canonical_slot]
        else {
            unreachable!("prepared mapping token must own Prepared state")
        };
        *prepared_pages += 1;
    }

    pub(crate) fn abort_initial_mapping_page_prepared(
        &mut self,
        prepared: &PreparedInitialMapping,
        gva: u64,
    ) {
        let slot = prepared.address_space.slot as usize;
        let AddressSpaceSlot::Building {
            initial_reservations,
            ..
        } = &mut self.address_spaces[slot]
        else {
            unreachable!("prepared mapping must remain Building")
        };
        let InitialMappingReservation::Prepared {
            prepared_pages,
            committed_pages,
            ..
        } = &mut initial_reservations[prepared.canonical_slot]
        else {
            unreachable!("prepared mapping token must own Prepared state")
        };
        assert_eq!(*committed_pages, 0);
        assert!(*prepared_pages != 0);
        let expected_last = prepared.initial_start + (*prepared_pages as u64 - 1) * vm::PAGE_SIZE;
        assert_eq!(
            gva, expected_last,
            "prepared pages must abort in reverse order"
        );
        *prepared_pages -= 1;
    }

    /// resident attachment 与 PTE `V` 已按规定顺序提交后，推进不可失败 page progress。
    pub(crate) fn commit_initial_mapping_page_live(
        &mut self,
        prepared: &PreparedInitialMapping,
        gva: u64,
    ) {
        let slot = prepared.address_space.slot as usize;
        let AddressSpaceSlot::Building {
            initial_reservations,
            ..
        } = &mut self.address_spaces[slot]
        else {
            unreachable!("prepared mapping must remain Building")
        };
        let InitialMappingReservation::Prepared {
            record,
            expected_pages,
            prepared_pages,
            committed_pages,
        } = &mut initial_reservations[prepared.canonical_slot]
        else {
            unreachable!("prepared mapping token must own Prepared state")
        };
        assert_eq!(*record, prepared.record);
        assert_eq!(*expected_pages, prepared.expected_pages);
        assert_eq!(*prepared_pages, prepared.expected_pages);
        assert!(*committed_pages < *prepared_pages);
        assert_eq!(
            gva,
            prepared.initial_start + *committed_pages as u64 * vm::PAGE_SIZE
        );
        *committed_pages += 1;
    }

    /// 全页 live 后才把 MappingRecord 发布到正式 mapping set。
    pub(crate) fn finish_initial_mapping(&mut self, prepared: PreparedInitialMapping) {
        let slot = prepared.address_space.slot as usize;
        let AddressSpaceSlot::Building {
            mappings,
            initial_reservations,
            ..
        } = &mut self.address_spaces[slot]
        else {
            unreachable!("prepared mapping must remain Building")
        };
        let InitialMappingReservation::Prepared {
            record,
            expected_pages,
            prepared_pages,
            committed_pages,
        } = initial_reservations[prepared.canonical_slot]
        else {
            unreachable!("prepared mapping token must own Prepared state")
        };
        assert_eq!(record, prepared.record);
        assert_eq!(expected_pages, prepared.expected_pages);
        assert_eq!(prepared_pages, expected_pages);
        assert_eq!(committed_pages, expected_pages);
        assert!(mappings[prepared.canonical_slot].is_none());
        mappings[prepared.canonical_slot] = Some(record);
        initial_reservations[prepared.canonical_slot] = InitialMappingReservation::Vacant;
    }

    pub(crate) fn abort_prepared_initial_mapping(&mut self, prepared: PreparedInitialMapping) {
        let slot = prepared.address_space.slot as usize;
        let AddressSpaceSlot::Building {
            mappings,
            initial_reservations,
            ..
        } = &mut self.address_spaces[slot]
        else {
            unreachable!("prepared mapping must remain Building")
        };
        let InitialMappingReservation::Prepared {
            record,
            prepared_pages,
            committed_pages,
            ..
        } = initial_reservations[prepared.canonical_slot]
        else {
            unreachable!("prepared mapping token must own Prepared state")
        };
        assert_eq!(record, prepared.record);
        assert_eq!(prepared_pages, 0);
        assert_eq!(committed_pages, 0);
        assert!(mappings[prepared.canonical_slot].is_none());
        initial_reservations[prepared.canonical_slot] = InitialMappingReservation::Vacant;
    }

    /// Boot batch seal/rollback 的 effect-free exact record check。它不产生 removal
    /// reservation，只证明当前 Building canonical slot 与 materializer journal 一致。
    pub(crate) fn preflight_live_initial_mapping(
        &self,
        address_space: AddressSpaceId,
        canonical_slot: usize,
        expected: MappingRecord,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_address_space(address_space)?;
        let (root, mappings, reservations) = match &self.address_spaces[slot] {
            AddressSpaceSlot::Building {
                root,
                mappings,
                initial_reservations,
                ..
            } => (*root, mappings, initial_reservations),
            AddressSpaceSlot::TerminalRollback {
                root,
                layout,
                initial_reservations,
                ..
            } => (*root, &layout.mappings, initial_reservations),
            _ => return Err(KernelStatus::OperationDenied),
        };
        if canonical_slot >= MAX_LAYOUT_MAPPINGS
            || !matches!(
                reservations[canonical_slot],
                InitialMappingReservation::Vacant
            )
            || mappings[canonical_slot] != Some(expected)
        {
            return Err(KernelStatus::StaleHandle);
        }
        self.verify_record_pages(root, &expected)
    }

    /// 为一条已 live 的初始 MappingRecord 占住 exact canonical slot。本步先
    /// 全页核对 record↔PTE 权限不变量，然后只发布 removal reservation；
    /// mapping record/PTE 都不变。构建中的 Reserved/Prepared 与撤销事务不得混合。
    pub(crate) fn prepare_live_initial_mapping_removal(
        &mut self,
        address_space: AddressSpaceId,
        canonical_slot: usize,
        expected: MappingRecord,
    ) -> Result<PreparedInitialMappingRemoval, KernelStatus> {
        let slot = self.locate_address_space(address_space)?;
        let (root, mappings, reservations) = match &self.address_spaces[slot] {
            AddressSpaceSlot::Building {
                root,
                mappings,
                initial_reservations,
                ..
            } => (*root, mappings, initial_reservations),
            AddressSpaceSlot::TerminalRollback {
                root,
                layout,
                initial_reservations,
                ..
            } => (*root, &layout.mappings, initial_reservations),
            _ => return Err(KernelStatus::OperationDenied),
        };
        if canonical_slot >= MAX_LAYOUT_MAPPINGS {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if reservations.iter().any(|reservation| {
            matches!(
                reservation,
                InitialMappingReservation::Reserved { .. }
                    | InitialMappingReservation::Prepared { .. }
            )
        }) {
            return Err(KernelStatus::OperationDenied);
        }
        if !matches!(
            reservations[canonical_slot],
            InitialMappingReservation::Vacant
        ) {
            return Err(KernelStatus::AlreadyCompleted);
        }
        if mappings[canonical_slot] != Some(expected) {
            return Err(KernelStatus::StaleHandle);
        }
        self.verify_record_pages(root, &expected)?;
        let (initial_start, initial_end) = initial_mapped_range(&expected)?;
        let expected_pages = u32::try_from((initial_end - initial_start) / vm::PAGE_SIZE)
            .map_err(|_| KernelStatus::InvalidDescriptor)?;

        let initial_reservations = match &mut self.address_spaces[slot] {
            AddressSpaceSlot::Building {
                initial_reservations,
                ..
            }
            | AddressSpaceSlot::TerminalRollback {
                initial_reservations,
                ..
            } => initial_reservations,
            _ => unreachable!("initial mapping removal must retain its rollback state"),
        };
        initial_reservations[canonical_slot] = InitialMappingReservation::LiveRemovalPrepared {
            record: expected,
            expected_pages,
            prepared_pages: 0,
            committed_pages: 0,
        };
        Ok(PreparedInitialMappingRemoval {
            address_space,
            root,
            canonical_slot,
            record: expected,
            initial_start,
            expected_pages,
        })
    }

    /// 为撤销事务预备一个 exact resident PTE。成功后 VM attachment
    /// 进入 Retiring，但 PTE 仍 live；计数只在 token 已由 VM 真实占有后推进。
    pub(crate) fn prepare_initial_page_unmap(
        &mut self,
        prepared: &PreparedInitialMappingRemoval,
        gva: u64,
        expected: vm::ResidentPageId,
    ) -> Result<vm::PreparedPageUnmap, KernelStatus> {
        let slot = self.locate_address_space(prepared.address_space)?;
        let (root, mappings, initial_reservations) = match self.address_spaces.get(slot) {
            Some(AddressSpaceSlot::Building {
                root,
                mappings,
                initial_reservations,
                ..
            }) => (*root, mappings, initial_reservations),
            Some(AddressSpaceSlot::TerminalRollback {
                root,
                layout,
                initial_reservations,
                ..
            }) => (*root, &layout.mappings, initial_reservations),
            _ => return Err(KernelStatus::OperationDenied),
        };
        let InitialMappingReservation::LiveRemovalPrepared {
            record,
            expected_pages,
            prepared_pages,
            committed_pages,
        } = initial_reservations[prepared.canonical_slot]
        else {
            return Err(KernelStatus::StaleHandle);
        };
        let end = prepared
            .initial_start
            .checked_add(prepared.expected_pages as u64 * vm::PAGE_SIZE)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if root != prepared.root
            || mappings[prepared.canonical_slot] != Some(prepared.record)
            || record != prepared.record
            || expected_pages != prepared.expected_pages
            || committed_pages != 0
            || prepared_pages >= expected_pages
            || gva < prepared.initial_start
            || gva >= end
            || (gva - prepared.initial_start) % vm::PAGE_SIZE != 0
        {
            return Err(KernelStatus::OperationDenied);
        }
        let page_unmap = self
            .vm
            .prepare_unmap_resident_4k(prepared.root, gva, expected)
            .map_err(vm_status)?;
        let initial_reservations = match &mut self.address_spaces[slot] {
            AddressSpaceSlot::Building {
                initial_reservations,
                ..
            }
            | AddressSpaceSlot::TerminalRollback {
                initial_reservations,
                ..
            } => initial_reservations,
            _ => unreachable!("prepared page unmap must retain its rollback state"),
        };
        let InitialMappingReservation::LiveRemovalPrepared { prepared_pages, .. } =
            &mut initial_reservations[prepared.canonical_slot]
        else {
            unreachable!("mapping removal token must retain exact reservation")
        };
        *prepared_pages += 1;
        Ok(page_unmap)
    }

    pub(crate) fn abort_initial_page_unmap(
        &mut self,
        prepared: &PreparedInitialMappingRemoval,
        page_unmap: vm::PreparedPageUnmap,
    ) {
        let gva = page_unmap.va();
        self.vm.abort_prepared_unmap(page_unmap);
        let slot = prepared.address_space.slot as usize;
        let (generation, root, mappings, initial_reservations) =
            match &mut self.address_spaces[slot] {
                AddressSpaceSlot::Building {
                    generation,
                    root,
                    mappings,
                    initial_reservations,
                    ..
                } => (generation, root, mappings, initial_reservations),
                AddressSpaceSlot::TerminalRollback {
                    generation,
                    root,
                    layout,
                    initial_reservations,
                    ..
                } => (generation, root, &mut layout.mappings, initial_reservations),
                _ => unreachable!("aborted page unmap must retain its rollback state"),
            };
        assert_eq!(*generation, prepared.address_space.generation);
        assert_eq!(*root, prepared.root);
        assert_eq!(mappings[prepared.canonical_slot], Some(prepared.record));
        let InitialMappingReservation::LiveRemovalPrepared {
            record,
            prepared_pages,
            committed_pages,
            ..
        } = &mut initial_reservations[prepared.canonical_slot]
        else {
            unreachable!("mapping removal token must retain exact reservation")
        };
        assert_eq!(*record, prepared.record);
        assert_eq!(*committed_pages, 0);
        assert!(*prepared_pages != 0);
        assert!(gva >= prepared.initial_start);
        assert!(gva < prepared.initial_start + prepared.expected_pages as u64 * vm::PAGE_SIZE);
        *prepared_pages -= 1;
    }

    /// 整条 mapping 的所有 VM token 都已预备后，才允许单页无失败提交。
    /// 返回的 resident identity 供同一复合事务紧接着提交 page-authority release。
    pub(crate) fn commit_initial_page_unmap(
        &mut self,
        prepared: &PreparedInitialMappingRemoval,
        page_unmap: vm::PreparedPageUnmap,
    ) -> vm::ResidentPageId {
        let gva = page_unmap.va();
        let expected_resident = page_unmap.resident();
        let slot = prepared.address_space.slot as usize;
        let (generation, root, mappings, initial_reservations) = match &self.address_spaces[slot] {
            AddressSpaceSlot::Building {
                generation,
                root,
                mappings,
                initial_reservations,
                ..
            } => (generation, root, mappings, initial_reservations),
            AddressSpaceSlot::TerminalRollback {
                generation,
                root,
                layout,
                initial_reservations,
                ..
            } => (generation, root, &layout.mappings, initial_reservations),
            _ => unreachable!("committed page unmap must retain its rollback state"),
        };
        assert_eq!(*generation, prepared.address_space.generation);
        assert_eq!(*root, prepared.root);
        assert_eq!(mappings[prepared.canonical_slot], Some(prepared.record));
        let InitialMappingReservation::LiveRemovalPrepared {
            record,
            expected_pages,
            prepared_pages,
            committed_pages,
        } = initial_reservations[prepared.canonical_slot]
        else {
            unreachable!("mapping removal token must retain exact reservation")
        };
        assert_eq!(record, prepared.record);
        assert_eq!(expected_pages, prepared.expected_pages);
        assert_eq!(prepared_pages, expected_pages);
        assert!(committed_pages < expected_pages);
        assert!(gva >= prepared.initial_start);
        assert!(gva < prepared.initial_start + prepared.expected_pages as u64 * vm::PAGE_SIZE);

        let resident = self.vm.commit_prepared_unmap(page_unmap);
        assert_eq!(resident, expected_resident);
        let initial_reservations = match &mut self.address_spaces[slot] {
            AddressSpaceSlot::Building {
                initial_reservations,
                ..
            }
            | AddressSpaceSlot::TerminalRollback {
                initial_reservations,
                ..
            } => initial_reservations,
            _ => unreachable!("committed page unmap must retain its rollback state"),
        };
        let InitialMappingReservation::LiveRemovalPrepared {
            committed_pages, ..
        } = &mut initial_reservations[prepared.canonical_slot]
        else {
            unreachable!("mapping removal token must retain exact reservation")
        };
        *committed_pages += 1;
        resident
    }

    /// 全页已解映射后的无失败 MappingRecord 移除。此时 canonical slot
    /// 仍由 token 独占，不会从当前 mapping set 再做一次可漂移查找。
    pub(crate) fn commit_live_initial_mapping_removal(
        &mut self,
        prepared: PreparedInitialMappingRemoval,
    ) {
        let slot = prepared.address_space.slot as usize;
        let (generation, root, mappings, initial_reservations) =
            match &mut self.address_spaces[slot] {
                AddressSpaceSlot::Building {
                    generation,
                    root,
                    mappings,
                    initial_reservations,
                    ..
                } => (generation, root, mappings, initial_reservations),
                AddressSpaceSlot::TerminalRollback {
                    generation,
                    root,
                    layout,
                    initial_reservations,
                    ..
                } => (generation, root, &mut layout.mappings, initial_reservations),
                _ => unreachable!("mapping removal token must own a rollback state"),
            };
        assert_eq!(*generation, prepared.address_space.generation);
        assert_eq!(*root, prepared.root);
        let InitialMappingReservation::LiveRemovalPrepared {
            record,
            expected_pages,
            prepared_pages,
            committed_pages,
        } = initial_reservations[prepared.canonical_slot]
        else {
            unreachable!("mapping removal token must retain exact reservation")
        };
        assert_eq!(record, prepared.record);
        assert_eq!(expected_pages, prepared.expected_pages);
        assert_eq!(prepared_pages, expected_pages);
        assert_eq!(committed_pages, expected_pages);
        assert_eq!(mappings[prepared.canonical_slot], Some(prepared.record));
        for gva in record_pages(&prepared.record) {
            assert_eq!(
                self.vm
                    .query_perms(prepared.root, gva)
                    .expect("preflighted mapping path must remain well-formed"),
                None,
                "MappingRecord cannot be removed while a resident PTE remains"
            );
        }
        mappings[prepared.canonical_slot] = None;
        initial_reservations[prepared.canonical_slot] = InitialMappingReservation::Vacant;
    }

    /// 全批 page unmap 尚未提交时放弃 mapping removal。调用方必须先逐项
    /// abort VM token，使 prepared_pages 归零；record/PTE 因而从未离开 live 状态。
    pub(crate) fn abort_live_initial_mapping_removal(
        &mut self,
        prepared: PreparedInitialMappingRemoval,
    ) {
        let slot = prepared.address_space.slot as usize;
        let (generation, root, mappings, initial_reservations) =
            match &mut self.address_spaces[slot] {
                AddressSpaceSlot::Building {
                    generation,
                    root,
                    mappings,
                    initial_reservations,
                    ..
                } => (generation, root, mappings, initial_reservations),
                AddressSpaceSlot::TerminalRollback {
                    generation,
                    root,
                    layout,
                    initial_reservations,
                    ..
                } => (generation, root, &mut layout.mappings, initial_reservations),
                _ => unreachable!("mapping removal token must own a rollback state"),
            };
        assert_eq!(*generation, prepared.address_space.generation);
        assert_eq!(*root, prepared.root);
        let InitialMappingReservation::LiveRemovalPrepared {
            record,
            prepared_pages,
            committed_pages,
            ..
        } = initial_reservations[prepared.canonical_slot]
        else {
            unreachable!("mapping removal token must retain exact reservation")
        };
        assert_eq!(record, prepared.record);
        assert_eq!(prepared_pages, 0);
        assert_eq!(committed_pages, 0);
        assert_eq!(mappings[prepared.canonical_slot], Some(prepared.record));
        initial_reservations[prepared.canonical_slot] = InitialMappingReservation::Vacant;
    }

    /// host fixture 只用于证明布局/PTE 状态机；production 没有“凭 VA 生成物理页”或
    /// slice immediate-commit 的入口，必须走上面的 prepared initial-mapping transaction。
    #[cfg(test)]
    pub fn address_space_map(
        &mut self,
        space: ObjectRef,
        record: MappingRecord,
    ) -> Result<(), KernelStatus> {
        let result = self.address_space_map_with(space, record, |_, va| {
            Ok(vm::ResolvedResidentPage::for_test(va >> 12))
        });
        // Test pages are synthetic and have no external backing authority.
        result
    }

    /// MappingRecord 安装的共同事务实现。记录良构（generation/对齐/canonical/
    /// 无溢出）、id 唯一、W+X 拒绝、区间与 guard 互不重叠的全部结构化校验
    /// 先于任何 PTE 写入；中途失败会逐 leaf 回滚，VM primitive 同时裁剪本批
    /// 新建后又变空的中间表。
    #[cfg(test)]
    fn address_space_map_with(
        &mut self,
        space: ObjectRef,
        record: MappingRecord,
        mut resident_at: impl FnMut(u64, u64) -> Result<vm::ResolvedResidentPage, KernelStatus>,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_address_space_object(space)?;
        let (root, layout_generation, mappings, initial_reservations) =
            match self.address_spaces[slot] {
                AddressSpaceSlot::Building {
                    root,
                    layout_generation,
                    mappings,
                    initial_reservations,
                    ..
                } => (root, layout_generation, mappings, initial_reservations),
                AddressSpaceSlot::InitialLayoutSealed { .. }
                | AddressSpaceSlot::DraftBound { .. }
                | AddressSpaceSlot::Live { .. }
                | AddressSpaceSlot::Frozen { .. }
                | AddressSpaceSlot::DetachPrepared { .. }
                | AddressSpaceSlot::DetachedAwaitingScrub { .. }
                | AddressSpaceSlot::TerminalRollback { .. } => {
                    // seal 后初始 mapping mutation 结构化拒绝。
                    return Err(KernelStatus::OperationDenied);
                }
                AddressSpaceSlot::Vacant { .. }
                | AddressSpaceSlot::Reclaimed { .. }
                | AddressSpaceSlot::Retired => unreachable!("locate must reject empty slots"),
            };
        if initial_reservations
            .iter()
            .any(|item| !matches!(item, InitialMappingReservation::Vacant))
        {
            return Err(KernelStatus::OperationDenied);
        }
        let initial_range =
            validate_new_mapping_record(&record, layout_generation, mappings.iter().flatten())?;
        let Some(index) = mappings.iter().position(|item| item.is_none()) else {
            return Err(KernelStatus::ResourceExhausted);
        };
        // PTE 安装（逐 4KiB）；失败回滚本批 leaf。
        let perms = vm::PagePerms {
            read: record.read,
            write: record.write,
            execute: record.execute,
        };
        let page_count = (initial_range.1 - initial_range.0) / vm::PAGE_SIZE;
        for step in 0..page_count {
            let va = initial_range.0 + step * vm::PAGE_SIZE;
            let page = match resident_at(step, va) {
                Ok(page) => page,
                Err(error) => {
                    for rollback in 0..step {
                        let va = initial_range.0 + rollback * vm::PAGE_SIZE;
                        let _ = self.vm.unmap_4k(root, va);
                    }
                    return Err(error);
                }
            };
            if let Err(error) = self.vm.map_resident_4k(root, va, page, perms) {
                for rollback in 0..step {
                    let va = initial_range.0 + rollback * vm::PAGE_SIZE;
                    let _ = self.vm.unmap_4k(root, va);
                }
                return Err(vm_status(error));
            }
        }
        match &mut self.address_spaces[slot] {
            AddressSpaceSlot::Building { mappings, .. } => mappings[index] = Some(record),
            _ => unreachable!("building slot must remain building during map"),
        }
        Ok(())
    }

    /// MM-1 Building 期：拆除一条 MappingRecord 的全部 4KiB PTE 并移除记录。
    /// 先全量核对 PTE 在位与权限一致（记录↔PTE 一致性是 invariant），再统一
    /// 拆除；未知 MappingId 结构化拒绝。
    pub fn address_space_unmap_resident<R: ResidentPageLifecycle>(
        &mut self,
        space: ObjectRef,
        mapping: MappingId,
        resident_lifecycle: &mut R,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_address_space_object(space)?;
        let (root, mappings, initial_reservations) = match self.address_spaces[slot] {
            AddressSpaceSlot::Building {
                root,
                mappings,
                initial_reservations,
                ..
            } => (root, mappings, initial_reservations),
            AddressSpaceSlot::InitialLayoutSealed { .. }
            | AddressSpaceSlot::DraftBound { .. }
            | AddressSpaceSlot::Live { .. }
            | AddressSpaceSlot::Frozen { .. }
            | AddressSpaceSlot::DetachPrepared { .. }
            | AddressSpaceSlot::DetachedAwaitingScrub { .. }
            | AddressSpaceSlot::TerminalRollback { .. } => {
                return Err(KernelStatus::OperationDenied);
            }
            AddressSpaceSlot::Vacant { .. }
            | AddressSpaceSlot::Reclaimed { .. }
            | AddressSpaceSlot::Retired => unreachable!("locate must reject empty slots"),
        };
        if initial_reservations
            .iter()
            .any(|item| !matches!(item, InitialMappingReservation::Vacant))
        {
            return Err(KernelStatus::OperationDenied);
        }
        let index = mappings
            .iter()
            .position(|item| item.is_some_and(|record| record.id == mapping))
            .ok_or(KernelStatus::InvalidHandle)?;
        let record = mappings[index].expect("position guarantees a record");
        let address_space = AddressSpaceId::new(space.slot, space.generation)
            .expect("located AddressSpace generation is non-zero");
        self.preflight_record_release(root, address_space, &record, resident_lifecycle)?;
        self.unmap_record_pages_releasing(root, address_space, &record, resident_lifecycle);
        match &mut self.address_spaces[slot] {
            AddressSpaceSlot::Building { mappings, .. } => mappings[index] = None,
            _ => unreachable!("building slot must remain building during unmap"),
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn address_space_unmap(
        &mut self,
        space: ObjectRef,
        mapping: MappingId,
    ) -> Result<(), KernelStatus> {
        self.address_space_unmap_resident(space, mapping, &mut TestResidentPageLifecycle)
    }

    /// MM-1 Building 期：改写一条 MappingRecord 的 R/W/X（逐页 protect，帧
    /// 身份不变）。W+X 一律拒绝；先核对当前 PTE 与记录一致再统一改写。
    pub fn address_space_protect(
        &mut self,
        space: ObjectRef,
        mapping: MappingId,
        read: bool,
        write: bool,
        execute: bool,
    ) -> Result<(), KernelStatus> {
        if write && execute {
            return Err(KernelStatus::OperationDenied);
        }
        if !read && !write && !execute {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let slot = self.locate_address_space_object(space)?;
        let (root, mappings, initial_reservations) = match self.address_spaces[slot] {
            AddressSpaceSlot::Building {
                root,
                mappings,
                initial_reservations,
                ..
            } => (root, mappings, initial_reservations),
            AddressSpaceSlot::InitialLayoutSealed { .. }
            | AddressSpaceSlot::DraftBound { .. }
            | AddressSpaceSlot::Live { .. }
            | AddressSpaceSlot::Frozen { .. }
            | AddressSpaceSlot::DetachPrepared { .. }
            | AddressSpaceSlot::DetachedAwaitingScrub { .. }
            | AddressSpaceSlot::TerminalRollback { .. } => {
                return Err(KernelStatus::OperationDenied);
            }
            AddressSpaceSlot::Vacant { .. }
            | AddressSpaceSlot::Reclaimed { .. }
            | AddressSpaceSlot::Retired => unreachable!("locate must reject empty slots"),
        };
        if initial_reservations
            .iter()
            .any(|item| !matches!(item, InitialMappingReservation::Vacant))
        {
            return Err(KernelStatus::OperationDenied);
        }
        let index = mappings
            .iter()
            .position(|item| item.is_some_and(|record| record.id == mapping))
            .ok_or(KernelStatus::InvalidHandle)?;
        let mut record = mappings[index].expect("position guarantees a record");
        if execute && !record.content_sealed {
            return Err(KernelStatus::OperationDenied);
        }
        let old_record = record;
        record.read = read;
        record.write = write;
        record.execute = execute;
        validate_mapping_object_binding(&record)?;
        // DownwardStack 的 RW+NX 是 population schema 的一部分，不允许先把
        // PTE 改掉、再留下一个 helper 无法解释的非法 stored record。
        initial_mapped_range(&record)?;
        self.verify_record_pages(root, &old_record)?;
        let perms = vm::PagePerms {
            read,
            write,
            execute,
        };
        for va in record_pages(&old_record) {
            self.vm
                .protect_4k(root, va, perms)
                .expect("full-record PTE preflight fixed every protect target");
        }
        match &mut self.address_spaces[slot] {
            AddressSpaceSlot::Building { mappings, .. } => mappings[index] = Some(record),
            _ => unreachable!("building slot must remain building during protect"),
        }
        Ok(())
    }

    /// MM-1：`Building -> InitialLayoutSealed`。固定 InitialLayoutSeal
    /// （layout_generation、mapping_set_digest、pager binding），冻结记录与
    /// PTE；seal 前做记录↔PTE 全量一致性核对（每条记录逐页权限精确一致、
    /// 无记录外 leaf、guard 区 PTE 为空）。seal 后任何 mapping mutation
    /// 结构化拒绝。
    pub fn address_space_seal(
        &mut self,
        space: ObjectRef,
        seal: InitialLayoutSeal,
    ) -> Result<ObjectRef, KernelStatus> {
        let prepared = self.prepare_initial_layout_seal(space, seal)?;
        Ok(self.commit_initial_layout_seal(prepared))
    }

    /// BootRootMaterializer 的 batch-preflight 入口。caller 不得自报 MappingSetDigest；
    /// lifecycle 从当前 exact canonical mapping set 重算后把它写入返回 token。
    pub(crate) fn prepare_boot_initial_layout_seal(
        &self,
        space: ObjectRef,
        mut seal: InitialLayoutSeal,
    ) -> Result<PreparedInitialLayoutSeal, KernelStatus> {
        if seal.mapping_set_digest != [0; 32] {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let slot = self.locate_address_space_object(space)?;
        let mappings = match self.address_spaces[slot] {
            AddressSpaceSlot::Building { mappings, .. } => mappings,
            AddressSpaceSlot::InitialLayoutSealed { .. }
            | AddressSpaceSlot::DraftBound { .. }
            | AddressSpaceSlot::Live { .. }
            | AddressSpaceSlot::Frozen { .. }
            | AddressSpaceSlot::DetachPrepared { .. }
            | AddressSpaceSlot::DetachedAwaitingScrub { .. }
            | AddressSpaceSlot::TerminalRollback { .. } => {
                return Err(KernelStatus::AlreadyCompleted);
            }
            AddressSpaceSlot::Vacant { .. }
            | AddressSpaceSlot::Reclaimed { .. }
            | AddressSpaceSlot::Retired => unreachable!("locate must reject empty slots"),
        };
        seal.mapping_set_digest = layout_mapping_digest(&mappings);
        self.prepare_initial_layout_seal(space, seal)
    }

    fn prepare_initial_layout_seal(
        &self,
        space: ObjectRef,
        seal: InitialLayoutSeal,
    ) -> Result<PreparedInitialLayoutSeal, KernelStatus> {
        let slot = self.locate_address_space_object(space)?;
        let (root, layout_generation, mappings, initial_reservations) =
            match self.address_spaces[slot] {
                AddressSpaceSlot::Building {
                    root,
                    layout_generation,
                    mappings,
                    initial_reservations,
                    ..
                } => (root, layout_generation, mappings, initial_reservations),
                AddressSpaceSlot::InitialLayoutSealed { .. }
                | AddressSpaceSlot::DraftBound { .. }
                | AddressSpaceSlot::Live { .. }
                | AddressSpaceSlot::Frozen { .. }
                | AddressSpaceSlot::DetachPrepared { .. }
                | AddressSpaceSlot::DetachedAwaitingScrub { .. }
                | AddressSpaceSlot::TerminalRollback { .. } => {
                    return Err(KernelStatus::AlreadyCompleted);
                }
                AddressSpaceSlot::Vacant { .. }
                | AddressSpaceSlot::Reclaimed { .. }
                | AddressSpaceSlot::Retired => unreachable!("locate must reject empty slots"),
            };
        if initial_reservations
            .iter()
            .any(|item| !matches!(item, InitialMappingReservation::Vacant))
        {
            return Err(KernelStatus::OperationDenied);
        }
        if seal.layout_generation != layout_generation
            || vm::validate_page_range(
                seal.layout_window_start,
                seal.layout_window_end
                    .checked_sub(seal.layout_window_start)
                    .ok_or(KernelStatus::InvalidDescriptor)?,
            )
            .is_err()
            || mappings.iter().flatten().any(|record| {
                if record.generation != layout_generation {
                    return true;
                }
                let Ok(guards) = guard_ranges(record) else {
                    return true;
                };
                let reserved_start = guards.0.map_or(record.base, |guard| guard.0);
                let reserved_end = guards.1.map_or(record.base + record.size, |guard| guard.1);
                reserved_start < seal.layout_window_start || reserved_end > seal.layout_window_end
            })
            || seal.mapping_set_digest != layout_mapping_digest(&mappings)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let address_space = AddressSpaceId::new(space.slot, space.generation)
            .expect("located AddressSpace generation must be non-zero");
        // PAGER-1/BOOT-1：普通 binding 必须归属 exact AddressSpace；BootWired
        // 不伪造 pager handle，但要求所有 initial mappings 已完整 population。
        if !seal.pager.is_well_formed_for(address_space)
            || matches!(seal.pager, InitialPagerMode::BootWired { .. })
                && mappings
                    .iter()
                    .flatten()
                    .any(|record| !matches!(record.population, MappingPopulation::FullyMapped))
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        validate_initial_startup_mappings(&mappings, &seal)?;
        if let Some(projection) = seal.boot_import_window {
            projection.validate_for(seal.pager, &mappings)?;
        }
        verify_layout_pte_consistency(&self.vm, root, &mappings, seal.boot_import_window)?;
        Ok(PreparedInitialLayoutSeal {
            address_space,
            root,
            seal,
        })
    }

    /// 全批 seal preflight 后的不可失败半段。同一 mutation gate 保证 token 与
    /// AddressSpace 之间不存在可插入的 mapping mutation。
    pub(crate) fn commit_initial_layout_seal(
        &mut self,
        prepared: PreparedInitialLayoutSeal,
    ) -> ObjectRef {
        let slot = prepared.address_space.slot as usize;
        let AddressSpaceSlot::Building {
            generation,
            asid,
            root,
            mappings,
            ..
        } = self.address_spaces[slot]
        else {
            unreachable!("prepared layout seal must retain exact Building state")
        };
        assert_eq!(generation, prepared.address_space.generation);
        assert_eq!(root, prepared.root);
        assert!(self
            .prepare_initial_layout_seal(
                ObjectRef::new(HandleType::AddressSpace, slot as u32, generation)
                    .expect("prepared AddressSpace generation is non-zero"),
                prepared.seal,
            )
            .is_ok());
        self.address_spaces[slot] = AddressSpaceSlot::InitialLayoutSealed {
            generation,
            asid,
            root,
            layout: SealedLayout {
                seal: prepared.seal,
                mappings,
                boot_import_window_open: prepared.seal.boot_import_window.is_some(),
            },
        };
        ObjectRef::new(HandleType::AddressSpace, slot as u32, generation)
            .expect("prepared AddressSpace generation is non-zero")
    }

    /// 只允许 exact generation/role 的尚未 DraftBound BootWired root 撤销 seal。
    /// prepare 不改变状态，供 materializer 先对整代 seal/PTE/resident facts 做完核对。
    pub(crate) fn prepare_boot_layout_rollback(
        &self,
        space: ObjectRef,
        generation: BootGenerationId,
        role: RootRoleId,
        expected_seal_digest: [u8; 32],
    ) -> Result<PreparedBootLayoutRollback, KernelStatus> {
        let slot = self.locate_address_space_object(space)?;
        let (address_space_generation, root, layout) = match self.address_spaces[slot] {
            AddressSpaceSlot::InitialLayoutSealed {
                generation,
                root,
                layout,
                ..
            } => (generation, root, layout),
            _ => return Err(KernelStatus::OperationDenied),
        };
        let address_space = AddressSpaceId::new(space.slot, address_space_generation)
            .expect("located AddressSpace generation is non-zero");
        if layout.seal.pager != (InitialPagerMode::BootWired { generation, role })
            || initial_layout_seal_digest(&layout.seal) != expected_seal_digest
        {
            return Err(KernelStatus::StaleHandle);
        }
        if layout.boot_import_window_open {
            return Err(KernelStatus::OperationDenied);
        }
        verify_layout_pte_consistency(&self.vm, root, &layout.mappings, None)?;
        Ok(PreparedBootLayoutRollback {
            address_space,
            root,
            seal_digest: expected_seal_digest,
        })
    }

    /// exact unpublished BootWired seal -> Building。PTE 与 MappingRecord 均不在这里
    /// 变更；后续必须继续走既有 live mapping/page rollback。
    pub(crate) fn commit_boot_layout_rollback(&mut self, prepared: PreparedBootLayoutRollback) {
        let slot = prepared.address_space.slot as usize;
        let AddressSpaceSlot::InitialLayoutSealed {
            generation,
            asid,
            root,
            layout,
        } = self.address_spaces[slot]
        else {
            unreachable!("prepared boot layout rollback must retain sealed state")
        };
        assert_eq!(generation, prepared.address_space.generation);
        assert_eq!(root, prepared.root);
        assert_eq!(
            initial_layout_seal_digest(&layout.seal),
            prepared.seal_digest
        );
        self.address_spaces[slot] = AddressSpaceSlot::Building {
            generation,
            asid,
            root,
            layout_generation: layout.seal.layout_generation,
            mappings: layout.mappings,
            initial_reservations: [InitialMappingReservation::Vacant; MAX_LAYOUT_MAPPINGS],
        };
    }

    /// Prepare a failed BootRoot's exact frozen or never-started DraftBound AddressSpace for
    /// materializer-owned teardown. A generation/role/seal tuple alone is insufficient: the
    /// lifecycle authority also requires the current Process/ExitOperation termination fact.
    pub(crate) fn prepare_boot_terminal_layout_rollback(
        &self,
        process: ObjectRef,
        exit: ExitOperationId,
        generation: BootGenerationId,
        role: RootRoleId,
        expected_seal_digest: [u8; 32],
    ) -> Result<PreparedBootTerminalLayoutRollback, KernelStatus> {
        let termination = self.termination_fact(process)?;
        let address_space = termination
            .address_space
            .filter(|_| termination.exit == exit)
            .ok_or(KernelStatus::StalePermit)?;
        if self
            .runtime_mappings
            .iter()
            .filter_map(|entry| entry.reservation())
            .any(|record| record.touches_space(address_space))
        {
            return Err(KernelStatus::OperationDenied);
        }
        let slot = self.locate_address_space(address_space)?;
        let (address_space_generation, root, layout, owner) = match self.address_spaces[slot] {
            AddressSpaceSlot::DraftBound {
                generation: address_generation,
                root,
                layout,
                process,
                ..
            }
            | AddressSpaceSlot::Frozen {
                generation: address_generation,
                root,
                layout,
                process,
                ..
            } => (address_generation, root, layout, process),
            _ => return Err(KernelStatus::OperationDenied),
        };
        if owner != process
            || layout.seal.pager != (InitialPagerMode::BootWired { generation, role })
            || initial_layout_seal_digest(&layout.seal) != expected_seal_digest
        {
            return Err(KernelStatus::StaleHandle);
        }
        if layout.boot_import_window_open {
            return Err(KernelStatus::OperationDenied);
        }
        verify_layout_pte_consistency(&self.vm, root, &layout.mappings, None)?;
        Ok(PreparedBootTerminalLayoutRollback {
            address_space: AddressSpaceId::new(address_space.slot, address_space_generation)
                .expect("located AddressSpace generation is non-zero"),
            root,
            process,
            exit,
            seal_digest: expected_seal_digest,
        })
    }

    /// Infallible half of terminal BootWired layout rollback. It preserves the sealed layout
    /// facts but opens only the dedicated removal reservations, never ordinary Building mutation.
    pub(crate) fn commit_boot_terminal_layout_rollback(
        &mut self,
        prepared: PreparedBootTerminalLayoutRollback,
    ) {
        let slot = prepared.address_space.slot as usize;
        let (generation, asid, root, layout, process) = match self.address_spaces[slot] {
            AddressSpaceSlot::DraftBound {
                generation,
                asid,
                root,
                layout,
                process,
            }
            | AddressSpaceSlot::Frozen {
                generation,
                asid,
                root,
                layout,
                process,
            } => (generation, asid, root, layout, process),
            _ => unreachable!("terminal layout rollback preflight fixed the AddressSpace state"),
        };
        assert_eq!(generation, prepared.address_space.generation);
        assert_eq!(root, prepared.root);
        assert_eq!(process, prepared.process);
        assert_eq!(
            initial_layout_seal_digest(&layout.seal),
            prepared.seal_digest
        );
        self.address_spaces[slot] = AddressSpaceSlot::TerminalRollback {
            generation,
            asid,
            root,
            layout,
            process,
            exit: prepared.exit,
            initial_reservations: [InitialMappingReservation::Vacant; MAX_LAYOUT_MAPPINGS],
        };
    }

    /// Exact-retry observation for a committed terminal layout transition.
    pub(crate) fn validate_boot_terminal_layout_rollback(
        &self,
        process: ObjectRef,
        exit: ExitOperationId,
        generation: BootGenerationId,
        role: RootRoleId,
        expected_seal_digest: [u8; 32],
    ) -> Result<(), KernelStatus> {
        let termination = self.termination_fact(process)?;
        let address_space = termination
            .address_space
            .filter(|_| termination.exit == exit)
            .ok_or(KernelStatus::StalePermit)?;
        let slot = self.locate_address_space(address_space)?;
        match self.address_spaces[slot] {
            AddressSpaceSlot::TerminalRollback {
                generation: address_space_generation,
                root,
                layout,
                process: owner,
                exit: bound_exit,
                initial_reservations,
                ..
            } if address_space_generation == address_space.generation
                && owner == process
                && bound_exit == exit
                && layout.seal.pager == (InitialPagerMode::BootWired { generation, role })
                && initial_layout_seal_digest(&layout.seal) == expected_seal_digest
                && initial_reservations.iter().all(|reservation| {
                    matches!(reservation, InitialMappingReservation::Vacant)
                }) =>
            {
                if layout.boot_import_window_open {
                    Err(KernelStatus::OperationDenied)
                } else {
                    verify_layout_pte_consistency(&self.vm, root, &layout.mappings, None)
                }
            }
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// Effect-free preflight for one failed-generation root after dense memory rollback. The
    /// current HandleTable remains live until commit, but it must have no unpublished staging;
    /// provider/device receipts and the empty teardown-only AddressSpace are verified before any
    /// Process, WaitCore, handle or ASID mutation.
    pub(crate) fn prepare_boot_terminal_finalize<
        R: ResidentPageLifecycle,
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &self,
        draft: &BootRootLaunchDraft,
        exit: ExitOperationId,
        expected_seal_digest: [u8; 32],
        waits: &WaitCore<WT, WS, WR>,
        resident_lifecycle: &R,
    ) -> Result<PreparedBootTerminalFinalize, KernelStatus> {
        let process_slot = self.locate_process(draft.process)?;
        let record = match self.processes[process_slot] {
            ProcessSlot::ExitPending { exit: record, .. }
            | ProcessSlot::Reclaiming { exit: record, .. }
                if record.operation == exit =>
            {
                record
            }
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                return Err(KernelStatus::AlreadyCompleted)
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        if record.termination.process != draft.process
            || record.termination.exit != exit
            || record.termination.lifecycle_epoch != draft.lifecycle_epoch
            || record.termination.address_space != Some(draft.address_space)
            || record.termination.context != Some(draft.context)
            || (record.requires_ipc && !record.ipc_receipt)
            || (record.requires_device && !record.device_receipt)
            || self
                .publication
                .handles(process_slot)
                .has_unpublished_staging()
        {
            return Err(KernelStatus::StalePermit);
        }
        let address_slot = self.locate_address_space(draft.address_space)?;
        match self.address_spaces[address_slot] {
            AddressSpaceSlot::TerminalRollback {
                generation,
                process,
                exit: bound_exit,
                layout,
                initial_reservations,
                ..
            } if generation == draft.address_space.generation
                && process == draft.process
                && bound_exit == exit
                && layout.seal.pager
                    == (InitialPagerMode::BootWired {
                        generation: draft.boot_generation,
                        role: draft.role,
                    })
                && initial_layout_seal_digest(&layout.seal) == expected_seal_digest
                && layout.mappings.iter().all(Option::is_none)
                && initial_reservations.iter().all(|reservation| {
                    matches!(reservation, InitialMappingReservation::Vacant)
                }) => {}
            _ => return Err(KernelStatus::StalePermit),
        }
        self.preflight_reclaim_address_space(draft.address_space, resident_lifecycle)?;
        self.preflight_unbind_waiters(draft.process, waits)?;
        let authority_slot = self.locate_launch_authority(draft.authority)?;
        if !matches!(
            self.authorities[authority_slot],
            LaunchAuthoritySlot::Occupied {
                generation,
                revocation_epoch: 0,
                drafts_remaining: 0,
                staged: 0,
                scope: LaunchAuthorityScope {
                    issuer: IssuerClass::BootServiceSet,
                    subject: ExecutionSubject::BootRoot { generation: boot, role },
                    draft_budget: 1,
                    ..
                },
            } if generation == draft.authority.generation
                && boot == draft.boot_generation
                && role == draft.role
        ) {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedBootTerminalFinalize {
            process: draft.process,
            exit,
            address_space: draft.address_space,
            authority: draft.authority,
            authority_slot,
            boot_generation: draft.boot_generation,
            role: draft.role,
        })
    }

    /// First infallible half of failed-generation D90 finalization. It is split from resource
    /// close only because the IPC object composite and WaitCore share one enclosing authority;
    /// the outer materializer gate may not perform a fallible operation between these halves.
    pub(crate) fn commit_boot_terminal_wait_unbind<
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &self,
        prepared: &PreparedBootTerminalFinalize,
        waits: &mut WaitCore<WT, WS, WR>,
    ) {
        self.commit_unbind_waiters(prepared.process, waits);
    }

    /// Second infallible half of failed-generation D90 finalization. HandleTable and AddressSpace
    /// completion bits are written only inside this gate immediately before their actual close;
    /// no raw `ReclaimDomain` call can stand in for this composite.
    pub(crate) fn commit_boot_terminal_finalize<O: ObjectAccess, R: ResidentPageLifecycle>(
        &mut self,
        prepared: PreparedBootTerminalFinalize,
        objects: &mut O,
        resident_lifecycle: &mut R,
    ) -> FinalizedFact {
        let process_slot = self
            .locate_process(prepared.process)
            .expect("terminal BootRoot preflight fixed the exact Process generation");
        if let ProcessSlot::ExitPending {
            generation,
            exit: record,
        } = self.processes[process_slot]
        {
            assert_eq!(record.operation, prepared.exit);
            self.processes[process_slot] = ProcessSlot::Reclaiming {
                generation,
                exit: record,
            };
        }
        let ProcessSlot::Reclaiming { exit: record, .. } = &mut self.processes[process_slot] else {
            unreachable!("terminal BootRoot preflight fixed ExitPending/Reclaiming")
        };
        assert_eq!(record.operation, prepared.exit);
        assert_eq!(
            record.termination.address_space,
            Some(prepared.address_space)
        );
        record.handle_receipt = true;
        record.address_space_receipt = true;
        let finalized = self.commit_finalize_preflighted(
            prepared.process,
            prepared.exit,
            objects,
            resident_lifecycle,
        );
        assert!(matches!(
            self.authorities[prepared.authority_slot],
            LaunchAuthoritySlot::Occupied {
                generation,
                revocation_epoch: 0,
                drafts_remaining: 1,
                staged: 0,
                scope: LaunchAuthorityScope {
                    issuer: IssuerClass::BootServiceSet,
                    subject: ExecutionSubject::BootRoot { generation: boot, role },
                    draft_budget: 1,
                    ..
                },
            } if generation == prepared.authority.generation
                && boot == prepared.boot_generation
                && role == prepared.role
        ));
        self.revoke_launch_authority(prepared.authority)
            .expect("terminal BootRoot preflight fixed the exact idle LaunchAuthority");
        finalized
    }

    /// host 测试观察：页表页池空闲页数（reclaim 归还核对）。
    #[cfg(test)]
    pub fn address_space_free_pool_pages(&self) -> usize {
        self.vm.free_pages()
    }

    /// C2 exact-hart 机制入口：由可信 BootGeneration/调度器一次安装本 kernel
    /// instance 的 virtual-hart domain。普通进程与服务调用面不得转发任意 mask。
    pub fn adopt_schedulable_harts(&mut self, harts: u64) -> Result<(), KernelStatus> {
        self.vm.adopt_schedulable_harts(harts).map_err(vm_status)
    }

    /// Convert the formal scheduler's one-shot `(Process, Thread, satp, vHart)` observation into
    /// the only production-constructible bulk execution projection. Lifecycle independently
    /// revalidates every identity, AddressSpace root/ASID and the VM active-set bit; the imported
    /// schedulable-hart ceiling alone is never sufficient.
    pub(crate) fn current_bulk_execution_projection(
        &self,
        expected_process: ObjectRef,
    ) -> Result<BulkAddressSpaceExecutionProjection, KernelStatus> {
        let projected = self
            .publication
            .current_hart_execution()
            .ok_or(KernelStatus::UnsupportedOperation)?;
        let current = projected.execution;
        if current.process != expected_process {
            return Err(KernelStatus::OperationDenied);
        }
        let process_slot = self
            .locate_process(current.process)
            .map_err(|_| KernelStatus::OperationDenied)?;
        let fact = match self.processes[process_slot] {
            ProcessSlot::Live { fact, .. } if fact.process == current.process => fact,
            _ => return Err(KernelStatus::OperationDenied),
        };
        let thread_slot = self
            .locate_thread(current.thread)
            .map_err(|_| KernelStatus::OperationDenied)?;
        if !matches!(
            self.threads[thread_slot],
            ThreadSlot::Ready {
                process: owner,
                ..
            } if owner == current.process
        ) {
            return Err(KernelStatus::OperationDenied);
        }
        let address_space_slot = self
            .locate_address_space(fact.address_space)
            .map_err(|_| KernelStatus::OperationDenied)?;
        let (asid, root) = match self.address_spaces[address_space_slot] {
            AddressSpaceSlot::Live {
                generation,
                asid,
                root,
                process,
                ..
            } if generation == fact.address_space.generation && process == current.process => {
                (asid, root)
            }
            _ => return Err(KernelStatus::OperationDenied),
        };
        let root_gpa = self
            .vm
            .root_gpa(root)
            .map_err(|_| KernelStatus::OperationDenied)?;
        if current.address_space_satp != vm::satp_encode(asid, root_gpa >> 12) {
            return Err(KernelStatus::OperationDenied);
        }
        let active_bit = 1u64
            .checked_shl(u32::from(projected.virtual_hart))
            .ok_or(KernelStatus::OperationDenied)?;
        if self.vm.active_harts_for_root(root).map_err(vm_status)? != active_bit {
            return Err(KernelStatus::WouldBlock);
        }
        Ok(BulkAddressSpaceExecutionProjection {
            kind: BulkAddressSpaceExecutionKind::Current {
                space: fact.address_space,
                hart: projected.virtual_hart,
            },
        })
    }

    /// 调度器在唯一 trap/VM mutation gate 内完成 AddressSpace 切换。
    ///
    /// `old` 只能是当前 exact Live/Frozen AddressSpace，`target` 只能是 Live。
    /// `None` 表示 kernel/idle domain。所有可失败的 identity/mutation/translation
    /// preflight 都在 `switch_hardware` 以前完成；closure 只能不可失败地写入
    /// 参数中的目标 `satp`（`None` 时写 kernel root）。返回时 VM ledger 已以
    /// 一个提交点把 exact hart 从 old 转到 target；resident 位不因切出清除。
    pub(crate) fn switch_address_space(
        &mut self,
        old: Option<ObjectRef>,
        target: Option<ObjectRef>,
        hart: u8,
        switch_hardware: impl FnOnce(Option<usize>),
    ) -> Result<(), KernelStatus> {
        let old_asid = match old {
            Some(space) => {
                let slot = self.locate_address_space_object(space)?;
                if !matches!(
                    self.address_space_mutations[slot],
                    AddressSpaceMutationSlot::Idle
                ) {
                    return Err(KernelStatus::WouldBlock);
                }
                match self.address_spaces[slot] {
                    AddressSpaceSlot::Live { asid, .. } | AddressSpaceSlot::Frozen { asid, .. } => {
                        Some(asid)
                    }
                    _ => return Err(KernelStatus::OperationDenied),
                }
            }
            None => None,
        };
        let (target_asid, target_satp) = match target {
            Some(space) => {
                let slot = self.locate_address_space_object(space)?;
                if !matches!(
                    self.address_space_mutations[slot],
                    AddressSpaceMutationSlot::Idle
                ) {
                    return Err(KernelStatus::WouldBlock);
                }
                match self.address_spaces[slot] {
                    AddressSpaceSlot::Live { asid, root, .. } => {
                        let root_gpa = self.vm.root_gpa(root).map_err(vm_status)?;
                        (Some(asid), Some(vm::satp_encode(asid, root_gpa >> 12)))
                    }
                    _ => return Err(KernelStatus::OperationDenied),
                }
            }
            None => (None, None),
        };
        self.vm
            .switch_asid(old_asid, target_asid, hart, || switch_hardware(target_satp))
            .map_err(vm_status)
    }

    /// MM-backed Buffer跨AddressSpace PTE事务的M1 execution gate。Current投影只能
    /// 来自当前trap，Quiescent只能来自terminal scheduler gate；本方法再从VM ledger
    /// 核对current side的exact active set或两侧均inactive。publication由owner触发；
    /// return可由provider reply、owner cancel或quiescent terminal cleanup触发。lease发布后
    /// scheduler activation对两侧返回WouldBlock，
    /// 直到outer Buffer/Invocation transaction完成并释放。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_bulk_address_space_mutation(
        &mut self,
        owner: ObjectRef,
        owner_space: AddressSpaceId,
        provider: ObjectRef,
        provider_space: AddressSpaceId,
        buffer: ObjectRef,
        invocation: ObjectRef,
        operation_sequence: u64,
        execution: BulkAddressSpaceExecutionProjection,
    ) -> Result<PreparedBulkAddressSpaceMutation, KernelStatus> {
        if owner.kind != HandleType::Process
            || provider.kind != HandleType::Process
            || owner == provider
            || owner_space == provider_space
            || buffer.kind != HandleType::Buffer
            || invocation.kind != HandleType::Invocation
            || operation_sequence == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if let BulkAddressSpaceExecutionKind::Current { space, .. } = execution.kind {
            if space != owner_space && space != provider_space {
                return Err(KernelStatus::InvalidDescriptor);
            }
        }
        let owner_slot = self.locate_address_space(owner_space)?;
        let provider_slot = self.locate_address_space(provider_space)?;
        if owner_slot == provider_slot
            || !matches!(
                self.address_space_mutations[owner_slot],
                AddressSpaceMutationSlot::Idle
            )
            || !matches!(
                self.address_space_mutations[provider_slot],
                AddressSpaceMutationSlot::Idle
            )
        {
            return Err(KernelStatus::WouldBlock);
        }
        let owner_root = match self.address_spaces[owner_slot] {
            AddressSpaceSlot::Live {
                generation,
                root,
                process,
                ..
            } if generation == owner_space.generation && process == owner => root,
            AddressSpaceSlot::Frozen {
                generation,
                root,
                process,
                ..
            } if generation == owner_space.generation
                && process == owner
                && matches!(execution.kind, BulkAddressSpaceExecutionKind::Quiescent) =>
            {
                root
            }
            AddressSpaceSlot::Frozen { .. } => return Err(KernelStatus::ProcessExiting),
            _ => return Err(KernelStatus::OperationDenied),
        };
        let provider_root = match self.address_spaces[provider_slot] {
            AddressSpaceSlot::Live {
                generation,
                root,
                process,
                ..
            } if generation == provider_space.generation && process == provider => root,
            AddressSpaceSlot::Frozen {
                generation,
                root,
                process,
                ..
            } if generation == provider_space.generation
                && process == provider
                && matches!(execution.kind, BulkAddressSpaceExecutionKind::Quiescent) =>
            {
                root
            }
            AddressSpaceSlot::Frozen { .. } => return Err(KernelStatus::ProcessExiting),
            _ => return Err(KernelStatus::OperationDenied),
        };
        let owner_active = self
            .vm
            .active_harts_for_root(owner_root)
            .map_err(vm_status)?;
        let provider_active = self
            .vm
            .active_harts_for_root(provider_root)
            .map_err(vm_status)?;
        let active_sets_match = match execution.kind {
            BulkAddressSpaceExecutionKind::Current { space, hart } => {
                let current_bit = 1u64
                    .checked_shl(hart as u32)
                    .ok_or(KernelStatus::InvalidDescriptor)?;
                if space == owner_space {
                    owner_active == current_bit && provider_active == 0
                } else {
                    provider_active == current_bit && owner_active == 0
                }
            }
            BulkAddressSpaceExecutionKind::Quiescent => owner_active == 0 && provider_active == 0,
        };
        if !active_sets_match {
            return Err(KernelStatus::WouldBlock);
        }
        let identity = BulkAddressSpaceMutationIdentity {
            buffer,
            invocation,
            operation_sequence,
        };
        self.address_space_mutations[owner_slot] = AddressSpaceMutationSlot::Bulk {
            generation: owner_space.generation,
            peer: provider_space,
            identity,
        };
        self.address_space_mutations[provider_slot] = AddressSpaceMutationSlot::Bulk {
            generation: provider_space.generation,
            peer: owner_space,
            identity,
        };
        Ok(PreparedBulkAddressSpaceMutation {
            owner: owner_space,
            owner_root,
            provider: provider_space,
            provider_root,
            identity,
        })
    }

    /// PTE/Resident/Buffer/Invocation outer commit或effect-free abort后的唯一释放点。
    pub(crate) fn release_bulk_address_space_mutation(
        &mut self,
        prepared: PreparedBulkAddressSpaceMutation,
    ) {
        let owner_slot = prepared.owner.slot as usize;
        let provider_slot = prepared.provider.slot as usize;
        assert!(owner_slot < ADDRESS_SPACES && provider_slot < ADDRESS_SPACES);
        assert!(matches!(
            self.address_space_mutations[owner_slot],
            AddressSpaceMutationSlot::Bulk {
                generation,
                peer,
                identity,
            } if generation == prepared.owner.generation
                && peer == prepared.provider
                && identity == prepared.identity
        ));
        assert!(matches!(
            self.address_space_mutations[provider_slot],
            AddressSpaceMutationSlot::Bulk {
                generation,
                peer,
                identity,
            } if generation == prepared.provider.generation
                && peer == prepared.owner
                && identity == prepared.identity
        ));
        self.address_space_mutations[owner_slot] = AddressSpaceMutationSlot::Idle;
        self.address_space_mutations[provider_slot] = AddressSpaceMutationSlot::Idle;
    }

    /// AddressSpace 当前相位观察（MM-1 状态机；测试与 PM 观察用）。持有
    /// exact generation 的句柄在槽归还后报告 `Reclaimed`（页表已释放、
    /// shootdown 已完成），其余旧 generation 一律 `StaleHandle`。
    pub fn address_space_phase(&self, space: ObjectRef) -> Result<AddressSpacePhase, KernelStatus> {
        locate_kind(space, HandleType::AddressSpace, ADDRESS_SPACES)?;
        let address_space = AddressSpaceId::new(space.slot, space.generation)
            .expect("located AddressSpace generation must be non-zero");
        let slot = space.slot as usize;
        match self.address_spaces[slot] {
            AddressSpaceSlot::Building { generation, .. } if generation == space.generation => {
                Ok(AddressSpacePhase::Building)
            }
            AddressSpaceSlot::InitialLayoutSealed { generation, .. }
                if generation == space.generation =>
            {
                Ok(AddressSpacePhase::InitialLayoutSealed)
            }
            AddressSpaceSlot::DraftBound { generation, .. } if generation == space.generation => {
                Ok(AddressSpacePhase::DraftBound)
            }
            AddressSpaceSlot::Live { generation, .. } if generation == space.generation => {
                Ok(AddressSpacePhase::Live)
            }
            AddressSpaceSlot::Frozen { generation, .. } if generation == space.generation => {
                Ok(AddressSpacePhase::Frozen)
            }
            AddressSpaceSlot::DetachPrepared { reclaim }
                if reclaim.address_space == address_space =>
            {
                Ok(AddressSpacePhase::DetachPrepared)
            }
            AddressSpaceSlot::DetachedAwaitingScrub { reclaim, .. }
                if reclaim.address_space == address_space =>
            {
                Ok(AddressSpacePhase::DetachedAwaitingScrub)
            }
            AddressSpaceSlot::TerminalRollback { generation, .. }
                if generation == space.generation =>
            {
                Ok(AddressSpacePhase::TerminalRollback)
            }
            AddressSpaceSlot::Reclaimed { next_generation }
                if next_generation == space.generation.wrapping_add(1) =>
            {
                Ok(AddressSpacePhase::Reclaimed)
            }
            _ => Err(KernelStatus::StaleHandle),
        }
    }

    /// Observe the next exact HiveBase scrub request for a detached address space. This is a
    /// data observation only; the request carries no authority and the root remains unreclaimed.
    pub(crate) fn next_resident_scrub_request<const RP: usize, const RA: usize>(
        &self,
        process: ObjectRef,
        exit: ExitOperationId,
        resident: &ResidentPageAuthority<RP, RA>,
    ) -> Result<Option<ResidentScrubRequest>, KernelStatus> {
        let process_slot = self.locate_process(process)?;
        let termination = match self.processes[process_slot] {
            ProcessSlot::Reclaiming { exit: record, .. } if record.operation == exit => {
                record.termination
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        let space = termination.address_space.ok_or(KernelStatus::StalePermit)?;
        let slot = self.locate_address_space(space)?;
        let AddressSpaceSlot::DetachedAwaitingScrub {
            reclaim,
            next_scrub_page_slot,
            vm_leaf_digest,
            resident_detach_digest,
            detached_page_count,
            detached_attachment_count,
            scrubbed_page_count,
            scrubbed_digest,
            remaining_scrub_page_count,
            ..
        } = self.address_spaces[slot]
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if !reclaim.matches_termination(process, exit, termination) {
            return Err(KernelStatus::StalePermit);
        }
        if reclaim.address_space != space
            || reclaim.unique_page_count != detached_page_count
            || reclaim.scrub_page_count != detached_page_count
            || reclaim.leaf_count != detached_attachment_count
            || scrubbed_page_count.checked_add(remaining_scrub_page_count)
                != Some(detached_page_count)
            || vm_leaf_digest == [0; 32]
            || resident_detach_digest == [0; 32]
            || scrubbed_digest == [0; 32]
        {
            return Err(KernelStatus::OperationDenied);
        }
        let request =
            resident.next_detached_scrub_request(reclaim.teardown_key, next_scrub_page_slot)?;
        if request.is_some() != (remaining_scrub_page_count != 0)
            || (request.is_none()
                && (remaining_scrub_page_count != 0 || scrubbed_page_count != detached_page_count))
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(request)
    }

    /// Verify and consume one exact scrub receipt. All fallible checks precede both resident
    /// recycle and lifecycle progress; a rejected move-only receipt is returned to its caller.
    pub(crate) fn commit_resident_scrub<const RP: usize, const RA: usize>(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        resident: &mut ResidentPageAuthority<RP, RA>,
        receipt: ScrubbedResidentReceipt,
    ) -> Result<(), (KernelStatus, ScrubbedResidentReceipt)> {
        macro_rules! reject {
            ($status:expr) => {
                return Err(($status, receipt))
            };
        }
        let process_slot = match self.locate_process(process) {
            Ok(slot) => slot,
            Err(status) => reject!(status),
        };
        let termination = match self.processes[process_slot] {
            ProcessSlot::Reclaiming { exit: record, .. } if record.operation == exit => {
                record.termination
            }
            _ => reject!(KernelStatus::StalePermit),
        };
        let space = match termination.address_space {
            Some(space) => space,
            None => reject!(KernelStatus::StalePermit),
        };
        let slot = match self.locate_address_space(space) {
            Ok(slot) => slot,
            Err(status) => reject!(status),
        };
        let AddressSpaceSlot::DetachedAwaitingScrub {
            reclaim,
            next_scrub_page_slot,
            vm_leaf_digest,
            resident_detach_digest,
            scrubbed_page_count,
            remaining_scrub_page_count,
            scrubbed_digest,
            detached_page_count,
            detached_attachment_count,
            ..
        } = self.address_spaces[slot]
        else {
            reject!(KernelStatus::StaleHandle);
        };
        if !reclaim.matches_termination(process, exit, termination) {
            reject!(KernelStatus::StalePermit);
        }
        if reclaim.address_space != space
            || reclaim.unique_page_count != detached_page_count
            || reclaim.scrub_page_count != detached_page_count
            || reclaim.leaf_count != detached_attachment_count
            || scrubbed_page_count.checked_add(remaining_scrub_page_count)
                != Some(detached_page_count)
            || vm_leaf_digest == [0; 32]
            || resident_detach_digest == [0; 32]
            || scrubbed_digest == [0; 32]
        {
            reject!(KernelStatus::OperationDenied);
        }
        if remaining_scrub_page_count == 0 {
            reject!(KernelStatus::AlreadyCompleted);
        }
        let key = reclaim.teardown_key;
        let request = match resident.next_detached_scrub_request(key, next_scrub_page_slot) {
            Ok(Some(request)) => request,
            Ok(None) => reject!(KernelStatus::OperationDenied),
            Err(status) => reject!(status),
        };
        if receipt.page() != request.page()
            || receipt.backing_operation() != request.backing_operation()
        {
            reject!(KernelStatus::OperationDenied);
        }
        let recycle = match resident.prepare_detached_recycle(key, receipt.page(), &receipt) {
            Ok(recycle) => recycle,
            Err(status) => reject!(status),
        };
        let receipt_page = receipt.page();
        let receipt_generation = receipt_page.generation_for_authority();
        let receipt_slot = receipt_page.slot_for_authority();
        let receipt_operation = receipt.backing_operation();
        let next_slot = match receipt_slot.checked_add(1) {
            Some(value) => value,
            None => reject!(KernelStatus::ResourceExhausted),
        };
        let next_scrubbed = match scrubbed_page_count.checked_add(1) {
            Some(value) => value,
            None => reject!(KernelStatus::ResourceExhausted),
        };
        let next_remaining = match remaining_scrub_page_count.checked_sub(1) {
            Some(value) => value,
            None => reject!(KernelStatus::OperationDenied),
        };
        let mut next_hasher = blake3::Hasher::new();
        next_hasher.update(b"ScriptOS AddressSpaceDetachedScrubProgress v1\\0");
        next_hasher.update(&scrubbed_digest);
        next_hasher.update(&receipt_slot.to_le_bytes());
        next_hasher.update(&receipt_generation.to_le_bytes());
        next_hasher.update(&receipt_operation.to_le_bytes());
        let next_digest = *next_hasher.finalize().as_bytes();
        if next_digest == [0; 32] {
            reject!(KernelStatus::OperationDenied);
        }
        resident.commit_recycle(recycle, receipt);
        let AddressSpaceSlot::DetachedAwaitingScrub {
            next_scrub_page_slot,
            scrubbed_page_count,
            remaining_scrub_page_count,
            scrubbed_digest,
            ..
        } = &mut self.address_spaces[slot]
        else {
            unreachable!("scrub preflight fixed DetachedAwaitingScrub state");
        };
        *next_scrub_page_slot = next_slot;
        *scrubbed_page_count = next_scrubbed;
        *remaining_scrub_page_count = next_remaining;
        *scrubbed_digest = next_digest;
        Ok(())
    }

    /// 将 SYSTEM MM 已选择的 provider MappingRecord 投影进唯一 runtime layout
    /// ledger，并绑定一个尚不可见的 exact Buffer generation。此处不发布 PTE；
    /// 成功后 caller 对 Buffer slot 的 commit 不再包含可失败步骤。
    pub(crate) fn project_bulk_layout_reservation(
        &mut self,
        prepared_buffer: &PreparedBulkBufferPublication,
        binding: BulkBufferBinding,
    ) -> Result<BulkVirtualLayoutReservation, KernelStatus> {
        if prepared_buffer.reservation() != binding.provider_reservation()
            || prepared_buffer.object().kind != HandleType::Buffer
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let reservation = binding.provider_reservation();
        let projection_slot = reservation.slot() as usize;
        if projection_slot >= self.runtime_mappings.len() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let page_count = usize::try_from(binding.length() / vm::PAGE_SIZE)
            .map_err(|_| KernelStatus::ResourceExhausted)?;
        if page_count == 0 || page_count > MAX_BULK_BUFFER_MAPPING_PAGES {
            return Err(KernelStatus::ResourceExhausted);
        }
        let record = BulkVirtualLayoutReservation {
            id: reservation,
            buffer: prepared_buffer.object(),
            owner_space: binding.owner_space(),
            owner_mapping: binding.owner_mapping(),
            owner_window_offset: binding.window_offset(),
            provider_space: binding.provider_space(),
            provider_mapping: binding.provider_mapping(),
        };
        match self.runtime_mappings[projection_slot] {
            RuntimeAddressMappingSlot::BulkReserved(found) if found == record => return Ok(found),
            RuntimeAddressMappingSlot::Vacant {
                next_generation, ..
            } if next_generation == reservation.generation() => {}
            RuntimeAddressMappingSlot::Vacant { .. } => return Err(KernelStatus::StaleHandle),
            RuntimeAddressMappingSlot::Retired(_) => return Err(KernelStatus::ResourceExhausted),
            _ => return Err(KernelStatus::AlreadyCompleted),
        }

        let owner_slot = self.locate_address_space(binding.owner_space())?;
        let provider_slot = self.locate_address_space(binding.provider_space())?;
        if owner_slot == provider_slot
            || !matches!(
                self.address_space_mutations[owner_slot],
                AddressSpaceMutationSlot::Idle
            )
            || !matches!(
                self.address_space_mutations[provider_slot],
                AddressSpaceMutationSlot::Idle
            )
        {
            return Err(KernelStatus::WouldBlock);
        }
        let (owner_root, owner_layout) = match self.address_spaces[owner_slot] {
            AddressSpaceSlot::Live {
                root,
                layout,
                process,
                ..
            } if process == binding.owner() => (root, layout),
            AddressSpaceSlot::Frozen { .. } => return Err(KernelStatus::ProcessExiting),
            _ => return Err(KernelStatus::OperationDenied),
        };
        let (provider_root, provider_layout) = match self.address_spaces[provider_slot] {
            AddressSpaceSlot::Live {
                root,
                layout,
                process,
                ..
            } if process == binding.provider() => (root, layout),
            AddressSpaceSlot::Frozen { .. } => return Err(KernelStatus::ProcessExiting),
            _ => return Err(KernelStatus::OperationDenied),
        };
        if !owner_layout
            .mappings
            .iter()
            .any(|candidate| *candidate == Some(binding.owner_mapping()))
        {
            return Err(KernelStatus::StalePermit);
        }
        self.verify_record_pages(owner_root, &binding.owner_mapping())?;

        let provider_mapping = binding.provider_mapping();
        let provider_end = provider_mapping
            .base
            .checked_add(provider_mapping.size)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if provider_mapping.base < provider_layout.seal.layout_window_start
            || provider_end > provider_layout.seal.layout_window_end
        {
            return Err(KernelStatus::OperationDenied);
        }
        let provider_range = (provider_mapping.base, provider_end);
        for initial in provider_layout.mappings.iter().flatten() {
            if initial.id == provider_mapping.id {
                return Err(KernelStatus::OperationDenied);
            }
            let guards = guard_ranges(initial)?;
            let occupied = (
                guards.0.map_or(initial.base, |guard| guard.0),
                guards
                    .1
                    .map_or(initial.base + initial.size, |guard| guard.1),
            );
            if range_overlaps(provider_range, occupied) {
                return Err(KernelStatus::OperationDenied);
            }
        }
        for existing in self
            .runtime_mappings
            .iter()
            .filter_map(|slot| slot.reservation())
            .filter(|existing| existing.space() == binding.provider_space())
        {
            let existing_range = (existing.gva(), existing.gva() + existing.length());
            if range_overlaps(provider_range, existing_range) {
                return Err(KernelStatus::OperationDenied);
            }
        }
        for gva in (provider_mapping.base..provider_end).step_by(vm::PAGE_SIZE as usize) {
            if self
                .vm
                .query_perms(provider_root, gva)
                .map_err(vm_status)?
                .is_some()
            {
                return Err(KernelStatus::OperationDenied);
            }
        }
        self.runtime_mappings[projection_slot] = RuntimeAddressMappingSlot::BulkReserved(record);
        Ok(record)
    }

    pub(crate) fn bulk_layout_reservation(
        &self,
        buffer: ObjectRef,
        reservation: VirtualLayoutReservationId,
    ) -> Result<BulkVirtualLayoutReservation, KernelStatus> {
        let state = self
            .runtime_mappings
            .get(reservation.slot() as usize)
            .copied()
            .ok_or(KernelStatus::InvalidDescriptor)?;
        match state {
            RuntimeAddressMappingSlot::BulkReserved(record)
                if record.id == reservation && record.buffer == buffer =>
            {
                Ok(record)
            }
            RuntimeAddressMappingSlot::BulkPublished(mapping)
                if mapping.reservation.id == reservation
                    && mapping.reservation.buffer == buffer =>
            {
                Ok(mapping.reservation)
            }
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// Join the descriptor-derived generic IPC prepare with the unique bulk Buffer custody and
    /// VM/resident prepare. No raw handle, payload object identity or caller-supplied AddressSpace
    /// participates: both AddressSpaces come from the exact Live StartFacts fixed by the IPC
    /// caller/provider route.
    ///
    /// `Ok(None)` means every attachment is an ordinary capability/control/DmaWindow object and
    /// the caller may use the generic visibility tail. M1 admits at most one MM-backed bulk Buffer
    /// and only Start Borrow; permanent Move and all policy/generation failures occur before the first PTE
    /// effect and undo the invisible custody journal.
    fn prepare_bulk_invocation_publication_inner<
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        invocation: &PreparedCallerInvocation,
        objects: &mut ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident_pages: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
        test_execution: Option<BulkAddressSpaceExecutionProjection>,
    ) -> Result<Option<PreparedBulkInvocationPublication>, KernelStatus> {
        let mut selected = None;
        for (object, transfer, requested_rights) in invocation.attachments() {
            if object.kind != HandleType::Buffer {
                continue;
            }
            match objects.bulk_buffer_custody_phase(object) {
                Ok(BulkBufferCustodyPhase::CallerOwned) => {
                    if selected
                        .replace((object, transfer, requested_rights))
                        .is_some()
                    {
                        return Err(KernelStatus::InvalidDescriptor);
                    }
                }
                Ok(_) => return Err(KernelStatus::WrongState),
                // The Buffer authority alone may distinguish immutable control/DmaWindow objects
                // from bulk. Both former classes remain under their existing object lifecycle;
                // neither is upgraded into an MM-backed data plane here.
                Err(KernelStatus::WrongHandleType) => {
                    objects.preflight_generic_ipc_transfer(object)?;
                }
                Err(status) => return Err(status),
            }
        }
        let Some((buffer, transfer, requested_rights)) = selected else {
            return Ok(None);
        };
        if invocation.mode() != InvokeMode::Start {
            return Err(KernelStatus::UnsupportedOperation);
        }
        if transfer != TransferMode::Borrow {
            // Bulk access is an invocation-scoped loan. Generic Move is a permanent ownership
            // transfer and therefore cannot promise automatic return on Reply/cancel/death.
            return Err(KernelStatus::InvalidDescriptor);
        }
        let caller = self.start_fact(invocation.caller())?;
        let provider = self.start_fact(invocation.provider())?;
        let execution = match test_execution {
            Some(execution) => execution,
            None => self.current_bulk_execution_projection(caller.process)?,
        };
        let custody = objects.prepare_bulk_buffer_custody(
            buffer,
            caller.process,
            caller.address_space,
            invocation.invocation(),
            invocation.endpoint(),
            invocation.endpoint_epoch(),
            invocation.publication(),
            provider.process,
            provider.address_space,
            invocation.deadline(),
            invocation.now(),
        )?;
        let required_rights = match custody.mode() {
            PageShareMode::ReadBorrowed => BUFFER_READ,
            PageShareMode::WriteTransferred => BUFFER_READ_WRITE,
            PageShareMode::Private => unreachable!("bulk custody rejects Private access"),
        };
        if requested_rights != required_rights {
            objects
                .abort_bulk_buffer_custody(custody)
                .expect("rights mismatch must leave invisible custody abortable");
            return Err(KernelStatus::OperationDenied);
        }
        if let Err(status) = objects.preflight_bulk_buffer_publication(&custody, invocation.now()) {
            objects
                .abort_bulk_buffer_custody(custody)
                .expect("fresh invisible custody must abort after Buffer preflight failure");
            return Err(status);
        }
        match self.prepare_bulk_mapping_publication(&custody, resident_pages, execution) {
            Ok(mapping) => Ok(Some(PreparedBulkInvocationPublication { custody, mapping })),
            Err(status) => {
                objects
                    .abort_bulk_buffer_custody(custody)
                    .expect("PTE-effect-free mapping failure must abort exact custody");
                Err(status)
            }
        }
    }

    /// Sole production prepare. It derives the execution projection from the same scheduler gate
    /// after discovering an actual bulk attachment; ordinary capability calls therefore do not
    /// require the stronger cross-AddressSpace scheduler fact.
    pub(crate) fn prepare_bulk_invocation_publication<
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        invocation: &PreparedCallerInvocation,
        objects: &mut ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident_pages: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    ) -> Result<Option<PreparedBulkInvocationPublication>, KernelStatus> {
        self.prepare_bulk_invocation_publication_inner(invocation, objects, resident_pages, None)
    }

    #[cfg(test)]
    fn prepare_bulk_invocation_publication_with_execution<
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        invocation: &PreparedCallerInvocation,
        objects: &mut ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident_pages: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
        execution: BulkAddressSpaceExecutionProjection,
    ) -> Result<Option<PreparedBulkInvocationPublication>, KernelStatus> {
        self.prepare_bulk_invocation_publication_inner(
            invocation,
            objects,
            resident_pages,
            Some(execution),
        )
    }

    /// Effect-free rollback for a fully prepared outer transaction. The generic IPC token remains
    /// owned by the caller and must be aborted separately in the same runtime gate.
    pub(crate) fn abort_bulk_invocation_publication<
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        prepared: PreparedBulkInvocationPublication,
        objects: &mut ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident_pages: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    ) {
        self.abort_bulk_mapping_publication(prepared.mapping, resident_pages);
        objects
            .abort_bulk_buffer_custody(prepared.custody)
            .expect("mapping abort retains the exact invisible Buffer custody");
    }

    /// Cross the PTE/resident/Buffer half of the sole visibility commit. The returned execution
    /// lease must remain held while generic IPC publishes the complete provider attachment set,
    /// Endpoint FIFO and caller InvocationHandle; only then may the caller release it.
    pub(crate) fn commit_bulk_invocation_publication<
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        prepared: PreparedBulkInvocationPublication,
        objects: &mut ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident_pages: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    ) -> PreparedBulkAddressSpaceMutation {
        let (receipt, lease) = self.commit_bulk_mapping_publication(
            prepared.mapping,
            &prepared.custody,
            resident_pages,
        );
        objects.commit_bulk_buffer_publication(prepared.custody, receipt);
        lease
    }

    /// Sole Reply terminal composite for an Invocation carrying an MM-backed bulk Buffer. Generic
    /// Reply remains valid for control/DmaWindow/ordinary capability calls, but must fail closed
    /// while ObjectAuthority reports a live bulk custody journal for the Invocation.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reply_with_bulk_return<
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const INVOCATIONS: usize,
        const REPLIES: usize,
        const IPC_THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
        const PROVIDER_HANDLES: usize,
        const CALLER_HANDLES: usize,
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        ipc: &mut IpcAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            INVOCATIONS,
            REPLIES,
            IPC_THREADS,
            SOURCES,
            REGISTRATIONS,
        >,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        objects: &mut ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident_pages: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
        reply_handle: RawHandle,
        request: ReplyRequest,
    ) -> Result<ReplyCommit<IPC_THREADS>, KernelStatus> {
        let mut reply = ipc.prepare_reply_attempt(
            provider_table,
            caller_table,
            objects,
            reply_handle,
            request,
        )?;
        let bulk = match objects.bulk_buffer_for_invocation(reply.invocation()) {
            Ok(bulk) => bulk,
            Err(error) => {
                ipc.abort_reply_attempt(provider_table, caller_table, objects, reply);
                return Err(error);
            }
        };
        let Some(buffer) = bulk else {
            ipc.commit_reply_preterminal(provider_table, caller_table, objects, &mut reply);
            return Ok(ipc.commit_reply_terminal(provider_table, caller_table, objects, reply));
        };
        if !reply.terminal_won() {
            ipc.abort_reply_attempt(provider_table, caller_table, objects, reply);
            return Err(KernelStatus::WrongState);
        }
        let returning = match objects.prepare_bulk_buffer_return(buffer, reply.invocation()) {
            Ok(returning) => returning,
            Err(error) => {
                ipc.abort_reply_attempt(provider_table, caller_table, objects, reply);
                return Err(error);
            }
        };
        if let Err(error) = objects.preflight_bulk_buffer_return(&returning) {
            ipc.abort_reply_attempt(provider_table, caller_table, objects, reply);
            return Err(error);
        }
        let execution = match self.current_bulk_execution_projection(returning.binding().provider())
        {
            Ok(execution) => execution,
            Err(error) => {
                ipc.abort_reply_attempt(provider_table, caller_table, objects, reply);
                return Err(error);
            }
        };
        let mapping = match self.prepare_bulk_mapping_return(&returning, resident_pages, execution)
        {
            Ok(mapping) => mapping,
            Err(error) => {
                ipc.abort_reply_attempt(provider_table, caller_table, objects, reply);
                return Err(error);
            }
        };

        // No fallible operation exists below this line. The execution lease blocks either
        // AddressSpace from becoming runnable until provider PTE/access is gone, owner access is
        // restored, request BorrowScope is removed and the custody journal is CallerOwned.
        let (receipt, lease) = self.commit_bulk_mapping_return(mapping, &returning, resident_pages);
        let restored = objects.commit_bulk_buffer_return(returning, receipt);
        objects
            .preflight_finish_bulk_buffer_return(&restored)
            .expect("mapping return fixed the exact restored bulk custody");
        ipc.commit_reply_preterminal(provider_table, caller_table, objects, &mut reply);
        objects.finish_bulk_buffer_return(restored);
        self.release_bulk_address_space_mutation(lease);
        Ok(ipc.commit_reply_terminal(provider_table, caller_table, objects, reply))
    }

    /// Caller-current sibling of `reply_with_bulk_return`. The Invocation cancel right authenticates
    /// the winner; owner-current execution closes the provider mapping before the request
    /// BorrowScope disappears or terminal readiness wakes the caller.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cancel_with_bulk_return<
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const INVOCATIONS: usize,
        const REPLIES: usize,
        const IPC_THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        ipc: &mut IpcAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            INVOCATIONS,
            REPLIES,
            IPC_THREADS,
            SOURCES,
            REGISTRATIONS,
        >,
        caller_table: &HandleTable<CALLER_HANDLES>,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        objects: &mut ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident_pages: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
        invocation_handle: RawHandle,
        now: Deadline,
    ) -> Result<crate::wait::WakeBatch<IPC_THREADS>, KernelStatus> {
        let mut cancel =
            ipc.prepare_cancel_attempt(caller_table, provider_table, invocation_handle, now)?;
        let Some(buffer) = objects.bulk_buffer_for_invocation(cancel.invocation())? else {
            ipc.commit_cancel_preterminal(provider_table, objects, &mut cancel);
            return Ok(ipc.commit_cancel_terminal(cancel));
        };
        let returning = objects.prepare_bulk_buffer_return(buffer, cancel.invocation())?;
        objects.preflight_bulk_buffer_return(&returning)?;
        let execution = self.current_bulk_execution_projection(returning.binding().owner())?;
        let mapping = self.prepare_bulk_mapping_return(&returning, resident_pages, execution)?;

        // All remaining operations are mechanical commits under the same runtime gate.
        let (receipt, lease) = self.commit_bulk_mapping_return(mapping, &returning, resident_pages);
        let restored = objects.commit_bulk_buffer_return(returning, receipt);
        objects
            .preflight_finish_bulk_buffer_return(&restored)
            .expect("cancel mapping return fixed the restored custody");
        ipc.commit_cancel_preterminal(provider_table, objects, &mut cancel);
        objects.finish_bulk_buffer_return(restored);
        self.release_bulk_address_space_mutation(lease);
        Ok(ipc.commit_cancel_terminal(cancel))
    }

    /// Exact deadline winner when neither owner nor provider AddressSpace is active. The private
    /// Quiescent projection is constructed and consumed entirely inside this lifecycle/VM gate;
    /// no caller supplies a hart mask or boolean. `prepare_bulk_address_space_mutation` rechecks
    /// both VM active sets and reserves both mutation slots before returning.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn expire_with_bulk_return_quiescent<
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const INVOCATIONS: usize,
        const REPLIES: usize,
        const IPC_THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
        const PROVIDER_HANDLES: usize,
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        ipc: &mut IpcAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            INVOCATIONS,
            REPLIES,
            IPC_THREADS,
            SOURCES,
            REGISTRATIONS,
        >,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        objects: &mut ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident_pages: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
        invocation: ObjectRef,
        now: Deadline,
    ) -> Result<crate::wait::WakeBatch<IPC_THREADS>, KernelStatus> {
        let mut expired = ipc.prepare_expire_attempt(provider_table, invocation, now)?;
        let Some(buffer) = objects.bulk_buffer_for_invocation(expired.invocation())? else {
            ipc.commit_expire_preterminal(provider_table, objects, &mut expired);
            return Ok(ipc.commit_expire_terminal(expired));
        };
        let returning = objects.prepare_bulk_buffer_return(buffer, expired.invocation())?;
        objects.preflight_bulk_buffer_return(&returning)?;
        let execution = BulkAddressSpaceExecutionProjection {
            kind: BulkAddressSpaceExecutionKind::Quiescent,
        };
        let mapping = self.prepare_bulk_mapping_return(&returning, resident_pages, execution)?;

        let (receipt, lease) = self.commit_bulk_mapping_return(mapping, &returning, resident_pages);
        let restored = objects.commit_bulk_buffer_return(returning, receipt);
        objects
            .preflight_finish_bulk_buffer_return(&restored)
            .expect("deadline mapping return fixed the restored custody");
        ipc.commit_expire_preterminal(provider_table, objects, &mut expired);
        objects.finish_bulk_buffer_return(restored);
        self.release_bulk_address_space_mutation(lease);
        Ok(ipc.commit_expire_terminal(expired))
    }

    /// Advance one bounded provider-death/D90 IPC step. The Process must already be Frozen and in
    /// `Reclaiming`; this method never invents a death fact. First it monotonically closes all
    /// provider Endpoints to new work. Later calls terminalize at most one Invocation, returning an
    /// MM-backed bulk projection under a quiescent dual-AddressSpace lease when present. Only a
    /// final call with no Pending Invocation or residual request scope consumes the opaque IPC
    /// receipt into the exact D90 record.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn reclaim_provider_ipc_step<
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const INVOCATIONS: usize,
        const REPLIES: usize,
        const IPC_THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
        const BUFFERS: usize,
        const BYTES: usize,
        const DEVICES: usize,
        const DEVICE_ATTACHMENTS: usize,
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        ipc: &mut IpcAuthority<
            '_,
            ENDPOINTS,
            QUEUE,
            INVOCATIONS,
            REPLIES,
            IPC_THREADS,
            SOURCES,
            REGISTRATIONS,
        >,
        objects: &mut ObjectAuthority<BUFFERS, BYTES, DEVICES, DEVICE_ATTACHMENTS>,
        resident_pages: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
        provider: ObjectRef,
        exit: ExitOperationId,
        now: Deadline,
    ) -> Result<D90IpcReclaimProgress<IPC_THREADS>, KernelStatus> {
        let process_slot = self.locate_process(provider)?;
        let already_complete = match self.processes[process_slot] {
            ProcessSlot::Reclaiming { exit: record, .. } if record.operation == exit => {
                if !record.requires_ipc {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                record.ipc_receipt
            }
            ProcessSlot::Reclaiming { .. } => return Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::ExitPending { .. } => return Err(KernelStatus::StalePermit),
            _ => return Err(KernelStatus::StalePermit),
        };
        if already_complete {
            return Ok(D90IpcReclaimProgress {
                invalidated_endpoints: 0,
                terminalized_invocations: 0,
                drained_invocations: 0,
                wakes: WakeBatch::new(),
                complete: true,
            });
        }

        let (invalidated_endpoints, wakes) = ipc.begin_provider_death(provider)?;
        if invalidated_endpoints != 0 {
            return Ok(D90IpcReclaimProgress {
                invalidated_endpoints,
                terminalized_invocations: 0,
                drained_invocations: 0,
                wakes,
                complete: false,
            });
        }

        if let Some(invocation) = ipc.next_pending_provider_invocation(provider)? {
            let mut prepared = {
                let provider_table = self.reclaim_table(provider)?;
                ipc.prepare_provider_dead_attempt(provider_table, provider, invocation, now)?
            };
            let bulk = objects.bulk_buffer_for_invocation(prepared.invocation())?;
            if let Some(buffer) = bulk {
                let returning =
                    objects.prepare_bulk_buffer_return(buffer, prepared.invocation())?;
                objects.preflight_bulk_buffer_return(&returning)?;
                let execution = BulkAddressSpaceExecutionProjection {
                    kind: BulkAddressSpaceExecutionKind::Quiescent,
                };
                let mapping =
                    self.prepare_bulk_mapping_return(&returning, resident_pages, execution)?;

                // From the mapping commit onward every operation is infallible. Provider PTEs and
                // resident custody close before BorrowScope removal and terminal readiness.
                let (receipt, lease) =
                    self.commit_bulk_mapping_return(mapping, &returning, resident_pages);
                let restored = objects.commit_bulk_buffer_return(returning, receipt);
                objects
                    .preflight_finish_bulk_buffer_return(&restored)
                    .expect("D90 mapping return fixed the restored bulk custody");
                {
                    let provider_table = self
                        .reclaim_table(provider)
                        .expect("D90 reclaim table remains bound until finalize");
                    ipc.commit_provider_dead_preterminal(provider_table, objects, &mut prepared);
                }
                objects.finish_bulk_buffer_return(restored);
                self.release_bulk_address_space_mutation(lease);
            } else {
                let provider_table = self
                    .reclaim_table(provider)
                    .expect("D90 reclaim table remains bound until finalize");
                ipc.commit_provider_dead_preterminal(provider_table, objects, &mut prepared);
            }
            let wakes = ipc.commit_provider_dead_terminal(prepared);
            return Ok(D90IpcReclaimProgress {
                invalidated_endpoints: 0,
                terminalized_invocations: 1,
                drained_invocations: 0,
                wakes,
                complete: false,
            });
        }

        let death = {
            let provider_table = self.reclaim_table(provider)?;
            ipc.finish_provider_death(provider, provider_table, objects)?
        };
        self.record_ipc_reclaim_receipt(provider, exit, death.receipt())
            .expect("D90 provider-death step fixed the exact Reclaiming receipt target");
        Ok(D90IpcReclaimProgress {
            invalidated_endpoints: death.invalidated_endpoints,
            terminalized_invocations: 0,
            drained_invocations: death.drained_invocations,
            wakes: death.wakes,
            complete: true,
        })
    }

    /// 将一个 Prepared custody operation 与 exact runtime projection、两侧页表和
    /// ResidentPageAuthority 联合预留。全部步骤只产生不可见 reservation/Retiring 状态；
    /// 任一页失败都会逆序回滚，并释放双 AddressSpace execution lease。
    pub(crate) fn prepare_bulk_mapping_publication<
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        prepared_buffer: &PreparedBulkBufferCustody,
        resident_pages: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
        execution: BulkAddressSpaceExecutionProjection,
    ) -> Result<PreparedBulkMappingPublication, KernelStatus> {
        let binding = prepared_buffer.binding();
        let reservation = binding.provider_reservation();
        let slot = reservation.slot() as usize;
        let projection = match self.runtime_mappings.get(slot).copied() {
            Some(RuntimeAddressMappingSlot::BulkReserved(found))
                if found.id == reservation
                    && found.buffer == prepared_buffer.buffer()
                    && found.owner_space == binding.owner_space()
                    && found.owner_mapping == binding.owner_mapping()
                    && found.owner_window_offset == binding.window_offset()
                    && found.provider_space == binding.provider_space()
                    && found.provider_mapping == binding.provider_mapping() =>
            {
                found
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        let page_count = usize::try_from(binding.length() / vm::PAGE_SIZE)
            .map_err(|_| KernelStatus::ResourceExhausted)?;
        if page_count == 0 || page_count > MAX_BULK_BUFFER_MAPPING_PAGES {
            return Err(KernelStatus::ResourceExhausted);
        }
        let mode = prepared_buffer.mode();
        if !execution.is_current_space(binding.owner_space()) {
            return Err(KernelStatus::OperationDenied);
        }
        let lease = self.prepare_bulk_address_space_mutation(
            binding.owner(),
            binding.owner_space(),
            binding.provider(),
            binding.provider_space(),
            prepared_buffer.buffer(),
            prepared_buffer.invocation(),
            prepared_buffer.operation_sequence(),
            execution,
        )?;
        let mut pages: [Option<PreparedBulkPublicationPage>; MAX_BULK_BUFFER_MAPPING_PAGES] =
            core::array::from_fn(|_| None);
        let owner_permissions = vm::PagePerms {
            read: binding.owner_mapping().read,
            write: binding.owner_mapping().write,
            execute: binding.owner_mapping().execute,
        };
        let provider_permissions = vm::PagePerms {
            read: true,
            write: mode == PageShareMode::WriteTransferred,
            execute: false,
        };
        let mut resident_digest = begin_bulk_resident_set_digest(
            prepared_buffer.buffer(),
            prepared_buffer.invocation(),
            prepared_buffer.operation_sequence(),
            binding,
            mode,
            page_count as u32,
        );

        let prepare_result = (|| {
            for (step, page_slot) in pages.iter_mut().enumerate().take(page_count) {
                let page_offset = step as u64 * vm::PAGE_SIZE;
                let owner_gva = binding
                    .owner_mapping()
                    .base
                    .checked_add(binding.window_offset())
                    .and_then(|base| base.checked_add(page_offset))
                    .ok_or(KernelStatus::InvalidDescriptor)?;
                let provider_gva = binding
                    .provider_mapping()
                    .base
                    .checked_add(page_offset)
                    .ok_or(KernelStatus::InvalidDescriptor)?;
                if self
                    .vm
                    .query_perms(lease.owner_root, owner_gva)
                    .map_err(vm_status)?
                    != Some(owner_permissions)
                {
                    return Err(KernelStatus::OperationDenied);
                }
                let resident = self
                    .vm
                    .query_resident(lease.owner_root, owner_gva)
                    .map_err(vm_status)?
                    .ok_or(KernelStatus::OperationDenied)?;
                let resident_plan = resident_pages.prepare_bulk_publication(
                    resident,
                    binding.owner_space(),
                    binding.owner_mapping(),
                    owner_gva,
                    binding.provider_space(),
                    binding.provider_mapping(),
                    provider_gva,
                    mode,
                )?;
                let owner_plan = match mode {
                    PageShareMode::ReadBorrowed => self
                        .vm
                        .prepare_protect_resident_4k(
                            lease.owner_root,
                            owner_gva,
                            Some(resident),
                            vm::PagePerms {
                                read: true,
                                write: false,
                                execute: false,
                            },
                        )
                        .map(PreparedBulkOwnerPublication::ReadRestrict),
                    PageShareMode::WriteTransferred => self
                        .vm
                        .prepare_unmap_resident_4k(lease.owner_root, owner_gva, resident)
                        .map(PreparedBulkOwnerPublication::WriteUnmap),
                    PageShareMode::Private => unreachable!("Buffer Prepare rejected Private"),
                };
                let owner_plan = match owner_plan {
                    Ok(owner) => owner,
                    Err(error) => {
                        resident_pages.abort_bulk_publication(resident_plan);
                        return Err(vm_status(error));
                    }
                };
                let provider_plan = match self.vm.prepare_map_resident_4k(
                    lease.provider_root,
                    provider_gva,
                    resident_plan.resolved(),
                    provider_permissions,
                ) {
                    Ok(provider) => provider,
                    Err(error) => {
                        match owner_plan {
                            PreparedBulkOwnerPublication::ReadRestrict(owner) => {
                                self.vm.abort_prepared_protect(owner)
                            }
                            PreparedBulkOwnerPublication::WriteUnmap(owner) => {
                                self.vm.abort_prepared_unmap(owner)
                            }
                        }
                        resident_pages.abort_bulk_publication(resident_plan);
                        return Err(vm_status(error));
                    }
                };
                resident_digest.update(&(step as u32).to_le_bytes());
                resident_digest.update(&resident.slot_for_authority().to_le_bytes());
                resident_digest.update(&resident.generation_for_authority().to_le_bytes());
                resident_digest.update(&owner_gva.to_le_bytes());
                resident_digest.update(&provider_gva.to_le_bytes());
                *page_slot = Some(PreparedBulkPublicationPage {
                    owner: Some(owner_plan),
                    resident: Some(resident_plan),
                    provider: Some(provider_plan),
                });
            }
            Ok(())
        })();
        if let Err(status) = prepare_result {
            for page in pages.iter_mut().take(page_count).rev().flatten() {
                if let Some(provider) = page.provider.take() {
                    self.vm.abort_prepared_map(provider);
                }
                if let Some(owner) = page.owner.take() {
                    match owner {
                        PreparedBulkOwnerPublication::ReadRestrict(owner) => {
                            self.vm.abort_prepared_protect(owner)
                        }
                        PreparedBulkOwnerPublication::WriteUnmap(owner) => {
                            self.vm.abort_prepared_unmap(owner)
                        }
                    }
                }
                if let Some(resident) = page.resident.take() {
                    resident_pages.abort_bulk_publication(resident);
                }
            }
            self.release_bulk_address_space_mutation(lease);
            return Err(status);
        }
        let resident_set_digest = *resident_digest.finalize().as_bytes();
        debug_assert!(resident_set_digest.iter().any(|byte| *byte != 0));
        Ok(PreparedBulkMappingPublication {
            lease,
            slot,
            projection,
            mode,
            pages,
            page_count,
            resident_set_digest,
        })
    }

    /// 放弃未发布的整批 VM/resident plans。逆序撤销 provider path，随后恢复 owner
    /// attachment 与 resident mutation 位；runtime projection 始终停留在 BulkReserved。
    pub(crate) fn abort_bulk_mapping_publication<
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        mut prepared: PreparedBulkMappingPublication,
        resident_pages: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    ) {
        assert!(matches!(
            self.runtime_mappings[prepared.slot],
            RuntimeAddressMappingSlot::BulkReserved(found) if found == prepared.projection
        ));
        for page in prepared
            .pages
            .iter_mut()
            .take(prepared.page_count)
            .rev()
            .flatten()
        {
            self.vm.abort_prepared_map(
                page.provider
                    .take()
                    .expect("every prepared provider page must exist"),
            );
            match page
                .owner
                .take()
                .expect("every prepared owner page must exist")
            {
                PreparedBulkOwnerPublication::ReadRestrict(owner) => {
                    self.vm.abort_prepared_protect(owner)
                }
                PreparedBulkOwnerPublication::WriteUnmap(owner) => {
                    self.vm.abort_prepared_unmap(owner)
                }
            }
            resident_pages.abort_bulk_publication(
                page.resident
                    .take()
                    .expect("every prepared resident page must exist"),
            );
        }
        self.release_bulk_address_space_mutation(prepared.lease);
    }

    /// 多页 publication 的不可失败线性化：先关闭全部 owner 写/映射，再推进全部
    /// resident attachment，最后发布 provider PTE。返回 execution lease，outer IPC
    /// 必须在 Buffer custody 与 provider handle 同时可见之后才释放。
    pub(crate) fn commit_bulk_mapping_publication<
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        mut prepared: PreparedBulkMappingPublication,
        prepared_buffer: &PreparedBulkBufferCustody,
        resident_pages: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    ) -> (
        BulkBufferMappingPublicationReceipt,
        PreparedBulkAddressSpaceMutation,
    ) {
        assert_eq!(prepared.projection.buffer, prepared_buffer.buffer());
        assert_eq!(
            prepared.projection.id,
            prepared_buffer.binding().provider_reservation()
        );
        assert_eq!(prepared.mode, prepared_buffer.mode());
        assert!(matches!(
            self.runtime_mappings[prepared.slot],
            RuntimeAddressMappingSlot::BulkReserved(found) if found == prepared.projection
        ));
        for page in prepared
            .pages
            .iter_mut()
            .take(prepared.page_count)
            .flatten()
        {
            match page
                .owner
                .take()
                .expect("every prepared owner page must exist")
            {
                PreparedBulkOwnerPublication::ReadRestrict(owner) => {
                    self.vm.commit_prepared_protect(owner)
                }
                PreparedBulkOwnerPublication::WriteUnmap(owner) => {
                    self.vm.commit_prepared_unmap(owner);
                }
            }
        }
        for page in prepared
            .pages
            .iter_mut()
            .take(prepared.page_count)
            .flatten()
        {
            let expected = page
                .resident
                .as_ref()
                .expect("every prepared resident page must exist")
                .resolved();
            assert_eq!(
                resident_pages.commit_bulk_publication(
                    page.resident
                        .take()
                        .expect("every prepared resident page must exist"),
                ),
                expected
            );
        }
        for page in prepared
            .pages
            .iter_mut()
            .take(prepared.page_count)
            .flatten()
        {
            self.vm.commit_prepared_map(
                page.provider
                    .take()
                    .expect("every prepared provider page must exist"),
            );
        }
        let mapping = BulkAddressMapping {
            reservation: prepared.projection,
            identity: prepared.lease.identity,
            mode: prepared.mode,
            page_count: prepared.page_count as u32,
            resident_set_digest: prepared.resident_set_digest,
        };
        self.runtime_mappings[prepared.slot] = RuntimeAddressMappingSlot::BulkPublished(mapping);
        let receipt = BulkBufferMappingPublicationReceipt::from_lifecycle_mapping_closure(
            prepared_buffer,
            mapping.page_count,
            mapping.resident_set_digest,
        );
        (receipt, prepared.lease)
    }

    /// Return 的 effect-free prepare。provider 必须是 current trap side，owner 已因
    /// blocking invocation 停止执行；逐页精确复核 publication 保存的 resident-set
    /// digest，拒绝任何换页、别名或 mapping generation 漂移。
    pub(crate) fn prepare_bulk_mapping_return<
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        prepared_buffer: &PreparedBulkBufferReturn,
        resident_pages: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
        execution: BulkAddressSpaceExecutionProjection,
    ) -> Result<PreparedBulkMappingReturn, KernelStatus> {
        let binding = prepared_buffer.binding();
        let reservation = binding.provider_reservation();
        let slot = reservation.slot() as usize;
        let mapping = match self.runtime_mappings.get(slot).copied() {
            Some(RuntimeAddressMappingSlot::BulkPublished(found))
                if found.reservation.id == reservation
                    && found.reservation.buffer == prepared_buffer.buffer()
                    && found.reservation.owner_space == binding.owner_space()
                    && found.reservation.owner_mapping == binding.owner_mapping()
                    && found.reservation.owner_window_offset == binding.window_offset()
                    && found.reservation.provider_space == binding.provider_space()
                    && found.reservation.provider_mapping == binding.provider_mapping()
                    && found.identity.buffer == prepared_buffer.buffer()
                    && found.identity.invocation == prepared_buffer.invocation()
                    && found.identity.operation_sequence
                        == prepared_buffer.operation_sequence()
                    && found.mode == prepared_buffer.mode() =>
            {
                found
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        let page_count = usize::try_from(binding.length() / vm::PAGE_SIZE)
            .map_err(|_| KernelStatus::ResourceExhausted)?;
        if page_count == 0
            || page_count > MAX_BULK_BUFFER_MAPPING_PAGES
            || mapping.page_count != page_count as u32
        {
            return Err(KernelStatus::OperationDenied);
        }
        let lease = self.prepare_bulk_address_space_mutation(
            binding.owner(),
            binding.owner_space(),
            binding.provider(),
            binding.provider_space(),
            prepared_buffer.buffer(),
            prepared_buffer.invocation(),
            prepared_buffer.operation_sequence(),
            execution,
        )?;
        let mode = prepared_buffer.mode();
        let provider_permissions = vm::PagePerms {
            read: true,
            write: mode == PageShareMode::WriteTransferred,
            execute: false,
        };
        let restored_owner_permissions = vm::PagePerms {
            read: binding.owner_mapping().read,
            write: binding.owner_mapping().write,
            execute: binding.owner_mapping().execute,
        };
        let mut pages: [Option<PreparedBulkReturnPage>; MAX_BULK_BUFFER_MAPPING_PAGES] =
            core::array::from_fn(|_| None);
        let mut resident_digest = begin_bulk_resident_set_digest(
            prepared_buffer.buffer(),
            prepared_buffer.invocation(),
            prepared_buffer.operation_sequence(),
            binding,
            mode,
            page_count as u32,
        );
        let prepare_result = (|| {
            for (step, page_slot) in pages.iter_mut().enumerate().take(page_count) {
                let page_offset = step as u64 * vm::PAGE_SIZE;
                let owner_gva = binding
                    .owner_mapping()
                    .base
                    .checked_add(binding.window_offset())
                    .and_then(|base| base.checked_add(page_offset))
                    .ok_or(KernelStatus::InvalidDescriptor)?;
                let provider_gva = binding
                    .provider_mapping()
                    .base
                    .checked_add(page_offset)
                    .ok_or(KernelStatus::InvalidDescriptor)?;
                if self
                    .vm
                    .query_perms(lease.provider_root, provider_gva)
                    .map_err(vm_status)?
                    != Some(provider_permissions)
                {
                    return Err(KernelStatus::OperationDenied);
                }
                let resident = self
                    .vm
                    .query_resident(lease.provider_root, provider_gva)
                    .map_err(vm_status)?
                    .ok_or(KernelStatus::OperationDenied)?;
                let expected_owner = if mode == PageShareMode::ReadBorrowed {
                    Some(vm::PagePerms {
                        read: true,
                        write: false,
                        execute: false,
                    })
                } else {
                    None
                };
                if self
                    .vm
                    .query_perms(lease.owner_root, owner_gva)
                    .map_err(vm_status)?
                    != expected_owner
                {
                    return Err(KernelStatus::OperationDenied);
                }
                if mode == PageShareMode::ReadBorrowed
                    && self
                        .vm
                        .query_resident(lease.owner_root, owner_gva)
                        .map_err(vm_status)?
                        != Some(resident)
                {
                    return Err(KernelStatus::OperationDenied);
                }
                let resident_plan = resident_pages.prepare_bulk_return(
                    resident,
                    binding.owner_space(),
                    binding.owner_mapping(),
                    owner_gva,
                    binding.provider_space(),
                    binding.provider_mapping(),
                    provider_gva,
                    mode,
                )?;
                let provider_plan = match self.vm.prepare_unmap_resident_4k(
                    lease.provider_root,
                    provider_gva,
                    resident,
                ) {
                    Ok(provider) => provider,
                    Err(error) => {
                        resident_pages.abort_bulk_return(resident_plan);
                        return Err(vm_status(error));
                    }
                };
                let owner_plan = match mode {
                    PageShareMode::ReadBorrowed => self
                        .vm
                        .prepare_protect_resident_4k(
                            lease.owner_root,
                            owner_gva,
                            Some(resident),
                            restored_owner_permissions,
                        )
                        .map(PreparedBulkOwnerReturn::ReadRestore),
                    PageShareMode::WriteTransferred => self
                        .vm
                        .prepare_map_resident_4k(
                            lease.owner_root,
                            owner_gva,
                            resident_plan.resolved(),
                            restored_owner_permissions,
                        )
                        .map(PreparedBulkOwnerReturn::WriteMap),
                    PageShareMode::Private => unreachable!("Buffer Prepare rejected Private"),
                };
                let owner_plan = match owner_plan {
                    Ok(owner) => owner,
                    Err(error) => {
                        self.vm.abort_prepared_unmap(provider_plan);
                        resident_pages.abort_bulk_return(resident_plan);
                        return Err(vm_status(error));
                    }
                };
                resident_digest.update(&(step as u32).to_le_bytes());
                resident_digest.update(&resident.slot_for_authority().to_le_bytes());
                resident_digest.update(&resident.generation_for_authority().to_le_bytes());
                resident_digest.update(&owner_gva.to_le_bytes());
                resident_digest.update(&provider_gva.to_le_bytes());
                *page_slot = Some(PreparedBulkReturnPage {
                    provider: Some(provider_plan),
                    resident: Some(resident_plan),
                    owner: Some(owner_plan),
                });
            }
            Ok(())
        })();
        let digest_matches = prepare_result.is_ok()
            && constant_time_eq::constant_time_eq_32(
                resident_digest.finalize().as_bytes(),
                &mapping.resident_set_digest,
            );
        if !digest_matches {
            for page in pages.iter_mut().take(page_count).rev().flatten() {
                if let Some(owner) = page.owner.take() {
                    match owner {
                        PreparedBulkOwnerReturn::ReadRestore(owner) => {
                            self.vm.abort_prepared_protect(owner)
                        }
                        PreparedBulkOwnerReturn::WriteMap(owner) => {
                            self.vm.abort_prepared_map(owner)
                        }
                    }
                }
                if let Some(provider) = page.provider.take() {
                    self.vm.abort_prepared_unmap(provider);
                }
                if let Some(resident) = page.resident.take() {
                    resident_pages.abort_bulk_return(resident);
                }
            }
            self.release_bulk_address_space_mutation(lease);
            return Err(prepare_result
                .err()
                .unwrap_or(KernelStatus::OperationDenied));
        }
        Ok(PreparedBulkMappingReturn {
            lease,
            slot,
            mapping,
            pages,
            page_count,
        })
    }

    pub(crate) fn abort_bulk_mapping_return<
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        mut prepared: PreparedBulkMappingReturn,
        resident_pages: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    ) {
        assert!(matches!(
            self.runtime_mappings[prepared.slot],
            RuntimeAddressMappingSlot::BulkPublished(found) if found == prepared.mapping
        ));
        for page in prepared
            .pages
            .iter_mut()
            .take(prepared.page_count)
            .rev()
            .flatten()
        {
            match page
                .owner
                .take()
                .expect("every prepared owner restoration must exist")
            {
                PreparedBulkOwnerReturn::ReadRestore(owner) => {
                    self.vm.abort_prepared_protect(owner)
                }
                PreparedBulkOwnerReturn::WriteMap(owner) => self.vm.abort_prepared_map(owner),
            }
            self.vm.abort_prepared_unmap(
                page.provider
                    .take()
                    .expect("every prepared provider unmap must exist"),
            );
            resident_pages.abort_bulk_return(
                page.resident
                    .take()
                    .expect("every prepared resident return must exist"),
            );
        }
        self.release_bulk_address_space_mutation(prepared.lease);
    }

    /// Return 的不可失败线性化：先撤销全部 provider PTE 并完成 shootdown，再把
    /// resident attachment 归还 owner，最后恢复全部 owner PTE/权限。execution lease
    /// 必须保留到 provider handle 已关闭且 caller return visibility 已发布。
    pub(crate) fn commit_bulk_mapping_return<
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        mut prepared: PreparedBulkMappingReturn,
        prepared_buffer: &PreparedBulkBufferReturn,
        resident_pages: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    ) -> (
        BulkBufferMappingReturnReceipt,
        PreparedBulkAddressSpaceMutation,
    ) {
        assert_eq!(
            prepared.mapping.reservation.buffer,
            prepared_buffer.buffer()
        );
        assert_eq!(
            prepared.mapping.identity.invocation,
            prepared_buffer.invocation()
        );
        assert_eq!(prepared.mapping.mode, prepared_buffer.mode());
        assert!(matches!(
            self.runtime_mappings[prepared.slot],
            RuntimeAddressMappingSlot::BulkPublished(found) if found == prepared.mapping
        ));
        for page in prepared
            .pages
            .iter_mut()
            .take(prepared.page_count)
            .flatten()
        {
            self.vm.commit_prepared_unmap(
                page.provider
                    .take()
                    .expect("every prepared provider unmap must exist"),
            );
        }
        for page in prepared
            .pages
            .iter_mut()
            .take(prepared.page_count)
            .flatten()
        {
            let expected = page
                .resident
                .as_ref()
                .expect("every prepared resident return must exist")
                .resolved();
            assert_eq!(
                resident_pages.commit_bulk_return(
                    page.resident
                        .take()
                        .expect("every prepared resident return must exist"),
                ),
                expected
            );
        }
        for page in prepared
            .pages
            .iter_mut()
            .take(prepared.page_count)
            .flatten()
        {
            match page
                .owner
                .take()
                .expect("every prepared owner restoration must exist")
            {
                PreparedBulkOwnerReturn::ReadRestore(owner) => {
                    self.vm.commit_prepared_protect(owner)
                }
                PreparedBulkOwnerReturn::WriteMap(owner) => self.vm.commit_prepared_map(owner),
            }
        }
        self.runtime_mappings[prepared.slot] =
            RuntimeAddressMappingSlot::BulkReserved(prepared.mapping.reservation);
        let receipt = BulkBufferMappingReturnReceipt::from_lifecycle_mapping_closure(
            prepared_buffer,
            prepared.mapping.page_count,
            prepared.mapping.resident_set_digest,
        );
        (receipt, prepared.lease)
    }

    /// 受信 SYSTEM MM adapter 把 `VirtualLayoutRegistry` 已完成 placement 的 exact
    /// device reservation 投影进 kernel。该入口不选择地址、不铸造 id，也不发布 PTE；普通
    /// Device CapInvoke 只能引用已经存在的投影。
    pub(crate) fn project_device_layout_reservation(
        &mut self,
        space: AddressSpaceId,
        reservation: VirtualLayoutReservationId,
        gva: u64,
        length: u64,
        writable: bool,
    ) -> Result<(), KernelStatus> {
        vm::validate_page_range(gva, length).map_err(vm_status)?;
        let page_count =
            usize::try_from(length / vm::PAGE_SIZE).map_err(|_| KernelStatus::ResourceExhausted)?;
        if page_count > MAX_DEVICE_MAPPING_PAGES {
            return Err(KernelStatus::ResourceExhausted);
        }
        let projection_slot = reservation.slot() as usize;
        if projection_slot >= self.runtime_mappings.len() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let reservation_record = DeviceVirtualLayoutReservation {
            id: reservation,
            space,
            gva,
            length,
            writable,
        };
        match self.runtime_mappings[projection_slot] {
            RuntimeAddressMappingSlot::DeviceReserved(found) if found == reservation_record => {
                return Ok(())
            }
            RuntimeAddressMappingSlot::Vacant {
                next_generation, ..
            } if next_generation == reservation.generation() => {}
            RuntimeAddressMappingSlot::Vacant { .. } => return Err(KernelStatus::StaleHandle),
            RuntimeAddressMappingSlot::Retired(_) => return Err(KernelStatus::ResourceExhausted),
            _ => return Err(KernelStatus::AlreadyCompleted),
        }

        let space_slot = self.locate_address_space(space)?;
        if !matches!(
            self.address_space_mutations[space_slot],
            AddressSpaceMutationSlot::Idle
        ) {
            return Err(KernelStatus::WouldBlock);
        }
        let layout = match self.address_spaces[space_slot] {
            AddressSpaceSlot::Live { layout, .. } => layout,
            AddressSpaceSlot::Frozen { .. } => return Err(KernelStatus::ProcessExiting),
            AddressSpaceSlot::Building { .. }
            | AddressSpaceSlot::InitialLayoutSealed { .. }
            | AddressSpaceSlot::DraftBound { .. }
            | AddressSpaceSlot::DetachPrepared { .. }
            | AddressSpaceSlot::DetachedAwaitingScrub { .. }
            | AddressSpaceSlot::TerminalRollback { .. } => {
                return Err(KernelStatus::OperationDenied)
            }
            AddressSpaceSlot::Vacant { .. }
            | AddressSpaceSlot::Reclaimed { .. }
            | AddressSpaceSlot::Retired => unreachable!("located AddressSpace must be occupied"),
        };
        let range = (
            gva,
            gva.checked_add(length)
                .ok_or(KernelStatus::InvalidDescriptor)?,
        );
        if range.0 < layout.seal.layout_window_start || range.1 > layout.seal.layout_window_end {
            return Err(KernelStatus::OperationDenied);
        }
        for record in layout.mappings.iter().flatten() {
            let guards = guard_ranges(record)?;
            let mapping_range = (
                guards.0.map_or(record.base, |guard| guard.0),
                guards.1.map_or(record.base + record.size, |guard| guard.1),
            );
            if range_overlaps(range, mapping_range) {
                return Err(KernelStatus::OperationDenied);
            }
        }
        for existing in self
            .runtime_mappings
            .iter()
            .filter_map(|slot| slot.reservation())
            .filter(|existing| existing.space() == space)
        {
            let existing_range = (existing.gva(), existing.gva() + existing.length());
            if range_overlaps(range, existing_range) {
                return Err(KernelStatus::OperationDenied);
            }
        }
        self.runtime_mappings[projection_slot] =
            RuntimeAddressMappingSlot::DeviceReserved(reservation_record);
        Ok(())
    }

    /// Read one exact SYSTEM-MM reservation state for lost-result recovery. The target
    /// AddressSpace identity and reservation generation must both match the lifecycle-owned
    /// record; attachment/mapping facts are never accepted from the caller.
    pub(crate) fn observe_device_layout_reservation(
        &self,
        space: AddressSpaceId,
        reservation: VirtualLayoutReservationId,
    ) -> Result<MemoryControlDeviceLayoutObservation, KernelStatus> {
        let slot = reservation.slot() as usize;
        let state = self
            .runtime_mappings
            .get(slot)
            .copied()
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let observation = match state {
            RuntimeAddressMappingSlot::DeviceReserved(found)
                if found.id == reservation && found.space == space =>
            {
                MemoryControlDeviceLayoutObservation::new(
                    MemoryControlDeviceLayoutPhase::DeviceReserved,
                    None,
                    None,
                    None,
                )
            }
            RuntimeAddressMappingSlot::Prepared(found)
                if found.reservation.id == reservation && found.reservation.space == space =>
            {
                mapping_observation(MemoryControlDeviceLayoutPhase::Prepared, found)
            }
            RuntimeAddressMappingSlot::DeviceLive(found)
                if found.reservation.id == reservation && found.reservation.space == space =>
            {
                mapping_observation(MemoryControlDeviceLayoutPhase::DeviceLive, found)
            }
            RuntimeAddressMappingSlot::DeviceClosing(found)
                if found.reservation.id == reservation && found.reservation.space == space =>
            {
                mapping_observation(MemoryControlDeviceLayoutPhase::DeviceClosing, found)
            }
            RuntimeAddressMappingSlot::Released(RuntimeVirtualLayoutReservation::Device(found))
                if found.id == reservation && found.space == space =>
            {
                MemoryControlDeviceLayoutObservation::new(
                    MemoryControlDeviceLayoutPhase::Released,
                    None,
                    None,
                    None,
                )
            }
            RuntimeAddressMappingSlot::Vacant {
                next_generation,
                last_release: Some(RuntimeVirtualLayoutReservation::Device(found)),
            } if reservation.generation().checked_add(1) == Some(next_generation)
                && found.id == reservation
                && found.space == space =>
            {
                MemoryControlDeviceLayoutObservation::new(
                    MemoryControlDeviceLayoutPhase::Released,
                    None,
                    None,
                    None,
                )
            }
            RuntimeAddressMappingSlot::Retired(RuntimeVirtualLayoutReservation::Device(found))
                if found.id == reservation && found.space == space =>
            {
                MemoryControlDeviceLayoutObservation::new(
                    MemoryControlDeviceLayoutPhase::Released,
                    None,
                    None,
                    None,
                )
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        observation.ok_or(KernelStatus::StalePermit)
    }

    /// SYSTEM MM 取消一个尚未被 Device composite 消费的 reservation。`Released` 是
    /// terminal fact，不代表槽已经可复用；必须再由 exact acknowledgement 推进 generation。
    pub(crate) fn release_unconsumed_device_layout_reservation(
        &mut self,
        space: AddressSpaceId,
        reservation: VirtualLayoutReservationId,
    ) -> Result<(), KernelStatus> {
        let slot = reservation.slot() as usize;
        let state = self
            .runtime_mappings
            .get(slot)
            .copied()
            .ok_or(KernelStatus::InvalidDescriptor)?;
        match state {
            RuntimeAddressMappingSlot::DeviceReserved(found)
                if found.id == reservation && found.space == space =>
            {
                self.runtime_mappings[slot] = RuntimeAddressMappingSlot::Released(
                    RuntimeVirtualLayoutReservation::Device(found),
                );
                Ok(())
            }
            RuntimeAddressMappingSlot::Released(RuntimeVirtualLayoutReservation::Device(found))
                if found.id == reservation && found.space == space =>
            {
                Ok(())
            }
            RuntimeAddressMappingSlot::Vacant {
                next_generation,
                last_release: Some(RuntimeVirtualLayoutReservation::Device(found)),
            } if reservation.generation().checked_add(1) == Some(next_generation)
                && found.id == reservation
                && found.space == space =>
            {
                Ok(())
            }
            RuntimeAddressMappingSlot::Retired(RuntimeVirtualLayoutReservation::Device(found))
                if found.id == reservation && found.space == space =>
            {
                Ok(())
            }
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// SYSTEM MM 对 exact `Released` terminal fact 的确认。只有这个提交点才允许同一
    /// registry slot 的下一 generation 投影；回复丢失后的旧 generation 重试幂等成功。
    pub(crate) fn acknowledge_device_layout_release(
        &mut self,
        space: AddressSpaceId,
        reservation: VirtualLayoutReservationId,
    ) -> Result<(), KernelStatus> {
        let slot = reservation.slot() as usize;
        let state = self
            .runtime_mappings
            .get(slot)
            .copied()
            .ok_or(KernelStatus::InvalidDescriptor)?;
        match state {
            RuntimeAddressMappingSlot::Released(RuntimeVirtualLayoutReservation::Device(found))
                if found.id == reservation && found.space == space =>
            {
                self.runtime_mappings[slot] = if reservation.generation() == u32::MAX {
                    RuntimeAddressMappingSlot::Retired(RuntimeVirtualLayoutReservation::Device(
                        found,
                    ))
                } else {
                    RuntimeAddressMappingSlot::Vacant {
                        next_generation: reservation.generation() + 1,
                        last_release: Some(RuntimeVirtualLayoutReservation::Device(found)),
                    }
                };
                Ok(())
            }
            RuntimeAddressMappingSlot::Vacant {
                next_generation,
                last_release: Some(RuntimeVirtualLayoutReservation::Device(found)),
            } if reservation.generation().checked_add(1) == Some(next_generation)
                && found.id == reservation
                && found.space == space =>
            {
                Ok(())
            }
            RuntimeAddressMappingSlot::Retired(RuntimeVirtualLayoutReservation::Device(found))
                if found.id == reservation && found.space == space =>
            {
                Ok(())
            }
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// C2：消费 exact SYSTEM MM reservation，为 Device MMIO attachment 在 Live
    /// AddressSpace 中预留独立 PTE owner 与页表路径。该步骤不发布 PTE，也不接收裸
    /// guest/host physical address；所有可失败检查和容量预留均先于 HiveBase commit。
    pub(crate) fn prepare_device_mapping(
        &mut self,
        space: AddressSpaceId,
        reservation: VirtualLayoutReservationId,
        attachment: DeviceAttachmentId,
        mapping: DeviceMappingId,
        gva: u64,
        length: u64,
        writable: bool,
    ) -> Result<PreparedAddressSpaceDeviceMap, KernelStatus> {
        if attachment.kind != DeviceAttachmentKind::Mmio {
            return Err(KernelStatus::WrongHandleType);
        }
        vm::validate_page_range(gva, length).map_err(vm_status)?;
        let page_count =
            usize::try_from(length / vm::PAGE_SIZE).map_err(|_| KernelStatus::ResourceExhausted)?;
        if page_count > MAX_DEVICE_MAPPING_PAGES {
            return Err(KernelStatus::ResourceExhausted);
        }
        let projection_slot = reservation.slot() as usize;
        let reservation_record = match self.runtime_mappings.get(projection_slot).copied() {
            Some(RuntimeAddressMappingSlot::DeviceReserved(found))
                if found.id == reservation
                    && found.space == space
                    && found.gva == gva
                    && found.length == length
                    && found.writable == writable =>
            {
                found
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        let owner = vm::DevicePteOwner::new(attachment.slot, attachment.generation, mapping.raw())
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let space_slot = self.locate_address_space(space)?;
        if !matches!(
            self.address_space_mutations[space_slot],
            AddressSpaceMutationSlot::Idle
        ) {
            return Err(KernelStatus::WouldBlock);
        }
        let (root, layout) = match self.address_spaces[space_slot] {
            AddressSpaceSlot::Live { root, layout, .. } => (root, layout),
            AddressSpaceSlot::Frozen { .. } => return Err(KernelStatus::ProcessExiting),
            AddressSpaceSlot::Building { .. }
            | AddressSpaceSlot::InitialLayoutSealed { .. }
            | AddressSpaceSlot::DraftBound { .. }
            | AddressSpaceSlot::DetachPrepared { .. }
            | AddressSpaceSlot::DetachedAwaitingScrub { .. }
            | AddressSpaceSlot::TerminalRollback { .. } => {
                return Err(KernelStatus::OperationDenied)
            }
            AddressSpaceSlot::Vacant { .. }
            | AddressSpaceSlot::Reclaimed { .. }
            | AddressSpaceSlot::Retired => unreachable!("located AddressSpace must be occupied"),
        };
        debug_assert!(layout.mappings.iter().flatten().all(|record| {
            let guards = guard_ranges(record).expect("sealed layout guard facts stay valid");
            let mapping_range = (
                guards.0.map_or(record.base, |guard| guard.0),
                guards.1.map_or(record.base + record.size, |guard| guard.1),
            );
            !range_overlaps((gva, gva + length), mapping_range)
        }));
        let record = DeviceAddressMapping {
            reservation: reservation_record,
            attachment,
            mapping,
            owner,
        };
        let mut pages: [Option<vm::PreparedDevicePageMap>; MAX_DEVICE_MAPPING_PAGES] =
            core::array::from_fn(|_| None);
        for step in 0..page_count {
            let va = gva + step as u64 * vm::PAGE_SIZE;
            match self.vm.prepare_map_device_4k(root, va, owner, writable) {
                Ok(prepared) => pages[step] = Some(prepared),
                Err(error) => {
                    for rollback in (0..step).rev() {
                        self.vm.abort_prepared_device_map(
                            pages[rollback]
                                .take()
                                .expect("earlier device leaf reservation must exist"),
                        );
                    }
                    return Err(vm_status(error));
                }
            }
        }
        // VM reservations 全部成功后才发布 outer Prepared record；此前任何失败
        // 对设备 mapping ledger 都是零效果。
        self.runtime_mappings[projection_slot] = RuntimeAddressMappingSlot::Prepared(record);
        Ok(PreparedAddressSpaceDeviceMap {
            slot: projection_slot,
            record,
            pages,
            page_count,
        })
    }

    /// HiveBase aperture commit 后，逐页验证 workspace guest address 可编码且不与内核
    /// 页表池 alias。返回成功后，VS PTE 的最终发布不再包含可失败步骤。
    pub(crate) fn resolve_committed_device_aperture(
        &self,
        prepared: &PreparedAddressSpaceDeviceMap,
        gpa_base: u64,
    ) -> Result<ResolvedAddressSpaceDeviceMap, KernelStatus> {
        if !matches!(
            self.runtime_mappings.get(prepared.slot),
            Some(RuntimeAddressMappingSlot::Prepared(record)) if *record == prepared.record
        ) {
            return Err(KernelStatus::StalePermit);
        }
        let mut pages: [Option<vm::ResolvedDevicePage>; MAX_DEVICE_MAPPING_PAGES] =
            [None; MAX_DEVICE_MAPPING_PAGES];
        for (step, page) in pages.iter_mut().enumerate().take(prepared.page_count) {
            let offset = (step as u64)
                .checked_mul(vm::PAGE_SIZE)
                .ok_or(KernelStatus::InvalidDescriptor)?;
            let gpa = gpa_base
                .checked_add(offset)
                .ok_or(KernelStatus::InvalidDescriptor)?;
            *page = Some(
                self.vm
                    .resolve_device_page(prepared.record.owner, gpa)
                    .map_err(vm_status)?,
            );
        }
        Ok(ResolvedAddressSpaceDeviceMap {
            pages,
            page_count: prepared.page_count,
        })
    }

    /// VS PTE 发布线性化点。调用者已持有同一 mutation gate，且 aperture
    /// resolution 已完成，所以此半段不可失败。
    pub(crate) fn commit_prepared_device_mapping(
        &mut self,
        prepared: PreparedAddressSpaceDeviceMap,
        resolved: ResolvedAddressSpaceDeviceMap,
    ) {
        assert_eq!(prepared.page_count, resolved.page_count);
        assert!(matches!(
            self.runtime_mappings[prepared.slot],
            RuntimeAddressMappingSlot::Prepared(record) if record == prepared.record
        ));
        let PreparedAddressSpaceDeviceMap {
            slot,
            record,
            pages,
            page_count,
            ..
        } = prepared;
        for (prepared_page, resolved_page) in pages.into_iter().zip(resolved.pages).take(page_count)
        {
            self.vm.commit_prepared_device_map(
                prepared_page.expect("every prepared device page must exist"),
                resolved_page.expect("every resolved device page must exist"),
            );
        }
        self.runtime_mappings[slot] = RuntimeAddressMappingSlot::DeviceLive(record);
    }

    /// Device `AlreadyLive` retry must still join the exact SYSTEM MM projection rather than
    /// trusting the Device attachment tombstone alone.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn validate_live_device_mapping(
        &self,
        space: AddressSpaceId,
        reservation: VirtualLayoutReservationId,
        attachment: DeviceAttachmentId,
        mapping: DeviceMappingId,
        gva: u64,
        length: u64,
        writable: bool,
    ) -> Result<(), KernelStatus> {
        let state = self
            .runtime_mappings
            .get(reservation.slot() as usize)
            .copied()
            .ok_or(KernelStatus::InvalidDescriptor)?;
        match state {
            RuntimeAddressMappingSlot::DeviceLive(record)
                if record.reservation
                    == (DeviceVirtualLayoutReservation {
                        id: reservation,
                        space,
                        gva,
                        length,
                        writable,
                    })
                    && record.attachment == attachment
                    && record.mapping == mapping =>
            {
                Ok(())
            }
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// HiveBase prepare/commit 未成功时放弃全部 VS reservation。调用完成后 PTE
    /// 与 outer ledger 都恢复到事务前状态。
    pub(crate) fn abort_prepared_device_mapping(
        &mut self,
        prepared: PreparedAddressSpaceDeviceMap,
    ) {
        assert!(matches!(
            self.runtime_mappings[prepared.slot],
            RuntimeAddressMappingSlot::Prepared(record) if record == prepared.record
        ));
        for prepared_page in prepared
            .pages
            .into_iter()
            .take(prepared.page_count)
            .flatten()
        {
            self.vm.abort_prepared_device_map(prepared_page);
        }
        self.runtime_mappings[prepared.slot] =
            RuntimeAddressMappingSlot::DeviceReserved(prepared.record.reservation);
    }

    /// Effect-free revoke preflight. Live/Frozen AddressSpaces both allow detach; Frozen blocks new
    /// mappings, not exit cleanup. An already `DeviceClosing` exact record is an idempotent retry.
    pub(crate) fn prepare_device_mapping_detach(
        &self,
        space: AddressSpaceId,
        reservation: VirtualLayoutReservationId,
        attachment: DeviceAttachmentId,
        mapping: DeviceMappingId,
    ) -> Result<PreparedAddressSpaceDeviceDetach, KernelStatus> {
        let space_slot = self.locate_address_space(space)?;
        if !matches!(
            self.address_space_mutations[space_slot],
            AddressSpaceMutationSlot::Idle
        ) {
            return Err(KernelStatus::WouldBlock);
        }
        let root = match self.address_spaces[space_slot] {
            AddressSpaceSlot::Live { root, .. } | AddressSpaceSlot::Frozen { root, .. } => root,
            AddressSpaceSlot::Building { .. }
            | AddressSpaceSlot::InitialLayoutSealed { .. }
            | AddressSpaceSlot::DraftBound { .. }
            | AddressSpaceSlot::DetachPrepared { .. }
            | AddressSpaceSlot::DetachedAwaitingScrub { .. }
            | AddressSpaceSlot::TerminalRollback { .. } => {
                return Err(KernelStatus::OperationDenied)
            }
            AddressSpaceSlot::Vacant { .. }
            | AddressSpaceSlot::Reclaimed { .. }
            | AddressSpaceSlot::Retired => unreachable!("located AddressSpace must be occupied"),
        };
        let slot = reservation.slot() as usize;
        let state = self
            .runtime_mappings
            .get(slot)
            .copied()
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let record = match state {
            RuntimeAddressMappingSlot::DeviceLive(record)
                if record.reservation.id == reservation
                    && record.reservation.space == space
                    && record.attachment == attachment
                    && record.mapping == mapping =>
            {
                record
            }
            RuntimeAddressMappingSlot::DeviceClosing(record)
                if record.reservation.id == reservation
                    && record.reservation.space == space
                    && record.attachment == attachment
                    && record.mapping == mapping =>
            {
                return Ok(PreparedAddressSpaceDeviceDetach {
                    slot,
                    record,
                    root: None,
                });
            }
            _ => return Err(KernelStatus::StaleHandle),
        };
        let expected_perms = vm::PagePerms {
            read: true,
            write: record.reservation.writable,
            execute: false,
        };
        for step in 0..record.reservation.length / vm::PAGE_SIZE {
            let va = record.reservation.gva + step * vm::PAGE_SIZE;
            if self.vm.query_device_owner(root, va).map_err(vm_status)? != Some(record.owner)
                || self.vm.query_perms(root, va).map_err(vm_status)? != Some(expected_perms)
            {
                return Err(KernelStatus::OperationDenied);
            }
        }
        Ok(PreparedAddressSpaceDeviceDetach {
            slot,
            record,
            root: Some(root),
        })
    }

    /// VS-first detach commit. The preceding token fixed every leaf owner and permission, so PTE
    /// clear plus sfence and the outer `DeviceClosing` publication contain no fallible step.
    pub(crate) fn commit_device_mapping_detach(
        &mut self,
        prepared: PreparedAddressSpaceDeviceDetach,
    ) -> DeviceClosingAddressSpaceDeviceMap {
        let PreparedAddressSpaceDeviceDetach { slot, record, root } = prepared;
        let Some(root) = root else {
            assert!(matches!(
                self.runtime_mappings[slot],
                RuntimeAddressMappingSlot::DeviceClosing(found) if found == record
            ));
            return DeviceClosingAddressSpaceDeviceMap { slot, record };
        };
        assert!(matches!(
            self.runtime_mappings[slot],
            RuntimeAddressMappingSlot::DeviceLive(found) if found == record
        ));
        for step in 0..record.reservation.length / vm::PAGE_SIZE {
            let va = record.reservation.gva + step * vm::PAGE_SIZE;
            self.vm
                .unmap_device_4k(root, va, record.owner)
                .expect("full device leaf preflight fixed every detach target");
        }
        self.runtime_mappings[slot] = RuntimeAddressMappingSlot::DeviceClosing(record);
        DeviceClosingAddressSpaceDeviceMap { slot, record }
    }

    /// HiveBase 已完成 G-stage unmap + hfence 后消费 receipt，删除最后的
    /// AddressSpace device record。该提交点之后 guest-physical aperture 才可复用。
    pub(crate) fn finish_device_mapping_detach(
        &mut self,
        detached: DeviceClosingAddressSpaceDeviceMap,
    ) {
        assert!(matches!(
            self.runtime_mappings.get(detached.slot),
            Some(RuntimeAddressMappingSlot::DeviceClosing(record)) if *record == detached.record
        ));
        self.runtime_mappings[detached.slot] = RuntimeAddressMappingSlot::Released(
            RuntimeVirtualLayoutReservation::Device(detached.record.reservation),
        );
    }

    /// 测试 fixture：按 SealedLayout 真实化铸造（Building 逐 record 装
    /// PTE -> seal）。失败整槽回滚（页表释放、槽归还），不留 Building
    /// 残骸。正式铸造源是 C3 的 MM 服务；production 不得调用。
    ///
    /// 铸造路径同时把 binding 归属修补为实际分配的 AddressSpace：机制侧
    /// seal 校验要求 `binding.address_space` 与 seal 事实所在的 AS 一致
    /// （fixture 的确定性绑定不知道 mint 时的槽位/代际）。
    #[cfg(test)]
    pub fn mint_sealed_address_space(
        &mut self,
        mut layout: SealedLayout,
    ) -> Result<ObjectRef, KernelStatus> {
        let space = self.address_space_begin()?;
        layout.seal.pager.bind_fixture_address_space(
            AddressSpaceId::new(space.slot, space.generation)
                .expect("minted AddressSpace generation must be non-zero"),
        );
        let sealed = self.mint_layout_pages(space, &layout);
        if sealed.is_err() {
            let _ = self.abort_building_address_space(space, &mut TestResidentPageLifecycle);
        }
        sealed
    }

    /// fixture 内部：逐 record 装 PTE 并 seal（mint 的失败回滚面）。
    #[cfg(test)]
    fn mint_layout_pages(
        &mut self,
        space: ObjectRef,
        layout: &SealedLayout,
    ) -> Result<ObjectRef, KernelStatus> {
        for record in layout.mappings.iter().flatten() {
            self.address_space_map(space, *record)?;
        }
        self.address_space_seal(space, layout.seal)
    }

    /// 放弃尚未 seal 的 Building AddressSpace。全部 MappingRecord/PTE、resident
    /// attachment、页表根与 ASID 先做只读 preflight，再在同一 lifecycle gate
    /// 内不可失败地逆序释放并推进 AddressSpace generation。该入口只接受
    /// Building；seal/DraftBound/Live 必须走正式 D90，不能借启动回滚绕过死亡
    /// 与审计事实。
    pub fn abort_building_address_space<R: ResidentPageLifecycle>(
        &mut self,
        space: ObjectRef,
        resident_lifecycle: &mut R,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_address_space_object(space)?;
        match self.address_spaces[slot] {
            AddressSpaceSlot::Building {
                generation,
                asid,
                root,
                mappings,
                initial_reservations,
                ..
            } => {
                if initial_reservations
                    .iter()
                    .any(|item| !matches!(item, InitialMappingReservation::Vacant))
                {
                    return Err(KernelStatus::OperationDenied);
                }
                verify_layout_pte_consistency(&self.vm, root, &mappings, None)?;
                self.vm.preflight_release_asid(asid).map_err(vm_status)?;
                let address_space = AddressSpaceId::new(space.slot, generation)
                    .expect("located AddressSpace generation is non-zero");
                for record in mappings.iter().flatten() {
                    self.preflight_record_release(root, address_space, record, resident_lifecycle)?;
                }
                for record in mappings.iter().rev().flatten() {
                    self.unmap_record_pages_releasing(
                        root,
                        address_space,
                        record,
                        resident_lifecycle,
                    );
                }
                self.vm
                    .free_root(root)
                    .expect("abort preflight fixed an empty page-table tree");
                self.vm
                    .release_asid(asid)
                    .expect("abort preflight fixed exact live ASID");
                self.address_spaces[slot] = recycle_slot(generation);
                Ok(())
            }
            _ => Err(KernelStatus::StaleHandle),
        }
    }

    /// 核对一条记录的每页 PTE 与记录权限完全一致（一致性不变量）。
    fn verify_record_pages(
        &self,
        root: vm::TableRef,
        record: &MappingRecord,
    ) -> Result<(), KernelStatus> {
        let expected = vm::PagePerms {
            read: record.read,
            write: record.write,
            execute: record.execute,
        };
        for va in record_pages(record) {
            match self.vm.query_perms(root, va).map_err(vm_status)? {
                Some(perms) if perms == expected => {}
                _ => return Err(KernelStatus::OperationDenied),
            }
        }
        Ok(())
    }

    fn preflight_record_release<R: ResidentPageLifecycle>(
        &self,
        root: vm::TableRef,
        address_space: AddressSpaceId,
        record: &MappingRecord,
        resident_lifecycle: &R,
    ) -> Result<(), KernelStatus> {
        self.verify_record_pages(root, record)?;
        for va in record_pages(record) {
            let resident = self
                .vm
                .query_resident(root, va)
                .map_err(vm_status)?
                .ok_or(KernelStatus::InvalidDescriptor)?;
            resident_lifecycle.preflight_release(ResidentReleaseSite {
                page: resident,
                address_space,
                gva: va,
            })?;
        }
        Ok(())
    }

    fn unmap_record_pages_releasing<R: ResidentPageLifecycle>(
        &mut self,
        root: vm::TableRef,
        address_space: AddressSpaceId,
        record: &MappingRecord,
        resident_lifecycle: &mut R,
    ) {
        for va in record_pages(record) {
            let resident = self
                .vm
                .unmap_4k(root, va)
                .expect("release preflight fixed exact resident leaf");
            resident_lifecycle.commit_release(ResidentReleaseSite {
                page: resident,
                address_space,
                gva: va,
            });
        }
    }

    /// 以 ObjectRef 定位 AddressSpace 槽（kind/容量/generation 校验）。
    fn locate_address_space_object(&self, space: ObjectRef) -> Result<usize, KernelStatus> {
        locate_kind(space, HandleType::AddressSpace, ADDRESS_SPACES)?;
        let id = AddressSpaceId::new(space.slot, space.generation)
            .expect("located AddressSpace generation must be non-zero");
        self.locate_address_space(id)
    }

    /// StartPrepare（wire §4.3）：11-word descriptor + 唯一 `Move(AddressSpaceHandle)`
    /// attachment。全部可失败步骤（descriptor/authority/launch 唯一性/AS seal/
    /// 容量预检）先完成；任一步失败不留下 Process/permit/半 transfer，caller 的
    /// AddressSpace handle 原样保留。成功后 AddressSpace 归 Draft Process
    /// （sealed-unbound -> DraftBound），abort 走 D90 不返还 assembler，并在
    /// caller table 安装 a1=ProcessHandle / a2=StartPermit。
    pub fn start_prepare<const SOURCE: usize>(
        &mut self,
        source: &mut HandleTable<SOURCE>,
        authority: ObjectRef,
        words: &[u64],
        address_space: RawHandle,
        mode: TransferMode,
        now: Deadline,
    ) -> Result<PreparedLaunch, KernelStatus> {
        let descriptor = parse_start_prepare_words(words)?;

        // authority scope：身份/ABI/class/预算全部由此派生。
        let authority_slot = self.locate_launch_authority(authority)?;
        let (scope, drafts_remaining, revocation_epoch, generation) =
            match self.authorities[authority_slot] {
                LaunchAuthoritySlot::Occupied {
                    generation,
                    revocation_epoch,
                    drafts_remaining,
                    scope,
                    ..
                } => (scope, drafts_remaining, revocation_epoch, generation),
                _ => unreachable!("located authority must be occupied"),
            };
        // BootServiceSet roots are created only by the boot materialization transaction, which
        // reserves the whole generation and pre-seals every root permit. The public StartPrepare
        // path is assembler-only; accepting a BootRoot scope here would create a boot issuer
        // outside the generation ledger and its all-root capacity/rollback contract.
        if scope.issuer != IssuerClass::Assembler {
            return Err(KernelStatus::OperationDenied);
        }
        if descriptor.abi_revision != KERNEL_ABI_REVISION
            || scope.abi_revision != KERNEL_ABI_REVISION
        {
            return Err(KernelStatus::AbiRevisionMismatch);
        }
        if descriptor.execution_class != scope.execution_class {
            return Err(KernelStatus::OperationDenied);
        }
        // 拒绝以 ExecutionClass::None 启动 Ready Thread（preflight 校验；
        // mint 已拒绝 None scope，此处为 descriptor 侧防御）。
        if descriptor.execution_class == ExecutionClass::None {
            return Err(KernelStatus::OperationDenied);
        }
        if drafts_remaining == 0 {
            return Err(KernelStatus::ResourceExhausted);
        }
        if now.clock_epoch != scope.deadline.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if now.ticks > scope.deadline.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        if self.launch_operation_in_use(authority, descriptor.launch_operation) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let epoch = LifecycleEpoch::new(self.next_lifecycle_epoch)
            .ok_or(KernelStatus::ResourceExhausted)?;
        if self.next_lifecycle_epoch == u64::MAX {
            // 不回绕，也不把最后一个值发布后留下无法表达的 next state。
            return Err(KernelStatus::ResourceExhausted);
        }

        // 唯一 attachment：Move(AddressSpaceHandle)，且 source 未借用。
        if mode != TransferMode::Move {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let capability = *source.resolve(address_space, HandleType::AddressSpace, Rights::NONE)?;
        if capability.is_borrowed() {
            return Err(KernelStatus::OperationDenied);
        }
        let space = AddressSpaceId::new(capability.object.slot, capability.object.generation)
            .expect("located AddressSpace generation must be non-zero");

        // AddressSpace 必须 sealed-unbound，且 seal 固定同一 launch/assembly
        // 布局；entry/stack/TLS 引用必须属于当前 mapping generation。
        let space_slot = self.locate_address_space(space)?;
        let layout = match self.address_spaces[space_slot] {
            AddressSpaceSlot::InitialLayoutSealed { layout, .. } => layout,
            AddressSpaceSlot::DraftBound { .. }
            | AddressSpaceSlot::Live { .. }
            | AddressSpaceSlot::Frozen { .. }
            | AddressSpaceSlot::DetachPrepared { .. }
            | AddressSpaceSlot::DetachedAwaitingScrub { .. }
            | AddressSpaceSlot::TerminalRollback { .. } => {
                return Err(KernelStatus::AlreadyCompleted)
            }
            AddressSpaceSlot::Building { .. } => return Err(KernelStatus::InvalidDescriptor),
            AddressSpaceSlot::Vacant { .. }
            | AddressSpaceSlot::Reclaimed { .. }
            | AddressSpaceSlot::Retired => unreachable!(),
        };
        if layout.seal.launch_operation != descriptor.launch_operation
            || layout.seal.assembly_revision != descriptor.assembly_revision
        {
            return Err(KernelStatus::OperationDenied);
        }
        match (scope.subject, layout.seal.pager) {
            (ExecutionSubject::User(_), InitialPagerMode::ServicePager(_)) => {}
            (
                ExecutionSubject::BootRoot { generation, role },
                InitialPagerMode::BootWired {
                    generation: sealed_generation,
                    role: sealed_role,
                },
            ) if generation == sealed_generation && role == sealed_role => {}
            _ => return Err(KernelStatus::OperationDenied),
        }
        if !layout_belongs_to_generation(&layout, descriptor.entry.raw())
            || !layout_belongs_to_generation(&layout, descriptor.stack.raw())
            || descriptor
                .tls
                .is_some_and(|id| !layout_belongs_to_generation(&layout, id.raw()))
        {
            return Err(KernelStatus::OperationDenied);
        }

        // —— 全部可失败步骤完成；以下只在同一 gate 内改状态 ——
        let process_slot = self
            .processes
            .iter()
            .position(|item| matches!(item, ProcessSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let process_generation = match self.processes[process_slot] {
            ProcessSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected process slot must be vacant"),
        };
        let thread_slot = self
            .threads
            .iter()
            .position(|item| matches!(item, ThreadSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let thread_generation = match self.threads[thread_slot] {
            ThreadSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected thread slot must be vacant"),
        };
        let permit_slot = self
            .permits
            .iter()
            .position(|item| matches!(item, PermitSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let permit_generation = match self.permits[permit_slot] {
            PermitSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected permit slot must be vacant"),
        };
        // AS 消费释放 1 槽后仍需容纳 ProcessHandle + StartPermit 两个安装。
        if source.available() < 1 {
            return Err(KernelStatus::HandleTableFull);
        }

        let process = process_ref(process_slot as u32, process_generation);
        let thread = ObjectRef::new(HandleType::Thread, thread_slot as u32, thread_generation)
            .expect("thread generation must be non-zero");
        let permit = ObjectRef::new(
            HandleType::StartPermit,
            permit_slot as u32,
            permit_generation,
        )
        .expect("permit generation must be non-zero");
        let context = ExecutionContext {
            subject: scope.subject,
            workspace: scope.workspace,
            package_instance: descriptor.package_instance,
        };
        let plan = InitialThreadPlan {
            entry: descriptor.entry,
            entry_offset: descriptor.entry_offset,
            stack: descriptor.stack,
            initial_sp_offset: descriptor.initial_sp_offset,
            tls: descriptor.tls,
            tls_offset: descriptor.tls_offset,
            execution_class: descriptor.execution_class,
            layout_seal_generation: layout.seal.generation,
            layout_seal_digest: initial_layout_seal_digest(&layout.seal),
            pager: layout.seal.pager,
        };
        let issuer = match scope.subject {
            ExecutionSubject::User(_) => PermitIssuer::Assembler {
                assembly: descriptor.assembly_revision,
            },
            ExecutionSubject::BootRoot { .. } => {
                unreachable!("assembler-only StartPrepare cannot carry a BootRoot subject")
            }
        };
        let image = PreparedImage {
            context,
            plan,
            address_space: space,
            thread,
            abi_revision: descriptor.abi_revision,
        };

        // —— 全部可失败步骤完成；以下只在同一 gate 内改状态 ——
        // production reservation：预留唯一真实 Process/Thread 槽（kernel 私有
        // token）。host fixture no-op（槽已预占）；生产实现失败 = StartPrepare
        // 原子失败，不留部分预留。
        ProcessPublicationAccess::reserve_launch_slots(self, process, thread)?;
        self.publication.reserve_launch_slots(process, thread)?;

        // mutations（不可失败）：AS Move（不 release，所有权转入 DraftBound）、
        // Process/Thread/Permit 发布、caller table 安装 a1/a2、预算扣减。
        source
            .consume_without_release(address_space)
            .expect("StartPrepare preflight fixed the exact movable AddressSpace handle");
        let (asid, root) = match self.address_spaces[space_slot] {
            AddressSpaceSlot::InitialLayoutSealed { asid, root, .. } => (asid, root),
            _ => unreachable!("sealed slot must remain sealed until this gate"),
        };
        self.address_spaces[space_slot] = AddressSpaceSlot::DraftBound {
            generation: space.generation,
            asid,
            root,
            layout,
            process,
        };
        self.processes[process_slot] = ProcessSlot::Prepared {
            generation: process_generation,
            lifecycle_epoch: epoch,
            image,
            permit: Some(permit),
        };
        self.threads[thread_slot] = ThreadSlot::Created {
            generation: thread_generation,
            process,
            execution_class: plan.execution_class,
        };
        self.permits[permit_slot] = PermitSlot::Prepared {
            generation: permit_generation,
            issuer,
            launch: descriptor.launch_operation,
            process,
            lifecycle_epoch: epoch,
            authority,
            authority_generation: AuthorityGeneration::new(generation as u64)
                .expect("authority generation must be non-zero"),
            revocation_epoch,
            boot_observation: BootPermitObservation::Ordinary,
            coordinator: None,
            plan,
            address_space: space,
            context,
            abi_revision: descriptor.abi_revision,
        };
        let process_raw = install_kernel_handle(source, process)
            .expect("StartPrepare capacity preflight reserved the ProcessHandle result slot");
        let permit_raw = install_kernel_handle(source, permit)
            .expect("consuming AddressSpace reserved the StartPermit result slot");
        self.next_lifecycle_epoch += 1;
        match &mut self.authorities[authority_slot] {
            LaunchAuthoritySlot::Occupied {
                drafts_remaining, ..
            } => *drafts_remaining -= 1,
            _ => unreachable!("located authority must remain occupied"),
        }
        Ok(PreparedLaunch {
            process: process_raw,
            permit: permit_raw,
        })
    }

    /// StartStageHandles（wire §4.3）：`attachment_count = 1..=8`，
    /// `words[i]` 是 `attachments[i]` 的目标 local slot（本批与既有 staging 中
    /// 唯一且小于实现上限）。只接受 `Move | Delegate`，Borrow 拒绝；可多次累积
    /// staging；一次调用内任一失败恢复该批全部 mutation，既有成功 staging 不变。
    /// 成功返回累计 staged 数。
    pub fn start_stage_handles<O: ObjectAccess, const SOURCE: usize>(
        &mut self,
        source: &mut HandleTable<SOURCE>,
        coordinator: ObjectRef,
        permit: ObjectRef,
        requests: &[TransferRequest],
        target_slots: &[u32],
        objects: &mut O,
    ) -> Result<usize, KernelStatus> {
        let permit_slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        if coordinator.kind != HandleType::Process || coordinator.generation == 0 {
            return Err(KernelStatus::WrongHandleType);
        }
        let (issuer, process, authority, authority_generation, bound_coordinator) =
            match self.permits[permit_slot] {
                PermitSlot::Prepared {
                    issuer,
                    process,
                    authority,
                    authority_generation,
                    coordinator,
                    ..
                } => (
                    issuer,
                    process,
                    authority,
                    authority_generation,
                    coordinator,
                ),
                PermitSlot::Consumed { .. } => return Err(KernelStatus::AlreadyCompleted),
                PermitSlot::Aborted { .. } => return Err(KernelStatus::StalePermit),
                PermitSlot::BootReserved { .. } => return Err(KernelStatus::OperationDenied),
                PermitSlot::Vacant { .. } | PermitSlot::Retired => unreachable!(),
            };
        // BootServiceSet tables were sealed by the boot materialization transaction. They cannot
        // be extended through the ordinary caller-table staging path; doing so would bypass the
        // signed InitialHandlePlan and the generation-wide composite gate.
        if matches!(issuer, PermitIssuer::BootServiceSet { .. }) {
            return Err(KernelStatus::OperationDenied);
        }
        if bound_coordinator.is_some_and(|owner| owner != coordinator) {
            return Err(KernelStatus::OperationDenied);
        }
        source.preflight_pin_start_permit(permit)?;
        let process_slot = self.require_prepared_with_permit(process, permit)?;
        if requests.is_empty() || requests.len() > MAX_HANDLE_ATTACHMENTS as usize {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if target_slots.len() != requests.len() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        // authority 仍处于同一 generation（撤销/重铸后不许继续累积 staging），
        // 且 staged 预算有界。
        let authority_slot = self.locate_launch_authority(authority)?;
        let (scope, staged) = match self.authorities[authority_slot] {
            LaunchAuthoritySlot::Occupied {
                generation: found,
                staged,
                scope,
                ..
            } if AuthorityGeneration::new(found as u64) == Some(authority_generation) => {
                (scope, staged)
            }
            LaunchAuthoritySlot::Occupied { .. } => return Err(KernelStatus::StalePermit),
            _ => unreachable!("located authority must be occupied"),
        };
        let required = requests.len() as u32;
        if staged
            .checked_add(required)
            .is_none_or(|total| total > scope.resource_budget)
        {
            return Err(KernelStatus::ResourceExhausted);
        }
        prepare_initial_handles_at(
            source,
            self.publication.handles_mut(process_slot),
            requests,
            permit,
            target_slots,
            objects,
        )?;
        // 第一批成功 staging 才同时提交 owner binding 与 handle-local Move pin；
        // 任一此前失败都保持 coordinator=None / Movable。
        source.commit_pin_start_permit(permit);
        match &mut self.permits[permit_slot] {
            PermitSlot::Prepared {
                coordinator: owner, ..
            } => match *owner {
                Some(found) => debug_assert_eq!(found, coordinator),
                None => *owner = Some(coordinator),
            },
            _ => unreachable!("staging cannot change permit state inside one gate"),
        }
        match &mut self.authorities[authority_slot] {
            LaunchAuthoritySlot::Occupied { staged: used, .. } => *used += required,
            _ => unreachable!("located authority must remain occupied"),
        }
        Ok(self.publication.handles(process_slot).pending())
    }

    /// meta `Close(StartPermit)` 的 authority 侧：Commit 前 = 幂等 abort（Move
    /// source 恢复 exact raw slot/generation，Delegate reservation release，
    /// Draft Process -> StartFailed -> Reclaiming）；Commit 后只释放 permit
    /// observation，不影响 Live Process。permit 观察本身由调用方 table 关闭。
    pub fn close_permit<O: ObjectAccess, const SOURCE: usize>(
        &mut self,
        source: &mut HandleTable<SOURCE>,
        permit: ObjectRef,
        objects: &mut O,
    ) -> Result<usize, KernelStatus> {
        let permit_slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        source
            .preflight_pin_start_permit(permit)
            .map_err(|_| KernelStatus::OperationDenied)?;
        match self.permits[permit_slot] {
            PermitSlot::Prepared {
                issuer: PermitIssuer::BootServiceSet { .. },
                ..
            } => Err(KernelStatus::OperationDenied),
            PermitSlot::Prepared { process, .. } => self.abort(source, process, objects),
            PermitSlot::Consumed { .. } => Ok(0),
            PermitSlot::Aborted { .. } => Ok(0),
            PermitSlot::BootReserved { .. } => Err(KernelStatus::OperationDenied),
            PermitSlot::Vacant { .. } | PermitSlot::Retired => unreachable!(),
        }
    }

    /// BootServiceSet StartCommit 的 effect-free half。与普通 StartCommit 共用 exact
    /// lifecycle/AddressSpace/production publication invariants，但从目标 Process 自己的
    /// `BootStaged` table 重查 typed grants；它不接受、也不构造一个 caller/source table。
    ///
    /// `coordinator=None` 只供 PM-first composite 使用；其它 root 必须传入已 Live 的 PM，
    /// 且 PM table 中该 root 的唯一 StartPermit 必须已经 coordinator-pinned。任何失败都
    /// 保持 draft/table/permit/ledger 不变，由外层 generation composite 选择 exact terminal
    /// failure 路径，不能在其它 authority 尚未 preflight 时局部 abort lifecycle。
    pub(crate) fn preflight_boot_start_commit<O: ObjectAccess>(
        &mut self,
        draft: &BootRootLaunchDraft,
        coordinator: Option<ObjectRef>,
        expected_initial_table: HandleTableSnapshotId,
        objects: &O,
        now: Deadline,
    ) -> Result<PreparedBootStartCommit, KernelStatus> {
        self.validate_boot_launch_draft(draft)?;
        if expected_initial_table.bytes() == [0; 32]
            || self.publication.handles(draft.process_slot).snapshot_id() != expected_initial_table
        {
            return Err(KernelStatus::StalePermit);
        }

        let (
            authority_generation,
            revocation_epoch,
            bound_coordinator,
            boot_observation,
            thread_plan,
            address_space,
            abi_revision,
        ) = match self.permits[draft.permit_slot] {
            PermitSlot::Prepared {
                generation,
                issuer: PermitIssuer::BootServiceSet { generation: boot },
                process,
                lifecycle_epoch,
                authority,
                authority_generation,
                revocation_epoch,
                boot_observation,
                coordinator,
                plan,
                address_space,
                abi_revision,
                ..
            } if generation == draft.permit.generation
                && boot == draft.boot_generation
                && process == draft.process
                && lifecycle_epoch == draft.lifecycle_epoch
                && authority == draft.authority =>
            {
                (
                    authority_generation,
                    revocation_epoch,
                    coordinator,
                    boot_observation,
                    plan,
                    address_space,
                    abi_revision,
                )
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        match coordinator {
            None if bound_coordinator.is_none()
                && boot_observation == BootPermitObservation::Unissued => {}
            Some(owner)
                if bound_coordinator == Some(owner)
                    && boot_observation == BootPermitObservation::Published { owner } =>
            {
                let owner_slot = self.locate_process(owner)?;
                if !matches!(self.processes[owner_slot], ProcessSlot::Live { .. })
                    || self
                        .publication
                        .handles(owner_slot)
                        .preflight_pin_start_permit(draft.permit)
                        .is_err()
                    || !matches!(
                        self.publication
                            .handles(owner_slot)
                            .start_permit_is_coordinator_pinned(draft.permit),
                        Ok(true)
                    )
                {
                    return Err(KernelStatus::OperationDenied);
                }
            }
            _ => return Err(KernelStatus::OperationDenied),
        }

        let image = match self.processes[draft.process_slot] {
            ProcessSlot::Prepared {
                generation,
                lifecycle_epoch,
                image,
                permit: Some(permit),
            } if generation == draft.process.generation
                && lifecycle_epoch == draft.lifecycle_epoch
                && permit == draft.permit
                && image.thread == draft.thread
                && image.address_space == draft.address_space =>
            {
                image
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        if image.plan != thread_plan || address_space != draft.address_space {
            return Err(KernelStatus::StalePermit);
        }
        self.recheck_authority_scope(
            draft.authority,
            authority_generation,
            revocation_epoch,
            now,
            abi_revision,
            thread_plan.execution_class,
        )?;
        let authority_slot = self.locate_launch_authority(draft.authority)?;
        let expected_staged = match self.authorities[authority_slot] {
            LaunchAuthoritySlot::Occupied {
                generation,
                staged,
                scope,
                ..
            } if generation == draft.authority.generation
                && staged == scope.resource_budget
                && usize::try_from(staged).is_ok() =>
            {
                staged as usize
            }
            _ => return Err(KernelStatus::StalePermit),
        };

        let space_slot = self.locate_address_space(address_space)?;
        if !matches!(
            self.address_spaces[space_slot],
            AddressSpaceSlot::DraftBound { process, .. } if process == draft.process
        ) {
            return Err(KernelStatus::StalePermit);
        }
        let execution = self.validate_layout_for_commit(space_slot, &thread_plan, draft.launch)?;
        ProcessPublicationAccess::preflight_commit(self, draft.process, draft.thread)?;
        self.publication
            .preflight_commit(draft.process, draft.thread)?;

        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS InitialGrantDigest v1\0");
        let mut initial_objects = [None; MAX_INITIAL_HANDLE_ENTRIES];
        let mut initial_object_count = 0usize;
        let mut published_permit_count = 0usize;
        let staged_count = for_each_staged_grant(
            self.publication.handles(draft.process_slot),
            draft.permit,
            |view| {
                let object = view.capability.object;
                if initial_object_count >= initial_objects.len() {
                    return Err(KernelStatus::ResourceExhausted);
                }
                initial_objects[initial_object_count] = Some(object);
                initial_object_count += 1;
                let revocation = match object.kind {
                    HandleType::Process | HandleType::StartPermit => {
                        self.boot_lifecycle_current_revocation(draft.process, object)?
                    }
                    _ => objects.current_revocation(object)?,
                };
                view.capability
                    .grant
                    .permits(Rights::NONE, now, 0, revocation)
                    .map_err(map_grant_use_error)?;
                if object.kind == HandleType::StartPermit {
                    if coordinator.is_some()
                        || view.capability.is_coordinator_pinned()
                        || !matches!(
                            self.permits[object.slot as usize],
                            PermitSlot::Prepared {
                                generation,
                                boot_observation: BootPermitObservation::Reserved { owner },
                                coordinator: None,
                                ..
                            } if generation == object.generation && owner == draft.process
                        )
                    {
                        return Err(KernelStatus::OperationDenied);
                    }
                    published_permit_count += 1;
                }
                let grant = view.capability.grant;
                hasher.update(&(view.target_slot as u64).to_le_bytes());
                hasher.update(&view.target_generation.to_le_bytes());
                hasher.update(&object.slot.to_le_bytes());
                hasher.update(&(object.kind as u16).to_le_bytes());
                hasher.update(&object.generation.to_le_bytes());
                hasher.update(&grant.bounds.rights.bits().to_le_bytes());
                hasher.update(&grant.bounds.deadline.ticks.to_le_bytes());
                hasher.update(&grant.bounds.deadline.clock_epoch.to_le_bytes());
                hasher.update(&grant.bounds.operation_budget_ceiling.to_le_bytes());
                hasher.update(&[grant.bounds.delegation_depth]);
                hasher.update(&revocation.authority.to_le_bytes());
                hasher.update(&revocation.epoch.to_le_bytes());
                hasher.update(&[view.mode as u8]);
                Ok(())
            },
        )?;
        if staged_count != expected_staged {
            return Err(KernelStatus::StalePermit);
        }
        debug_assert_eq!(initial_object_count, staged_count);
        if self.start_commit_sequence == u64::MAX {
            return Err(KernelStatus::ResourceExhausted);
        }
        let (space_asid, space_root) = match self.address_spaces[space_slot] {
            AddressSpaceSlot::DraftBound { asid, root, .. } => (asid, root),
            _ => unreachable!("boot StartCommit preflight fixed DraftBound AddressSpace"),
        };
        let address_space_satp = vm::satp_encode(
            space_asid,
            self.vm.root_gpa(space_root).map_err(vm_status)? >> 12,
        );
        Ok(PreparedBootStartCommit {
            pending: PendingCommit {
                permit: draft.permit,
                permit_slot: draft.permit_slot,
                process_slot: draft.process_slot,
                process: draft.process,
                thread: draft.thread,
                issuer: PermitIssuer::BootServiceSet {
                    generation: draft.boot_generation,
                },
                launch: draft.launch,
                epoch: draft.lifecycle_epoch,
                authority: draft.authority,
                plan: thread_plan,
                address_space,
                context: image.context,
                abi_revision,
                staged_count,
                digest: InitialGrantDigest::from_bytes(*hasher.finalize().as_bytes()),
                entry_va: execution.entry_va,
                initial_sp: execution.initial_sp,
                tls_tp: execution.tls_tp,
                startup_data_va: execution.startup_data_va,
                startup_data_bytes: execution.startup_data_bytes,
                startup_abi_revision: execution.startup_abi_revision,
                address_space_satp,
            },
            coordinator,
            initial_handle_table: expected_initial_table,
            initial_objects,
            initial_object_count,
            published_permit_count,
        })
    }

    /// Rehydrate the short-lived lifecycle witness from the exact resident root identity already
    /// sealed in the BootGeneration ledger. The ledger plan is admission evidence, not launch
    /// authority: every field is rechecked against the current Process/Permit/AddressSpace slots
    /// before the ordinary boot preflight is allowed to inspect or publish the target table.
    pub(crate) fn preflight_boot_start_commit_from_ledger<O: ObjectAccess>(
        &mut self,
        root: BootRootStartPlan,
        coordinator: Option<ObjectRef>,
        objects: &O,
        now: Deadline,
    ) -> Result<PreparedBootStartCommit, KernelStatus> {
        let draft = self.boot_launch_draft_from_ledger(root)?;
        self.preflight_boot_start_commit(
            &draft,
            coordinator,
            root.initial_handle_table(),
            objects,
            now,
        )
    }

    /// [`Self::preflight_boot_start_commit`] 后的唯一不可失败提交。auxiliary closure
    /// 必须只消费同一 gate 内已准备好的 endpoint/machine/handoff/ledger plans；它在
    /// Process Live 与首 Thread Ready 之前运行，因此 scheduler 永远看不到只完成一半的
    /// BootServiceSet root。
    pub(crate) fn commit_boot_start_with(
        &mut self,
        plan: PreparedBootStartCommit,
        effects: BootStartPublicationEffects,
        commit_auxiliary: impl FnOnce(StartFact, &Self),
    ) -> StartFact {
        let PreparedBootStartCommit {
            pending,
            coordinator,
            initial_handle_table,
            initial_objects,
            initial_object_count,
            published_permit_count,
        } = plan;
        let PendingCommit {
            permit,
            permit_slot,
            process_slot,
            process,
            thread,
            issuer,
            launch,
            epoch,
            authority,
            plan: thread_plan,
            address_space,
            context,
            abi_revision,
            staged_count,
            digest,
            entry_va,
            initial_sp,
            tls_tp,
            startup_data_va,
            startup_data_bytes,
            startup_abi_revision,
            address_space_satp,
        } = pending;
        assert_eq!(
            self.publication.handles(process_slot).snapshot_id(),
            initial_handle_table
        );

        let mut child_permits = [None; HANDLES];
        let mut observed_initial_objects = 0usize;
        let child_permit_count =
            for_each_staged_grant(self.publication.handles(process_slot), permit, |view| {
                assert_eq!(
                    initial_objects[observed_initial_objects],
                    Some(view.capability.object),
                    "boot StartCommit must publish the preflighted object sequence"
                );
                observed_initial_objects += 1;
                if view.capability.object.kind == HandleType::StartPermit {
                    let index = child_permits
                        .iter()
                        .position(Option::is_none)
                        .expect("boot table capacity bounds staged StartPermits");
                    child_permits[index] = Some(view.capability.object);
                }
                Ok(())
            })
            .expect("boot StartCommit preflight fixed the exact staging operation");
        assert_eq!(observed_initial_objects, initial_object_count);
        let actual_child_permits = child_permits.iter().flatten().count();
        debug_assert!(child_permit_count >= actual_child_permits);
        assert_eq!(actual_child_permits, published_permit_count);
        for child in child_permits[..actual_child_permits]
            .iter()
            .flatten()
            .copied()
        {
            match &mut self.permits[child.slot as usize] {
                PermitSlot::Prepared {
                    generation,
                    boot_observation,
                    coordinator,
                    ..
                } if *generation == child.generation
                    && *boot_observation == BootPermitObservation::Reserved { owner: process }
                    && coordinator.is_none() =>
                {
                    *boot_observation = BootPermitObservation::Published { owner: process };
                    *coordinator = Some(process);
                }
                _ => unreachable!("PM StartCommit preflight fixed every child permit owner"),
            }
        }
        assert_eq!(
            pin_boot_staged_start_permits(self.publication.handles_mut(process_slot), permit),
            published_permit_count
        );
        let mut published = [RawHandle::INVALID; HANDLES];
        assert_eq!(
            publish_boot_initial_handles(
                self.publication.handles_mut(process_slot),
                permit,
                &mut published,
            ),
            staged_count
        );
        if let Some(owner) = coordinator {
            self.publication
                .handles_mut(owner.slot as usize)
                .commit_unpin_start_permit(permit);
        }

        self.start_commit_sequence += 1;
        let fact = StartFact {
            process,
            thread,
            launch,
            lifecycle_epoch: epoch,
            initial_grant_digest: digest,
            initial_layout_seal_digest: thread_plan.layout_seal_digest,
            address_space,
            issuer,
            context: BoundExecutionContext {
                subject: context.subject,
                workspace: context.workspace,
                package_instance: context.package_instance,
                process,
            },
            abi_revision,
            start_commit_sequence: self.start_commit_sequence,
        };

        let space_slot = address_space.slot as usize;
        match self.address_spaces[space_slot] {
            AddressSpaceSlot::DraftBound {
                generation,
                asid,
                root,
                layout,
                process: owner,
            } if owner == process => {
                self.address_spaces[space_slot] = AddressSpaceSlot::Live {
                    generation,
                    asid,
                    root,
                    layout,
                    process,
                };
            }
            _ => unreachable!("boot StartCommit preflight fixed DraftBound AddressSpace"),
        }
        self.permits[permit_slot] = PermitSlot::Consumed {
            generation: permit.generation,
            fact,
            authority,
        };
        self.release_staged_budget(authority, staged_count as u32);

        let thread_publication = InitialThreadPublication {
            process,
            thread,
            execution_class: thread_plan.execution_class,
            entry_va,
            initial_sp,
            tls_tp,
            startup_data_va,
            startup_data_bytes,
            startup_abi_revision,
        };
        let process_publication = ProcessPublication {
            fact,
            address_space_satp,
        };
        ProcessPublicationAccess::commit_process_live(self, process_publication);
        match &mut self.processes[process_slot] {
            ProcessSlot::Live {
                generation,
                ipc_reclaim_required,
                device_reclaim_required,
                ..
            } if *generation == process.generation => {
                *ipc_reclaim_required = effects.provides_ipc;
                *device_reclaim_required = effects.requires_device_reclaim;
            }
            _ => unreachable!("boot StartCommit just published the exact Process"),
        }
        // Auxiliary authorities observe a Process only after the internal lifecycle fact and all
        // D90 obligations are fixed, but still before production Process/Thread publication. A
        // boot Device may therefore clear recovery provenance only after reclaim is mandatory.
        commit_auxiliary(fact, self);
        self.publication.commit_process_live(process_publication);
        ProcessPublicationAccess::commit_thread_ready(self, thread_publication);
        self.publication.commit_thread_ready(thread_publication);
        fact
    }

    /// Prepare the terminal PM/root boot failure while its complete BootStaged table is still
    /// present. This duplicates no cleanup authority: the returned token is valid only if the
    /// outer composite subsequently consumes the separately prepared typed table-abort plan first.
    pub(crate) fn prepare_boot_start_failure(
        &mut self,
        draft: &BootRootLaunchDraft,
        coordinator: Option<ObjectRef>,
    ) -> Result<PreparedBootStartFailure, KernelStatus> {
        self.validate_boot_launch_draft(draft)?;
        let image = match self.processes[draft.process_slot] {
            ProcessSlot::Prepared {
                generation,
                lifecycle_epoch,
                image,
                permit: Some(permit),
            } if generation == draft.process.generation
                && lifecycle_epoch == draft.lifecycle_epoch
                && permit == draft.permit =>
            {
                image
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        let (bound_coordinator, boot_observation) = match self.permits[draft.permit_slot] {
            PermitSlot::Prepared {
                generation,
                process,
                lifecycle_epoch,
                authority,
                boot_observation,
                coordinator,
                ..
            } if generation == draft.permit.generation
                && process == draft.process
                && lifecycle_epoch == draft.lifecycle_epoch
                && authority == draft.authority =>
            {
                (coordinator, boot_observation)
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        match coordinator {
            None if bound_coordinator.is_none()
                && boot_observation == BootPermitObservation::Unissued => {}
            Some(owner)
                if bound_coordinator == Some(owner)
                    && boot_observation == BootPermitObservation::Published { owner } =>
            {
                let owner_slot = self.locate_process(owner)?;
                if !matches!(self.processes[owner_slot], ProcessSlot::Live { .. })
                    || self
                        .publication
                        .handles(owner_slot)
                        .preflight_pin_start_permit(draft.permit)
                        .is_err()
                    || !matches!(
                        self.publication
                            .handles(owner_slot)
                            .start_permit_is_coordinator_pinned(draft.permit),
                        Ok(true)
                    )
                {
                    return Err(KernelStatus::OperationDenied);
                }
            }
            _ => return Err(KernelStatus::OperationDenied),
        }
        let authority_slot = self.locate_launch_authority(draft.authority)?;
        let staged_count = match self.authorities[authority_slot] {
            LaunchAuthoritySlot::Occupied {
                generation,
                staged,
                scope,
                ..
            } if generation == draft.authority.generation && staged == scope.resource_budget => {
                staged as usize
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        preflight_abort_boot_initial_handles(
            self.publication.handles(draft.process_slot),
            draft.permit,
            staged_count,
        )?;
        Ok(PreparedBootStartFailure {
            abort: AbortPlan {
                process_slot: draft.process_slot,
                process: draft.process,
                process_generation: draft.process.generation,
                lifecycle_epoch: draft.lifecycle_epoch,
                permit: draft.permit,
                permit_slot: draft.permit_slot,
                launch: draft.launch,
                authority: draft.authority,
                image,
                // The typed BootStaged abort owns the real reference/budget cleanup. This token
                // only advances lifecycle state after that commit has made the table quiescent.
                staged_count: 0,
            },
            coordinator,
        })
    }

    pub(crate) fn prepare_boot_start_failure_from_ledger(
        &mut self,
        root: BootRootStartPlan,
        coordinator: Option<ObjectRef>,
    ) -> Result<PreparedBootStartFailure, KernelStatus> {
        let draft = self.boot_launch_draft_from_ledger(root)?;
        self.prepare_boot_start_failure(&draft, coordinator)
    }

    /// Rehydrate one ledger-listed unstarted root for PM-loss cleanup. An exact earlier
    /// StartFailed is accepted as already terminal; every other lifecycle mismatch fails before
    /// the batch mutates any sibling.
    pub(crate) fn prepare_boot_root_terminal_cleanup_from_ledger(
        &mut self,
        root: BootRootStartPlan,
        coordinator: ObjectRef,
    ) -> Result<PreparedBootRootTerminalCleanup, KernelStatus> {
        let permit_slot = self
            .locate_permit(root.permit())
            .map_err(map_permit_locate_error)?;
        match self.permits[permit_slot] {
            PermitSlot::Prepared { .. } => {
                let draft = self.boot_launch_draft_from_ledger(root)?;
                let table = self.prepare_boot_root_handle_abort(&draft)?;
                let failure = self.prepare_boot_start_failure(&draft, Some(coordinator))?;
                Ok(PreparedBootRootTerminalCleanup::Pending { table, failure })
            }
            PermitSlot::Aborted {
                generation,
                process,
                launch,
                authority,
            } if generation == root.permit().generation
                && process == root.process()
                && launch == root.launch_operation()
                && authority == root.launch_authority() =>
            {
                let termination = self.termination_fact(process)?;
                if termination.cause != TerminationCause::StartFailed
                    || termination.lifecycle_epoch != root.lifecycle_epoch()
                    || termination.address_space != Some(root.address_space())
                    || termination.context != Some(root.context())
                {
                    return Err(KernelStatus::StalePermit);
                }
                Ok(PreparedBootRootTerminalCleanup::AlreadyTerminal)
            }
            PermitSlot::Consumed { .. } => Err(KernelStatus::AlreadyCompleted),
            PermitSlot::Aborted { .. } => Err(KernelStatus::StalePermit),
            PermitSlot::BootReserved { .. } => Err(KernelStatus::OperationDenied),
            PermitSlot::Vacant { .. } | PermitSlot::Retired => Err(KernelStatus::StalePermit),
        }
    }

    /// Preflight the PM half of a generation-wide PM-loss transaction. `prepared_children`
    /// contains exactly the still-Prepared BootServiceSet permits whose target tables and
    /// producer sets were already preflighted by the outer boot composite. Terminal child
    /// observations may remain in the PM table, but no ordinary Prepared launch may be folded
    /// into this transaction.
    pub(crate) fn preflight_boot_pm_exit_with_waits<
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &self,
        root: BootRootStartPlan,
        prepared_children: &[Option<ObjectRef>],
        exit: ExitOperationId,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
        waits: &WaitCore<WT, WS, WR>,
    ) -> Result<PreparedBootPmExit, KernelStatus> {
        if cause == TerminationCause::StartFailed {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let start = self.boot_root_live_start_from_ledger(root)?;
        if self
            .preflight_declare_exit_transition(root.process(), exit, cause)?
            .is_some()
        {
            return Err(KernelStatus::AlreadyCompleted);
        }

        for (index, permit) in prepared_children.iter().enumerate() {
            let Some(permit) = permit else { continue };
            if permit.kind != HandleType::StartPermit
                || permit.generation == 0
                || prepared_children[..index].contains(&Some(*permit))
            {
                return Err(KernelStatus::StalePermit);
            }
        }

        let pm_slot = self.locate_process(root.process())?;
        let source = self.publication.handles(pm_slot);
        let mut owned = [None; HANDLES];
        let owned_count = source.snapshot_owned_start_permits(&mut owned)?;
        source.preflight_unpublished_staging_covered_by(&owned[..owned_count])?;
        let mut observed_prepared = [None; HANDLES];
        let mut observed_count = 0usize;
        for permit in owned[..owned_count].iter().flatten().copied() {
            let permit_slot = self
                .locate_permit(permit)
                .map_err(map_permit_locate_error)?;
            match self.permits[permit_slot] {
                PermitSlot::Prepared {
                    issuer: PermitIssuer::BootServiceSet { generation },
                    coordinator: Some(owner),
                    boot_observation: BootPermitObservation::Published { owner: published },
                    ..
                } if generation == root.generation()
                    && owner == root.process()
                    && published == root.process()
                    && prepared_children.contains(&Some(permit))
                    && source.start_permit_is_coordinator_pinned(permit)? =>
                {
                    observed_prepared[observed_count] = Some(permit);
                    observed_count += 1;
                }
                PermitSlot::Prepared {
                    issuer: PermitIssuer::BootServiceSet { .. },
                    ..
                } => return Err(KernelStatus::StalePermit),
                PermitSlot::Prepared { .. } | PermitSlot::BootReserved { .. } => {
                    return Err(KernelStatus::OperationDenied)
                }
                PermitSlot::Consumed { .. } | PermitSlot::Aborted { .. } => {}
                PermitSlot::Vacant { .. } | PermitSlot::Retired => {
                    return Err(KernelStatus::StalePermit)
                }
            }
        }
        if prepared_children
            .iter()
            .flatten()
            .any(|permit| !observed_prepared[..observed_count].contains(&Some(*permit)))
        {
            return Err(KernelStatus::StalePermit);
        }
        self.preflight_freeze_waiters(root.process(), waits)?;
        Ok(PreparedBootPmExit {
            root,
            start,
            exit,
            cause,
            actor,
            status,
        })
    }

    /// Infallible PM D90 half after the outer composite has committed every child cleanup. The
    /// PM table may retain movable terminal observations for later D90 attachment reclamation,
    /// but no Prepared permit or unpublished transfer may remain.
    pub(crate) fn commit_boot_pm_exit_with_waits<
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &mut self,
        plan: PreparedBootPmExit,
        waits: &mut WaitCore<WT, WS, WR>,
    ) -> TerminationFact {
        assert_eq!(
            self.boot_root_live_start_from_ledger(plan.root),
            Ok(plan.start)
        );
        let pm_slot = plan.root.process().slot as usize;
        let mut owned = [None; HANDLES];
        let owned_count = self
            .publication
            .handles(pm_slot)
            .snapshot_owned_start_permits(&mut owned)
            .expect("PM-loss preflight fixed the exact PM permit closure");
        for permit in owned[..owned_count].iter().flatten().copied() {
            let slot = permit.slot as usize;
            assert!(matches!(
                self.permits[slot],
                PermitSlot::Consumed { .. } | PermitSlot::Aborted { .. }
            ));
        }
        assert!(self
            .publication
            .handles(pm_slot)
            .preflight_unpublished_staging_covered_by(&owned[..owned_count])
            .is_ok());
        self.commit_freeze_waiters(plan.root.process(), waits);
        self.declare_exit_core(
            plan.root.process(),
            plan.exit,
            plan.cause,
            plan.actor,
            plan.status,
        )
        .expect("PM-loss preflight and child cleanup fixed the exact D90 transition")
    }

    /// Preflight a non-PM BootRoot D90 selected by the resident generation ledger. The lifecycle
    /// authority proves the same consumed start identity, captures any ordinary child-launch
    /// closure and validates every WaitCore binding before the outer composite mutates either
    /// lifecycle or ledger state.
    pub(crate) fn preflight_boot_root_exit_with_waits<
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &self,
        root: BootRootStartPlan,
        exit: ExitOperationId,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
        waits: &WaitCore<WT, WS, WR>,
    ) -> Result<PreparedBootRootExit<HANDLES>, KernelStatus> {
        if cause == TerminationCause::StartFailed {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let start = self.boot_root_live_start_from_ledger(root)?;
        if self
            .preflight_declare_exit_transition(root.process(), exit, cause)?
            .is_some()
        {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let (abort_plans, abort_count) =
            self.preflight_coordinator_abort_closure(root.process())?;
        self.preflight_freeze_waiters(root.process(), waits)?;
        Ok(PreparedBootRootExit {
            root,
            start,
            abort_plans,
            abort_count,
            exit,
            cause,
            actor,
            status,
        })
    }

    /// Infallible half of [`Self::preflight_boot_root_exit_with_waits`]. Resource-object releases
    /// are limited to the already-preflighted ordinary child-launch closure; the exiting root's
    /// live attachments remain in its D90 snapshot for typed reclaim receipts.
    pub(crate) fn commit_boot_root_exit_with_waits<
        O: ObjectAccess,
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &mut self,
        plan: PreparedBootRootExit<HANDLES>,
        objects: &mut O,
        waits: &mut WaitCore<WT, WS, WR>,
    ) -> TerminationFact {
        assert_eq!(
            self.boot_root_live_start_from_ledger(plan.root),
            Ok(plan.start)
        );
        self.commit_coordinator_abort_closure(
            plan.root.process(),
            &plan.abort_plans,
            plan.abort_count,
            objects,
        );
        self.commit_freeze_waiters(plan.root.process(), waits);
        self.declare_exit_core(
            plan.root.process(),
            plan.exit,
            plan.cause,
            plan.actor,
            plan.status,
        )
        .expect("boot-root exit preflight fixed the exact D90 transition")
    }

    fn boot_root_live_start_from_ledger(
        &self,
        root: BootRootStartPlan,
    ) -> Result<StartFact, KernelStatus> {
        let process_slot = self.locate_process(root.process())?;
        let fact = match self.processes[process_slot] {
            ProcessSlot::Live {
                generation, fact, ..
            } if generation == root.process().generation => fact,
            _ => return Err(KernelStatus::StalePermit),
        };
        if fact.process != root.process()
            || fact.thread != root.thread()
            || fact.launch != root.launch_operation()
            || fact.lifecycle_epoch != root.lifecycle_epoch()
            || fact.initial_layout_seal_digest != root.initial_layout_seal_digest()
            || fact.address_space != root.address_space()
            || fact.issuer
                != (PermitIssuer::BootServiceSet {
                    generation: root.generation(),
                })
            || fact.context != root.context()
            || fact.context.subject
                != (ExecutionSubject::BootRoot {
                    generation: root.generation(),
                    role: root.role(),
                })
            || fact.abi_revision != KERNEL_ABI_REVISION
            || fact.start_commit_sequence == 0
        {
            return Err(KernelStatus::StalePermit);
        }
        let permit_slot = self
            .locate_permit(root.permit())
            .map_err(map_permit_locate_error)?;
        if !matches!(
            self.permits[permit_slot],
            PermitSlot::Consumed {
                generation,
                fact: found,
                authority,
            } if generation == root.permit().generation
                && found == fact
                && authority == root.launch_authority()
        ) {
            return Err(KernelStatus::StalePermit);
        }
        let authority_slot = self.locate_launch_authority(root.launch_authority())?;
        if !matches!(
            self.authorities[authority_slot],
            LaunchAuthoritySlot::Occupied {
                generation,
                scope: LaunchAuthorityScope {
                    issuer: IssuerClass::BootServiceSet,
                    subject: ExecutionSubject::BootRoot {
                        generation: boot,
                        role,
                    },
                    ..
                },
                ..
            } if generation == root.launch_authority().generation
                && boot == root.generation()
                && role == root.role()
        ) {
            return Err(KernelStatus::StalePermit);
        }
        Ok(fact)
    }

    /// [`Self::prepare_boot_start_failure`] after the typed table-abort commit. No fallible D90
    /// operation remains: the never-started Thread has no WaitCore binding or IPC/device state.
    pub(crate) fn commit_boot_start_failure(
        &mut self,
        plan: PreparedBootStartFailure,
        status: u64,
    ) -> TerminationFact {
        assert!(
            self.publication
                .handles(plan.abort.process_slot)
                .is_quiescent(),
            "boot StartFailed requires the exact table-abort commit first"
        );
        assert!(matches!(
            self.authorities[plan.abort.authority.slot as usize],
            LaunchAuthoritySlot::Occupied { staged: 0, .. }
        ));
        if let Some(owner) = plan.coordinator {
            self.publication
                .handles_mut(owner.slot as usize)
                .commit_unpin_start_permit(plan.abort.permit);
        }
        let process = plan.abort.process;
        let exit = ExitOperationId::new(plan.abort.lifecycle_epoch.raw())
            .expect("kernel-minted lifecycle epoch is non-zero");
        self.commit_prepared_abort_state(plan.abort);
        self.declare_exit_core(
            process,
            exit,
            TerminationCause::StartFailed,
            TerminationActor::Kernel,
            status,
        )
        .expect("boot StartFailed preflight fixed a quiescent never-started Process")
    }

    /// StartCommit（wire §4.3）：a6=0 且无 inline word/attachment；Commit 不
    /// 分配容量、不调用 provider、不访问用户内存。全部重查
    /// StartCommit 的 fallible preflight（wire §4.3 第 1-3 步的重查面）。
    ///
    /// 所有可失败步骤在任何 mutation 前完成：permit/process 定位、authority/
    /// revocation/deadline/ABI/class 重查、AddressSpace seal/mapping/pager
    /// generation 与布局五查、host + production 的 reservation preflight、
    /// 全部 staged grant 重查、InitialGrantDigest 计算、提交序列号溢出检查。
    /// 定位有效 permit 后任何失效都是 terminal abort（Prepared -> StartFailed、
    /// permit -> Aborted、staging 回滚、reservation 释放），不返回 Prepared
    /// 让调用者重试。Consumed/Live permit 返回 `AlreadyCommitted` 幂等 plan。
    pub(crate) fn start_commit_preflight<O: ObjectAccess, const SOURCE: usize>(
        &mut self,
        source: &mut HandleTable<SOURCE>,
        permit: ObjectRef,
        objects: &mut O,
        now: Deadline,
    ) -> Result<CommitPlan, KernelStatus> {
        let permit_slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        // 最终 authority 入口自身验证 exact local observation，不依赖
        // trap wrapper 已做过一次 raw-handle resolve 的假设。
        source
            .preflight_pin_start_permit(permit)
            .map_err(|_| KernelStatus::OperationDenied)?;
        let (
            issuer,
            launch,
            process,
            epoch,
            authority,
            authority_generation,
            revocation_epoch,
            coordinator,
            plan,
            address_space,
            abi_revision,
        ) = match self.permits[permit_slot] {
            PermitSlot::Consumed { fact, .. } => {
                return Ok(CommitPlan {
                    inner: CommitPlanInner::AlreadyCommitted(fact),
                })
            }
            PermitSlot::Aborted { .. } => return Err(KernelStatus::StalePermit),
            PermitSlot::BootReserved { .. } => return Err(KernelStatus::OperationDenied),
            PermitSlot::Prepared {
                issuer,
                launch,
                process,
                lifecycle_epoch,
                authority,
                authority_generation,
                revocation_epoch,
                coordinator,
                plan,
                address_space,
                abi_revision,
                ..
            } => (
                issuer,
                launch,
                process,
                lifecycle_epoch,
                authority,
                authority_generation,
                revocation_epoch,
                coordinator,
                plan,
                address_space,
                abi_revision,
            ),
            PermitSlot::Vacant { .. } | PermitSlot::Retired => unreachable!(),
        };
        // A BootServiceSet StartCommit must atomically publish lifecycle, boot ledger/readiness
        // and producer-specific auxiliary facts through `preflight_boot_start_commit` plus the
        // generation composite. The ordinary authority path is deliberately closed even though
        // the external operation number is shared.
        if matches!(issuer, PermitIssuer::BootServiceSet { .. }) {
            return Err(KernelStatus::OperationDenied);
        }
        if coordinator.is_some()
            && !matches!(source.start_permit_is_coordinator_pinned(permit), Ok(true))
        {
            // 不是 exact coordinator table 的调用不能触发目标 launch 的 terminal
            // abort；这属于无权调用，而不是目标事务自身失效。
            return Err(KernelStatus::OperationDenied);
        }
        let process_slot = self.locate_process(process)?;
        let image = match self.processes[process_slot] {
            ProcessSlot::Prepared {
                lifecycle_epoch,
                image,
                permit: Some(found),
                ..
            } if lifecycle_epoch.0 == epoch.0 && found == permit => image,
            ProcessSlot::Prepared { .. } => return Err(KernelStatus::StalePermit),
            ProcessSlot::Live { fact, .. } => {
                return Ok(CommitPlan {
                    inner: CommitPlanInner::AlreadyCommitted(fact),
                })
            }
            ProcessSlot::Draft { .. } => return Err(KernelStatus::InvalidDescriptor),
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                return Err(KernelStatus::ProcessExiting)
            }
            ProcessSlot::StartFailed { .. } => return Err(KernelStatus::StalePermit),
            ProcessSlot::BootReserved { .. } => return Err(KernelStatus::OperationDenied),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        };

        // 重查 authority/revocation/deadline/ABI/class：定位有效 permit 后失效
        // = terminal abort，不能返回 Prepared 让调用者重试。
        if let Err(status) = self.recheck_authority_scope(
            authority,
            authority_generation,
            revocation_epoch,
            now,
            abi_revision,
            plan.execution_class,
        ) {
            return Err(self.terminal_abort(source, process_slot, permit_slot, objects, status));
        }
        // 重查 AddressSpace seal/mapping/pager generation + 布局五查。
        let space_slot = match self.locate_address_space(address_space) {
            Ok(slot) => slot,
            Err(_) => {
                return Err(self.terminal_abort(
                    source,
                    process_slot,
                    permit_slot,
                    objects,
                    KernelStatus::StalePermit,
                ))
            }
        };
        let owned = matches!(
            &self.address_spaces[space_slot],
            AddressSpaceSlot::DraftBound { process: owner, .. } if *owner == process
        );
        if !owned {
            return Err(self.terminal_abort(
                source,
                process_slot,
                permit_slot,
                objects,
                KernelStatus::StalePermit,
            ));
        }
        // 布局机械核对通过后返回初始执行状态（entry/SP/TLS TP）。
        let execution = match self.validate_layout_for_commit(space_slot, &plan, launch) {
            Ok(exec) => exec,
            Err(status) => {
                return Err(self.terminal_abort(source, process_slot, permit_slot, objects, status))
            }
        };
        // 发布真值的最后可失败校验（host 槽状态 + production reservation
        // exact generation）——失效 = terminal abort。
        if let Err(status) = ProcessPublicationAccess::preflight_commit(self, process, image.thread)
        {
            return Err(self.terminal_abort(source, process_slot, permit_slot, objects, status));
        }
        if let Err(status) = self.publication.preflight_commit(process, image.thread) {
            return Err(self.terminal_abort(source, process_slot, permit_slot, objects, status));
        }

        // 审计 digest（只进 StartFact）与 staging 全量重查。空 InitialHandleTable
        // 是合法 StartCommit；重查失败 = terminal abort（无任何发布 mutation）。
        let staged_count = self.publication.handles(process_slot).pending();
        if staged_count != 0 {
            if let Err(status) = preflight_initial_handles(
                &*source,
                self.publication.handles(process_slot),
                permit,
                &*objects,
                now,
            ) {
                return Err(self.terminal_abort(
                    source,
                    process_slot,
                    permit_slot,
                    objects,
                    status,
                ));
            }
        }
        let digest = match self.compute_initial_grant_digest(process_slot, permit, objects) {
            Ok(digest) => digest,
            Err(status) => {
                return Err(self.terminal_abort(source, process_slot, permit_slot, objects, status))
            }
        };
        // 提交序列号溢出必须在 mutation 前暴露；溢出后该 authority 无法再
        // 提交，terminal abort（进程不可能启动，重试无意义）。
        if self.start_commit_sequence == u64::MAX {
            return Err(self.terminal_abort(
                source,
                process_slot,
                permit_slot,
                objects,
                KernelStatus::ResourceExhausted,
            ));
        }
        // C2-B：satp 编码必须在 preflight 捕获（commit_start 不可失败）。
        // root_gpa 失败 = 页池与绑定记录不一致（Corrupt），terminal abort。
        let (space_asid, space_root) = match self.address_spaces[space_slot] {
            AddressSpaceSlot::DraftBound { asid, root, .. } => (asid, root),
            _ => unreachable!("preflight must validate DraftBound address space"),
        };
        let address_space_satp = match self.vm.root_gpa(space_root) {
            Ok(gpa) => vm::satp_encode(space_asid, gpa >> 12),
            Err(error) => {
                return Err(self.terminal_abort(
                    source,
                    process_slot,
                    permit_slot,
                    objects,
                    vm_status(error),
                ))
            }
        };

        Ok(CommitPlan {
            inner: CommitPlanInner::Pending(PendingCommit {
                permit,
                permit_slot,
                process_slot,
                process,
                thread: image.thread,
                issuer,
                launch,
                epoch,
                authority,
                plan: image.plan,
                address_space: image.address_space,
                context: image.context,
                abi_revision: image.abi_revision,
                staged_count,
                digest,
                entry_va: execution.entry_va,
                initial_sp: execution.initial_sp,
                tls_tp: execution.tls_tp,
                startup_data_va: execution.startup_data_va,
                startup_data_bytes: execution.startup_data_bytes,
                startup_abi_revision: execution.startup_abi_revision,
                address_space_satp,
            }),
        })
    }

    /// StartCommit 的 infallible 提交（wire §4.3 第 4-5 步）。
    ///
    /// 不返回 `Result`、函数体内没有 `?` 或可失败分支：全部可失败校验由
    /// [`Self::start_commit_preflight`] 完成（panic 不可达）。HandleTable
    /// 发布、Process `Prepared -> Live`、Thread `Created -> Ready`（host 与
    /// production 真值经 [`ProcessPublicationAccess`] 同一接口提交）、permit
    /// `Prepared -> Consumed`、StartFact 写入与序列号递增在同一 gate 内一次
    /// 完成，无中间可观察态。`AlreadyCommitted` plan 原样返回缓存 fact。
    pub(crate) fn commit_start<const SOURCE: usize>(
        &mut self,
        source: &mut HandleTable<SOURCE>,
        plan: CommitPlan,
    ) -> StartFact {
        let PendingCommit {
            permit,
            permit_slot,
            process_slot,
            process,
            thread,
            issuer,
            launch,
            epoch,
            authority,
            plan: thread_plan,
            address_space,
            context,
            abi_revision,
            staged_count,
            digest,
            entry_va,
            initial_sp,
            tls_tp,
            startup_data_va,
            startup_data_bytes,
            startup_abi_revision,
            address_space_satp,
        } = match plan.inner {
            CommitPlanInner::AlreadyCommitted(fact) => return fact,
            CommitPlanInner::Pending(pending) => pending,
        };

        // 1. HandleTable 发布（preflight 已重查全部 staged grants）。
        if staged_count != 0 {
            let mut published = [RawHandle::INVALID; HANDLES];
            publish_initial_handles(
                source,
                self.publication.handles_mut(process_slot),
                permit,
                &mut published,
            );
        }
        // InitialHandle staging 已全部发布，coordinator 绑定在同一线性化点解除；
        // permit 随后变为 Consumed，Move observation 不会复活启动权。
        source.commit_unpin_start_permit(permit);

        // 2. 单调提交序号（preflight 已检查未溢出）。
        self.start_commit_sequence += 1;
        let fact = StartFact {
            process,
            thread,
            launch,
            lifecycle_epoch: epoch,
            initial_grant_digest: digest,
            // InitialLayoutSeal digest 在 StartPrepare 时从 AS seal 记录取得
            // （plan 快照）；AddressSpace 回收复用后审计仍可恢复 exact seal。
            initial_layout_seal_digest: thread_plan.layout_seal_digest,
            address_space,
            issuer,
            context: BoundExecutionContext {
                subject: context.subject,
                workspace: context.workspace,
                package_instance: context.package_instance,
                process,
            },
            abi_revision,
            start_commit_sequence: self.start_commit_sequence,
        };
        // 3. AddressSpace 与 permit 的内部事实先闭合；此时 Process/Thread production
        //    slots 仍未发布，scheduler 无法观察中间态。
        let space_slot = address_space.slot as usize;
        debug_assert!(space_slot < ADDRESS_SPACES, "preflight must bound AS slot");
        match self.address_spaces[space_slot] {
            AddressSpaceSlot::DraftBound {
                generation,
                asid,
                root,
                layout,
                process: owner,
            } if owner == process => {
                self.address_spaces[space_slot] = AddressSpaceSlot::Live {
                    generation,
                    asid,
                    root,
                    layout,
                    process,
                };
            }
            _ => unreachable!("preflight must validate DraftBound address space"),
        }
        self.permits[permit_slot] = PermitSlot::Consumed {
            generation: permit.generation,
            fact,
            authority,
        };
        self.release_staged_budget(authority, staged_count as u32);

        // 4. 唯一真值发布：Process Live/satp 先完成，Thread Ready/ready-queue enqueue
        //    是最后一个外部可调度 mutation。
        let thread_publication = InitialThreadPublication {
            process,
            thread,
            execution_class: thread_plan.execution_class,
            entry_va,
            initial_sp,
            tls_tp,
            startup_data_va,
            startup_data_bytes,
            startup_abi_revision,
        };
        let process_publication = ProcessPublication {
            fact,
            address_space_satp,
        };
        ProcessPublicationAccess::commit_process_live(self, process_publication);
        self.publication.commit_process_live(process_publication);
        ProcessPublicationAccess::commit_thread_ready(self, thread_publication);
        self.publication.commit_thread_ready(thread_publication);
        fact
    }

    fn abort<O: ObjectAccess, const SOURCE: usize>(
        &mut self,
        source: &mut HandleTable<SOURCE>,
        process: ObjectRef,
        objects: &mut O,
    ) -> Result<usize, KernelStatus> {
        let slot = self.locate_process(process)?;
        match self.processes[slot] {
            ProcessSlot::Live { .. } => return Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::StartFailed { .. } => return Ok(0),
            ProcessSlot::BootReserved { .. } => return Err(KernelStatus::OperationDenied),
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
                    address_space: None,
                    context: None,
                    thread: None,
                };
                return Ok(0);
            }
            ProcessSlot::Prepared { .. } => {}
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
        let plan = self.preflight_prepared_abort(source, process)?;
        Ok(self.commit_prepared_abort(source, plan, objects))
    }

    /// Prepared launch abort 的只读半段。coordinator-pinned permit 必须仍在
    /// exact source table，且全部 InitialHandle staging 可完整回滚。
    fn preflight_prepared_abort<const SOURCE: usize>(
        &self,
        source: &HandleTable<SOURCE>,
        process: ObjectRef,
    ) -> Result<AbortPlan, KernelStatus> {
        let process_slot = self.locate_process(process)?;
        let (process_generation, lifecycle_epoch, image, permit) = match self.processes
            [process_slot]
        {
            ProcessSlot::Prepared {
                generation,
                lifecycle_epoch,
                image,
                permit: Some(permit),
            } => (generation, lifecycle_epoch, image, permit),
            ProcessSlot::Prepared { permit: None, .. } => return Err(KernelStatus::StalePermit),
            ProcessSlot::Live { .. } => return Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::StartFailed { .. } => return Err(KernelStatus::StalePermit),
            ProcessSlot::BootReserved { .. } => return Err(KernelStatus::OperationDenied),
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                return Err(KernelStatus::ProcessExiting)
            }
            ProcessSlot::Draft { .. } => return Err(KernelStatus::InvalidDescriptor),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        };
        let permit_slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        let (launch, authority, coordinator) = match self.permits[permit_slot] {
            PermitSlot::Prepared {
                process: owner,
                launch,
                authority,
                coordinator,
                ..
            } if owner == process => (launch, authority, coordinator),
            PermitSlot::Prepared { .. } => return Err(KernelStatus::StalePermit),
            PermitSlot::Consumed { .. } => return Err(KernelStatus::AlreadyCompleted),
            PermitSlot::Aborted { .. } => return Err(KernelStatus::StalePermit),
            PermitSlot::BootReserved { .. } => return Err(KernelStatus::OperationDenied),
            PermitSlot::Vacant { .. } | PermitSlot::Retired => unreachable!(),
        };
        let staged_count = self.publication.handles(process_slot).pending();
        match coordinator {
            Some(_) => {
                if !source.start_permit_is_coordinator_pinned(permit)? || staged_count == 0 {
                    return Err(KernelStatus::StalePermit);
                }
            }
            None if staged_count != 0 => return Err(KernelStatus::StalePermit),
            None => {}
        }
        if staged_count != 0 {
            let found = preflight_abort_initial_handles(
                source,
                self.publication.handles(process_slot),
                permit,
            )?;
            if found != staged_count {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(AbortPlan {
            process_slot,
            process,
            process_generation,
            lifecycle_epoch,
            permit,
            permit_slot,
            launch,
            authority,
            image,
            staged_count,
        })
    }

    /// [`Self::preflight_prepared_abort`] 后的不可失败提交（external/source
    /// table 版本，用于 Close、commit terminal failure 与显式 cancel）。
    fn commit_prepared_abort<O: ObjectAccess, const SOURCE: usize>(
        &mut self,
        source: &mut HandleTable<SOURCE>,
        plan: AbortPlan,
        objects: &mut O,
    ) -> usize {
        let restored = if plan.staged_count == 0 {
            0
        } else {
            commit_abort_initial_handles(
                source,
                self.publication.handles_mut(plan.process_slot),
                plan.permit,
                plan.staged_count,
                objects,
            )
        };
        source.commit_unpin_start_permit(plan.permit);
        self.commit_prepared_abort_state(plan);
        restored
    }

    /// table mutation 以后只推进 lifecycle/publication 事实，不再返回普通错误。
    fn commit_prepared_abort_state(&mut self, plan: AbortPlan) {
        ProcessPublicationAccess::release_launch_slots(self, plan.process, plan.image.thread);
        self.publication
            .release_launch_slots(plan.process, plan.image.thread);
        self.processes[plan.process_slot] = ProcessSlot::StartFailed {
            generation: plan.process_generation,
            lifecycle_epoch: plan.lifecycle_epoch,
            launch: Some(plan.launch),
            address_space: Some(plan.image.address_space),
            context: Some(plan.image.context),
            thread: Some(plan.image.thread),
        };
        self.release_staged_budget(plan.authority, plan.staged_count as u32);
        self.permits[plan.permit_slot] = PermitSlot::Aborted {
            generation: plan.permit.generation,
            process: plan.process,
            launch: plan.launch,
            authority: plan.authority,
        };
    }

    pub fn process_lifecycle(&self, process: ObjectRef) -> Result<ProcessLifecycle, KernelStatus> {
        if self.completion_of(process).is_some() {
            return Ok(ProcessLifecycle::Completed);
        }
        match self.processes[self.locate_process(process)?] {
            ProcessSlot::BootReserved { .. } => Err(KernelStatus::OperationDenied),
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
            ThreadSlot::BootReserved { .. } => Err(KernelStatus::OperationDenied),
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

    /// 为当前 Running Thread 的 bounded local range 取得一次性 uaccess 证明。
    ///
    /// identity 不作为参数传入：唯一来源是 production publication 的 current
    /// projection。方法只读借用整个 lifecycle authority，返回值的 lifetime
    /// 因而阻止安全代码在 copy 完成前执行任何 AddressSpace/lifecycle mutation。
    pub fn prepare_current_user_range(
        &self,
        local_va: u64,
        bytes: usize,
        access: CurrentUserAccess,
    ) -> Result<CurrentUserRangePermit<'_>, KernelStatus> {
        if local_va == 0 || bytes == 0 || bytes > PROCESS_CONTROL_BUFFER_MAX_BYTES as usize {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let bytes_u64 = u64::try_from(bytes).map_err(|_| KernelStatus::InvalidDescriptor)?;
        let end = local_va
            .checked_add(bytes_u64)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let last = end - 1;
        if !vm::is_canonical_va(local_va)
            || !vm::is_canonical_va(last)
            || !vm::same_canonical_half(local_va, last)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }

        let current = self
            .publication
            .current_execution()
            .ok_or(KernelStatus::OperationDenied)?;
        let process_slot = self
            .locate_process(current.process)
            .map_err(|_| KernelStatus::OperationDenied)?;
        let fact = match self.processes[process_slot] {
            ProcessSlot::Live { fact, .. } if fact.process == current.process => fact,
            _ => return Err(KernelStatus::OperationDenied),
        };
        let thread_slot = self
            .locate_thread(current.thread)
            .map_err(|_| KernelStatus::OperationDenied)?;
        if !matches!(
            self.threads[thread_slot],
            ThreadSlot::Ready {
                process: owner,
                ..
            } if owner == current.process
        ) {
            return Err(KernelStatus::OperationDenied);
        }

        let address_space_slot = self
            .locate_address_space(fact.address_space)
            .map_err(|_| KernelStatus::OperationDenied)?;
        let (asid, root, layout) = match self.address_spaces[address_space_slot] {
            AddressSpaceSlot::Live {
                generation,
                asid,
                root,
                layout,
                process,
            } if generation == fact.address_space.generation && process == current.process => {
                (asid, root, layout)
            }
            _ => return Err(KernelStatus::OperationDenied),
        };
        let root_gpa = self
            .vm
            .root_gpa(root)
            .map_err(|_| KernelStatus::OperationDenied)?;
        let expected_satp = vm::satp_encode(asid, root_gpa >> 12);
        if current.address_space_satp != expected_satp {
            return Err(KernelStatus::OperationDenied);
        }

        let first_page = local_va & !(vm::PAGE_SIZE - 1);
        let last_page = last & !(vm::PAGE_SIZE - 1);
        let page_count = ((last_page - first_page) / vm::PAGE_SIZE + 1) as usize;
        if page_count > 2 {
            // 480-byte ABI ceiling guarantees at most two pages; reaching this branch means
            // the size/range contract and mechanism have drifted apart.
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut pages = [None; 2];
        for (index, page_va) in (first_page..=last_page)
            .step_by(vm::PAGE_SIZE as usize)
            .enumerate()
        {
            let mut matching = layout.mappings.iter().flatten().filter(|record| {
                record
                    .base
                    .checked_add(record.size)
                    .is_some_and(|record_end| record.base <= page_va && page_va < record_end)
            });
            let record = matching.next().ok_or(KernelStatus::InvalidUserBuffer)?;
            if matching.next().is_some() || record.generation != layout.seal.layout_generation {
                return Err(KernelStatus::InvalidUserBuffer);
            }
            let expected_permissions = vm::PagePerms {
                read: record.read,
                write: record.write,
                execute: record.execute,
            };
            let (permissions, resident) = self
                .vm
                .query_user_resident(root, page_va)
                .map_err(|_| KernelStatus::InvalidUserBuffer)?
                .ok_or(KernelStatus::InvalidUserBuffer)?;
            if permissions != expected_permissions
                || match access {
                    CurrentUserAccess::Read => !permissions.read,
                    CurrentUserAccess::Write => !permissions.write,
                }
            {
                return Err(KernelStatus::InvalidUserBuffer);
            }
            pages[index] = Some(CurrentUserPageFact {
                mapping: record.id,
                mapping_generation: record.generation,
                resident,
                permissions,
            });
        }

        Ok(CurrentUserRangePermit {
            process: current.process,
            thread: current.thread,
            lifecycle_epoch: fact.lifecycle_epoch,
            address_space: fact.address_space,
            address_space_satp: expected_satp,
            local_va,
            bytes,
            access,
            pages,
            page_count,
            _authority: PhantomData,
        })
    }

    /// Current revocation fact for the exact Live ProcessSelf observation. Dynamic kernel-local
    /// Process operations use this instead of asking an unrelated external-object router to
    /// impersonate lifecycle authority.
    pub(crate) fn live_process_revocation(
        &self,
        process: ObjectRef,
    ) -> Result<RevocationStamp, KernelStatus> {
        let fact = self.start_fact(process)?;
        self.boot_process_revocation(process, fact.lifecycle_epoch)
    }

    /// Mechanism half of `ProcessSelf::DescribeBootContext`.
    ///
    /// Production must first prove the same `StartFact` belongs to the Active BootGeneration. This
    /// helper then binds the request to the caller's exact ProcessSelf grant and returns only the
    /// sealed BootRoot generation/role/workspace tuple. User subjects and foreign Process handles
    /// cannot obtain a boot-shaped observation.
    #[doc(hidden)]
    pub fn describe_boot_process_context<const TABLE_HANDLES: usize>(
        &self,
        caller: ObjectRef,
        table: &HandleTable<TABLE_HANDLES>,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> Result<ProcessBootContextObservation, KernelStatus> {
        if request.control.operation() != PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT
            || request.control.mode() != InvokeMode::Blocking
            || request.control.inline_count() != 0
            || request.control.attachment_count() != 0
            || request.deadline.clock_epoch == 0
            || !request.deadline.is_well_formed()
            || request.inline_words != [0, 0]
            || request.descriptor != RawHandle::INVALID
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let requested_deadline =
            Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
        if requested_deadline.clock_epoch != now.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if requested_deadline.ticks < now.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }

        let required = Rights::from_bits(PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT);
        let target = *table.resolve(request.target, HandleType::Process, required)?;
        if target.object != caller {
            return Err(KernelStatus::OperationDenied);
        }
        let fact = self.start_fact(caller)?;
        if fact.process != caller || fact.context.process != caller {
            return Err(KernelStatus::StalePermit);
        }
        target
            .grant
            .permits(
                required,
                requested_deadline,
                1,
                self.live_process_revocation(caller)?,
            )
            .map_err(map_grant_use_error)?;
        let (
            ExecutionSubject::BootRoot { generation, role },
            PermitIssuer::BootServiceSet {
                generation: issuer_generation,
            },
        ) = (fact.context.subject, fact.issuer)
        else {
            return Err(KernelStatus::OperationDenied);
        };
        if generation != issuer_generation {
            return Err(KernelStatus::StalePermit);
        }
        ProcessBootContextObservation::new(
            generation.raw(),
            role.raw(),
            fact.context.workspace.workspace.raw(),
        )
        .ok_or(KernelStatus::StalePermit)
    }

    /// ProcessHandle 的状态查询（wire：Live 前只允许状态查询/取消）：返回该
    /// 进程的首 Thread。
    pub fn initial_thread(&self, process: ObjectRef) -> Result<ObjectRef, KernelStatus> {
        match self.processes[self.locate_process(process)?] {
            ProcessSlot::BootReserved { .. } => Err(KernelStatus::OperationDenied),
            ProcessSlot::Prepared { image, .. } => Ok(image.thread),
            ProcessSlot::Live { fact, .. } => Ok(fact.thread),
            ProcessSlot::StartFailed { thread, .. } => thread.ok_or(KernelStatus::InvalidHandle),
            ProcessSlot::Draft { .. } => Err(KernelStatus::InvalidDescriptor),
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                Err(KernelStatus::ProcessExiting)
            }
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
    }

    pub fn sealed_caller(&self, process: ObjectRef) -> Result<SealedCaller, KernelStatus> {
        match self.process_lifecycle(process)? {
            ProcessLifecycle::Live => {
                let fact = self.start_fact(process)?;
                Ok(SealedCaller {
                    process,
                    subject: fact.context.subject,
                    workspace: fact.context.workspace,
                    package_instance: fact.context.package_instance,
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

    /// Prepare the only production identity input accepted by the ordinary BootRoot Ready gate.
    /// A historical StartFact or payload-reported root identity cannot construct this token.
    pub(crate) fn preflight_boot_root_ready(
        &self,
        process: ObjectRef,
    ) -> Result<PreparedBootRootReady, KernelStatus> {
        let fact = match self.processes[self.locate_process(process)?] {
            ProcessSlot::Live { fact, .. } => fact,
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                return Err(KernelStatus::ProcessExiting)
            }
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
            ProcessSlot::BootReserved { .. }
            | ProcessSlot::Draft { .. }
            | ProcessSlot::Prepared { .. }
            | ProcessSlot::StartFailed { .. } => return Err(KernelStatus::OperationDenied),
        };
        let ExecutionSubject::BootRoot { generation, .. } = fact.context.subject else {
            return Err(KernelStatus::OperationDenied);
        };
        if fact.process != process
            || fact.context.process != process
            || fact.issuer != (PermitIssuer::BootServiceSet { generation })
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedBootRootReady { fact })
    }

    /// DEV-1 activation 专用的 Live principal 投影。SealedCaller 不为其它 IPC
    /// 路径增加 lifecycle/AddressSpace 字段；设备事务在这里额外绑定 exact
    /// StartFact，防止 Process/AS 复用后重放旧 permit。
    pub(crate) fn device_activation_principal(
        &self,
        process: ObjectRef,
    ) -> Result<DeviceActivationPrincipal, KernelStatus> {
        let caller = self.sealed_caller(process)?;
        let fact = self.start_fact(process)?;
        Ok(DeviceActivationPrincipal {
            caller,
            lifecycle_epoch: fact.lifecycle_epoch,
            address_space: fact.address_space,
        })
    }

    /// Resolve one complete boot-wired ZeroedPrivate owner window into its exact live resident
    /// page identities. DMA and ordinary bulk profiles select only the canonical mapping index;
    /// every remaining fact is re-read from the Live Process/AddressSpace/VM owners in this gate.
    pub(crate) fn resolve_boot_owned_window(
        &self,
        start: StartFact,
        address_space: AddressSpaceId,
        expected_layout_seal_digest: [u8; 32],
        mapping_index: u32,
        page_count: usize,
        pages: &mut [Option<vm::ResidentPageId>],
    ) -> Result<MappingRecord, KernelStatus> {
        pages.fill(None);
        if page_count == 0 || page_count > pages.len() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let process_slot = self.locate_process(start.process)?;
        let (boot_generation, boot_role) = match start.context.subject {
            ExecutionSubject::BootRoot { generation, role } => (generation, role),
            _ => return Err(KernelStatus::StalePermit),
        };
        if !matches!(
            self.processes[process_slot],
            ProcessSlot::Live { fact, .. } if fact == start
        ) || start.context.process != start.process
            || start.address_space != address_space
        {
            return Err(KernelStatus::StalePermit);
        }
        let address_space_slot = self.locate_address_space(address_space)?;
        let (root, layout) = match self.address_spaces[address_space_slot] {
            AddressSpaceSlot::Live {
                generation,
                root,
                layout,
                process,
                ..
            } if generation == address_space.generation && process == start.process => {
                (root, layout)
            }
            AddressSpaceSlot::Frozen { .. } | AddressSpaceSlot::TerminalRollback { .. } => {
                return Err(KernelStatus::ProcessExiting)
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        let mapping_index =
            usize::try_from(mapping_index).map_err(|_| KernelStatus::InvalidDescriptor)?;
        if layout.seal.pager
            != (InitialPagerMode::BootWired {
                generation: boot_generation,
                role: boot_role,
            })
            || initial_layout_seal_digest(&layout.seal) != expected_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        let record = layout
            .mappings
            .get(mapping_index)
            .copied()
            .flatten()
            .ok_or(KernelStatus::StalePermit)?;
        let expected_bytes = (page_count as u64)
            .checked_mul(vm::PAGE_SIZE)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if record.generation != layout.seal.layout_generation
            || record.binding.kind != MappingObjectKind::Anonymous
            || record.binding.share != PageShareMode::Private
            || !record.read
            || !record.write
            || record.execute
            || record.content_sealed
            || record.population != MappingPopulation::FullyMapped
            || record.guard_low_size != 0
            || record.guard_high_size != 0
            || record.size != expected_bytes
            || record.base & (vm::PAGE_SIZE - 1) != 0
            || record
                .binding
                .object_page_base
                .checked_add(page_count as u64)
                .is_none()
        {
            return Err(KernelStatus::StalePermit);
        }
        let expected_permissions = vm::PagePerms {
            read: true,
            write: true,
            execute: false,
        };
        for (page_index, output) in pages.iter_mut().enumerate().take(page_count) {
            let page_va = record
                .base
                .checked_add((page_index as u64) * vm::PAGE_SIZE)
                .ok_or(KernelStatus::InvalidDescriptor)?;
            let (permissions, resident) = self
                .vm
                .query_user_resident(root, page_va)
                .map_err(|_| KernelStatus::StalePermit)?
                .ok_or(KernelStatus::StalePermit)?;
            if permissions != expected_permissions {
                return Err(KernelStatus::StalePermit);
            }
            *output = Some(resident);
        }
        Ok(record)
    }

    /// Derive the provider-side latent MappingRecord from the exact live provider layout and MM
    /// reservation. SYSTEM MM chooses only GVA/reservation; mapping identity, generation,
    /// permissions and MemoryObject binding remain kernel-derived facts.
    pub(crate) fn derive_bulk_provider_mapping(
        &self,
        provider: StartFact,
        owner_mapping: MappingRecord,
        reservation: VirtualLayoutReservationId,
        provider_gva: u64,
        mode: PageShareMode,
    ) -> Result<MappingRecord, KernelStatus> {
        if matches!(mode, PageShareMode::Private)
            || owner_mapping.population != MappingPopulation::FullyMapped
            || owner_mapping.binding.share != PageShareMode::Private
            || owner_mapping.binding.security_class == MemorySecurityClass::SystemSecret
            || !owner_mapping.read
            || !owner_mapping.write
            || owner_mapping.execute
            || owner_mapping.content_sealed
            || owner_mapping.guard_low_size != 0
            || owner_mapping.guard_high_size != 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let provider_slot = self.locate_process(provider.process)?;
        if !matches!(
            self.processes[provider_slot],
            ProcessSlot::Live { fact, .. } if fact == provider
        ) || provider.context.process != provider.process
        {
            return Err(KernelStatus::StalePermit);
        }
        let address_space_slot = self.locate_address_space(provider.address_space)?;
        let layout = match self.address_spaces[address_space_slot] {
            AddressSpaceSlot::Live {
                generation,
                layout,
                process,
                ..
            } if generation == provider.address_space.generation && process == provider.process => {
                layout
            }
            AddressSpaceSlot::Frozen { .. } | AddressSpaceSlot::TerminalRollback { .. } => {
                return Err(KernelStatus::ProcessExiting)
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        if initial_layout_seal_digest(&layout.seal) != provider.initial_layout_seal_digest
            || !matches!(layout.seal.pager, InitialPagerMode::BootWired { .. })
        {
            return Err(KernelStatus::StalePermit);
        }
        let end = provider_gva
            .checked_add(owner_mapping.size)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if provider_gva & (vm::PAGE_SIZE - 1) != 0
            || provider_gva < layout.seal.layout_window_start
            || end > layout.seal.layout_window_end
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(MappingRecord {
            id: MappingId::from_runtime_layout(reservation),
            generation: layout.seal.layout_generation,
            binding: owner_mapping.binding,
            charge_owner: owner_mapping.charge_owner,
            read: true,
            write: mode == PageShareMode::WriteTransferred,
            execute: false,
            content_sealed: false,
            base: provider_gva,
            size: owner_mapping.size,
            population: MappingPopulation::CustodyLatent,
            alignment: vm::PAGE_SIZE,
            guard_low_size: 0,
            guard_high_size: 0,
        })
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
        Ok(self.publication.handles(slot))
    }

    pub fn live_handles(
        &mut self,
        process: ObjectRef,
    ) -> Result<&mut HandleTable<HANDLES>, KernelStatus> {
        let slot = self.live_table_slot(process)?;
        Ok(self.publication.handles_mut(slot))
    }

    fn live_table_slot(&self, process: ObjectRef) -> Result<usize, KernelStatus> {
        let slot = self.locate_process(process)?;
        match self.processes[slot] {
            ProcessSlot::Live { .. } => Ok(slot),
            ProcessSlot::BootReserved { .. }
            | ProcessSlot::Draft { .. }
            | ProcessSlot::Prepared { .. } => Err(KernelStatus::OperationDenied),
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                Err(KernelStatus::ProcessExiting)
            }
            ProcessSlot::StartFailed { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
    }

    /// 第一次作为 Endpoint provider 发布后调用。freeze 之后 D90 必须取得
    /// `IpcAuthority::provider_died` 的 opaque receipt；本方法只固定清理需求，
    /// 生产 `exit_process` 与普通 coordinator 都不能代签完成事实。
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
            | ProcessSlot::BootReserved { .. }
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
        Ok(self.publication.handle_pair_mut(first_slot, second_slot))
    }

    /// freeze 之后、finalize 之前供 IPC reclaim 清理 request reservation。
    pub fn reclaim_table(
        &mut self,
        process: ObjectRef,
    ) -> Result<&mut HandleTable<HANDLES>, KernelStatus> {
        let slot = self.locate_process(process)?;
        match self.processes[slot] {
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                Ok(self.publication.handles_mut(slot))
            }
            ProcessSlot::Live { .. } => Err(KernelStatus::OperationDenied),
            ProcessSlot::Draft { .. }
            | ProcessSlot::BootReserved { .. }
            | ProcessSlot::Prepared { .. }
            | ProcessSlot::StartFailed { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
    }

    /// Frozen D90 obligation fixed by the exact Process publication history. Boot StartCommit
    /// records initial provider publication in the same composite; later provider publication
    /// must first call `require_ipc_reclaim`. Recovery code may use this observation only to
    /// decide whether an authority-minted IPC receipt must be consumed, never to sign one itself.
    pub fn reclaim_requires_ipc(
        &self,
        process: ObjectRef,
        exit: ExitOperationId,
    ) -> Result<bool, KernelStatus> {
        let slot = self.locate_process(process)?;
        match self.processes[slot] {
            ProcessSlot::ExitPending { exit: record, .. }
            | ProcessSlot::Reclaiming { exit: record, .. }
                if record.operation == exit =>
            {
                Ok(record.requires_ipc)
            }
            ProcessSlot::ExitPending { .. } | ProcessSlot::Reclaiming { .. } => {
                Err(KernelStatus::AlreadyCompleted)
            }
            ProcessSlot::Live { .. } => Err(KernelStatus::OperationDenied),
            ProcessSlot::BootReserved { .. }
            | ProcessSlot::Draft { .. }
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

    /// DEV-1 post-StartCommit activation 的唯一动态 DeviceHandle 安装门。
    ///
    /// Device object 必须已经由受信 HiveBase receipt 绑定到 exact live Process、
    /// lifecycle epoch、workspace 与 AddressSpace generation；发布前还重查 object
    /// revocation。成功安装与 `device_reclaim_required=true` 位于同一 lifecycle gate，
    /// 因而 D90 freeze 不会观察到“已有 DeviceHandle 但无需 teardown receipt”的状态。
    pub fn install_device_live<O: DeviceObjectAccess>(
        &mut self,
        process: ObjectRef,
        device: ObjectRef,
        grant: GrantCeiling,
        now: Deadline,
        objects: &O,
    ) -> Result<RawHandle, KernelStatus> {
        if device.kind != HandleType::Device {
            return Err(KernelStatus::WrongHandleType);
        }
        let prepared = self.prepare_device_install(process, grant, now)?;
        let binding = objects.device_binding(device)?;
        if binding.driver != process
            || binding.driver_lifecycle_epoch != prepared.lifecycle_epoch
            || binding.workspace != prepared.workspace
            || binding.address_space != prepared.address_space
        {
            return Err(KernelStatus::OperationDenied);
        }
        grant
            .permits(Rights::NONE, now, 0, objects.current_revocation(device)?)
            .map_err(map_grant_use_error)?;
        Ok(self.commit_prepared_device_install(prepared, device, objects))
    }

    /// activation 在进入 HiveBase 前完成的本地无副作用预检。grant 的 current
    /// revocation 此时就是 permit 将用于新 Device object 的 stamp；对象发布后
    /// commit 会再次断言该 stamp 与 binding 完全一致。
    pub(crate) fn prepare_device_install(
        &self,
        process: ObjectRef,
        grant: GrantCeiling,
        now: Deadline,
    ) -> Result<PreparedDeviceInstall, KernelStatus> {
        if grant.revocation.authority == 0 || grant.revocation.epoch == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let process_slot = self.live_table_slot(process)?;
        let fact = match self.processes[process_slot] {
            ProcessSlot::Live { fact, .. } => fact,
            _ => unreachable!("live_table_slot fixed a Live process"),
        };
        if self.publication.handles(process_slot).available() == 0 {
            return Err(KernelStatus::HandleTableFull);
        }
        grant
            .permits(Rights::NONE, now, 0, grant.revocation)
            .map_err(map_grant_use_error)?;
        Ok(PreparedDeviceInstall {
            process_slot,
            process,
            lifecycle_epoch: fact.lifecycle_epoch,
            workspace: fact.context.workspace.workspace,
            address_space: fact.address_space,
            grant,
        })
    }

    /// [`Self::prepare_device_install`] 后的不可失败发布半段。Device object 已由
    /// 同一 activation gate 从 exact HiveBase grant 铸造，HandleTable slot 与
    /// Live fact 在持有 `&mut self` 期间不能漂移。
    pub(crate) fn commit_prepared_device_install<O: DeviceObjectAccess>(
        &mut self,
        prepared: PreparedDeviceInstall,
        device: ObjectRef,
        objects: &O,
    ) -> RawHandle {
        assert_eq!(device.kind, HandleType::Device);
        let fact = match self.processes[prepared.process_slot] {
            ProcessSlot::Live { fact, .. } => fact,
            _ => unreachable!("prepared Device install must remain Live inside one gate"),
        };
        assert_eq!(fact.process, prepared.process);
        assert_eq!(fact.lifecycle_epoch, prepared.lifecycle_epoch);
        assert_eq!(fact.context.workspace.workspace, prepared.workspace);
        assert_eq!(fact.address_space, prepared.address_space);
        let binding = objects
            .device_binding(device)
            .expect("activation commit requires the just-published Device object");
        assert_eq!(binding.driver, prepared.process);
        assert_eq!(binding.driver_lifecycle_epoch, prepared.lifecycle_epoch);
        assert_eq!(binding.workspace, prepared.workspace);
        assert_eq!(binding.address_space, prepared.address_space);
        assert_eq!(
            objects
                .current_revocation(device)
                .expect("published Device must retain its policy revocation"),
            prepared.grant.revocation
        );
        let handle = self
            .publication
            .handles_mut(prepared.process_slot)
            .issue(device, prepared.grant)
            .expect("preflighted DeviceHandle slot must remain vacant");
        match &mut self.processes[prepared.process_slot] {
            ProcessSlot::Live {
                device_reclaim_required,
                ..
            } => *device_reclaim_required = true,
            _ => unreachable!("Device install remains inside one Live authority gate"),
        }
        handle
    }

    /// D90 freeze 前收集并预检 coordinator 持有的 StartPermit 闭包。snapshot
    /// 同时包含 visible/reserved/escrowed permit，因此父 abort 恢复出来的
    /// child permit 已经在 plans 中，不需要 mutation 后再扫描。
    fn preflight_coordinator_abort_closure(
        &self,
        coordinator: ObjectRef,
    ) -> Result<([Option<AbortPlan>; HANDLES], usize), KernelStatus> {
        let coordinator_slot = self.locate_process(coordinator)?;
        let source = self.publication.handles(coordinator_slot);
        let mut permits = [None; HANDLES];
        let permit_count = source.snapshot_owned_start_permits(&mut permits)?;
        source.preflight_unpublished_staging_covered_by(&permits[..permit_count])?;

        let mut plans = [None; HANDLES];
        let mut plan_count = 0usize;
        for permit in permits[..permit_count].iter().flatten().copied() {
            let permit_slot = self
                .locate_permit(permit)
                .map_err(map_permit_locate_error)?;
            let target = match self.permits[permit_slot] {
                PermitSlot::Prepared {
                    issuer: PermitIssuer::BootServiceSet { .. },
                    ..
                } => {
                    // BootStaged tables have no source slot and generation failure must also
                    // terminalize sibling permit readiness. The boot PM-loss composite owns that
                    // joint operation; the ordinary D90 closure must never guess a source table.
                    return Err(KernelStatus::OperationDenied);
                }
                PermitSlot::Prepared {
                    process,
                    coordinator: owner,
                    ..
                } => {
                    if owner.is_some_and(|found| found != coordinator) {
                        return Err(KernelStatus::StalePermit);
                    }
                    process
                }
                PermitSlot::Consumed { .. } | PermitSlot::Aborted { .. } => continue,
                PermitSlot::BootReserved { .. } => return Err(KernelStatus::OperationDenied),
                PermitSlot::Vacant { .. } | PermitSlot::Retired => {
                    return Err(KernelStatus::StalePermit)
                }
            };
            let plan = self.preflight_prepared_abort(source, target)?;
            let Some(slot) = plans.get_mut(plan_count) else {
                return Err(KernelStatus::ResourceExhausted);
            };
            *slot = Some(plan);
            plan_count += 1;
        }
        Ok((plans, plan_count))
    }

    /// [`Self::preflight_coordinator_abort_closure`] 后的不可失败半段。
    /// source/target table 在 production 与 host 都经 exact disjoint slots 投影。
    fn commit_coordinator_abort_closure<O: ObjectAccess>(
        &mut self,
        coordinator: ObjectRef,
        plans: &[Option<AbortPlan>; HANDLES],
        plan_count: usize,
        objects: &mut O,
    ) {
        let coordinator_slot = coordinator.slot as usize;
        for plan in plans[..plan_count].iter().flatten().copied() {
            if plan.staged_count == 0 {
                self.publication
                    .handles_mut(coordinator_slot)
                    .commit_unpin_start_permit(plan.permit);
            } else {
                assert_ne!(
                    coordinator_slot, plan.process_slot,
                    "a Live coordinator cannot be its own Prepared launch target"
                );
                let (source, target) = self
                    .publication
                    .handle_pair_mut(coordinator_slot, plan.process_slot);
                commit_abort_initial_handles(
                    source,
                    target,
                    plan.permit,
                    plan.staged_count,
                    objects,
                );
                source.commit_unpin_start_permit(plan.permit);
            }
            self.commit_prepared_abort_state(plan);
        }
    }

    /// 退出 transaction 的只读状态/参数预检。Some = 同一 ExitOperation 已经
    /// 发布；None = caller 可以继续预检 child abort 与 WaitCore。
    fn preflight_declare_exit_transition(
        &self,
        process: ObjectRef,
        exit: ExitOperationId,
        cause: TerminationCause,
    ) -> Result<Option<TerminationFact>, KernelStatus> {
        if let Some(completion) = self.completion_of(process) {
            return if completion.exit == exit {
                Ok(Some(completion.termination))
            } else {
                Err(KernelStatus::AlreadyCompleted)
            };
        }
        let slot = self.locate_process(process)?;
        match self.processes[slot] {
            ProcessSlot::ExitPending { exit: record, .. }
            | ProcessSlot::Reclaiming { exit: record, .. } => {
                return if record.operation == exit {
                    Ok(Some(record.termination))
                } else {
                    Err(KernelStatus::AlreadyCompleted)
                };
            }
            ProcessSlot::Live { .. } if cause == TerminationCause::StartFailed => {
                Err(KernelStatus::InvalidDescriptor)
            }
            ProcessSlot::StartFailed { .. } if cause != TerminationCause::StartFailed => {
                Err(KernelStatus::InvalidDescriptor)
            }
            ProcessSlot::Live { fact, .. } => {
                let space_slot = self.locate_address_space(fact.address_space)?;
                if !matches!(
                    self.address_space_mutations[space_slot],
                    AddressSpaceMutationSlot::Idle
                ) {
                    return Err(KernelStatus::WouldBlock);
                }
                Ok(None)
            }
            ProcessSlot::StartFailed { .. } => Ok(None),
            ProcessSlot::BootReserved { .. }
            | ProcessSlot::Draft { .. }
            | ProcessSlot::Prepared { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
    }

    /// Generic D90 cannot publish the death of a BootServiceSet root because that transition must
    /// also update the exact BootGeneration ledger and root-readiness facts. The external ABI may
    /// remain common; its kernel router must select a generation-aware composite from the sealed
    /// caller identity before entering lifecycle mutation.
    fn reject_generation_bound_generic_exit(&self, process: ObjectRef) -> Result<(), KernelStatus> {
        let slot = self.locate_process(process)?;
        if let ProcessSlot::Live { fact, .. } = self.processes[slot] {
            if matches!(fact.issuer, PermitIssuer::BootServiceSet { .. })
                || matches!(fact.context.subject, ExecutionSubject::BootRoot { .. })
            {
                return Err(KernelStatus::OperationDenied);
            }
        }
        Ok(())
    }

    fn declare_exit_core(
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
            ProcessSlot::BootReserved { .. }
            | ProcessSlot::Draft { .. }
            | ProcessSlot::Prepared { .. } => return Err(KernelStatus::StalePermit),
            ProcessSlot::Live { .. } | ProcessSlot::StartFailed { .. } => {}
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
        if self.publication.handles(slot).has_unpublished_staging() {
            return Err(KernelStatus::StalePermit);
        }
        let (generation, epoch, address_space, context, requires_ipc, requires_device) =
            match self.processes[slot] {
                ProcessSlot::Live {
                    generation,
                    fact,
                    ipc_reclaim_required,
                    device_reclaim_required,
                } => {
                    if cause == TerminationCause::StartFailed {
                        return Err(KernelStatus::InvalidDescriptor);
                    }
                    (
                        generation,
                        fact.lifecycle_epoch,
                        Some(fact.address_space),
                        Some(fact.context),
                        ipc_reclaim_required,
                        device_reclaim_required,
                    )
                }
                ProcessSlot::StartFailed {
                    generation,
                    lifecycle_epoch,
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
                        address_space,
                        context.map(|item| BoundExecutionContext {
                            subject: item.subject,
                            workspace: item.workspace,
                            package_instance: item.package_instance,
                            process,
                        }),
                        false,
                        false,
                    )
                }
                _ => unreachable!("exit source still live or start-failed"),
            };
        let mut attachments = [None; MAX_HANDLES_PER_PROCESS];
        let attachment_count = self
            .publication
            .handles(slot)
            .snapshot_attachments(&mut attachments);
        self.freeze_threads(process);
        // D90 exit 面：真值表的该 Process 全部 Thread 同步为 Frozen
        // （production：不再被调度器选中；host：authority 槽即真值，no-op）。
        self.publication.freeze_process_threads(process);
        // D90 freeze commit：AddressSpace `Live -> Frozen`（不可再变更；
        // StartFailed/DraftBound 路径保持原状态，finalize 统一回收）。
        if let Some(space) = address_space {
            let space_slot = self
                .locate_address_space(space)
                .expect("bound address space must stay located until finalize");
            match self.address_spaces[space_slot] {
                AddressSpaceSlot::Live {
                    generation,
                    asid,
                    root,
                    layout,
                    process: owner,
                } if owner == process => {
                    self.address_spaces[space_slot] = AddressSpaceSlot::Frozen {
                        generation,
                        asid,
                        root,
                        layout,
                        process: owner,
                    };
                }
                AddressSpaceSlot::DraftBound { .. } => {}
                _ => unreachable!("address space must be Live or DraftBound at freeze"),
            }
        }
        let termination = TerminationFact {
            process,
            exit,
            cause,
            actor,
            status,
            lifecycle_epoch: epoch,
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
                device_receipt: false,
                requires_address_space: address_space.is_some(),
                requires_ipc,
                requires_device,
            },
        };
        Ok(termination)
    }

    /// D90 freeze 与 WaitCore 同一提交点：先以 ProcessFrozen 终结该进程全部
    /// bound wait，且不把 Waiting Thread 放回 ready queue，再进入 ExitPending。
    pub fn declare_exit_with_waits<
        O: ObjectAccess,
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
        objects: &mut O,
        waits: &mut WaitCore<WT, WS, WR>,
    ) -> Result<TerminationFact, KernelStatus> {
        self.reject_generation_bound_generic_exit(process)?;
        if let Some(fact) = self.preflight_declare_exit_transition(process, exit, cause)? {
            return Ok(fact);
        }
        let (abort_plans, abort_count) = self.preflight_coordinator_abort_closure(process)?;
        self.preflight_freeze_waiters(process, waits)?;
        self.commit_coordinator_abort_closure(process, &abort_plans, abort_count, objects);
        self.commit_freeze_waiters(process, waits);
        Ok(self
            .declare_exit_core(process, exit, cause, actor, status)
            .expect("D90 preflight and child abort fixed the exact exit transition"))
    }

    /// Host fixture 不持有 production WaitCore。正式路径只允许
    /// [`Self::declare_exit_with_waits`]，防止绕过 wait freeze 联合事务。
    #[cfg(test)]
    pub fn declare_exit_with_objects<O: ObjectAccess>(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
        objects: &mut O,
    ) -> Result<TerminationFact, KernelStatus> {
        self.reject_generation_bound_generic_exit(process)?;
        if let Some(fact) = self.preflight_declare_exit_transition(process, exit, cause)? {
            return Ok(fact);
        }
        let (abort_plans, abort_count) = self.preflight_coordinator_abort_closure(process)?;
        self.commit_coordinator_abort_closure(process, &abort_plans, abort_count, objects);
        Ok(self
            .declare_exit_core(process, exit, cause, actor, status)
            .expect("D90 preflight and child abort fixed the exact exit transition"))
    }

    /// 不涉及 child StartPermit 的旧 host fixture 便捷面。release 一旦被触发
    /// 就 panic，避免测试绕过必须显式提供的 lifecycle/object composite gate。
    #[cfg(test)]
    pub fn declare_exit(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        cause: TerminationCause,
        actor: TerminationActor,
        status: u64,
    ) -> Result<TerminationFact, KernelStatus> {
        self.declare_exit_with_objects(
            process,
            exit,
            cause,
            actor,
            status,
            &mut NoReleaseDuringExit,
        )
    }

    /// finalize 前解开 exact Thread wait 绑定。未 bind 的 Thread 跳过。
    pub fn finalize_with_waits_and_resident<
        O: ObjectAccess,
        R: ResidentPageLifecycle,
        const WT: usize,
        const WS: usize,
        const WR: usize,
    >(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        objects: &mut O,
        waits: &mut WaitCore<WT, WS, WR>,
        resident_lifecycle: &mut R,
    ) -> Result<FinalizedFact, KernelStatus> {
        if let Some(completion) = self.completion_of(process) {
            return if completion.exit == exit {
                Ok(completion.finalized)
            } else {
                Err(KernelStatus::AlreadyCompleted)
            };
        }
        self.preflight_finalize(process, exit, resident_lifecycle)?;
        self.preflight_unbind_waiters(process, waits)?;
        self.commit_unbind_waiters(process, waits);
        Ok(self.commit_finalize_preflighted(process, exit, objects, resident_lifecycle))
    }

    #[cfg(test)]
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
        self.finalize_with_waits_and_resident(
            process,
            exit,
            objects,
            waits,
            &mut TestResidentPageLifecycle,
        )
    }

    /// D90 freeze 的不可失败半段。调用前必须在同一 lifecycle gate 通过
    /// `preflight_freeze_waiters`；未绑定 WaitCore 的 Thread 保持跳过语义。
    fn commit_freeze_waiters<const WT: usize, const WS: usize, const WR: usize>(
        &self,
        process: ObjectRef,
        waits: &mut WaitCore<WT, WS, WR>,
    ) {
        let require_bound = self
            .process_wait_binding_required(process)
            .expect("D90 freeze preflight fixed the exact Process state");
        self.for_process_threads(process, |key| {
            match waits.preflight_freeze_thread(key) {
                Ok(()) => waits
                    .freeze_thread(key)
                    .expect("D90 freeze preflight fixed the exact WaitCore binding"),
                Err(KernelStatus::StaleHandle) | Err(KernelStatus::InvalidHandle)
                    if !require_bound =>
                {
                    debug_assert!(
                        waits.preflight_bind_thread(key).is_ok(),
                        "StartFailed may skip only a truly unbound WaitCore slot"
                    );
                }
                Err(_) => unreachable!("D90 freeze preflight must reject before commit"),
            }
            Ok(())
        })
        .expect("D90 freeze commit only visits preflighted Thread identities");
    }

    fn preflight_freeze_waiters<const WT: usize, const WS: usize, const WR: usize>(
        &self,
        process: ObjectRef,
        waits: &WaitCore<WT, WS, WR>,
    ) -> Result<(), KernelStatus> {
        let require_bound = self.process_wait_binding_required(process)?;
        self.for_process_threads(process, |key| match waits.preflight_freeze_thread(key) {
            Ok(()) => Ok(()),
            Err(KernelStatus::StaleHandle) | Err(KernelStatus::InvalidHandle) if !require_bound => {
                waits.preflight_bind_thread(key)
            }
            Err(error) => Err(error),
        })
    }

    /// D90 finalize 的不可失败 WaitCore 半段。调用前必须在同一 lifecycle gate
    /// 通过 `preflight_unbind_waiters`；commit 不再返回普通错误，避免已经解绑
    /// 一部分 Thread 后把半提交暴露给 PM。
    fn commit_unbind_waiters<const WT: usize, const WS: usize, const WR: usize>(
        &self,
        process: ObjectRef,
        waits: &mut WaitCore<WT, WS, WR>,
    ) {
        let require_bound = self
            .process_wait_binding_required(process)
            .expect("D90 finalize preflight fixed the exact Process state");
        self.for_process_threads(process, |key| {
            match waits.preflight_unbind_thread(key) {
                // SAFETY：同一 D90 lifecycle gate 已完成全量 unbind preflight，
                // commit 前没有 WaitCore mutation。
                Ok(()) => unsafe { waits.commit_unbind_thread(key) },
                Err(KernelStatus::StaleHandle) | Err(KernelStatus::InvalidHandle)
                    if !require_bound =>
                {
                    debug_assert!(
                        waits.preflight_bind_thread(key).is_ok(),
                        "StartFailed may skip only a truly unbound WaitCore slot"
                    );
                }
                Err(_) => unreachable!("D90 unbind preflight must reject before commit"),
            }
            Ok(())
        })
        .expect("D90 unbind commit only visits preflighted Thread identities");
    }

    fn preflight_unbind_waiters<const WT: usize, const WS: usize, const WR: usize>(
        &self,
        process: ObjectRef,
        waits: &WaitCore<WT, WS, WR>,
    ) -> Result<(), KernelStatus> {
        let require_bound = self.process_wait_binding_required(process)?;
        self.for_process_threads(process, |key| match waits.preflight_unbind_thread(key) {
            Ok(()) => Ok(()),
            Err(KernelStatus::StaleHandle) | Err(KernelStatus::InvalidHandle) if !require_bound => {
                waits.preflight_bind_thread(key)
            }
            Err(error) => Err(error),
        })
    }

    /// Live Process 的每个 published Thread 必须存在 exact WaitCore binding；
    /// StartFailed 的 Created Thread 从未进入 production publication，因而允许
    /// D90 跳过未绑定槽。ExitPending/Reclaiming 从可信 TerminationCause 恢复
    /// 同一判定。
    fn process_wait_binding_required(&self, process: ObjectRef) -> Result<bool, KernelStatus> {
        let slot = self.locate_process(process)?;
        match self.processes[slot] {
            ProcessSlot::Live { .. } => Ok(true),
            ProcessSlot::StartFailed { .. } => Ok(false),
            ProcessSlot::ExitPending { exit, .. } | ProcessSlot::Reclaiming { exit, .. } => {
                Ok(exit.termination.cause != TerminationCause::StartFailed)
            }
            ProcessSlot::BootReserved { .. }
            | ProcessSlot::Draft { .. }
            | ProcessSlot::Prepared { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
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
                }
                Ok(())
            }
            ProcessSlot::Reclaiming { .. } => Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::ExitPending { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Live { .. }
            | ProcessSlot::StartFailed { .. }
            | ProcessSlot::BootReserved { .. }
            | ProcessSlot::Draft { .. }
            | ProcessSlot::Prepared { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
    }

    /// Consume authority-derived proof that the exact Process generation no longer owns a live
    /// IPC provider surface. A raw enum/boolean cannot reach this transition: provider-death
    /// terminalization and request-scope cleanup must have completed in `IpcAuthority` first.
    pub fn record_ipc_reclaim_receipt(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        receipt: &IpcReclaimReceipt,
    ) -> Result<(), KernelStatus> {
        if receipt.provider() != process {
            return Err(KernelStatus::StalePermit);
        }
        if let Some(completion) = self.completion_of(process) {
            return if completion.exit == exit && completion.ipc_reclaimed {
                Ok(())
            } else {
                Err(KernelStatus::AlreadyCompleted)
            };
        }
        let slot = self.locate_process(process)?;
        match &mut self.processes[slot] {
            ProcessSlot::Reclaiming { exit: record, .. } if record.operation == exit => {
                if !record.requires_ipc {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                record.ipc_receipt = true;
                Ok(())
            }
            ProcessSlot::Reclaiming { .. } => Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::ExitPending { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Live { .. }
            | ProcessSlot::StartFailed { .. }
            | ProcessSlot::BootReserved { .. }
            | ProcessSlot::Draft { .. }
            | ProcessSlot::Prepared { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }
    }

    /// Device authority 已完成 exact driver/exit 下全部 lease 的硬件 stop、MMIO/DMA
    /// detach 后调用。receipt 的构造权不在 PM；普通 `ReclaimDomain` 也没有 Device
    /// 分支，避免 coordinator 用一个枚举值代签硬件 teardown。
    pub fn record_device_reclaim_receipt<D: DeviceReclaimAccess>(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        receipt: DriverDeviceReclaimReceipt,
        devices: &mut D,
    ) -> Result<(), KernelStatus> {
        if receipt.driver() != process || receipt.exit() != exit || receipt.device_count() == 0 {
            return Err(KernelStatus::StalePermit);
        }
        if let Some(completion) = self.completion_of(process) {
            return if completion.exit == exit && completion.device_reclaimed {
                Ok(())
            } else {
                Err(KernelStatus::AlreadyCompleted)
            };
        }
        let slot = self.locate_process(process)?;
        match self.processes[slot] {
            ProcessSlot::Reclaiming { exit: record, .. } if record.operation == exit => {
                if !record.requires_device {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                if record.device_receipt {
                    return Ok(());
                }
                Ok(())
            }
            ProcessSlot::Reclaiming { .. } => Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::ExitPending { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Live { .. }
            | ProcessSlot::StartFailed { .. }
            | ProcessSlot::BootReserved { .. }
            | ProcessSlot::Draft { .. }
            | ProcessSlot::Prepared { .. } => Err(KernelStatus::StalePermit),
            ProcessSlot::Vacant { .. } | ProcessSlot::Retired => unreachable!(),
        }?;
        devices.preflight_driver_reclaim(receipt)?;
        match &mut self.processes[slot] {
            ProcessSlot::Reclaiming { exit: record, .. } => record.device_receipt = true,
            _ => unreachable!("device reclaim preflight fixed the Reclaiming record"),
        }
        devices.commit_driver_reclaim(receipt);
        Ok(())
    }

    #[cfg(test)]
    fn finalize_with_resident_core<O: ObjectAccess, R: ResidentPageLifecycle>(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        objects: &mut O,
        resident_lifecycle: &mut R,
    ) -> Result<FinalizedFact, KernelStatus> {
        if let Some(completion) = self.completion_of(process) {
            return if completion.exit == exit {
                Ok(completion.finalized)
            } else {
                Err(KernelStatus::AlreadyCompleted)
            };
        }
        self.preflight_finalize(process, exit, resident_lifecycle)?;
        Ok(self.commit_finalize_preflighted(process, exit, objects, resident_lifecycle))
    }

    /// D90 finalize 的不可失败半段。receipt、HandleTable、ResidentPage、页表树、
    /// ASID 与 production publication 槽都已经在同一 gate 预检；这里不再把
    /// 任何普通错误暴露给调用者。
    fn commit_finalize_preflighted<O: ObjectAccess, R: ResidentPageLifecycle>(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        objects: &mut O,
        resident_lifecycle: &mut R,
    ) -> FinalizedFact {
        let slot = self
            .locate_process(process)
            .expect("D90 preflight fixed the exact Process generation");
        let (generation, record) = match self.processes[slot] {
            ProcessSlot::Reclaiming {
                generation,
                exit: record,
            } if record.operation == exit => (generation, record),
            _ => unreachable!("D90 preflight fixed the exact Reclaiming record"),
        };
        debug_assert!(record.handle_receipt);
        debug_assert!(!record.requires_address_space || record.address_space_receipt);
        debug_assert!(!record.requires_ipc || record.ipc_receipt);
        debug_assert!(!record.requires_device || record.device_receipt);
        // D90：AddressSpace arena 槽随 finalize 归还（receipt 已由 AddressSpace
        // 权威提交；freeze/declare_exit 不伪造 receipt）。
        if let Some(space) = record.termination.address_space {
            self.commit_reclaim_address_space_with_resident(space, resident_lifecycle);
        }
        let handles_closed = self
            .publication
            .handles_mut(slot)
            .close_all(objects)
            .expect("D90 preflight rejected unpublished HandleTable staging");
        let threads_released = self.release_threads(process);
        self.publication.finalize_process_slots(process);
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
            device_reclaimed: record.device_receipt,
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
        finalized
    }

    #[cfg(test)]
    fn finalize_with_resident<O: ObjectAccess, R: ResidentPageLifecycle>(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        objects: &mut O,
        resident_lifecycle: &mut R,
    ) -> Result<FinalizedFact, KernelStatus> {
        self.finalize_with_resident_core(process, exit, objects, resident_lifecycle)
    }

    #[cfg(test)]
    pub fn finalize<O: ObjectAccess>(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        objects: &mut O,
    ) -> Result<FinalizedFact, KernelStatus> {
        self.finalize_with_resident_core(process, exit, objects, &mut TestResidentPageLifecycle)
    }

    /// D90 的纯只读 preflight。AddressSpace/PTE/ASID、receipt 与 HandleTable
    /// 全部通过后，finalize commit 只执行不可失败的 detach/release/publication；
    /// 因而不会出现“页表已回收但 handle close 失败”之类半终态。
    fn preflight_finalize<R: ResidentPageLifecycle>(
        &self,
        process: ObjectRef,
        exit: ExitOperationId,
        resident_lifecycle: &R,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_process(process)?;
        let record = match self.processes[slot] {
            ProcessSlot::Reclaiming { exit: record, .. } if record.operation == exit => record,
            ProcessSlot::Reclaiming { .. } => return Err(KernelStatus::AlreadyCompleted),
            ProcessSlot::ExitPending { .. } => return Err(KernelStatus::StalePermit),
            _ => return Err(KernelStatus::StalePermit),
        };
        if !record.handle_receipt
            || (record.requires_address_space && !record.address_space_receipt)
            || (record.requires_ipc && !record.ipc_receipt)
            || (record.requires_device && !record.device_receipt)
            || self.publication.handles(slot).has_unpublished_staging()
        {
            return Err(KernelStatus::StalePermit);
        }
        if let Some(space) = record.termination.address_space {
            self.preflight_reclaim_address_space(space, resident_lifecycle)?;
        }
        Ok(())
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
            ProcessSlot::BootReserved { .. } => Err(KernelStatus::OperationDenied),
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
                    ..
                }
                | ThreadSlot::Ready {
                    generation,
                    process: owner,
                    ..
                }
                | ThreadSlot::Frozen {
                    generation,
                    process: owner,
                    ..
                } => (generation, owner),
                ThreadSlot::BootReserved { .. } => continue,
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
                    execution_class,
                }
                | ThreadSlot::Ready {
                    generation,
                    process: owner,
                    execution_class,
                } if owner == process => {
                    *slot = ThreadSlot::Frozen {
                        generation,
                        process,
                        execution_class,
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
                    ..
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
                PermitSlot::Consumed {
                    generation,
                    fact,
                    authority,
                } if fact.process == process => {
                    // finalize 侧幂等释放 production reservation（commit 已
                    // 消费槽，生产实现 release 为 no-op；host no-op）。
                    ProcessPublicationAccess::release_launch_slots(self, process, fact.thread);
                    self.publication.release_launch_slots(process, fact.thread);
                    self.restore_authority_draft(authority);
                    self.recycle_permit_slot(slot, generation);
                }
                PermitSlot::Aborted {
                    generation,
                    process: owner,
                    authority,
                    ..
                } if owner == process => {
                    // abort 已撤下 reservation token；production 槽由上面的 D90
                    // finalize_process_slots 回收。这里只归还预算与回收 permit。
                    self.restore_authority_draft(authority);
                    self.recycle_permit_slot(slot, generation);
                }
                _ => {}
            }
        }
    }

    /// draft budget 归还：只对仍然处于同一 generation 的 authority 生效；
    /// 已撤销/重铸的 authority 的预算不跨代转移。
    fn restore_authority_draft(&mut self, authority: ObjectRef) {
        if let Ok(slot) = self.locate_launch_authority(authority) {
            match &mut self.authorities[slot] {
                LaunchAuthoritySlot::Occupied {
                    drafts_remaining, ..
                } => {
                    *drafts_remaining = drafts_remaining
                        .checked_add(1)
                        .expect("draft budget cannot exceed its sealed authority ceiling")
                }
                _ => unreachable!("located authority must be occupied"),
            }
        }
    }

    /// staged 预算归还：commit 发布或 abort 回滚后调用。authority 已撤销/
    /// 重铸（世代不匹配）时跳过，不污染新 authority 的记账。
    fn release_staged_budget(&mut self, authority: ObjectRef, count: u32) {
        if let Ok(slot) = self.locate_launch_authority(authority) {
            match &mut self.authorities[slot] {
                LaunchAuthoritySlot::Occupied { staged, .. } => {
                    debug_assert!(
                        *staged >= count,
                        "staged budget accounting must stay in sync"
                    );
                    *staged = staged
                        .checked_sub(count)
                        .expect("staged budget accounting must stay in sync");
                }
                _ => unreachable!("located authority must be occupied"),
            }
        }
    }

    /// Commit-time terminal abort：Prepared -> StartFailed、permit -> Aborted、
    /// staging 回滚（Move 恢复、Delegate release）、预算归还，返回原失败状态。
    fn terminal_abort<O: ObjectAccess, const SOURCE: usize>(
        &mut self,
        source: &mut HandleTable<SOURCE>,
        process_slot: usize,
        _permit_slot: usize,
        objects: &mut O,
        status: KernelStatus,
    ) -> KernelStatus {
        let process = match self.processes[process_slot] {
            ProcessSlot::Prepared { generation, .. } => {
                process_ref(process_slot as u32, generation)
            }
            // 状态已变化：不再 abort，调用方按原状态语义返回。
            _ => return status,
        };
        self.abort(source, process, objects)
            .expect("located Prepared launch must terminally abort without failure");
        status
    }

    /// authority 重查：世代/revocation epoch/deadline/ABI/execution class。
    /// 定位有效 permit 后任何失效 = terminal start failure。
    fn recheck_authority_scope(
        &self,
        authority: ObjectRef,
        expected_generation: AuthorityGeneration,
        expected_revocation_epoch: u32,
        now: Deadline,
        abi_revision: u32,
        execution_class: ExecutionClass,
    ) -> Result<(), KernelStatus> {
        let slot = self
            .locate_launch_authority(authority)
            .map_err(|_| KernelStatus::StalePermit)?;
        match self.authorities[slot] {
            LaunchAuthoritySlot::Occupied {
                generation,
                revocation_epoch,
                scope,
                ..
            } if AuthorityGeneration::new(generation as u64) == Some(expected_generation)
                && revocation_epoch == expected_revocation_epoch =>
            {
                if now.clock_epoch != scope.deadline.clock_epoch {
                    return Err(KernelStatus::ClockEpochMismatch);
                }
                if now.ticks > scope.deadline.ticks {
                    return Err(KernelStatus::DeadlineExceeded);
                }
                if abi_revision != KERNEL_ABI_REVISION || scope.abi_revision != KERNEL_ABI_REVISION
                {
                    return Err(KernelStatus::AbiRevisionMismatch);
                }
                if execution_class != scope.execution_class {
                    return Err(KernelStatus::OperationDenied);
                }
                Ok(())
            }
            LaunchAuthoritySlot::Occupied { .. } => Err(KernelStatus::StalePermit),
            _ => unreachable!("located authority must be occupied"),
        }
    }

    /// 计算 InitialGrantDigest（审计 only）：domain-separated BLAKE3-256。
    /// 按目标 slot 升序遍历 staging；失败与 staged-grant 重查同源。
    ///
    /// canonical 字节格式（native-abi-v5.1.md §4.3，与文档逐字节一致）：
    /// 域分离串 `"ScriptOS InitialGrantDigest v1\0"`，随后每条 staged grant
    /// （目标 slot 升序）依次编码：target slot(u64 LE)、target slot
    /// generation(u32 LE)、object slot(u32 LE)、object type(u16 LE)、object
    /// generation(u32 LE)、rights(u64 LE)、deadline ticks(u64 LE)、deadline
    /// clock epoch(u32 LE)、operation budget(u64 LE)、delegation depth(u8)、
    /// revocation authority(u64 LE)、revocation epoch(u64 LE)、transfer
    /// mode(u8)。
    fn compute_initial_grant_digest<O: ObjectAccess>(
        &self,
        process_slot: usize,
        permit: ObjectRef,
        objects: &mut O,
    ) -> Result<InitialGrantDigest, KernelStatus> {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS InitialGrantDigest v1\0");
        for_each_staged_grant(self.publication.handles(process_slot), permit, |view| {
            let revocation = objects.current_revocation(view.capability.object)?;
            let grant = view.capability.grant;
            hasher.update(&(view.target_slot as u64).to_le_bytes());
            hasher.update(&view.target_generation.to_le_bytes());
            hasher.update(&view.capability.object.slot.to_le_bytes());
            hasher.update(&(view.capability.object.kind as u16).to_le_bytes());
            hasher.update(&view.capability.object.generation.to_le_bytes());
            hasher.update(&grant.bounds.rights.bits().to_le_bytes());
            hasher.update(&grant.bounds.deadline.ticks.to_le_bytes());
            hasher.update(&grant.bounds.deadline.clock_epoch.to_le_bytes());
            hasher.update(&grant.bounds.operation_budget_ceiling.to_le_bytes());
            hasher.update(&[grant.bounds.delegation_depth]);
            hasher.update(&revocation.authority.to_le_bytes());
            hasher.update(&revocation.epoch.to_le_bytes());
            hasher.update(&[view.mode as u8]);
            Ok(())
        })?;
        let hash = hasher.finalize();
        Ok(InitialGrantDigest::from_bytes(*hash.as_bytes()))
    }

    /// launch_operation_id 在 authority scope 内唯一（扫描全部未 finalize permit）。
    fn launch_operation_in_use(&self, authority: ObjectRef, launch: LaunchOperationId) -> bool {
        self.permits.iter().any(|permit| match permit {
            PermitSlot::Prepared {
                launch: found,
                authority: owner,
                ..
            }
            | PermitSlot::Aborted {
                launch: found,
                authority: owner,
                ..
            } => *owner == authority && *found == launch,
            PermitSlot::Consumed {
                fact,
                authority: owner,
                ..
            } => *owner == authority && fact.launch == launch,
            PermitSlot::BootReserved { .. } => false,
            PermitSlot::Vacant { .. } | PermitSlot::Retired => false,
        })
    }

    /// D90：AddressSpace arena 槽归还（`DraftBound/Frozen -> Reclaimed`）。
    /// 页表整树释放回页池（句柄 generation 推进防 ABA）+ exact resident-hart
    /// 全量 shootdown；ASID/页池复用前所有 stale TLB 均已确认失效。
    #[cfg(test)]
    fn reclaim_address_space_with_resident<R: ResidentPageLifecycle>(
        &mut self,
        space: AddressSpaceId,
        resident_lifecycle: &mut R,
    ) -> Result<(), KernelStatus> {
        self.preflight_reclaim_address_space(space, resident_lifecycle)?;
        self.commit_reclaim_address_space_with_resident(space, resident_lifecycle);
        Ok(())
    }

    /// AddressSpace reclaim 的不可失败半段。调用前必须在同一 lifecycle gate
    /// 通过 `preflight_reclaim_address_space`。
    fn commit_reclaim_address_space_with_resident<R: ResidentPageLifecycle>(
        &mut self,
        space: AddressSpaceId,
        resident_lifecycle: &mut R,
    ) {
        let slot = self
            .locate_address_space(space)
            .expect("D90 preflight fixed the exact AddressSpace generation");
        let (generation, asid, root) = match self.address_spaces[slot] {
            AddressSpaceSlot::DraftBound {
                generation,
                asid,
                root,
                ..
            }
            | AddressSpaceSlot::Frozen {
                generation,
                asid,
                root,
                ..
            }
            | AddressSpaceSlot::TerminalRollback {
                generation,
                asid,
                root,
                ..
            } => (generation, asid, root),
            _ => unreachable!(
                "D90 preflight fixed DraftBound/Frozen/TerminalRollback AddressSpace state"
            ),
        };
        while let Some((va, expected)) = self
            .vm
            .first_4k_leaf(root)
            .expect("D90 preflight fixed the page-table tree")
        {
            let resident = self
                .vm
                .unmap_4k(root, va)
                .expect("D90 preflight fixed exact resident leaf");
            debug_assert_eq!(resident, expected);
            resident_lifecycle.commit_release(ResidentReleaseSite {
                page: resident,
                address_space: space,
                gva: va,
            });
        }
        self.vm
            .free_root(root)
            .expect("all resident leaf attachments were detached");
        self.vm
            .release_asid(asid)
            .expect("D90 preflight fixed exact live ASID");
        self.address_spaces[slot] = recycle_slot(generation);
    }

    #[cfg(test)]
    fn reclaim_address_space(&mut self, space: AddressSpaceId) -> Result<(), KernelStatus> {
        self.reclaim_address_space_with_resident(space, &mut TestResidentPageLifecycle)
    }

    fn prepare_reclaim_address_space_vm_seed<R: ResidentPageLifecycle>(
        &self,
        process: ObjectRef,
        exit: ExitOperationId,
        resident_lifecycle: &R,
    ) -> Result<PreparedAddressSpaceReclaimVmSeed, KernelStatus> {
        if let Some(_completion) = self.completion_of(process) {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let process_slot = self.locate_process(process)?;
        let record = match self.processes[process_slot] {
            ProcessSlot::Reclaiming { exit: record, .. } if record.operation == exit => record,
            ProcessSlot::Reclaiming { .. } => return Err(KernelStatus::AlreadyCompleted),
            _ => return Err(KernelStatus::StalePermit),
        };
        if record.termination.process != process || record.termination.exit != exit {
            return Err(KernelStatus::StalePermit);
        }
        let lifecycle_epoch = record.termination.lifecycle_epoch;
        if !record.requires_address_space {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let address_space = record
            .termination
            .address_space
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let address_slot = self.locate_address_space(address_space)?;
        let (asid, root, layout) = match self.address_spaces[address_slot] {
            AddressSpaceSlot::DraftBound {
                generation,
                asid,
                root,
                layout,
                process: owner,
            } if generation == address_space.generation && owner == process => (asid, root, layout),
            AddressSpaceSlot::Frozen {
                generation,
                asid,
                root,
                layout,
                process: owner,
            } if generation == address_space.generation && owner == process => (asid, root, layout),
            AddressSpaceSlot::TerminalRollback {
                generation,
                asid,
                root,
                layout,
                process: owner,
                exit: bound_exit,
                initial_reservations,
            } if generation == address_space.generation
                && owner == process
                && bound_exit == exit
                && initial_reservations.iter().all(|reservation| {
                    matches!(reservation, InitialMappingReservation::Vacant)
                }) =>
            {
                (asid, root, layout)
            }
            AddressSpaceSlot::Live { .. } => return Err(KernelStatus::OperationDenied),
            _ => return Err(KernelStatus::StalePermit),
        };
        self.preflight_reclaim_address_space(address_space, resident_lifecycle)?;
        let initial_layout_seal_digest = initial_layout_seal_digest(&layout.seal);
        if initial_layout_seal_digest == [0; 32] {
            return Err(KernelStatus::OperationDenied);
        }
        let mut digest = begin_prepared_address_space_reclaim_vm_seed_digest(
            process,
            exit,
            lifecycle_epoch,
            address_space,
            asid,
            initial_layout_seal_digest,
        );
        let mut leaf_count = 0u32;
        self.vm
            .for_each_4k_leaf_resident(root, &mut |gva, perms, resident| {
                leaf_count = leaf_count.checked_add(1).ok_or(vm::VmError::Overflow)?;
                digest.update(&gva.to_le_bytes());
                digest.update(&[perms.read as u8, perms.write as u8, perms.execute as u8]);
                digest.update(&resident.slot_for_authority().to_le_bytes());
                digest.update(&resident.generation_for_authority().to_le_bytes());
                Ok(())
            })
            .map_err(vm_status)?;
        let resident_vm_leaf_digest = *digest.finalize().as_bytes();
        if resident_vm_leaf_digest == [0; 32] {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedAddressSpaceReclaimVmSeed {
            process,
            exit,
            lifecycle_epoch,
            address_space,
            asid,
            root,
            initial_layout_seal_digest,
            resident_vm_leaf_digest,
            resident_vm_leaf_count: leaf_count,
        })
    }

    fn prepare_reclaim_address_space<
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &self,
        process: ObjectRef,
        exit: ExitOperationId,
        resident: &ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    ) -> Result<PreparedAddressSpaceReclaim, KernelStatus> {
        let seed = self.prepare_reclaim_address_space_vm_seed(process, exit, resident)?;
        let layout = self.reclaim_layout_for_vm_seed(&seed)?;

        let mut leaf_hasher = begin_reclaim_leaf_set_digest(&seed);
        let mut forward_leaf_count = 0u32;
        let mut forward_error = None;
        self.vm
            .for_each_4k_leaf_resident(seed.root, &mut |gva, perms, page| {
                if forward_error.is_some() {
                    return Ok(());
                }
                let checked = (|| {
                    let record = reclaim_mapping_for_gva(&layout, gva)?;
                    if perms != mapping_page_perms(&record) {
                        return Err(KernelStatus::OperationDenied);
                    }
                    let observation = resident.inspect_reclaim_site(
                        &seed,
                        ResidentReclaimSite {
                            page,
                            address_space: seed.address_space,
                            record,
                            gva,
                            perms,
                        },
                        &mut |_| Err(KernelStatus::OperationDenied),
                    )?;
                    if observation.disposition != ResidentDetachDispositionKind::RequiresScrub
                        || observation.remaining_attachment_count != 0
                    {
                        return Err(KernelStatus::OperationDenied);
                    }
                    forward_leaf_count = forward_leaf_count
                        .checked_add(1)
                        .ok_or(KernelStatus::ResourceExhausted)?;
                    hash_reclaim_leaf(&mut leaf_hasher, gva, perms, record, observation);
                    Ok(())
                })();
                if let Err(error) = checked {
                    forward_error = Some(error);
                }
                Ok(())
            })
            .map_err(vm_status)?;
        if let Some(error) = forward_error {
            return Err(error);
        }
        if forward_leaf_count != seed.resident_vm_leaf_count {
            return Err(KernelStatus::OperationDenied);
        }
        let leaf_set_digest = *leaf_hasher.finalize().as_bytes();
        if leaf_set_digest == [0; 32] {
            return Err(KernelStatus::OperationDenied);
        }

        let mut resident_hasher = begin_reclaim_resident_set_digest(&seed);
        let mut reverse_attachment_count = 0u32;
        let mut unique_page_count = 0u32;
        let mut previous_page = None;
        resident.for_each_reclaim_target_attachment(&seed, &mut |attachment| {
            reverse_attachment_count = reverse_attachment_count
                .checked_add(1)
                .ok_or(KernelStatus::ResourceExhausted)?;
            if attachment.address_space != seed.address_space {
                return Err(KernelStatus::OperationDenied);
            }
            let page = self
                .vm
                .query_resident(seed.root, attachment.gva)
                .map_err(vm_status)?
                .ok_or(KernelStatus::OperationDenied)?;
            let perms = self
                .vm
                .query_perms(seed.root, attachment.gva)
                .map_err(vm_status)?
                .ok_or(KernelStatus::OperationDenied)?;
            if page != attachment.page {
                return Err(KernelStatus::OperationDenied);
            }
            let record = reclaim_mapping_for_gva(&layout, attachment.gva)?;
            if perms != mapping_page_perms(&record)
                || record.id != attachment.mapping
                || record.generation != attachment.mapping_epoch
                || record.charge_owner != attachment.charge_owner
            {
                return Err(KernelStatus::OperationDenied);
            }
            let observation = resident.inspect_reclaim_site(
                &seed,
                ResidentReclaimSite {
                    page,
                    address_space: seed.address_space,
                    record,
                    gva: attachment.gva,
                    perms,
                },
                &mut |_| Err(KernelStatus::OperationDenied),
            )?;
            if observation.disposition != ResidentDetachDispositionKind::RequiresScrub
                || observation.remaining_attachment_count != 0
            {
                return Err(KernelStatus::OperationDenied);
            }
            hash_reclaim_attachment(&mut resident_hasher, attachment);
            if previous_page != Some(page) {
                unique_page_count = unique_page_count
                    .checked_add(1)
                    .ok_or(KernelStatus::ResourceExhausted)?;
                hash_reclaim_page(&mut resident_hasher, observation);
                previous_page = Some(page);
            }
            Ok(())
        })?;
        // Forward inspection proves a unique exact target attachment for every distinct VM GVA;
        // the reverse count therefore closes the bijection without a probabilistic multiset hash.
        if reverse_attachment_count != forward_leaf_count {
            return Err(KernelStatus::OperationDenied);
        }
        let resident_set_digest = *resident_hasher.finalize().as_bytes();
        if resident_set_digest == [0; 32] {
            return Err(KernelStatus::OperationDenied);
        }
        let page_set_digest = reclaim_page_set_digest(
            &seed,
            leaf_set_digest,
            resident_set_digest,
            forward_leaf_count,
            unique_page_count,
        );
        let root_gpa = self.vm.root_gpa(seed.root).map_err(vm_status)?;
        let prepare_digest = reclaim_prepare_digest(
            &seed,
            root_gpa,
            page_set_digest,
            forward_leaf_count,
            unique_page_count,
            unique_page_count,
            0,
        );
        if page_set_digest == [0; 32] || prepare_digest == [0; 32] {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedAddressSpaceReclaim {
            seed,
            page_set_digest,
            prepare_digest,
            leaf_count: forward_leaf_count,
            unique_page_count,
            scrub_page_count: unique_page_count,
        })
    }

    fn detach_reclaim_address_space_zero_reference<
        const RESIDENT_PAGES: usize,
        const RESIDENT_ATTACHMENTS: usize,
    >(
        &mut self,
        process: ObjectRef,
        exit: ExitOperationId,
        resident: &mut ResidentPageAuthority<RESIDENT_PAGES, RESIDENT_ATTACHMENTS>,
    ) -> Result<(), KernelStatus> {
        let prepared = self.prepare_reclaim_address_space(process, exit, resident)?;
        let slot = self.locate_address_space(prepared.seed.address_space)?;
        match self.address_spaces[slot] {
            AddressSpaceSlot::DraftBound { process: owner, .. }
            | AddressSpaceSlot::Frozen { process: owner, .. }
                if owner == process => {}
            AddressSpaceSlot::TerminalRollback {
                process: owner,
                exit: bound_exit,
                ..
            } if owner == process && bound_exit == exit => {}
            _ => return Err(KernelStatus::StalePermit),
        }
        let vm_prepared = self
            .vm
            .prepare_detach_resident_root(prepared.seed.root())
            .map_err(vm_status)?;
        if vm_prepared.root() != prepared.seed.root()
            || vm_prepared.asid() != prepared.seed.asid()
            || vm_prepared.leaf_count() != prepared.leaf_count
            || vm_prepared.leaf_digest() == [0; 32]
        {
            return Err(KernelStatus::OperationDenied);
        }
        let reclaim = AddressSpaceReclaimIdentity {
            teardown_key: reclaim_teardown_key_from_seed(&prepared.seed)?,
            address_space: prepared.seed.address_space(),
            asid: prepared.seed.asid(),
            root: prepared.seed.root(),
            root_gpa: u64::try_from(self.vm.root_gpa(prepared.seed.root()).map_err(vm_status)?)
                .map_err(|_| KernelStatus::OperationDenied)?,
            process,
            exit,
            lifecycle_epoch: prepared.seed.lifecycle_epoch(),
            initial_layout_seal_digest: prepared.seed.initial_layout_seal_digest(),
            page_set_digest: prepared.page_set_digest,
            prepare_digest: prepared.prepare_digest,
            leaf_count: prepared.leaf_count,
            unique_page_count: prepared.unique_page_count,
            scrub_page_count: prepared.scrub_page_count,
        };
        let target_harts = vm_prepared.target_harts();
        let vm_leaf_digest = vm_prepared.leaf_digest();
        self.address_spaces[slot] = AddressSpaceSlot::DetachPrepared { reclaim };
        let vm_detached = self.vm.commit_prepared_detach_resident_root(vm_prepared);
        assert_eq!(
            vm_detached.root(),
            reclaim.root,
            "D130 VM whole-root detach must retain the exact prepared root"
        );
        assert_eq!(
            vm_detached.asid(),
            reclaim.asid,
            "D130 VM whole-root detach must retain the exact prepared ASID"
        );
        assert_eq!(
            vm_detached.target_harts(),
            target_harts,
            "D130 VM whole-root detach must retain the exact prepared hart set"
        );
        assert_eq!(
            vm_detached.leaf_count(),
            reclaim.leaf_count,
            "D130 VM whole-root detach must retain the exact prepared leaf count"
        );
        assert_eq!(
            vm_detached.leaf_digest(),
            vm_leaf_digest,
            "D130 VM whole-root detach must retain the exact prepared leaf digest"
        );

        let mut detached_hasher = begin_detached_resident_digest(&reclaim);
        let mut detached_page_count = 0u32;
        let mut detached_attachment_count = 0u32;
        let mut cursor = None;
        while let Some(page) = resident
            .next_reclaim_target_page(&prepared.seed, cursor)
            .expect("D130 local detach cursor must remain exact after VM closure")
        {
            let (prepared_detach, fact) = resident
                .prepare_reclaim_target_detach(&prepared.seed, page)
                .expect("D130 local detach must keep the exact resident page set stable");
            let detached = match resident.commit_address_space_detach(prepared_detach) {
                ResidentDetachOutcome::RequiresScrub(fact) => fact,
                ResidentDetachOutcome::RetainedSharedCandidate(_) => {
                    unreachable!("zero-reference D130 slice must reject retained-shared pages")
                }
            };
            assert_eq!(
                fact, detached,
                "D130 resident detach commit must preserve the exact prepared fact"
            );
            detached_page_count = detached_page_count
                .checked_add(1)
                .expect("D130 detached page count must stay bounded");
            detached_attachment_count = detached_attachment_count
                .checked_add(
                    u32::try_from(detached.detached_attachment_count())
                        .expect("D130 detached attachment capacity must fit u32"),
                )
                .expect("D130 detached attachment count must stay bounded");
            hash_detached_resident_fact(&mut detached_hasher, &reclaim, detached);
            cursor = Some(detached.page());
        }
        assert_eq!(
            detached_page_count, reclaim.unique_page_count,
            "D130 detached page count must equal the prepared unique-page count"
        );
        assert_eq!(
            detached_page_count, reclaim.scrub_page_count,
            "D130 zero-reference slice must queue every detached page for scrub"
        );
        assert_eq!(
            detached_attachment_count, reclaim.leaf_count,
            "D130 detached attachment count must equal the prepared leaf count"
        );
        let resident_detach_digest = *detached_hasher.finalize().as_bytes();
        assert_ne!(
            resident_detach_digest, [0; 32],
            "D130 detached resident digest must remain domain-separated and non-zero"
        );
        let scrubbed_digest = detached_scrubbed_seed_digest(
            &reclaim,
            target_harts,
            vm_leaf_digest,
            resident_detach_digest,
            detached_page_count,
            detached_attachment_count,
        );
        assert_ne!(
            scrubbed_digest, [0; 32],
            "D130 scrub progress seed must remain domain-separated and non-zero"
        );
        self.address_spaces[slot] = AddressSpaceSlot::DetachedAwaitingScrub {
            reclaim,
            target_harts,
            vm_leaf_digest,
            resident_detach_digest,
            detached_page_count,
            detached_attachment_count,
            next_scrub_page_slot: 0,
            scrubbed_page_count: 0,
            scrubbed_digest,
            remaining_scrub_page_count: detached_page_count,
            retained_page_count: 0,
        };
        Ok(())
    }

    fn reclaim_layout_for_vm_seed(
        &self,
        seed: &PreparedAddressSpaceReclaimVmSeed,
    ) -> Result<SealedLayout, KernelStatus> {
        let slot = self.locate_address_space(seed.address_space)?;
        let (asid, root, layout, owner, bound_exit) = match self.address_spaces[slot] {
            AddressSpaceSlot::DraftBound {
                asid,
                root,
                layout,
                process,
                ..
            }
            | AddressSpaceSlot::Frozen {
                asid,
                root,
                layout,
                process,
                ..
            } => (asid, root, layout, process, None),
            AddressSpaceSlot::TerminalRollback {
                asid,
                root,
                layout,
                process,
                exit,
                initial_reservations,
                ..
            } if initial_reservations
                .iter()
                .all(|reservation| matches!(reservation, InitialMappingReservation::Vacant)) =>
            {
                (asid, root, layout, process, Some(exit))
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        if asid != seed.asid
            || root != seed.root
            || owner != seed.process
            || bound_exit.is_some_and(|found| found != seed.exit)
            || initial_layout_seal_digest(&layout.seal) != seed.initial_layout_seal_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(layout)
    }

    fn preflight_reclaim_address_space<R: ResidentPageLifecycle>(
        &self,
        space: AddressSpaceId,
        resident_lifecycle: &R,
    ) -> Result<(), KernelStatus> {
        // DeviceReserved/Prepared/DeviceLive/DeviceClosing/Released 任一 projection
        // 都是尚未由 SYSTEM MM 完成观察确认的外部事务。尤其 DeviceClosing/Released
        // 已无 PTE，不能依赖页表遍历发现。
        if self
            .runtime_mappings
            .iter()
            .filter_map(|slot| slot.reservation())
            .any(|record| record.touches_space(space))
        {
            return Err(KernelStatus::OperationDenied);
        }
        let slot = self.locate_address_space(space)?;
        let (asid, root, layout, exact_initial, terminal_reservations) =
            match self.address_spaces[slot] {
                AddressSpaceSlot::DraftBound {
                    asid, root, layout, ..
                } => (asid, root, layout, true, None),
                AddressSpaceSlot::Frozen {
                    asid, root, layout, ..
                } => (asid, root, layout, false, None),
                AddressSpaceSlot::TerminalRollback {
                    asid,
                    root,
                    layout,
                    initial_reservations,
                    ..
                } => (asid, root, layout, true, Some(initial_reservations)),
                _ => return Err(KernelStatus::StalePermit),
            };
        if let Some(reservations) = terminal_reservations {
            if layout.mappings.iter().any(Option::is_some)
                || reservations
                    .iter()
                    .any(|reservation| !matches!(reservation, InitialMappingReservation::Vacant))
                || self.vm.first_4k_leaf(root).map_err(vm_status)?.is_some()
            {
                return Err(KernelStatus::OperationDenied);
            }
        }
        if exact_initial {
            verify_layout_pte_consistency(
                &self.vm,
                root,
                &layout.mappings,
                layout
                    .boot_import_window_open
                    .then_some(layout.seal.boot_import_window)
                    .flatten(),
            )?;
        } else {
            // Live 可以经正式 MM/fault protocol 增加派生 mapping，但不可让初始
            // sealed code/stack/startup/env 漂移。DownwardStack 在 reservation 内
            // 新增长的 leaf 也必须保持该 record 的 RW+NX；是否恰好等于 MM 的
            // 当前 committed frontier 由后续 KernelMappingView 接线证明。记录外
            // 动态 leaf 仍需 W^X 与 resident attachment，不能被 initial seal 冒充。
            for record in layout.mappings.iter().flatten() {
                self.verify_record_pages(root, record)?;
                let (low, high) = guard_ranges(record)?;
                if let Some((start, end)) = low {
                    self.check_guard_unmapped(root, start, end)?;
                }
                if let Some((start, end)) = high {
                    self.check_guard_unmapped(root, start, end)?;
                }
            }
            let mut drift = false;
            self.vm
                .for_each_4k_leaf(root, &mut |va, perms| {
                    if perms.write && perms.execute {
                        drift = true;
                    }
                    for record in layout.mappings.iter().flatten() {
                        let end = record
                            .base
                            .checked_add(record.size)
                            .ok_or(vm::VmError::Corrupt)?;
                        if va >= record.base && va < end {
                            if perms
                                != (vm::PagePerms {
                                    read: record.read,
                                    write: record.write,
                                    execute: record.execute,
                                })
                            {
                                drift = true;
                            }
                            break;
                        }
                    }
                    Ok(())
                })
                .map_err(vm_status)?;
            if drift {
                return Err(KernelStatus::OperationDenied);
            }
        }
        let mut release_error = None;
        self.vm
            .for_each_4k_leaf_resident(root, &mut |va, _, resident| {
                if release_error.is_none() {
                    release_error = resident_lifecycle
                        .preflight_release(ResidentReleaseSite {
                            page: resident,
                            address_space: space,
                            gva: va,
                        })
                        .err();
                }
                Ok(())
            })
            .map_err(vm_status)?;
        if let Some(error) = release_error {
            return Err(error);
        }
        self.vm.preflight_release_asid(asid).map_err(vm_status)
    }

    fn locate_launch_authority(&self, authority: ObjectRef) -> Result<usize, KernelStatus> {
        locate_kind(authority, HandleType::LaunchAuthority, AUTHORITIES)?;
        let slot = authority.slot as usize;
        match self.authorities[slot] {
            LaunchAuthoritySlot::Vacant { next_generation: 1 } => Err(KernelStatus::InvalidHandle),
            LaunchAuthoritySlot::Vacant { .. } | LaunchAuthoritySlot::Retired => {
                Err(KernelStatus::StaleHandle)
            }
            LaunchAuthoritySlot::Occupied { generation, .. }
                if generation == authority.generation =>
            {
                Ok(slot)
            }
            _ => Err(KernelStatus::StaleHandle),
        }
    }

    fn locate_address_space(&self, space: AddressSpaceId) -> Result<usize, KernelStatus> {
        if space.slot as usize >= ADDRESS_SPACES {
            return Err(KernelStatus::InvalidHandle);
        }
        let slot = space.slot as usize;
        match self.address_spaces[slot] {
            AddressSpaceSlot::Vacant { next_generation: 1 }
            | AddressSpaceSlot::Reclaimed { next_generation: 1 } => {
                Err(KernelStatus::InvalidHandle)
            }
            AddressSpaceSlot::Vacant { .. }
            | AddressSpaceSlot::Reclaimed { .. }
            | AddressSpaceSlot::Retired => Err(KernelStatus::StaleHandle),
            AddressSpaceSlot::Building { generation, .. }
            | AddressSpaceSlot::InitialLayoutSealed { generation, .. }
            | AddressSpaceSlot::DraftBound { generation, .. }
            | AddressSpaceSlot::Live { generation, .. }
            | AddressSpaceSlot::Frozen { generation, .. }
            | AddressSpaceSlot::TerminalRollback { generation, .. }
                if generation == space.generation =>
            {
                Ok(slot)
            }
            AddressSpaceSlot::DetachPrepared { reclaim }
            | AddressSpaceSlot::DetachedAwaitingScrub { reclaim, .. }
                if reclaim.address_space == space =>
            {
                Ok(slot)
            }
            _ => Err(KernelStatus::StaleHandle),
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
        locate_kind(permit, HandleType::StartPermit, PERMITS)?;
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

fn object_revocation_authority(object: ObjectRef) -> Result<u64, KernelStatus> {
    RawHandle::new(object.slot, object.generation, object.kind)
        .map(RawHandle::raw)
        .ok_or(KernelStatus::ResourceExhausted)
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

/// StartPrepare 11-word descriptor 解码（wire §4.3）。只做无副作用解释；
/// authority/ABI/class/布局核对由 `start_prepare` 继续完成。
pub fn parse_start_prepare_words(words: &[u64]) -> Result<StartPrepareDescriptor, KernelStatus> {
    if words.len() != 11 {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let package_instance =
        PackageInstanceId::new(words[0]).ok_or(KernelStatus::InvalidDescriptor)?;
    let launch_operation =
        LaunchOperationId::new(words[1]).ok_or(KernelStatus::InvalidDescriptor)?;
    let assembly_revision =
        AssemblyRevision::new(words[2]).ok_or(KernelStatus::InvalidDescriptor)?;
    let abi_revision = (words[3] & 0xffff_ffff) as u32;
    let execution_class =
        ExecutionClass::from_raw((words[3] >> 32) as u32).ok_or(KernelStatus::InvalidDescriptor)?;
    let entry = MappingId::new(words[4]).ok_or(KernelStatus::InvalidDescriptor)?;
    let entry_offset = words[5];
    let stack = MappingId::new(words[6]).ok_or(KernelStatus::InvalidDescriptor)?;
    let initial_sp_offset = words[7];
    let (tls, tls_offset) = if words[8] == 0 {
        // 无 TLS 时 tls_offset 必须为 0。
        if words[9] != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        (None, 0)
    } else {
        (
            Some(MappingId::new(words[8]).ok_or(KernelStatus::InvalidDescriptor)?),
            words[9],
        )
    };
    if words[10] != 0 {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(StartPrepareDescriptor {
        package_instance,
        launch_operation,
        assembly_revision,
        abi_revision,
        execution_class,
        entry,
        entry_offset,
        stack,
        initial_sp_offset,
        tls,
        tls_offset,
    })
}

/// 按 record id（u64 身份空间）查布局 record。
fn layout_record<'a>(layout: &'a SealedLayout, id: u64) -> Option<&'a MappingRecord> {
    layout
        .mappings
        .iter()
        .flatten()
        .find(|record| record.id.raw() == id)
}

/// vm primitive 结构化错误 -> 机制层 `KernelStatus` 词汇。
fn vm_status(error: vm::VmError) -> KernelStatus {
    match error {
        vm::VmError::PoolExhausted
        | vm::VmError::AttachmentExhausted
        | vm::VmError::AsidExhausted => KernelStatus::ResourceExhausted,
        vm::VmError::WxForbidden
        | vm::VmError::LeafOwnerMismatch
        | vm::VmError::AddressSpaceActive => KernelStatus::OperationDenied,
        vm::VmError::HartDomainUninitialized => KernelStatus::ProviderDead,
        vm::VmError::StaleTable => KernelStatus::StaleHandle,
        vm::VmError::Overflow
        | vm::VmError::MalformedRange
        | vm::VmError::NonCanonical
        | vm::VmError::InvalidPerms
        | vm::VmError::AlreadyMapped
        | vm::VmError::NotMapped
        | vm::VmError::InvalidResidentPage
        | vm::VmError::InvalidHart
        | vm::VmError::LeafAttached
        | vm::VmError::HugeLeaf
        | vm::VmError::Corrupt => KernelStatus::InvalidDescriptor,
    }
}

/// record 的低/高地址 guard（4KiB 对齐、checked、与 mapping 位于同一
/// canonical half；0 = 该侧无 guard）。guard 一经建立永久不可映射。
type GuardRanges = (Option<(u64, u64)>, Option<(u64, u64)>);

fn validate_new_mapping_record<'a>(
    record: &MappingRecord,
    layout_generation: u32,
    existing: impl Iterator<Item = &'a MappingRecord>,
) -> Result<(u64, u64), KernelStatus> {
    if record.generation != layout_generation
        || record.id.raw() >= ORDINARY_MAPPING_ID_LIMIT_EXCLUSIVE
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if record.write && record.execute {
        return Err(KernelStatus::OperationDenied);
    }
    if record.execute && !record.content_sealed {
        return Err(KernelStatus::OperationDenied);
    }
    if record.alignment != 0
        && (!record.alignment.is_power_of_two() || record.base % record.alignment != 0)
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    vm::validate_page_range(record.base, record.size).map_err(vm_status)?;
    validate_mapping_object_binding(record)?;
    let guards = guard_ranges(record)?;
    let initial_range = initial_mapped_range(record)?;
    let range = (record.base, record.base + record.size);
    let protected = (
        guards.0.map_or(range.0, |guard| guard.0),
        guards.1.map_or(range.1, |guard| guard.1),
    );
    for other in existing {
        if other.id == record.id {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let other_guards = guard_ranges(other)?;
        let other_range = (other.base, other.base + other.size);
        let other_protected = (
            other_guards.0.map_or(other_range.0, |guard| guard.0),
            other_guards.1.map_or(other_range.1, |guard| guard.1),
        );
        if range_overlaps(protected, other_protected) {
            return Err(KernelStatus::OperationDenied);
        }
    }
    Ok(initial_range)
}

/// seal 时必须真实存在的页区间。DownwardStack 的 reserved-but-uncommitted
/// 低地址部分不建立 PTE；CustodyLatent 不属于初始布局，必须在这里拒绝。
fn initial_mapped_range(record: &MappingRecord) -> Result<(u64, u64), KernelStatus> {
    let end = record
        .base
        .checked_add(record.size)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    match record.population {
        MappingPopulation::FullyMapped => Ok((record.base, end)),
        MappingPopulation::DownwardStack { committed_size } => {
            if committed_size == 0
                || committed_size % vm::PAGE_SIZE != 0
                || committed_size > record.size
                || !record.read
                || !record.write
                || record.execute
                || record.content_sealed
                || record.guard_low_size < vm::PAGE_SIZE
                || record.guard_high_size < vm::PAGE_SIZE
                || record.binding.kind != MappingObjectKind::Stack
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            Ok((end - committed_size, end))
        }
        MappingPopulation::CustodyLatent => Err(KernelStatus::InvalidDescriptor),
    }
}

fn validate_mapping_object_binding(record: &MappingRecord) -> Result<(), KernelStatus> {
    let object_pages = record.size / vm::PAGE_SIZE;
    if record.binding.object.generation == 0
        || record
            .binding
            .object_page_base
            .checked_add(object_pages)
            .is_none()
        || record.charge_owner.workspace != record.binding.workspace
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if record.binding.security_class == MemorySecurityClass::SystemSecret
        && (!matches!(
            record.binding.kind,
            MappingObjectKind::Anonymous | MappingObjectKind::Stack
        ) || record.binding.share != PageShareMode::Private
            || !record.read
            || !record.write
            || record.execute
            || record.content_sealed)
    {
        return Err(KernelStatus::OperationDenied);
    }
    if matches!(
        record.binding.kind,
        MappingObjectKind::Anonymous | MappingObjectKind::Stack
    ) && record.binding.share != PageShareMode::Private
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if record.binding.share == PageShareMode::ReadBorrowed && record.write {
        return Err(KernelStatus::OperationDenied);
    }
    if record.content_sealed
        && (record.binding.kind != MappingObjectKind::SealedPackage || record.write)
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if record.execute
        && (record.binding.kind != MappingObjectKind::SealedPackage || !record.content_sealed)
    {
        return Err(KernelStatus::OperationDenied);
    }
    if record.binding.kind == MappingObjectKind::Stack {
        match record.population {
            MappingPopulation::DownwardStack { .. } => {}
            MappingPopulation::FullyMapped
                if record.read
                    && record.write
                    && !record.execute
                    && !record.content_sealed
                    && record.guard_low_size >= vm::PAGE_SIZE
                    && record.guard_high_size >= vm::PAGE_SIZE => {}
            MappingPopulation::CustodyLatent => return Err(KernelStatus::InvalidDescriptor),
            _ => return Err(KernelStatus::InvalidDescriptor),
        }
    }
    Ok(())
}

fn guard_ranges(record: &MappingRecord) -> Result<GuardRanges, KernelStatus> {
    if record.guard_low_size % vm::PAGE_SIZE != 0 || record.guard_high_size % vm::PAGE_SIZE != 0 {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let mapping_end = record
        .base
        .checked_add(record.size)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    let low = if record.guard_low_size == 0 {
        None
    } else {
        let start = record
            .base
            .checked_sub(record.guard_low_size)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if !vm::same_canonical_half(start, record.base) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Some((start, record.base))
    };
    let high = if record.guard_high_size == 0 {
        None
    } else {
        let end = mapping_end
            .checked_add(record.guard_high_size)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if end == 0 || !vm::same_canonical_half(mapping_end - 1, end - 1) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Some((mapping_end, end))
    };
    Ok((low, high))
}

fn validate_boot_import_window_range(
    gva: u64,
    mapped_bytes: u64,
    mappings: &[Option<MappingRecord>; MAX_LAYOUT_MAPPINGS],
) -> Result<(), KernelStatus> {
    if gva & (vm::PAGE_SIZE - 1) != 0
        || mapped_bytes == 0
        || mapped_bytes & (vm::PAGE_SIZE - 1) != 0
        || !vm::is_canonical_va(gva)
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let end = gva
        .checked_add(mapped_bytes)
        .filter(|end| vm::is_canonical_va(end.saturating_sub(1)))
        .ok_or(KernelStatus::InvalidDescriptor)?;
    for record in mappings.iter().flatten() {
        let record_end = record
            .base
            .checked_add(record.size)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let (low, high) = guard_ranges(record)?;
        if range_overlaps((gva, end), (record.base, record_end))
            || low.is_some_and(|guard| range_overlaps((gva, end), guard))
            || high.is_some_and(|guard| range_overlaps((gva, end), guard))
        {
            return Err(KernelStatus::OperationDenied);
        }
    }
    Ok(())
}

/// 半开区间相交判定。
fn range_overlaps(a: (u64, u64), b: (u64, u64)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

fn begin_bulk_resident_set_digest(
    buffer: ObjectRef,
    invocation: ObjectRef,
    operation_sequence: u64,
    binding: BulkBufferBinding,
    mode: PageShareMode,
    page_count: u32,
) -> blake3::Hasher {
    let mut digest = blake3::Hasher::new();
    digest.update(b"ScriptOS Bulk Resident Set v1\0");
    digest.update(&buffer.slot.to_le_bytes());
    digest.update(&buffer.generation.to_le_bytes());
    digest.update(&invocation.slot.to_le_bytes());
    digest.update(&invocation.generation.to_le_bytes());
    digest.update(&operation_sequence.to_le_bytes());
    digest.update(&binding.generation().raw().to_le_bytes());
    digest.update(&binding.request_id().to_le_bytes());
    digest.update(&binding.profile_key().raw().to_le_bytes());
    digest.update(&binding.grant_deadline().ticks.to_le_bytes());
    digest.update(&binding.grant_deadline().clock_epoch.to_le_bytes());
    digest.update(&binding.provider_reservation().raw().to_le_bytes());
    digest.update(&binding.owner_space().slot.to_le_bytes());
    digest.update(&binding.owner_space().generation.to_le_bytes());
    digest.update(&binding.provider_space().slot.to_le_bytes());
    digest.update(&binding.provider_space().generation.to_le_bytes());
    digest.update(&binding.owner_mapping().id.raw().to_le_bytes());
    digest.update(&binding.owner_mapping().generation.to_le_bytes());
    digest.update(&binding.provider_mapping().id.raw().to_le_bytes());
    digest.update(&binding.provider_mapping().generation.to_le_bytes());
    digest.update(&[mode as u8]);
    digest.update(&page_count.to_le_bytes());
    digest
}

/// record 在 seal 时实际 population 的全部 4KiB 页基址（调用方保证 record
/// 已通过 initial_mapped_range/validate_page_range）。
fn record_pages(record: &MappingRecord) -> impl Iterator<Item = u64> + '_ {
    let (start, end) = initial_mapped_range(record)
        .expect("stored MappingRecord has a validated initial population");
    (start..end).step_by(vm::PAGE_SIZE as usize)
}

/// InitialLayoutSeal 的 canonical MappingSet digest。数组槽位只是 bounded
/// 实现细节，不能进入身份：record 按 MappingId 升序编码，并显式提交数量与
/// initial population。kernel 在 seal 时自行重算，拒绝让调用服务自报一个与
/// 已安装记录不一致的审计事实。
fn layout_mapping_digest(mappings: &[Option<MappingRecord>; MAX_LAYOUT_MAPPINGS]) -> [u8; 32] {
    let mut ordered = [None; MAX_LAYOUT_MAPPINGS];
    let mut count = 0usize;
    for record in mappings.iter().flatten().copied() {
        let mut insert = count;
        while insert > 0
            && ordered[insert - 1]
                .is_some_and(|previous: MappingRecord| previous.id.raw() > record.id.raw())
        {
            ordered[insert] = ordered[insert - 1];
            insert -= 1;
        }
        ordered[insert] = Some(record);
        count += 1;
    }

    let mut hasher = blake3::Hasher::new();
    // v6 额外绑定封闭的内存安全类别；旧 schema 不可混用。
    hasher.update(b"ScriptOS LayoutMappingSet v6\0");
    hasher.update(&(count as u32).to_le_bytes());
    for record in ordered[..count].iter().flatten() {
        hasher.update(&record.id.raw().to_le_bytes());
        hasher.update(&record.generation.to_le_bytes());
        hasher.update(&record.binding.object.slot.to_le_bytes());
        hasher.update(&record.binding.object.generation.to_le_bytes());
        hasher.update(&record.binding.object_page_base.to_le_bytes());
        hasher.update(&[record.binding.kind as u8, record.binding.share as u8]);
        hasher.update(&[record.binding.security_class.raw()]);
        hasher.update(&record.binding.security_scope.raw().to_le_bytes());
        hasher.update(&record.binding.workspace.raw().to_le_bytes());
        match record.charge_owner.subject {
            ExecutionSubject::User(user) => {
                hasher.update(&[0]);
                hasher.update(&user.raw().to_le_bytes());
                hasher.update(&0u64.to_le_bytes());
            }
            ExecutionSubject::BootRoot { generation, role } => {
                hasher.update(&[1]);
                hasher.update(&generation.raw().to_le_bytes());
                hasher.update(&role.raw().to_le_bytes());
            }
        }
        hasher.update(&record.charge_owner.workspace.raw().to_le_bytes());
        hasher.update(&record.charge_owner.package_instance.raw().to_le_bytes());
        hasher.update(&[
            record.read as u8,
            record.write as u8,
            record.execute as u8,
            record.content_sealed as u8,
        ]);
        hasher.update(&record.base.to_le_bytes());
        hasher.update(&record.size.to_le_bytes());
        match record.population {
            MappingPopulation::FullyMapped => {
                hasher.update(&[0]);
                hasher.update(&0u64.to_le_bytes());
            }
            MappingPopulation::DownwardStack { committed_size } => {
                hasher.update(&[1]);
                hasher.update(&committed_size.to_le_bytes());
            }
            MappingPopulation::CustodyLatent => {
                hasher.update(&[2]);
                hasher.update(&0u64.to_le_bytes());
            }
        }
        hasher.update(&record.alignment.to_le_bytes());
        hasher.update(&record.guard_low_size.to_le_bytes());
        hasher.update(&record.guard_high_size.to_le_bytes());
    }
    *hasher.finalize().as_bytes()
}

/// StartFact/StartPermit 使用的完整 InitialLayoutSeal digest。它与
/// MappingSetDigest 分层：前者绑定 launch/assembly/pager mode/startup/env/entropy 等
/// seal 事实，后者只绑定 canonical records。v5 进一步独立绑定 SYSTEM MM 的
/// boot import transport projection；后续增加 NativeLoadPlanDigest 时仍须推进域版本。
fn initial_layout_seal_digest(seal: &InitialLayoutSeal) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS InitialLayoutSeal v5\0");
    hasher.update(&seal.generation.to_le_bytes());
    hasher.update(&seal.launch_operation.raw().to_le_bytes());
    hasher.update(&seal.assembly_revision.raw().to_le_bytes());
    hasher.update(&seal.mapping_set_digest);
    match seal.pager {
        InitialPagerMode::BootWired { generation, role } => {
            hasher.update(&[0]);
            hasher.update(&generation.raw().to_le_bytes());
            hasher.update(&role.raw().to_le_bytes());
        }
        InitialPagerMode::ServicePager(pager) => {
            hasher.update(&[1]);
            hasher.update(&pager.address_space.slot.to_le_bytes());
            hasher.update(&pager.address_space.generation.to_le_bytes());
            hasher.update(&(pager.endpoint.kind as u16).to_le_bytes());
            hasher.update(&pager.endpoint.slot.to_le_bytes());
            hasher.update(&pager.endpoint.generation.to_le_bytes());
            hasher.update(&(pager.pager.kind as u16).to_le_bytes());
            hasher.update(&pager.pager.slot.to_le_bytes());
            hasher.update(&pager.pager.generation.to_le_bytes());
            hasher.update(&pager.epoch.raw().to_le_bytes());
            hasher.update(&pager.budget.per_thread.to_le_bytes());
            hasher.update(&pager.budget.per_address_space.to_le_bytes());
        }
    }
    hasher.update(&seal.startup_abi_revision.to_le_bytes());
    hasher.update(&seal.startup_mapping.map_or(0, MappingId::raw).to_le_bytes());
    hasher.update(&seal.startup_data_offset.to_le_bytes());
    hasher.update(&seal.startup_data_bytes.to_le_bytes());
    hasher.update(&seal.env_mapping.map_or(0, MappingId::raw).to_le_bytes());
    match seal.boot_import_window {
        None => {
            hasher.update(&[0]);
        }
        Some(window) => {
            hasher.update(&[1]);
            hasher.update(&window.generation.raw().to_le_bytes());
            hasher.update(&window.role.raw().to_le_bytes());
            hasher.update(&window.gva.to_le_bytes());
            hasher.update(&window.exact_bytes.to_le_bytes());
            hasher.update(&window.schema_revision.to_le_bytes());
            hasher.update(&window.source_lease_epoch.to_le_bytes());
            hasher.update(&window.source_seal_epoch.to_le_bytes());
            hasher.update(&window.transfer_digest);
        }
    };
    hasher.update(&seal.layout_window_start.to_le_bytes());
    hasher.update(&seal.layout_window_end.to_le_bytes());
    hasher.update(&seal.layout_generation.to_le_bytes());
    hasher.update(&seal.entropy_quality.to_le_bytes());
    *hasher.finalize().as_bytes()
}

/// Kernel-private recomputation used by the boot materialization receipt bridge. This exposes no
/// sealing authority; it only lets the composite reject drift between its journaled seal and the
/// lifecycle digest algorithm that originally accepted it.
pub(crate) fn initial_layout_seal_digest_for_authority(seal: &InitialLayoutSeal) -> [u8; 32] {
    initial_layout_seal_digest(seal)
}

fn begin_prepared_address_space_reclaim_vm_seed_digest(
    process: ObjectRef,
    exit: ExitOperationId,
    lifecycle_epoch: LifecycleEpoch,
    address_space: AddressSpaceId,
    asid: u16,
    initial_layout_seal_digest: [u8; 32],
) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS PreparedAddressSpaceReclaimVmSeed v1\0");
    hasher.update(&(process.kind as u16).to_le_bytes());
    hasher.update(&process.slot.to_le_bytes());
    hasher.update(&process.generation.to_le_bytes());
    hasher.update(&exit.raw().to_le_bytes());
    hasher.update(&lifecycle_epoch.raw().to_le_bytes());
    hasher.update(&address_space.slot.to_le_bytes());
    hasher.update(&address_space.generation.to_le_bytes());
    hasher.update(&asid.to_le_bytes());
    hasher.update(&initial_layout_seal_digest);
    hasher
}

fn reclaim_mapping_for_gva(layout: &SealedLayout, gva: u64) -> Result<MappingRecord, KernelStatus> {
    let mut found = None;
    for record in layout.mappings.iter().flatten().copied() {
        let end = record
            .base
            .checked_add(record.size)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if gva >= record.base && gva < end {
            if found.is_some() || record.generation != layout.seal.layout_generation {
                return Err(KernelStatus::OperationDenied);
            }
            found = Some(record);
        }
    }
    found.ok_or(KernelStatus::OperationDenied)
}

const fn mapping_page_perms(record: &MappingRecord) -> vm::PagePerms {
    vm::PagePerms {
        read: record.read,
        write: record.write,
        execute: record.execute,
    }
}

fn begin_reclaim_leaf_set_digest(seed: &PreparedAddressSpaceReclaimVmSeed) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS AddressSpaceReclaimLeafSet v2\0");
    hash_reclaim_seed_identity(&mut hasher, seed);
    hasher
}

fn begin_reclaim_resident_set_digest(seed: &PreparedAddressSpaceReclaimVmSeed) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS AddressSpaceReclaimResidentSet v2\0");
    hash_reclaim_seed_identity(&mut hasher, seed);
    hasher
}

fn hash_reclaim_seed_identity(
    hasher: &mut blake3::Hasher,
    seed: &PreparedAddressSpaceReclaimVmSeed,
) {
    hasher.update(&(seed.process.kind as u16).to_le_bytes());
    hasher.update(&seed.process.slot.to_le_bytes());
    hasher.update(&seed.process.generation.to_le_bytes());
    hasher.update(&seed.exit.raw().to_le_bytes());
    hasher.update(&seed.lifecycle_epoch.raw().to_le_bytes());
    hasher.update(&seed.address_space.slot.to_le_bytes());
    hasher.update(&seed.address_space.generation.to_le_bytes());
    hasher.update(&seed.asid.to_le_bytes());
    hasher.update(&seed.initial_layout_seal_digest);
    hasher.update(&seed.resident_vm_leaf_digest);
    hasher.update(&seed.resident_vm_leaf_count.to_le_bytes());
}

fn hash_reclaim_leaf(
    hasher: &mut blake3::Hasher,
    gva: u64,
    perms: vm::PagePerms,
    record: MappingRecord,
    observation: ResidentReclaimPageObservation,
) {
    hasher.update(&gva.to_le_bytes());
    hasher.update(&[perms.read as u8, perms.write as u8, perms.execute as u8]);
    hash_mapping_record_identity(hasher, record);
    hash_reclaim_page_observation(hasher, observation);
}

fn hash_reclaim_attachment(
    hasher: &mut blake3::Hasher,
    attachment: ResidentReclaimAttachmentObservation,
) {
    hasher.update(&attachment.page.slot_for_authority().to_le_bytes());
    hasher.update(&attachment.page.generation_for_authority().to_le_bytes());
    hasher.update(&attachment.address_space.slot.to_le_bytes());
    hasher.update(&attachment.address_space.generation.to_le_bytes());
    hasher.update(&attachment.mapping.raw().to_le_bytes());
    hasher.update(&attachment.mapping_epoch.to_le_bytes());
    hasher.update(&attachment.gva.to_le_bytes());
    hash_charge_owner(hasher, attachment.charge_owner);
}

fn hash_reclaim_page(hasher: &mut blake3::Hasher, observation: ResidentReclaimPageObservation) {
    hasher.update(b"page\0");
    hash_reclaim_page_observation(hasher, observation);
}

fn hash_reclaim_page_observation(
    hasher: &mut blake3::Hasher,
    observation: ResidentReclaimPageObservation,
) {
    hasher.update(&observation.page.slot_for_authority().to_le_bytes());
    hasher.update(&observation.page.generation_for_authority().to_le_bytes());
    hasher.update(&observation.object.slot.to_le_bytes());
    hasher.update(&observation.object.generation.to_le_bytes());
    hasher.update(&observation.object_page_index.to_le_bytes());
    hasher.update(
        &observation
            .resolved
            .resident_id()
            .slot_for_authority()
            .to_le_bytes(),
    );
    hasher.update(
        &observation
            .resolved
            .resident_id()
            .generation_for_authority()
            .to_le_bytes(),
    );
    hasher.update(&observation.resolved.gpa_for_authority().to_le_bytes());
    hasher.update(&observation.backing_operation.to_le_bytes());
    hasher.update(&observation.hivebase_workspace.packed().to_le_bytes());
    match observation.boot_identity {
        None => {
            hasher.update(&[0]);
        }
        Some(identity) => {
            hasher.update(&[1]);
            hasher.update(&identity.generation().raw().to_le_bytes());
            hasher.update(&identity.source_lease_epoch().to_le_bytes());
            hasher.update(&identity.root_index().to_le_bytes());
            hasher.update(&identity.mapping_index().to_le_bytes());
            hasher.update(&identity.page_index().to_le_bytes());
        }
    }
    hasher.update(&observation.content_operation.to_le_bytes());
    hasher.update(&observation.content_digest);
    hasher.update(&observation.seal_epoch.to_le_bytes());
    hasher.update(&[observation.share as u8]);
    hasher.update(&[observation.security_class.raw()]);
    hasher.update(&observation.security_scope.raw().to_le_bytes());
    hasher.update(&observation.workspace.raw().to_le_bytes());
    hasher.update(&[observation.source as u8]);
    hasher.update(&[match observation.disposition {
        ResidentDetachDispositionKind::RequiresScrub => 0,
        ResidentDetachDispositionKind::RetainedSharedCandidate => 1,
    }]);
    hasher.update(&observation.detached_attachment_count.to_le_bytes());
    hasher.update(&observation.remaining_attachment_count.to_le_bytes());
}

fn hash_mapping_record_identity(hasher: &mut blake3::Hasher, record: MappingRecord) {
    hasher.update(&record.id.raw().to_le_bytes());
    hasher.update(&record.generation.to_le_bytes());
    hasher.update(&record.binding.object.slot.to_le_bytes());
    hasher.update(&record.binding.object.generation.to_le_bytes());
    hasher.update(&record.binding.object_page_base.to_le_bytes());
    hasher.update(&[record.binding.kind as u8, record.binding.share as u8]);
    hasher.update(&[record.binding.security_class.raw()]);
    hasher.update(&record.binding.security_scope.raw().to_le_bytes());
    hasher.update(&record.binding.workspace.raw().to_le_bytes());
    hash_charge_owner(hasher, record.charge_owner);
}

fn hash_charge_owner(hasher: &mut blake3::Hasher, owner: ChargeOwner) {
    match owner.subject {
        ExecutionSubject::User(user) => {
            hasher.update(&[0]);
            hasher.update(&user.raw().to_le_bytes());
        }
        ExecutionSubject::BootRoot { generation, role } => {
            hasher.update(&[1]);
            hasher.update(&generation.raw().to_le_bytes());
            hasher.update(&role.raw().to_le_bytes());
        }
    }
    hasher.update(&owner.workspace.raw().to_le_bytes());
    hasher.update(&owner.package_instance.raw().to_le_bytes());
}

fn reclaim_page_set_digest(
    seed: &PreparedAddressSpaceReclaimVmSeed,
    leaf_set_digest: [u8; 32],
    resident_set_digest: [u8; 32],
    leaf_count: u32,
    unique_page_count: u32,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS AddressSpaceReclaimPageSet v1\0");
    hash_reclaim_seed_identity(&mut hasher, seed);
    hasher.update(&leaf_set_digest);
    hasher.update(&resident_set_digest);
    hasher.update(&leaf_count.to_le_bytes());
    hasher.update(&unique_page_count.to_le_bytes());
    *hasher.finalize().as_bytes()
}

fn reclaim_prepare_digest(
    seed: &PreparedAddressSpaceReclaimVmSeed,
    root_gpa: usize,
    page_set_digest: [u8; 32],
    leaf_count: u32,
    unique_page_count: u32,
    scrub_page_count: u32,
    retained_page_count: u32,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS PreparedAddressSpaceReclaim v1\0");
    hash_reclaim_seed_identity(&mut hasher, seed);
    hasher.update(&(root_gpa as u64).to_le_bytes());
    hasher.update(&page_set_digest);
    hasher.update(&leaf_count.to_le_bytes());
    hasher.update(&unique_page_count.to_le_bytes());
    hasher.update(&scrub_page_count.to_le_bytes());
    hasher.update(&retained_page_count.to_le_bytes());
    *hasher.finalize().as_bytes()
}

fn hash_reclaim_identity(hasher: &mut blake3::Hasher, reclaim: &AddressSpaceReclaimIdentity) {
    assert_eq!(reclaim.teardown_key.process(), reclaim.process);
    assert_eq!(reclaim.teardown_key.exit_operation(), reclaim.exit);
    assert_eq!(
        reclaim.teardown_key.lifecycle_epoch(),
        reclaim.lifecycle_epoch
    );
    assert_eq!(reclaim.teardown_key.address_space(), reclaim.address_space);
    hasher.update(&reclaim.address_space.slot.to_le_bytes());
    hasher.update(&reclaim.address_space.generation.to_le_bytes());
    hasher.update(&reclaim.asid.to_le_bytes());
    hasher.update(&reclaim.root.slot_for_authority().to_le_bytes());
    hasher.update(&reclaim.root.generation_for_authority().to_le_bytes());
    hasher.update(&reclaim.root_gpa.to_le_bytes());
    hasher.update(&(reclaim.process.kind as u16).to_le_bytes());
    hasher.update(&reclaim.process.slot.to_le_bytes());
    hasher.update(&reclaim.process.generation.to_le_bytes());
    hasher.update(&reclaim.exit.raw().to_le_bytes());
    hasher.update(&reclaim.lifecycle_epoch.raw().to_le_bytes());
    hasher.update(&reclaim.initial_layout_seal_digest);
    hasher.update(&reclaim.page_set_digest);
    hasher.update(&reclaim.prepare_digest);
    hasher.update(&reclaim.leaf_count.to_le_bytes());
    hasher.update(&reclaim.unique_page_count.to_le_bytes());
    hasher.update(&reclaim.scrub_page_count.to_le_bytes());
}

fn begin_detached_resident_digest(reclaim: &AddressSpaceReclaimIdentity) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS AddressSpaceDetachedResidentSet v2\0");
    hash_reclaim_identity(&mut hasher, reclaim);
    hasher
}

fn detached_scrubbed_seed_digest(
    reclaim: &AddressSpaceReclaimIdentity,
    target_harts: u64,
    vm_leaf_digest: [u8; 32],
    resident_detach_digest: [u8; 32],
    detached_page_count: u32,
    detached_attachment_count: u32,
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS AddressSpaceDetachedScrubProgress v1\0");
    hash_reclaim_identity(&mut hasher, reclaim);
    hasher.update(&target_harts.to_le_bytes());
    hasher.update(&vm_leaf_digest);
    hasher.update(&resident_detach_digest);
    hasher.update(&detached_page_count.to_le_bytes());
    hasher.update(&detached_attachment_count.to_le_bytes());
    // Initial bounded scrub cursor/progress facts.
    hasher.update(&0u32.to_le_bytes());
    hasher.update(&0u32.to_le_bytes());
    hasher.update(&detached_page_count.to_le_bytes());
    hasher.update(&0u32.to_le_bytes());
    *hasher.finalize().as_bytes()
}

fn hash_detached_resident_fact<const ATTACHMENTS: usize>(
    hasher: &mut blake3::Hasher,
    reclaim: &AddressSpaceReclaimIdentity,
    fact: ResidentDetachFact<ATTACHMENTS>,
) {
    let teardown = fact.teardown_key();
    assert_eq!(
        teardown.process(),
        reclaim.process,
        "D130 detached resident fact must retain the exact Process"
    );
    assert_eq!(
        teardown.exit_operation(),
        reclaim.exit,
        "D130 detached resident fact must retain the exact ExitOperation"
    );
    assert_eq!(
        teardown.lifecycle_epoch(),
        reclaim.lifecycle_epoch,
        "D130 detached resident fact must retain the exact lifecycle epoch"
    );
    assert_eq!(
        teardown.address_space(),
        reclaim.address_space,
        "D130 detached resident fact must retain the exact AddressSpace"
    );
    let claims = fact.claims();
    assert_eq!(
        fact.disposition(),
        ResidentDetachDispositionKind::RequiresScrub,
        "D130 zero-reference detach digest must not admit a retained-shared page"
    );
    assert_eq!(
        fact.remaining_attachment_count(),
        0,
        "D130 zero-reference detach digest must bind a fully detached resident page"
    );
    hash_reclaim_page(
        hasher,
        ResidentReclaimPageObservation {
            page: fact.page(),
            object: claims.object,
            object_page_index: claims.object_page_index,
            resolved: fact.resolved(),
            backing_operation: fact.backing_operation(),
            hivebase_workspace: fact.hivebase_workspace(),
            boot_identity: fact.boot_identity(),
            content_operation: fact.content_operation(),
            content_digest: fact.content_digest(),
            seal_epoch: fact.seal_epoch(),
            share: claims.share,
            security_class: claims.security_class,
            security_scope: claims.security_scope,
            workspace: claims.workspace,
            source: claims.source,
            disposition: fact.disposition(),
            detached_attachment_count: u32::try_from(fact.detached_attachment_count())
                .expect("D130 detached attachment capacity must fit u32"),
            remaining_attachment_count: u32::try_from(fact.remaining_attachment_count())
                .expect("D130 remaining attachment capacity must fit u32"),
        },
    );
    for attachment in fact.detached_attachments().into_iter().flatten() {
        hash_reclaim_attachment(
            hasher,
            ResidentReclaimAttachmentObservation {
                page: fact.page(),
                address_space: attachment.address_space,
                mapping: attachment.mapping,
                mapping_epoch: attachment.mapping_epoch,
                gva: attachment.gva,
                charge_owner: attachment.charge_owner,
            },
        );
    }
}

/// 槽归还：generation 耗尽进 `Retired`，否则 `Reclaimed`（可再次 Building）。
fn recycle_slot(generation: u32) -> AddressSpaceSlot {
    if generation == u32::MAX {
        AddressSpaceSlot::Retired
    } else {
        AddressSpaceSlot::Reclaimed {
            next_generation: generation + 1,
        }
    }
}

/// 记录↔PTE 全量一致性核对（MM-1 invariant）：页树里每个 4KiB leaf 必须
/// 落在唯一 MappingRecord 的 initial population 内且 R/W/X 精确一致；
/// FullyMapped 的全部页、DownwardStack 的 InitialCommittedRange 全部页必须
/// 存在，reserved-but-uncommitted 与 guard 区间必须为空。任何漂移 =
/// 结构化错误，不做 best-effort 容忍。
fn verify_layout_pte_consistency<const VM_POOL: usize>(
    core: &vm::VmCore<VM_POOL>,
    root: vm::TableRef,
    mappings: &[Option<MappingRecord>; MAX_LAYOUT_MAPPINGS],
    boot_import_window: Option<BootImportWindowProjection>,
) -> Result<(), KernelStatus> {
    let mut covered = [0u64; MAX_LAYOUT_MAPPINGS];
    let mut covered_import_pages = 0u64;
    let import_range = boot_import_window
        .map(|window| {
            window
                .mapped_bytes()
                .and_then(|bytes| window.gva.checked_add(bytes).map(|end| (window.gva, end)))
                .ok_or(KernelStatus::InvalidDescriptor)
        })
        .transpose()?;
    let mut drift = false;
    let mut visit = |va: u64, perms: vm::PagePerms| -> Result<(), vm::VmError> {
        let mut found = false;
        for (index, item) in mappings.iter().enumerate() {
            let Some(record) = item else { continue };
            let Ok((initial_start, initial_end)) = initial_mapped_range(record) else {
                drift = true;
                continue;
            };
            if va >= initial_start && va < initial_end {
                found = true;
                covered[index] += 1;
                let expected = vm::PagePerms {
                    read: record.read,
                    write: record.write,
                    execute: record.execute,
                };
                if perms != expected {
                    drift = true;
                }
            }
        }
        if !found {
            if import_range.is_some_and(|(start, end)| va >= start && va < end) {
                covered_import_pages += 1;
                if perms
                    != (vm::PagePerms {
                        read: true,
                        write: false,
                        execute: false,
                    })
                {
                    drift = true;
                }
            } else {
                // semantic record 与 exact transport projection 之外的 leaf：漂移。
                drift = true;
            }
        }
        Ok(())
    };
    core.for_each_4k_leaf(root, &mut visit).map_err(vm_status)?;
    for (index, item) in mappings.iter().enumerate() {
        if let Some(record) = item {
            let (initial_start, initial_end) = initial_mapped_range(record)?;
            if covered[index] != (initial_end - initial_start) / vm::PAGE_SIZE {
                drift = true;
            }
        }
    }
    if let Some((start, end)) = import_range {
        if covered_import_pages != (end - start) / vm::PAGE_SIZE {
            drift = true;
        }
    }
    if drift {
        return Err(KernelStatus::OperationDenied);
    }
    // guard 区间必须保持空 PTE（永久不可映射）。
    for record in mappings.iter().flatten() {
        let (low, high) = guard_ranges(record)?;
        for guard in [low, high].into_iter().flatten() {
            for va in (guard.0..guard.1).step_by(vm::PAGE_SIZE as usize) {
                if core.query_perms(root, va).map_err(vm_status)?.is_some() {
                    return Err(KernelStatus::OperationDenied);
                }
            }
        }
    }
    Ok(())
}

/// entry/stack/TLS 引用是否属于该 AddressSpace 当前 mapping generation。
fn layout_belongs_to_generation(layout: &SealedLayout, id: u64) -> bool {
    layout_record(layout, id)
        .is_some_and(|record| record.generation == layout.seal.layout_generation)
}

fn validate_initial_startup_mappings(
    mappings: &[Option<MappingRecord>; MAX_LAYOUT_MAPPINGS],
    seal: &InitialLayoutSeal,
) -> Result<(), KernelStatus> {
    if seal.startup_abi_revision != STARTUP_ABI_REVISION
        || !(STARTUP_DATA_HEADER_BYTES as u32..=STARTUP_DATA_MAX_BYTES as u32)
            .contains(&seal.startup_data_bytes)
        || seal.startup_mapping.is_none()
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let startup_id = seal
        .startup_mapping
        .expect("checked non-empty StartupData mapping");
    let startup = mappings
        .iter()
        .flatten()
        .find(|record| record.id == startup_id)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    let startup_end = (seal.startup_data_offset as u64)
        .checked_add(seal.startup_data_bytes as u64)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    if startup.generation != seal.layout_generation
        || !startup.read
        || startup.write
        || startup.execute
        || !startup.content_sealed
        || !matches!(startup.population, MappingPopulation::FullyMapped)
        || seal.startup_data_offset as u64 >= startup.size
        || startup_end > startup.size
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if let Some(env_id) = seal.env_mapping {
        let env = mappings
            .iter()
            .flatten()
            .find(|record| record.id == env_id)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if env.id == startup.id
            || env.generation != seal.layout_generation
            || !env.read
            || env.write
            || env.execute
            || !env.content_sealed
            || !matches!(env.population, MappingPopulation::FullyMapped)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ValidatedInitialExecution {
    entry_va: u64,
    initial_sp: u64,
    tls_tp: Option<u64>,
    startup_data_va: u64,
    startup_data_bytes: u32,
    startup_abi_revision: u16,
}

/// StartCommit 的 seal/mapping/pager generation 重查与布局五查（wire §4.3）：
/// entry 位于获准 RX executable MappingRecord、SP 位于 exact RW+NX stack
/// InitialCommittedRange 且对齐、reserved-but-uncommitted/guard 未映射、code
/// 已 seal、整个 AddressSpace 无 W+X。
/// C2-A：记录校验通过后再对真实页表做 PTE 实查——记录与 PTE 不一致是结构化
/// 错误（invariant，不是 best-effort）。通过时返回初始执行状态（entry VA、初始 SP）。
impl<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
        const VM_POOL: usize,
    >
    StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        PUB,
        VM_POOL,
    >
{
    fn validate_layout_for_commit(
        &self,
        space_slot: usize,
        plan: &InitialThreadPlan,
        launch: LaunchOperationId,
    ) -> Result<ValidatedInitialExecution, KernelStatus> {
        // DraftBound 的 layout 与真实页表根（调用方已校验 owner == process；
        // 此处任何不一致 = StalePermit，进入 terminal abort）。
        let (layout, root) = match self.address_spaces[space_slot] {
            AddressSpaceSlot::DraftBound { layout, root, .. } => (layout, root),
            _ => return Err(KernelStatus::StalePermit),
        };
        self.validate_layout_snapshot(layout, root, plan, launch)
    }

    /// InitialLayoutSealed 与 DraftBound 共用的 exact seal/mapping/PTE 验证核心。
    /// 该函数只读；boot 整代 draft preflight 与普通 StartCommit 不能各自维护一套
    /// 逐渐漂移的布局解释。
    fn validate_layout_snapshot(
        &self,
        layout: SealedLayout,
        root: vm::TableRef,
        plan: &InitialThreadPlan,
        launch: LaunchOperationId,
    ) -> Result<ValidatedInitialExecution, KernelStatus> {
        // seal 重查：permit 快照必须与 bound AddressSpace 完全一致。
        if layout.seal.launch_operation != launch
            || layout.seal.generation != plan.layout_seal_generation
            || initial_layout_seal_digest(&layout.seal) != plan.layout_seal_digest
            || layout.seal.pager != plan.pager
        {
            return Err(KernelStatus::StalePermit);
        }
        validate_initial_startup_mappings(&layout.mappings, &layout.seal)?;
        // mapping generation 重查。
        if !layout_belongs_to_generation(&layout, plan.entry.raw())
            || !layout_belongs_to_generation(&layout, plan.stack.raw())
            || plan
                .tls
                .is_some_and(|id| !layout_belongs_to_generation(&layout, id.raw()))
        {
            return Err(KernelStatus::StalePermit);
        }
        // DraftBound 还未开放 runtime pager mutation，必须仍与 seal 时的 exact
        // initial population 完全一致。这样内部 bug/腐化不能在 seal 后向
        // reserved stack 偷塞 leaf，再借 StartCommit 发布成 Live。
        verify_layout_pte_consistency(
            &self.vm,
            root,
            &layout.mappings,
            layout
                .boot_import_window_open
                .then_some(layout.seal.boot_import_window)
                .flatten(),
        )?;
        // 整个 AddressSpace 无 W+X，且任何可执行 member（包括 /deps）均已 seal。
        if layout.mappings.iter().flatten().any(|record| {
            (record.write && record.execute) || (record.execute && !record.content_sealed)
        }) {
            return Err(KernelStatus::OperationDenied);
        }
        // entry 位于获准 RX executable MappingRecord 且 code 已 seal。
        let entry =
            layout_record(&layout, plan.entry.raw()).ok_or(KernelStatus::OperationDenied)?;
        if !entry.read || !entry.execute || !entry.content_sealed {
            return Err(KernelStatus::OperationDenied);
        }
        let Some(entry_va) = entry.base.checked_add(plan.entry_offset) else {
            return Err(KernelStatus::OperationDenied);
        };
        let Some(entry_end) = entry.base.checked_add(entry.size) else {
            return Err(KernelStatus::OperationDenied);
        };
        if entry_va < entry.base || entry_va >= entry_end {
            return Err(KernelStatus::OperationDenied);
        }
        // MappingRecord.alignment 约束的是区域 placement/base，不是段内 entry。
        // RISC-V Native ABI 在这里仅要求最低 16-bit instruction alignment；
        // 更窄的 ISA execution class 以后应扩展 InitialThreadPlan，而不能借用
        // segment placement alignment 猜测。
        if entry_va & 1 != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        // SP 位于 exact RW+NX stack InitialCommittedRange 且对齐。只落在
        // reservation 中不够：初始线程不能依赖尚未发生的栈增长 fault。
        let stack =
            layout_record(&layout, plan.stack.raw()).ok_or(KernelStatus::OperationDenied)?;
        if !stack.read || !stack.write || stack.execute {
            return Err(KernelStatus::OperationDenied);
        }
        let Some(sp) = stack.base.checked_add(plan.initial_sp_offset) else {
            return Err(KernelStatus::OperationDenied);
        };
        let (stack_initial_start, stack_initial_end) =
            initial_mapped_range(stack).map_err(|_| KernelStatus::OperationDenied)?;
        // RISC-V psABI 的初始栈对齐是 16 字节；stack mapping 自身仍由
        // address_space_map_with 校验其 placement alignment。两者不是同一概念。
        if sp < stack_initial_start || sp >= stack_initial_end || sp % 16 != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        // stack 两侧 guard 都不得被任何 record 覆盖。
        let (guard_low, guard_high) = guard_ranges(stack)?;
        for guard in [guard_low, guard_high].into_iter().flatten() {
            if layout.mappings.iter().flatten().any(|record| {
                record.id != stack.id
                    && record
                        .base
                        .checked_add(record.size)
                        .is_some_and(|record_end| range_overlaps(guard, (record.base, record_end)))
            }) {
                return Err(KernelStatus::OperationDenied);
            }
        }

        // PT_TLS 是可选的，但一旦声明，tp 必须落在 exact 当代 RW+NX
        // mapping 内。MappingRecord.alignment 只约束 mapping base；具体 TLS
        // variant/TP alignment 属 Native ABI profile，不能在内核里从 placement
        // alignment 推导。
        let tls_tp = match plan.tls {
            Some(tls_id) => {
                let tls =
                    layout_record(&layout, tls_id.raw()).ok_or(KernelStatus::OperationDenied)?;
                if !tls.read || !tls.write || tls.execute {
                    return Err(KernelStatus::OperationDenied);
                }
                let value = tls
                    .base
                    .checked_add(plan.tls_offset)
                    .ok_or(KernelStatus::OperationDenied)?;
                let end = tls
                    .base
                    .checked_add(tls.size)
                    .ok_or(KernelStatus::OperationDenied)?;
                if value < tls.base || value >= end {
                    return Err(KernelStatus::OperationDenied);
                }
                Some(value)
            }
            None => {
                if plan.tls_offset != 0 {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                None
            }
        };

        // ---- C2-A PTE 实查：记录与真实页表必须逐页一致（不一致 = 结构化错误）----
        // 1) entry 区间逐 4KiB 页必须是 RX 且无 W。
        self.check_pages(
            root,
            entry.base,
            entry.size,
            vm::PagePerms {
                read: true,
                write: false,
                execute: true,
            },
        )?;
        // 2) SP 所在页必须是 RW 且无 X。
        match self.vm.query_perms(root, sp & !(vm::PAGE_SIZE - 1)) {
            Ok(Some(p)) if p.write && !p.execute && p.read => {}
            _ => return Err(KernelStatus::OperationDenied),
        }
        // 3) 两侧 guard 区间逐页必须未映射。
        for guard in [guard_low, guard_high].into_iter().flatten() {
            self.check_guard_unmapped(root, guard.0, guard.1)?;
        }
        // 4) 整个 AddressSpace 无 W+X（真实 leaf 遍历，含 huge leaf 存在即拒绝）。
        self.check_no_wx_anywhere(root)?;
        let startup = layout_record(
            &layout,
            layout
                .seal
                .startup_mapping
                .expect("startup validation fixed mapping")
                .raw(),
        )
        .expect("startup validation fixed record");
        self.check_pages(
            root,
            startup.base,
            startup.size,
            vm::PagePerms {
                read: true,
                write: false,
                execute: false,
            },
        )?;
        if let Some(env) = layout.seal.env_mapping {
            let env = layout_record(&layout, env.raw()).expect("env validation fixed record");
            self.check_pages(
                root,
                env.base,
                env.size,
                vm::PagePerms {
                    read: true,
                    write: false,
                    execute: false,
                },
            )?;
        }
        let startup_data_va = startup
            .base
            .checked_add(layout.seal.startup_data_offset as u64)
            .ok_or(KernelStatus::OperationDenied)?;
        Ok(ValidatedInitialExecution {
            entry_va,
            initial_sp: sp,
            tls_tp,
            startup_data_va,
            startup_data_bytes: layout.seal.startup_data_bytes,
            startup_abi_revision: layout.seal.startup_abi_revision,
        })
    }

    /// PTE 实查辅助：区间 [base, base+size) 内每个 4KiB 页必须恰好匹配目标权限。
    fn check_pages(
        &self,
        root: vm::TableRef,
        base: u64,
        size: u64,
        required: vm::PagePerms,
    ) -> Result<(), KernelStatus> {
        let mut va = base;
        let end = base
            .checked_add(size)
            .ok_or(KernelStatus::OperationDenied)?;
        while va < end {
            match self.vm.query_perms(root, va) {
                Ok(Some(p)) if p == required => {}
                _ => return Err(KernelStatus::OperationDenied),
            }
            va = va
                .checked_add(vm::PAGE_SIZE)
                .ok_or(KernelStatus::OperationDenied)?;
        }
        Ok(())
    }

    /// PTE 实查辅助：guard 区间逐页必须未映射。
    fn check_guard_unmapped(
        &self,
        root: vm::TableRef,
        start: u64,
        end: u64,
    ) -> Result<(), KernelStatus> {
        let mut va = start;
        while va < end {
            match self.vm.query_perms(root, va) {
                Ok(None) => {}
                _ => return Err(KernelStatus::OperationDenied),
            }
            va = va
                .checked_add(vm::PAGE_SIZE)
                .ok_or(KernelStatus::OperationDenied)?;
        }
        Ok(())
    }

    /// PTE 实查辅助：真实 leaf 全遍历，任何 W+X 或 huge leaf 都拒绝。
    fn check_no_wx_anywhere(&self, root: vm::TableRef) -> Result<(), KernelStatus> {
        let mut violation = false;
        match self.vm.for_each_4k_leaf(root, &mut |_va, p| {
            if p.write && p.execute {
                violation = true;
            }
            Ok(())
        }) {
            Ok(()) if !violation => Ok(()),
            _ => Err(KernelStatus::OperationDenied),
        }
    }
}

/// 内核铸造的观察 handle（ProcessHandle/StartPermit 安装）：无 rights、无
/// budget。操作授权由类型/meta 层决定，不走 GrantCeiling 语义。
fn install_kernel_handle<const N: usize>(
    table: &mut HandleTable<N>,
    object: ObjectRef,
) -> Result<RawHandle, KernelStatus> {
    let grant = GrantCeiling::new(
        GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0),
        RevocationStamp::new(0, 0),
    );
    table.issue(object, grant)
}

/// permit 定位错误的 wire 词汇：Aborted/Vacant/旧 generation 一律 `StalePermit`。
fn map_permit_locate_error(error: KernelStatus) -> KernelStatus {
    match error {
        KernelStatus::StaleHandle => KernelStatus::StalePermit,
        other => other,
    }
}

/// `current_execution` 的 formal 纯逻辑路由。trap 层只做寄存器薄适配与
/// 调度副作用。
pub enum FormalExecutionResult {
    /// Yield：调用方执行现有 yield 调度（make_ready + 切换）。
    Yield,
    /// 进程终止已接受：D90 freeze commit 完成（authority + 真值表全部
    /// Thread 已 Frozen、可信 TerminationFact 已发布）。调用方不得返回
    /// 用户态，必须切换到下一 Ready Thread 或进入 idle。
    ProcessExited(TerminationFact),
    /// 普通 BootRoot Ready 的 wire 已解码，但 generation ledger 的联合门必须
    /// 由 production trap/orchestrator 持有同一 lifecycle+ledger mutation gate 后完成。
    /// 这里不生成 receipt，也不接受调用方自报身份。
    BootRootReadyRequested([u8; 32]),
    /// Ordinary BootRoot initialization failed before Ready publication. The pure lifecycle
    /// decoder only carries the caller payload; the production boot router must derive the exact
    /// root from current execution and join D90 with the generation ledger.
    BootRootReadyFailedRequested {
        status: u32,
        mm_stage: Option<shared::kernel_abi::MmInitializationFailureStage>,
        failure_digest: [u8; 32],
    },
    /// 结构化失败（无副作用）。
    Failed(KernelStatus),
}

/// formal `current_execution` 路由（wire §6）。ThreadExit 对当前单线程
/// 进程按同一条 process termination 路径处理（1 -> 0，多线程时扩展为仅退
/// 当前线程）；ProcessExitDeclare 只做 D90 freeze commit、停止全部 Thread
/// 并发布可信 TerminationFact，不等待 PM 批准，不在 trap 中释放页表/
/// endpoint/Process slot。cause/actor 由内核盖章（system cause 不可经 a2
/// 伪造）；调用方 status（a1）只是应用声明，进入 TerminationFact.status。
pub fn dispatch_formal_current_execution<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    const VM_POOL: usize,
    const WAIT_THREADS: usize,
    const WAIT_SOURCES: usize,
    const WAIT_REGISTRATIONS: usize,
    P: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    O: ObjectAccess,
>(
    life: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        P,
        VM_POOL,
    >,
    objects: &mut O,
    waits: &mut WaitCore<WAIT_THREADS, WAIT_SOURCES, WAIT_REGISTRATIONS>,
    process: ObjectRef,
    request: CurrentExecutionRequest,
) -> FormalExecutionResult {
    match request {
        CurrentExecutionRequest::Yield => FormalExecutionResult::Yield,
        CurrentExecutionRequest::ThreadExit { status }
        | CurrentExecutionRequest::ProcessExitDeclare { status, .. } => {
            match life.declare_exit_with_waits(
                process,
                FORMAL_EXIT_OPERATION,
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                status as u64,
                objects,
                waits,
            ) {
                Ok(fact) => FormalExecutionResult::ProcessExited(fact),
                Err(status) => FormalExecutionResult::Failed(status),
            }
        }
        CurrentExecutionRequest::BootRootReady {
            ready_contract_digest,
        } => FormalExecutionResult::BootRootReadyRequested(ready_contract_digest),
        CurrentExecutionRequest::BootRootReadyFailed {
            status,
            mm_stage,
            failure_digest,
        } => FormalExecutionResult::BootRootReadyFailedRequested {
            status,
            mm_stage,
            failure_digest,
        },
    }
}

/// production `current_execution` 退出路径的内核盖章 ExitOperationId。
/// wire §6 不携带调用方 exit id（a0=operation、a1=status、a2=reason）；
/// 幂等标识由内核固定提供。
pub const FORMAL_EXIT_OPERATION: ExitOperationId = ExitOperationId(1);

/// formal `cap_invoke` 的启动事务路由（wire §4.3）。trap 层只做寄存器薄
/// 适配；本函数按 target HandleType/OperationId 识别并转发：
///
/// - `LaunchAuthority` + [`OP_START_PREPARE`]：StartPrepare（11-word
///   descriptor + 唯一 `Move(AddressSpaceHandle)` attachment）
/// - `StartPermit` + [`OP_START_STAGE_HANDLES`]：StartStageHandles（变长
///   descriptor，words = 目标 local slots）
/// - `StartPermit` + [`OP_START_COMMIT`]：StartCommit（a6=0 无 inline
///   word/attachment；同一 gate 内 preflight 后立即 commit，无交错）
/// - `StartPermit` + `Close`：meta Close(StartPermit) -> `close_permit`
///   （pre-commit 幂等 abort / post-commit 只释放观察权），不走 generic close
/// - `Buffer` + `DescribeLocalWindow`：只观察当前 provider 已发布的 MM-backed
///   invocation window；不创建映射，不适用于 control/DmaWindow Buffer
/// - 其余 target/operation：落回 [`dispatch_cap_invoke`]（meta + provider 面）
///
/// 全部语义留在 lifecycle authority + capability 层；无法定位有效 target
/// 的 wrong type/unknown operation/非法 descriptor 无副作用返回。
#[allow(clippy::type_complexity)]
pub fn dispatch_formal_cap_invoke<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    const VM_POOL: usize,
    P: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    O: ObjectAccess + BootMonotonicClockAccess + BulkBufferLocalWindowAccess,
    const N: usize,
>(
    life: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        P,
        VM_POOL,
    >,
    caller: ObjectRef,
    table: &mut HandleTable<N>,
    objects: &mut O,
    request: CapInvokeRequest,
    now: Deadline,
) -> TrapResultWords {
    let Some(parts) = request.target.decode() else {
        // raw 编码无效：交给 dispatch_cap_invoke 产生 InvalidHandle（无副作用）。
        return dispatch_cap_invoke(table, objects, request, now);
    };
    let operation = request.control.operation();
    let routed = match (parts.kind, operation) {
        (HandleType::LaunchAuthority, OP_START_PREPARE) => {
            route_start_prepare(life, table, objects, request, now)
        }
        (HandleType::StartPermit, OP_START_STAGE_HANDLES) => {
            route_start_stage_handles(life, caller, table, objects, request, now)
        }
        (HandleType::StartPermit, OP_START_COMMIT) => {
            route_start_commit(life, table, objects, request, now)
        }
        (HandleType::StartPermit, found) if found == META_OPERATION_CLOSE => {
            route_close_start_permit(life, table, objects, request)
        }
        (HandleType::Clock, CLOCK_OPERATION_NOW) => life.start_fact(caller).and_then(|fact| {
            route_clock_now(caller, fact.lifecycle_epoch, table, objects, request, now)
        }),
        (HandleType::Buffer, BUFFER_OPERATION_DESCRIBE_LOCAL_WINDOW) => {
            life.start_fact(caller).and_then(|fact| {
                route_buffer_describe_local_window(fact, table, objects, request, now)
            })
        }
        _ => return dispatch_cap_invoke(table, objects, request, now),
    };
    match routed {
        Ok([a1, a2, a3]) => TrapResultWords {
            words: [KernelStatus::Success as u64, a1, a2, a3],
        },
        Err(status) => TrapResultWords {
            words: [status as u64, 0, 0, 0],
        },
    }
}

/// Buffer v1 `DescribeLocalWindow`: return only the mapping selected and already published by
/// the lifecycle/MM custody transaction. The provider cannot supply a GVA, length or access mask.
fn route_buffer_describe_local_window<
    O: ObjectAccess + BulkBufferLocalWindowAccess,
    const N: usize,
>(
    fact: StartFact,
    table: &HandleTable<N>,
    objects: &O,
    request: CapInvokeRequest,
    now: Deadline,
) -> Result<[u64; 3], KernelStatus> {
    if request.control.mode() != InvokeMode::Blocking
        || request.control.inline_count() != 0
        || request.control.attachment_count() != 0
        || request.deadline.clock_epoch == 0
        || !request.deadline.is_well_formed()
        || request.inline_words != [0, 0]
        || request.descriptor != RawHandle::INVALID
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if request.deadline.clock_epoch != now.clock_epoch {
        return Err(KernelStatus::ClockEpochMismatch);
    }
    if request.deadline.ticks < now.ticks {
        return Err(KernelStatus::DeadlineExceeded);
    }
    let capability = *table.resolve(request.target, HandleType::Buffer, BUFFER_READ)?;
    let current_revocation = objects.current_revocation(capability.object)?;
    capability
        .grant
        .permits(BUFFER_READ, now, 1, current_revocation)
        .map_err(map_grant_use_error)?;
    objects
        .describe_local_bulk_buffer(capability.object, fact.process, fact.address_space)
        .map(|observation| observation.to_result_words())
}

/// BootMonotonic Clock v1 `Now`: canonical zero-deadline local call. `now` is the single
/// kernel-owned snapshot used for both grant validation and the returned instant.
fn route_clock_now<O: ObjectAccess + BootMonotonicClockAccess, const N: usize>(
    caller: ObjectRef,
    caller_lifecycle_epoch: LifecycleEpoch,
    table: &HandleTable<N>,
    objects: &O,
    request: CapInvokeRequest,
    now: Deadline,
) -> Result<[u64; 3], KernelStatus> {
    if request.control.mode() != InvokeMode::Blocking
        || request.control.inline_count() != 0
        || request.control.attachment_count() != 0
        || request.deadline != AbsoluteDeadline::new(0, 0)
        || request.inline_words != [0, 0]
        || request.descriptor != RawHandle::INVALID
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let required = Rights::from_bits(CLOCK_RIGHT_READ_NOW);
    let clock = *table.resolve(request.target, HandleType::Clock, required)?;
    let current_revocation = objects.current_revocation(clock.object)?;
    clock
        .grant
        .permits(required, now, 1, current_revocation)
        .map_err(map_grant_use_error)?;
    let snapshot =
        objects.read_boot_monotonic_snapshot(clock.object, caller, caller_lifecycle_epoch, now)?;
    Ok([snapshot.ticks, u64::from(snapshot.clock_epoch), 0])
}

/// Common request-side deadline gate for kernel-local launch operations. This deadline limits the
/// call attempt; the independent LaunchAuthority/grant ceiling is rechecked by the lifecycle
/// authority. A malformed or already-expired attempt cannot terminalize the target launch.
fn validate_start_operation_request(
    request: CapInvokeRequest,
    now: Deadline,
) -> Result<(), KernelStatus> {
    if request.control.mode() != InvokeMode::Blocking || request.deadline.clock_epoch == 0 {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if request.deadline.clock_epoch != now.clock_epoch {
        return Err(KernelStatus::ClockEpochMismatch);
    }
    if request.deadline.ticks < now.ticks {
        return Err(KernelStatus::DeadlineExceeded);
    }
    Ok(())
}

/// StartPrepare 路由：canonical invocation descriptor（word_count=11、
/// attachment_count=1）+ 唯一 `Move(AddressSpaceHandle)`；成功后返回
/// [ProcessHandle raw, StartPermit raw, 0]。
#[allow(clippy::type_complexity)]
fn route_start_prepare<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    const VM_POOL: usize,
    P: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    O: ObjectAccess,
    const N: usize,
>(
    life: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        P,
        VM_POOL,
    >,
    table: &mut HandleTable<N>,
    objects: &mut O,
    request: CapInvokeRequest,
    now: Deadline,
) -> Result<[u64; 3], KernelStatus> {
    if request.control.inline_count() != 0
        || request.control.attachment_count() != 1
        || request.inline_words != [0, 0]
        || request.descriptor == RawHandle::INVALID
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    validate_start_operation_request(request, now)?;
    let parsed = read_invocation_descriptor(table, objects, request.descriptor, 1, now)?;
    let attachment = parsed.attachments()[0];
    let authority = table
        .resolve(request.target, HandleType::LaunchAuthority, Rights::NONE)?
        .object;
    let prepared = life.start_prepare(
        table,
        authority,
        parsed.words(),
        attachment.source,
        attachment.mode,
        now,
    )?;
    Ok([prepared.process.raw(), prepared.permit.raw(), 0])
}

/// StartStageHandles 路由：变长 descriptor（attachment_count = 1..=8，
/// word_count = attachment_count；words[i] = 目标 local slot）。返回累计
/// staged 数。
#[allow(clippy::type_complexity)]
fn route_start_stage_handles<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    const VM_POOL: usize,
    P: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    O: ObjectAccess,
    const N: usize,
>(
    life: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        P,
        VM_POOL,
    >,
    caller: ObjectRef,
    table: &mut HandleTable<N>,
    objects: &mut O,
    request: CapInvokeRequest,
    now: Deadline,
) -> Result<[u64; 3], KernelStatus> {
    let declared_count = request.control.attachment_count() as usize;
    if request.control.inline_count() != 0
        || declared_count == 0
        || declared_count > MAX_HANDLE_ATTACHMENTS as usize
        || request.inline_words != [0, 0]
        || request.descriptor == RawHandle::INVALID
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    validate_start_operation_request(request, now)?;
    let parsed = read_invocation_descriptor_variable(table, objects, request.descriptor, now)?;
    let count = parsed.attachments().len();
    if count != declared_count {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if parsed.words().len() != count {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let mut target_slots = [0u32; MAX_HANDLE_ATTACHMENTS as usize];
    for (index, word) in parsed.words().iter().enumerate() {
        if *word > u32::MAX as u64 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        target_slots[index] = *word as u32;
    }
    let permit = table
        .resolve(request.target, HandleType::StartPermit, Rights::NONE)?
        .object;
    let staged = life.start_stage_handles(
        table,
        caller,
        permit,
        parsed.attachments(),
        &target_slots[..count],
        objects,
    )?;
    Ok([staged as u64, 0, 0])
}

/// StartCommit 路由：a6=0 且无 inline word/attachment；同一 gate 内
/// preflight 后立即 commit。成功返回 [lifecycle_epoch, start_commit_sequence,
/// 0]；Consumed permit 幂等返回相同结果。
#[allow(clippy::type_complexity)]
fn route_start_commit<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    const VM_POOL: usize,
    P: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    O: ObjectAccess,
    const N: usize,
>(
    life: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        P,
        VM_POOL,
    >,
    table: &mut HandleTable<N>,
    objects: &mut O,
    request: CapInvokeRequest,
    now: Deadline,
) -> Result<[u64; 3], KernelStatus> {
    if request.descriptor != RawHandle::INVALID
        || request.control.inline_count() != 0
        || request.control.attachment_count() != 0
        || request.inline_words != [0, 0]
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    validate_start_operation_request(request, now)?;
    let permit = table
        .resolve(request.target, HandleType::StartPermit, Rights::NONE)?
        .object;
    // 同一 trap gate：preflight 后立即 commit，无交错。
    let plan = life.start_commit_preflight(table, permit, objects, now)?;
    let fact = life.commit_start(table, plan);
    Ok([fact.lifecycle_epoch.raw(), fact.start_commit_sequence, 0])
}

/// meta Close(StartPermit) 路由：authority 侧 `close_permit`（pre-commit
/// 幂等 abort / post-commit 只释放观察权），随后释放 caller table 的 permit
/// 观察槽。不得走 generic close 静默丢弃。
#[allow(clippy::type_complexity)]
fn route_close_start_permit<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    const VM_POOL: usize,
    P: ProcessPublicationAccess + ProcessHandleTableAccess<HANDLES>,
    O: ObjectAccess,
    const N: usize,
>(
    life: &mut StartCommitAuthority<
        PROCESSES,
        THREADS,
        PERMITS,
        HANDLES,
        ADDRESS_SPACES,
        AUTHORITIES,
        P,
        VM_POOL,
    >,
    table: &mut HandleTable<N>,
    objects: &mut O,
    request: CapInvokeRequest,
) -> Result<[u64; 3], KernelStatus> {
    if request.control.mode() != InvokeMode::Blocking
        || request.control.inline_count() != 0
        || request.control.attachment_count() != 0
        || request.deadline != AbsoluteDeadline::new(0, 0)
        || request.inline_words != [0, 0]
        || request.descriptor != RawHandle::INVALID
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let permit = table
        .resolve(request.target, HandleType::StartPermit, Rights::NONE)?
        .object;
    life.close_permit(table, permit, objects)?;
    table.close_terminal_start_permit_observation(request.target, objects)?;
    Ok([0, 0, 0])
}

#[cfg(test)]
pub(crate) mod testutil {
    use super::*;

    /// fixture entry/stack/TLS 的 mapping id 与偏移（与 `fixture_layout` 对应）。
    pub const FIXTURE_ENTRY: u64 = 100;
    pub const FIXTURE_STACK: u64 = 200;
    pub const FIXTURE_TLS: u64 = 300;
    pub const FIXTURE_ENTRY_OFFSET: u64 = 0x100;
    /// 初始 SP 位于向下增长栈的高地址端 initial committed page 内，并按
    /// RISC-V psABI 保留 16-byte 对齐与首个 frame 的落栈余量。
    pub const FIXTURE_SP_OFFSET: u64 = 0x3ff0;
    /// fixture 布局生成 seed（确定性：布局由 registry 算法 + 本 seed 唯一
    /// 决定；测试只依赖记录/PTE 一致性，不依赖具体地址数值）。
    pub const FIXTURE_LAYOUT_SEED: u64 = 0xF1A7_00D0_2026_0811;

    /// fixture 的 11-word descriptor（entry/stack/TLS 与 layout 一致）。
    pub fn fixture_words(
        launch: LaunchOperationId,
        assembly: AssemblyRevision,
        package: u64,
    ) -> [u64; 11] {
        [
            package,
            launch.raw(),
            assembly.raw(),
            KERNEL_ABI_REVISION as u64 | ((ExecutionClass::NativeRv64Integer as u32 as u64) << 32),
            FIXTURE_ENTRY,
            FIXTURE_ENTRY_OFFSET,
            FIXTURE_STACK,
            FIXTURE_SP_OFFSET,
            FIXTURE_TLS,
            0,
            0,
        ]
    }

    /// fixture pager 绑定：exact SYSTEM MM（slot 2 = production 的 well-known
    /// MM 槽，与 fixture 的 identity 无关）+ ready epoch 1 + 有界 fault
    /// 预算。确定性 fixture（替代旧占位 0x55/3）；`address_space` 是 fresh
    /// authority 首槽的占位，mint 路径按实际分配修补。
    pub fn fixture_pager_binding() -> PagerBinding {
        PagerBinding {
            address_space: AddressSpaceId::new(0, 1).expect("fixture address space"),
            endpoint: ObjectRef::new(HandleType::Endpoint, 2, 1).expect("fixture pager endpoint"),
            pager: ObjectRef::new(HandleType::Process, 2, 1).expect("fixture pager process"),
            epoch: crate::fault::PagerEpoch::new(1).expect("fixture pager epoch"),
            budget: crate::fault::FaultBudgetPolicy {
                per_thread: 1,
                per_address_space: 4,
            },
        }
    }

    pub fn fixture_charge_owner() -> ChargeOwner {
        ChargeOwner {
            subject: ExecutionSubject::User(UserId::new(10).expect("fixture user")),
            workspace: WorkspaceId::new(20).expect("fixture workspace"),
            package_instance: PackageInstanceId::new(30).expect("fixture package"),
        }
    }

    pub fn fixture_mapping_binding(
        object_slot: u32,
        kind: MappingObjectKind,
        share: PageShareMode,
    ) -> MappingObjectBinding {
        MappingObjectBinding {
            object: MemoryObjectId {
                slot: object_slot,
                generation: 1,
            },
            object_page_base: 0,
            kind,
            share,
            security_scope: SecurityScopeId::new(40).expect("fixture security scope"),
            workspace: WorkspaceId::new(20).expect("fixture workspace"),
            security_class: MemorySecurityClass::Ordinary,
        }
    }

    /// fixture sealed layout：entry RX+sealed、stack RW+NX+align 16+guard、
    /// tls RW、startup/env 记录，全部 generation 1 == layout_generation。
    ///
    /// C2-C：区域放置由无权威 `layout-core` 以确定性 seed 生成；fixture
    /// 显式充当 test sealer，算法本身不获得 SYSTEM MM/boot layout authority。
    pub fn fixture_layout(launch: LaunchOperationId, assembly: AssemblyRevision) -> SealedLayout {
        use layout_core::{LayoutGenerator, RegionKind, VirtualLayoutRegistry};

        const WINDOW_START: u64 = 0x0000_4000_0000;
        const WINDOW_END: u64 = 0x0000_8000_0000;
        let generator = LayoutGenerator::deterministic(FIXTURE_LAYOUT_SEED);
        let mut rng = generator.rng();
        let mut registry = VirtualLayoutRegistry::<8>::new();
        let code = registry
            .place(
                RegionKind::Code,
                0x2000,
                vm::PAGE_SIZE,
                0,
                0,
                WINDOW_START,
                WINDOW_END,
                &mut rng,
            )
            .expect("fixture code placement");
        let stack = registry
            .place(
                RegionKind::Stack,
                0x4000,
                vm::PAGE_SIZE,
                0x1000,
                0x1000,
                WINDOW_START,
                WINDOW_END,
                &mut rng,
            )
            .expect("fixture stack placement");
        let tls = registry
            .place(
                RegionKind::PrivateData,
                0x1000,
                vm::PAGE_SIZE,
                0,
                0,
                WINDOW_START,
                WINDOW_END,
                &mut rng,
            )
            .expect("fixture tls placement");
        let startup = registry
            .place(
                RegionKind::Heap,
                0x1000,
                vm::PAGE_SIZE,
                0,
                0,
                WINDOW_START,
                WINDOW_END,
                &mut rng,
            )
            .expect("fixture startup placement");
        let env = registry
            .place(
                RegionKind::Heap,
                0x1000,
                vm::PAGE_SIZE,
                0,
                0,
                WINDOW_START,
                WINDOW_END,
                &mut rng,
            )
            .expect("fixture env placement");

        let mut mappings = [None; MAX_LAYOUT_MAPPINGS];
        mappings[0] = Some(MappingRecord {
            id: MappingId::new(FIXTURE_ENTRY).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                FIXTURE_ENTRY as u32,
                MappingObjectKind::SealedPackage,
                PageShareMode::ReadBorrowed,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: false,
            execute: true,
            content_sealed: true,
            base: code.start(),
            size: code.size(),
            population: MappingPopulation::FullyMapped,
            alignment: 0,
            guard_low_size: 0,
            guard_high_size: 0,
        });
        mappings[1] = Some(MappingRecord {
            id: MappingId::new(FIXTURE_STACK).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                FIXTURE_STACK as u32,
                MappingObjectKind::Stack,
                PageShareMode::Private,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: true,
            execute: false,
            content_sealed: false,
            base: stack.start(),
            size: stack.size(),
            population: MappingPopulation::DownwardStack {
                committed_size: vm::PAGE_SIZE,
            },
            alignment: 16,
            guard_low_size: stack.guard_low_size(),
            guard_high_size: stack.guard_high_size(),
        });
        mappings[2] = Some(MappingRecord {
            id: MappingId::new(FIXTURE_TLS).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                FIXTURE_TLS as u32,
                MappingObjectKind::Anonymous,
                PageShareMode::Private,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: true,
            execute: false,
            content_sealed: false,
            base: tls.start(),
            size: tls.size(),
            population: MappingPopulation::FullyMapped,
            alignment: 0,
            guard_low_size: 0,
            guard_high_size: 0,
        });
        mappings[3] = Some(MappingRecord {
            id: MappingId::new(400).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                400,
                MappingObjectKind::SealedPackage,
                PageShareMode::ReadBorrowed,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: false,
            execute: false,
            content_sealed: true,
            base: startup.start(),
            size: startup.size(),
            population: MappingPopulation::FullyMapped,
            alignment: 0,
            guard_low_size: 0,
            guard_high_size: 0,
        });
        mappings[4] = Some(MappingRecord {
            id: MappingId::new(401).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                401,
                MappingObjectKind::SealedPackage,
                PageShareMode::ReadBorrowed,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: false,
            execute: false,
            content_sealed: true,
            base: env.start(),
            size: env.size(),
            population: MappingPopulation::FullyMapped,
            alignment: 0,
            guard_low_size: 0,
            guard_high_size: 0,
        });
        let seal = InitialLayoutSeal {
            generation: 7,
            launch_operation: launch,
            assembly_revision: assembly,
            mapping_set_digest: layout_mapping_digest(&mappings),
            pager: InitialPagerMode::ServicePager(fixture_pager_binding()),
            startup_abi_revision: STARTUP_ABI_REVISION,
            startup_mapping: Some(MappingId::new(400).unwrap()),
            startup_data_offset: 0,
            startup_data_bytes: 128,
            env_mapping: Some(MappingId::new(401).unwrap()),
            boot_import_window: None,
            layout_window_start: WINDOW_START,
            layout_window_end: WINDOW_END,
            layout_generation: 1,
            // 确定性 fixture：熵质量显式记录为 0（Degraded，D115），不伪造
            // 随机化来源。
            entropy_quality: generator.entropy_quality(),
        };
        SealedLayout {
            seal,
            mappings,
            boot_import_window_open: false,
        }
    }

    /// BootServiceSet root fixture：无虚构 pager，完整 stack 与其它 mapping
    /// 一并 resident；BootWired generation/role 必须与 authority exact match。
    pub fn fixture_boot_layout(
        launch: LaunchOperationId,
        assembly: AssemblyRevision,
    ) -> SealedLayout {
        let mut layout = fixture_layout(launch, assembly);
        let stack = layout
            .mappings
            .iter_mut()
            .flatten()
            .find(|record| record.id.raw() == FIXTURE_STACK)
            .expect("fixture stack mapping");
        stack.population = MappingPopulation::FullyMapped;
        layout.seal.mapping_set_digest = layout_mapping_digest(&layout.mappings);
        layout.seal.pager = InitialPagerMode::BootWired {
            generation: BootGenerationId::new(70).unwrap(),
            role: RootRoleId::new(1).unwrap(),
        };
        layout
    }

    /// fixture 使用 production 相同的 canonical MappingSet digest。
    pub fn layout_mapping_digest(
        mappings: &[Option<MappingRecord>; MAX_LAYOUT_MAPPINGS],
    ) -> [u8; 32] {
        super::layout_mapping_digest(mappings)
    }

    /// 布局变体：修改 mappings 后重算 MappingSet digest（保持 seal 一致）。
    pub fn mutate_layout(
        layout: &SealedLayout,
        mutate: impl FnOnce(&mut [Option<MappingRecord>; MAX_LAYOUT_MAPPINGS]),
    ) -> SealedLayout {
        let mut mappings = layout.mappings;
        mutate(&mut mappings);
        SealedLayout {
            seal: InitialLayoutSeal {
                mapping_set_digest: layout_mapping_digest(&mappings),
                ..layout.seal
            },
            mappings,
            boot_import_window_open: layout.boot_import_window_open,
        }
    }

    /// fixture assembler scope（draft_budget=2、resource_budget=4）。`package`
    /// 只用于调用点可读性；scope 的执行主体/workspace 是固定 fixture 身份。
    pub fn fixture_scope(_package: u64) -> LaunchAuthorityScope {
        LaunchAuthorityScope {
            issuer: IssuerClass::Assembler,
            subject: ExecutionSubject::User(UserId::new(10).unwrap()),
            workspace: WorkspaceGeneration {
                workspace: WorkspaceId::new(20).unwrap(),
                generation: 1,
            },
            abi_revision: KERNEL_ABI_REVISION,
            execution_class: ExecutionClass::NativeRv64Integer,
            deadline: AbsoluteDeadline::new(100, 3),
            draft_budget: 2,
            resource_budget: 4,
        }
    }

    /// fixture boot scope（BootServiceSet，root）。
    pub fn fixture_boot_scope(package: u64) -> LaunchAuthorityScope {
        LaunchAuthorityScope {
            issuer: IssuerClass::BootServiceSet,
            subject: ExecutionSubject::BootRoot {
                generation: BootGenerationId::new(70).unwrap(),
                role: RootRoleId::new(1).unwrap(),
            },
            ..fixture_scope(package)
        }
    }

    /// 完整 D113 预备：安装 AS handle 并调用 `start_prepare`（now=50/3）。
    pub fn prepare_launch<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        const S: usize,
        const V: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
    >(
        auth: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        source: &mut HandleTable<S>,
        authority: ObjectRef,
        space: ObjectRef,
        words: &[u64],
    ) -> Result<PreparedLaunch, KernelStatus> {
        let space_handle = install_kernel_handle(source, space)?;
        auth.start_prepare(
            source,
            authority,
            words,
            space_handle,
            TransferMode::Move,
            Deadline::new(50, 3),
        )
    }

    /// 从 caller table 解析 a1/a2 安装的 ProcessHandle/StartPermit ObjectRef。
    pub fn resolve_ref<const N: usize>(
        table: &HandleTable<N>,
        handle: RawHandle,
        kind: HandleType,
    ) -> Result<ObjectRef, KernelStatus> {
        table
            .resolve(handle, kind, Rights::NONE)
            .map(|cap| cap.object)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boot_generation_ledger::DeviceGatewayOperationAuthority;
    use crate::capability::prepare_initial_handles;
    use crate::device::{
        DeviceActivationPermitArena, DeviceActivationPolicyReceipt, DeviceClass, DeviceLeaseId,
        DeviceLeaseReceipt, DeviceReleasedReceipt, DmaIsolation, PhysicalDeviceId,
        PhysicalDeviceLeaseGrant, PhysicalDeviceReleasedGrant, PhysicalDeviceStoppedGrant,
        DEVICE_CONTROL,
    };
    use crate::device_gateway::{activate_device, DeviceGatewaySession, DeviceGatewayTransport};
    use crate::fault::{ResidentBackingReceipt, ResidentCapabilityKey, ResidentPageSource};
    use crate::lifecycle::testutil::{fixture_charge_owner, fixture_mapping_binding};
    use crate::objects::ObjectAuthority;
    use crate::wait::{WaitCommit, WaitCore, WaitStart};
    use shared::device_gateway::{
        DeviceGatewayFunction, DeviceGatewayStatus, DeviceWindowGrant, WorkspaceResourceIdentity,
    };
    use shared::kernel_abi::{BulkBufferProfileKey, TransferMode};

    const READ: Rights = Rights::from_bits(1);
    const WRITE: Rights = Rights::from_bits(2);

    // host 测试池容量：2 个 AS 槽 x 每 AS 最坏 17 页表页 = 34（见
    // vm::PRODUCTION_VM_POOL_PAGES 的推导）。
    type Auth = StartCommitAuthority<2, 2, 2, 4, 2, 2, NoopPublication, 34>;
    type ClosureAuth = StartCommitAuthority<4, 4, 4, 12, 4, 4, NoopPublication<4, 12>, 68>;

    struct ActivationTransport {
        calls: usize,
        physical: PhysicalDeviceId,
        lease: DeviceLeaseId,
        workspace: WorkspaceResourceIdentity,
    }

    impl ActivationTransport {
        fn header(&self) -> [u64; 8] {
            [
                DeviceGatewayStatus::Success as u64,
                self.lease.packed(),
                13,
                17,
                self.physical.packed(),
                self.workspace.packed(),
                DeviceClass::Block as u64 | ((DmaIsolation::NoIommuBounce as u64) << 16),
                1,
            ]
        }
    }

    impl DeviceGatewayTransport for ActivationTransport {
        fn call(&mut self, function: DeviceGatewayFunction, args: [u64; 6]) -> [u64; 8] {
            self.calls += 1;
            match function {
                DeviceGatewayFunction::PrepareLease => {
                    assert_eq!(args[0], self.physical.packed());
                    assert_eq!(args[1], 1);
                    assert_ne!(args[2], 0);
                    let mut out = [0; 8];
                    out[1] = self.lease.packed();
                    out
                }
                DeviceGatewayFunction::CommitLease | DeviceGatewayFunction::ReadLiveGrant => {
                    self.header()
                }
                DeviceGatewayFunction::ReadWindow => {
                    let mut out = [0; 8];
                    out[4] = 13;
                    if args[1] == 0 {
                        out[1] = 0;
                        out[2] = 1;
                        out[3] = 1;
                    }
                    out
                }
                DeviceGatewayFunction::AbortLease | DeviceGatewayFunction::BeginRevoke => [0; 8],
                DeviceGatewayFunction::ResolveResource => {
                    let mut out = [0; 8];
                    out[1] = self.physical.packed();
                    out[2] = 17;
                    out[3] = DeviceClass::Block as u64
                        | ((DmaIsolation::NoIommuBounce as u64) << 16)
                        | (1u64 << 32);
                    out[4..8].copy_from_slice(&args[..4]);
                    out
                }
                DeviceGatewayFunction::PrepareMmio
                | DeviceGatewayFunction::CommitMmio
                | DeviceGatewayFunction::AbortMmio
                | DeviceGatewayFunction::UnmapMmio
                | DeviceGatewayFunction::ReleaseMmio
                | DeviceGatewayFunction::PrepareDmaBacking
                | DeviceGatewayFunction::CommitDmaBacking
                | DeviceGatewayFunction::AbortDmaBacking
                | DeviceGatewayFunction::UnpinDmaBacking
                | DeviceGatewayFunction::ReleaseDmaBacking
                | DeviceGatewayFunction::PrepareDmaBinding
                | DeviceGatewayFunction::CommitDmaBinding
                | DeviceGatewayFunction::AbortDmaBinding
                | DeviceGatewayFunction::UnmapDmaBinding
                | DeviceGatewayFunction::ReleaseDmaBinding
                | DeviceGatewayFunction::ReadInterruptClaim
                | DeviceGatewayFunction::CompleteInterruptClaim
                | DeviceGatewayFunction::StopAndReleaseDevice => {
                    let mut out = [0; 8];
                    out[0] = DeviceGatewayStatus::WrongState as u64;
                    out
                }
            }
        }
    }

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

    fn launch() -> LaunchOperationId {
        LaunchOperationId::new(50).unwrap()
    }

    fn assembly() -> AssemblyRevision {
        AssemblyRevision::new(60).unwrap()
    }

    fn package() -> u64 {
        30
    }

    fn exit_id() -> ExitOperationId {
        ExitOperationId::new(80).unwrap()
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

    fn boot_draft(
        auth: &mut Auth,
        generation: BootGenerationId,
        role: RootRoleId,
        launch: LaunchOperationId,
        initial_handle_count: u32,
    ) -> BootRootLaunchDraft {
        let mut layout = testutil::fixture_boot_layout(launch, assembly());
        layout.seal.pager = InitialPagerMode::BootWired { generation, role };
        let space = auth.address_space_begin().unwrap();
        let capacity = auth
            .reserve_boot_root_launch_capacity(space, generation, role, initial_handle_count)
            .unwrap();
        for record in layout.mappings.iter().flatten().copied() {
            auth.address_space_map(space, record).unwrap();
        }
        auth.address_space_seal(space, layout.seal).unwrap();
        let plan = auth
            .prepare_boot_root_launch_draft(
                &capacity,
                BootRootLaunchSpec {
                    context: BoundExecutionContext {
                        subject: ExecutionSubject::BootRoot { generation, role },
                        workspace: WorkspaceGeneration {
                            workspace: WorkspaceId::new(20).unwrap(),
                            generation: 1,
                        },
                        package_instance: PackageInstanceId::new(u64::from(role.raw())).unwrap(),
                        process: capacity.process(),
                    },
                    launch,
                    assembly: assembly(),
                    abi_revision: KERNEL_ABI_REVISION,
                    execution_class: ExecutionClass::NativeRv64Integer,
                    deadline: AbsoluteDeadline::new(150, 3),
                    entry: MappingId::new(testutil::FIXTURE_ENTRY).unwrap(),
                    entry_offset: testutil::FIXTURE_ENTRY_OFFSET,
                    stack: MappingId::new(testutil::FIXTURE_STACK).unwrap(),
                    initial_sp_offset: testutil::FIXTURE_SP_OFFSET,
                    tls: Some(MappingId::new(testutil::FIXTURE_TLS).unwrap()),
                    tls_offset: 0,
                    initial_handle_count,
                },
            )
            .unwrap();
        auth.commit_boot_root_launch_draft(capacity, plan)
    }

    #[test]
    fn boot_lifecycle_producers_bind_self_and_linear_pm_permit_then_reverse_cleanly() {
        let mut auth = Auth::new(NoopPublication::new());
        let generation = BootGenerationId::new(91).unwrap();
        let pm = boot_draft(
            &mut auth,
            generation,
            RootRoleId::new(1).unwrap(),
            LaunchOperationId::new(501).unwrap(),
            2,
        );
        let child = boot_draft(
            &mut auth,
            generation,
            RootRoleId::new(2).unwrap(),
            LaunchOperationId::new(502).unwrap(),
            0,
        );

        let self_handle = auth
            .prepare_boot_process_self_handle(&pm, 0, bounds(READ, 0))
            .unwrap();
        assert_eq!(self_handle.object(), pm.process());
        assert_ne!(
            auth.boot_lifecycle_current_revocation(pm.process(), pm.process())
                .unwrap()
                .authority,
            0
        );
        let permit_bounds = GrantBounds::new(Rights::NONE, Deadline::new(90, 3), 0, 0);
        let child_permit = auth
            .prepare_boot_root_start_permit_handle(&pm, &child, 1, permit_bounds)
            .unwrap();
        assert_eq!(child_permit.object(), child.permit());
        assert_eq!(
            auth.boot_lifecycle_current_revocation(pm.process(), child.permit())
                .unwrap()
                .epoch,
            0
        );
        assert!(matches!(
            auth.prepare_boot_root_start_permit_handle(&pm, &child, 1, permit_bounds),
            Err(KernelStatus::OperationDenied)
        ));
        assert!(matches!(
            auth.prepare_boot_root_launch_handback(&child),
            Err(KernelStatus::StalePermit)
        ));

        // Public lifecycle operations may share the Native ABI operation numbers, but a
        // BootServiceSet permit can only be consumed by the generation-wide composite. Generic
        // stage/commit/close must reject before touching the sealed draft or caller table.
        let mut caller: HandleTable<4> = HandleTable::new();
        let child_raw = caller
            .issue(child.permit(), grant(Rights::NONE, 0))
            .unwrap();
        let mut external = FakeObjects::new();
        assert_eq!(
            auth.start_stage_handles(
                &mut caller,
                coordinator(),
                child.permit(),
                &[],
                &[],
                &mut external,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert!(matches!(
            auth.start_commit_preflight(
                &mut caller,
                child.permit(),
                &mut external,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(
            auth.close_permit(&mut caller, child.permit(), &mut external),
            Err(KernelStatus::OperationDenied)
        );
        assert!(caller
            .resolve(child_raw, HandleType::StartPermit, Rights::NONE)
            .is_ok());
        assert_eq!(
            auth.process_lifecycle(child.process()),
            Ok(ProcessLifecycle::Prepared)
        );
        assert_eq!(auth.handles(child.process()).unwrap().pending(), 0);

        let mut handles = [Some(self_handle), Some(child_permit)];
        let staging = auth
            .prepare_boot_root_handle_staging(&pm, &handles)
            .unwrap();
        auth.commit_boot_root_handle_staging(&pm, staging, &mut handles);
        let abort = auth.prepare_boot_root_handle_abort(&pm).unwrap();
        assert_eq!(auth.commit_boot_root_handle_abort(abort, &mut external), 2);
        assert_eq!(external.releases, 0);

        // Prepublication abort returned the child permit to the lifecycle producer instead of
        // terminal-aborting it; exact reservation can be minted again and handback is unblocked
        // once that retry is itself reversed.
        let child_permit = auth
            .prepare_boot_root_start_permit_handle(&pm, &child, 1, permit_bounds)
            .unwrap();
        let mut retry = [
            Some(
                auth.prepare_boot_process_self_handle(&pm, 0, bounds(READ, 0))
                    .unwrap(),
            ),
            Some(child_permit),
        ];
        let staging = auth.prepare_boot_root_handle_staging(&pm, &retry).unwrap();
        auth.commit_boot_root_handle_staging(&pm, staging, &mut retry);
        let abort = auth.prepare_boot_root_handle_abort(&pm).unwrap();
        auth.commit_boot_root_handle_abort(abort, &mut external);
        assert!(auth.prepare_boot_root_launch_handback(&child).is_ok());
    }

    /// Host mechanism fixture 的可信 caller identity；production 由 trap 从
    /// exact Process slot/generation 投影，不从 descriptor 取得。
    fn coordinator() -> ObjectRef {
        object(HandleType::Process, 99, 7)
    }

    /// mint authority + sealed AS + StartPrepare；返回 (authority, process, permit)。
    #[allow(clippy::type_complexity)]
    fn prepared<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        const S: usize,
        const V: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
    >(
        auth: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        source: &mut HandleTable<S>,
    ) -> (ObjectRef, ObjectRef, ObjectRef) {
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let words = testutil::fixture_words(launch(), assembly(), package());
        let PreparedLaunch { process, permit } =
            testutil::prepare_launch(auth, source, authority, space, &words).unwrap();
        let process = testutil::resolve_ref(source, process, HandleType::Process).unwrap();
        let permit = testutil::resolve_ref(source, permit, HandleType::StartPermit).unwrap();
        (authority, process, permit)
    }

    /// D90 child-launch closure fixture 同时需要 object identity 与可用于
    /// Move 的 process-local raw handle；普通 `prepared` 只向大多数测试暴露
    /// authority-side identity。
    fn prepared_for_closure(
        auth: &mut ClosureAuth,
        source: &mut HandleTable<12>,
    ) -> (ObjectRef, ObjectRef, ObjectRef, RawHandle, RawHandle) {
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let words = testutil::fixture_words(launch(), assembly(), package());
        let prepared = testutil::prepare_launch(auth, source, authority, space, &words).unwrap();
        let process = testutil::resolve_ref(source, prepared.process, HandleType::Process).unwrap();
        let permit =
            testutil::resolve_ref(source, prepared.permit, HandleType::StartPermit).unwrap();
        (
            authority,
            process,
            permit,
            prepared.process,
            prepared.permit,
        )
    }

    #[allow(clippy::type_complexity)]
    fn stage<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        const S: usize,
        const V: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
    >(
        auth: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        source: &mut HandleTable<S>,
        permit: ObjectRef,
        original: RawHandle,
        mode: TransferMode,
        target_slot: u32,
        objects: &mut FakeObjects,
    ) -> Result<usize, KernelStatus> {
        auth.start_stage_handles(
            source,
            coordinator(),
            permit,
            &[TransferRequest {
                source: original,
                mode,
                requested: bounds(READ, 1),
            }],
            &[target_slot],
            objects,
        )
    }

    #[allow(clippy::type_complexity)]
    fn commit<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        const S: usize,
        const V: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
    >(
        auth: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        source: &mut HandleTable<S>,
        permit: ObjectRef,
        objects: &mut FakeObjects,
    ) -> Result<StartFact, KernelStatus> {
        let plan = auth.start_commit_preflight(source, permit, objects, Deadline::new(50, 3))?;
        Ok(auth.commit_start(source, plan))
    }

    fn live(auth: &mut Auth) -> (ObjectRef, ObjectRef, ObjectRef, HandleTable<4>) {
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, process, permit) = prepared(auth, &mut source);
        let fact = commit(auth, &mut source, permit, &mut FakeObjects::new()).unwrap();
        (process, fact.thread, permit, source)
    }

    fn resident_backed_live(
        auth: &mut Auth,
    ) -> (ObjectRef, ResidentPageAuthority<8, 8>, SealedLayout) {
        resident_backed_live_with_entry_alias(auth, false)
    }

    fn resident_backed_live_with_entry_alias(
        auth: &mut Auth,
        alias_entry_page: bool,
    ) -> (ObjectRef, ResidentPageAuthority<8, 8>, SealedLayout) {
        fn fixture_resident_source(record: &MappingRecord) -> ResidentPageSource {
            match record.binding.kind {
                MappingObjectKind::SealedPackage | MappingObjectKind::FileRevision => {
                    ResidentPageSource::VerifiedImmutable
                }
                MappingObjectKind::Anonymous | MappingObjectKind::Stack => {
                    ResidentPageSource::OwnedInitialized
                }
            }
        }

        let mut layout = testutil::fixture_layout(launch(), assembly());
        const ENTRY_ALIAS_MAPPING: u64 = 402;
        if alias_entry_page {
            let entry = layout.mappings[0].expect("fixture entry mapping");
            let alias = (layout.seal.layout_window_start..layout.seal.layout_window_end)
                .step_by(vm::PAGE_SIZE as usize)
                .find_map(|base| {
                    let candidate = MappingRecord {
                        id: MappingId::new(ENTRY_ALIAS_MAPPING).unwrap(),
                        generation: layout.seal.layout_generation,
                        binding: entry.binding,
                        charge_owner: entry.charge_owner,
                        read: entry.read,
                        write: entry.write,
                        execute: entry.execute,
                        content_sealed: entry.content_sealed,
                        base,
                        size: vm::PAGE_SIZE,
                        population: MappingPopulation::FullyMapped,
                        alignment: 0,
                        guard_low_size: 0,
                        guard_high_size: 0,
                    };
                    validate_new_mapping_record(
                        &candidate,
                        layout.seal.layout_generation,
                        layout.mappings.iter().flatten(),
                    )
                    .ok()
                    .map(|_| candidate)
                })
                .expect("fixture window must contain one free alias page");
            layout.mappings[5] = Some(alias);
            layout.seal.mapping_set_digest = layout_mapping_digest(&layout.mappings);
        }
        let space_object = auth.address_space_begin().unwrap();
        let space = AddressSpaceId::new(space_object.slot, space_object.generation).unwrap();
        layout.seal.pager.bind_fixture_address_space(space);

        let mut resident: ResidentPageAuthority<8, 8> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let mut entry_first_page = None;
        for record in layout.mappings.iter().flatten().copied() {
            let mut resolved_pages = [None; 4];
            let mut prepared_installs = [const { None }; 4];
            let (initial_start, initial_end) =
                initial_mapped_range(&record).expect("fixture record must expose initial pages");
            for (step, gva) in (initial_start..initial_end)
                .step_by(vm::PAGE_SIZE as usize)
                .enumerate()
            {
                let object_page_index =
                    record.binding.object_page_base + (gva - record.base) / vm::PAGE_SIZE;
                let resolved = if record.id.raw() == ENTRY_ALIAS_MAPPING {
                    assert_eq!(step, 0, "entry alias is exactly one page");
                    entry_first_page.expect("entry page must precede its alias")
                } else {
                    let backing = ResidentBackingReceipt::from_hivebase(
                        record.binding.workspace,
                        WorkspaceResourceIdentity::new(1, 1).unwrap(),
                        0x0000_0002_5000_0000
                            + record.id.raw() * 0x10_000
                            + step as u64 * vm::PAGE_SIZE,
                        fixture_resident_source(&record),
                        900 + record.id.raw() + step as u64,
                    )
                    .unwrap();
                    let (resolved, _) = resident
                        .register_backing(
                            backing,
                            record.binding.object,
                            object_page_index,
                            record.binding.share,
                            record.binding.security_class,
                            record.binding.security_scope,
                        )
                        .unwrap();
                    if record.id.raw() == testutil::FIXTURE_ENTRY && step == 0 {
                        entry_first_page = Some(resolved);
                    }
                    resolved
                };
                resolved_pages[step] = Some(resolved);
                prepared_installs[step] = Some(
                    resident
                        .prepare_initial_install(resolved, space, record, gva)
                        .unwrap(),
                );
            }
            auth.address_space_map_with(space_object, record, |step, _| {
                Ok(resolved_pages[step as usize].unwrap())
            })
            .unwrap();
            for install in prepared_installs.into_iter().flatten() {
                resident.commit_fault_install(install);
            }
        }
        auth.address_space_seal(space_object, layout.seal).unwrap();

        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let prepared = testutil::prepare_launch(
            auth,
            &mut source,
            authority,
            space_object,
            &testutil::fixture_words(launch(), assembly(), package()),
        )
        .unwrap();
        let process =
            testutil::resolve_ref(&source, prepared.process, HandleType::Process).unwrap();
        let permit =
            testutil::resolve_ref(&source, prepared.permit, HandleType::StartPermit).unwrap();
        commit(auth, &mut source, permit, &mut FakeObjects::new()).unwrap();
        (process, resident, layout)
    }

    fn finish_reclaim(auth: &mut Auth, process: ObjectRef, exit: ExitOperationId) {
        auth.begin_reclaim(process, exit).unwrap();
        auth.record_reclaim_receipt(process, exit, ReclaimDomain::HandleTable)
            .unwrap();
        auth.record_reclaim_receipt(process, exit, ReclaimDomain::AddressSpace)
            .unwrap();
    }

    #[test]
    fn start_prepare_installs_process_and_permit_handles_and_binds_address_space() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let words = testutil::fixture_words(launch(), assembly(), package());
        let PreparedLaunch { process, permit } =
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &words).unwrap();
        let process = testutil::resolve_ref(&source, process, HandleType::Process).unwrap();
        let permit = testutil::resolve_ref(&source, permit, HandleType::StartPermit).unwrap();

        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::Prepared)
        );
        assert_eq!(permit.kind, HandleType::StartPermit);
        assert_eq!(
            auth.thread_lifecycle(auth.initial_thread(process).unwrap())
                .unwrap(),
            ThreadLifecycle::Created
        );
        assert_eq!(auth.authority_usage(authority), Ok((1, 0)));
        assert_eq!(auth.handles(process).unwrap().occupied(), 0);

        // AddressSpace 已 DraftBound：同一 AS 用不同 launch id 也不能再次
        // prepare（状态检查先于 seal 核对）。
        let other_words =
            testutil::fixture_words(LaunchOperationId::new(51).unwrap(), assembly(), package());
        assert_eq!(
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &other_words,),
            Err(KernelStatus::AlreadyCompleted)
        );
        // a1/a2 已安装为 caller table 的 ProcessHandle/StartPermit 观察；
        // 第二次 prepare 安装的 AS 观察在失败后保留（测试表，直接丢弃）。
        assert_eq!(source.occupied(), 3);
    }

    #[test]
    fn lifecycle_epoch_is_kernel_minted_monotonic_and_not_a_prepare_input() {
        let mut auth = Auth::new(NoopPublication::new());
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let mut facts = [None; 2];
        for (index, launch_raw) in [50u64, 51].into_iter().enumerate() {
            let launch = LaunchOperationId::new(launch_raw).unwrap();
            let space = auth
                .mint_sealed_address_space(testutil::fixture_layout(launch, assembly()))
                .unwrap();
            let mut source: HandleTable<4> = HandleTable::new();
            let prepared = testutil::prepare_launch(
                &mut auth,
                &mut source,
                authority,
                space,
                &testutil::fixture_words(launch, assembly(), package()),
            )
            .unwrap();
            let permit =
                testutil::resolve_ref(&source, prepared.permit, HandleType::StartPermit).unwrap();
            facts[index] =
                Some(commit(&mut auth, &mut source, permit, &mut FakeObjects::new()).unwrap());
        }
        assert_eq!(facts[0].unwrap().lifecycle_epoch.raw(), 1);
        assert_eq!(facts[1].unwrap().lifecycle_epoch.raw(), 2);
    }

    #[test]
    fn start_commit_publishes_initial_handles_and_goes_live() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let original = source
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let original_parts = original.decode().unwrap();
        let (authority, process, permit) = prepared(&mut auth, &mut source);
        let thread = auth.initial_thread(process).unwrap();
        let mut objects = FakeObjects::new();
        stage(
            &mut auth,
            &mut source,
            permit,
            original,
            TransferMode::Move,
            0,
            &mut objects,
        )
        .unwrap();
        assert_eq!(auth.handles(process).unwrap().pending(), 1);

        let fact = commit(&mut auth, &mut source, permit, &mut objects).unwrap();
        assert_eq!(fact.process, process);
        assert_eq!(fact.thread, thread);
        assert_eq!(fact.launch, launch());
        assert_eq!(fact.address_space, AddressSpaceId::new(0, 1).unwrap());
        assert_eq!(
            fact.issuer,
            PermitIssuer::Assembler {
                assembly: assembly()
            }
        );
        assert_eq!(fact.context.process, process);
        assert_eq!(fact.abi_revision, KERNEL_ABI_REVISION);
        assert_eq!(fact.start_commit_sequence, 1);
        // StartFact 携带 InitialLayoutSeal digest（StartPrepare 从 AS seal
        // 记录取得；AddressSpace 回收复用后审计仍可恢复 exact seal）。
        assert_eq!(
            fact.initial_layout_seal_digest,
            initial_layout_seal_digest(&testutil::fixture_layout(launch(), assembly()).seal)
        );
        assert_eq!(auth.process_lifecycle(process), Ok(ProcessLifecycle::Live));
        assert_eq!(auth.thread_lifecycle(thread), Ok(ThreadLifecycle::Ready));
        assert_eq!(auth.handles(process).unwrap().occupied(), 1);
        assert_eq!(auth.handles(process).unwrap().pending(), 0);
        // Move source 已消费；发布的新 raw 可解析。
        assert_eq!(
            source.resolve(original, HandleType::File, READ),
            Err(KernelStatus::StaleHandle)
        );
        let live = auth.handles(process).unwrap();
        let published = RawHandle::new(0, 1, HandleType::File).unwrap();
        assert!(live.resolve(published, HandleType::File, READ).is_ok());
        assert_eq!(
            live.resolve(published, HandleType::File, WRITE),
            Err(KernelStatus::OperationDenied)
        );
        // staging 预算归还；digest 非空且不等于空集 digest。
        assert_eq!(auth.authority_usage(authority), Ok((1, 0)));
        assert_ne!(
            fact.initial_grant_digest,
            InitialGrantDigest::from_bytes([0; 32])
        );
        let _ = original_parts;
    }

    #[test]
    fn empty_handles_still_go_live_with_domain_only_digest() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        let fact = commit(&mut auth, &mut source, permit, &mut FakeObjects::new()).unwrap();
        assert_eq!(fact.thread, auth.initial_thread(process).unwrap());
        assert_eq!(auth.process_lifecycle(process), Ok(ProcessLifecycle::Live));
        assert_eq!(auth.handles(process).unwrap().occupied(), 0);
        assert!(auth.handles(process).unwrap().is_quiescent());
        // 空 staging 的 digest = 只含域分离串的 BLAKE3。
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS InitialGrantDigest v1\0");
        assert_eq!(
            fact.initial_grant_digest,
            InitialGrantDigest::from_bytes(*hasher.finalize().as_bytes())
        );
    }

    #[test]
    fn duplicate_commit_returns_original_start_fact() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        let mut objects = FakeObjects::new();
        let first = commit(&mut auth, &mut source, permit, &mut objects).unwrap();
        let second = commit(&mut auth, &mut source, permit, &mut objects).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.start_commit_sequence, 1);
        assert_eq!(auth.start_fact(process), Ok(first));
        assert_eq!(
            auth.abort(&mut source, process, &mut objects),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(auth.process_lifecycle(process), Ok(ProcessLifecycle::Live));
    }

    #[test]
    fn start_prepare_failure_is_atomic_and_restores_address_space_handle() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let space_handle = install_kernel_handle(&mut source, space).unwrap();
        let space_parts = space_handle.decode().unwrap();

        // reserved word10 != 0：descriptor 非法，任何状态都不变。
        let mut words = testutil::fixture_words(launch(), assembly(), package());
        words[10] = 1;
        assert_eq!(
            auth.start_prepare(
                &mut source,
                authority,
                &words,
                space_handle,
                TransferMode::Move,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            source
                .resolve(space_handle, HandleType::AddressSpace, Rights::NONE)
                .unwrap()
                .object,
            space
        );
        assert_eq!(space_handle.decode().unwrap(), space_parts);
        assert_eq!(auth.authority_usage(authority), Ok((2, 0)));
        assert_eq!(
            auth.processes
                .iter()
                .filter(|s| matches!(s, ProcessSlot::Prepared { .. }))
                .count(),
            0
        );
        assert_eq!(
            auth.permits
                .iter()
                .filter(|s| matches!(s, PermitSlot::Prepared { .. }))
                .count(),
            0
        );

        // 同一 AS 重试成功：failure 原子性没有消耗任何东西。
        let PreparedLaunch { process, permit } = testutil::prepare_launch(
            &mut auth,
            &mut source,
            authority,
            space,
            &testutil::fixture_words(launch(), assembly(), package()),
        )
        .unwrap();
        let _ = (process, permit);
    }

    #[test]
    fn abi_mismatch_is_rejected_at_prepare_and_leaves_no_state() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let mut words = testutil::fixture_words(launch(), assembly(), package());
        words[3] = 0; // abi 0 / class 0
        let space_handle = install_kernel_handle(&mut source, space).unwrap();
        assert_eq!(
            auth.start_prepare(
                &mut source,
                authority,
                &words,
                space_handle,
                TransferMode::Move,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::AbiRevisionMismatch)
        );
        assert_eq!(auth.authority_usage(authority), Ok((2, 0)));
        assert_eq!(
            source
                .resolve(space_handle, HandleType::AddressSpace, Rights::NONE)
                .unwrap()
                .object,
            space
        );
    }

    #[test]
    fn execution_class_expansion_is_rejected() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        // class 0 (None) != scope 的 NativeRv64Integer：scope 扩张拒绝。
        let mut words = testutil::fixture_words(launch(), assembly(), package());
        words[3] = KERNEL_ABI_REVISION as u64;
        let space_handle = install_kernel_handle(&mut source, space).unwrap();
        assert_eq!(
            auth.start_prepare(
                &mut source,
                authority,
                &words,
                space_handle,
                TransferMode::Move,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(auth.authority_usage(authority), Ok((2, 0)));
    }

    #[test]
    fn launch_operation_id_must_be_unique_in_authority_scope() {
        let mut auth = StartCommitAuthority::<2, 2, 2, 4, 3, 2, NoopPublication, 68>::new(
            NoopPublication::new(),
        );
        let mut source: HandleTable<4> = HandleTable::new();
        let (authority, _, _) = prepared(&mut auth, &mut source);
        // 同一 authority 第二次使用同一 launch_operation_id：拒绝（原子失败，
        // AS 仍 Sealed，可用匹配 seal 的 launch id 重试）。
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let mut source2: HandleTable<4> = HandleTable::new();
        let words = testutil::fixture_words(launch(), assembly(), package());
        assert_eq!(
            testutil::prepare_launch(&mut auth, &mut source2, authority, space, &words),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 新 AS（seal 固定 launch 51）用 launch 51 重试成功。
        let mut source3: HandleTable<4> = HandleTable::new();
        let space3 = auth
            .mint_sealed_address_space(testutil::fixture_layout(
                LaunchOperationId::new(51).unwrap(),
                assembly(),
            ))
            .unwrap();
        let other_words =
            testutil::fixture_words(LaunchOperationId::new(51).unwrap(), assembly(), package());
        assert!(
            testutil::prepare_launch(&mut auth, &mut source3, authority, space3, &other_words,)
                .is_ok()
        );
    }

    #[test]
    fn authority_draft_budget_limits_concurrent_drafts_and_restores_at_finalize() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(LaunchAuthorityScope {
                draft_budget: 1,
                ..testutil::fixture_scope(package())
            })
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let PreparedLaunch { process, permit } = testutil::prepare_launch(
            &mut auth,
            &mut source,
            authority,
            space,
            &testutil::fixture_words(launch(), assembly(), package()),
        )
        .unwrap();
        let process = testutil::resolve_ref(&source, process, HandleType::Process).unwrap();
        let permit = testutil::resolve_ref(&source, permit, HandleType::StartPermit).unwrap();
        assert_eq!(auth.authority_usage(authority), Ok((0, 0)));

        let space2 = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        assert_eq!(
            testutil::prepare_launch(
                &mut auth,
                &mut source,
                authority,
                space2,
                &testutil::fixture_words(launch(), assembly(), package()),
            ),
            Err(KernelStatus::ResourceExhausted)
        );

        // D90 finalize 归还 draft budget。
        auth.close_permit(&mut source, permit, &mut FakeObjects::new())
            .unwrap();
        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::StartFailed,
            TerminationActor::Kernel,
            0,
        )
        .unwrap();
        finish_reclaim(&mut auth, process, exit);
        auth.finalize(process, exit, &mut FakeObjects::new())
            .unwrap();
        assert_eq!(auth.authority_usage(authority), Ok((1, 0)));
    }

    #[test]
    fn ordinary_start_prepare_cannot_mint_a_boot_service_set_permit() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_boot_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_boot_layout(launch(), assembly()))
            .unwrap();
        let words = testutil::fixture_words(launch(), assembly(), 31);
        assert_eq!(
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &words),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::InitialLayoutSealed)
        );
        assert_eq!(source.occupied(), 1);
        assert_eq!(auth.authority_usage(authority), Ok((2, 0)));
    }

    #[test]
    fn user_and_boot_subjects_cannot_cross_initial_pager_modes() {
        let mut auth = Auth::new(NoopPublication::new());
        let user = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let boot_space = auth
            .mint_sealed_address_space(testutil::fixture_boot_layout(launch(), assembly()))
            .unwrap();
        let mut user_table: HandleTable<4> = HandleTable::new();
        assert_eq!(
            testutil::prepare_launch(
                &mut auth,
                &mut user_table,
                user,
                boot_space,
                &testutil::fixture_words(launch(), assembly(), package()),
            ),
            Err(KernelStatus::OperationDenied)
        );

        let boot = auth
            .mint_launch_authority(testutil::fixture_boot_scope(package()))
            .unwrap();
        let other_launch = LaunchOperationId::new(51).unwrap();
        let service_space = auth
            .mint_sealed_address_space(testutil::fixture_layout(other_launch, assembly()))
            .unwrap();
        let mut boot_table: HandleTable<4> = HandleTable::new();
        assert_eq!(
            testutil::prepare_launch(
                &mut auth,
                &mut boot_table,
                boot,
                service_space,
                &testutil::fixture_words(other_launch, assembly(), package()),
            ),
            Err(KernelStatus::OperationDenied)
        );

        let mut role_auth = Auth::new(NoopPublication::new());
        let role_one = role_auth
            .mint_launch_authority(testutil::fixture_boot_scope(package()))
            .unwrap();
        let wrong_role_launch = LaunchOperationId::new(52).unwrap();
        let mut wrong_role_layout = testutil::fixture_boot_layout(wrong_role_launch, assembly());
        wrong_role_layout.seal.pager = InitialPagerMode::BootWired {
            generation: BootGenerationId::new(70).unwrap(),
            role: RootRoleId::new(2).unwrap(),
        };
        let wrong_role_space = role_auth
            .mint_sealed_address_space(wrong_role_layout)
            .unwrap();
        let mut wrong_role_table: HandleTable<4> = HandleTable::new();
        assert_eq!(
            testutil::prepare_launch(
                &mut role_auth,
                &mut wrong_role_table,
                role_one,
                wrong_role_space,
                &testutil::fixture_words(wrong_role_launch, assembly(), package()),
            ),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn start_stage_handles_rejects_borrow_duplicates_and_bad_slots() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let original = source
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let (authority, process, permit) = prepared(&mut auth, &mut source);
        let mut objects = FakeObjects::new();

        // Borrow 拒绝。
        assert_eq!(
            stage(
                &mut auth,
                &mut source,
                permit,
                original,
                TransferMode::Borrow,
                0,
                &mut objects
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 空 batch 拒绝。
        assert_eq!(
            auth.start_stage_handles(&mut source, coordinator(), permit, &[], &[], &mut objects,),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 目标 slot 越界。
        assert_eq!(
            auth.start_stage_handles(
                &mut source,
                coordinator(),
                permit,
                &[TransferRequest {
                    source: original,
                    mode: TransferMode::Move,
                    requested: bounds(READ, 1),
                }],
                &[4],
                &mut objects,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 本批重复目标。
        assert_eq!(
            auth.start_stage_handles(
                &mut source,
                coordinator(),
                permit,
                &[
                    TransferRequest {
                        source: original,
                        mode: TransferMode::Move,
                        requested: bounds(READ, 1),
                    },
                    TransferRequest {
                        source: original,
                        mode: TransferMode::Move,
                        requested: bounds(READ, 1),
                    },
                ],
                &[0, 0],
                &mut objects,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 全部拒绝无副作用：source 未 escrow、无 staging、预算未消耗。
        assert!(source.resolve(original, HandleType::File, READ).is_ok());
        assert_eq!(auth.handles(process).unwrap().pending(), 0);
        assert_eq!(auth.authority_usage(authority), Ok((1, 0)));
        assert_eq!(source.occupied(), 3); // original + process + permit 安装
    }

    #[test]
    fn start_stage_handles_accumulates_and_failed_batch_is_atomic() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<8> = HandleTable::new();
        let first = source
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let second = source
            .issue(object(HandleType::Directory, 45, 1), grant(READ, 2))
            .unwrap();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        let mut objects = FakeObjects::new();
        stage(
            &mut auth,
            &mut source,
            permit,
            first,
            TransferMode::Move,
            0,
            &mut objects,
        )
        .unwrap();
        assert_eq!(auth.handles(process).unwrap().pending(), 1);

        // 第二批 Delegate retain 失败：整批恢复，既有 staging 不变。
        objects.fail_retain = Some(object(HandleType::Directory, 45, 1));
        assert_eq!(
            stage(
                &mut auth,
                &mut source,
                permit,
                second,
                TransferMode::Delegate,
                1,
                &mut objects
            ),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(auth.handles(process).unwrap().pending(), 1);
        assert!(source.resolve(second, HandleType::Directory, READ).is_ok());

        // 成功累积第二批。
        objects.fail_retain = None;
        assert_eq!(
            stage(
                &mut auth,
                &mut source,
                permit,
                second,
                TransferMode::Delegate,
                1,
                &mut objects
            ),
            Ok(2)
        );
        assert_eq!(auth.handles(process).unwrap().pending(), 2);
        // 与既有 staging 重叠的目标拒绝。
        let third = source
            .issue(object(HandleType::File, 8, 1), grant(READ, 1))
            .unwrap();
        assert_eq!(
            stage(
                &mut auth,
                &mut source,
                permit,
                third,
                TransferMode::Move,
                0,
                &mut objects
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(auth.handles(process).unwrap().pending(), 2);
    }

    #[test]
    fn first_successful_stage_pins_exact_coordinator_until_terminal_abort() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<8> = HandleTable::new();
        let first = source
            .issue(object(HandleType::File, 70, 1), grant(READ, 1))
            .unwrap();
        let second = source
            .issue(object(HandleType::Directory, 71, 1), grant(READ, 1))
            .unwrap();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let words = testutil::fixture_words(launch(), assembly(), package());
        let prepared =
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &words).unwrap();
        let process =
            testutil::resolve_ref(&source, prepared.process, HandleType::Process).unwrap();
        let permit =
            testutil::resolve_ref(&source, prepared.permit, HandleType::StartPermit).unwrap();
        let zero = GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0);
        let relay_operation = object(HandleType::StartPermit, 200, 1);
        let relay_request = [TransferRequest {
            source: prepared.permit,
            mode: TransferMode::Move,
            requested: zero,
        }];
        let mut relay: HandleTable<2> = HandleTable::new();
        let mut objects = FakeObjects::new();

        // 失败的第一批不得提前 pin：permit 仍能线性 Move，回滚后
        // exact raw handle/generation 不变。
        assert_eq!(
            auth.start_stage_handles(
                &mut source,
                coordinator(),
                permit,
                &[TransferRequest {
                    source: first,
                    mode: TransferMode::Move,
                    requested: bounds(READ, 1),
                }],
                &[4],
                &mut objects,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            prepare_initial_handles(
                &mut source,
                &mut relay,
                &relay_request,
                relay_operation,
                &mut objects,
            ),
            Ok(1)
        );
        assert_eq!(
            crate::capability::abort_initial_handles(
                &mut source,
                &mut relay,
                relay_operation,
                &mut objects,
            ),
            Ok(1)
        );

        assert_eq!(
            stage(
                &mut auth,
                &mut source,
                permit,
                first,
                TransferMode::Move,
                0,
                &mut objects,
            ),
            Ok(1)
        );
        assert_eq!(source.start_permit_is_coordinator_pinned(permit), Ok(true));

        // 仅凭 authority-side ObjectRef 不能从另一张表 Commit/Close；最终
        // 入口自身必须重查 exact Process-local observation。
        let mut wrong_table: HandleTable<2> = HandleTable::new();
        assert_eq!(
            auth.start_commit_preflight(
                &mut wrong_table,
                permit,
                &mut objects,
                Deadline::new(50, 3),
            )
            .err(),
            Some(KernelStatus::OperationDenied)
        );
        assert_eq!(
            auth.close_permit(&mut wrong_table, permit, &mut objects),
            Err(KernelStatus::OperationDenied)
        );

        // 绑定后不允许换 coordinator，也不允许经任何 attachment
        // 机制 Move 出 exact Process-local table。所有失败均无副作用。
        let other_coordinator = object(HandleType::Process, 100, 7);
        assert_eq!(
            auth.start_stage_handles(
                &mut source,
                other_coordinator,
                permit,
                &[TransferRequest {
                    source: second,
                    mode: TransferMode::Move,
                    requested: bounds(READ, 1),
                }],
                &[1],
                &mut objects,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert!(source.resolve(second, HandleType::Directory, READ).is_ok());
        assert_eq!(auth.handles(process).unwrap().pending(), 1);
        assert_eq!(
            prepare_initial_handles(
                &mut source,
                &mut relay,
                &relay_request,
                relay_operation,
                &mut objects,
            ),
            Err(KernelStatus::OperationDenied)
        );

        // Abort 在同一线性化点恢复 staging 并 unpin observation。
        assert_eq!(auth.close_permit(&mut source, permit, &mut objects), Ok(1));
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
        assert!(source.resolve(first, HandleType::File, READ).is_ok());
        assert_eq!(source.start_permit_is_coordinator_pinned(permit), Ok(false));
        assert_eq!(
            prepare_initial_handles(
                &mut source,
                &mut relay,
                &relay_request,
                relay_operation,
                &mut objects,
            ),
            Ok(1)
        );
        assert_eq!(
            crate::capability::abort_initial_handles(
                &mut source,
                &mut relay,
                relay_operation,
                &mut objects,
            ),
            Ok(1)
        );
    }

    #[test]
    fn coordinator_exit_atomically_aborts_nested_child_launch_closure() {
        let mut auth = ClosureAuth::new(NoopPublication::new());
        let mut source: HandleTable<12> = HandleTable::new();
        let (_, coordinator_process, coordinator_permit, _, _) =
            prepared_for_closure(&mut auth, &mut source);
        let coordinator_fact = commit(
            &mut auth,
            &mut source,
            coordinator_permit,
            &mut FakeObjects::new(),
        )
        .unwrap();
        let (_, parent, parent_permit, _, _) = prepared_for_closure(&mut auth, &mut source);
        let (_, child, child_permit, _, child_permit_raw) =
            prepared_for_closure(&mut auth, &mut source);
        let moved = source
            .issue(object(HandleType::File, 72, 1), grant(READ, 1))
            .unwrap();
        let delegated = source
            .issue(object(HandleType::Directory, 73, 1), grant(READ, 2))
            .unwrap();
        let mut objects = FakeObjects::new();
        let requests = [
            TransferRequest {
                source: child_permit_raw,
                mode: TransferMode::Move,
                requested: GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0),
            },
            TransferRequest {
                source: moved,
                mode: TransferMode::Move,
                requested: bounds(READ, 1),
            },
            TransferRequest {
                source: delegated,
                mode: TransferMode::Delegate,
                requested: bounds(READ, 1),
            },
        ];
        assert_eq!(
            auth.start_stage_handles(
                &mut source,
                coordinator_process,
                parent_permit,
                &requests,
                &[0, 1, 2],
                &mut objects,
            ),
            Ok(3)
        );
        assert_eq!(objects.retains, 1);
        assert_eq!(auth.handles(parent).unwrap().pending(), 3);
        assert_eq!(auth.handles(child).unwrap().pending(), 0);

        // 从这一点起源表是 Live coordinator 唯一的 Process-local 真值。
        let coordinator_slot = coordinator_process.slot as usize;
        let replaced = core::mem::replace(auth.publication.handles_mut(coordinator_slot), source);
        assert!(replaced.is_quiescent());

        // WaitCore 预检失败必须发生在 child abort 之前：父子 lifecycle、
        // escrow/reservation 与 Delegate retain 全部原样保留。
        let mut waits: WaitCore<4, 0, 0> = WaitCore::new();
        assert_eq!(
            auth.declare_exit_with_waits(
                coordinator_process,
                exit_id(),
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
                &mut objects,
                &mut waits,
            ),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            auth.process_lifecycle(coordinator_process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(
            auth.process_lifecycle(parent),
            Ok(ProcessLifecycle::Prepared)
        );
        assert_eq!(
            auth.process_lifecycle(child),
            Ok(ProcessLifecycle::Prepared)
        );
        assert_eq!(auth.handles(parent).unwrap().pending(), 3);
        assert_eq!(objects.releases, 0);
        let coordinator_table = auth.publication.handles(coordinator_slot);
        assert_eq!(
            coordinator_table.resolve(moved, HandleType::File, READ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            coordinator_table.resolve(child_permit_raw, HandleType::StartPermit, Rights::NONE),
            Err(KernelStatus::OperationDenied)
        );

        waits
            .bind_thread(
                ThreadKey::new(
                    coordinator_fact.thread.slot,
                    coordinator_fact.thread.generation,
                )
                .unwrap(),
            )
            .unwrap();
        let termination = auth
            .declare_exit_with_waits(
                coordinator_process,
                exit_id(),
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
                &mut objects,
                &mut waits,
            )
            .unwrap();

        // snapshot 同时包含 Occupied 的父 permit 和 Escrowed 的子
        // permit。提交时先恢复父 staging，再把两个 launch 都终止；
        // Delegate 引用也只 release 一次。
        assert_eq!(
            auth.process_lifecycle(parent),
            Ok(ProcessLifecycle::StartFailed)
        );
        assert_eq!(
            auth.process_lifecycle(child),
            Ok(ProcessLifecycle::StartFailed)
        );
        assert_eq!(auth.handles(parent).unwrap().pending(), 0);
        assert_eq!(objects.releases, 1);
        let coordinator_table = auth.publication.handles(coordinator_slot);
        assert!(coordinator_table
            .resolve(moved, HandleType::File, READ)
            .is_ok());
        assert!(coordinator_table
            .resolve(child_permit_raw, HandleType::StartPermit, Rights::NONE,)
            .is_ok());
        assert_eq!(
            coordinator_table.start_permit_is_coordinator_pinned(parent_permit),
            Ok(false)
        );
        assert_eq!(
            coordinator_table.start_permit_is_coordinator_pinned(child_permit),
            Ok(false)
        );
        let attachments = &termination.attachments[..termination.attachment_count as usize];
        assert!(attachments.contains(&Some(object(HandleType::File, 72, 1))));
        assert!(attachments.contains(&Some(object(HandleType::Directory, 73, 1))));
        assert!(attachments.contains(&Some(parent_permit)));
        assert!(attachments.contains(&Some(child_permit)));
    }

    #[test]
    fn staging_resource_budget_is_enforced_and_released() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<8> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(LaunchAuthorityScope {
                resource_budget: 2,
                ..testutil::fixture_scope(package())
            })
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let PreparedLaunch { process, permit } = testutil::prepare_launch(
            &mut auth,
            &mut source,
            authority,
            space,
            &testutil::fixture_words(launch(), assembly(), package()),
        )
        .unwrap();
        let process = testutil::resolve_ref(&source, process, HandleType::Process).unwrap();
        let permit = testutil::resolve_ref(&source, permit, HandleType::StartPermit).unwrap();
        let mut objects = FakeObjects::new();

        let first = source
            .issue(object(HandleType::File, 1, 1), grant(READ, 1))
            .unwrap();
        let second = source
            .issue(object(HandleType::File, 2, 1), grant(READ, 1))
            .unwrap();
        let third = source
            .issue(object(HandleType::File, 3, 1), grant(READ, 1))
            .unwrap();
        stage(
            &mut auth,
            &mut source,
            permit,
            first,
            TransferMode::Move,
            0,
            &mut objects,
        )
        .unwrap();
        stage(
            &mut auth,
            &mut source,
            permit,
            second,
            TransferMode::Move,
            1,
            &mut objects,
        )
        .unwrap();
        assert_eq!(auth.authority_usage(authority), Ok((1, 2)));
        // 超出资源预算：拒绝且不产生部分 staging。
        assert_eq!(
            stage(
                &mut auth,
                &mut source,
                permit,
                third,
                TransferMode::Move,
                2,
                &mut objects
            ),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(auth.handles(process).unwrap().pending(), 2);
        assert!(source.resolve(third, HandleType::File, READ).is_ok());

        // commit 发布后预算归还。
        commit(&mut auth, &mut source, permit, &mut objects).unwrap();
        assert_eq!(auth.authority_usage(authority), Ok((1, 0)));
    }

    #[test]
    fn commit_rechecks_staged_grant_revocation_and_terminally_aborts() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let original = source
            .issue(object(HandleType::Directory, 45, 1), grant(READ, 1))
            .unwrap();
        let (authority, process, permit) = prepared(&mut auth, &mut source);
        let thread = auth.initial_thread(process).unwrap();
        let mut objects = FakeObjects::new();
        stage(
            &mut auth,
            &mut source,
            permit,
            original,
            TransferMode::Move,
            0,
            &mut objects,
        )
        .unwrap();

        objects.revocation = RevocationStamp::new(11, 10);
        assert_eq!(
            commit(&mut auth, &mut source, permit, &mut objects),
            Err(KernelStatus::OperationDenied)
        );
        // terminal abort：StartFailed + permit 消失 + Move 恢复 + 预算归还。
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
        assert_eq!(auth.thread_lifecycle(thread), Ok(ThreadLifecycle::Created));
        assert_eq!(auth.start_failed_launch(process), Ok(Some(launch())));
        assert!(source
            .resolve(original, HandleType::Directory, READ)
            .is_ok());
        assert_eq!(auth.handles(process).unwrap().occupied(), 0);
        assert_eq!(auth.handles(process).unwrap().pending(), 0);
        assert_eq!(auth.authority_usage(authority), Ok((1, 0)));
        assert_eq!(
            commit(&mut auth, &mut source, permit, &mut objects),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn precommit_close_is_idempotent_abort_and_restores_exactly() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let moved = source
            .issue(object(HandleType::Directory, 9, 3), grant(READ, 1))
            .unwrap();
        let moved_parts = moved.decode().unwrap();
        let delegated = source
            .issue(object(HandleType::File, 5, 2), grant(READ, 2))
            .unwrap();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        let thread = auth.initial_thread(process).unwrap();
        let mut objects = FakeObjects::new();
        let requests = [
            TransferRequest {
                source: moved,
                mode: TransferMode::Move,
                requested: bounds(READ, 1),
            },
            TransferRequest {
                source: delegated,
                mode: TransferMode::Delegate,
                requested: bounds(READ, 1),
            },
        ];
        auth.start_stage_handles(
            &mut source,
            coordinator(),
            permit,
            &requests,
            &[0, 1],
            &mut objects,
        )
        .unwrap();
        assert_eq!(objects.retains, 1);

        // pre-commit Close = 幂等 abort。
        assert_eq!(auth.close_permit(&mut source, permit, &mut objects), Ok(2));
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
        assert_eq!(auth.thread_lifecycle(thread), Ok(ThreadLifecycle::Created));
        assert!(source.resolve(moved, HandleType::Directory, READ).is_ok());
        assert_eq!(moved.decode().unwrap(), moved_parts);
        assert!(source.resolve(delegated, HandleType::File, READ).is_ok());
        assert_eq!(objects.releases, 1);
        assert_eq!(auth.handles(process).unwrap().occupied(), 0);
        assert_eq!(auth.handles(process).unwrap().pending(), 0);

        // 第二次 Close：幂等（Aborted 保留到 finalize），无副作用。
        let releases_before = objects.releases;
        assert_eq!(auth.close_permit(&mut source, permit, &mut objects), Ok(0));
        assert_eq!(objects.releases, releases_before);
        assert_eq!(auth.abort(&mut source, process, &mut objects), Ok(0));
    }

    #[test]
    fn postcommit_close_releases_observation_only() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        let mut objects = FakeObjects::new();
        let fact = commit(&mut auth, &mut source, permit, &mut objects).unwrap();
        assert_eq!(auth.close_permit(&mut source, permit, &mut objects), Ok(0));
        assert_eq!(auth.process_lifecycle(process), Ok(ProcessLifecycle::Live));
        assert_eq!(auth.start_fact(process), Ok(fact));
        assert_eq!(auth.handles(process).unwrap().occupied(), 0);
    }

    #[test]
    fn permit_commit_after_authority_revoke_is_terminal_abort() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let original = source
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let (authority, process, permit) = prepared(&mut auth, &mut source);
        let mut objects = FakeObjects::new();
        stage(
            &mut auth,
            &mut source,
            permit,
            original,
            TransferMode::Move,
            0,
            &mut objects,
        )
        .unwrap();

        auth.revoke_launch_authority(authority).unwrap();
        assert_eq!(
            commit(&mut auth, &mut source, permit, &mut objects),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
        assert!(source.resolve(original, HandleType::File, READ).is_ok());
        assert_eq!(auth.handles(process).unwrap().pending(), 0);
        // staging 在 revoked authority 上也被拒绝（不继续累积）。
        assert_eq!(
            stage(
                &mut auth,
                &mut source,
                permit,
                original,
                TransferMode::Move,
                1,
                &mut objects
            ),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn permit_commit_after_revocation_epoch_bump_is_terminal_abort() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (authority, process, permit) = prepared(&mut auth, &mut source);
        auth.set_authority_revocation_epoch(authority, 1).unwrap();
        let mut objects = FakeObjects::new();
        assert_eq!(
            commit(&mut auth, &mut source, permit, &mut objects),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
    }

    #[test]
    fn permit_commit_after_deadline_is_terminal_abort() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        let mut objects = FakeObjects::new();
        assert!(matches!(
            auth.start_commit_preflight(&mut source, permit, &mut objects, Deadline::new(150, 3),),
            Err(KernelStatus::DeadlineExceeded)
        ));
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
    }

    #[test]
    fn staging_after_commit_is_rejected() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let extra = source
            .issue(object(HandleType::File, 1, 1), grant(READ, 1))
            .unwrap();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        let mut objects = FakeObjects::new();
        commit(&mut auth, &mut source, permit, &mut objects).unwrap();
        assert_eq!(
            stage(
                &mut auth,
                &mut source,
                permit,
                extra,
                TransferMode::Move,
                0,
                &mut objects
            ),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert!(source.resolve(extra, HandleType::File, READ).is_ok());
        assert_eq!(auth.handles(process).unwrap().occupied(), 0);
    }

    #[test]
    fn identity_and_address_space_tokens_reject_zero() {
        assert_eq!(UserId::new(0), None);
        assert_eq!(WorkspaceId::new(0), None);
        assert_eq!(PackageInstanceId::new(0), None);
        assert_eq!(AddressSpaceId::new(0, 0), None);
        assert_eq!(LaunchOperationId::new(0), None);
        assert_eq!(LifecycleEpoch::new(0), None);
        assert_eq!(ExitOperationId::new(0), None);
        assert_eq!(AuthorityGeneration::new(0), None);
        assert_eq!(MappingId::new(0), None);
        assert_eq!(
            MappingId::new(ORDINARY_MAPPING_ID_LIMIT_EXCLUSIVE - 1)
                .unwrap()
                .raw(),
            ORDINARY_MAPPING_ID_LIMIT_EXCLUSIVE - 1
        );
        assert_eq!(MappingId::new(ORDINARY_MAPPING_ID_LIMIT_EXCLUSIVE), None);
        assert_eq!(MappingId::new(u64::MAX), None);
        let reservation = VirtualLayoutReservationId::new(0, 1).unwrap();
        let runtime_mapping = MappingId::from_runtime_layout(reservation);
        assert_eq!(runtime_mapping.raw(), reservation.raw());
        assert!(runtime_mapping.raw() >= ORDINARY_MAPPING_ID_LIMIT_EXCLUSIVE);
        assert_eq!(ExecutionClass::from_raw(2), None);
    }

    #[test]
    fn freeze_stops_threads_and_publishes_termination_fact() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let original = source
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        let mut objects = FakeObjects::new();
        stage(
            &mut auth,
            &mut source,
            permit,
            original,
            TransferMode::Move,
            0,
            &mut objects,
        )
        .unwrap();
        let fact = commit(&mut auth, &mut source, permit, &mut objects).unwrap();
        let thread = fact.thread;

        let termination = auth
            .declare_exit(
                process,
                exit_id(),
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                11,
            )
            .unwrap();
        assert_eq!(termination.status, 11);
        assert_eq!(termination.cause, TerminationCause::ExitDeclared);
        assert_eq!(termination.attachment_count, 1);
        assert_eq!(
            termination.attachments[0],
            Some(object(HandleType::File, 7, 1))
        );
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
            Ok(termination)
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
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let original = source
            .issue(object(HandleType::File, 8, 1), grant(READ, 1))
            .unwrap();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        let mut objects = FakeObjects::new();
        stage(
            &mut auth,
            &mut source,
            permit,
            original,
            TransferMode::Move,
            0,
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
        let mut auth = Auth::new(NoopPublication::new());
        let (process, thread, _, source) = live(&mut auth);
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
        assert!(completion.address_space_reclaimed);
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
    fn finalize_reclaims_the_address_space_arena_slot() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, _, _, _) = live(&mut auth);
        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        finish_reclaim(&mut auth, process, exit);
        auth.finalize(process, exit, &mut FakeObjects::new())
            .unwrap();

        // finalize 前 generation 不复用：旧 AS ObjectRef 已 stale，新 mint 用新世代。
        let old_space = AddressSpaceId::new(0, 1).unwrap();
        assert_eq!(
            auth.reclaim_address_space(old_space),
            Err(KernelStatus::StaleHandle)
        );
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        assert_eq!((space.slot, space.generation), (0, 2));
    }

    struct RecordingResidentLifecycle {
        preflighted: core::cell::Cell<usize>,
        fail_at: core::cell::Cell<Option<usize>>,
        released: usize,
        last_preflight: core::cell::Cell<Option<ResidentReleaseSite>>,
        last_release: Option<ResidentReleaseSite>,
    }

    impl RecordingResidentLifecycle {
        fn new(fail_at: Option<usize>) -> Self {
            Self {
                preflighted: core::cell::Cell::new(0),
                fail_at: core::cell::Cell::new(fail_at),
                released: 0,
                last_preflight: core::cell::Cell::new(None),
                last_release: None,
            }
        }
    }

    impl ResidentPageLifecycle for RecordingResidentLifecycle {
        fn preflight_release(&self, site: ResidentReleaseSite) -> Result<(), KernelStatus> {
            let next = self.preflighted.get() + 1;
            self.preflighted.set(next);
            self.last_preflight.set(Some(site));
            if self.fail_at.get() == Some(next) {
                Err(KernelStatus::ResourceExhausted)
            } else {
                Ok(())
            }
        }

        fn commit_release(&mut self, site: ResidentReleaseSite) {
            self.released += 1;
            self.last_release = Some(site);
        }
    }

    #[test]
    fn building_abort_preflights_all_resident_releases_before_any_mutation() {
        let mut auth = Auth::new(NoopPublication::new());
        let pool_before = auth.address_space_free_pool_pages();
        let layout = testutil::fixture_layout(launch(), assembly());
        let space = auth.address_space_begin().unwrap();
        for record in layout.mappings.iter().flatten() {
            auth.address_space_map(space, *record).unwrap();
        }
        let mapped_pages = layout
            .mappings
            .iter()
            .flatten()
            .map(|record| record_pages(record).count())
            .sum::<usize>();
        assert!(mapped_pages > 1);
        assert!(auth.address_space_free_pool_pages() < pool_before);

        let first_record = layout.mappings.iter().flatten().next().unwrap();
        let first_gva = record_pages(first_record).next().unwrap();
        let root = match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::Building { root, .. } => root,
            _ => unreachable!(),
        };
        let first_page = auth.vm.query_resident(root, first_gva).unwrap().unwrap();

        let mut resident = RecordingResidentLifecycle::new(Some(2));
        assert_eq!(
            auth.abort_building_address_space(space, &mut resident),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(resident.preflighted.get(), 2);
        assert_eq!(resident.released, 0);
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::Building)
        );
        assert_eq!(
            auth.vm.query_resident(root, first_gva),
            Ok(Some(first_page))
        );

        resident.fail_at.set(None);
        resident.preflighted.set(0);
        assert_eq!(
            auth.abort_building_address_space(space, &mut resident),
            Ok(())
        );
        assert_eq!(resident.preflighted.get(), mapped_pages);
        assert_eq!(resident.released, mapped_pages);
        assert_eq!(auth.address_space_free_pool_pages(), pool_before);
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::Reclaimed)
        );

        let next = auth.address_space_begin().unwrap();
        assert_eq!(next.slot, space.slot);
        assert_ne!(next.generation, space.generation);
    }

    #[test]
    fn finalize_preflights_every_resident_before_any_d90_release() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, _, _, _) = live(&mut auth);
        let space = auth.start_fact(process).unwrap().address_space;
        let space_ref =
            ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        finish_reclaim(&mut auth, process, exit);

        let mut resident = RecordingResidentLifecycle::new(Some(2));
        assert_eq!(
            auth.finalize_with_resident(process, exit, &mut FakeObjects::new(), &mut resident,),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(resident.released, 0);
        let failed_site = resident
            .last_preflight
            .get()
            .expect("D90 release preflight must carry an exact site");
        assert_eq!(failed_site.address_space, space);
        assert_eq!(failed_site.gva & (vm::PAGE_SIZE - 1), 0);
        assert_eq!(
            auth.address_space_phase(space_ref),
            Ok(AddressSpacePhase::Frozen)
        );
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::Reclaiming)
        );

        resident.preflighted.set(0);
        resident.fail_at.set(None);
        auth.finalize_with_resident(process, exit, &mut FakeObjects::new(), &mut resident)
            .unwrap();
        assert!(resident.released > 0);
        let released_site = resident
            .last_release
            .expect("D90 release commit must carry an exact site");
        assert_eq!(released_site.address_space, space);
        assert_eq!(released_site.gva & (vm::PAGE_SIZE - 1), 0);
        assert_eq!(
            resident.last_preflight.get(),
            Some(released_site),
            "preflight and commit must finish on the same exact AS/GVA/page"
        );
        assert_eq!(
            auth.address_space_phase(space_ref),
            Ok(AddressSpacePhase::Reclaimed)
        );
    }

    #[test]
    fn prepared_address_space_reclaim_requires_exact_reclaiming_process_exit_and_owner() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, _, _, _) = live(&mut auth);
        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        assert_eq!(
            auth.prepare_reclaim_address_space_vm_seed(process, exit, &TestResidentPageLifecycle)
                .err(),
            Some(KernelStatus::StalePermit)
        );

        auth.begin_reclaim(process, exit).unwrap();
        let wrong_exit = ExitOperationId::new(exit.raw() + 1).unwrap();
        assert_eq!(
            auth.prepare_reclaim_address_space_vm_seed(
                process,
                wrong_exit,
                &TestResidentPageLifecycle,
            )
            .err(),
            Some(KernelStatus::AlreadyCompleted)
        );

        let other = auth.allocate_draft(epoch()).unwrap();
        let space = auth
            .termination_fact(process)
            .unwrap()
            .address_space
            .unwrap();
        let slot = space.slot as usize;
        let (generation, asid, root, layout) = match auth.address_spaces[slot] {
            AddressSpaceSlot::Frozen {
                generation,
                asid,
                root,
                layout,
                ..
            } => (generation, asid, root, layout),
            _ => unreachable!("declared exit must freeze the bound AddressSpace"),
        };
        auth.address_spaces[slot] = AddressSpaceSlot::Frozen {
            generation,
            asid,
            root,
            layout,
            process: other,
        };
        assert_eq!(
            auth.prepare_reclaim_address_space_vm_seed(process, exit, &TestResidentPageLifecycle)
                .err(),
            Some(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn prepared_address_space_reclaim_accepts_frozen_process_and_is_stable() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, _, _, _) = live(&mut auth);
        let start = auth.start_fact(process).unwrap();
        let exit = exit_id();
        let termination = auth
            .declare_exit(
                process,
                exit,
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
            )
            .unwrap();
        auth.begin_reclaim(process, exit).unwrap();

        let space = termination.address_space.unwrap();
        let space_ref =
            ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
        let pool_before = auth.address_space_free_pool_pages();
        let (expected_asid, expected_root, expected_seal_digest) =
            match auth.address_spaces[space.slot as usize] {
                AddressSpaceSlot::Frozen {
                    asid,
                    root,
                    layout,
                    process: owner,
                    ..
                } if owner == process => (asid, root, initial_layout_seal_digest(&layout.seal)),
                _ => unreachable!("D90 process must own a Frozen AddressSpace"),
            };

        let prepared = auth
            .prepare_reclaim_address_space_vm_seed(process, exit, &TestResidentPageLifecycle)
            .unwrap();
        let prepared_again = auth
            .prepare_reclaim_address_space_vm_seed(process, exit, &TestResidentPageLifecycle)
            .unwrap();

        assert_eq!(prepared.process(), process);
        assert_eq!(prepared.exit(), exit);
        assert_eq!(prepared.lifecycle_epoch(), termination.lifecycle_epoch);
        assert_eq!(prepared.address_space(), start.address_space);
        assert_eq!(prepared.asid(), expected_asid);
        assert_eq!(prepared.root(), expected_root);
        assert_eq!(prepared.initial_layout_seal_digest(), expected_seal_digest);
        assert!(prepared.resident_vm_leaf_count() > 0);
        assert_eq!(
            prepared.resident_vm_leaf_digest(),
            prepared_again.resident_vm_leaf_digest()
        );
        assert_eq!(
            prepared.resident_vm_leaf_count(),
            prepared_again.resident_vm_leaf_count()
        );
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::Reclaiming)
        );
        assert_eq!(
            auth.address_space_phase(space_ref),
            Ok(AddressSpacePhase::Frozen)
        );
        assert_eq!(auth.address_space_free_pool_pages(), pool_before);
    }

    #[test]
    fn prepared_address_space_reclaim_accepts_draftbound_start_failed_process() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        auth.close_permit(&mut source, permit, &mut FakeObjects::new())
            .unwrap();
        let exit = exit_id();
        let termination = auth
            .declare_exit(
                process,
                exit,
                TerminationCause::StartFailed,
                TerminationActor::Kernel,
                0,
            )
            .unwrap();
        auth.begin_reclaim(process, exit).unwrap();

        let space = termination.address_space.unwrap();
        let space_ref =
            ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
        let prepared = auth
            .prepare_reclaim_address_space_vm_seed(process, exit, &TestResidentPageLifecycle)
            .unwrap();

        assert_eq!(prepared.process(), process);
        assert_eq!(prepared.exit(), exit);
        assert_eq!(prepared.lifecycle_epoch(), termination.lifecycle_epoch);
        assert_eq!(prepared.address_space(), space);
        assert!(prepared.resident_vm_leaf_count() > 0);
        assert_eq!(
            auth.address_space_phase(space_ref),
            Ok(AddressSpacePhase::DraftBound)
        );
    }

    #[test]
    fn reclaim_page_observation_digest_binds_security_class() {
        let resolved = vm::ResolvedResidentPage::for_test(42);
        let ordinary = ResidentReclaimPageObservation {
            page: resolved.resident_id(),
            object: MemoryObjectId::new(7, 1).unwrap(),
            object_page_index: 3,
            resolved,
            backing_operation: 11,
            hivebase_workspace: WorkspaceResourceIdentity::new(1, 1).unwrap(),
            boot_identity: None,
            content_operation: 0,
            content_digest: [0; 32],
            seal_epoch: 0,
            share: PageShareMode::Private,
            security_class: MemorySecurityClass::Ordinary,
            security_scope: SecurityScopeId::new(70).unwrap(),
            workspace: WorkspaceId::new(20).unwrap(),
            source: ResidentPageSource::OwnedInitialized,
            disposition: ResidentDetachDispositionKind::RequiresScrub,
            detached_attachment_count: 1,
            remaining_attachment_count: 0,
        };
        let mut secret = ordinary;
        secret.security_class = MemorySecurityClass::SystemSecret;
        let digest = |observation| {
            let mut hasher = blake3::Hasher::new();
            hash_reclaim_page(&mut hasher, observation);
            *hasher.finalize().as_bytes()
        };
        assert_ne!(digest(ordinary), digest(secret));
    }

    #[test]
    fn prepared_address_space_reclaim_rejects_terminal_rollback_with_resident_leaves() {
        let mut auth = Auth::new(NoopPublication::new());
        let generation = BootGenerationId::new(91).unwrap();
        let role = RootRoleId::new(1).unwrap();
        let draft = boot_draft(
            &mut auth,
            generation,
            role,
            LaunchOperationId::new(501).unwrap(),
            0,
        );
        let process = draft.process();
        let space = draft.address_space();
        let expected_seal_digest = match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::DraftBound { layout, .. } => initial_layout_seal_digest(&layout.seal),
            _ => unreachable!("boot draft must own a DraftBound AddressSpace"),
        };
        let handle_abort = auth.prepare_boot_root_handle_abort(&draft).unwrap();
        assert_eq!(
            auth.commit_boot_root_handle_abort(handle_abort, &mut FakeObjects::new()),
            0
        );
        let failure = auth.prepare_boot_start_failure(&draft, None).unwrap();
        let exit = auth.commit_boot_start_failure(failure, 0).exit;
        let rollback = auth
            .prepare_boot_terminal_layout_rollback(
                process,
                exit,
                generation,
                role,
                expected_seal_digest,
            )
            .unwrap();
        auth.commit_boot_terminal_layout_rollback(rollback);
        auth.begin_reclaim(process, exit).unwrap();

        assert_eq!(
            auth.prepare_reclaim_address_space_vm_seed(process, exit, &TestResidentPageLifecycle)
                .err(),
            Some(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn prepared_address_space_reclaim_digest_tracks_leaf_and_page_identity_and_rejects_drift() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, _, _, _) = live(&mut auth);
        let start = auth.start_fact(process).unwrap();
        let (root, layout) = match auth.address_spaces[start.address_space.slot as usize] {
            AddressSpaceSlot::Live { root, layout, .. } => (root, layout),
            _ => unreachable!("fixture process must own a Live AddressSpace"),
        };
        let stack = *layout_record(&layout, testutil::FIXTURE_STACK).unwrap();
        let (initial_start, _) = initial_mapped_range(&stack).unwrap();
        let growth_va = initial_start - vm::PAGE_SIZE;
        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        auth.begin_reclaim(process, exit).unwrap();
        let baseline = auth
            .prepare_reclaim_address_space_vm_seed(process, exit, &TestResidentPageLifecycle)
            .unwrap();
        auth.vm
            .map_4k(
                root,
                growth_va,
                vm::PagePerms {
                    read: true,
                    write: true,
                    execute: false,
                },
            )
            .unwrap();
        let grown = auth
            .prepare_reclaim_address_space_vm_seed(process, exit, &TestResidentPageLifecycle)
            .unwrap();
        assert_eq!(
            grown.resident_vm_leaf_count(),
            baseline.resident_vm_leaf_count() + 1
        );
        assert_ne!(
            grown.resident_vm_leaf_digest(),
            baseline.resident_vm_leaf_digest()
        );

        let mut auth = Auth::new(NoopPublication::new());
        let (process, _, _, _) = live(&mut auth);
        let start = auth.start_fact(process).unwrap();
        let (root, layout) = match auth.address_spaces[start.address_space.slot as usize] {
            AddressSpaceSlot::Live { root, layout, .. } => (root, layout),
            _ => unreachable!("fixture process must own a Live AddressSpace"),
        };
        let entry = layout_record(&layout, testutil::FIXTURE_ENTRY).unwrap();
        let entry_va = record_pages(entry).next().unwrap();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        auth.begin_reclaim(process, exit).unwrap();
        let baseline = auth
            .prepare_reclaim_address_space_vm_seed(process, exit, &TestResidentPageLifecycle)
            .unwrap();
        let previous_page = auth.vm.unmap_4k(root, entry_va).unwrap();
        auth.vm
            .map_resident_4k(
                root,
                entry_va,
                vm::ResolvedResidentPage::for_test(0x5A5A),
                vm::PagePerms {
                    read: true,
                    write: false,
                    execute: true,
                },
            )
            .unwrap();
        let remapped_page = auth.vm.query_resident(root, entry_va).unwrap().unwrap();
        assert_ne!(previous_page, remapped_page);
        let remapped = auth
            .prepare_reclaim_address_space_vm_seed(process, exit, &TestResidentPageLifecycle)
            .unwrap();
        assert_eq!(
            remapped.resident_vm_leaf_count(),
            baseline.resident_vm_leaf_count()
        );
        assert_ne!(
            remapped.resident_vm_leaf_digest(),
            baseline.resident_vm_leaf_digest()
        );

        let mut auth = Auth::new(NoopPublication::new());
        let (process, _, _, _) = live(&mut auth);
        let start = auth.start_fact(process).unwrap();
        let (root, layout) = match auth.address_spaces[start.address_space.slot as usize] {
            AddressSpaceSlot::Live { root, layout, .. } => (root, layout),
            _ => unreachable!("fixture process must own a Live AddressSpace"),
        };
        let entry = layout_record(&layout, testutil::FIXTURE_ENTRY).unwrap();
        let entry_va = record_pages(entry).next().unwrap();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        auth.begin_reclaim(process, exit).unwrap();
        auth.vm
            .protect_4k(
                root,
                entry_va,
                vm::PagePerms {
                    read: true,
                    write: true,
                    execute: false,
                },
            )
            .unwrap();
        assert_eq!(
            auth.prepare_reclaim_address_space_vm_seed(process, exit, &TestResidentPageLifecycle)
                .err(),
            Some(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn prepared_address_space_reclaim_proves_zero_reference_subset_and_is_stable() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, resident, _) = resident_backed_live(&mut auth);
        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        auth.begin_reclaim(process, exit).unwrap();
        let prepared = auth
            .prepare_reclaim_address_space(process, exit, &resident)
            .unwrap();
        let prepared_again = auth
            .prepare_reclaim_address_space(process, exit, &resident)
            .unwrap();

        assert_eq!(prepared.seed.process(), process);
        assert_eq!(prepared.seed.exit(), exit);
        assert!(prepared.leaf_count > 0);
        assert_eq!(prepared.leaf_count, prepared.seed.resident_vm_leaf_count());
        assert_eq!(prepared.unique_page_count, prepared.scrub_page_count);
        assert_eq!(prepared.page_set_digest, prepared_again.page_set_digest);
        assert_eq!(prepared.prepare_digest, prepared_again.prepare_digest);
        assert_eq!(prepared.leaf_count, prepared_again.leaf_count);
        assert_eq!(prepared.unique_page_count, prepared_again.unique_page_count);
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::Reclaiming)
        );
    }

    #[test]
    fn d130_local_detach_enters_awaiting_scrub_and_closes_translation_once() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, mut resident, _) = resident_backed_live(&mut auth);
        let start = auth.start_fact(process).unwrap();
        let space = ObjectRef::new(
            HandleType::AddressSpace,
            start.address_space.slot,
            start.address_space.generation,
        )
        .unwrap();
        let root = match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::Live { root, .. } => root,
            _ => unreachable!("fixture process must own a Live AddressSpace"),
        };
        let first_va = auth.vm.first_4k_leaf(root).unwrap().unwrap().0;
        let before = auth.test_translation_closures();
        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        auth.begin_reclaim(process, exit).unwrap();
        auth.detach_reclaim_address_space_zero_reference(process, exit, &mut resident)
            .unwrap();
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::DetachedAwaitingScrub)
        );
        assert_eq!(auth.vm.query_perms(root, first_va), Ok(None));
        assert_eq!(auth.vm.first_4k_leaf(root), Ok(None));
        assert_eq!(auth.test_translation_closures(), before + 1);
        assert_eq!(
            auth.next_resident_scrub_request(
                process,
                ExitOperationId::new(exit.raw() + 1).unwrap(),
                &resident,
            ),
            Err(KernelStatus::StalePermit)
        );
        let progress = |auth: &Auth| match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::DetachedAwaitingScrub {
                next_scrub_page_slot,
                scrubbed_page_count,
                scrubbed_digest,
                remaining_scrub_page_count,
                ..
            } => (
                next_scrub_page_slot,
                scrubbed_page_count,
                scrubbed_digest,
                remaining_scrub_page_count,
            ),
            _ => unreachable!("D130 scrub progress must retain its detached AddressSpace"),
        };
        let mut scrubbed = 0u32;
        loop {
            let request = auth
                .next_resident_scrub_request(process, exit, &resident)
                .unwrap();
            let Some(request) = request else { break };
            assert_eq!(
                auth.next_resident_scrub_request(process, exit, &resident)
                    .unwrap(),
                Some(request)
            );
            let wrong = ScrubbedResidentReceipt::from_hivebase(
                request.page(),
                request.backing_operation().checked_add(1).unwrap(),
            )
            .unwrap();
            let before_wrong = progress(&auth);
            let (status, wrong) = auth
                .commit_resident_scrub(process, exit, &mut resident, wrong)
                .unwrap_err();
            assert_eq!(status, KernelStatus::OperationDenied);
            assert_eq!(progress(&auth), before_wrong);
            assert_eq!(wrong.page(), request.page());
            assert_eq!(
                wrong.backing_operation(),
                request.backing_operation().checked_add(1).unwrap()
            );
            assert_eq!(
                auth.next_resident_scrub_request(process, exit, &resident)
                    .unwrap(),
                Some(request)
            );
            let exact =
                ScrubbedResidentReceipt::from_hivebase(request.page(), request.backing_operation())
                    .unwrap();
            auth.commit_resident_scrub(process, exit, &mut resident, exact)
                .unwrap();
            if scrubbed == 0 {
                let after_first = progress(&auth);
                let replay = ScrubbedResidentReceipt::from_hivebase(
                    request.page(),
                    request.backing_operation(),
                )
                .unwrap();
                let (status, replay) = auth
                    .commit_resident_scrub(process, exit, &mut resident, replay)
                    .unwrap_err();
                assert_eq!(status, KernelStatus::OperationDenied);
                assert_eq!(replay.page(), request.page());
                assert_eq!(replay.backing_operation(), request.backing_operation());
                assert_eq!(progress(&auth), after_first);
            }
            scrubbed += 1;
        }
        assert!(scrubbed > 0);
        assert_eq!(
            auth.next_resident_scrub_request(process, exit, &resident)
                .unwrap(),
            None
        );
        match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::DetachedAwaitingScrub {
                detached_page_count,
                scrubbed_page_count,
                remaining_scrub_page_count,
                ..
            } => {
                assert_eq!(scrubbed_page_count, detached_page_count);
                assert_eq!(remaining_scrub_page_count, 0);
            }
            _ => unreachable!("completed scrub must retain the empty root until atomic cutover"),
        }
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::DetachedAwaitingScrub)
        );
        assert_eq!(
            auth.reclaim_address_space_with_resident(start.address_space, &mut resident),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn d130_local_detach_counts_one_page_with_two_gva_attachments_once() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, mut resident, layout) =
            resident_backed_live_with_entry_alias(&mut auth, true);
        let start = auth.start_fact(process).unwrap();
        let space = ObjectRef::new(
            HandleType::AddressSpace,
            start.address_space.slot,
            start.address_space.generation,
        )
        .unwrap();
        let root = match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::Live { root, .. } => root,
            _ => unreachable!("fixture process must own a Live AddressSpace"),
        };
        let entry = layout_record(&layout, testutil::FIXTURE_ENTRY).unwrap();
        let alias = layout_record(&layout, 402).unwrap();
        let aliased_page = auth.vm.query_resident(root, entry.base).unwrap().unwrap();
        assert_eq!(
            auth.vm.query_resident(root, alias.base),
            Ok(Some(aliased_page)),
            "the fixture must map one resident page at two distinct GVAs"
        );
        let expected_leaf_count = layout
            .mappings
            .iter()
            .flatten()
            .map(|record| {
                let (start, end) = initial_mapped_range(record).unwrap();
                (end - start) / vm::PAGE_SIZE
            })
            .sum::<u64>();
        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        auth.begin_reclaim(process, exit).unwrap();
        auth.detach_reclaim_address_space_zero_reference(process, exit, &mut resident)
            .unwrap();

        let expected_unique_pages = match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::DetachedAwaitingScrub {
                reclaim,
                detached_page_count,
                detached_attachment_count,
                ..
            } => {
                assert_eq!(u64::from(reclaim.leaf_count), expected_leaf_count);
                assert_eq!(reclaim.unique_page_count + 1, reclaim.leaf_count);
                assert_eq!(detached_page_count, reclaim.unique_page_count);
                assert_eq!(detached_attachment_count, reclaim.leaf_count);
                reclaim.unique_page_count
            }
            _ => unreachable!("aliased detach must await scrub"),
        };
        assert_eq!(auth.vm.first_4k_leaf(root), Ok(None));
        assert_eq!(
            resident.authorize_install(aliased_page),
            Err(KernelStatus::StaleHandle)
        );
        let mut scrubbed_pages = 0u32;
        while let Some(request) = auth
            .next_resident_scrub_request(process, exit, &resident)
            .unwrap()
        {
            let receipt =
                ScrubbedResidentReceipt::from_hivebase(request.page(), request.backing_operation())
                    .unwrap();
            auth.commit_resident_scrub(process, exit, &mut resident, receipt)
                .unwrap();
            scrubbed_pages += 1;
        }
        assert_eq!(scrubbed_pages, expected_unique_pages);
        assert_eq!(
            auth.next_resident_scrub_request(process, exit, &resident),
            Ok(None)
        );
    }

    #[test]
    fn d130_local_detach_empty_address_space_still_closes_translation() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, _, _, _) = live(&mut auth);
        let start = auth.start_fact(process).unwrap();
        let space = ObjectRef::new(
            HandleType::AddressSpace,
            start.address_space.slot,
            start.address_space.generation,
        )
        .unwrap();
        let root = match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::Live { root, .. } => root,
            _ => unreachable!("fixture process must own a Live AddressSpace"),
        };
        // Convert the fixture into an empty teardown-only layout and exercise the real
        // lifecycle composite, rather than testing the VM primitive in isolation.
        while let Some((va, _)) = auth.vm.first_4k_leaf(root).unwrap() {
            auth.vm.unmap_4k(root, va).unwrap();
        }
        if let AddressSpaceSlot::Live { layout, .. } = &mut auth.address_spaces[space.slot as usize]
        {
            layout.mappings = [None; MAX_LAYOUT_MAPPINGS];
        } else {
            unreachable!("fixture process must own a Live AddressSpace");
        }
        let before = auth.test_translation_closures();
        let mut resident: ResidentPageAuthority<1, 1> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        auth.begin_reclaim(process, exit).unwrap();
        auth.detach_reclaim_address_space_zero_reference(process, exit, &mut resident)
            .unwrap();
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::DetachedAwaitingScrub)
        );
        match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::DetachedAwaitingScrub {
                detached_page_count,
                detached_attachment_count,
                resident_detach_digest,
                next_scrub_page_slot,
                scrubbed_page_count,
                remaining_scrub_page_count,
                ..
            } => {
                assert_eq!(detached_page_count, 0);
                assert_eq!(detached_attachment_count, 0);
                assert_ne!(resident_detach_digest, [0; 32]);
                assert_eq!(next_scrub_page_slot, 0);
                assert_eq!(scrubbed_page_count, 0);
                assert_eq!(remaining_scrub_page_count, 0);
            }
            _ => unreachable!("empty detach must await scrub"),
        }
        assert_eq!(auth.vm.first_4k_leaf(root), Ok(None));
        assert_eq!(auth.test_translation_closures(), before + 1);
        assert_eq!(
            auth.next_resident_scrub_request(process, exit, &resident),
            Ok(None)
        );
    }

    #[test]
    fn d130_local_detach_active_process_has_no_effect() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, mut resident, _) = resident_backed_live(&mut auth);
        let start = auth.start_fact(process).unwrap();
        let space = ObjectRef::new(
            HandleType::AddressSpace,
            start.address_space.slot,
            start.address_space.generation,
        )
        .unwrap();
        let root = match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::Live { root, .. } => root,
            _ => unreachable!("fixture process must own a Live AddressSpace"),
        };
        auth.adopt_schedulable_harts(0b1).unwrap();
        auth.switch_address_space(None, Some(space), 0, |_| {})
            .unwrap();
        let before = auth.test_translation_closures();
        let first = auth.vm.first_4k_leaf(root).unwrap();
        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        auth.begin_reclaim(process, exit).unwrap();
        assert_eq!(
            auth.detach_reclaim_address_space_zero_reference(process, exit, &mut resident),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::Frozen)
        );
        assert_eq!(auth.vm.first_4k_leaf(root), Ok(first));
        assert_eq!(auth.test_translation_closures(), before);
        auth.switch_address_space(Some(space), None, 0, |_| {})
            .unwrap();
    }

    #[test]
    fn prepared_address_space_reclaim_rejects_vm_leaf_without_matching_resident_fact() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, resident, layout) = resident_backed_live(&mut auth);
        let start = auth.start_fact(process).unwrap();
        let (root, entry) = match auth.address_spaces[start.address_space.slot as usize] {
            AddressSpaceSlot::Live { root, .. } => (
                root,
                *layout_record(&layout, testutil::FIXTURE_ENTRY).unwrap(),
            ),
            _ => unreachable!("fixture process must own a Live AddressSpace"),
        };
        let entry_va = record_pages(&entry).next().unwrap();
        let original_page = auth.vm.unmap_4k(root, entry_va).unwrap();
        auth.vm
            .map_resident_4k(
                root,
                entry_va,
                vm::ResolvedResidentPage::for_test(0xD130_0001),
                vm::PagePerms {
                    read: true,
                    write: false,
                    execute: true,
                },
            )
            .unwrap();
        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        auth.begin_reclaim(process, exit).unwrap();
        assert!(matches!(
            auth.prepare_reclaim_address_space(process, exit, &resident),
            Err(KernelStatus::StaleHandle)
        ));
        assert_ne!(
            auth.vm.query_resident(root, entry_va).unwrap().unwrap(),
            original_page
        );
    }

    #[test]
    fn prepared_address_space_reclaim_rejects_record_outside_dynamic_leaf() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, resident, layout) = resident_backed_live(&mut auth);
        let start = auth.start_fact(process).unwrap();
        let root = match auth.address_spaces[start.address_space.slot as usize] {
            AddressSpaceSlot::Live { root, .. } => root,
            _ => unreachable!("fixture process must own a Live AddressSpace"),
        };
        let outside_va = layout.seal.layout_window_start - vm::PAGE_SIZE;
        auth.vm
            .map_resident_4k(
                root,
                outside_va,
                vm::ResolvedResidentPage::for_test(0xD130_0002),
                vm::PagePerms {
                    read: true,
                    write: false,
                    execute: true,
                },
            )
            .unwrap();
        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        auth.begin_reclaim(process, exit).unwrap();
        assert!(auth
            .prepare_reclaim_address_space(process, exit, &resident)
            .is_err());
    }

    #[test]
    fn prepared_address_space_reclaim_rejects_resident_attachment_without_vm_leaf() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, resident, layout) = resident_backed_live(&mut auth);
        let start = auth.start_fact(process).unwrap();
        let root = match auth.address_spaces[start.address_space.slot as usize] {
            AddressSpaceSlot::Live { root, .. } => root,
            _ => unreachable!("fixture process must own a Live AddressSpace"),
        };
        let entry = *layout_record(&layout, testutil::FIXTURE_ENTRY).unwrap();
        let entry_va = record_pages(&entry).next().unwrap();
        auth.vm.unmap_4k(root, entry_va).unwrap();
        assert!(matches!(auth.vm.query_resident(root, entry_va), Ok(None)));

        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        auth.begin_reclaim(process, exit).unwrap();
        assert!(auth
            .prepare_reclaim_address_space(process, exit, &resident)
            .is_err());
    }

    #[test]
    fn device_pte_transaction_is_separate_atomic_and_receipt_gates_d90() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, _, _, _) = live(&mut auth);
        let space = auth.start_fact(process).unwrap().address_space;
        let root = match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::Live { root, .. } => root,
            _ => panic!("fixture process must own a Live AddressSpace"),
        };
        let attachment = DeviceAttachmentId {
            slot: 3,
            generation: 7,
            kind: DeviceAttachmentKind::Mmio,
        };
        let mapping = DeviceMappingId::new(11).unwrap();
        let reservation = VirtualLayoutReservationId::new(0, 1).unwrap();
        let gva = 0x0000_5000_0000;
        let length = 2 * vm::PAGE_SIZE;

        // 初始 MappingRecord/guard 与 device-only mapping 永远分域，且当前
        // C2 profile 的单事务页数 ceiling 在任何 VM reservation 前拒绝。
        let initial_base = match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::Live { layout, .. } => {
                layout.mappings[0].expect("fixture entry").base
            }
            _ => unreachable!(),
        };
        assert_eq!(
            auth.project_device_layout_reservation(
                space,
                reservation,
                initial_base,
                vm::PAGE_SIZE,
                true,
            )
            .err(),
            Some(KernelStatus::OperationDenied)
        );
        assert_eq!(
            auth.project_device_layout_reservation(
                space,
                reservation,
                0x0000_3000_0000,
                vm::PAGE_SIZE,
                true,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            auth.project_device_layout_reservation(
                space,
                VirtualLayoutReservationId::new(1, 1).unwrap(),
                gva,
                (MAX_DEVICE_MAPPING_PAGES as u64 + 1) * vm::PAGE_SIZE,
                true,
            )
            .err(),
            Some(KernelStatus::ResourceExhausted)
        );
        let unused = VirtualLayoutReservationId::new(1, 1).unwrap();
        auth.project_device_layout_reservation(
            space,
            unused,
            gva + 32 * vm::PAGE_SIZE,
            vm::PAGE_SIZE,
            false,
        )
        .unwrap();
        assert_eq!(
            auth.observe_device_layout_reservation(space, unused)
                .unwrap()
                .phase,
            MemoryControlDeviceLayoutPhase::DeviceReserved
        );
        auth.release_unconsumed_device_layout_reservation(space, unused)
            .unwrap();
        assert_eq!(
            auth.observe_device_layout_reservation(space, unused)
                .unwrap()
                .phase,
            MemoryControlDeviceLayoutPhase::Released
        );
        auth.release_unconsumed_device_layout_reservation(space, unused)
            .unwrap();
        let foreign_space = AddressSpaceId::new(space.slot + 1, space.generation).unwrap();
        assert_eq!(
            auth.acknowledge_device_layout_release(foreign_space, unused),
            Err(KernelStatus::StalePermit)
        );
        auth.acknowledge_device_layout_release(space, unused)
            .unwrap();
        assert_eq!(
            auth.observe_device_layout_reservation(space, unused)
                .unwrap()
                .phase,
            MemoryControlDeviceLayoutPhase::Released
        );
        assert_eq!(
            auth.acknowledge_device_layout_release(foreign_space, unused),
            Err(KernelStatus::StalePermit)
        );
        auth.acknowledge_device_layout_release(space, unused)
            .unwrap();
        assert_eq!(
            auth.project_device_layout_reservation(
                space,
                unused,
                gva + 32 * vm::PAGE_SIZE,
                vm::PAGE_SIZE,
                false,
            ),
            Err(KernelStatus::StaleHandle)
        );
        let unused_next = VirtualLayoutReservationId::new(1, 2).unwrap();
        auth.project_device_layout_reservation(
            space,
            unused_next,
            gva + 32 * vm::PAGE_SIZE,
            vm::PAGE_SIZE,
            false,
        )
        .unwrap();
        auth.release_unconsumed_device_layout_reservation(space, unused_next)
            .unwrap();
        auth.acknowledge_device_layout_release(space, unused_next)
            .unwrap();
        auth.project_device_layout_reservation(space, reservation, gva, length, true)
            .unwrap();

        // Prepared 只占页表路径/owner ledger，硬件尚不可见；abort 精确归还
        // 页表容量与 outer record，随后同一 identity 可以重新准备。
        let free_before = auth.vm.free_pages();
        let prepared = auth
            .prepare_device_mapping(space, reservation, attachment, mapping, gva, length, true)
            .unwrap();
        assert_eq!(
            auth.observe_device_layout_reservation(space, reservation)
                .unwrap(),
            MemoryControlDeviceLayoutObservation::new(
                MemoryControlDeviceLayoutPhase::Prepared,
                Some(attachment.slot),
                Some(attachment.generation),
                Some(mapping.raw()),
            )
            .unwrap()
        );
        assert_eq!(auth.vm.query_perms(root, gva), Ok(None));
        assert_eq!(
            auth.prepare_device_mapping(
                space,
                reservation,
                attachment,
                mapping,
                gva + 4 * vm::PAGE_SIZE,
                vm::PAGE_SIZE,
                false,
            )
            .err(),
            Some(KernelStatus::StalePermit)
        );
        auth.abort_prepared_device_mapping(prepared);
        assert_eq!(auth.vm.free_pages(), free_before);
        assert_eq!(
            auth.observe_device_layout_reservation(space, reservation)
                .unwrap()
                .phase,
            MemoryControlDeviceLayoutPhase::DeviceReserved
        );

        let prepared = auth
            .prepare_device_mapping(space, reservation, attachment, mapping, gva, length, true)
            .unwrap();
        let resolved = auth
            .resolve_committed_device_aperture(&prepared, 0x0000_0000_9000_0000)
            .unwrap();
        auth.commit_prepared_device_mapping(prepared, resolved);
        assert_eq!(
            auth.observe_device_layout_reservation(space, reservation)
                .unwrap()
                .phase,
            MemoryControlDeviceLayoutPhase::DeviceLive
        );
        let owner =
            vm::DevicePteOwner::new(attachment.slot, attachment.generation, mapping.raw()).unwrap();
        assert_eq!(auth.vm.query_device_owner(root, gva), Ok(Some(owner)));
        assert_eq!(
            auth.vm.query_perms(root, gva),
            Ok(Some(vm::PagePerms {
                read: true,
                write: true,
                execute: false,
            }))
        );
        assert_eq!(
            auth.vm.unmap_4k(root, gva),
            Err(vm::VmError::LeafOwnerMismatch)
        );
        assert_eq!(
            auth.vm.protect_4k(
                root,
                gva,
                vm::PagePerms {
                    read: true,
                    write: false,
                    execute: false,
                }
            ),
            Err(vm::VmError::LeafOwnerMismatch)
        );

        // exit 冻结不自动伪造设备清理；Live device record、VS 已撤但尚无 HS
        // receipt 的 record 都必须分别阻止 D90。
        auth.declare_exit(
            process,
            exit_id(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        let resident = TestResidentPageLifecycle;
        assert_eq!(
            auth.preflight_reclaim_address_space(space, &resident),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            auth.prepare_device_mapping_detach(
                space,
                reservation,
                attachment,
                DeviceMappingId::new(12).unwrap(),
            )
            .err(),
            Some(KernelStatus::StaleHandle)
        );
        let detach_plan = auth
            .prepare_device_mapping_detach(space, reservation, attachment, mapping)
            .unwrap();
        let detached = auth.commit_device_mapping_detach(detach_plan);
        assert_eq!(
            auth.observe_device_layout_reservation(space, reservation)
                .unwrap()
                .phase,
            MemoryControlDeviceLayoutPhase::DeviceClosing
        );
        assert_eq!(auth.vm.query_perms(root, gva), Ok(None));
        assert_eq!(
            auth.preflight_reclaim_address_space(space, &resident),
            Err(KernelStatus::OperationDenied)
        );
        auth.finish_device_mapping_detach(detached);
        assert_eq!(
            auth.observe_device_layout_reservation(space, reservation)
                .unwrap()
                .phase,
            MemoryControlDeviceLayoutPhase::Released
        );
        assert_eq!(
            auth.preflight_reclaim_address_space(space, &resident),
            Err(KernelStatus::OperationDenied)
        );
        auth.acknowledge_device_layout_release(space, reservation)
            .unwrap();
        auth.acknowledge_device_layout_release(space, reservation)
            .unwrap();
        assert_eq!(
            auth.preflight_reclaim_address_space(space, &resident),
            Ok(())
        );
    }

    #[test]
    fn ipc_reclaim_receipt_is_required_only_after_provider_is_marked() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, _, _, _) = live(&mut auth);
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
        let wrong_provider = ObjectRef::new(
            HandleType::Process,
            process.slot.checked_add(1).unwrap(),
            process.generation,
        )
        .unwrap();
        let wrong_receipt = IpcReclaimReceipt::for_test(wrong_provider);
        assert_eq!(
            auth.record_ipc_reclaim_receipt(process, exit_id(), &wrong_receipt),
            Err(KernelStatus::StalePermit)
        );
        let ipc_receipt = IpcReclaimReceipt::for_test(process);
        auth.record_ipc_reclaim_receipt(process, exit_id(), &ipc_receipt)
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
    fn activation_composite_preflights_local_state_and_consumes_one_exact_gateway_operation() {
        type Objects = ObjectAuthority<1, 64, 2, 4>;

        let mut auth = Auth::new(NoopPublication::new());
        let (driver_and_resource_service, _, _, _) = live(&mut auth);
        let principal = auth
            .device_activation_principal(driver_and_resource_service)
            .unwrap();
        let policy = DeviceActivationPolicyReceipt::from_trusted_policy(principal, 41).unwrap();
        let physical = PhysicalDeviceId::new(2, 3).unwrap();
        let mut permits = DeviceActivationPermitArena::<2>::new();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(90).unwrap();
        let permit = permits
            .seal(
                &mut operations,
                policy,
                principal,
                physical,
                1,
                grant(DEVICE_CONTROL, 0),
            )
            .unwrap();
        let mut objects = Objects::new();
        let mut gateway = DeviceGatewaySession::new(ActivationTransport {
            calls: 0,
            physical,
            lease: DeviceLeaseId::new(1, 5).unwrap(),
            workspace: WorkspaceResourceIdentity::new(7, 9).unwrap(),
        });

        let outcome = activate_device(
            &mut gateway,
            &mut permits,
            &mut auth,
            &mut objects,
            permit,
            driver_and_resource_service,
            Deadline::new(50, 3),
        )
        .unwrap();
        assert_eq!(outcome.policy_revision, 41);
        assert_eq!(outcome.gateway_operation.raw(), 90);
        assert_eq!(outcome.lease_epoch, 13);
        assert_eq!(
            auth.handles(driver_and_resource_service)
                .unwrap()
                .resolve(outcome.handle, HandleType::Device, DEVICE_CONTROL)
                .map(|capability| capability.object),
            Ok(outcome.device)
        );
        let binding = objects.devices().binding(outcome.device).unwrap();
        assert_eq!(binding.driver, driver_and_resource_service);
        assert_eq!(binding.driver_lifecycle_epoch, principal.lifecycle_epoch);
        assert_eq!(binding.address_space, principal.address_space);
        assert_eq!(binding.physical_device, physical);
        assert_eq!(binding.hivebase_workspace.generation(), 9);

        // permit retry 只返回原结果，不再次进入 HiveBase 或签发第二个 handle。
        let repeated = activate_device(
            &mut gateway,
            &mut permits,
            &mut auth,
            &mut objects,
            permit,
            driver_and_resource_service,
            Deadline::new(51, 3),
        )
        .unwrap();
        assert_eq!(repeated, outcome);
        assert_eq!(gateway.into_inner().calls, 6);
        assert_eq!(objects.devices().reference_count(outcome.device), Ok(1));
        assert_eq!(
            auth.handles(driver_and_resource_service)
                .unwrap()
                .occupied(),
            1
        );
    }

    #[test]
    fn activation_local_capacity_failure_never_calls_hivebase() {
        type Objects = ObjectAuthority<1, 64, 1, 1>;

        let mut auth = Auth::new(NoopPublication::new());
        let (driver_and_resource_service, _, _, _) = live(&mut auth);
        for slot in 0..4 {
            auth.install_live(
                driver_and_resource_service,
                object(HandleType::File, 40 + slot, 1),
                grant(READ, 0),
            )
            .unwrap();
        }
        let principal = auth
            .device_activation_principal(driver_and_resource_service)
            .unwrap();
        let policy = DeviceActivationPolicyReceipt::from_trusted_policy(principal, 42).unwrap();
        let physical = PhysicalDeviceId::new(3, 4).unwrap();
        let mut permits = DeviceActivationPermitArena::<1>::new();
        let mut operations = DeviceGatewayOperationAuthority::from_floor_for_test(100).unwrap();
        let permit = permits
            .seal(
                &mut operations,
                policy,
                principal,
                physical,
                1,
                grant(DEVICE_CONTROL, 0),
            )
            .unwrap();
        let mut objects = Objects::new();
        let mut gateway = DeviceGatewaySession::new(ActivationTransport {
            calls: 0,
            physical,
            lease: DeviceLeaseId::new(1, 6).unwrap(),
            workspace: WorkspaceResourceIdentity::new(7, 9).unwrap(),
        });

        assert_eq!(
            activate_device(
                &mut gateway,
                &mut permits,
                &mut auth,
                &mut objects,
                permit,
                driver_and_resource_service,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::HandleTableFull)
        );
        assert_eq!(gateway.into_inner().calls, 0);
        assert!(permits
            .prepared(permit, driver_and_resource_service)
            .is_ok());
    }

    #[test]
    fn device_activation_binds_exact_live_process_and_d90_requires_typed_teardown() {
        type Objects = ObjectAuthority<1, 64, 2, 4>;

        let mut auth = Auth::new(NoopPublication::new());
        let (process, _, _, _) = live(&mut auth);
        let fact = auth.start_fact(process).unwrap();
        let mut objects = Objects::new();
        let lease = DeviceLeaseId::new(1, 1).unwrap();
        let physical_grant = PhysicalDeviceLeaseGrant::new(
            PhysicalDeviceId::new(1, 1).unwrap(),
            lease,
            7,
            11,
            DeviceClass::Block,
            DmaIsolation::NoIommuBounce,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            1,
            [
                DeviceWindowGrant::new(0, 1, true).unwrap(),
                DeviceWindowGrant::unused(),
                DeviceWindowGrant::unused(),
                DeviceWindowGrant::unused(),
            ],
        )
        .unwrap();
        let receipt = DeviceLeaseReceipt::from_gateway_grant(
            physical_grant,
            process,
            fact.lifecycle_epoch,
            fact.context.workspace.workspace,
            fact.address_space,
            1,
            RevocationStamp::new(11, 9),
        )
        .unwrap();
        let device = objects.mint_device(receipt).unwrap();
        let handle = auth
            .install_device_live(
                process,
                device,
                grant(READ, 0),
                Deadline::new(50, 3),
                &objects,
            )
            .unwrap();
        assert_eq!(
            auth.handles(process)
                .unwrap()
                .resolve(handle, HandleType::Device, READ)
                .map(|capability| capability.object),
            Ok(device)
        );

        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        finish_reclaim(&mut auth, process, exit);
        assert_eq!(
            auth.finalize(process, exit, &mut objects),
            Err(KernelStatus::StalePermit)
        );

        let mut device_operations =
            DeviceGatewayOperationAuthority::from_floor_for_test(100).unwrap();
        let revoke = objects
            .devices_mut()
            .begin_device_revoke(device, process, exit, &mut device_operations)
            .unwrap();
        let binding = objects.devices().binding(device).unwrap();
        let stopped = PhysicalDeviceStoppedGrant::new(
            binding.physical_device,
            binding.lease,
            binding.lease_epoch,
            binding.resource_revision,
            revoke.operation,
        )
        .unwrap();
        objects
            .devices_mut()
            .record_device_released(
                device,
                DeviceReleasedReceipt::from_hivebase_grant(
                    PhysicalDeviceReleasedGrant::new(stopped),
                    device,
                    revoke.operation,
                )
                .unwrap(),
            )
            .unwrap();
        let device_receipt = objects
            .devices_mut()
            .finish_driver_revoke(process, exit)
            .unwrap();
        auth.record_device_reclaim_receipt(process, exit, device_receipt, &mut objects)
            .unwrap();
        auth.finalize(process, exit, &mut objects).unwrap();
        let completion = auth.completion_record(process).unwrap();
        assert!(completion.device_reclaimed);
        assert_eq!(
            objects.device_references(device),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn unmarked_process_rejects_an_ipc_receipt() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, _, _, _) = live(&mut auth);
        auth.declare_exit(
            process,
            exit_id(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        auth.begin_reclaim(process, exit_id()).unwrap();
        let ipc_receipt = IpcReclaimReceipt::for_test(process);
        assert_eq!(
            auth.record_ipc_reclaim_receipt(process, exit_id(), &ipc_receipt),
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
        let mut auth = Auth::new(NoopPublication::new());
        let (process, thread, _, _) = live(&mut auth);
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
            &mut FakeObjects::new(),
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
    fn live_d90_requires_exact_wait_binding_but_start_failed_does_not() {
        let mut live_auth = Auth::new(NoopPublication::new());
        let (live_process, live_thread, _, _) = live(&mut live_auth);
        let mut waits = WaitCore::<2, 4, 4>::new();
        assert_eq!(
            live_auth.declare_exit_with_waits(
                live_process,
                exit_id(),
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
                &mut FakeObjects::new(),
                &mut waits,
            ),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            live_auth.process_lifecycle(live_process),
            Ok(ProcessLifecycle::Live)
        );
        assert_eq!(
            live_auth.thread_lifecycle(live_thread),
            Ok(ThreadLifecycle::Ready)
        );

        // terminal abort 的 Created Thread 从未发布到 WaitCore；D90 必须允许
        // 该 StartFailed 路径在空 WaitCore 上完成 freeze。
        let mut failed_auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, failed_process, failed_permit) = prepared(&mut failed_auth, &mut source);
        failed_auth
            .close_permit(&mut source, failed_permit, &mut FakeObjects::new())
            .unwrap();
        failed_auth
            .declare_exit_with_waits(
                failed_process,
                exit_id(),
                TerminationCause::StartFailed,
                TerminationActor::Kernel,
                0,
                &mut FakeObjects::new(),
                &mut waits,
            )
            .unwrap();
    }

    #[test]
    fn start_failed_uses_the_same_d90_path() {
        // Draft 直接 abort：无 AddressSpace，D90 不需要 AS receipt。
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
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
    fn prepared_abort_keeps_address_space_until_d90_finalize() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        let thread = auth.initial_thread(process).unwrap();
        auth.close_permit(&mut source, permit, &mut FakeObjects::new())
            .unwrap();
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
        assert_eq!(auth.thread_lifecycle(thread), Ok(ThreadLifecycle::Created));
        let fact = auth
            .declare_exit(
                process,
                exit_id(),
                TerminationCause::StartFailed,
                TerminationActor::Kernel,
                0,
            )
            .unwrap();
        // AddressSpace 仍由 Draft Process 所有，abort 不返还 assembler。
        assert_eq!(fact.address_space, Some(AddressSpaceId::new(0, 1).unwrap()));
        auth.begin_reclaim(process, exit_id()).unwrap();
        auth.record_reclaim_receipt(process, exit_id(), ReclaimDomain::HandleTable)
            .unwrap();
        assert_eq!(
            auth.finalize(process, exit_id(), &mut FakeObjects::new()),
            Err(KernelStatus::StalePermit)
        );
        auth.record_reclaim_receipt(process, exit_id(), ReclaimDomain::AddressSpace)
            .unwrap();
        let finalized = auth
            .finalize(process, exit_id(), &mut FakeObjects::new())
            .unwrap();
        assert_eq!(finalized.threads_released, 1);
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::Completed)
        );
    }

    #[test]
    fn freeze_closes_the_live_attachment_gate() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, _, _, _) = live(&mut auth);
        auth.declare_exit(
            process,
            exit_id(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        assert_eq!(
            auth.install_live(process, object(HandleType::File, 1, 1), grant(READ, 0)),
            Err(KernelStatus::ProcessExiting)
        );
    }

    #[test]
    fn live_install_wins_the_freeze_race_and_enters_the_snapshot() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, _, _, _) = live(&mut auth);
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
        let mut auth = Auth::new(NoopPublication::new());
        let authority = auth
            .mint_launch_authority(LaunchAuthorityScope {
                draft_budget: 4,
                ..testutil::fixture_scope(package())
            })
            .unwrap();
        for cycle in 0..3 {
            // 每轮使用独立 caller table：a1/a2 安装会累积。
            let mut source: HandleTable<4> = HandleTable::new();
            let space = auth
                .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
                .unwrap();
            let PreparedLaunch { process, permit } = testutil::prepare_launch(
                &mut auth,
                &mut source,
                authority,
                space,
                &testutil::fixture_words(launch(), assembly(), package()),
            )
            .unwrap();
            let process = testutil::resolve_ref(&source, process, HandleType::Process).unwrap();
            let permit = testutil::resolve_ref(&source, permit, HandleType::StartPermit).unwrap();
            commit(&mut auth, &mut source, permit, &mut FakeObjects::new()).unwrap();
            let exit = ExitOperationId::new(90 + cycle).unwrap();
            auth.declare_exit(
                process,
                exit,
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
            )
            .unwrap();
            finish_reclaim(&mut auth, process, exit);
            auth.finalize(process, exit, &mut FakeObjects::new())
                .unwrap();
        }
        assert_eq!(auth.authority_usage(authority), Ok((4, 0)));
    }

    #[test]
    fn sealed_caller_comes_from_startcommit_and_rejects_payload_guesses() {
        let mut auth = Auth::new(NoopPublication::new());
        let (process, _, _, _) = live(&mut auth);
        let sealed = auth.sealed_caller(process).unwrap();
        assert_eq!(sealed.process, process);
        assert_eq!(
            sealed.subject,
            ExecutionSubject::User(UserId::new(10).unwrap())
        );
        assert_eq!(sealed.workspace.workspace, WorkspaceId::new(20).unwrap());
        assert_eq!(
            sealed.package_instance,
            PackageInstanceId::new(package()).unwrap()
        );
        assert_eq!(
            sealed.issuer,
            PermitIssuer::Assembler {
                assembly: assembly()
            }
        );
        assert_eq!(
            auth.sealed_caller(object(HandleType::Process, 9, 1)),
            Err(KernelStatus::InvalidHandle)
        );

        let mut source: HandleTable<4> = HandleTable::new();
        let (_, prepared_only, _) = prepared(&mut auth, &mut source);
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

    #[test]
    fn wrong_types_are_rejected_without_side_effects() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (authority, process, permit) = prepared(&mut auth, &mut source);
        let file = object(HandleType::File, 9, 1);
        let mut objects = FakeObjects::new();

        // commit / stage / close 以非 StartPermit 定位：WrongHandleType，无副作用。
        assert_eq!(
            commit(&mut auth, &mut source, file, &mut objects),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            auth.start_stage_handles(&mut source, coordinator(), file, &[], &[], &mut objects,),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            auth.close_permit(&mut source, file, &mut objects),
            Err(KernelStatus::WrongHandleType)
        );
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::Prepared)
        );
        assert_eq!(auth.handles(process).unwrap().pending(), 0);

        // start_prepare 以非 LaunchAuthority 定位：WrongHandleType。
        // 后续 attachment 用例需要未被 authority 使用的 launch id（launch 51）。
        let words51 =
            testutil::fixture_words(LaunchOperationId::new(51).unwrap(), assembly(), package());
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(
                LaunchOperationId::new(51).unwrap(),
                assembly(),
            ))
            .unwrap();
        let space_handle = install_kernel_handle(&mut source, space).unwrap();
        assert_eq!(
            auth.start_prepare(
                &mut source,
                file,
                &words51,
                space_handle,
                TransferMode::Move,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::WrongHandleType)
        );

        // 唯一 attachment 必须是 AddressSpace：File handle -> WrongHandleType。
        let file_raw = source.issue(file, grant(READ, 0)).unwrap();
        assert_eq!(
            auth.start_prepare(
                &mut source,
                authority,
                &words51,
                file_raw,
                TransferMode::Move,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::WrongHandleType)
        );
        // 非 Move attachment -> InvalidDescriptor（原子，AS 仍 Sealed）。
        assert_eq!(
            auth.start_prepare(
                &mut source,
                authority,
                &words51,
                space_handle,
                TransferMode::Delegate,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::Prepared)
        );
        assert_eq!(
            auth.thread_lifecycle(auth.initial_thread(process).unwrap())
                .unwrap(),
            ThreadLifecycle::Created
        );
        let _ = permit;
    }

    #[test]
    fn stale_permit_generation_is_rejected_after_finalize() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        commit(&mut auth, &mut source, permit, &mut FakeObjects::new()).unwrap();
        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        finish_reclaim(&mut auth, process, exit);
        auth.finalize(process, exit, &mut FakeObjects::new())
            .unwrap();

        // permit 槽已回收：旧 generation 一律 StalePermit，不复活。
        let mut objects = FakeObjects::new();
        assert_eq!(
            commit(&mut auth, &mut source, permit, &mut objects),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            auth.close_permit(&mut source, permit, &mut objects),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            auth.start_stage_handles(&mut source, coordinator(), permit, &[], &[], &mut objects,),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn slot_exhaustion_is_resource_exhausted_without_partial_state() {
        // 4 个 AS 槽 + 高预算：让 Process 槽（2 个）成为第一个耗尽点。
        let mut auth = StartCommitAuthority::<2, 2, 2, 4, 4, 2, NoopPublication, 68>::new(
            NoopPublication::new(),
        );
        let authority = auth
            .mint_launch_authority(LaunchAuthorityScope {
                draft_budget: 4,
                resource_budget: 16,
                ..testutil::fixture_scope(package())
            })
            .unwrap();
        for index in 0..2 {
            let mut source: HandleTable<4> = HandleTable::new();
            let launch = LaunchOperationId::new(50 + index).unwrap();
            let space = auth
                .mint_sealed_address_space(testutil::fixture_layout(launch, assembly()))
                .unwrap();
            assert!(testutil::prepare_launch(
                &mut auth,
                &mut source,
                authority,
                space,
                &testutil::fixture_words(launch, assembly(), package()),
            )
            .is_ok());
        }
        // 第三个 draft：Process/Thread/Permit 槽耗尽 -> ResourceExhausted。
        let mut source: HandleTable<4> = HandleTable::new();
        let third_space = auth
            .mint_sealed_address_space(testutil::fixture_layout(
                LaunchOperationId::new(52).unwrap(),
                assembly(),
            ))
            .unwrap();
        assert_eq!(
            testutil::prepare_launch(
                &mut auth,
                &mut source,
                authority,
                third_space,
                &testutil::fixture_words(
                    LaunchOperationId::new(52).unwrap(),
                    assembly(),
                    package()
                ),
            ),
            Err(KernelStatus::ResourceExhausted)
        );
        // 无部分状态：Process 槽仍只有 2 个 Prepared。
        assert_eq!(
            auth.processes
                .iter()
                .filter(|s| matches!(s, ProcessSlot::Prepared { .. }))
                .count(),
            2
        );
        assert_eq!(auth.authority_usage(authority), Ok((2, 0)));
    }

    #[test]
    fn layout_violations_are_terminal_abort_at_commit() {
        // entry 非 RX：prepare 通过（成员检查），commit 五查失败 -> terminal abort。
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let bad_entry = testutil::mutate_layout(
            &testutil::fixture_layout(launch(), assembly()),
            |mappings| {
                if let Some(entry) = &mut mappings[0] {
                    entry.execute = false;
                    entry.content_sealed = false;
                }
            },
        );
        let space = auth.mint_sealed_address_space(bad_entry).unwrap();
        let PreparedLaunch { process, permit } = testutil::prepare_launch(
            &mut auth,
            &mut source,
            authority,
            space,
            &testutil::fixture_words(launch(), assembly(), package()),
        )
        .unwrap();
        let process = testutil::resolve_ref(&source, process, HandleType::Process).unwrap();
        let permit = testutil::resolve_ref(&source, permit, HandleType::StartPermit).unwrap();
        assert_eq!(
            commit(&mut auth, &mut source, permit, &mut FakeObjects::new()),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
    }

    #[test]
    fn layout_wx_and_guard_are_rejected_at_map_sp_alignment_at_commit() {
        // W+X：stack record 变为 W+X。mint 真实化后 W+X 在 Building 期装 PTE
        // 时即被结构化拒绝（map/protect 双路径拒绝 W+X），不可能进入 seal。
        let mut auth = Auth::new(NoopPublication::new());
        let w_x = testutil::mutate_layout(
            &testutil::fixture_layout(launch(), assembly()),
            |mappings| {
                if let Some(stack) = &mut mappings[1] {
                    stack.execute = true;
                }
            },
        );
        assert_eq!(
            auth.mint_sealed_address_space(w_x),
            Err(KernelStatus::OperationDenied)
        );
        // 失败回滚：槽已归还（无 Building 残骸），可再次铸造合法布局。
        let ok = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        assert_eq!(
            auth.address_space_phase(ok),
            Ok(AddressSpacePhase::InitialLayoutSealed)
        );

        // guard 被映射：stack guard 区间被只读 record 覆盖 -> guard 永久
        // 不可映射，Building 期结构化拒绝。
        let mut auth = Auth::new(NoopPublication::new());
        let guarded = testutil::mutate_layout(
            &testutil::fixture_layout(launch(), assembly()),
            |mappings| {
                let stack = mappings
                    .iter()
                    .flatten()
                    .find(|record| record.guard_low_size != 0 || record.guard_high_size != 0)
                    .expect("fixture must carry a guarded stack");
                mappings[5] = Some(MappingRecord {
                    id: MappingId::new(500).unwrap(),
                    generation: 1,
                    binding: fixture_mapping_binding(
                        500,
                        MappingObjectKind::Anonymous,
                        PageShareMode::Private,
                    ),
                    charge_owner: fixture_charge_owner(),
                    read: true,
                    write: false,
                    execute: false,
                    content_sealed: false,
                    base: stack.base - stack.guard_low_size,
                    size: 0x1000,
                    population: MappingPopulation::FullyMapped,
                    alignment: 0,
                    guard_low_size: 0,
                    guard_high_size: 0,
                });
            },
        );
        assert_eq!(
            auth.mint_sealed_address_space(guarded),
            Err(KernelStatus::OperationDenied)
        );

        // SP 未对齐：descriptor 的 sp offset 破坏 16 字节对齐。
        let mut auth = Auth::new(NoopPublication::new());
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let mut source: HandleTable<4> = HandleTable::new();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let mut words = testutil::fixture_words(launch(), assembly(), package());
        words[7] = 0x1001;
        let PreparedLaunch { process, permit } =
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &words).unwrap();
        let process = testutil::resolve_ref(&source, process, HandleType::Process).unwrap();
        let permit = testutil::resolve_ref(&source, permit, HandleType::StartPermit).unwrap();
        assert_eq!(
            commit(&mut auth, &mut source, permit, &mut FakeObjects::new()),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );

        // TLS offset 必须落在 exact RW+NX TLS mapping 内，不能只校验 id。
        let mut auth = Auth::new(NoopPublication::new());
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let mut source: HandleTable<4> = HandleTable::new();
        let layout = testutil::fixture_layout(launch(), assembly());
        let tls_size = layout_record(&layout, testutil::FIXTURE_TLS).unwrap().size;
        let space = auth.mint_sealed_address_space(layout).unwrap();
        let mut words = testutil::fixture_words(launch(), assembly(), package());
        words[9] = tls_size;
        let PreparedLaunch { process, permit } =
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &words).unwrap();
        let process = testutil::resolve_ref(&source, process, HandleType::Process).unwrap();
        let permit = testutil::resolve_ref(&source, permit, HandleType::StartPermit).unwrap();
        assert_eq!(
            commit(&mut auth, &mut source, permit, &mut FakeObjects::new()),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
    }

    #[test]
    fn initial_sp_must_be_inside_the_stack_initial_committed_range() {
        // SP 即便对齐且落在 stack reservation 内，只要低于
        // InitialCommittedRange frontier，StartCommit 也必须 terminal abort；
        // 不能让首条用户指令隐式依赖一个尚未发生的 growth fault。
        let mut auth = Auth::new(NoopPublication::new());
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let mut source: HandleTable<4> = HandleTable::new();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let mut words = testutil::fixture_words(launch(), assembly(), package());
        words[7] = 0x2000;
        let PreparedLaunch { process, permit } =
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &words).unwrap();
        let process = testutil::resolve_ref(&source, process, HandleType::Process).unwrap();
        let permit = testutil::resolve_ref(&source, permit, HandleType::StartPermit).unwrap();
        assert_eq!(
            commit(&mut auth, &mut source, permit, &mut FakeObjects::new()),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
    }

    #[test]
    fn mapping_generation_mismatch_is_rejected_at_map_and_prepare() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        // entry record 属于旧 mapping generation：mint 真实化后 Building 期
        // 装 PTE 前即被结构化拒绝（记录 generation 必须等于 layout
        // generation；prepare 侧重查保留为防御）。
        let stale = testutil::mutate_layout(
            &testutil::fixture_layout(launch(), assembly()),
            |mappings| {
                if let Some(entry) = &mut mappings[0] {
                    entry.generation = 2;
                }
            },
        );
        assert_eq!(
            auth.mint_sealed_address_space(stale),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 合法布局（记录 generation == layout_generation == 1）仍可完整
        // prepare：prepare 侧 generation 重查在正向上不拦截。
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        assert!(testutil::prepare_launch(
            &mut auth,
            &mut source,
            authority,
            space,
            &testutil::fixture_words(launch(), assembly(), package()),
        )
        .is_ok());
    }

    #[test]
    fn address_space_state_machine_walks_full_lifecycle_with_real_page_tables() {
        // MM-1 完整状态机：Building（真实 PTE）-> InitialLayoutSealed ->
        // DraftBound -> Live -> Frozen -> Reclaimed，槽复用推进 generation。
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let pool_before = auth.address_space_free_pool_pages();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();

        // Building：按 fixture 记录逐条装 PTE，再 seal。
        let layout = testutil::fixture_layout(launch(), assembly());
        let space = auth.address_space_begin().unwrap();
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::Building)
        );
        for record in layout.mappings.iter().flatten() {
            auth.address_space_map(space, *record).unwrap();
        }
        // DownwardStack 的 reservation 已登记，但 seal 前只有高地址端的
        // InitialCommittedRange 有 PTE；低端 reserved 页和双 guard 都为空。
        let stack = layout_record(&layout, testutil::FIXTURE_STACK).unwrap();
        assert_eq!(
            auth.address_space_protect(space, stack.id, true, false, false),
            Err(KernelStatus::InvalidDescriptor)
        );
        let (initial_start, initial_end) = initial_mapped_range(stack).unwrap();
        let root = match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::Building { root, .. } => root,
            _ => unreachable!(),
        };
        for va in (stack.base..initial_start).step_by(vm::PAGE_SIZE as usize) {
            assert_eq!(auth.vm.query_perms(root, va), Ok(None));
        }
        for va in (initial_start..initial_end).step_by(vm::PAGE_SIZE as usize) {
            assert_eq!(
                auth.vm.query_perms(root, va),
                Ok(Some(vm::PagePerms {
                    read: true,
                    write: true,
                    execute: false,
                }))
            );
        }
        let (guard_low, guard_high) = guard_ranges(stack).unwrap();
        for guard in [guard_low, guard_high].into_iter().flatten() {
            for va in (guard.0..guard.1).step_by(vm::PAGE_SIZE as usize) {
                assert_eq!(auth.vm.query_perms(root, va), Ok(None));
            }
        }
        assert!(auth.address_space_free_pool_pages() < pool_before);
        let sealed = auth.address_space_seal(space, layout.seal).unwrap();
        assert_eq!(sealed, space);
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::InitialLayoutSealed)
        );

        // StartPrepare -> DraftBound；StartCommit -> Live。
        let PreparedLaunch { process, permit } = testutil::prepare_launch(
            &mut auth,
            &mut source,
            authority,
            space,
            &testutil::fixture_words(launch(), assembly(), package()),
        )
        .unwrap();
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::DraftBound)
        );
        let process = testutil::resolve_ref(&source, process, HandleType::Process).unwrap();
        let permit = testutil::resolve_ref(&source, permit, HandleType::StartPermit).unwrap();
        commit(&mut auth, &mut source, permit, &mut FakeObjects::new()).unwrap();
        assert_eq!(auth.address_space_phase(space), Ok(AddressSpacePhase::Live));
        auth.adopt_schedulable_harts(0b0101).unwrap();
        assert_eq!(
            auth.switch_address_space(None, Some(space), 1, |_| {}),
            Err(KernelStatus::InvalidDescriptor)
        );
        auth.switch_address_space(None, Some(space), 0, |_| {})
            .unwrap();

        // D90：freeze -> Frozen；reclaim receipts -> finalize -> Reclaimed。
        auth.declare_exit(
            process,
            exit_id(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::Frozen)
        );
        assert_eq!(
            auth.switch_address_space(None, Some(space), 2, |_| {}),
            Err(KernelStatus::OperationDenied),
            "Frozen AddressSpace cannot re-enter a CPU"
        );
        // Exit declaration may freeze the current process before the trap scheduler writes
        // the replacement satp. Frozen therefore permits only the exact switch-out edge.
        auth.switch_address_space(Some(space), None, 0, |_| {})
            .unwrap();
        auth.begin_reclaim(process, exit_id()).unwrap();
        auth.record_reclaim_receipt(process, exit_id(), ReclaimDomain::HandleTable)
            .unwrap();
        auth.record_reclaim_receipt(process, exit_id(), ReclaimDomain::AddressSpace)
            .unwrap();
        auth.finalize(process, exit_id(), &mut FakeObjects::new())
            .unwrap();
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::Reclaimed)
        );
        // 页池整树归还；旧句柄的全部操作失效（stale ASID/generation）。
        assert_eq!(auth.address_space_free_pool_pages(), pool_before);
        let stale_record = MappingRecord {
            id: MappingId::new(700).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                700,
                MappingObjectKind::Anonymous,
                PageShareMode::Private,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: false,
            execute: false,
            content_sealed: false,
            base: 0x7000_0000,
            size: 0x1000,
            population: MappingPopulation::FullyMapped,
            alignment: 0,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        assert_eq!(
            auth.address_space_map(space, stale_record),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            auth.address_space_unmap(space, MappingId::new(100).unwrap()),
            Err(KernelStatus::StaleHandle)
        );

        // 槽复用：新 AddressSpace 取得新 generation。
        let next = auth.address_space_begin().unwrap();
        assert_ne!(next, space);
        assert_eq!(
            auth.address_space_phase(next),
            Ok(AddressSpacePhase::Building)
        );
    }

    #[test]
    fn bulk_address_space_mutation_lease_closes_execution_and_is_effect_free_on_failure() {
        let mut auth = Auth::new(NoopPublication::new());
        let (owner, _, _, _) = live(&mut auth);
        let (provider, _, _, _) = live(&mut auth);
        let owner_space = auth.start_fact(owner).unwrap().address_space;
        let provider_space = auth.start_fact(provider).unwrap().address_space;
        let owner_space_object = object(
            HandleType::AddressSpace,
            owner_space.slot,
            owner_space.generation,
        );
        let provider_space_object = object(
            HandleType::AddressSpace,
            provider_space.slot,
            provider_space.generation,
        );
        let buffer = object(HandleType::Buffer, 7, 3);
        let invocation = object(HandleType::Invocation, 9, 4);

        auth.adopt_schedulable_harts(0b11).unwrap();
        auth.switch_address_space(None, Some(owner_space_object), 0, |_| {})
            .unwrap();

        // caller/provider identity drift fails before either AS is leased.
        assert!(matches!(
            auth.prepare_bulk_address_space_mutation(
                provider,
                owner_space,
                owner,
                provider_space,
                buffer,
                invocation,
                1,
                BulkAddressSpaceExecutionProjection::for_test_current(owner_space, 0),
            ),
            Err(KernelStatus::OperationDenied)
        ));
        auth.switch_address_space(None, Some(provider_space_object), 1, |_| {})
            .unwrap();
        auth.switch_address_space(Some(provider_space_object), None, 1, |_| {})
            .unwrap();

        let prepared = auth
            .prepare_bulk_address_space_mutation(
                owner,
                owner_space,
                provider,
                provider_space,
                buffer,
                invocation,
                1,
                BulkAddressSpaceExecutionProjection::for_test_current(owner_space, 0),
            )
            .unwrap();
        assert_ne!(prepared.owner_root(), prepared.provider_root());

        // The lease covers both roots. No scheduler activation or competing outer
        // transaction may observe the sequential multi-page PTE commit.
        assert_eq!(
            auth.switch_address_space(None, Some(owner_space_object), 1, |_| {}),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(
            auth.switch_address_space(None, Some(provider_space_object), 1, |_| {}),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(
            auth.switch_address_space(Some(owner_space_object), None, 0, |_| {}),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(
            auth.declare_exit(
                owner,
                exit_id(),
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
            ),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(auth.process_lifecycle(owner), Ok(ProcessLifecycle::Live));
        assert!(matches!(
            auth.prepare_bulk_address_space_mutation(
                owner,
                owner_space,
                provider,
                provider_space,
                buffer,
                invocation,
                2,
                BulkAddressSpaceExecutionProjection::for_test_current(owner_space, 0),
            ),
            Err(KernelStatus::WouldBlock)
        ));

        auth.release_bulk_address_space_mutation(prepared);
        auth.switch_address_space(None, Some(provider_space_object), 1, |_| {})
            .unwrap();
        assert!(matches!(
            auth.prepare_bulk_address_space_mutation(
                owner,
                owner_space,
                provider,
                provider_space,
                buffer,
                invocation,
                2,
                BulkAddressSpaceExecutionProjection::for_test_current(owner_space, 0),
            ),
            Err(KernelStatus::WouldBlock)
        ));
        auth.switch_address_space(Some(provider_space_object), None, 1, |_| {})
            .unwrap();

        // current_hart is evidence from the trap path, not payload. A mismatched
        // value cannot acquire a lease and leaves later acquisition possible.
        assert!(matches!(
            auth.prepare_bulk_address_space_mutation(
                owner,
                owner_space,
                provider,
                provider_space,
                buffer,
                invocation,
                2,
                BulkAddressSpaceExecutionProjection::for_test_current(owner_space, 1),
            ),
            Err(KernelStatus::WouldBlock)
        ));
        let prepared = auth
            .prepare_bulk_address_space_mutation(
                owner,
                owner_space,
                provider,
                provider_space,
                buffer,
                invocation,
                2,
                BulkAddressSpaceExecutionProjection::for_test_current(owner_space, 0),
            )
            .unwrap();
        auth.release_bulk_address_space_mutation(prepared);
    }

    #[test]
    fn runtime_layout_slot_is_shared_by_device_and_exact_reserved_bulk_buffer() {
        let mut auth = Auth::new(NoopPublication::new());
        let (owner, _, _, _) = live(&mut auth);
        let (provider, _, _, _) = live(&mut auth);
        let owner_space = auth.start_fact(owner).unwrap().address_space;
        let provider_space = auth.start_fact(provider).unwrap().address_space;
        let owner_layout = match auth.address_spaces[owner_space.slot as usize] {
            AddressSpaceSlot::Live { layout, .. } => layout,
            _ => unreachable!(),
        };
        let provider_layout = match auth.address_spaces[provider_space.slot as usize] {
            AddressSpaceSlot::Live { layout, .. } => layout,
            _ => unreachable!(),
        };
        let owner_mapping = owner_layout.mappings[2].expect("fixture TLS is fully resident RW+NX");
        let provider_base = (provider_layout.seal.layout_window_start
            ..provider_layout.seal.layout_window_end)
            .step_by(vm::PAGE_SIZE as usize)
            .find(|base| {
                let range = (*base, *base + owner_mapping.size);
                provider_layout.mappings.iter().flatten().all(|record| {
                    let guards = guard_ranges(record).unwrap();
                    let occupied = (
                        guards.0.map_or(record.base, |guard| guard.0),
                        guards.1.map_or(record.base + record.size, |guard| guard.1),
                    );
                    !range_overlaps(range, occupied)
                })
            })
            .expect("fixture layout must retain one runtime page");
        let mut provider_mapping = owner_mapping;
        provider_mapping.id = MappingId::new(0x900).unwrap();
        provider_mapping.generation = 3;
        provider_mapping.base = provider_base;
        provider_mapping.write = true;
        provider_mapping.alignment = vm::PAGE_SIZE;
        provider_mapping.guard_low_size = 0;
        provider_mapping.guard_high_size = 0;
        provider_mapping.population = MappingPopulation::CustodyLatent;

        let publication = crate::endpoint::EndpointPublication {
            package_instance_id: [30, 0],
            workspace_id: [20, 0],
            interface_id: [0x4242, 0],
            interface_revision: 1,
            operation_set_id: 2,
            invocation_policy_id: 3,
        };
        let reservation = VirtualLayoutReservationId::new(0, 1).unwrap();
        let binding = BulkBufferBinding::from_mm_authority(
            BootGenerationId::new(7).unwrap(),
            19,
            BulkBufferProfileKey::new(17).unwrap(),
            Deadline::new(100, 7),
            owner,
            owner_space,
            owner_mapping,
            0,
            owner_mapping.size,
            object(HandleType::Endpoint, 12, 1),
            5,
            publication,
            provider,
            provider_space,
            reservation,
            provider_mapping,
            PageShareMode::WriteTransferred,
        )
        .unwrap();
        let mut buffers = crate::buffer::BufferArena::<2, 64>::new();
        let prepared_buffer = buffers.reserve_bulk(reservation).unwrap();
        let projected = auth
            .project_bulk_layout_reservation(&prepared_buffer, binding)
            .unwrap();
        assert_eq!(projected.buffer(), prepared_buffer.object());
        assert_eq!(projected.owner_space(), owner_space);
        assert_eq!(projected.owner_mapping(), owner_mapping);
        assert_eq!(projected.owner_window_offset(), 0);
        assert_eq!(projected.provider_space(), provider_space);
        assert_eq!(projected.provider_mapping(), provider_mapping);
        assert_eq!(
            auth.bulk_layout_reservation(prepared_buffer.object(), reservation),
            Ok(projected)
        );
        assert_eq!(
            auth.preflight_reclaim_address_space(owner_space, &TestResidentPageLifecycle),
            Err(KernelStatus::OperationDenied),
            "bulk projection must pin its owner AddressSpace generation"
        );
        assert_eq!(
            auth.preflight_reclaim_address_space(provider_space, &TestResidentPageLifecycle),
            Err(KernelStatus::OperationDenied),
            "bulk projection must pin its provider AddressSpace generation"
        );

        // One slot/generation has exactly one purpose. Device cannot reinterpret the bulk
        // reservation, and another runtime slot cannot overlap its provider range.
        assert_eq!(
            auth.project_device_layout_reservation(
                provider_space,
                reservation,
                provider_mapping.base,
                provider_mapping.size,
                false,
            ),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(
            auth.project_device_layout_reservation(
                provider_space,
                VirtualLayoutReservationId::new(1, 1).unwrap(),
                provider_mapping.base,
                provider_mapping.size,
                false,
            ),
            Err(KernelStatus::OperationDenied)
        );

        let buffer = buffers.commit_bulk(prepared_buffer, binding);
        assert_eq!(buffer, projected.buffer());
        assert_eq!(buffers.reference_count(buffer), Ok(1));
    }

    #[test]
    fn bulk_mapping_publication_is_multi_page_atomic_and_holds_execution_until_outer_visibility() {
        for mode in [PageShareMode::ReadBorrowed, PageShareMode::WriteTransferred] {
            for return_case in 0..3 {
                let mut auth = Auth::new(NoopPublication::new());
                let mut owner_layout = testutil::fixture_layout(launch(), assembly());
                let original_tls = owner_layout.mappings[2].expect("fixture TLS mapping");
                let bulk_base = (owner_layout.seal.layout_window_start
                    ..owner_layout.seal.layout_window_end)
                    .step_by(vm::PAGE_SIZE as usize)
                    .find(|base| {
                        let range = (*base, *base + 2 * vm::PAGE_SIZE);
                        owner_layout
                            .mappings
                            .iter()
                            .enumerate()
                            .filter(|(index, _)| *index != 2)
                            .filter_map(|(_, record)| *record)
                            .all(|record| {
                                let guards = guard_ranges(&record).unwrap();
                                let occupied = (
                                    guards.0.map_or(record.base, |guard| guard.0),
                                    guards.1.map_or(record.base + record.size, |guard| guard.1),
                                );
                                !range_overlaps(range, occupied)
                            })
                    })
                    .expect("owner layout must retain a two-page bulk mapping");
                let owner_mapping = MappingRecord {
                    base: bulk_base,
                    size: 2 * vm::PAGE_SIZE,
                    alignment: vm::PAGE_SIZE,
                    ..original_tls
                };
                owner_layout.mappings[2] = Some(owner_mapping);
                owner_layout.seal.mapping_set_digest =
                    testutil::layout_mapping_digest(&owner_layout.mappings);
                let owner_space_object = auth.address_space_begin().unwrap();
                let owner_space =
                    AddressSpaceId::new(owner_space_object.slot, owner_space_object.generation)
                        .unwrap();
                owner_layout
                    .seal
                    .pager
                    .bind_fixture_address_space(owner_space);
                // Use two exact resident identities in both authorities instead of the lifecycle
                // fixture's synthetic VA-derived pages.
                let mut resident_pages: ResidentPageAuthority<2, 6> =
                    ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
                let mut resolved_pages = [None; 2];
                for (step, resolved) in resolved_pages.iter_mut().enumerate() {
                    let backing = ResidentBackingReceipt::from_hivebase(
                        owner_mapping.binding.workspace,
                        WorkspaceResourceIdentity::new(1, 1).unwrap(),
                        0x0000_0002_2000_0000 + step as u64 * vm::PAGE_SIZE,
                        ResidentPageSource::FreshExclusiveUninitialized,
                        81 + step as u64,
                    )
                    .unwrap();
                    *resolved = Some(
                        resident_pages
                            .register_backing(
                                backing,
                                owner_mapping.binding.object,
                                owner_mapping.binding.object_page_base + step as u64,
                                owner_mapping.binding.share,
                                owner_mapping.binding.security_class,
                                owner_mapping.binding.security_scope,
                            )
                            .unwrap()
                            .0,
                    );
                }
                for record in owner_layout.mappings.iter().flatten().copied() {
                    if record.id == owner_mapping.id {
                        let mut resident_installs = core::array::from_fn::<_, 2, _>(|_| None);
                        for (step, install) in resident_installs.iter_mut().enumerate() {
                            *install = Some(
                                resident_pages
                                    .prepare_initial_install(
                                        resolved_pages[step].unwrap(),
                                        owner_space,
                                        record,
                                        record.base + step as u64 * vm::PAGE_SIZE,
                                    )
                                    .unwrap(),
                            );
                        }
                        auth.address_space_map_with(owner_space_object, record, |step, _| {
                            Ok(resolved_pages[step as usize].unwrap())
                        })
                        .unwrap();
                        for (step, install) in resident_installs.into_iter().enumerate() {
                            assert_eq!(
                                resident_pages.commit_fault_install(install.unwrap()),
                                resolved_pages[step].unwrap()
                            );
                        }
                    } else {
                        auth.address_space_map(owner_space_object, record).unwrap();
                    }
                }
                auth.address_space_seal(owner_space_object, owner_layout.seal)
                    .unwrap();
                let mut owner_source: HandleTable<4> = HandleTable::new();
                let owner_authority = auth
                    .mint_launch_authority(testutil::fixture_scope(package()))
                    .unwrap();
                let owner_launch = testutil::prepare_launch(
                    &mut auth,
                    &mut owner_source,
                    owner_authority,
                    owner_space_object,
                    &testutil::fixture_words(launch(), assembly(), package()),
                )
                .unwrap();
                let owner =
                    testutil::resolve_ref(&owner_source, owner_launch.process, HandleType::Process)
                        .unwrap();
                let owner_permit = testutil::resolve_ref(
                    &owner_source,
                    owner_launch.permit,
                    HandleType::StartPermit,
                )
                .unwrap();
                commit(
                    &mut auth,
                    &mut owner_source,
                    owner_permit,
                    &mut FakeObjects::new(),
                )
                .unwrap();

                let (provider, _, _, _) = live(&mut auth);
                let provider_space = auth.start_fact(provider).unwrap().address_space;
                let provider_layout = match auth.address_spaces[provider_space.slot as usize] {
                    AddressSpaceSlot::Live { layout, .. } => layout,
                    _ => unreachable!(),
                };
                let provider_base = (provider_layout.seal.layout_window_start
                    ..provider_layout.seal.layout_window_end)
                    .step_by(vm::PAGE_SIZE as usize)
                    .find(|base| {
                        let range = (*base, *base + owner_mapping.size);
                        provider_layout.mappings.iter().flatten().all(|record| {
                            let guards = guard_ranges(record).unwrap();
                            let occupied = (
                                guards.0.map_or(record.base, |guard| guard.0),
                                guards.1.map_or(record.base + record.size, |guard| guard.1),
                            );
                            !range_overlaps(range, occupied)
                        })
                    })
                    .expect("provider layout must retain one runtime page");
                let mut provider_mapping = owner_mapping;
                provider_mapping.id = MappingId::new(0x901).unwrap();
                provider_mapping.generation = 7;
                provider_mapping.base = provider_base;
                provider_mapping.write = mode == PageShareMode::WriteTransferred;
                provider_mapping.alignment = vm::PAGE_SIZE;
                provider_mapping.guard_low_size = 0;
                provider_mapping.guard_high_size = 0;
                provider_mapping.population = MappingPopulation::CustodyLatent;
                let publication = crate::endpoint::EndpointPublication {
                    package_instance_id: [30, 0],
                    workspace_id: [20, 0],
                    interface_id: [0x4242, 0],
                    interface_revision: 1,
                    operation_set_id: 2,
                    invocation_policy_id: 3,
                };
                let endpoint = object(HandleType::Endpoint, 12, 1);
                let reservation = VirtualLayoutReservationId::new(0, 1).unwrap();
                let binding = BulkBufferBinding::from_mm_authority(
                    BootGenerationId::new(7).unwrap(),
                    19,
                    BulkBufferProfileKey::new(17).unwrap(),
                    Deadline::new(100, 7),
                    owner,
                    owner_space,
                    owner_mapping,
                    0,
                    owner_mapping.size,
                    endpoint,
                    5,
                    publication,
                    provider,
                    provider_space,
                    reservation,
                    provider_mapping,
                    mode,
                )
                .unwrap();
                let mut objects = crate::objects::ObjectAuthority::<2, 64>::new();
                let invisible = objects.reserve_bulk_buffer(reservation).unwrap();
                auth.project_bulk_layout_reservation(&invisible, binding)
                    .unwrap();
                let buffer = objects.commit_bulk_buffer(invisible, binding);
                let invocation = object(HandleType::Invocation, 9, 4);
                let deadline = Deadline::new(90, 3);
                let now = Deadline::new(50, 3);
                let transfer = TransferMode::Borrow;
                let requested_rights = match mode {
                    PageShareMode::ReadBorrowed => BUFFER_READ,
                    PageShareMode::WriteTransferred => BUFFER_READ_WRITE,
                    PageShareMode::Private => unreachable!(),
                };
                let prepared_invocation =
                    crate::ipc_core::PreparedCallerInvocation::for_test_bulk_projection(
                        owner,
                        invocation,
                        endpoint,
                        5,
                        publication,
                        provider,
                        &[(buffer, transfer, requested_rights)],
                        deadline,
                        now,
                    );

                let control = objects.mint_buffer(b"control").unwrap();
                let ordinary_invocation =
                    crate::ipc_core::PreparedCallerInvocation::for_test_bulk_projection(
                        owner,
                        invocation,
                        endpoint,
                        5,
                        publication,
                        provider,
                        &[(control, TransferMode::Move, Rights::NONE)],
                        deadline,
                        now,
                    );
                assert!(auth
                    .prepare_bulk_invocation_publication_with_execution(
                        &ordinary_invocation,
                        &mut objects,
                        &mut resident_pages,
                        BulkAddressSpaceExecutionProjection::for_test_current(owner_space, 0),
                    )
                    .unwrap()
                    .is_none());
                let delegated_invocation =
                    crate::ipc_core::PreparedCallerInvocation::for_test_bulk_projection(
                        owner,
                        invocation,
                        endpoint,
                        5,
                        publication,
                        provider,
                        &[(buffer, TransferMode::Delegate, requested_rights)],
                        deadline,
                        now,
                    );
                assert!(matches!(
                    auth.prepare_bulk_invocation_publication_with_execution(
                        &delegated_invocation,
                        &mut objects,
                        &mut resident_pages,
                        BulkAddressSpaceExecutionProjection::for_test_current(owner_space, 0),
                    ),
                    Err(KernelStatus::InvalidDescriptor)
                ));
                let permanently_moved_invocation =
                    crate::ipc_core::PreparedCallerInvocation::for_test_bulk_projection(
                        owner,
                        invocation,
                        endpoint,
                        5,
                        publication,
                        provider,
                        &[(buffer, TransferMode::Move, requested_rights)],
                        deadline,
                        now,
                    );
                assert!(matches!(
                    auth.prepare_bulk_invocation_publication_with_execution(
                        &permanently_moved_invocation,
                        &mut objects,
                        &mut resident_pages,
                        BulkAddressSpaceExecutionProjection::for_test_current(owner_space, 0),
                    ),
                    Err(KernelStatus::InvalidDescriptor)
                ));
                let duplicate_invocation =
                    crate::ipc_core::PreparedCallerInvocation::for_test_bulk_projection(
                        owner,
                        invocation,
                        endpoint,
                        5,
                        publication,
                        provider,
                        &[
                            (buffer, TransferMode::Borrow, requested_rights),
                            (buffer, TransferMode::Borrow, requested_rights),
                        ],
                        deadline,
                        now,
                    );
                assert!(matches!(
                    auth.prepare_bulk_invocation_publication_with_execution(
                        &duplicate_invocation,
                        &mut objects,
                        &mut resident_pages,
                        BulkAddressSpaceExecutionProjection::for_test_current(owner_space, 0),
                    ),
                    Err(KernelStatus::InvalidDescriptor)
                ));
                assert_eq!(
                    objects.bulk_buffer_custody_phase(buffer),
                    Ok(BulkBufferCustodyPhase::CallerOwned)
                );

                let narrowed_invocation =
                    crate::ipc_core::PreparedCallerInvocation::for_test_bulk_projection(
                        owner,
                        invocation,
                        endpoint,
                        5,
                        publication,
                        provider,
                        &[(buffer, TransferMode::Borrow, Rights::NONE)],
                        deadline,
                        now,
                    );
                assert!(matches!(
                    auth.prepare_bulk_invocation_publication_with_execution(
                        &narrowed_invocation,
                        &mut objects,
                        &mut resident_pages,
                        BulkAddressSpaceExecutionProjection::for_test_current(owner_space, 0),
                    ),
                    Err(KernelStatus::OperationDenied)
                ));
                assert_eq!(
                    objects.bulk_buffer_custody_phase(buffer),
                    Ok(BulkBufferCustodyPhase::CallerOwned)
                );

                auth.adopt_schedulable_harts(0b11).unwrap();
                auth.switch_address_space(None, Some(owner_space_object), 0, |_| {})
                    .unwrap();
                assert!(matches!(
                    auth.prepare_bulk_invocation_publication_with_execution(
                        &prepared_invocation,
                        &mut objects,
                        &mut resident_pages,
                        BulkAddressSpaceExecutionProjection::for_test_current(owner_space, 1),
                    ),
                    Err(KernelStatus::WouldBlock)
                ));
                assert_eq!(
                    objects.bulk_buffer_custody_phase(buffer),
                    Ok(BulkBufferCustodyPhase::CallerOwned),
                    "failed execution projection must rollback invisible custody"
                );
                let first = auth
                    .prepare_bulk_invocation_publication_with_execution(
                        &prepared_invocation,
                        &mut objects,
                        &mut resident_pages,
                        BulkAddressSpaceExecutionProjection::for_test_current(owner_space, 0),
                    )
                    .unwrap();
                let first = first.expect("one exact bulk attachment must join the outer prepare");
                // Prepare has no PTE-visible effect and can reverse every reservation.
                let owner_root = first.mapping.lease.owner_root;
                let provider_root = first.mapping.lease.provider_root;
                for step in 0..2 {
                    assert_eq!(
                        auth.vm
                            .query_perms(owner_root, owner_mapping.base + step * vm::PAGE_SIZE,),
                        Ok(Some(vm::PagePerms {
                            read: true,
                            write: true,
                            execute: false,
                        }))
                    );
                    assert_eq!(
                        auth.vm
                            .query_perms(provider_root, provider_base + step * vm::PAGE_SIZE),
                        Ok(None)
                    );
                }
                auth.abort_bulk_invocation_publication(first, &mut objects, &mut resident_pages);
                for step in 0..2 {
                    assert_eq!(
                        auth.vm
                            .query_perms(owner_root, owner_mapping.base + step * vm::PAGE_SIZE,),
                        Ok(Some(vm::PagePerms {
                            read: true,
                            write: true,
                            execute: false,
                        }))
                    );
                    assert_eq!(
                        auth.vm
                            .query_perms(provider_root, provider_base + step * vm::PAGE_SIZE),
                        Ok(None)
                    );
                }

                let prepared = auth
                    .prepare_bulk_invocation_publication_with_execution(
                        &prepared_invocation,
                        &mut objects,
                        &mut resident_pages,
                        BulkAddressSpaceExecutionProjection::for_test_current(owner_space, 0),
                    )
                    .unwrap();
                let prepared =
                    prepared.expect("one exact bulk attachment must join the outer prepare");
                let lease = auth.commit_bulk_invocation_publication(
                    prepared,
                    &mut objects,
                    &mut resident_pages,
                );
                let expected_owner = if mode == PageShareMode::ReadBorrowed {
                    Some(vm::PagePerms {
                        read: true,
                        write: false,
                        execute: false,
                    })
                } else {
                    None
                };
                for step in 0..2 {
                    assert_eq!(
                        auth.vm.query_perms(
                            lease.owner_root,
                            owner_mapping.base + step * vm::PAGE_SIZE,
                        ),
                        Ok(expected_owner)
                    );
                    assert_eq!(
                    auth.vm
                        .query_perms(lease.provider_root, provider_base + step * vm::PAGE_SIZE,),
                    Ok(Some(vm::PagePerms {
                        read: true,
                        write: mode == PageShareMode::WriteTransferred,
                        execute: false,
                    }))
                );
                }
                let provider_space_object = object(
                    HandleType::AddressSpace,
                    provider_space.slot,
                    provider_space.generation,
                );
                assert_eq!(
                    auth.switch_address_space(None, Some(provider_space_object), 1, |_| {}),
                    Err(KernelStatus::WouldBlock),
                    "mapping closure alone must not expose provider memory before outer visibility"
                );
                assert_eq!(
                    objects.bulk_buffer_custody_phase(buffer),
                    Ok(crate::buffer::BulkBufferCustodyPhase::Published)
                );
                // This point stands in for the later IPC handle-table publication. Only then may
                // the scheduler observe the provider PTEs.
                auth.release_bulk_address_space_mutation(lease);
                let return_execution = match return_case {
                    0 => {
                        // Normal Reply: provider is current and the blocked owner is inactive.
                        auth.switch_address_space(
                            Some(owner_space_object),
                            Some(provider_space_object),
                            0,
                            |_| {},
                        )
                        .unwrap();
                        BulkAddressSpaceExecutionProjection::for_test_current(provider_space, 0)
                    }
                    1 => {
                        // Caller cancel: owner remains current while provider never ran.
                        BulkAddressSpaceExecutionProjection::for_test_current(owner_space, 0)
                    }
                    _ => {
                        // Provider D90 freezes its AddressSpace before IPC reclaim. The
                        // quiescent return gate must accept that exact Frozen identity while
                        // continuing to reject any current-execution projection for it.
                        auth.switch_address_space(Some(owner_space_object), None, 0, |_| {})
                            .unwrap();
                        auth.declare_exit(
                            provider,
                            exit_id(),
                            TerminationCause::Fault,
                            TerminationActor::Kernel,
                            1,
                        )
                        .unwrap();
                        BulkAddressSpaceExecutionProjection::for_test_quiescent()
                    }
                };
                let returning = objects
                    .prepare_bulk_buffer_return(buffer, invocation)
                    .unwrap();
                objects.preflight_bulk_buffer_return(&returning).unwrap();
                let prepared_return = auth
                    .prepare_bulk_mapping_return(&returning, &mut resident_pages, return_execution)
                    .unwrap();
                // Return prepare is also PTE-effect-free and retryable with the same Buffer journal.
                for step in 0..2 {
                    assert_eq!(
                        auth.vm.query_perms(
                            prepared_return.lease.provider_root,
                            provider_base + step * vm::PAGE_SIZE,
                        ),
                        Ok(Some(vm::PagePerms {
                            read: true,
                            write: mode == PageShareMode::WriteTransferred,
                            execute: false,
                        }))
                    );
                }
                auth.abort_bulk_mapping_return(prepared_return, &mut resident_pages);
                let prepared_return = auth
                    .prepare_bulk_mapping_return(&returning, &mut resident_pages, return_execution)
                    .unwrap();
                let (return_receipt, return_lease) = auth.commit_bulk_mapping_return(
                    prepared_return,
                    &returning,
                    &mut resident_pages,
                );
                for step in 0..2 {
                    assert_eq!(
                        auth.vm.query_perms(
                            return_lease.provider_root,
                            provider_base + step * vm::PAGE_SIZE,
                        ),
                        Ok(None)
                    );
                    assert_eq!(
                        auth.vm.query_perms(
                            return_lease.owner_root,
                            owner_mapping.base + step * vm::PAGE_SIZE,
                        ),
                        Ok(Some(vm::PagePerms {
                            read: true,
                            write: true,
                            execute: false,
                        }))
                    );
                }
                assert_eq!(
                    auth.switch_address_space(None, Some(owner_space_object), 0, |_| {}),
                    Err(KernelStatus::WouldBlock),
                    "restored PTEs stay unobservable until returned handle visibility closes"
                );
                let restored = objects.commit_bulk_buffer_return(returning, return_receipt);
                objects
                    .preflight_finish_bulk_buffer_return(&restored)
                    .unwrap();
                // This point stands in for provider-handle close + caller result-handle publish.
                objects.finish_bulk_buffer_return(restored);
                auth.release_bulk_address_space_mutation(return_lease);
                assert_eq!(
                    objects.bulk_buffer_custody_phase(buffer),
                    Ok(crate::buffer::BulkBufferCustodyPhase::CallerOwned)
                );
                if return_case != 1 {
                    let old = if return_case == 0 {
                        Some(provider_space_object)
                    } else {
                        None
                    };
                    auth.switch_address_space(old, Some(owner_space_object), 0, |_| {})
                        .unwrap();
                }
            }
        }
    }

    #[test]
    fn mapping_mutation_is_structurally_denied_after_seal_in_every_bound_phase() {
        // seal 后初始 mapping mutation 结构化拒绝：Sealed/DraftBound/Live/Frozen
        // 四个相位全部拒绝 map/unmap/protect。
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let entry = MappingId::new(testutil::FIXTURE_ENTRY).unwrap();
        let extra = MappingRecord {
            id: MappingId::new(600).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                600,
                MappingObjectKind::Anonymous,
                PageShareMode::Private,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: false,
            execute: false,
            content_sealed: false,
            base: 0x6000_0000,
            size: 0x1000,
            population: MappingPopulation::FullyMapped,
            alignment: 0,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        let assert_denied = |auth: &mut Auth| {
            assert_eq!(
                auth.address_space_map(space, extra),
                Err(KernelStatus::OperationDenied)
            );
            assert_eq!(
                auth.address_space_unmap(space, entry),
                Err(KernelStatus::OperationDenied)
            );
            assert_eq!(
                auth.address_space_protect(space, entry, true, false, false),
                Err(KernelStatus::OperationDenied)
            );
        };
        assert_denied(&mut auth); // InitialLayoutSealed
        let PreparedLaunch { process, permit } = testutil::prepare_launch(
            &mut auth,
            &mut source,
            authority,
            space,
            &testutil::fixture_words(launch(), assembly(), package()),
        )
        .unwrap();
        assert_denied(&mut auth); // DraftBound
        let process = testutil::resolve_ref(&source, process, HandleType::Process).unwrap();
        let permit = testutil::resolve_ref(&source, permit, HandleType::StartPermit).unwrap();
        commit(&mut auth, &mut source, permit, &mut FakeObjects::new()).unwrap();
        assert_denied(&mut auth); // Live
        auth.declare_exit(
            process,
            exit_id(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
        )
        .unwrap();
        assert_denied(&mut auth); // Frozen
    }

    #[test]
    fn initial_mapping_slots_are_real_capacity_and_block_ambient_mutation() {
        let mut auth = Auth::new(NoopPublication::new());
        let space = auth.address_space_begin().unwrap();
        let layout = testutil::fixture_layout(launch(), assembly());
        let entry = layout.mappings[0].unwrap();

        let reserved = auth.reserve_initial_mapping_slot(space, 0).unwrap();
        assert_eq!(
            reserved.address_space(),
            AddressSpaceId::new(space.slot, space.generation).unwrap()
        );
        let root = reserved.root();
        assert_eq!(
            auth.address_space_map(space, entry),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            auth.address_space_seal(space, layout.seal),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            auth.abort_building_address_space(space, &mut TestResidentPageLifecycle),
            Err(KernelStatus::OperationDenied)
        );

        auth.preflight_initial_mapping_record(&reserved, entry)
            .unwrap();
        let prepared = auth.commit_initial_mapping_record(reserved, entry);
        assert_eq!(
            prepared.address_space(),
            AddressSpaceId::new(space.slot, space.generation).unwrap()
        );
        assert_eq!(prepared.root(), root);
        assert_eq!(prepared.record(), entry);

        // A second canonical slot sees the first Prepared record, so overlap/id checks are
        // cumulative rather than independent preflights over the old live mapping snapshot.
        let second = auth.reserve_initial_mapping_slot(space, 1).unwrap();
        let mut overlap = entry;
        overlap.id = MappingId::new(entry.id.raw() + 1000).unwrap();
        assert_eq!(
            auth.preflight_initial_mapping_record(&second, overlap),
            Err(KernelStatus::OperationDenied)
        );
        auth.abort_initial_mapping_slot(second);

        for step in 0..prepared.page_count() {
            let gva = prepared.initial_start() + step as u64 * vm::PAGE_SIZE;
            auth.preflight_initial_mapping_page(&prepared, gva).unwrap();
            auth.commit_initial_mapping_page_prepared(&prepared, gva);
        }
        for step in (0..prepared.page_count()).rev() {
            let gva = prepared.initial_start() + step as u64 * vm::PAGE_SIZE;
            auth.abort_initial_mapping_page_prepared(&prepared, gva);
        }
        auth.abort_prepared_initial_mapping(prepared);

        // Once every exact token has been returned, ordinary Building mutation and its existing
        // rollback path become available again.
        auth.address_space_map(space, entry).unwrap();
        auth.abort_building_address_space(space, &mut TestResidentPageLifecycle)
            .unwrap();
    }

    #[test]
    fn mapping_record_becomes_live_only_after_every_prepared_page_commits() {
        let mut auth = Auth::new(NoopPublication::new());
        let space = auth.address_space_begin().unwrap();
        let entry = testutil::fixture_layout(launch(), assembly()).mappings[0].unwrap();
        let reserved = auth.reserve_initial_mapping_slot(space, 0).unwrap();
        auth.preflight_initial_mapping_record(&reserved, entry)
            .unwrap();
        let prepared = auth.commit_initial_mapping_record(reserved, entry);

        for step in 0..prepared.page_count() {
            let gva = prepared.initial_start() + step as u64 * vm::PAGE_SIZE;
            auth.preflight_initial_mapping_page(&prepared, gva).unwrap();
            auth.commit_initial_mapping_page_prepared(&prepared, gva);
        }
        match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::Building { mappings, .. } => assert!(mappings[0].is_none()),
            _ => unreachable!(),
        }
        for step in 0..prepared.page_count() {
            let gva = prepared.initial_start() + step as u64 * vm::PAGE_SIZE;
            auth.commit_initial_mapping_page_live(&prepared, gva);
            if step + 1 != prepared.page_count() {
                match auth.address_spaces[space.slot as usize] {
                    AddressSpaceSlot::Building { mappings, .. } => assert!(mappings[0].is_none()),
                    _ => unreachable!(),
                }
            }
        }
        auth.finish_initial_mapping(prepared);
        match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::Building {
                mappings,
                initial_reservations,
                ..
            } => {
                assert_eq!(mappings[0], Some(entry));
                assert!(matches!(
                    initial_reservations[0],
                    InitialMappingReservation::Vacant
                ));
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn live_initial_mapping_removal_is_exact_abortable_and_publishes_record_last() {
        let mut auth = Auth::new(NoopPublication::new());
        let space = auth.address_space_begin().unwrap();
        let address_space = AddressSpaceId::new(space.slot, space.generation).unwrap();
        let entry = testutil::fixture_layout(launch(), assembly()).mappings[0].unwrap();
        auth.address_space_map(space, entry).unwrap();
        let root = match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::Building { root, .. } => root,
            _ => unreachable!(),
        };

        let mut wrong = entry;
        wrong.generation += 1;
        assert_eq!(
            auth.prepare_live_initial_mapping_removal(address_space, 0, wrong)
                .err(),
            Some(KernelStatus::StaleHandle)
        );
        assert_eq!(
            auth.vm.query_perms(root, entry.base).unwrap().is_some(),
            true
        );

        let removal = auth
            .prepare_live_initial_mapping_removal(address_space, 0, entry)
            .unwrap();
        assert_eq!(removal.address_space(), address_space);
        assert_eq!(removal.record(), entry);
        assert_eq!(
            auth.reserve_initial_mapping_slot(space, 1).err(),
            Some(KernelStatus::OperationDenied),
            "construction and removal reservations cannot coexist"
        );
        assert_eq!(
            auth.address_space_unmap(space, entry.id),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            auth.address_space_protect(space, entry.id, true, false, false),
            Err(KernelStatus::OperationDenied)
        );

        assert_eq!(removal.page_count(), 2);
        let first_gva = removal.initial_start();
        let second_gva = first_gva + vm::PAGE_SIZE;
        let first_resident = auth.vm.query_resident(root, first_gva).unwrap().unwrap();
        let second_resident = auth.vm.query_resident(root, second_gva).unwrap().unwrap();
        let first = auth
            .prepare_initial_page_unmap(&removal, first_gva, first_resident)
            .unwrap();
        let second = auth
            .prepare_initial_page_unmap(&removal, second_gva, second_resident)
            .unwrap();
        assert!(auth.vm.query_perms(root, first_gva).unwrap().is_some());
        assert!(auth.vm.query_perms(root, second_gva).unwrap().is_some());
        auth.abort_initial_page_unmap(&removal, second);
        auth.abort_initial_page_unmap(&removal, first);
        auth.abort_live_initial_mapping_removal(removal);
        assert_eq!(
            auth.vm.query_perms(root, entry.base).unwrap().is_some(),
            true
        );

        // A construction reservation blocks a removal transaction in the opposite direction too.
        let construction = auth.reserve_initial_mapping_slot(space, 1).unwrap();
        assert_eq!(
            auth.prepare_live_initial_mapping_removal(address_space, 0, entry)
                .err(),
            Some(KernelStatus::OperationDenied)
        );
        auth.abort_initial_mapping_slot(construction);

        let removal = auth
            .prepare_live_initial_mapping_removal(address_space, 0, entry)
            .unwrap();
        let first_resident = auth.vm.query_resident(root, first_gva).unwrap().unwrap();
        let second_resident = auth.vm.query_resident(root, second_gva).unwrap().unwrap();
        let first = auth
            .prepare_initial_page_unmap(&removal, first_gva, first_resident)
            .unwrap();
        let second = auth
            .prepare_initial_page_unmap(&removal, second_gva, second_resident)
            .unwrap();
        auth.commit_initial_page_unmap(&removal, second);
        match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::Building { mappings, .. } => {
                assert_eq!(mappings[0], Some(entry))
            }
            _ => unreachable!(),
        }
        auth.commit_initial_page_unmap(&removal, first);
        match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::Building { mappings, .. } => {
                assert_eq!(mappings[0], Some(entry))
            }
            _ => unreachable!(),
        }
        auth.commit_live_initial_mapping_removal(removal);
        match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::Building {
                mappings,
                initial_reservations,
                ..
            } => {
                assert_eq!(mappings[0], None);
                assert!(matches!(
                    initial_reservations[0],
                    InitialMappingReservation::Vacant
                ));
            }
            _ => unreachable!(),
        }
        assert_eq!(auth.vm.query_perms(root, entry.base), Ok(None));
    }

    #[test]
    fn building_phase_supports_unmap_protect_and_remap_with_exact_records() {
        let mut auth = Auth::new(NoopPublication::new());
        let space = auth.address_space_begin().unwrap();
        let entry = MappingRecord {
            id: MappingId::new(100).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                100,
                MappingObjectKind::SealedPackage,
                PageShareMode::ReadBorrowed,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: false,
            execute: true,
            content_sealed: true,
            base: 0x4000_0000,
            size: 0x2000,
            population: MappingPopulation::FullyMapped,
            alignment: 0,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        auth.address_space_map(space, entry).unwrap();
        // sealed ReadBorrowed code 不得经 protect 变成可写；允许只降到 R，
        // 再在同一 sealed object ceiling 下恢复 RX。
        assert_eq!(
            auth.address_space_protect(space, entry.id, true, true, false),
            Err(KernelStatus::OperationDenied)
        );
        auth.address_space_protect(space, entry.id, true, false, false)
            .unwrap();
        auth.address_space_protect(space, entry.id, true, false, true)
            .unwrap();
        // W+X protect 一律拒绝。
        assert_eq!(
            auth.address_space_protect(space, entry.id, true, true, true),
            Err(KernelStatus::OperationDenied)
        );
        // unmap 后同区间可重映射（记录移除后 slot 可复用）。
        auth.address_space_unmap(space, entry.id).unwrap();
        auth.address_space_map(space, entry).unwrap();
        // 未知 id / 重复 id 结构化拒绝。
        assert_eq!(
            auth.address_space_unmap(space, MappingId::new(999).unwrap()),
            Err(KernelStatus::InvalidHandle)
        );
        assert_eq!(
            auth.address_space_map(space, entry),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut malformed_alignment = entry;
        malformed_alignment.id = MappingId::new(101).unwrap();
        malformed_alignment.base = 0x4100_0000;
        malformed_alignment.alignment = 3;
        assert_eq!(
            auth.address_space_map(space, malformed_alignment),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut cross_charge = entry;
        cross_charge.id = MappingId::new(104).unwrap();
        cross_charge.base = 0x4400_0000;
        cross_charge.charge_owner.workspace = WorkspaceId::new(21).unwrap();
        assert_eq!(
            auth.address_space_map(space, cross_charge),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut object_overflow = entry;
        object_overflow.id = MappingId::new(105).unwrap();
        object_overflow.base = 0x4500_0000;
        object_overflow.binding.object_page_base = u64::MAX;
        assert_eq!(
            auth.address_space_map(space, object_overflow),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut writable_sealed = entry;
        writable_sealed.id = MappingId::new(106).unwrap();
        writable_sealed.base = 0x4600_0000;
        writable_sealed.execute = false;
        writable_sealed.write = true;
        writable_sealed.binding.share = PageShareMode::Private;
        assert_eq!(
            auth.address_space_map(space, writable_sealed),
            Err(KernelStatus::InvalidDescriptor)
        );
        // X 不只是 W^X：任何 executable member（含 /deps）都必须先 seal。
        let unsealed_data = MappingRecord {
            id: MappingId::new(102).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                102,
                MappingObjectKind::Anonymous,
                PageShareMode::Private,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: false,
            execute: false,
            content_sealed: false,
            base: 0x4200_0000,
            size: 0x1000,
            population: MappingPopulation::FullyMapped,
            alignment: 0,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        auth.address_space_map(space, unsealed_data).unwrap();
        let mut shared_anonymous = unsealed_data;
        shared_anonymous.id = MappingId::new(107).unwrap();
        shared_anonymous.base = 0x4700_0000;
        shared_anonymous.binding.share = PageShareMode::ReadBorrowed;
        assert_eq!(
            auth.address_space_map(space, shared_anonymous),
            Err(KernelStatus::InvalidDescriptor)
        );
        auth.address_space_protect(space, unsealed_data.id, true, true, false)
            .unwrap();
        auth.address_space_protect(space, unsealed_data.id, true, false, false)
            .unwrap();
        assert_eq!(
            auth.address_space_protect(space, unsealed_data.id, true, false, true),
            Err(KernelStatus::OperationDenied)
        );
        let mut unsealed_exec = unsealed_data;
        unsealed_exec.id = MappingId::new(103).unwrap();
        unsealed_exec.base = 0x4300_0000;
        unsealed_exec.execute = true;
        assert_eq!(
            auth.address_space_map(space, unsealed_exec),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn system_secret_mapping_records_require_private_rw_nx_unsealed_data() {
        let mut auth = Auth::new(NoopPublication::new());
        let space = auth.address_space_begin().unwrap();
        let mut anonymous = MappingRecord {
            id: MappingId::new(500).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                500,
                MappingObjectKind::Anonymous,
                PageShareMode::Private,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: true,
            execute: false,
            content_sealed: false,
            base: 0x5000_0000,
            size: vm::PAGE_SIZE,
            population: MappingPopulation::FullyMapped,
            alignment: 0,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        anonymous.binding.security_class = MemorySecurityClass::SystemSecret;
        assert_eq!(auth.address_space_map(space, anonymous), Ok(()));

        let mut stack = anonymous;
        stack.id = MappingId::new(501).unwrap();
        stack.binding.object.slot = 501;
        stack.binding.kind = MappingObjectKind::Stack;
        stack.base = 0x5100_0000;
        stack.population = MappingPopulation::DownwardStack {
            committed_size: vm::PAGE_SIZE,
        };
        stack.alignment = 16;
        stack.guard_low_size = vm::PAGE_SIZE;
        stack.guard_high_size = vm::PAGE_SIZE;
        assert_eq!(auth.address_space_map(space, stack), Ok(()));

        for malformed in 0..5 {
            let mut record = anonymous;
            record.id = MappingId::new(510 + malformed).unwrap();
            record.base = 0x5200_0000 + malformed as u64 * 0x10_0000;
            match malformed {
                0 => record.binding.kind = MappingObjectKind::SealedPackage,
                1 => record.binding.share = PageShareMode::ReadBorrowed,
                2 => record.write = false,
                3 => record.execute = true,
                4 => record.content_sealed = true,
                _ => unreachable!(),
            }
            let mut authority = Auth::new(NoopPublication::new());
            let space = authority.address_space_begin().unwrap();
            assert_eq!(
                authority.address_space_map(space, record),
                Err(KernelStatus::OperationDenied)
            );
        }
    }

    #[test]
    fn guard_ranges_are_permanently_unmappable_and_records_must_not_overlap() {
        let mut auth = Auth::new(NoopPublication::new());
        let space = auth.address_space_begin().unwrap();
        let stack = MappingRecord {
            id: MappingId::new(200).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(200, MappingObjectKind::Stack, PageShareMode::Private),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: true,
            execute: false,
            content_sealed: false,
            base: 0x5000_0000,
            size: 0x4000,
            population: MappingPopulation::DownwardStack {
                committed_size: 0x4000,
            },
            alignment: 16,
            guard_low_size: 0x2000,
            guard_high_size: 0x2000,
        };
        auth.address_space_map(space, stack).unwrap();
        // guard 区间 [0x4fff_e000, 0x5000_0000) 内的映射请求：结构化拒绝。
        let into_guard = MappingRecord {
            id: MappingId::new(300).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                300,
                MappingObjectKind::Anonymous,
                PageShareMode::Private,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: false,
            execute: false,
            content_sealed: false,
            base: 0x4fff_e000,
            size: 0x1000,
            population: MappingPopulation::FullyMapped,
            alignment: 0,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        assert_eq!(
            auth.address_space_map(space, into_guard),
            Err(KernelStatus::OperationDenied)
        );
        // 高地址 guard [0x5000_4000, 0x5000_6000) 同样永久不可映射。
        let into_high_guard = MappingRecord {
            id: MappingId::new(305).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                305,
                MappingObjectKind::Anonymous,
                PageShareMode::Private,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: false,
            execute: false,
            content_sealed: false,
            base: 0x5000_4000,
            size: 0x1000,
            population: MappingPopulation::FullyMapped,
            alignment: 0,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        assert_eq!(
            auth.address_space_map(space, into_high_guard),
            Err(KernelStatus::OperationDenied)
        );
        // 与既有记录重叠的映射：拒绝。
        let overlap = MappingRecord {
            id: MappingId::new(301).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                301,
                MappingObjectKind::Anonymous,
                PageShareMode::Private,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: false,
            execute: false,
            content_sealed: false,
            base: 0x5000_2000,
            size: 0x2000,
            population: MappingPopulation::FullyMapped,
            alignment: 0,
            guard_low_size: 0,
            guard_high_size: 0,
        };
        assert_eq!(
            auth.address_space_map(space, overlap),
            Err(KernelStatus::OperationDenied)
        );
        // 新记录自带的 guard 覆盖既有记录区间：拒绝（guard 永久不可映射，
        // 也不得压在别人身上）。
        let guard_hits_stack = MappingRecord {
            id: MappingId::new(302).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                302,
                MappingObjectKind::Anonymous,
                PageShareMode::Private,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: false,
            execute: false,
            content_sealed: false,
            base: 0x5000_5000,
            size: 0x1000,
            population: MappingPopulation::FullyMapped,
            alignment: 0,
            guard_low_size: 0x3000, // guard [0x5000_2000, 0x5000_5000) 压到 stack
            guard_high_size: 0,
        };
        assert_eq!(
            auth.address_space_map(space, guard_hits_stack),
            Err(KernelStatus::OperationDenied)
        );
        // 与既有记录/guard 都不相交的新 guard：合法。
        let clean_guard = MappingRecord {
            id: MappingId::new(303).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                303,
                MappingObjectKind::Anonymous,
                PageShareMode::Private,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: false,
            execute: false,
            content_sealed: false,
            base: 0x6000_0000,
            size: 0x1000,
            population: MappingPopulation::FullyMapped,
            alignment: 0,
            guard_low_size: 0x1000,
            guard_high_size: 0x1000,
        };
        assert_eq!(auth.address_space_map(space, clean_guard), Ok(()));

        // guard 首尾各自 canonical 也不能跨越 Sv39 中间空洞。
        let upper_base = 0xffff_ffc0_0000_0000u64;
        let crossing_guard = MappingRecord {
            id: MappingId::new(304).unwrap(),
            generation: 1,
            binding: fixture_mapping_binding(
                304,
                MappingObjectKind::Anonymous,
                PageShareMode::Private,
            ),
            charge_owner: fixture_charge_owner(),
            read: true,
            write: false,
            execute: false,
            content_sealed: false,
            base: upper_base,
            size: 0x1000,
            population: MappingPopulation::FullyMapped,
            alignment: 0,
            guard_low_size: upper_base.checked_sub(0x0000_003f_ffff_f000).unwrap(),
            guard_high_size: 0,
        };
        assert_eq!(
            auth.address_space_map(space, crossing_guard),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn downward_stack_population_rejects_malformed_and_premapped_reservations() {
        // population 不是“提示”：零 commitment、越界 commitment 与缺少任一
        // 永久 guard 都不能建立 DownwardStack。
        for malformed in 0..3 {
            let layout = testutil::mutate_layout(
                &testutil::fixture_layout(launch(), assembly()),
                |mappings| {
                    let stack = mappings[1].as_mut().unwrap();
                    match malformed {
                        0 => {
                            stack.population =
                                MappingPopulation::DownwardStack { committed_size: 0 };
                        }
                        1 => {
                            stack.population = MappingPopulation::DownwardStack {
                                committed_size: stack.size + vm::PAGE_SIZE,
                            };
                        }
                        2 => stack.guard_high_size = 0,
                        _ => unreachable!(),
                    }
                },
            );
            let mut auth = Auth::new(NoopPublication::new());
            assert_eq!(
                auth.mint_sealed_address_space(layout),
                Err(KernelStatus::InvalidDescriptor)
            );
        }

        // 即便 record 正确，只要有人绕过初始 map path 在 reserved-but-
        // uncommitted 页塞入 leaf，seal 的全树核对也必须拒绝。
        let mut auth = Auth::new(NoopPublication::new());
        let mut layout = testutil::fixture_layout(launch(), assembly());
        let space = auth.address_space_begin().unwrap();
        layout
            .seal
            .pager
            .bind_fixture_address_space(AddressSpaceId::new(space.slot, space.generation).unwrap());
        for record in layout.mappings.iter().flatten() {
            auth.address_space_map(space, *record).unwrap();
        }
        let stack = *layout_record(&layout, testutil::FIXTURE_STACK).unwrap();
        let root = match auth.address_spaces[space.slot as usize] {
            AddressSpaceSlot::Building { root, .. } => root,
            _ => unreachable!(),
        };
        auth.vm
            .map_4k(
                root,
                stack.base,
                vm::PagePerms {
                    read: true,
                    write: true,
                    execute: false,
                },
            )
            .expect("reserved stack page is intentionally injected as drift");
        assert_eq!(
            auth.address_space_seal(space, layout.seal),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn layout_digest_commits_charge_population_and_both_guards() {
        let base = testutil::fixture_layout(launch(), assembly());
        let mut reordered = base.mappings;
        reordered.swap(0, 4);
        assert_eq!(
            base.seal.mapping_set_digest,
            testutil::layout_mapping_digest(&reordered),
            "bounded storage slot order must not change MappingSet identity"
        );
        let larger_initial = testutil::mutate_layout(&base, |mappings| {
            mappings[1].as_mut().unwrap().population = MappingPopulation::DownwardStack {
                committed_size: 2 * vm::PAGE_SIZE,
            };
        });
        let wider_low_guard = testutil::mutate_layout(&base, |mappings| {
            mappings[1].as_mut().unwrap().guard_low_size += vm::PAGE_SIZE;
        });
        let wider_high_guard = testutil::mutate_layout(&base, |mappings| {
            mappings[1].as_mut().unwrap().guard_high_size += vm::PAGE_SIZE;
        });
        let changed_charge = testutil::mutate_layout(&base, |mappings| {
            mappings[1].as_mut().unwrap().charge_owner.package_instance =
                PackageInstanceId::new(31).unwrap();
        });
        let changed_object = testutil::mutate_layout(&base, |mappings| {
            mappings[1].as_mut().unwrap().binding.object.slot += 1;
        });
        let changed_scope = testutil::mutate_layout(&base, |mappings| {
            mappings[1].as_mut().unwrap().binding.security_scope =
                SecurityScopeId::new(41).unwrap();
        });
        let changed_class = testutil::mutate_layout(&base, |mappings| {
            let mapping = mappings[1].as_mut().unwrap();
            mapping.binding.security_class = MemorySecurityClass::SystemSecret;
        });
        assert_ne!(
            base.seal.mapping_set_digest,
            larger_initial.seal.mapping_set_digest
        );
        assert_ne!(
            base.seal.mapping_set_digest,
            wider_low_guard.seal.mapping_set_digest
        );
        assert_ne!(
            base.seal.mapping_set_digest,
            wider_high_guard.seal.mapping_set_digest
        );
        assert_ne!(
            base.seal.mapping_set_digest,
            changed_charge.seal.mapping_set_digest
        );
        assert_ne!(
            base.seal.mapping_set_digest,
            changed_object.seal.mapping_set_digest
        );
        assert_ne!(
            base.seal.mapping_set_digest,
            changed_scope.seal.mapping_set_digest
        );
        assert_ne!(
            base.seal.mapping_set_digest,
            changed_class.seal.mapping_set_digest
        );

        let base_seal_digest = initial_layout_seal_digest(&base.seal);
        let mut changed_pager = base.seal;
        match &mut changed_pager.pager {
            InitialPagerMode::ServicePager(pager) => {
                pager.epoch = crate::fault::PagerEpoch::new(2).unwrap()
            }
            InitialPagerMode::BootWired { .. } => unreachable!(),
        }
        let mut changed_startup = base.seal;
        changed_startup.startup_mapping = None;
        let mut changed_entropy = base.seal;
        changed_entropy.entropy_quality ^= 1;
        assert_ne!(base_seal_digest, initial_layout_seal_digest(&changed_pager));
        assert_ne!(
            base_seal_digest,
            initial_layout_seal_digest(&changed_startup)
        );
        assert_ne!(
            base_seal_digest,
            initial_layout_seal_digest(&changed_entropy)
        );
    }

    #[test]
    fn address_space_slots_and_pool_are_bounded() {
        // 槽耗尽：2 个槽全部占用后 begin 结构化拒绝。
        let mut auth = Auth::new(NoopPublication::new());
        let first = auth.address_space_begin().unwrap();
        let second = auth.address_space_begin().unwrap();
        assert_ne!(first, second);
        assert_eq!(
            auth.address_space_begin(),
            Err(KernelStatus::ResourceExhausted)
        );
        let _ = (first, second);
    }

    #[test]
    fn digest_is_deterministic_and_domain_separated() {
        // 独立重算 canonical 编码（native-abi-v5.1.md §4.3 文档格式），验证
        // StartFact digest = golden：target slot(u64) + target slot
        // generation(u32) + object slot(u32) + type(u16) + object
        // generation(u32) + rights/deadline/budget/delegation/revocation/mode。
        fn golden(
            target_slot: u32,
            target_generation: u32,
            object_slot: u32,
            rights: u64,
            mode: u8,
        ) -> InitialGrantDigest {
            let mut hasher = blake3::Hasher::new();
            hasher.update(b"ScriptOS InitialGrantDigest v1\0");
            hasher.update(&(target_slot as u64).to_le_bytes());
            hasher.update(&target_generation.to_le_bytes());
            hasher.update(&object_slot.to_le_bytes());
            hasher.update(&(HandleType::File as u16).to_le_bytes());
            hasher.update(&1u32.to_le_bytes()); // object generation
            hasher.update(&rights.to_le_bytes());
            hasher.update(&90u64.to_le_bytes()); // deadline ticks
            hasher.update(&3u32.to_le_bytes()); // deadline epoch
            hasher.update(&32u64.to_le_bytes()); // operation budget
            hasher.update(&[1]); // delegation depth
            hasher.update(&11u64.to_le_bytes()); // revocation authority
            hasher.update(&9u64.to_le_bytes()); // revocation epoch
            hasher.update(&[mode]);
            InitialGrantDigest::from_bytes(*hasher.finalize().as_bytes())
        }

        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, _, permit) = prepared(&mut auth, &mut source);
        let first = source
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let mut objects = FakeObjects::new();
        stage(
            &mut auth,
            &mut source,
            permit,
            first,
            TransferMode::Move,
            0,
            &mut objects,
        )
        .unwrap();
        let fact = commit(&mut auth, &mut source, permit, &mut objects).unwrap();
        assert_eq!(
            fact.initial_grant_digest,
            golden(0, 1, 7, 1, TransferMode::Move as u8)
        );

        // 相同 staging -> 相同 digest；不同 staging -> 不同 digest（域分离）。
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, _, permit) = prepared(&mut auth, &mut source);
        let same = source
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let mut objects = FakeObjects::new();
        stage(
            &mut auth,
            &mut source,
            permit,
            same,
            TransferMode::Move,
            0,
            &mut objects,
        )
        .unwrap();
        let fact_same = commit(&mut auth, &mut source, permit, &mut objects).unwrap();
        assert_eq!(
            fact_same.initial_grant_digest,
            golden(0, 1, 7, 1, TransferMode::Move as u8)
        );

        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, _, permit) = prepared(&mut auth, &mut source);
        let other = source
            .issue(
                object(HandleType::File, 7, 1),
                grant(Rights::from_bits(READ.bits() | WRITE.bits()), 1),
            )
            .unwrap();
        let mut objects = FakeObjects::new();
        // 请求收窄到 READ|WRITE（3），digest 记录收窄后的 rights。
        auth.start_stage_handles(
            &mut source,
            coordinator(),
            permit,
            &[TransferRequest {
                source: other,
                mode: TransferMode::Move,
                requested: bounds(Rights::from_bits(READ.bits() | WRITE.bits()), 1),
            }],
            &[0],
            &mut objects,
        )
        .unwrap();
        let fact_other = commit(&mut auth, &mut source, permit, &mut objects).unwrap();
        assert_eq!(
            fact_other.initial_grant_digest,
            golden(0, 1, 7, 3, TransferMode::Move as u8)
        );
        assert_ne!(fact.initial_grant_digest, fact_other.initial_grant_digest);
        // 不同目标 slot 也改变 digest。
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, _, permit) = prepared(&mut auth, &mut source);
        let other_slot = source
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let mut objects = FakeObjects::new();
        stage(
            &mut auth,
            &mut source,
            permit,
            other_slot,
            TransferMode::Move,
            1,
            &mut objects,
        )
        .unwrap();
        let fact_slot = commit(&mut auth, &mut source, permit, &mut objects).unwrap();
        assert_eq!(
            fact_slot.initial_grant_digest,
            golden(1, 1, 7, 1, TransferMode::Move as u8)
        );
        // 审计-only：digest 只出现在 StartFact；任何授权路径都不消费它。
        // SealedCaller 不再携带 grant_snapshot/digest（结构化断言：无字段）。
        let sealed = auth.sealed_caller(fact_slot.process).unwrap();
        assert_eq!(sealed.issuer, fact_slot.issuer);
    }

    #[test]
    fn digest_distinguishes_object_slot_and_generation() {
        // 不同 object slot、同 type/generation/grant -> digest 不同。
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, _, permit) = prepared(&mut auth, &mut source);
        let slot7 = source
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let mut objects = FakeObjects::new();
        stage(
            &mut auth,
            &mut source,
            permit,
            slot7,
            TransferMode::Move,
            0,
            &mut objects,
        )
        .unwrap();
        let fact_a = commit(&mut auth, &mut source, permit, &mut objects).unwrap();

        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, _, permit) = prepared(&mut auth, &mut source);
        let slot8 = source
            .issue(object(HandleType::File, 8, 1), grant(READ, 1))
            .unwrap();
        let mut objects = FakeObjects::new();
        stage(
            &mut auth,
            &mut source,
            permit,
            slot8,
            TransferMode::Move,
            0,
            &mut objects,
        )
        .unwrap();
        let fact_b = commit(&mut auth, &mut source, permit, &mut objects).unwrap();
        assert_ne!(
            fact_a.initial_grant_digest, fact_b.initial_grant_digest,
            "不同 object slot（同 type/generation/grant）必须产生不同 digest"
        );

        // 同 slot 不同 object generation -> digest 不同。
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, _, permit) = prepared(&mut auth, &mut source);
        let gen2 = source
            .issue(object(HandleType::File, 7, 2), grant(READ, 1))
            .unwrap();
        let mut objects = FakeObjects::new();
        stage(
            &mut auth,
            &mut source,
            permit,
            gen2,
            TransferMode::Move,
            0,
            &mut objects,
        )
        .unwrap();
        let fact_c = commit(&mut auth, &mut source, permit, &mut objects).unwrap();
        assert_ne!(
            fact_a.initial_grant_digest, fact_c.initial_grant_digest,
            "同 slot 不同 object generation 必须产生不同 digest"
        );
    }

    #[test]
    fn staging_and_commit_on_aborted_permit_are_rejected() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let original = source
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        let mut objects = FakeObjects::new();
        assert_eq!(auth.close_permit(&mut source, permit, &mut objects), Ok(0));
        assert_eq!(
            auth.start_stage_handles(
                &mut source,
                coordinator(),
                permit,
                &[TransferRequest {
                    source: original,
                    mode: TransferMode::Move,
                    requested: bounds(READ, 1),
                }],
                &[0],
                &mut objects,
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            commit(&mut auth, &mut source, permit, &mut objects),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
        assert!(source.resolve(original, HandleType::File, READ).is_ok());
    }

    #[test]
    fn authority_slot_reuse_after_revoke_does_not_resurrect_old_permits() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (old_authority, process, permit) = prepared(&mut auth, &mut source);
        let old_generation = old_authority.generation;
        auth.revoke_launch_authority(old_authority).unwrap();

        // 同槽重铸：新 generation，独立预算。
        let new_authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        assert_eq!(new_authority.slot, old_authority.slot);
        assert_ne!(new_authority.generation, old_generation);
        assert_eq!(auth.authority_usage(new_authority), Ok((2, 0)));

        // 旧 permit commit：authority 世代失效 -> terminal abort。
        let mut objects = FakeObjects::new();
        assert_eq!(
            commit(&mut auth, &mut source, permit, &mut objects),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );

        // 旧 permit 的 finalize 不污染新 authority 的预算。
        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::StartFailed,
            TerminationActor::Kernel,
            0,
        )
        .unwrap();
        finish_reclaim(&mut auth, process, exit);
        auth.finalize(process, exit, &mut objects).unwrap();
        assert_eq!(auth.authority_usage(new_authority), Ok((2, 0)));

        // 新 authority 独立可用。
        let mut source2: HandleTable<4> = HandleTable::new();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let PreparedLaunch { process, permit } = testutil::prepare_launch(
            &mut auth,
            &mut source2,
            new_authority,
            space,
            &testutil::fixture_words(launch(), assembly(), package()),
        )
        .unwrap();
        let process = testutil::resolve_ref(&source2, process, HandleType::Process).unwrap();
        let permit = testutil::resolve_ref(&source2, permit, HandleType::StartPermit).unwrap();
        assert_eq!(
            commit(&mut auth, &mut source2, permit, &mut FakeObjects::new()),
            Ok(auth.start_fact(process).unwrap())
        );
    }

    #[test]
    fn prepare_after_authority_revoke_is_rejected_and_atomic() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (authority, _, _) = prepared(&mut auth, &mut source);
        auth.revoke_launch_authority(authority).unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let space_handle = install_kernel_handle(&mut source, space).unwrap();
        assert_eq!(
            auth.start_prepare(
                &mut source,
                authority,
                &testutil::fixture_words(launch(), assembly(), package()),
                space_handle,
                TransferMode::Move,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::StaleHandle)
        );
        // 原子：AS 仍 Sealed，可被新 authority 使用。
        let new_authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let mut source2: HandleTable<4> = HandleTable::new();
        assert!(testutil::prepare_launch(
            &mut auth,
            &mut source2,
            new_authority,
            space,
            &testutil::fixture_words(launch(), assembly(), package()),
        )
        .is_ok());
    }

    #[test]
    fn revocation_epoch_must_be_strictly_monotonic_and_retire_at_max() {
        let mut auth = Auth::new(NoopPublication::new());
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        assert_eq!(auth.set_authority_revocation_epoch(authority, 1), Ok(()));
        // 倒退与相等一律拒绝，不赋旧值。
        assert_eq!(
            auth.set_authority_revocation_epoch(authority, 0),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            auth.set_authority_revocation_epoch(authority, 1),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(auth.set_authority_revocation_epoch(authority, 2), Ok(()));

        // 推进到 u32::MAX：authority generation 退役，不回绕。
        assert_eq!(
            auth.set_authority_revocation_epoch(authority, u32::MAX),
            Ok(())
        );
        assert_eq!(
            auth.authority_usage(authority),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn execution_class_none_is_rejected_at_mint_and_prepare() {
        // mint 拒绝 None scope（InvalidDescriptor）。
        let mut auth = Auth::new(NoopPublication::new());
        assert_eq!(
            auth.mint_launch_authority(LaunchAuthorityScope {
                execution_class: ExecutionClass::None,
                ..testutil::fixture_scope(package())
            }),
            Err(KernelStatus::InvalidDescriptor)
        );
        // descriptor 侧防御：合法 scope + None class 的 descriptor 拒绝
        // （原子，无任何状态变化）。
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let space_handle = install_kernel_handle(&mut source, space).unwrap();
        let mut words = testutil::fixture_words(launch(), assembly(), package());
        words[3] = KERNEL_ABI_REVISION as u64; // class 0 (None)
        assert_eq!(
            auth.start_prepare(
                &mut source,
                authority,
                &words,
                space_handle,
                TransferMode::Move,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(auth.authority_usage(authority), Ok((2, 0)));
        assert_eq!(
            source
                .resolve(space_handle, HandleType::AddressSpace, Rights::NONE)
                .unwrap()
                .object,
            space
        );
    }

    #[test]
    fn zero_workspace_generation_is_rejected_at_authority_mint() {
        let mut auth = Auth::new(NoopPublication::new());
        assert_eq!(
            auth.mint_launch_authority(LaunchAuthorityScope {
                workspace: WorkspaceGeneration {
                    workspace: WorkspaceId::new(20).unwrap(),
                    generation: 0,
                },
                ..testutil::fixture_scope(package())
            }),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    /// 模拟 production reservation 语义的 fake 发布器：记录 reserve/preflight/
    /// release 序列，并可按需在 preflight 拒绝（旧 generation reservation）。
    #[derive(Default)]
    struct FakePublication {
        tables: NoopPublication,
        reserved: bool,
        preflight_reject: bool,
        reserve_calls: usize,
        release_calls: usize,
        freeze_calls: usize,
        last_thread_publication: Option<InitialThreadPublication>,
        last_process_publication: Option<ProcessPublication>,
        current_execution: Option<CurrentExecutionProjection>,
        current_hart_execution: Option<CurrentHartExecutionProjection>,
    }

    impl ProcessHandleTableAccess<4> for FakePublication {
        fn handles(&self, process_slot: usize) -> &HandleTable<4> {
            self.tables.handles(process_slot)
        }

        fn handles_mut(&mut self, process_slot: usize) -> &mut HandleTable<4> {
            self.tables.handles_mut(process_slot)
        }

        fn handle_pair_mut(
            &mut self,
            first_slot: usize,
            second_slot: usize,
        ) -> (&mut HandleTable<4>, &mut HandleTable<4>) {
            self.tables.handle_pair_mut(first_slot, second_slot)
        }
    }

    impl ProcessPublicationAccess for FakePublication {
        fn reserve_launch_slots(
            &mut self,
            _process: ObjectRef,
            _thread: ObjectRef,
        ) -> Result<(), KernelStatus> {
            if self.reserved {
                return Err(KernelStatus::ResourceExhausted);
            }
            self.reserved = true;
            self.reserve_calls += 1;
            Ok(())
        }

        fn preflight_commit(
            &mut self,
            _process: ObjectRef,
            _thread: ObjectRef,
        ) -> Result<(), KernelStatus> {
            if !self.reserved || self.preflight_reject {
                return Err(KernelStatus::StalePermit);
            }
            Ok(())
        }

        fn commit_thread_ready(&mut self, publication: InitialThreadPublication) {
            self.reserved = false;
            self.last_thread_publication = Some(publication);
        }

        fn commit_process_live(&mut self, publication: ProcessPublication) {
            self.last_process_publication = Some(publication);
        }

        fn current_execution(&self) -> Option<CurrentExecutionProjection> {
            self.current_execution
        }

        fn current_hart_execution(&self) -> Option<CurrentHartExecutionProjection> {
            self.current_hart_execution
        }

        fn release_launch_slots(&mut self, _process: ObjectRef, _thread: ObjectRef) {
            self.reserved = false;
            self.release_calls += 1;
        }

        fn preflight_abort_reserved_launch_slots(
            &mut self,
            _process: ObjectRef,
            _thread: ObjectRef,
        ) -> Result<(), KernelStatus> {
            if self.reserved && !self.preflight_reject {
                Ok(())
            } else {
                Err(KernelStatus::StalePermit)
            }
        }

        fn abort_reserved_launch_slots(&mut self, _process: ObjectRef, _thread: ObjectRef) {
            self.reserved = false;
            self.release_calls += 1;
        }

        fn freeze_process_threads(&mut self, _process: ObjectRef) {
            self.freeze_calls += 1;
        }

        fn finalize_process_slots(&mut self, _process: ObjectRef) {}
    }

    type FakeAuth = StartCommitAuthority<2, 2, 2, 4, 2, 2, FakePublication, 34>;

    fn current_fake_auth() -> (FakeAuth, StartFact) {
        let mut auth = FakeAuth::new(FakePublication::default());
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let prepared = testutil::prepare_launch(
            &mut auth,
            &mut source,
            authority,
            space,
            &testutil::fixture_words(launch(), assembly(), package()),
        )
        .unwrap();
        let permit =
            testutil::resolve_ref(&source, prepared.permit, HandleType::StartPermit).unwrap();
        let fact = commit(&mut auth, &mut source, permit, &mut FakeObjects::new()).unwrap();
        let satp = auth
            .publication
            .last_process_publication
            .expect("commit publishes the exact Process satp")
            .address_space_satp;
        auth.publication.current_execution = Some(
            CurrentExecutionProjection::from_scheduler_publication(fact.process, fact.thread, satp)
                .unwrap(),
        );
        (auth, fact)
    }

    #[test]
    fn process_self_boot_context_binds_exact_live_root_and_describe_right() {
        let (mut auth, ordinary_fact) = current_fake_auth();
        let generation = BootGenerationId::new(70).unwrap();
        let role = RootRoleId::new(1).unwrap();
        let fact = StartFact {
            issuer: PermitIssuer::BootServiceSet { generation },
            context: BoundExecutionContext {
                subject: ExecutionSubject::BootRoot { generation, role },
                ..ordinary_fact.context
            },
            ..ordinary_fact
        };
        // This mechanism-level test seals the same fact shape that the boot StartCommit composite
        // publishes. The production wrapper separately proves that its generation is Active.
        let process_slot = fact.process.slot as usize;
        let ProcessSlot::Live {
            generation: process_generation,
            ipc_reclaim_required,
            device_reclaim_required,
            ..
        } = auth.processes[process_slot]
        else {
            panic!("fixture must have published a live process");
        };
        auth.processes[process_slot] = ProcessSlot::Live {
            generation: process_generation,
            fact,
            ipc_reclaim_required,
            device_reclaim_required,
        };
        let mut table: HandleTable<4> = HandleTable::new();
        let rights = Rights::from_bits(PROCESS_RIGHT_DESCRIBE_BOOT_CONTEXT);
        let grant = GrantCeiling::new(
            GrantBounds::new(rights, Deadline::new(100, 3), 1, 0),
            auth.live_process_revocation(fact.process).unwrap(),
        );
        let process_self = table.issue(fact.process, grant).unwrap();
        let request = CapInvokeRequest {
            target: process_self,
            control: CapInvokeControl::new(
                PROCESS_OPERATION_DESCRIBE_BOOT_CONTEXT,
                InvokeMode::Blocking,
                0,
                0,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(90, 3),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        };
        let observation = auth
            .describe_boot_process_context(fact.process, &table, request, Deadline::new(50, 3))
            .unwrap();
        assert_eq!(observation.boot_generation(), generation.raw());
        assert_eq!(observation.root_role(), role.raw());
        assert_eq!(
            observation.system_workspace(),
            fact.context.workspace.workspace.raw()
        );

        let mut snapshot_only: HandleTable<4> = HandleTable::new();
        let snapshot_grant = GrantCeiling::new(
            GrantBounds::new(
                Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER),
                Deadline::new(100, 3),
                1,
                0,
            ),
            auth.live_process_revocation(fact.process).unwrap(),
        );
        let snapshot_handle = snapshot_only.issue(fact.process, snapshot_grant).unwrap();
        let denied = CapInvokeRequest {
            target: snapshot_handle,
            ..request
        };
        assert_eq!(
            auth.describe_boot_process_context(
                fact.process,
                &snapshot_only,
                denied,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn bulk_execution_projection_requires_one_exact_scheduler_hart_snapshot() {
        let (mut auth, fact) = current_fake_auth();
        assert_eq!(
            auth.current_bulk_execution_projection(fact.process),
            Err(KernelStatus::UnsupportedOperation),
            "ordinary current-execution identity is weaker than a cross-AS mutation fact"
        );
        let current = auth.publication.current_execution.unwrap();
        auth.publication.current_hart_execution =
            CurrentHartExecutionProjection::from_scheduler_publication(current, 1);
        auth.adopt_schedulable_harts(0b110).unwrap();
        let space = object(
            HandleType::AddressSpace,
            fact.address_space.slot,
            fact.address_space.generation,
        );
        auth.switch_address_space(None, Some(space), 1, |_| {})
            .unwrap();
        assert_eq!(
            auth.current_bulk_execution_projection(fact.process),
            Ok(BulkAddressSpaceExecutionProjection::for_test_current(
                fact.address_space,
                1,
            ))
        );

        auth.publication.current_hart_execution =
            CurrentHartExecutionProjection::from_scheduler_publication(current, 2);
        assert_eq!(
            auth.current_bulk_execution_projection(fact.process),
            Err(KernelStatus::WouldBlock),
            "a route member is not the current hart unless the VM ledger agrees"
        );
        assert_eq!(
            CurrentHartExecutionProjection::from_scheduler_publication(current, 0),
            None
        );
    }

    #[test]
    fn current_user_range_binds_exact_live_mapping_and_two_resident_pages() {
        let (auth, fact) = current_fake_auth();
        let (root, layout) = match auth.address_spaces[fact.address_space.slot as usize] {
            AddressSpaceSlot::Live { root, layout, .. } => (root, layout),
            _ => unreachable!("committed process must own a Live AddressSpace"),
        };
        let entry = layout_record(&layout, testutil::FIXTURE_ENTRY).unwrap();
        let local_va = entry.base + vm::PAGE_SIZE - 16;
        let first_resident = auth
            .vm
            .query_resident(root, local_va & !(vm::PAGE_SIZE - 1))
            .unwrap()
            .unwrap();
        let second_resident = auth
            .vm
            .query_resident(root, (local_va + 16) & !(vm::PAGE_SIZE - 1))
            .unwrap()
            .unwrap();

        let permit = auth
            .prepare_current_user_range(local_va, 32, CurrentUserAccess::Read)
            .unwrap();
        assert_eq!(permit.process(), fact.process);
        assert_eq!(permit.thread(), fact.thread);
        assert_eq!(permit.lifecycle_epoch(), fact.lifecycle_epoch);
        assert_eq!(permit.address_space(), fact.address_space);
        assert_eq!(permit.local_va(), local_va);
        assert_eq!(permit.bytes(), 32);
        assert_eq!(permit.access(), CurrentUserAccess::Read);
        assert_eq!(permit.page_count(), 2);
        assert_eq!(permit.page(0).unwrap().mapping(), entry.id);
        assert_eq!(
            permit.page(0).unwrap().mapping_generation(),
            entry.generation
        );
        assert_eq!(permit.page(0).unwrap().resident(), first_resident);
        assert_eq!(permit.page(1).unwrap().mapping(), entry.id);
        assert_eq!(permit.page(1).unwrap().resident(), second_resident);
        assert_eq!(permit.page(2), None);
    }

    #[test]
    fn current_user_range_rejects_projection_permission_and_residency_drift() {
        let (mut auth, fact) = current_fake_auth();
        let (root, layout) = match auth.address_spaces[fact.address_space.slot as usize] {
            AddressSpaceSlot::Live { root, layout, .. } => (root, layout),
            _ => unreachable!("committed process must own a Live AddressSpace"),
        };
        let entry = *layout_record(&layout, testutil::FIXTURE_ENTRY).unwrap();
        let stack = *layout_record(&layout, testutil::FIXTURE_STACK).unwrap();
        let (stack_committed, _) = initial_mapped_range(&stack).unwrap();

        assert_eq!(
            auth.prepare_current_user_range(entry.base, 8, CurrentUserAccess::Write)
                .err(),
            Some(KernelStatus::InvalidUserBuffer)
        );
        assert!(auth
            .prepare_current_user_range(stack_committed, 8, CurrentUserAccess::Write)
            .is_ok());
        assert_eq!(
            auth.prepare_current_user_range(stack.base, 8, CurrentUserAccess::Read)
                .err(),
            Some(KernelStatus::InvalidUserBuffer)
        );
        assert_eq!(
            auth.prepare_current_user_range(stack.base - 8, 8, CurrentUserAccess::Read)
                .err(),
            Some(KernelStatus::InvalidUserBuffer)
        );

        let satp = auth
            .publication
            .current_execution
            .unwrap()
            .address_space_satp;
        auth.publication.current_execution = Some(
            CurrentExecutionProjection::from_scheduler_publication(
                fact.process,
                fact.thread,
                satp ^ 1,
            )
            .unwrap(),
        );
        assert_eq!(
            auth.prepare_current_user_range(entry.base, 8, CurrentUserAccess::Read)
                .err(),
            Some(KernelStatus::OperationDenied)
        );

        let second_slot = if fact.thread.slot == 0 { 1 } else { 0 };
        let second_thread = ObjectRef::new(HandleType::Thread, second_slot, 1).unwrap();
        auth.threads[second_slot as usize] = ThreadSlot::Ready {
            generation: second_thread.generation,
            process: fact.process,
            execution_class: ExecutionClass::NativeRv64Integer,
        };
        auth.publication.current_execution = Some(
            CurrentExecutionProjection::from_scheduler_publication(
                fact.process,
                second_thread,
                satp,
            )
            .unwrap(),
        );
        let secondary = auth
            .prepare_current_user_range(entry.base, 8, CurrentUserAccess::Read)
            .unwrap();
        assert_eq!(secondary.thread(), second_thread);
        drop(secondary);

        auth.vm
            .protect_4k(
                root,
                entry.base,
                vm::PagePerms {
                    read: true,
                    write: false,
                    execute: false,
                },
            )
            .unwrap();
        assert_eq!(
            auth.prepare_current_user_range(entry.base, 8, CurrentUserAccess::Read)
                .err(),
            Some(KernelStatus::InvalidUserBuffer)
        );
    }

    #[test]
    fn current_user_range_rejects_malformed_ranges_before_current_lookup() {
        let (mut auth, fact) = current_fake_auth();
        let layout = match auth.address_spaces[fact.address_space.slot as usize] {
            AddressSpaceSlot::Live { layout, .. } => layout,
            _ => unreachable!("committed process must own a Live AddressSpace"),
        };
        let entry = layout_record(&layout, testutil::FIXTURE_ENTRY).unwrap();
        auth.publication.current_execution = None;

        assert_eq!(
            auth.prepare_current_user_range(0, 1, CurrentUserAccess::Read)
                .err(),
            Some(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            auth.prepare_current_user_range(entry.base, 0, CurrentUserAccess::Read)
                .err(),
            Some(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            auth.prepare_current_user_range(
                entry.base,
                PROCESS_CONTROL_BUFFER_MAX_BYTES as usize + 1,
                CurrentUserAccess::Read,
            )
            .err(),
            Some(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            auth.prepare_current_user_range(u64::MAX, 2, CurrentUserAccess::Read)
                .err(),
            Some(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            auth.prepare_current_user_range(1 << 39, 1, CurrentUserAccess::Read)
                .err(),
            Some(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            auth.prepare_current_user_range(entry.base, 1, CurrentUserAccess::Read)
                .err(),
            Some(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn boot_capacity_abort_returns_the_exact_token_on_preflight_failure() {
        let mut auth = FakeAuth::new(FakePublication::default());
        let space = auth.address_space_begin().unwrap();
        let prepared = auth
            .reserve_boot_root_launch_capacity(
                space,
                BootGenerationId::new(1).unwrap(),
                RootRoleId::new(7).unwrap(),
                0,
            )
            .unwrap();
        auth.publication.preflight_reject = true;
        let (status, prepared) = auth.abort_boot_root_launch_capacity(prepared).unwrap_err();
        assert_eq!(status, KernelStatus::StalePermit);
        assert!(auth.publication.reserved);
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::Building)
        );

        auth.publication.preflight_reject = false;
        assert!(auth.abort_boot_root_launch_capacity(prepared).is_ok());
        assert!(!auth.publication.reserved);
        auth.abort_building_address_space(space, &mut TestResidentPageLifecycle)
            .unwrap();
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::Reclaimed)
        );
    }

    #[test]
    fn boot_draft_rejects_zero_workspace_generation_before_observation_and_handback_uses_d90() {
        let mut auth = FakeAuth::new(FakePublication::default());
        let generation = BootGenerationId::new(70).unwrap();
        let role = RootRoleId::new(1).unwrap();
        let layout = testutil::fixture_boot_layout(launch(), assembly());
        let space = auth.address_space_begin().unwrap();
        let capacity = auth
            .reserve_boot_root_launch_capacity(space, generation, role, 2)
            .unwrap();
        for record in layout.mappings.iter().flatten().copied() {
            auth.address_space_map(space, record).unwrap();
        }
        auth.address_space_seal(space, layout.seal).unwrap();
        let spec = BootRootLaunchSpec {
            context: BoundExecutionContext {
                subject: ExecutionSubject::BootRoot { generation, role },
                workspace: WorkspaceGeneration {
                    workspace: WorkspaceId::new(20).unwrap(),
                    generation: 1,
                },
                package_instance: PackageInstanceId::new(1).unwrap(),
                process: capacity.process(),
            },
            launch: launch(),
            assembly: assembly(),
            abi_revision: KERNEL_ABI_REVISION,
            execution_class: ExecutionClass::NativeRv64Integer,
            deadline: AbsoluteDeadline::new(150, 3),
            entry: MappingId::new(testutil::FIXTURE_ENTRY).unwrap(),
            entry_offset: testutil::FIXTURE_ENTRY_OFFSET,
            stack: MappingId::new(testutil::FIXTURE_STACK).unwrap(),
            initial_sp_offset: testutil::FIXTURE_SP_OFFSET,
            tls: Some(MappingId::new(testutil::FIXTURE_TLS).unwrap()),
            tls_offset: 0,
            initial_handle_count: 2,
        };

        let mut zero_workspace_generation = spec;
        zero_workspace_generation.context.workspace.generation = 0;
        assert!(matches!(
            auth.prepare_boot_root_launch_draft(&capacity, zero_workspace_generation),
            Err(KernelStatus::InvalidDescriptor)
        ));

        // Effect-free prepare：所有 lifecycle slots 仍是 BootReserved，AS 仍 sealed，
        // target InitialHandleTable 与外部 publication 均没有新观察。
        let plan = auth
            .prepare_boot_root_launch_draft(&capacity, spec)
            .unwrap();
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::InitialLayoutSealed)
        );
        assert!(matches!(
            auth.processes[capacity.process_slot],
            ProcessSlot::BootReserved { .. }
        ));
        assert!(auth
            .publication
            .handles(capacity.process_slot)
            .is_quiescent());
        assert!(auth.publication.reserved);

        let draft = auth.commit_boot_root_launch_draft(capacity, plan);
        assert_eq!(
            auth.process_lifecycle(draft.process()),
            Ok(ProcessLifecycle::Prepared)
        );
        assert_eq!(
            auth.thread_lifecycle(draft.thread()),
            Ok(ThreadLifecycle::Created)
        );
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::DraftBound)
        );
        assert_eq!(auth.handles(draft.process()).unwrap().occupied(), 0);
        assert_eq!(auth.handles(draft.process()).unwrap().pending(), 0);

        let mut initial_handles = [
            Some(
                PreparedBootInitialHandle::from_typed_producer(0, draft.process(), grant(READ, 0))
                    .unwrap(),
            ),
            Some(
                PreparedBootInitialHandle::from_typed_producer(
                    2,
                    object(HandleType::Endpoint, 90, 1),
                    grant(READ, 1),
                )
                .unwrap(),
            ),
        ];
        let handle_plan = auth
            .prepare_boot_root_handle_staging(&draft, &initial_handles)
            .unwrap();
        let snapshot =
            auth.commit_boot_root_handle_staging(&draft, handle_plan, &mut initial_handles);
        assert_ne!(snapshot.bytes(), [0; 32]);
        assert_eq!(auth.boot_root_initial_handle_snapshot(&draft), Ok(snapshot));
        assert_eq!(auth.handles(draft.process()).unwrap().occupied(), 0);
        assert_eq!(auth.handles(draft.process()).unwrap().pending(), 2);
        assert!(matches!(
            auth.prepare_boot_root_launch_handback(&draft),
            Err(KernelStatus::StalePermit)
        ));
        let handle_abort = auth.prepare_boot_root_handle_abort(&draft).unwrap();
        let mut objects = FakeObjects::new();
        assert_eq!(
            auth.commit_boot_root_handle_abort(handle_abort, &mut objects),
            2
        );
        assert_eq!(objects.releases, 1);
        assert!(auth.handles(draft.process()).unwrap().is_quiescent());

        // production reservation 漂移时 handback 只读失败，不提前交回 AS 或改变进程。
        auth.publication.preflight_reject = true;
        assert!(matches!(
            auth.prepare_boot_root_launch_handback(&draft),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(
            auth.process_lifecycle(draft.process()),
            Ok(ProcessLifecycle::Prepared)
        );
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::DraftBound)
        );

        auth.publication.preflight_reject = false;
        let prepared = auth.prepare_boot_root_launch_handback(&draft).unwrap();
        let handback = auth.commit_boot_root_launch_handback(draft, prepared);
        let process = handback.process();
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::InitialLayoutSealed)
        );
        assert!(!auth.publication.reserved);

        // AS 已交回 materializer，D90 明确不要求/不接受 AddressSpace receipt。
        let termination = auth
            .declare_exit(
                process,
                exit_id(),
                TerminationCause::StartFailed,
                TerminationActor::Kernel,
                0,
            )
            .unwrap();
        assert_eq!(termination.address_space, None);
        auth.begin_reclaim(process, exit_id()).unwrap();
        assert_eq!(
            auth.record_reclaim_receipt(process, exit_id(), ReclaimDomain::AddressSpace),
            Err(KernelStatus::InvalidDescriptor)
        );
        auth.record_boot_empty_handle_table_reclaim(&handback, exit_id())
            .unwrap();
        auth.finalize(process, exit_id(), &mut FakeObjects::new())
            .unwrap();
        assert!(auth.close_boot_start_failed_authority(handback).is_ok());

        let sealed_rollback = auth
            .prepare_boot_layout_rollback(
                space,
                generation,
                role,
                initial_layout_seal_digest(&layout.seal),
            )
            .unwrap();
        auth.commit_boot_layout_rollback(sealed_rollback);
        auth.abort_building_address_space(space, &mut TestResidentPageLifecycle)
            .unwrap();
        assert_eq!(
            auth.address_space_phase(space),
            Ok(AddressSpacePhase::Reclaimed)
        );
    }

    #[test]
    fn production_reservation_is_reserved_preflighted_and_released() {
        let mut auth = FakeAuth::new(FakePublication::default());
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let words = testutil::fixture_words(launch(), assembly(), package());
        let PreparedLaunch { process, permit } =
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &words).unwrap();
        let process = testutil::resolve_ref(&source, process, HandleType::Process).unwrap();
        let permit = testutil::resolve_ref(&source, permit, HandleType::StartPermit).unwrap();
        assert!(auth.publication.reserved);

        // commit 消费 reservation（发布后槽转正）。
        let plan = auth
            .start_commit_preflight(
                &mut source,
                permit,
                &mut FakeObjects::new(),
                Deadline::new(50, 3),
            )
            .unwrap();
        let fact = auth.commit_start(&mut source, plan);
        assert!(!auth.publication.reserved);
        assert_eq!(auth.process_lifecycle(process), Ok(ProcessLifecycle::Live));
        assert_eq!(fact.thread, auth.start_fact(process).unwrap().thread);
    }

    #[test]
    fn production_reservation_reject_is_terminal_abort_at_preflight() {
        // preflight 阶段 fake 拒绝（旧 generation reservation）-> terminal
        // abort：StartFailed + staging 回滚，无任何发布。
        let mut auth = FakeAuth::new(FakePublication::default());
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let words = testutil::fixture_words(launch(), assembly(), package());
        let PreparedLaunch { process, permit } =
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &words).unwrap();
        let process = testutil::resolve_ref(&source, process, HandleType::Process).unwrap();
        let permit = testutil::resolve_ref(&source, permit, HandleType::StartPermit).unwrap();
        let original = source
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let mut objects = FakeObjects::new();
        stage(
            &mut auth,
            &mut source,
            permit,
            original,
            TransferMode::Move,
            0,
            &mut objects,
        )
        .unwrap();

        auth.publication.preflight_reject = true;
        assert!(matches!(
            auth.start_commit_preflight(&mut source, permit, &mut objects, Deadline::new(50, 3)),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
        assert!(source.resolve(original, HandleType::File, READ).is_ok());
        assert_eq!(auth.handles(process).unwrap().pending(), 0);
        // abort 路径撤下 reservation token（真实槽留到 D90）。
        auth.publication.preflight_reject = false;
        auth.declare_exit(
            process,
            exit_id(),
            TerminationCause::StartFailed,
            TerminationActor::Kernel,
            0,
        )
        .unwrap();
        assert!(!auth.publication.reserved);
        assert_eq!(auth.publication.release_calls, 1);
    }

    #[test]
    fn reserve_failure_makes_start_prepare_atomic() {
        // fake 的 reserve 失败（槽被占）-> StartPrepare 失败，不留部分预留、
        // 不留下 Process/permit，AS handle 原样保留。
        let mut auth = FakeAuth::new(FakePublication::default());
        auth.publication.reserved = true; // production 槽已被其它路径占用
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let words = testutil::fixture_words(launch(), assembly(), package());
        let space_handle = install_kernel_handle(&mut source, space).unwrap();
        assert_eq!(
            auth.start_prepare(
                &mut source,
                authority,
                &words,
                space_handle,
                TransferMode::Move,
                Deadline::new(50, 3),
            ),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(
            source
                .resolve(space_handle, HandleType::AddressSpace, Rights::NONE)
                .unwrap()
                .object,
            space
        );
        assert_eq!(auth.authority_usage(authority), Ok((2, 0)));
        assert_eq!(
            auth.processes
                .iter()
                .filter(|s| matches!(s, ProcessSlot::Prepared { .. }))
                .count(),
            0
        );
        assert_eq!(auth.publication.reserve_calls, 0);
    }

    #[test]
    fn commit_start_is_infallible_and_half_commit_is_unconstructible() {
        // commit_start 不返回 Result（编译期）；preflight 失败路径不产生任何
        // 发布 mutation——唯一 mutation 是 terminal abort 的原子清理。
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        let original = source
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let mut objects = FakeObjects::new();
        stage(
            &mut auth,
            &mut source,
            permit,
            original,
            TransferMode::Move,
            0,
            &mut objects,
        )
        .unwrap();

        // staged grant revocation：preflight 失败（terminal abort），
        // handles 从未发布、Thread 从未 Ready、permit 从未 Consumed。
        objects.revocation = RevocationStamp::new(11, 10);
        assert!(matches!(
            auth.start_commit_preflight(&mut source, permit, &mut objects, Deadline::new(50, 3),),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
        assert_eq!(auth.handles(process).unwrap().pending(), 0);
        assert_eq!(auth.handles(process).unwrap().occupied(), 0);
        assert!(source.resolve(original, HandleType::File, READ).is_ok());
        // Thread 未发布 Ready：finalize 释放 1 个 thread（Created -> 释放）。
        let exit = exit_id();
        auth.declare_exit(
            process,
            exit,
            TerminationCause::StartFailed,
            TerminationActor::Kernel,
            0,
        )
        .unwrap();
        finish_reclaim(&mut auth, process, exit);
        let finalized = auth.finalize(process, exit, &mut objects).unwrap();
        assert_eq!(finalized.threads_released, 1);
    }

    // ------------------------------------------------------------------
    // formal trap 路由（`dispatch_formal_cap_invoke` /
    // `dispatch_formal_current_execution`）的 host 测试。trap 层只做寄存器
    // 薄适配；本组测试直接调用 lib 的纯路由逻辑，走通全部新路由与负向。
    // ------------------------------------------------------------------
    use shared::kernel_abi::{
        CapInvokeControl, HandleAttachment, InvokeMode, OperationId,
        MAX_INVOCATION_DESCRIPTOR_BYTES,
    };

    /// 带 descriptor buffer 支持的测试 ObjectAccess：Buffer 域（canonical
    /// descriptor 读取）+ 任意对象的 retain/release/revocation（staged grant
    /// 检查与 InitialHandle staging）。
    struct FormalObjects {
        revocation: RevocationStamp,
        buffer_object: Option<ObjectRef>,
        buffer_bytes: [u8; MAX_INVOCATION_DESCRIPTOR_BYTES as usize],
        buffer_len: usize,
        clock_object: Option<ObjectRef>,
        clock_owner: Option<ObjectRef>,
        clock_lifecycle_epoch: Option<LifecycleEpoch>,
        clock_reads: core::cell::Cell<usize>,
        bulk_window: Option<(
            ObjectRef,
            ObjectRef,
            AddressSpaceId,
            shared::kernel_abi::BufferLocalWindowObservation,
        )>,
        retains: usize,
        releases: usize,
    }

    impl FormalObjects {
        fn new() -> Self {
            Self {
                revocation: RevocationStamp::new(11, 9),
                buffer_object: None,
                buffer_bytes: [0; MAX_INVOCATION_DESCRIPTOR_BYTES as usize],
                buffer_len: 0,
                clock_object: None,
                clock_owner: None,
                clock_lifecycle_epoch: None,
                clock_reads: core::cell::Cell::new(0),
                bulk_window: None,
                retains: 0,
                releases: 0,
            }
        }

        fn set_descriptor(&mut self, object: ObjectRef, bytes: &[u8]) {
            self.buffer_object = Some(object);
            self.buffer_bytes[..bytes.len()].copy_from_slice(bytes);
            self.buffer_len = bytes.len();
        }

        fn set_clock(
            &mut self,
            object: ObjectRef,
            owner: ObjectRef,
            lifecycle_epoch: LifecycleEpoch,
        ) {
            self.clock_object = Some(object);
            self.clock_owner = Some(owner);
            self.clock_lifecycle_epoch = Some(lifecycle_epoch);
        }

        fn set_bulk_window(
            &mut self,
            object: ObjectRef,
            provider: ObjectRef,
            provider_space: AddressSpaceId,
            observation: shared::kernel_abi::BufferLocalWindowObservation,
        ) {
            self.bulk_window = Some((object, provider, provider_space, observation));
        }
    }

    impl ObjectAccess for FormalObjects {
        fn current_revocation(&self, _object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
            Ok(self.revocation)
        }

        fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
            if self.buffer_object == Some(object) {
                Ok(self.buffer_len)
            } else {
                Err(KernelStatus::WrongHandleType)
            }
        }

        fn read_buffer_exact(
            &self,
            object: ObjectRef,
            output: &mut [u8],
        ) -> Result<(), KernelStatus> {
            if self.buffer_object != Some(object) {
                return Err(KernelStatus::WrongHandleType);
            }
            output.copy_from_slice(&self.buffer_bytes[..output.len()]);
            Ok(())
        }

        fn retain(&mut self, _object: ObjectRef) -> Result<(), KernelStatus> {
            self.retains += 1;
            Ok(())
        }

        fn release(&mut self, _object: ObjectRef) {
            self.releases += 1;
        }
    }

    impl BootMonotonicClockAccess for FormalObjects {
        fn read_boot_monotonic_snapshot(
            &self,
            object: ObjectRef,
            caller: ObjectRef,
            caller_lifecycle_epoch: LifecycleEpoch,
            snapshot: Deadline,
        ) -> Result<Deadline, KernelStatus> {
            if self.clock_object != Some(object) {
                return Err(KernelStatus::WrongHandleType);
            }
            if self.clock_owner != Some(caller) {
                return Err(KernelStatus::OperationDenied);
            }
            if self.clock_lifecycle_epoch != Some(caller_lifecycle_epoch) {
                return Err(KernelStatus::StalePermit);
            }
            self.clock_reads.set(self.clock_reads.get() + 1);
            Ok(snapshot)
        }
    }

    impl BulkBufferLocalWindowAccess for FormalObjects {
        fn describe_local_bulk_buffer(
            &self,
            object: ObjectRef,
            provider: ObjectRef,
            provider_space: AddressSpaceId,
        ) -> Result<shared::kernel_abi::BufferLocalWindowObservation, KernelStatus> {
            match self.bulk_window {
                Some((expected_object, expected_provider, expected_space, observation))
                    if object == expected_object
                        && provider == expected_provider
                        && provider_space == expected_space =>
                {
                    Ok(observation)
                }
                Some(_) => Err(KernelStatus::OperationDenied),
                None => Err(KernelStatus::UnsupportedOperation),
            }
        }
    }

    /// Formal route fixture wrapper：生产 caller 由 trap exact generation 投影；
    /// host route 测试统一使用可信 coordinator fixture。
    fn dispatch_formal_cap_invoke(
        life: &mut Auth,
        table: &mut HandleTable<8>,
        objects: &mut FormalObjects,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> TrapResultWords {
        super::dispatch_formal_cap_invoke(life, coordinator(), table, objects, request, now)
    }

    fn dispatch_formal_current_execution<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        const V: usize,
        const WT: usize,
        const WS: usize,
        const WR: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
    >(
        life: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        waits: &mut WaitCore<WT, WS, WR>,
        process: ObjectRef,
        request: CurrentExecutionRequest,
    ) -> FormalExecutionResult {
        super::dispatch_formal_current_execution(
            life,
            &mut FakeObjects::new(),
            waits,
            process,
            request,
        )
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// canonical invocation descriptor 编码（header + words + attachments）。
    fn encode_invocation_descriptor(
        words: &[u64],
        attachments: &[HandleAttachment],
    ) -> ([u8; MAX_INVOCATION_DESCRIPTOR_BYTES as usize], usize) {
        let mut bytes = [0u8; MAX_INVOCATION_DESCRIPTOR_BYTES as usize];
        let word_count = words.len() as u16;
        let attachment_count = attachments.len() as u16;
        let words_offset = if words.is_empty() { 0u32 } else { 32 };
        let after_words = 32 + words.len() * 8;
        let attachments_offset = if attachments.is_empty() {
            0u32
        } else {
            after_words as u32
        };
        let total = after_words + attachments.len() * HandleAttachment::BYTE_LEN;
        put_u32(&mut bytes, 0, KERNEL_ABI_REVISION);
        bytes[4..6].copy_from_slice(&32u16.to_le_bytes());
        bytes[6..8].copy_from_slice(&0u16.to_le_bytes());
        bytes[8..10].copy_from_slice(&word_count.to_le_bytes());
        bytes[10..12].copy_from_slice(&attachment_count.to_le_bytes());
        put_u32(&mut bytes, 12, words_offset);
        put_u32(&mut bytes, 16, attachments_offset);
        put_u32(&mut bytes, 20, total as u32);
        put_u32(&mut bytes, 24, 0);
        put_u32(&mut bytes, 28, 0);
        for (index, word) in words.iter().enumerate() {
            let offset = words_offset as usize + index * 8;
            bytes[offset..offset + 8].copy_from_slice(&word.to_le_bytes());
        }
        for (index, attachment) in attachments.iter().enumerate() {
            let offset = attachments_offset as usize + index * HandleAttachment::BYTE_LEN;
            bytes[offset..offset + HandleAttachment::BYTE_LEN]
                .copy_from_slice(&attachment.to_le_bytes());
        }
        (bytes, total)
    }

    fn cap_invoke_request(
        target: RawHandle,
        operation: OperationId,
        descriptor: RawHandle,
    ) -> CapInvokeRequest {
        let kind = target.decode().map(|parts| parts.kind);
        let attachment_count = match (kind, operation) {
            (Some(HandleType::LaunchAuthority), OP_START_PREPARE)
            | (Some(HandleType::StartPermit), OP_START_STAGE_HANDLES) => 1,
            _ => 0,
        };
        let deadline = if operation == META_OPERATION_CLOSE {
            AbsoluteDeadline::new(0, 0)
        } else {
            AbsoluteDeadline::new(50, 3)
        };
        CapInvokeRequest {
            target,
            control: CapInvokeControl::new(operation, InvokeMode::Blocking, 0, attachment_count)
                .unwrap(),
            deadline,
            inline_words: [0; 2],
            descriptor,
        }
    }

    fn move_attachment(handle: RawHandle, rights: u64) -> HandleAttachment {
        HandleAttachment {
            handle,
            rights,
            deadline_ticks: 90,
            operation_budget_ceiling: 32,
            deadline_epoch: 3,
            transfer_mode: TransferMode::Move as u8,
            delegation_depth: 1,
            reserved: 0,
        }
    }

    #[allow(clippy::type_complexity)]
    fn live_process_ref<
        const P: usize,
        const T: usize,
        const Q: usize,
        const H: usize,
        const AS: usize,
        const A: usize,
        const V: usize,
        PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>,
    >(
        auth: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
    ) -> ObjectRef {
        // prepared + 完整 StartCommit 后返回 Live process。
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, process, permit) = prepared(auth, &mut source);
        commit(auth, &mut source, permit, &mut FakeObjects::new()).unwrap();
        process
    }

    #[test]
    fn formal_route_launch_transaction_end_to_end() {
        use crate::capability::BUFFER_READ;

        let mut auth = Auth::new(NoopPublication::new());
        let mut table: HandleTable<8> = HandleTable::new();
        let mut objects = FormalObjects::new();
        let now = Deadline::new(50, 3);

        // 铸造 authority + sealed AS + descriptor buffer（Move(AS)）。
        let authority_ref = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let authority_handle = table.issue(authority_ref, grant(READ, 0)).unwrap();
        let space_handle = table.issue(space, grant(READ, 0)).unwrap();
        let buffer_ref = ObjectRef::new(HandleType::Buffer, 9, 1).unwrap();
        let buffer_handle = table.issue(buffer_ref, grant(BUFFER_READ, 0)).unwrap();

        // StartPrepare：11-word descriptor + 唯一 Move(AddressSpaceHandle)。
        let words = testutil::fixture_words(launch(), assembly(), package());
        let (encoded, total) =
            encode_invocation_descriptor(&words, &[move_attachment(space_handle, READ.bits())]);
        objects.set_descriptor(buffer_ref, &encoded[..total]);
        let result = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(authority_handle, OP_START_PREPARE, buffer_handle),
            now,
        );
        assert_eq!(
            result.words[0],
            KernelStatus::Success as u64,
            "StartPrepare 返回 [Success, process_raw, permit_raw, 0]"
        );
        assert_ne!(result.words[1], 0, "a1 = ProcessHandle raw");
        assert_ne!(result.words[2], 0, "a2 = StartPermit raw");
        assert_eq!(result.words[3], 0);
        let process_raw = RawHandle::from_raw_unchecked(result.words[1]);
        let permit_raw = RawHandle::from_raw_unchecked(result.words[2]);
        assert_eq!(process_raw.decode().unwrap().kind, HandleType::Process);
        assert_eq!(permit_raw.decode().unwrap().kind, HandleType::StartPermit);
        let process = table
            .resolve(process_raw, HandleType::Process, Rights::NONE)
            .unwrap()
            .object;
        let _permit = table
            .resolve(permit_raw, HandleType::StartPermit, Rights::NONE)
            .unwrap()
            .object;
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::Prepared)
        );

        // StartStageHandles：1 个 Move attachment，words[0] = 目标 slot 0。
        let staged = table
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let (encoded, total) =
            encode_invocation_descriptor(&[0], &[move_attachment(staged, READ.bits())]);
        objects.set_descriptor(buffer_ref, &encoded[..total]);
        let result = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(permit_raw, OP_START_STAGE_HANDLES, buffer_handle),
            now,
        );
        assert_eq!(result.words, [KernelStatus::Success as u64, 1, 0, 0]);
        assert_eq!(auth.handles(process).unwrap().pending(), 1);

        // StartCommit：a6=0 无 inline word/attachment。
        let result = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(permit_raw, OP_START_COMMIT, RawHandle::INVALID),
            now,
        );
        assert_eq!(
            result.words[0],
            KernelStatus::Success as u64,
            "StartCommit 返回 [Success, lifecycle_epoch, start_commit_sequence, 0]"
        );
        assert_eq!(result.words[1], 1);
        assert_eq!(result.words[2], 1);
        assert_eq!(auth.process_lifecycle(process), Ok(ProcessLifecycle::Live));
        assert_eq!(auth.handles(process).unwrap().occupied(), 1);
        assert_eq!(auth.handles(process).unwrap().pending(), 0);

        // 重复 StartCommit：完全相同结果（幂等）。
        let again = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(permit_raw, OP_START_COMMIT, RawHandle::INVALID),
            now,
        );
        assert_eq!(again.words, result.words);
        // StartCommit 带 descriptor/attachment：InvalidDescriptor 无副作用。
        let bad = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(permit_raw, OP_START_COMMIT, buffer_handle),
            now,
        );
        assert_eq!(bad.words[0], KernelStatus::InvalidDescriptor as u64);
        assert_eq!(auth.process_lifecycle(process), Ok(ProcessLifecycle::Live));
    }

    #[test]
    fn formal_route_rejects_noncanonical_start_attempts_before_mutation() {
        use crate::capability::BUFFER_READ;

        let mut auth = Auth::new(NoopPublication::new());
        let mut table: HandleTable<8> = HandleTable::new();
        let mut objects = FormalObjects::new();
        let now = Deadline::new(50, 3);
        let authority_ref = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let authority_handle = table.issue(authority_ref, grant(READ, 0)).unwrap();
        let space_handle = table.issue(space, grant(READ, 0)).unwrap();
        let buffer_ref = ObjectRef::new(HandleType::Buffer, 9, 1).unwrap();
        let buffer_handle = table.issue(buffer_ref, grant(BUFFER_READ, 0)).unwrap();
        let words = testutil::fixture_words(launch(), assembly(), package());
        let (encoded, total) =
            encode_invocation_descriptor(&words, &[move_attachment(space_handle, READ.bits())]);
        objects.set_descriptor(buffer_ref, &encoded[..total]);
        let canonical = cap_invoke_request(authority_handle, OP_START_PREPARE, buffer_handle);

        let malformed = [
            (
                CapInvokeRequest {
                    control: CapInvokeControl::new(OP_START_PREPARE, InvokeMode::Blocking, 0, 0)
                        .unwrap(),
                    ..canonical
                },
                KernelStatus::InvalidDescriptor,
            ),
            (
                CapInvokeRequest {
                    control: CapInvokeControl::new(OP_START_PREPARE, InvokeMode::Start, 0, 1)
                        .unwrap(),
                    ..canonical
                },
                KernelStatus::InvalidDescriptor,
            ),
            (
                CapInvokeRequest {
                    deadline: AbsoluteDeadline::new(50, 0),
                    ..canonical
                },
                KernelStatus::InvalidDescriptor,
            ),
            (
                CapInvokeRequest {
                    deadline: AbsoluteDeadline::new(49, 3),
                    ..canonical
                },
                KernelStatus::DeadlineExceeded,
            ),
            (
                CapInvokeRequest {
                    deadline: AbsoluteDeadline::new(50, 4),
                    ..canonical
                },
                KernelStatus::ClockEpochMismatch,
            ),
            (
                CapInvokeRequest {
                    inline_words: [1, 0],
                    ..canonical
                },
                KernelStatus::InvalidDescriptor,
            ),
        ];
        for (request, expected) in malformed {
            let result =
                dispatch_formal_cap_invoke(&mut auth, &mut table, &mut objects, request, now);
            assert_eq!(result.words, [expected as u64, 0, 0, 0]);
            assert!(table
                .resolve(space_handle, HandleType::AddressSpace, Rights::NONE)
                .is_ok());
        }

        // None of the malformed attempts consumed the launch id, draft budget, AddressSpace, or
        // descriptor authority; the exact same canonical request must still succeed.
        let accepted =
            dispatch_formal_cap_invoke(&mut auth, &mut table, &mut objects, canonical, now);
        assert_eq!(accepted.words[0], KernelStatus::Success as u64);
    }

    #[test]
    fn formal_route_close_start_permit_pre_and_post_commit() {
        use crate::capability::BUFFER_READ;

        // pre-commit Close：幂等 abort——Move source 恢复 exact raw、
        // permit 观察槽释放、Process StartFailed。
        let mut auth = Auth::new(NoopPublication::new());
        let mut table: HandleTable<8> = HandleTable::new();
        let mut objects = FormalObjects::new();
        let now = Deadline::new(50, 3);
        let authority_ref = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let authority_handle = table.issue(authority_ref, grant(READ, 0)).unwrap();
        let space_handle = table.issue(space, grant(READ, 0)).unwrap();
        let buffer_ref = ObjectRef::new(HandleType::Buffer, 9, 1).unwrap();
        let buffer_handle = table.issue(buffer_ref, grant(BUFFER_READ, 0)).unwrap();
        let staged = table
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let words = testutil::fixture_words(launch(), assembly(), package());
        let (encoded, total) =
            encode_invocation_descriptor(&words, &[move_attachment(space_handle, READ.bits())]);
        objects.set_descriptor(buffer_ref, &encoded[..total]);
        let prepare = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(authority_handle, OP_START_PREPARE, buffer_handle),
            now,
        );
        assert_eq!(prepare.words[0], KernelStatus::Success as u64);
        let permit_raw = RawHandle::from_raw_unchecked(prepare.words[2]);
        let process = table
            .resolve(
                RawHandle::from_raw_unchecked(prepare.words[1]),
                HandleType::Process,
                Rights::NONE,
            )
            .unwrap()
            .object;
        let (encoded, total) =
            encode_invocation_descriptor(&[0], &[move_attachment(staged, READ.bits())]);
        objects.set_descriptor(buffer_ref, &encoded[..total]);
        let staged_result = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(permit_raw, OP_START_STAGE_HANDLES, buffer_handle),
            now,
        );
        assert_eq!(staged_result.words[0], KernelStatus::Success as u64);
        let staged_parts = staged.decode().unwrap();

        // meta Close(StartPermit)：pre-commit 幂等 abort + 观察槽释放。
        let close = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(permit_raw, META_OPERATION_CLOSE, RawHandle::INVALID),
            now,
        );
        assert_eq!(close.words[0], KernelStatus::Success as u64);
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
        assert!(table.resolve(staged, HandleType::File, READ).is_ok());
        assert_eq!(staged.decode().unwrap(), staged_parts);
        assert_eq!(auth.handles(process).unwrap().pending(), 0);
        assert_eq!(
            table.resolve(permit_raw, HandleType::StartPermit, Rights::NONE),
            Err(KernelStatus::StaleHandle)
        );
        // 重复 Close：permit 观察槽已释放，路由在 table resolve 处无副作用
        // 失败（StaleHandle）；authority 侧 permit 已 Aborted。
        let again = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(permit_raw, META_OPERATION_CLOSE, RawHandle::INVALID),
            now,
        );
        assert_eq!(again.words[0], KernelStatus::StaleHandle as u64);

        // post-commit Close：只释放观察权，不影响 Live Process。
        let mut auth = Auth::new(NoopPublication::new());
        let mut table: HandleTable<8> = HandleTable::new();
        let mut objects = FormalObjects::new();
        let authority_ref = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let authority_handle = table.issue(authority_ref, grant(READ, 0)).unwrap();
        let space_handle = table.issue(space, grant(READ, 0)).unwrap();
        let buffer_ref = ObjectRef::new(HandleType::Buffer, 9, 1).unwrap();
        let buffer_handle = table.issue(buffer_ref, grant(BUFFER_READ, 0)).unwrap();
        let (encoded, total) =
            encode_invocation_descriptor(&words, &[move_attachment(space_handle, READ.bits())]);
        objects.set_descriptor(buffer_ref, &encoded[..total]);
        let prepare = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(authority_handle, OP_START_PREPARE, buffer_handle),
            now,
        );
        let permit_raw = RawHandle::from_raw_unchecked(prepare.words[2]);
        let process = table
            .resolve(
                RawHandle::from_raw_unchecked(prepare.words[1]),
                HandleType::Process,
                Rights::NONE,
            )
            .unwrap()
            .object;
        let commit_result = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(permit_raw, OP_START_COMMIT, RawHandle::INVALID),
            now,
        );
        assert_eq!(commit_result.words[0], KernelStatus::Success as u64);
        let close = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(permit_raw, META_OPERATION_CLOSE, RawHandle::INVALID),
            now,
        );
        assert_eq!(close.words[0], KernelStatus::Success as u64);
        assert_eq!(auth.process_lifecycle(process), Ok(ProcessLifecycle::Live));
        assert_eq!(auth.start_fact(process).unwrap().start_commit_sequence, 1);
    }

    #[test]
    fn formal_clock_now_binds_grant_owner_and_one_authoritative_snapshot() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut table: HandleTable<8> = HandleTable::new();
        let mut objects = FormalObjects::new();
        let now = Deadline::new(50, 3);
        let (_, caller, permit) = prepared(&mut auth, &mut table);
        let plan = auth
            .start_commit_preflight(&mut table, permit, &mut objects, now)
            .unwrap();
        let fact = auth.commit_start(&mut table, plan);
        let clock = object(HandleType::Clock, 7, 1);
        objects.set_clock(clock, caller, fact.lifecycle_epoch);
        let clock_handle = table
            .issue(clock, grant(Rights::from_bits(CLOCK_RIGHT_READ_NOW), 0))
            .unwrap();
        let canonical = CapInvokeRequest {
            target: clock_handle,
            control: CapInvokeControl::new(CLOCK_OPERATION_NOW, InvokeMode::Blocking, 0, 0)
                .unwrap(),
            deadline: AbsoluteDeadline::new(0, 0),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        };
        let result = super::dispatch_formal_cap_invoke(
            &mut auth,
            caller,
            &mut table,
            &mut objects,
            canonical,
            now,
        );
        assert_eq!(
            result.words,
            [
                KernelStatus::Success as u64,
                now.ticks,
                u64::from(now.clock_epoch),
                0,
            ]
        );
        assert_eq!(objects.clock_reads.get(), 1);

        let malformed = CapInvokeRequest {
            deadline: AbsoluteDeadline::new(1, 3),
            ..canonical
        };
        let rejected = super::dispatch_formal_cap_invoke(
            &mut auth,
            caller,
            &mut table,
            &mut objects,
            malformed,
            now,
        );
        assert_eq!(
            rejected.words,
            [KernelStatus::InvalidDescriptor as u64, 0, 0, 0]
        );
        assert_eq!(objects.clock_reads.get(), 1);

        let wrong_right_clock = object(HandleType::Clock, 8, 1);
        objects.set_clock(wrong_right_clock, caller, fact.lifecycle_epoch);
        let wrong_right = table
            .issue(wrong_right_clock, grant(Rights::NONE, 0))
            .unwrap();
        let rejected = super::dispatch_formal_cap_invoke(
            &mut auth,
            caller,
            &mut table,
            &mut objects,
            CapInvokeRequest {
                target: wrong_right,
                ..canonical
            },
            now,
        );
        assert_eq!(
            rejected.words,
            [KernelStatus::OperationDenied as u64, 0, 0, 0]
        );
        assert_eq!(objects.clock_reads.get(), 1);
    }

    #[test]
    fn formal_buffer_window_observation_binds_live_provider_and_exact_mapping() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut table: HandleTable<8> = HandleTable::new();
        let mut objects = FormalObjects::new();
        let now = Deadline::new(50, 3);
        let (_, caller, permit) = prepared(&mut auth, &mut table);
        let plan = auth
            .start_commit_preflight(&mut table, permit, &mut objects, now)
            .unwrap();
        let fact = auth.commit_start(&mut table, plan);
        let buffer = object(HandleType::Buffer, 17, 1);
        let buffer_handle = table.issue(buffer, grant(BUFFER_READ, 0)).unwrap();
        let observation = shared::kernel_abi::BufferLocalWindowObservation::new(
            0x5000_0000,
            0x2000,
            shared::kernel_abi::BUFFER_RIGHT_READ,
        )
        .unwrap();
        objects.set_bulk_window(buffer, caller, fact.address_space, observation);
        let canonical = CapInvokeRequest {
            target: buffer_handle,
            control: CapInvokeControl::new(
                BUFFER_OPERATION_DESCRIBE_LOCAL_WINDOW,
                InvokeMode::Blocking,
                0,
                0,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(80, 3),
            inline_words: [0, 0],
            descriptor: RawHandle::INVALID,
        };
        let result = super::dispatch_formal_cap_invoke(
            &mut auth,
            caller,
            &mut table,
            &mut objects,
            canonical,
            now,
        );
        assert_eq!(
            result.words,
            [
                KernelStatus::Success as u64,
                observation.gva(),
                observation.length(),
                observation.access(),
            ]
        );

        let malformed = CapInvokeRequest {
            inline_words: [1, 0],
            ..canonical
        };
        assert_eq!(
            super::dispatch_formal_cap_invoke(
                &mut auth,
                caller,
                &mut table,
                &mut objects,
                malformed,
                now,
            )
            .words,
            [KernelStatus::InvalidDescriptor as u64, 0, 0, 0]
        );
        let expired = CapInvokeRequest {
            deadline: AbsoluteDeadline::new(now.ticks - 1, now.clock_epoch),
            ..canonical
        };
        assert_eq!(
            super::dispatch_formal_cap_invoke(
                &mut auth,
                caller,
                &mut table,
                &mut objects,
                expired,
                now,
            )
            .words,
            [KernelStatus::DeadlineExceeded as u64, 0, 0, 0]
        );
    }

    #[test]
    fn formal_route_falls_back_and_rejects_without_side_effects() {
        use crate::capability::BUFFER_READ;

        let mut auth = Auth::new(NoopPublication::new());
        let mut table: HandleTable<8> = HandleTable::new();
        let mut objects = FormalObjects::new();
        let now = Deadline::new(50, 3);

        // 非 LaunchAuthority/StartPermit target：落回 dispatch_cap_invoke
        // （meta + provider 面）——File + op1 = UnsupportedOperation。
        let file = table
            .issue(object(HandleType::File, 7, 1), grant(READ, 1))
            .unwrap();
        let result = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(file, OP_START_PREPARE, RawHandle::INVALID),
            now,
        );
        assert_eq!(result.words[0], KernelStatus::UnsupportedOperation as u64);

        // StartPermit + 未知 operation：无副作用 UnsupportedOperation。
        let authority_ref = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let authority_handle = table.issue(authority_ref, grant(READ, 0)).unwrap();
        let space_handle = table.issue(space, grant(READ, 0)).unwrap();
        let buffer_ref = ObjectRef::new(HandleType::Buffer, 9, 1).unwrap();
        let buffer_handle = table.issue(buffer_ref, grant(BUFFER_READ, 0)).unwrap();
        let words = testutil::fixture_words(launch(), assembly(), package());
        let (encoded, total) =
            encode_invocation_descriptor(&words, &[move_attachment(space_handle, READ.bits())]);
        objects.set_descriptor(buffer_ref, &encoded[..total]);
        let prepare = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(authority_handle, OP_START_PREPARE, buffer_handle),
            now,
        );
        assert_eq!(prepare.words[0], KernelStatus::Success as u64);
        let permit_raw = RawHandle::from_raw_unchecked(prepare.words[2]);
        let unknown = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(permit_raw, OperationId(0x0000_0007), RawHandle::INVALID),
            now,
        );
        assert_eq!(unknown.words[0], KernelStatus::UnsupportedOperation as u64);

        // 无效 raw target：InvalidHandle 无副作用。
        let forged = RawHandle::from_raw_unchecked(0xDEAD);
        let invalid = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(forged, OP_START_PREPARE, RawHandle::INVALID),
            now,
        );
        assert_eq!(invalid.words[0], KernelStatus::InvalidHandle as u64);
    }

    #[test]
    fn formal_route_stale_authority_and_exhaustion_are_atomic() {
        use crate::capability::BUFFER_READ;

        // authority revoke 后 StartPrepare：StaleHandle，原子无状态。
        let mut auth = Auth::new(NoopPublication::new());
        let mut table: HandleTable<8> = HandleTable::new();
        let mut objects = FormalObjects::new();
        let now = Deadline::new(50, 3);
        let authority_ref = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let authority_handle = table.issue(authority_ref, grant(READ, 0)).unwrap();
        let space_handle = table.issue(space, grant(READ, 0)).unwrap();
        let buffer_ref = ObjectRef::new(HandleType::Buffer, 9, 1).unwrap();
        let buffer_handle = table.issue(buffer_ref, grant(BUFFER_READ, 0)).unwrap();
        let words = testutil::fixture_words(launch(), assembly(), package());
        let (encoded, total) =
            encode_invocation_descriptor(&words, &[move_attachment(space_handle, READ.bits())]);
        objects.set_descriptor(buffer_ref, &encoded[..total]);
        auth.revoke_launch_authority(authority_ref).unwrap();
        let stale = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(authority_handle, OP_START_PREPARE, buffer_handle),
            now,
        );
        assert_eq!(stale.words[0], KernelStatus::StaleHandle as u64);
        assert!(table
            .resolve(space_handle, HandleType::AddressSpace, Rights::NONE)
            .is_ok());

        // draft budget 耗尽：ResourceExhausted 无副作用。
        let mut auth = Auth::new(NoopPublication::new());
        let mut table: HandleTable<8> = HandleTable::new();
        let mut objects = FormalObjects::new();
        let authority = auth
            .mint_launch_authority(LaunchAuthorityScope {
                draft_budget: 1,
                ..testutil::fixture_scope(package())
            })
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let authority_handle = table.issue(authority, grant(READ, 0)).unwrap();
        let space_handle = table.issue(space, grant(READ, 0)).unwrap();
        let buffer_ref = ObjectRef::new(HandleType::Buffer, 9, 1).unwrap();
        let buffer_handle = table.issue(buffer_ref, grant(BUFFER_READ, 0)).unwrap();
        let (encoded, total) =
            encode_invocation_descriptor(&words, &[move_attachment(space_handle, READ.bits())]);
        objects.set_descriptor(buffer_ref, &encoded[..total]);
        let first = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(authority_handle, OP_START_PREPARE, buffer_handle),
            now,
        );
        assert_eq!(first.words[0], KernelStatus::Success as u64);
        let exhausted = dispatch_formal_cap_invoke(
            &mut auth,
            &mut table,
            &mut objects,
            cap_invoke_request(authority_handle, OP_START_PREPARE, buffer_handle),
            now,
        );
        assert_eq!(exhausted.words[0], KernelStatus::ResourceExhausted as u64);
        assert_eq!(auth.authority_usage(authority), Ok((0, 0)));
    }

    #[test]
    fn formal_current_execution_exit_declare_freezes_and_publishes_fact() {
        // ProcessExitDeclare：接受后 ProcessExited——authority 全部 Thread
        // Frozen、可信 TerminationFact 发布、生产真值 freeze 同步。
        let mut auth = FakeAuth::new(FakePublication::default());
        let (process, thread) = {
            let mut source: HandleTable<4> = HandleTable::new();
            let (_, process, permit) = prepared(&mut auth, &mut source);
            let plan = auth
                .start_commit_preflight(
                    &mut source,
                    permit,
                    &mut FakeObjects::new(),
                    Deadline::new(50, 3),
                )
                .unwrap();
            let fact = auth.commit_start(&mut source, plan);
            assert_eq!(
                auth.thread_lifecycle(fact.thread).unwrap(),
                ThreadLifecycle::Ready
            );
            (process, fact.thread)
        };
        let request = CurrentExecutionRequest::ProcessExitDeclare {
            status: 42,
            requested_reason: 0xdead,
        };
        let mut waits: WaitCore<2, 0, 0> = WaitCore::new();
        waits
            .bind_thread(ThreadKey::new(thread.slot, thread.generation).unwrap())
            .unwrap();
        let outcome = dispatch_formal_current_execution(&mut auth, &mut waits, process, request);
        let FormalExecutionResult::ProcessExited(fact) = outcome else {
            panic!("ProcessExitDeclare 必须接受并返回 ProcessExited")
        };
        assert_eq!(fact.process, process);
        assert_eq!(fact.status, 42);
        assert_eq!(fact.cause, TerminationCause::ExitDeclared);
        assert_eq!(fact.actor, TerminationActor::ProcessSelf);
        assert_eq!(fact.exit, FORMAL_EXIT_OPERATION);
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::ExitPending)
        );
        assert_eq!(
            auth.thread_lifecycle(thread).unwrap(),
            ThreadLifecycle::Frozen
        );
        // 生产真值 freeze 同步（D90 exit 面）。
        assert_eq!(auth.publication.freeze_calls, 1);
    }

    #[test]
    fn formal_current_execution_thread_exit_uses_process_termination_path() {
        // ThreadExit（单线程 1 -> 0）：同一条 process termination 路径。
        let mut auth = FakeAuth::new(FakePublication::default());
        let process = live_process_ref(&mut auth);
        let thread = auth.start_fact(process).unwrap().thread;
        let mut waits: WaitCore<2, 0, 0> = WaitCore::new();
        waits
            .bind_thread(ThreadKey::new(thread.slot, thread.generation).unwrap())
            .unwrap();
        let request = CurrentExecutionRequest::ThreadExit { status: 7 };
        let outcome = dispatch_formal_current_execution(&mut auth, &mut waits, process, request);
        let FormalExecutionResult::ProcessExited(fact) = outcome else {
            panic!("ThreadExit 必须走 process termination 路径")
        };
        assert_eq!(fact.status, 7);
        assert_eq!(fact.cause, TerminationCause::ExitDeclared);
        assert_eq!(auth.publication.freeze_calls, 1);
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::ExitPending)
        );
    }

    #[test]
    fn formal_current_execution_yield_and_failed() {
        // Yield：路由返回 Yield（调度副作用由 trap 层执行）。
        let mut auth = FakeAuth::new(FakePublication::default());
        let process = live_process_ref(&mut auth);
        let thread = auth.start_fact(process).unwrap().thread;
        let mut waits: WaitCore<2, 0, 0> = WaitCore::new();
        waits
            .bind_thread(ThreadKey::new(thread.slot, thread.generation).unwrap())
            .unwrap();
        let request = CurrentExecutionRequest::Yield;
        assert!(matches!(
            dispatch_formal_current_execution(&mut auth, &mut waits, process, request),
            FormalExecutionResult::Yield
        ));

        // BootRootReady 在纯 lifecycle dispatcher 只交付 typed digest，不伪造
        // generation receipt；production trap 必须再与 ledger/wait 联合提交。
        assert!(matches!(
            dispatch_formal_current_execution(
                &mut auth,
                &mut waits,
                process,
                CurrentExecutionRequest::BootRootReady {
                    ready_contract_digest: [0x7a; 32],
                },
            ),
            FormalExecutionResult::BootRootReadyRequested(digest) if digest == [0x7a; 32]
        ));
        assert!(matches!(
            dispatch_formal_current_execution(
                &mut auth,
                &mut waits,
                process,
                CurrentExecutionRequest::BootRootReadyFailed {
                    status: 9,
                    mm_stage: None,
                    failure_digest: [0x6b; 32],
                },
            ),
            FormalExecutionResult::BootRootReadyFailedRequested {
                status: 9,
                mm_stage: None,
                failure_digest,
            } if failure_digest == [0x6b; 32]
        ));

        // 不存在的 Process：Failed（无副作用）。
        let ghost = object(HandleType::Process, 9, 1);
        let request = CurrentExecutionRequest::ProcessExitDeclare {
            status: 0,
            requested_reason: 0,
        };
        assert!(matches!(
            dispatch_formal_current_execution(&mut auth, &mut waits, ghost, request),
            FormalExecutionResult::Failed(KernelStatus::InvalidHandle)
        ));
    }

    /// C2-A：记录与真实 PTE 不一致时，StartCommit preflight 的 PTE 实查必须
    /// 拒绝并 terminal abort（Process StartFailed、permit Aborted），不能把
    /// 记录当唯一事实发布一个与页表不符的进程。
    #[test]
    fn pte_evidence_must_match_layout_records_at_commit() {
        use crate::vm::PagePerms;
        use security::Deadline;

        enum Corrupt {
            EntryNotExecutable,
            GuardMapped,
            StackNotWritable,
            ReservedStackPremapped,
        }
        for corruption in [
            Corrupt::EntryNotExecutable,
            Corrupt::GuardMapped,
            Corrupt::StackNotWritable,
            Corrupt::ReservedStackPremapped,
        ] {
            let mut auth = Auth::new(NoopPublication::new());
            let mut source: HandleTable<4> = HandleTable::new();
            let (_, process, permit) = prepared(&mut auth, &mut source);
            let space_slot = auth
                .address_spaces
                .iter()
                .position(|slot| {
                    matches!(slot, AddressSpaceSlot::DraftBound { process: owner, .. } if *owner == process)
                })
                .expect("prepared launch must bind a DraftBound address space");
            let (root, layout) = match auth.address_spaces[space_slot] {
                AddressSpaceSlot::DraftBound { root, layout, .. } => (root, layout),
                _ => unreachable!("located slot must be DraftBound"),
            };
            // 以 fixture 记录定位 entry/stack（content_sealed = entry；guard != 0 = stack）。
            let entry = layout
                .mappings
                .iter()
                .flatten()
                .find(|r| r.content_sealed)
                .expect("fixture must carry a sealed code record");
            let stack = layout
                .mappings
                .iter()
                .flatten()
                .find(|r| r.guard_low_size != 0 || r.guard_high_size != 0)
                .expect("fixture must carry a guarded stack record");
            match corruption {
                // entry RX -> R（记录仍 RX）
                Corrupt::EntryNotExecutable => {
                    auth.vm
                        .protect_4k(
                            root,
                            entry.base,
                            PagePerms {
                                read: true,
                                write: false,
                                execute: false,
                            },
                        )
                        .expect("protect must succeed on a mapped entry page");
                }
                // guard 区间被映射一页（记录仍说未映射）
                Corrupt::GuardMapped => {
                    let guard_va = stack.base - stack.guard_low_size;
                    auth.vm
                        .map_4k(
                            root,
                            guard_va,
                            PagePerms {
                                read: true,
                                write: true,
                                execute: false,
                            },
                        )
                        .expect("map must succeed on a guard VA");
                }
                // SP 所在页 RW -> R（记录仍 RW）：SP = base + initial_sp_offset，
                // 破坏必须落在实查点。
                Corrupt::StackNotWritable => {
                    let plan_here = match auth.permits[permit.slot as usize] {
                        PermitSlot::Prepared { plan, .. } => plan,
                        _ => unreachable!(),
                    };
                    let sp = stack.base + plan_here.initial_sp_offset;
                    auth.vm
                        .protect_4k(
                            root,
                            sp & !(vm::PAGE_SIZE - 1),
                            PagePerms {
                                read: true,
                                write: false,
                                execute: false,
                            },
                        )
                        .expect("protect must succeed on the SP page");
                }
                // seal 后在 reserved-but-uncommitted 区域偷塞一页。它的权限
                // 即便与 stack 相同，也不是 initial population 的成员。
                Corrupt::ReservedStackPremapped => {
                    auth.vm
                        .map_4k(
                            root,
                            stack.base,
                            PagePerms {
                                read: true,
                                write: true,
                                execute: false,
                            },
                        )
                        .expect("reserved stack page must be unmapped before injection");
                }
            }
            // preflight 必须被 PTE 实查拒绝（记录本身仍然自洽）。
            let result = auth.start_commit_preflight(
                &mut source,
                permit,
                &mut FakeObjects::new(),
                Deadline::new(50, 3),
            );
            assert!(
                matches!(result, Err(KernelStatus::OperationDenied)),
                "expected OperationDenied, got {result:?}",
            );
            // terminal abort：Process StartFailed、permit Aborted，不留下半提交。
            assert!(matches!(
                auth.processes[process.slot as usize],
                ProcessSlot::StartFailed { .. }
            ));
            assert!(matches!(
                auth.permits[permit.slot as usize],
                PermitSlot::Aborted { .. }
            ));
        }
    }

    /// Frozen/D90 不要求页表仍等于 initial population：正式 pager 可以在 Live
    /// 期向下增长 stack。但 reservation 内出现的每个新 leaf 都必须保持该 stack
    /// record 的 RW+NX，不能借“动态页”绕过初始布局权限。
    #[test]
    fn d90_accepts_valid_stack_growth_and_rejects_permission_drift() {
        for corrupt_permissions in [false, true] {
            let mut auth = Auth::new(NoopPublication::new());
            let mut source: HandleTable<4> = HandleTable::new();
            let (_, process, permit) = prepared(&mut auth, &mut source);
            let fact = commit(&mut auth, &mut source, permit, &mut FakeObjects::new()).unwrap();
            let (root, layout) = match auth.address_spaces[fact.address_space.slot as usize] {
                AddressSpaceSlot::Live { root, layout, .. } => (root, layout),
                _ => unreachable!("committed address space must be Live"),
            };
            let stack = *layout_record(&layout, testutil::FIXTURE_STACK).unwrap();
            let (initial_start, _) = initial_mapped_range(&stack).unwrap();
            let growth_va = initial_start - vm::PAGE_SIZE;
            auth.vm
                .map_4k(
                    root,
                    growth_va,
                    if corrupt_permissions {
                        vm::PagePerms {
                            read: true,
                            write: false,
                            execute: true,
                        }
                    } else {
                        vm::PagePerms {
                            read: true,
                            write: true,
                            execute: false,
                        }
                    },
                )
                .expect("test injects a post-start stack growth leaf");
            auth.declare_exit(
                process,
                exit_id(),
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
            )
            .unwrap();
            if corrupt_permissions {
                assert_eq!(
                    auth.reclaim_address_space(fact.address_space),
                    Err(KernelStatus::OperationDenied)
                );
                assert_eq!(
                    auth.address_space_phase(
                        ObjectRef::new(
                            HandleType::AddressSpace,
                            fact.address_space.slot,
                            fact.address_space.generation,
                        )
                        .unwrap()
                    ),
                    Ok(AddressSpacePhase::Frozen)
                );
            } else {
                auth.reclaim_address_space(fact.address_space).unwrap();
            }
        }
    }

    /// C2-B：StartCommit 发布的 ProcessPublication 必须携带 preflight 捕获的
    /// Sv39 satp 编码，且与 Live AddressSpace 槽的 asid/root 逐位一致。
    #[test]
    fn commit_carries_satp_encoding_of_the_bound_address_space() {
        use crate::vm::satp_encode;
        use security::Deadline;
        use shared::kernel_abi::HandleType;

        let mut auth = FakeAuth::new(FakePublication::default());
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let mut layout = testutil::fixture_layout(launch(), assembly());
        // Region placement 可以要求 page alignment，但 entry/SP/TP 是各自
        // mapping 内的 ABI 值，不能被错误提升为 page-aligned。
        for id in [
            testutil::FIXTURE_ENTRY,
            testutil::FIXTURE_STACK,
            testutil::FIXTURE_TLS,
        ] {
            layout
                .mappings
                .iter_mut()
                .flatten()
                .find(|record| record.id.raw() == id)
                .unwrap()
                .alignment = vm::PAGE_SIZE;
        }
        layout.seal.mapping_set_digest = testutil::layout_mapping_digest(&layout.mappings);
        let space = auth.mint_sealed_address_space(layout).unwrap();
        let mut words = testutil::fixture_words(launch(), assembly(), package());
        words[7] = testutil::FIXTURE_SP_OFFSET - 16;
        words[9] = 0x80;
        let PreparedLaunch { process: _, permit } =
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &words).unwrap();
        let permit = testutil::resolve_ref(&source, permit, HandleType::StartPermit).unwrap();
        let plan = auth
            .start_commit_preflight(
                &mut source,
                permit,
                &mut FakeObjects::new(),
                Deadline::new(50, 3),
            )
            .unwrap();
        let fact = auth.commit_start(&mut source, plan);
        let publication = auth.publication.last_process_publication.unwrap();
        let (asid, root, layout) = match auth.address_spaces[fact.address_space.slot as usize] {
            AddressSpaceSlot::Live {
                asid, root, layout, ..
            } => (asid, root, layout),
            _ => unreachable!("committed address space must be Live"),
        };
        let expected = satp_encode(asid, auth.vm.root_gpa(root).unwrap() >> 12);
        assert_eq!(publication.address_space_satp, expected);
        assert_ne!(publication.address_space_satp, 0);
        let thread = auth.publication.last_thread_publication.unwrap();
        let tls = layout_record(&layout, testutil::FIXTURE_TLS).unwrap();
        let startup = layout_record(&layout, 400).unwrap();
        assert_eq!(thread.tls_tp, Some(tls.base + 0x80));
        assert_eq!(thread.startup_data_va, startup.base);
        assert_eq!(thread.startup_data_bytes, 128);
        assert_eq!(thread.startup_abi_revision, STARTUP_ABI_REVISION);
        assert_eq!(thread.entry_va & 1, 0);
        assert_eq!(thread.initial_sp & 0xf, 0);
        assert_ne!(thread.entry_va % vm::PAGE_SIZE, 0);
        assert_ne!(thread.initial_sp % vm::PAGE_SIZE, 0);
        assert_ne!(thread.tls_tp.unwrap() % vm::PAGE_SIZE, 0);
        // 重复提交幂等返回同一 fact，publication 载荷不被再次发布。
        let again = auth
            .start_commit_preflight(
                &mut source,
                permit,
                &mut FakeObjects::new(),
                Deadline::new(50, 3),
            )
            .unwrap();
        let fact_again = auth.commit_start(&mut source, again);
        assert_eq!(fact_again, fact);
    }

    #[test]
    fn seal_rejects_malformed_or_mismatched_pager_binding() {
        let mut auth = Auth::new(NoopPublication::new());
        let space = auth.address_space_begin().unwrap();
        // 先把 fixture 记录装进 Building（seal 的 PTE 一致性前置），再试错误
        // binding 的 seal。
        let layout = testutil::fixture_layout(launch(), assembly());
        for record in layout.mappings.iter().flatten() {
            auth.address_space_map(space, *record).unwrap();
        }
        // binding 归属与 seal 事实所在的 AS 不一致。
        let mut bad = layout;
        bad.seal.pager = InitialPagerMode::ServicePager(PagerBinding {
            address_space: AddressSpaceId::new(1, 1).unwrap(),
            ..testutil::fixture_pager_binding()
        });
        assert_eq!(
            auth.address_space_seal(space, bad.seal),
            Err(KernelStatus::InvalidDescriptor)
        );
        // binding 良构性（endpoint 身份类型错误）。
        let mut bad = layout;
        bad.seal.pager = InitialPagerMode::ServicePager(PagerBinding {
            endpoint: ObjectRef::new(HandleType::Clock, 2, 1).unwrap(),
            ..testutil::fixture_pager_binding()
        });
        assert_eq!(
            auth.address_space_seal(space, bad.seal),
            Err(KernelStatus::InvalidDescriptor)
        );
        // digest 必须由 kernel 对已经安装的 canonical record 集合自行重算；
        // trusted service 也不能让 StartFact 记录一个与 PTE/layout 不符的值。
        let mut bad = layout;
        bad.seal.mapping_set_digest[0] ^= 1;
        assert_eq!(
            auth.address_space_seal(space, bad.seal),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut bad = layout;
        bad.seal.startup_abi_revision += 1;
        assert_eq!(
            auth.address_space_seal(space, bad.seal),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut bad = layout;
        bad.seal.startup_mapping = None;
        assert_eq!(
            auth.address_space_seal(space, bad.seal),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut bad = layout;
        bad.seal.startup_data_offset = vm::PAGE_SIZE as u32;
        assert_eq!(
            auth.address_space_seal(space, bad.seal),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut bad = layout;
        bad.seal.startup_data_bytes = STARTUP_DATA_HEADER_BYTES as u32 - 1;
        assert_eq!(
            auth.address_space_seal(space, bad.seal),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 失败不留 seal 残骸：合法 binding 仍可 seal（Building 保留）。
        assert!(auth.address_space_seal(space, layout.seal).is_ok());
    }

    #[test]
    fn start_commit_recheck_rejects_pager_binding_drift() {
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        // 白盒：把 permit 快照的 pager 绑定改成与 bound AS 的 seal 事实不一致
        // （seal 事实不可变，漂移只可能来自快照复制错误——Commit 必须拒绝）。
        let mut drifted = testutil::fixture_pager_binding();
        drifted.address_space = AddressSpaceId::new(1, 1).unwrap();
        match &mut auth.permits[permit.slot as usize] {
            PermitSlot::Prepared { plan, .. } => {
                plan.pager = InitialPagerMode::ServicePager(drifted)
            }
            _ => unreachable!("prepared permit must remain Prepared"),
        }
        // 定位有效 permit 后的 seal 失效 = terminal abort，不留 Prepared 重试。
        let result = auth.start_commit_preflight(
            &mut source,
            permit,
            &mut FakeObjects::new(),
            Deadline::new(50, 3),
        );
        assert!(matches!(result, Err(KernelStatus::StalePermit)));
        assert_eq!(
            auth.process_lifecycle(process),
            Ok(ProcessLifecycle::StartFailed)
        );
        assert!(matches!(
            auth.start_commit_preflight(
                &mut source,
                permit,
                &mut FakeObjects::new(),
                Deadline::new(50, 3)
            ),
            Err(KernelStatus::StalePermit)
        ));
    }

    #[test]
    fn fixture_binding_rides_the_full_mint_and_commit_path() {
        // fixture 的确定性 pager 绑定随 seal 事实进入 DraftBound/Live 全过程
        // （mint 路径把 binding 归属修补为实际分配的 AS 槽）。
        let mut auth = Auth::new(NoopPublication::new());
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        let fact = commit(&mut auth, &mut source, permit, &mut FakeObjects::new()).unwrap();
        assert_eq!(fact.process, process);
        // binding 事实在 permit 快照与 AS seal 之间保持一致（Commit 已重查）。
        let expected = InitialPagerMode::ServicePager(PagerBinding {
            address_space: AddressSpaceId::new(0, 1).unwrap(),
            ..testutil::fixture_pager_binding()
        });
        match auth.permits[permit.slot as usize] {
            PermitSlot::Consumed { .. } => {}
            _ => unreachable!("committed permit must be Consumed"),
        }
        match auth.address_spaces[fact.address_space.slot as usize] {
            AddressSpaceSlot::Live { layout, .. } => {
                assert_eq!(layout.seal.pager, expected);
            }
            _ => unreachable!("committed address space must be Live"),
        }
    }
}
