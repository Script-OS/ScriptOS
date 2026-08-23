//! D113 启动事务：`LaunchAuthority → StartPrepare → StartPermit →
//! StartStageHandles → StartCommit → Process Live + Thread Ready → D90
//! freeze/reclaim/finalize` 的 host-testable 提交点。
//!
//! wire 唯一权威是 `docs/interfaces/kernel-abi/native-abi-v1.md` §4.3；本模块
//! 只实现其状态机，不重写 wire。StartPrepare 原子完成 AddressSpace
//! `sealed-unbound -> DraftBound`、分配 Draft Process/Thread、seal StartPermit
//! 并安装 a1=ProcessHandle / a2=StartPermit 到 caller table；StartCommit 拆成
//! `start_commit_preflight`（fallible：所有可失败步骤在任何 mutation 前完成，
//! 含 production reservation 校验、staged grant 重查、布局五查、digest 计算、
//! 序列号溢出检查；定位有效 permit 后的失效 = terminal abort）与
//! `commit_start`（infallible，不返回 `Result`：HandleTable 发布、Process
//! `Prepared -> Live`、Thread `Created -> Ready`、permit `Consumed`、StartFact
//! 在唯一线性化点一次完成，无中间可观察态）。UserId/WorkspaceId/issuer
//! class/authority generation 一律从 target LaunchAuthority 派生。
//!
//! Process/Thread 真值只经 [`ProcessPublicationAccess`] 事务接口提交：host
//! fixture 实现（authority 自带 slot/tables）与 production 实现
//! （proc.rs `ProductionProcessPublication`，真实 PROCESSES/THREADS statics +
//! 私有 reservation 表）共用同一套 preflight/commit 接口；StartPrepare 经
//! `reserve_launch_slots` 预留唯一真实槽，abort/finalize 经
//! `release_launch_slots` 释放。
//!
//! C1 阶段 AddressSpace 的正式铸造入口仍是 `#[cfg(test)]` fixture（production
//! 铸造源是 C3 的 MM 服务），但 MM-1 起机制侧已升级为真实 4KiB Sv39 页表：
//! `Vacant/Reclaimed -> Building -> InitialLayoutSealed -> DraftBound -> Live
//! -> Frozen -> Reclaimed` 完整状态机、Building 期按 MappingRecord 逐 4KiB
//! map/unmap/protect、seal 后初始 mapping mutation 结构化拒绝、guard 区永久
//! 不可映射；页表页池/ASID/抽象帧由 authority 私有 `vm::VmCore` 持有
//! （AddressSpace 不进 ObjectAuthority）。production trap 接线与 formal
//! `ProcessExitDeclare` 激活留给 C1-B（reservation 与 infallible commit 已就
//! 位），satp 安装/调度接线留 C2-B，legacy create 路径冻结保留到 C7，不新增
//! 新旧翻译桥。D90 freeze/reclaim/finalize 是同一 authority 的下一提交点，
//! 也不接入生产 `exit_process`。freeze 可同时终结该进程的 WaitCore waiter。

use core::mem::MaybeUninit;

use crate::capability::{
    abort_initial_handles, dispatch_cap_invoke, for_each_staged_grant, preflight_initial_handles,
    prepare_initial_handles_at, publish_initial_handles, read_invocation_descriptor,
    read_invocation_descriptor_variable, HandleTable, ObjectAccess, ObjectRef, TransferRequest,
    MAX_HANDLES_PER_PROCESS,
};
use crate::fault::PagerBinding;
use crate::vm;
use crate::wait::{ThreadKey, WaitCore};
use security::{Deadline, GrantBounds, GrantCeiling, RevocationStamp, Rights};
use shared::kernel_abi::{
    AbsoluteDeadline, CapInvokeRequest, CurrentExecutionOperation, CurrentExecutionRequest,
    HandleType, KernelStatus, OperationId, RawHandle, TransferMode, TrapResultWords,
    KERNEL_ABI_REVISION, MAX_HANDLE_ATTACHMENTS, META_OPERATION_CLOSE,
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

/// 用户身份作用域。StartPrepare 的 UserId 一律从此派生。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserScope {
    pub user: UserId,
}

/// workspace 身份与其世代。StartPrepare 的 WorkspaceId 一律从此派生。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkspaceGeneration {
    pub workspace: WorkspaceId,
    pub generation: u32,
}

/// entry/TLS mapping 与 stack reservation 的布局记录 id（非 ABI wire 类型）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MappingId(u64);

impl MappingId {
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
pub struct StackReservationId(u64);

impl StackReservationId {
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

/// StartPrepare word3 high32 的 ExecutionClass。值与 proc.rs 的
/// `ExecutionClass` 一致（None=0、NativeRv64Integer=1）。
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExecutionClass {
    None = 0,
    NativeRv64Integer = 1,
}

impl ExecutionClass {
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::None),
            1 => Some(Self::NativeRv64Integer),
            _ => None,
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

/// LaunchAuthority 的 issuer class。StartPermit 的 issuer 一律从此派生：
/// Assembler 用 StartPrepare word2 的 assembly_revision_id，BootServiceSet 用
/// boot scope 的 generation。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssuerClass {
    Assembler,
    BootServiceSet,
}

/// BootServiceSet authority 的 boot scope：boot generation 与 root scope 标记。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootServiceScope {
    pub generation: BootGenerationId,
    /// root scope：可启动系统级进程。C1 只记录并派生 issuer；生产接线在 C1-B。
    pub root: bool,
}

/// LaunchAuthority 的不可变授权 scope。全部由 authority 持有者铸造；
/// wire 不接受调用者自报身份。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaunchAuthorityScope {
    pub issuer: IssuerClass,
    pub user: UserScope,
    pub workspace: WorkspaceGeneration,
    /// 允许的 ABI revision；必须与 `KERNEL_ABI_REVISION` 完全一致。
    pub abi_revision: u32,
    pub execution_class: ExecutionClass,
    pub deadline: AbsoluteDeadline,
    /// 有界 draft budget：并发未 finalize 的 launch 上限（finalize 归还）。
    pub draft_budget: u32,
    /// 有界 resource budget：全部 outstanding draft 的累计 staged handle 上限。
    pub resource_budget: u32,
    pub boot: Option<BootServiceScope>,
}

impl LaunchAuthorityScope {
    pub const fn is_well_formed(&self) -> bool {
        self.abi_revision == KERNEL_ABI_REVISION
            && self.deadline.is_well_formed()
            // 拒绝以 ExecutionClass::None 启动 Ready Thread。
            && matches!(self.execution_class, ExecutionClass::NativeRv64Integer)
            && match (self.issuer, &self.boot) {
                (IssuerClass::BootServiceSet, Some(_)) | (IssuerClass::Assembler, None) => true,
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
/// InitialGrantDigest 只进 StartFact 审计，不进入调用者身份（不做运行时授权
/// 判断）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SealedCaller {
    pub process: ObjectRef,
    pub user: UserId,
    pub workspace: WorkspaceId,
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

/// 单个布局 mapping record。MM-1 起记录在 Building 期驱动真实 4KiB PTE
/// 安装，seal 后与 PTE 一起冻结（记录↔PTE 一致性是 invariant）；完整
/// MappingRecord 语义（backing/commitment/pager）由 MM-2 接入。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MappingRecord {
    pub id: MappingId,
    pub generation: u32,
    pub read: bool,
    pub write: bool,
    pub execute: bool,
    pub code_sealed: bool,
    pub base: u64,
    pub size: u64,
    /// SP/entry 对齐要求；0 = 无对齐约束。
    pub alignment: u64,
    /// stack guard 大小（位于 stack base 之下）；0 = 无 guard。
    pub guard_size: u64,
}

/// InitialLayoutSeal：sealed AddressSpace 固定的不可变布局事实。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitialLayoutSeal {
    pub generation: u64,
    pub launch_operation: LaunchOperationId,
    pub assembly_revision: AssemblyRevision,
    /// NativeLoadPlan/MappingSet digest（由 sealer 铸造，mechanism 只保存）。
    pub mapping_set_digest: [u8; 32],
    /// PAGER-1：assembler/BootServiceSet 铸造的 pager 绑定（exact SYSTEM MM
    /// endpoint + pager 进程 + ready epoch + fault 预算）。seal 事实安装，
    /// StartCommit 重查一致；应用不可替换。机制侧校验 binding 良构且
    /// address_space 与 seal 事实所在的 AS 一致。
    pub pager: PagerBinding,
    pub startup_mapping: Option<MappingId>,
    pub env_mapping: Option<MappingId>,
    /// 当前 mapping generation；所有 record 的 generation 必须等于它。
    pub layout_generation: u32,
    pub entropy_quality: u32,
}

/// sealed-unbound AddressSpace 的 C1 布局快照。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SealedLayout {
    pub seal: InitialLayoutSeal,
    pub mappings: [Option<MappingRecord>; MAX_LAYOUT_MAPPINGS],
}

/// StartPermit 内部保存的初始线程计划（StartPrepare 机械核对后的快照）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitialThreadPlan {
    pub entry: MappingId,
    pub entry_offset: u64,
    pub stack: StackReservationId,
    pub initial_sp_offset: u64,
    pub tls: Option<MappingId>,
    pub tls_offset: u64,
    pub execution_class: ExecutionClass,
    /// InitialLayoutSeal generation/digest 快照；Commit 重查一致。
    pub layout_seal_generation: u64,
    pub layout_seal_digest: [u8; 32],
    /// PAGER-1：pager 绑定快照（StartPrepare 从 seal 复制；Commit 重查与
    /// bound AddressSpace 的 seal 事实完全一致）。
    pub pager: PagerBinding,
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
    pub stack: StackReservationId,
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
/// `release_launch_slots` 在 abort/finalize 释放。C1-A 不接线生产 trap。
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
    /// 并携带初始执行状态（entry VA / 初始 SP）。调用前必须通过
    /// [`Self::preflight_commit`]。
    fn commit_thread_ready(&mut self, publication: InitialThreadPublication);

    /// 不可失败：Process 发布为 Live（绑定 identity/AddressSpace/Thread，
    /// wire 第 3-4 步）。调用前必须通过 [`Self::preflight_commit`]。
    fn commit_process_live(&mut self, publication: ProcessPublication);

    /// 不可失败：abort/finalize 释放 exact production reservation（幂等）。
    fn release_launch_slots(&mut self, process: ObjectRef, thread: ObjectRef);

    /// D90 exit 面：freeze 时把真值表的该 Process 全部 Thread 同步为
    /// Frozen（与 authority 槽一致；exit 后不得被调度器选中）。不可失败；
    /// Process 槽保持占用（finalize 前不复用）。
    fn freeze_process_threads(&mut self, process: ObjectRef);
}

/// [`ProcessPublicationAccess::commit_thread_ready`] 的载荷。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitialThreadPublication {
    pub process: ObjectRef,
    pub thread: ObjectRef,
    pub execution_class: ExecutionClass,
    pub entry_va: u64,
    pub initial_sp: u64,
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

/// host 测试用的 production 发布器占位：host fixture 的 authority 槽即真值
/// （经 authority 自身的 [`ProcessPublicationAccess`] impl 提交），因此这里
/// 所有方法都是 no-op/成功。C1-B 生产接线传入 [`ProductionProcessPublication`]
/// （proc.rs），同一个 `commit_start` 内同时提交 host 簿记与生产真值。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoopPublication;

impl ProcessPublicationAccess for NoopPublication {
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

    fn release_launch_slots(&mut self, _process: ObjectRef, _thread: ObjectRef) {}

    fn freeze_process_threads(&mut self, _process: ObjectRef) {}
}

/// `start_commit_preflight` 的输出：`commit_start` 的全部输入快照。
/// `commit_start` 不可失败（不返回 `Result`）——所有可失败校验（authority/
/// revocation/deadline/ABI/seal/布局五查/staged grant 重查/reservation 校验/
/// digest 计算/序列号溢出）已在 preflight 内、任何 mutation 之前完成。
/// `AlreadyCommitted` 承载 Consumed/Live permit 的幂等重复提交。
#[derive(Debug)]
pub struct CommitPlan {
    inner: CommitPlanInner,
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
    /// C2-B：preflight 捕获的 Sv39 satp 编码（commit 不可失败，见 preflight）。
    address_space_satp: usize,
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
        authority: ObjectRef,
        authority_generation: AuthorityGeneration,
        revocation_epoch: u32,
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
    /// 已归还（页表已释放、全量 shootdown 已完成、generation 已推进）。
    Reclaimed,
}

/// AddressSpace arena 槽（MM-1 完整状态机：
/// `Vacant/Reclaimed -> Building -> InitialLayoutSealed -> DraftBound -> Live
/// -> Frozen -> Reclaimed`；`Retired` 是 generation 耗尽终态）。页表绑定事实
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
    /// StartCommit 唯一线性化点发布（satp 安装/调度接线留 C2-B）。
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

/// LaunchAuthority 槽：scope（不可变）+ revocation epoch 与用量（可变）。
#[derive(Clone, Copy)]
#[allow(dead_code)]
enum LaunchAuthoritySlot {
    Vacant {
        next_generation: u32,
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
/// [`NoopPublication`]，C1-B = proc.rs `ProductionProcessPublication`）；
/// `VM_POOL` 是页表页池容量（MM-1；production 默认
/// `vm::PRODUCTION_VM_POOL_PAGES`，host 测试按槽位数取小容量）。
pub struct StartCommitAuthority<
    const PROCESSES: usize,
    const THREADS: usize,
    const PERMITS: usize,
    const HANDLES: usize,
    const ADDRESS_SPACES: usize,
    const AUTHORITIES: usize,
    PUB: ProcessPublicationAccess,
    const VM_POOL: usize = { vm::PRODUCTION_VM_POOL_PAGES },
> {
    processes: [ProcessSlot; PROCESSES],
    threads: [ThreadSlot; THREADS],
    permits: [PermitSlot; PERMITS],
    tables: [HandleTable<HANDLES>; PROCESSES],
    tombstones: [SlotTombstone; PROCESSES],
    address_spaces: [AddressSpaceSlot; ADDRESS_SPACES],
    authorities: [LaunchAuthoritySlot; AUTHORITIES],
    /// 成功 StartCommit 的单调序号（wire a2 = start_commit_sequence）。
    start_commit_sequence: u64,
    /// 唯一 Process/Thread 真值的 production 发布器（经事务接口提交）。
    publication: PUB,
    /// MM-1：页表页池 + ASID/抽象帧分配（AddressSpace 私有对象专用；不进
    /// ObjectAuthority，物理帧身份不出本 authority）。
    vm: vm::VmCore<VM_POOL>,
}

impl<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess,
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
        let this = unsafe { &mut *out.as_mut_ptr() };
        this.processes = [ProcessSlot::fresh(); PROCESSES];
        this.threads = [ThreadSlot::fresh(); THREADS];
        this.permits = [PermitSlot::fresh(); PERMITS];
        this.tables = core::array::from_fn(|_| HandleTable::new());
        this.tombstones = [SlotTombstone::empty(); PROCESSES];
        this.address_spaces = [AddressSpaceSlot::fresh(); ADDRESS_SPACES];
        this.authorities = [LaunchAuthoritySlot::fresh(); AUTHORITIES];
        this.start_commit_sequence = 0;
        this.publication = publication;
        // 页池是本结构最大的字段：逐页/逐标量原地初始化，不产生按值大临时。
        vm::VmCore::init_into(&mut this.vm);
    }
}

impl<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess + Default,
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
        PUB: ProcessPublicationAccess,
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
        PUB: ProcessPublicationAccess,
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
        };
    }

    fn release_launch_slots(&mut self, _process: ObjectRef, _thread: ObjectRef) {
        // host 槽回收由 abort/finalize 的既有逻辑完成。
    }

    fn freeze_process_threads(&mut self, _process: ObjectRef) {
        // host 上真值 = authority 槽，已由 declare_exit 的 freeze_threads
        // 同步为 Frozen。
    }
}

impl<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess,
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
        let asid = self.vm.alloc_asid();
        self.address_spaces[slot] = AddressSpaceSlot::Building {
            generation,
            asid,
            root,
            layout_generation: 1,
            mappings: [None; MAX_LAYOUT_MAPPINGS],
        };
        ObjectRef::new(HandleType::AddressSpace, slot as u32, generation)
            .ok_or(KernelStatus::ResourceExhausted)
    }

    /// MM-1 Building 期：按 MappingRecord 安装真实 4KiB PTE（逐页 map）。
    /// 记录良构（generation/对齐/canonical/无溢出）、id 唯一、W+X 拒绝、
    /// 区间与 guard 互不重叠的全部结构化校验先于任何 PTE 写入；中途页池
    /// 耗尽则回滚本批已装 leaf（已分配的中间表页保留到该 AS 释放，属其
    /// 容量，不跨 AS 泄漏）。guard 区间自此永久不可映射。
    pub fn address_space_map(
        &mut self,
        space: ObjectRef,
        record: MappingRecord,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_address_space_object(space)?;
        let (root, layout_generation, mappings) = match self.address_spaces[slot] {
            AddressSpaceSlot::Building {
                root,
                layout_generation,
                mappings,
                ..
            } => (root, layout_generation, mappings),
            AddressSpaceSlot::InitialLayoutSealed { .. }
            | AddressSpaceSlot::DraftBound { .. }
            | AddressSpaceSlot::Live { .. }
            | AddressSpaceSlot::Frozen { .. } => {
                // seal 后初始 mapping mutation 结构化拒绝。
                return Err(KernelStatus::OperationDenied);
            }
            AddressSpaceSlot::Vacant { .. }
            | AddressSpaceSlot::Reclaimed { .. }
            | AddressSpaceSlot::Retired => unreachable!("locate must reject empty slots"),
        };
        if record.generation != layout_generation {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if mappings
            .iter()
            .flatten()
            .any(|existing| existing.id == record.id)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if record.write && record.execute {
            return Err(KernelStatus::OperationDenied);
        }
        vm::validate_page_range(record.base, record.size).map_err(vm_status)?;
        let guard = guard_range(&record)?;
        let range = (record.base, record.base + record.size);
        for existing in mappings.iter().flatten() {
            let existing_guard = guard_range(existing)?;
            let existing_range = (existing.base, existing.base + existing.size);
            // 记录区间/guard 两两互斥：guard 之下永久不可映射，映射也不得
            // 覆盖任何既有 guard。
            if range_overlaps(range, existing_range)
                || guard.is_some_and(|g| {
                    range_overlaps(g, existing_range)
                        || existing_guard.is_some_and(|e| range_overlaps(g, e))
                })
                || existing_guard.is_some_and(|e| range_overlaps(range, e))
            {
                return Err(KernelStatus::OperationDenied);
            }
        }
        let Some(index) = mappings.iter().position(|item| item.is_none()) else {
            return Err(KernelStatus::ResourceExhausted);
        };
        // PTE 安装（逐 4KiB）；失败回滚本批 leaf。
        let perms = vm::PagePerms {
            read: record.read,
            write: record.write,
            execute: record.execute,
        };
        let page_count = (record.size / vm::PAGE_SIZE) as u64;
        for step in 0..page_count {
            let va = record.base + step * vm::PAGE_SIZE;
            if let Err(error) = self.vm.map_4k(root, va, perms) {
                for rollback in 0..step {
                    let va = record.base + rollback * vm::PAGE_SIZE;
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
    pub fn address_space_unmap(
        &mut self,
        space: ObjectRef,
        mapping: MappingId,
    ) -> Result<(), KernelStatus> {
        let slot = self.locate_address_space_object(space)?;
        let (root, mappings) = match self.address_spaces[slot] {
            AddressSpaceSlot::Building { root, mappings, .. } => (root, mappings),
            AddressSpaceSlot::InitialLayoutSealed { .. }
            | AddressSpaceSlot::DraftBound { .. }
            | AddressSpaceSlot::Live { .. }
            | AddressSpaceSlot::Frozen { .. } => {
                return Err(KernelStatus::OperationDenied);
            }
            AddressSpaceSlot::Vacant { .. }
            | AddressSpaceSlot::Reclaimed { .. }
            | AddressSpaceSlot::Retired => unreachable!("locate must reject empty slots"),
        };
        let index = mappings
            .iter()
            .position(|item| item.is_some_and(|record| record.id == mapping))
            .ok_or(KernelStatus::InvalidHandle)?;
        let record = mappings[index].expect("position guarantees a record");
        self.unmap_record_pages(root, &record)?;
        match &mut self.address_spaces[slot] {
            AddressSpaceSlot::Building { mappings, .. } => mappings[index] = None,
            _ => unreachable!("building slot must remain building during unmap"),
        }
        Ok(())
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
        let (root, mappings) = match self.address_spaces[slot] {
            AddressSpaceSlot::Building { root, mappings, .. } => (root, mappings),
            AddressSpaceSlot::InitialLayoutSealed { .. }
            | AddressSpaceSlot::DraftBound { .. }
            | AddressSpaceSlot::Live { .. }
            | AddressSpaceSlot::Frozen { .. } => {
                return Err(KernelStatus::OperationDenied);
            }
            AddressSpaceSlot::Vacant { .. }
            | AddressSpaceSlot::Reclaimed { .. }
            | AddressSpaceSlot::Retired => unreachable!("locate must reject empty slots"),
        };
        let index = mappings
            .iter()
            .position(|item| item.is_some_and(|record| record.id == mapping))
            .ok_or(KernelStatus::InvalidHandle)?;
        let mut record = mappings[index].expect("position guarantees a record");
        self.verify_record_pages(root, &record)?;
        let perms = vm::PagePerms {
            read,
            write,
            execute,
        };
        for va in record_pages(&record) {
            self.vm.protect_4k(root, va, perms).map_err(vm_status)?;
        }
        record.read = read;
        record.write = write;
        record.execute = execute;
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
        let slot = self.locate_address_space_object(space)?;
        let (generation, asid, root, layout_generation, mappings) = match self.address_spaces[slot]
        {
            AddressSpaceSlot::Building {
                generation,
                asid,
                root,
                layout_generation,
                mappings,
            } => (generation, asid, root, layout_generation, mappings),
            AddressSpaceSlot::InitialLayoutSealed { .. }
            | AddressSpaceSlot::DraftBound { .. }
            | AddressSpaceSlot::Live { .. }
            | AddressSpaceSlot::Frozen { .. } => {
                return Err(KernelStatus::AlreadyCompleted);
            }
            AddressSpaceSlot::Vacant { .. }
            | AddressSpaceSlot::Reclaimed { .. }
            | AddressSpaceSlot::Retired => unreachable!("locate must reject empty slots"),
        };
        if seal.layout_generation != layout_generation
            || mappings
                .iter()
                .flatten()
                .any(|record| record.generation != layout_generation)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        // PAGER-1：pager 绑定随 seal 事实安装（应用不可替换）；binding 良构
        // 且归属与 seal 事实所在的 AddressSpace 完全一致。
        if !seal.pager.is_well_formed()
            || seal.pager.address_space
                != AddressSpaceId::new(space.slot, space.generation)
                    .expect("located AddressSpace generation must be non-zero")
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        verify_layout_pte_consistency(&self.vm, root, &mappings)?;
        self.address_spaces[slot] = AddressSpaceSlot::InitialLayoutSealed {
            generation,
            asid,
            root,
            layout: SealedLayout { seal, mappings },
        };
        ObjectRef::new(HandleType::AddressSpace, slot as u32, generation)
            .ok_or(KernelStatus::ResourceExhausted)
    }

    /// host 测试观察：页表页池空闲页数（reclaim 归还核对）。
    #[cfg(test)]
    pub fn address_space_free_pool_pages(&self) -> usize {
        self.vm.free_pages()
    }

    /// AddressSpace 当前相位观察（MM-1 状态机；测试与 PM 观察用）。持有
    /// exact generation 的句柄在槽归还后报告 `Reclaimed`（页表已释放、
    /// shootdown 已完成），其余旧 generation 一律 `StaleHandle`。
    pub fn address_space_phase(&self, space: ObjectRef) -> Result<AddressSpacePhase, KernelStatus> {
        locate_kind(space, HandleType::AddressSpace, ADDRESS_SPACES)?;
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
            AddressSpaceSlot::Reclaimed { next_generation }
                if next_generation == space.generation.wrapping_add(1) =>
            {
                Ok(AddressSpacePhase::Reclaimed)
            }
            _ => Err(KernelStatus::StaleHandle),
        }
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
        layout.seal.pager.address_space = AddressSpaceId::new(space.slot, space.generation)
            .expect("minted AddressSpace generation must be non-zero");
        let sealed = self.mint_layout_pages(space, &layout);
        if sealed.is_err() {
            let _ = self.discard_building_address_space(space);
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

    /// 测试 fixture 回滚：放弃 Building AddressSpace（整树释放 + 槽归还）。
    /// 正式关闭路径属 C3 MM 服务。
    #[cfg(test)]
    fn discard_building_address_space(&mut self, space: ObjectRef) -> Result<(), KernelStatus> {
        let slot = self.locate_address_space_object(space)?;
        match self.address_spaces[slot] {
            AddressSpaceSlot::Building {
                generation, root, ..
            } => {
                self.vm.free_root(root).map_err(vm_status)?;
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

    /// 拆除一条记录的全部 leaf（先核对在位，再统一拆除）。
    fn unmap_record_pages(
        &mut self,
        root: vm::TableRef,
        record: &MappingRecord,
    ) -> Result<(), KernelStatus> {
        self.verify_record_pages(root, record)?;
        for va in record_pages(record) {
            self.vm.unmap_4k(root, va).map_err(vm_status)?;
        }
        Ok(())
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
        epoch: LifecycleEpoch,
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
            | AddressSpaceSlot::Frozen { .. } => return Err(KernelStatus::AlreadyCompleted),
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
            user: scope.user.user,
            workspace: scope.workspace.workspace,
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
            layout_seal_digest: layout.seal.mapping_set_digest,
            pager: layout.seal.pager,
        };
        let issuer = match scope.issuer {
            IssuerClass::Assembler => PermitIssuer::Assembler {
                assembly: descriptor.assembly_revision,
            },
            IssuerClass::BootServiceSet => PermitIssuer::BootServiceSet {
                generation: scope
                    .boot
                    .expect("BootServiceSet scope must carry boot generation")
                    .generation,
            },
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
        source.consume_without_release(address_space)?;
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
            plan,
            address_space: space,
            context,
            abi_revision: descriptor.abi_revision,
        };
        let process_raw = install_kernel_handle(source, process)?;
        let permit_raw = install_kernel_handle(source, permit)?;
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
        permit: ObjectRef,
        requests: &[TransferRequest],
        target_slots: &[u32],
        objects: &mut O,
    ) -> Result<usize, KernelStatus> {
        let permit_slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        let (process, authority, authority_generation) = match self.permits[permit_slot] {
            PermitSlot::Prepared {
                process,
                authority,
                authority_generation,
                ..
            } => (process, authority, authority_generation),
            PermitSlot::Consumed { .. } => return Err(KernelStatus::AlreadyCompleted),
            PermitSlot::Aborted { .. } => return Err(KernelStatus::StalePermit),
            PermitSlot::Vacant { .. } | PermitSlot::Retired => unreachable!(),
        };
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
            &mut self.tables[process_slot],
            requests,
            permit,
            target_slots,
            objects,
        )?;
        match &mut self.authorities[authority_slot] {
            LaunchAuthoritySlot::Occupied { staged: used, .. } => *used += required,
            _ => unreachable!("located authority must remain occupied"),
        }
        Ok(self.tables[process_slot].pending())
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
        match self.permits[permit_slot] {
            PermitSlot::Prepared { process, .. } => self.abort(source, process, objects),
            PermitSlot::Consumed { .. } => Ok(0),
            PermitSlot::Aborted { .. } => Ok(0),
            PermitSlot::Vacant { .. } | PermitSlot::Retired => unreachable!(),
        }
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
    pub fn start_commit_preflight<O: ObjectAccess, const SOURCE: usize>(
        &mut self,
        source: &mut HandleTable<SOURCE>,
        permit: ObjectRef,
        objects: &mut O,
        now: Deadline,
    ) -> Result<CommitPlan, KernelStatus> {
        let permit_slot = self
            .locate_permit(permit)
            .map_err(map_permit_locate_error)?;
        let (
            issuer,
            launch,
            process,
            epoch,
            authority,
            authority_generation,
            revocation_epoch,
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
            PermitSlot::Prepared {
                issuer,
                launch,
                process,
                lifecycle_epoch,
                authority,
                authority_generation,
                revocation_epoch,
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
                plan,
                address_space,
                abi_revision,
            ),
            PermitSlot::Vacant { .. } | PermitSlot::Retired => unreachable!(),
        };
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
        // 布局五查通过后返回初始执行状态（entry VA / 初始 SP），供发布使用。
        let (entry_va, initial_sp) = match self
            .validate_layout_for_commit(space_slot, &plan, launch)
        {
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
        let staged_count = self.tables[process_slot].pending();
        if staged_count != 0 {
            if let Err(status) = preflight_initial_handles(
                &*source,
                &self.tables[process_slot],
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
        // root_hpa 失败 = 页池与绑定记录不一致（Corrupt），terminal abort。
        let (space_asid, space_root) = match self.address_spaces[space_slot] {
            AddressSpaceSlot::DraftBound { asid, root, .. } => (asid, root),
            _ => unreachable!("preflight must validate DraftBound address space"),
        };
        let address_space_satp = match self.vm.root_hpa(space_root) {
            Ok(hpa) => vm::satp_encode(space_asid, hpa >> 12),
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
                entry_va,
                initial_sp,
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
    pub fn commit_start<const SOURCE: usize>(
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
                &mut self.tables[process_slot],
                permit,
                &mut published,
            );
        }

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
                user: context.user,
                workspace: context.workspace,
                package_instance: context.package_instance,
                process,
            },
            abi_revision,
            start_commit_sequence: self.start_commit_sequence,
        };
        // 3. 唯一真值发布：host fixture（self 槽）与 production 发布器经同一
        //    ProcessPublicationAccess 接口提交，同一 gate 内完成。
        let thread_publication = InitialThreadPublication {
            process,
            thread,
            execution_class: thread_plan.execution_class,
            entry_va,
            initial_sp,
        };
        ProcessPublicationAccess::commit_thread_ready(self, thread_publication);
        ProcessPublicationAccess::commit_process_live(
            self,
            ProcessPublication {
                fact,
                address_space_satp,
            },
        );
        self.publication.commit_thread_ready(thread_publication);
        self.publication.commit_process_live(ProcessPublication {
            fact,
            address_space_satp,
        });
        // 3.5 AddressSpace `DraftBound -> Live`（同一发布 gate；satp 安装与
        //     调度接线留 C2-B，QEMU 行为零变化）。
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
        // 4. 簿记：permit Consumed + resource budget 归还。
        self.permits[permit_slot] = PermitSlot::Consumed {
            generation: permit.generation,
            fact,
            authority,
        };
        self.release_staged_budget(authority, staged_count as u32);
        fact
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
        let staged_before = self.tables[slot].pending();
        let restored = if let Some(permit) = permit {
            if staged_before == 0 {
                0
            } else {
                abort_initial_handles(source, &mut self.tables[slot], permit, objects)?
            }
        } else {
            0
        };
        // 释放 exact production reservation（host no-op；生产实现幂等）。
        let process_ref = process_ref(slot as u32, generation);
        ProcessPublicationAccess::release_launch_slots(self, process_ref, image.thread);
        self.publication
            .release_launch_slots(process_ref, image.thread);
        self.processes[slot] = ProcessSlot::StartFailed {
            generation,
            lifecycle_epoch: epoch,
            launch,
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
                    authority,
                    ..
                } = self.permits[permit_slot]
                {
                    // staged 预算归还：Move 已恢复、Delegate 已 release。
                    self.release_staged_budget(authority, staged_before as u32);
                    // Aborted 保留到 finalize：wire 的 Aborted 是真实状态，
                    // 重复 StartCommit/Close 均幂等；draft budget 在 finalize
                    // 归还（与 Process 槽占用同生命周期）。
                    self.permits[permit_slot] = PermitSlot::Aborted {
                        generation,
                        process,
                        launch,
                        authority,
                    };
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

    /// ProcessHandle 的状态查询（wire：Live 前只允许状态查询/取消）：返回该
    /// 进程的首 Thread。
    pub fn initial_thread(&self, process: ObjectRef) -> Result<ObjectRef, KernelStatus> {
        match self.processes[self.locate_process(process)?] {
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
                    user: fact.context.user,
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
        let (generation, epoch, address_space, context, requires_ipc) = match self.processes[slot] {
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
                    Some(fact.address_space),
                    Some(fact.context),
                    ipc_reclaim_required,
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
        // D90：AddressSpace arena 槽随 finalize 归还（receipt 已由 AddressSpace
        // 权威提交；freeze/declare_exit 不伪造 receipt）。
        if let Some(space) = record.termination.address_space {
            self.reclaim_address_space(space)?;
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
                    // abort 已释放 reservation；这里只归还预算与回收槽。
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
                } => *drafts_remaining += 1,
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
                    *staged -= count;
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
        let _ = self.abort(source, process, objects);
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
    /// canonical 字节格式（native-abi-v1.md §4.3，与文档逐字节一致）：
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
        for_each_staged_grant(&self.tables[process_slot], permit, |view| {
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
            PermitSlot::Vacant { .. } | PermitSlot::Retired => false,
        })
    }

    /// D90：AddressSpace arena 槽归还（`DraftBound/Frozen -> Reclaimed`）。
    /// 页表整树释放回页池（句柄 generation 推进防 ABA）+ 全量 shootdown
    ///（单 hart；T5 跨 hart 扩展点）--ASID/页池复用前 stale TLB 已失效。
    fn reclaim_address_space(&mut self, space: AddressSpaceId) -> Result<(), KernelStatus> {
        let slot = self.locate_address_space(space)?;
        let generation = match self.address_spaces[slot] {
            AddressSpaceSlot::DraftBound {
                generation, root, ..
            }
            | AddressSpaceSlot::Frozen {
                generation, root, ..
            } => {
                self.vm.free_root(root).map_err(vm_status)?;
                generation
            }
            _ => return Err(KernelStatus::StalePermit),
        };
        self.address_spaces[slot] = recycle_slot(generation);
        Ok(())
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
                if generation == space.generation =>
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
    let stack = StackReservationId::new(words[6]).ok_or(KernelStatus::InvalidDescriptor)?;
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
        vm::VmError::PoolExhausted => KernelStatus::ResourceExhausted,
        vm::VmError::WxForbidden => KernelStatus::OperationDenied,
        vm::VmError::StaleTable => KernelStatus::StaleHandle,
        vm::VmError::Overflow
        | vm::VmError::MalformedRange
        | vm::VmError::NonCanonical
        | vm::VmError::InvalidPerms
        | vm::VmError::AlreadyMapped
        | vm::VmError::NotMapped
        | vm::VmError::HugeLeaf
        | vm::VmError::Corrupt => KernelStatus::InvalidDescriptor,
    }
}

/// record 的 guard 区间 `[base - guard_size, base)`（4KiB 对齐、不产生
/// 下溢、canonical；0 = 无 guard）。guard 一经建立永久不可映射。
fn guard_range(record: &MappingRecord) -> Result<Option<(u64, u64)>, KernelStatus> {
    if record.guard_size == 0 {
        return Ok(None);
    }
    if record.guard_size % vm::PAGE_SIZE != 0 {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let start = record
        .base
        .checked_sub(record.guard_size)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    if !vm::is_canonical_va(start) {
        return Err(KernelStatus::InvalidDescriptor);
    }
    Ok(Some((start, record.base)))
}

/// 半开区间相交判定。
fn range_overlaps(a: (u64, u64), b: (u64, u64)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

/// record 覆盖的全部 4KiB 页基址（调用方保证区间已通过
/// `vm::validate_page_range`）。
fn record_pages(record: &MappingRecord) -> impl Iterator<Item = u64> + '_ {
    (record.base..record.base + record.size).step_by(vm::PAGE_SIZE as usize)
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
/// 落在唯一 MappingRecord 内且 R/W/X 精确一致；每条记录的全部页必须存在；
/// guard 区间 PTE 必须为空。任何漂移 = 结构化错误，不做 best-effort 容忍。
fn verify_layout_pte_consistency<const VM_POOL: usize>(
    core: &vm::VmCore<VM_POOL>,
    root: vm::TableRef,
    mappings: &[Option<MappingRecord>; MAX_LAYOUT_MAPPINGS],
) -> Result<(), KernelStatus> {
    let mut covered = [0u64; MAX_LAYOUT_MAPPINGS];
    let mut drift = false;
    let mut visit = |va: u64, perms: vm::PagePerms| -> Result<(), vm::VmError> {
        let mut found = false;
        for (index, item) in mappings.iter().enumerate() {
            let Some(record) = item else { continue };
            let Some(end) = record.base.checked_add(record.size) else {
                drift = true;
                continue;
            };
            if va >= record.base && va < end {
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
            // 记录外 leaf：漂移。
            drift = true;
        }
        Ok(())
    };
    core.for_each_4k_leaf(root, &mut visit).map_err(vm_status)?;
    for (index, item) in mappings.iter().enumerate() {
        if let Some(record) = item {
            if covered[index] != record.size / vm::PAGE_SIZE {
                drift = true;
            }
        }
    }
    if drift {
        return Err(KernelStatus::OperationDenied);
    }
    // guard 区间必须保持空 PTE（永久不可映射）。
    for record in mappings.iter().flatten() {
        if let Some((start, end)) = guard_range(record)? {
            for va in (start..end).step_by(vm::PAGE_SIZE as usize) {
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

/// StartCommit 的 seal/mapping/pager generation 重查与布局五查（wire §4.3）：
/// entry 位于获准 RX executable MappingRecord、SP 位于 exact RW+NX stack
/// reservation 且对齐、guard 未映射、code 已 seal、整个 AddressSpace 无 W+X。
/// C2-A：记录校验通过后再对真实页表做 PTE 实查——记录与 PTE 不一致是结构化
/// 错误（invariant，不是 best-effort）。通过时返回初始执行状态（entry VA、初始 SP）。
impl<
        const PROCESSES: usize,
        const THREADS: usize,
        const PERMITS: usize,
        const HANDLES: usize,
        const ADDRESS_SPACES: usize,
        const AUTHORITIES: usize,
        PUB: ProcessPublicationAccess,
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
    ) -> Result<(u64, u64), KernelStatus> {
        // DraftBound 的 layout 与真实页表根（调用方已校验 owner == process；
        // 此处任何不一致 = StalePermit，进入 terminal abort）。
        let (layout, root) = match self.address_spaces[space_slot] {
            AddressSpaceSlot::DraftBound { layout, root, .. } => (layout, root),
            _ => return Err(KernelStatus::StalePermit),
        };
        // seal 重查：permit 快照必须与 bound AddressSpace 完全一致。
        if layout.seal.launch_operation != launch
            || layout.seal.generation != plan.layout_seal_generation
            || layout.seal.mapping_set_digest != plan.layout_seal_digest
            || layout.seal.pager != plan.pager
        {
            return Err(KernelStatus::StalePermit);
        }
        // mapping generation 重查。
        if !layout_belongs_to_generation(&layout, plan.entry.raw())
            || !layout_belongs_to_generation(&layout, plan.stack.raw())
            || plan
                .tls
                .is_some_and(|id| !layout_belongs_to_generation(&layout, id.raw()))
        {
            return Err(KernelStatus::StalePermit);
        }
        // 整个 AddressSpace 无 W+X。
        if layout
            .mappings
            .iter()
            .flatten()
            .any(|record| record.write && record.execute)
        {
            return Err(KernelStatus::OperationDenied);
        }
        // entry 位于获准 RX executable MappingRecord 且 code 已 seal。
        let entry =
            layout_record(&layout, plan.entry.raw()).ok_or(KernelStatus::OperationDenied)?;
        if !entry.read || !entry.execute || !entry.code_sealed {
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
        // SP 位于 exact RW+NX stack reservation 且对齐。
        let stack =
            layout_record(&layout, plan.stack.raw()).ok_or(KernelStatus::OperationDenied)?;
        if !stack.write || stack.execute || stack.alignment == 0 {
            return Err(KernelStatus::OperationDenied);
        }
        let Some(sp) = stack.base.checked_add(plan.initial_sp_offset) else {
            return Err(KernelStatus::OperationDenied);
        };
        let Some(stack_end) = stack.base.checked_add(stack.size) else {
            return Err(KernelStatus::OperationDenied);
        };
        if sp < stack.base || sp >= stack_end || sp % stack.alignment != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        // guard 未映射：guard 区间（stack base 之下）不被任何 record 覆盖。
        let guard_start = if stack.guard_size != 0 {
            let start = stack.base.saturating_sub(stack.guard_size);
            if layout.mappings.iter().flatten().any(|record| {
                let record_end = record.base.saturating_add(record.size);
                record.base < stack.base && record_end > start
            }) {
                return Err(KernelStatus::OperationDenied);
            }
            start
        } else {
            stack.base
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
        match self.vm.query_perms(root, sp) {
            Ok(Some(p)) if p.write && !p.execute && p.read => {}
            _ => return Err(KernelStatus::OperationDenied),
        }
        // 3) guard 区间逐页必须未映射。
        self.check_guard_unmapped(root, guard_start, stack.base)?;
        // 4) 整个 AddressSpace 无 W+X（真实 leaf 遍历，含 huge leaf 存在即拒绝）。
        self.check_no_wx_anywhere(root)?;
        Ok((entry_va, sp))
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
    P: ProcessPublicationAccess,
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
    process: ObjectRef,
    request: CurrentExecutionRequest,
) -> FormalExecutionResult {
    match request.operation {
        CurrentExecutionOperation::Yield => FormalExecutionResult::Yield,
        CurrentExecutionOperation::ThreadExit | CurrentExecutionOperation::ProcessExitDeclare => {
            match life.declare_exit(
                process,
                FORMAL_EXIT_OPERATION,
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                request.status as u64,
            ) {
                Ok(fact) => FormalExecutionResult::ProcessExited(fact),
                Err(status) => FormalExecutionResult::Failed(status),
            }
        }
    }
}

/// wire §4.3：LaunchAuthority 的 StartPrepare operation。
pub const OP_START_PREPARE: OperationId = OperationId(0x0000_0001);
/// wire §4.3：StartPermit 的 StartStageHandles operation。
pub const OP_START_STAGE_HANDLES: OperationId = OperationId(0x0000_0001);
/// wire §4.3：StartPermit 的 StartCommit operation。
pub const OP_START_COMMIT: OperationId = OperationId(0x0000_0002);

/// production trap 使用的 lifecycle epoch。当前 boot generation 固定为 1；
/// C3 接入 BootServiceSet/assembler 铸造源后由 boot 派生。
pub const PRODUCTION_LIFECYCLE_EPOCH: LifecycleEpoch = LifecycleEpoch(1);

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
    P: ProcessPublicationAccess,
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
            route_start_stage_handles(life, table, objects, request, now)
        }
        (HandleType::StartPermit, OP_START_COMMIT) => {
            route_start_commit(life, table, objects, request, now)
        }
        (HandleType::StartPermit, found) if found == META_OPERATION_CLOSE => {
            route_close_start_permit(life, table, objects, request)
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
    P: ProcessPublicationAccess,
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
        PRODUCTION_LIFECYCLE_EPOCH,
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
    P: ProcessPublicationAccess,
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
    let parsed = read_invocation_descriptor_variable(table, objects, request.descriptor, now)?;
    let count = parsed.attachments().len();
    if count == 0 || count > MAX_HANDLE_ATTACHMENTS as usize {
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
    P: ProcessPublicationAccess,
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
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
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
    P: ProcessPublicationAccess,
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
    let permit = table
        .resolve(request.target, HandleType::StartPermit, Rights::NONE)?
        .object;
    life.close_permit(table, permit, objects)?;
    table.close(request.target, objects)?;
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
    pub const FIXTURE_SP_OFFSET: u64 = 0x3000;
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

    /// fixture sealed layout：entry RX+sealed、stack RW+NX+align 16+guard、
    /// tls RW、startup/env 记录，全部 generation 1 == layout_generation。
    ///
    /// C2-C：区域放置由 SYSTEM MM 的 `VirtualLayoutRegistry`（mm_core）以
    /// 确定性 seed 生成——布局生成是 MM 服务权威，内核测试 fixture 只消费
    /// 其结果（与生产 seal 事实同构：sealer 铸造，机制不选位置）。
    pub fn fixture_layout(launch: LaunchOperationId, assembly: AssemblyRevision) -> SealedLayout {
        use sos_services::mm_core::{LayoutGenerator, RegionKind, VirtualLayoutRegistry};

        const WINDOW_START: u64 = 0x0000_4000_0000;
        const WINDOW_END: u64 = 0x0000_8000_0000;
        let generator = LayoutGenerator::deterministic(FIXTURE_LAYOUT_SEED);
        let mut rng = generator.rng();
        let mut registry = VirtualLayoutRegistry::<8>::new();
        let code = registry
            .place(
                RegionKind::Code,
                0x2000,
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
            read: true,
            write: false,
            execute: true,
            code_sealed: true,
            base: code.start,
            size: code.size,
            alignment: 0,
            guard_size: 0,
        });
        mappings[1] = Some(MappingRecord {
            id: MappingId::new(FIXTURE_STACK).unwrap(),
            generation: 1,
            read: true,
            write: true,
            execute: false,
            code_sealed: false,
            base: stack.start,
            size: stack.size,
            alignment: 16,
            guard_size: stack.guard_size,
        });
        mappings[2] = Some(MappingRecord {
            id: MappingId::new(FIXTURE_TLS).unwrap(),
            generation: 1,
            read: true,
            write: true,
            execute: false,
            code_sealed: false,
            base: tls.start,
            size: tls.size,
            alignment: 0,
            guard_size: 0,
        });
        mappings[3] = Some(MappingRecord {
            id: MappingId::new(400).unwrap(),
            generation: 1,
            read: true,
            write: true,
            execute: false,
            code_sealed: false,
            base: startup.start,
            size: startup.size,
            alignment: 0,
            guard_size: 0,
        });
        mappings[4] = Some(MappingRecord {
            id: MappingId::new(401).unwrap(),
            generation: 1,
            read: true,
            write: false,
            execute: false,
            code_sealed: false,
            base: env.start,
            size: env.size,
            alignment: 0,
            guard_size: 0,
        });
        let seal = InitialLayoutSeal {
            generation: 7,
            launch_operation: launch,
            assembly_revision: assembly,
            mapping_set_digest: layout_mapping_digest(&mappings),
            pager: fixture_pager_binding(),
            startup_mapping: Some(MappingId::new(400).unwrap()),
            env_mapping: Some(MappingId::new(401).unwrap()),
            layout_generation: 1,
            // 确定性 fixture：熵质量显式记录为 0（Degraded，D115），不伪造
            // 随机化来源。
            entropy_quality: generator.entropy_quality,
        };
        SealedLayout { seal, mappings }
    }

    /// fixture 的 MappingSet digest（sealer 铸造侧；机制只保存）。
    pub fn layout_mapping_digest(
        mappings: &[Option<MappingRecord>; MAX_LAYOUT_MAPPINGS],
    ) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS LayoutMappingSet v1\0");
        for record in mappings.iter().flatten() {
            hasher.update(&record.id.raw().to_le_bytes());
            hasher.update(&record.generation.to_le_bytes());
            hasher.update(&[
                record.read as u8,
                record.write as u8,
                record.execute as u8,
                record.code_sealed as u8,
            ]);
            hasher.update(&record.base.to_le_bytes());
            hasher.update(&record.size.to_le_bytes());
            hasher.update(&record.alignment.to_le_bytes());
            hasher.update(&record.guard_size.to_le_bytes());
        }
        *hasher.finalize().as_bytes()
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
        }
    }

    /// fixture assembler scope（draft_budget=2、resource_budget=4）。`package`
    /// 只用于调用点可读性；scope 的用户/workspace 是固定 fixture 身份。
    pub fn fixture_scope(_package: u64) -> LaunchAuthorityScope {
        LaunchAuthorityScope {
            issuer: IssuerClass::Assembler,
            user: UserScope {
                user: UserId::new(10).unwrap(),
            },
            workspace: WorkspaceGeneration {
                workspace: WorkspaceId::new(20).unwrap(),
                generation: 1,
            },
            abi_revision: KERNEL_ABI_REVISION,
            execution_class: ExecutionClass::NativeRv64Integer,
            deadline: AbsoluteDeadline::new(100, 3),
            draft_budget: 2,
            resource_budget: 4,
            boot: None,
        }
    }

    /// fixture boot scope（BootServiceSet，root）。
    pub fn fixture_boot_scope(package: u64) -> LaunchAuthorityScope {
        LaunchAuthorityScope {
            issuer: IssuerClass::BootServiceSet,
            boot: Some(BootServiceScope {
                generation: BootGenerationId::new(70).unwrap(),
                root: true,
            }),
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
        PUB: ProcessPublicationAccess,
    >(
        auth: &mut StartCommitAuthority<P, T, Q, H, AS, A, PUB, V>,
        source: &mut HandleTable<S>,
        authority: ObjectRef,
        space: ObjectRef,
        words: &[u64],
        epoch: LifecycleEpoch,
    ) -> Result<PreparedLaunch, KernelStatus> {
        let space_handle = install_kernel_handle(source, space)?;
        auth.start_prepare(
            source,
            authority,
            words,
            space_handle,
            TransferMode::Move,
            Deadline::new(50, 3),
            epoch,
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
    use crate::wait::{WaitCommit, WaitCore, WaitStart};
    use shared::kernel_abi::TransferMode;

    const READ: Rights = Rights::from_bits(1);
    const WRITE: Rights = Rights::from_bits(2);

    // host 测试池容量：2 个 AS 槽 x 每 AS 最坏 17 页表页 = 34（见
    // vm::PRODUCTION_VM_POOL_PAGES 的推导）。
    type Auth = StartCommitAuthority<2, 2, 2, 4, 2, 2, NoopPublication, 34>;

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
        PUB: ProcessPublicationAccess,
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
            testutil::prepare_launch(auth, source, authority, space, &words, epoch()).unwrap();
        let process = testutil::resolve_ref(source, process, HandleType::Process).unwrap();
        let permit = testutil::resolve_ref(source, permit, HandleType::StartPermit).unwrap();
        (authority, process, permit)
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
        PUB: ProcessPublicationAccess,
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
        PUB: ProcessPublicationAccess,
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

    fn finish_reclaim(auth: &mut Auth, process: ObjectRef, exit: ExitOperationId) {
        auth.begin_reclaim(process, exit).unwrap();
        auth.record_reclaim_receipt(process, exit, ReclaimDomain::HandleTable)
            .unwrap();
        auth.record_reclaim_receipt(process, exit, ReclaimDomain::AddressSpace)
            .unwrap();
    }

    #[test]
    fn start_prepare_installs_process_and_permit_handles_and_binds_address_space() {
        let mut auth = Auth::new(NoopPublication);
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let words = testutil::fixture_words(launch(), assembly(), package());
        let PreparedLaunch { process, permit } =
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &words, epoch())
                .unwrap();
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
            testutil::prepare_launch(
                &mut auth,
                &mut source,
                authority,
                space,
                &other_words,
                epoch()
            ),
            Err(KernelStatus::AlreadyCompleted)
        );
        // a1/a2 已安装为 caller table 的 ProcessHandle/StartPermit 观察；
        // 第二次 prepare 安装的 AS 观察在失败后保留（测试表，直接丢弃）。
        assert_eq!(source.occupied(), 3);
    }

    #[test]
    fn start_commit_publishes_initial_handles_and_goes_live() {
        let mut auth = Auth::new(NoopPublication);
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
            testutil::fixture_layout(launch(), assembly())
                .seal
                .mapping_set_digest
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
                epoch(),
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
            epoch(),
        )
        .unwrap();
        let _ = (process, permit);
    }

    #[test]
    fn abi_mismatch_is_rejected_at_prepare_and_leaves_no_state() {
        let mut auth = Auth::new(NoopPublication);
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
                epoch(),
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
        let mut auth = Auth::new(NoopPublication);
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
                epoch(),
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(auth.authority_usage(authority), Ok((2, 0)));
    }

    #[test]
    fn launch_operation_id_must_be_unique_in_authority_scope() {
        let mut auth =
            StartCommitAuthority::<2, 2, 2, 4, 3, 2, NoopPublication, 68>::new(NoopPublication);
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
            testutil::prepare_launch(&mut auth, &mut source2, authority, space, &words, epoch()),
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
        assert!(testutil::prepare_launch(
            &mut auth,
            &mut source3,
            authority,
            space3,
            &other_words,
            epoch()
        )
        .is_ok());
    }

    #[test]
    fn authority_draft_budget_limits_concurrent_drafts_and_restores_at_finalize() {
        let mut auth = Auth::new(NoopPublication);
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
            epoch(),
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
                epoch(),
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
    fn permit_issuer_and_identity_derive_from_authority() {
        let mut auth = Auth::new(NoopPublication);
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_boot_scope(package()))
            .unwrap();
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let words = testutil::fixture_words(launch(), assembly(), 31);
        let PreparedLaunch { process, permit } =
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &words, epoch())
                .unwrap();
        let process = testutil::resolve_ref(&source, process, HandleType::Process).unwrap();
        let permit = testutil::resolve_ref(&source, permit, HandleType::StartPermit).unwrap();
        let fact = commit(&mut auth, &mut source, permit, &mut FakeObjects::new()).unwrap();
        assert_eq!(
            fact.issuer,
            PermitIssuer::BootServiceSet {
                generation: BootGenerationId::new(70).unwrap(),
            }
        );
        assert_eq!(fact.context.user, UserId::new(10).unwrap());
        assert_eq!(fact.context.workspace, WorkspaceId::new(20).unwrap());
        assert_eq!(
            fact.context.package_instance,
            PackageInstanceId::new(31).unwrap()
        );
        assert_eq!(auth.start_fact(process).unwrap().issuer, fact.issuer);
    }

    #[test]
    fn start_stage_handles_rejects_borrow_duplicates_and_bad_slots() {
        let mut auth = Auth::new(NoopPublication);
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
            auth.start_stage_handles(&mut source, permit, &[], &[], &mut objects),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 目标 slot 越界。
        assert_eq!(
            auth.start_stage_handles(
                &mut source,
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
        let mut auth = Auth::new(NoopPublication);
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
    fn staging_resource_budget_is_enforced_and_released() {
        let mut auth = Auth::new(NoopPublication);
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
            epoch(),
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        auth.start_stage_handles(&mut source, permit, &requests, &[0, 1], &mut objects)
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        assert_eq!(StackReservationId::new(0), None);
        assert_eq!(ExecutionClass::from_raw(2), None);
    }

    #[test]
    fn freeze_stops_threads_and_publishes_termination_fact() {
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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

    #[test]
    fn ipc_reclaim_receipt_is_required_only_after_provider_is_marked() {
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        // Draft 直接 abort：无 AddressSpace，D90 不需要 AS receipt。
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
                epoch(),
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
        let mut auth = Auth::new(NoopPublication);
        let (process, _, _, _) = live(&mut auth);
        let sealed = auth.sealed_caller(process).unwrap();
        assert_eq!(sealed.process, process);
        assert_eq!(sealed.user, UserId::new(10).unwrap());
        assert_eq!(sealed.workspace, WorkspaceId::new(20).unwrap());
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
        let mut auth = Auth::new(NoopPublication);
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
            auth.start_stage_handles(&mut source, file, &[], &[], &mut objects),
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
                epoch(),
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
                epoch(),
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
                epoch(),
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
        let mut auth = Auth::new(NoopPublication);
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
            auth.start_stage_handles(&mut source, permit, &[], &[], &mut objects),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn slot_exhaustion_is_resource_exhausted_without_partial_state() {
        // 4 个 AS 槽 + 高预算：让 Process 槽（2 个）成为第一个耗尽点。
        let mut auth =
            StartCommitAuthority::<2, 2, 2, 4, 4, 2, NoopPublication, 68>::new(NoopPublication);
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
                epoch(),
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
                epoch(),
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
        let mut auth = Auth::new(NoopPublication);
        let mut source: HandleTable<4> = HandleTable::new();
        let authority = auth
            .mint_launch_authority(testutil::fixture_scope(package()))
            .unwrap();
        let bad_entry = testutil::mutate_layout(
            &testutil::fixture_layout(launch(), assembly()),
            |mappings| {
                if let Some(entry) = &mut mappings[0] {
                    entry.execute = false;
                    entry.code_sealed = false;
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
            epoch(),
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
        let guarded = testutil::mutate_layout(
            &testutil::fixture_layout(launch(), assembly()),
            |mappings| {
                let stack = mappings
                    .iter()
                    .flatten()
                    .find(|record| record.guard_size != 0)
                    .expect("fixture must carry a guarded stack");
                mappings[5] = Some(MappingRecord {
                    id: MappingId::new(500).unwrap(),
                    generation: 1,
                    read: true,
                    write: false,
                    execute: false,
                    code_sealed: false,
                    base: stack.base - stack.guard_size,
                    size: 0x1000,
                    alignment: 0,
                    guard_size: 0,
                });
            },
        );
        assert_eq!(
            auth.mint_sealed_address_space(guarded),
            Err(KernelStatus::OperationDenied)
        );

        // SP 未对齐：descriptor 的 sp offset 破坏 16 字节对齐。
        let mut auth = Auth::new(NoopPublication);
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
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &words, epoch())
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
    fn mapping_generation_mismatch_is_rejected_at_map_and_prepare() {
        let mut auth = Auth::new(NoopPublication);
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
            epoch(),
        )
        .is_ok());
    }

    #[test]
    fn address_space_state_machine_walks_full_lifecycle_with_real_page_tables() {
        // MM-1 完整状态机：Building（真实 PTE）-> InitialLayoutSealed ->
        // DraftBound -> Live -> Frozen -> Reclaimed，槽复用推进 generation。
        let mut auth = Auth::new(NoopPublication);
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
            epoch(),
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
            read: true,
            write: false,
            execute: false,
            code_sealed: false,
            base: 0x7000_0000,
            size: 0x1000,
            alignment: 0,
            guard_size: 0,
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
    fn mapping_mutation_is_structurally_denied_after_seal_in_every_bound_phase() {
        // seal 后初始 mapping mutation 结构化拒绝：Sealed/DraftBound/Live/Frozen
        // 四个相位全部拒绝 map/unmap/protect。
        let mut auth = Auth::new(NoopPublication);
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
            read: true,
            write: false,
            execute: false,
            code_sealed: false,
            base: 0x6000_0000,
            size: 0x1000,
            alignment: 0,
            guard_size: 0,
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
            epoch(),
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
    fn building_phase_supports_unmap_protect_and_remap_with_exact_records() {
        let mut auth = Auth::new(NoopPublication);
        let space = auth.address_space_begin().unwrap();
        let entry = MappingRecord {
            id: MappingId::new(100).unwrap(),
            generation: 1,
            read: true,
            write: false,
            execute: true,
            code_sealed: true,
            base: 0x4000_0000,
            size: 0x2000,
            alignment: 0,
            guard_size: 0,
        };
        auth.address_space_map(space, entry).unwrap();
        // protect：RX -> RW -> RX（帧身份不变，逐页改写）。
        auth.address_space_protect(space, entry.id, true, true, false)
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
    }

    #[test]
    fn guard_ranges_are_permanently_unmappable_and_records_must_not_overlap() {
        let mut auth = Auth::new(NoopPublication);
        let space = auth.address_space_begin().unwrap();
        let stack = MappingRecord {
            id: MappingId::new(200).unwrap(),
            generation: 1,
            read: true,
            write: true,
            execute: false,
            code_sealed: false,
            base: 0x5000_0000,
            size: 0x4000,
            alignment: 16,
            guard_size: 0x2000,
        };
        auth.address_space_map(space, stack).unwrap();
        // guard 区间 [0x4fff_e000, 0x5000_0000) 内的映射请求：结构化拒绝。
        let into_guard = MappingRecord {
            id: MappingId::new(300).unwrap(),
            generation: 1,
            read: true,
            write: false,
            execute: false,
            code_sealed: false,
            base: 0x4fff_e000,
            size: 0x1000,
            alignment: 0,
            guard_size: 0,
        };
        assert_eq!(
            auth.address_space_map(space, into_guard),
            Err(KernelStatus::OperationDenied)
        );
        // 与既有记录重叠的映射：拒绝。
        let overlap = MappingRecord {
            id: MappingId::new(301).unwrap(),
            generation: 1,
            read: true,
            write: false,
            execute: false,
            code_sealed: false,
            base: 0x5000_2000,
            size: 0x2000,
            alignment: 0,
            guard_size: 0,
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
            read: true,
            write: false,
            execute: false,
            code_sealed: false,
            base: 0x5000_5000,
            size: 0x1000,
            alignment: 0,
            guard_size: 0x3000, // guard [0x5000_2000, 0x5000_5000) 压到 stack
        };
        assert_eq!(
            auth.address_space_map(space, guard_hits_stack),
            Err(KernelStatus::OperationDenied)
        );
        // 与既有记录/guard 都不相交的新 guard：合法。
        let clean_guard = MappingRecord {
            id: MappingId::new(303).unwrap(),
            generation: 1,
            read: true,
            write: false,
            execute: false,
            code_sealed: false,
            base: 0x6000_0000,
            size: 0x1000,
            alignment: 0,
            guard_size: 0x1000,
        };
        assert_eq!(auth.address_space_map(space, clean_guard), Ok(()));
    }

    #[test]
    fn address_space_slots_and_pool_are_bounded() {
        // 槽耗尽：2 个槽全部占用后 begin 结构化拒绝。
        let mut auth = Auth::new(NoopPublication);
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
        // 独立重算 canonical 编码（native-abi-v1.md §4.3 文档格式），验证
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

        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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

        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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

        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
            epoch(),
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
        let mut auth = Auth::new(NoopPublication);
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
                epoch(),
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
            epoch(),
        )
        .is_ok());
    }

    #[test]
    fn revocation_epoch_must_be_strictly_monotonic_and_retire_at_max() {
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
        assert_eq!(
            auth.mint_launch_authority(LaunchAuthorityScope {
                execution_class: ExecutionClass::None,
                ..testutil::fixture_scope(package())
            }),
            Err(KernelStatus::InvalidDescriptor)
        );
        // descriptor 侧防御：合法 scope + None class 的 descriptor 拒绝
        // （原子，无任何状态变化）。
        let mut auth = Auth::new(NoopPublication);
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
                epoch(),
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

    /// 模拟 production reservation 语义的 fake 发布器：记录 reserve/preflight/
    /// release 序列，并可按需在 preflight 拒绝（旧 generation reservation）。
    #[derive(Default)]
    struct FakePublication {
        reserved: bool,
        preflight_reject: bool,
        reserve_calls: usize,
        release_calls: usize,
        freeze_calls: usize,
        last_process_publication: Option<ProcessPublication>,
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

        fn commit_thread_ready(&mut self, _publication: InitialThreadPublication) {
            self.reserved = false;
        }

        fn commit_process_live(&mut self, publication: ProcessPublication) {
            self.last_process_publication = Some(publication);
        }

        fn release_launch_slots(&mut self, _process: ObjectRef, _thread: ObjectRef) {
            self.reserved = false;
            self.release_calls += 1;
        }

        fn freeze_process_threads(&mut self, _process: ObjectRef) {
            self.freeze_calls += 1;
        }
    }

    type FakeAuth = StartCommitAuthority<2, 2, 2, 4, 2, 2, FakePublication, 34>;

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
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &words, epoch())
                .unwrap();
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
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &words, epoch())
                .unwrap();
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
        // abort 路径释放 reservation。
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
                epoch(),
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
        let mut auth = Auth::new(NoopPublication);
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
    // C1-B：formal trap 路由（`dispatch_formal_cap_invoke` /
    // `dispatch_formal_current_execution`）的 host 测试。trap 层只做寄存器
    // 薄适配；本组测试直接调用 lib 的纯路由逻辑，走通全部新路由与负向。
    // ------------------------------------------------------------------
    use shared::kernel_abi::{
        CapInvokeControl, HandleAttachment, InvokeMode, MAX_INVOCATION_DESCRIPTOR_BYTES,
    };

    /// 带 descriptor buffer 支持的测试 ObjectAccess：Buffer 域（canonical
    /// descriptor 读取）+ 任意对象的 retain/release/revocation（staged grant
    /// 检查与 InitialHandle staging）。
    struct FormalObjects {
        revocation: RevocationStamp,
        buffer_object: Option<ObjectRef>,
        buffer_bytes: [u8; MAX_INVOCATION_DESCRIPTOR_BYTES as usize],
        buffer_len: usize,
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
                retains: 0,
                releases: 0,
            }
        }

        fn set_descriptor(&mut self, object: ObjectRef, bytes: &[u8]) {
            self.buffer_object = Some(object);
            self.buffer_bytes[..bytes.len()].copy_from_slice(bytes);
            self.buffer_len = bytes.len();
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
        CapInvokeRequest {
            target,
            control: CapInvokeControl::new(operation, InvokeMode::Blocking, 0, 0).unwrap(),
            deadline: AbsoluteDeadline::new(50, 3),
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
        PUB: ProcessPublicationAccess,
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

        let mut auth = Auth::new(NoopPublication);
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
        assert_eq!(result.words[1], PRODUCTION_LIFECYCLE_EPOCH.raw());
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
    fn formal_route_close_start_permit_pre_and_post_commit() {
        use crate::capability::BUFFER_READ;

        // pre-commit Close：幂等 abort——Move source 恢复 exact raw、
        // permit 观察槽释放、Process StartFailed。
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
    fn formal_route_falls_back_and_rejects_without_side_effects() {
        use crate::capability::BUFFER_READ;

        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        let mut auth = Auth::new(NoopPublication);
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
        use shared::kernel_abi::CurrentExecutionOperation;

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
        let request = CurrentExecutionRequest {
            operation: CurrentExecutionOperation::ProcessExitDeclare,
            status: 42,
            requested_reason: 0xdead,
        };
        let outcome = dispatch_formal_current_execution(&mut auth, process, request);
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
        use shared::kernel_abi::CurrentExecutionOperation;

        // ThreadExit（单线程 1 -> 0）：同一条 process termination 路径。
        let mut auth = FakeAuth::new(FakePublication::default());
        let process = live_process_ref(&mut auth);
        let request = CurrentExecutionRequest {
            operation: CurrentExecutionOperation::ThreadExit,
            status: 7,
            requested_reason: 0,
        };
        let outcome = dispatch_formal_current_execution(&mut auth, process, request);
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
        use shared::kernel_abi::CurrentExecutionOperation;

        // Yield：路由返回 Yield（调度副作用由 trap 层执行）。
        let mut auth = FakeAuth::new(FakePublication::default());
        let process = live_process_ref(&mut auth);
        let request = CurrentExecutionRequest {
            operation: CurrentExecutionOperation::Yield,
            status: 0,
            requested_reason: 0,
        };
        assert!(matches!(
            dispatch_formal_current_execution(&mut auth, process, request),
            FormalExecutionResult::Yield
        ));

        // 不存在的 Process：Failed（无副作用）。
        let ghost = object(HandleType::Process, 9, 1);
        let request = CurrentExecutionRequest {
            operation: CurrentExecutionOperation::ProcessExitDeclare,
            status: 0,
            requested_reason: 0,
        };
        assert!(matches!(
            dispatch_formal_current_execution(&mut auth, ghost, request),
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
        }
        for corruption in [
            Corrupt::EntryNotExecutable,
            Corrupt::GuardMapped,
            Corrupt::StackNotWritable,
        ] {
            let mut auth = Auth::new(NoopPublication);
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
            // 以 fixture 记录定位 entry/stack（code_sealed = entry；guard != 0 = stack）。
            let entry = layout
                .mappings
                .iter()
                .flatten()
                .find(|r| r.code_sealed)
                .expect("fixture must carry a sealed code record");
            let stack = layout
                .mappings
                .iter()
                .flatten()
                .find(|r| r.guard_size != 0)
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
                    let guard_va = stack.base - stack.guard_size;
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
                            sp,
                            PagePerms {
                                read: true,
                                write: false,
                                execute: false,
                            },
                        )
                        .expect("protect must succeed on the SP page");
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
        let space = auth
            .mint_sealed_address_space(testutil::fixture_layout(launch(), assembly()))
            .unwrap();
        let words = testutil::fixture_words(launch(), assembly(), package());
        let PreparedLaunch { process: _, permit } =
            testutil::prepare_launch(&mut auth, &mut source, authority, space, &words, epoch())
                .unwrap();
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
        let (asid, root) = match auth.address_spaces[fact.address_space.slot as usize] {
            AddressSpaceSlot::Live { asid, root, .. } => (asid, root),
            _ => unreachable!("committed address space must be Live"),
        };
        let expected = satp_encode(asid, auth.vm.root_hpa(root).unwrap() >> 12);
        assert_eq!(publication.address_space_satp, expected);
        assert_ne!(publication.address_space_satp, 0);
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
        let mut auth = Auth::new(NoopPublication);
        let space = auth.address_space_begin().unwrap();
        // 先把 fixture 记录装进 Building（seal 的 PTE 一致性前置），再试错误
        // binding 的 seal。
        let layout = testutil::fixture_layout(launch(), assembly());
        for record in layout.mappings.iter().flatten() {
            auth.address_space_map(space, *record).unwrap();
        }
        // binding 归属与 seal 事实所在的 AS 不一致。
        let mut bad = layout;
        bad.seal.pager.address_space = AddressSpaceId::new(1, 1).unwrap();
        assert_eq!(
            auth.address_space_seal(space, bad.seal),
            Err(KernelStatus::InvalidDescriptor)
        );
        // binding 良构性（endpoint 身份类型错误）。
        let mut bad = layout;
        bad.seal.pager = PagerBinding {
            endpoint: ObjectRef::new(HandleType::Clock, 2, 1).unwrap(),
            ..testutil::fixture_pager_binding()
        };
        assert_eq!(
            auth.address_space_seal(space, bad.seal),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 失败不留 seal 残骸：合法 binding 仍可 seal（Building 保留）。
        assert!(auth.address_space_seal(space, layout.seal).is_ok());
    }

    #[test]
    fn start_commit_recheck_rejects_pager_binding_drift() {
        let mut auth = Auth::new(NoopPublication);
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        // 白盒：把 permit 快照的 pager 绑定改成与 bound AS 的 seal 事实不一致
        // （seal 事实不可变，漂移只可能来自快照复制错误——Commit 必须拒绝）。
        let mut drifted = testutil::fixture_pager_binding();
        drifted.address_space = AddressSpaceId::new(1, 1).unwrap();
        match &mut auth.permits[permit.slot as usize] {
            PermitSlot::Prepared { plan, .. } => plan.pager = drifted,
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
        let mut auth = Auth::new(NoopPublication);
        let mut source: HandleTable<4> = HandleTable::new();
        let (_, process, permit) = prepared(&mut auth, &mut source);
        let fact = commit(&mut auth, &mut source, permit, &mut FakeObjects::new()).unwrap();
        assert_eq!(fact.process, process);
        // binding 事实在 permit 快照与 AS seal 之间保持一致（Commit 已重查）。
        let expected = PagerBinding {
            address_space: AddressSpaceId::new(0, 1).unwrap(),
            ..testutil::fixture_pager_binding()
        };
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
