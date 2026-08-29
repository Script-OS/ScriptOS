//! PAGER-1 内核侧 fault 派发机制（C2-D；host 可测，不接 production trap）。
//!
//! 权威语义：`docs/architecture/system-services/memory-service.md` §2.19.6
//! （PagerBinding 与可信 FaultContext）与 §2.19.7（fault 解析、回复能力与唯一
//! 安装点）。本模块只实现内核机制，不实现 MM 的 commitment 账本（MM 服务权威）：
//!
//! 1. [`KernelMappingView`]：MM 安装、带 AS-local 单调 epoch 的派生视图
//!    （range + 对象身份/类型 + max perms + active/reserved）。fault 派发前的
//!    机械判定源；内核自己分配 epoch，撤销+重装必然推进 epoch。
//! 2. 可信 [`FaultContext`]：全部身份/epoch 字段由内核从注册对象与视图生成，
//!    任何构造入口不接受调用方自报身份；FaultReply capability 由 kernel-only
//!    key 认证，并绑定 exact pager/process/AS/fault，不能靠猜 slot 伪造。
//! 3. [`FaultReplyHandle`] one-shot 状态机：Install/Reject/Fail/Cancel typed
//!    结果；stale/duplicate/replay、mapping/revoke/freeze 竞争、pager 死亡后
//!    FaultWait 保留等语义全部有结构化结果。
//! 4. [`PagerBinding`]：binding 由 assembler/BootServiceSet 随 seal 事实铸造，
//!    本 authority 无任何替换入口（机制层不可变字段）；fault 预算按
//!    [`FaultBudgetPolicy`] 每 Thread/每 AS 有界。
//! 5. PAGER-2 anonymous/stack 第一切片：[`PageMaterialization`] 把 fresh
//!    anonymous zero 与 existing resident 分开；page authority 必须认证来源，
//!    fresh 页由 install commit 在 PTE `V` 发布前机械清零。
//!
//! production trap 接线（scause 12/13/15 → 本机制）与真实 Endpoint Invoke
//! 属 C3 输入源。Install 绝不能只改变本状态机：production 回复必须同时提供
//! [`FaultInstallCommit`]，把 resident handle 校验/引用/计费、PTE、TLB/I-cache
//! 和 scheduler wake 收束在同一个不可失败 commit gate。

use core::mem::MaybeUninit;

use crate::capability::ObjectRef;
use crate::device::DmaPinId;
use crate::lifecycle::{
    AddressSpaceId, BootGenerationId, BootImportWindowPageClosedFact, ExecutionSubject,
    ExitOperationId, InitialPagerMode, LifecycleEpoch, MappingId, MappingRecord, PackageInstanceId,
    PreparedAddressSpaceReclaimVmSeed, ResidentPageLifecycle, ResidentReleaseSite, WorkspaceId,
};
pub use crate::lifecycle::{
    ChargeOwner, MappingObjectKind, MemoryObjectId, PageShareMode, SecurityScopeId,
};
#[cfg(test)]
use crate::lifecycle::{RootRoleId, UserId};
use crate::vm::{self, PAGE_SIZE};
use crate::wait::ThreadKey;
use shared::boot_bundle::MAX_BOOT_ROOTS;
use shared::device_gateway::WorkspaceResourceIdentity;
use shared::kernel_abi::{HandleType, KernelStatus};
use shared::memory_security::MemorySecurityClass;

/// C2 resource profile：单个 DMA pin 可固定的 resident page 数。该值是
/// BootGeneration admission ceiling，不属于 Native ABI；扩大时必须同时核算
/// pin ledger、HiveBase backing-pin request 与 driver trap 栈预算。
pub const MAX_RESIDENT_DMA_PIN_PAGES: usize = 16;

/// Current closed-world production resident profile. These are kernel image/BSS ceilings, not
/// Native ABI constants. The independent VM leaf arena still caps the total number of published
/// PTE attachments at `PRODUCTION_VM_LEAF_ATTACHMENTS`.
pub const PRODUCTION_RESIDENT_PAGES: usize = vm::PRODUCTION_VM_LEAF_ATTACHMENTS;
pub const PRODUCTION_RESIDENT_ATTACHMENTS_PER_PAGE: usize = MAX_BOOT_ROOTS;

/// MM endpoint 发布的 ready epoch。0 = 未就绪（binding 不合法）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagerEpoch(u32);

impl PagerEpoch {
    pub const fn new(raw: u32) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub const fn raw(self) -> u32 {
        self.0
    }
}

/// fault 派发预算（有界；0 = fail-closed 永不派发）。超限是结构化拒绝，
/// 不无界排队。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultBudgetPolicy {
    /// 单 Thread 同时 pending fault 上限（FaultWait 槽结构性单槽，本值只做
    /// 0/非 0 的 fail-closed 判定与预算观察）。
    pub per_thread: u32,
    /// 单 AddressSpace 同时 pending fault 上限。
    pub per_address_space: u32,
}

/// assembler/BootServiceSet 铸造的 pager 绑定（§2.19.6）：随 seal 事实安装、
/// StartCommit 重查一致；应用不可替换（本 authority 无 mutation 入口）。
/// endpoint 身份是既有 typed IPC 的 Endpoint 对象（直接保存在内核 AS 记录
/// 中，不经服务名/运行期 registry lookup）；PagerProcess 是 MM 的进程身份。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagerBinding {
    /// 绑定归属的 AddressSpace（与 seal 事实所在的 AS 必须一致）。
    pub address_space: AddressSpaceId,
    /// exact SYSTEM MM endpoint（唯一 fault 派发目标；只允许内核 fault
    /// origin Invoke，只有当前 pager holder 可消费一次性 reply）。
    pub endpoint: ObjectRef,
    /// pager 进程身份（role 由 BootServiceSet/assembler 锁定）。
    pub pager: ObjectRef,
    /// MM 发布的 ready epoch（pager 死亡/recovery 推进；PAGER-1 不重建）。
    pub epoch: PagerEpoch,
    /// fault 预算（每 Thread/每 AS 有界）。
    pub budget: FaultBudgetPolicy,
}

/// FaultReply MAC 的 kernel-only key。production 必须由 boot entropy 铸造；
/// 全零 key 被拒绝，key 不进入 wire、日志或普通服务地址空间。
#[derive(Clone, Copy)]
pub struct FaultCapabilityKey([u8; 32]);

impl FaultCapabilityKey {
    #[allow(dead_code)] // C3 boot entropy 接线后由 kernel boot state 调用。
    pub(crate) const fn from_boot_entropy(bytes: [u8; 32]) -> Option<Self> {
        let mut nonzero = 0u8;
        let mut index = 0;
        while index < bytes.len() {
            nonzero |= bytes[index];
            index += 1;
        }
        if nonzero == 0 {
            None
        } else {
            Some(Self(bytes))
        }
    }

    #[cfg(test)]
    pub(crate) const fn for_test() -> Self {
        Self([0x5a; 32])
    }
}

#[derive(Clone, Copy)]
enum FaultReplyKeyState {
    Unarmed,
    Armed(FaultCapabilityKey),
}

impl PagerBinding {
    pub const fn is_well_formed(&self) -> bool {
        self.address_space.generation != 0
            && self.endpoint.kind as u16 == HandleType::Endpoint as u16
            && self.endpoint.generation != 0
            && self.pager.kind as u16 == HandleType::Process as u16
            && self.pager.generation != 0
            && self.epoch.0 != 0
    }
}

/// §2.19.6 的 AccessKind 字段集。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum AccessKind {
    Execute = 0,
    Read = 1,
    Write = 2,
}

/// §2.19.6 的 FaultKind 字段集。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FaultKind {
    NotPresent = 0,
    CowWrite = 1,
    Permission = 2,
    Tracking = 3,
}

/// 视图生命周期：Active = 可安装/可物化；Reserved = 只预留区间（stack 增长带、
/// heap 预留），fault 同样可派发（MM 决定 commit）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum MappingViewState {
    Active = 0,
    Reserved = 1,
}

/// page authority 认证的 resident 来源相位。它不是 MM 自报字段；成功安装会
/// 消费 exact authorization epoch，fresh 页经内核清零后才能重新签发
/// OwnedInitialized。page generation 只在 scrub 后复用 slot 时推进。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum ResidentPageSource {
    FreshExclusiveUninitialized,
    OwnedInitialized,
    VerifiedImmutable,
}

/// MM 安装的权限天花板（不是 PTE 事实；PTE 实查在 lifecycle/vm 层）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MappingViewPerms {
    pub read: bool,
    pub write: bool,
    pub execute: bool,
}

impl MappingViewPerms {
    pub const fn is_empty(self) -> bool {
        !self.read && !self.write && !self.execute
    }

    pub const fn is_wx(self) -> bool {
        self.write && self.execute
    }

    pub const fn allows(self, access: AccessKind) -> bool {
        match access {
            AccessKind::Execute => self.execute,
            AccessKind::Read => self.read,
            AccessKind::Write => self.write,
        }
    }
}

/// MM 安装、内核分配 epoch 的派生视图（MM-2 VirtualLayoutRegistry 的派生
/// 简化；不含 commitment 账本）。range 唯一性只在本 AS 内成立。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KernelMappingView {
    pub mapping: MappingId,
    /// 内核分配的 AS-local 单调 epoch（安装时写入；撤销+重装必然推进）。
    pub epoch: u32,
    pub base: u64,
    pub size: u64,
    pub object: MemoryObjectId,
    /// 该 view 从 MemoryObject 的第几页开始；GVA 页偏移不能
    /// 直接冒充 object 页下标。
    pub object_page_base: u64,
    pub kind: MappingObjectKind,
    /// MM 预先安装的权限天花板；access 超过它 → 内核直接 MemoryViolation。
    pub max_perms: MappingViewPerms,
    /// X 只来自 NativeLoadPlan 允许的 sealed executable object。
    pub content_sealed: bool,
    pub share: PageShareMode,
    pub security_scope: SecurityScopeId,
    pub security_class: MemorySecurityClass,
    /// 页面归属的 workspace（InstallPage 的 resident 必须一致）。
    pub workspace: WorkspaceId,
    /// 计费归属随 mapping 固定，handle transfer/共享不会自动把
    /// 成本洗到 faulting process 当前身份。
    pub charge_owner: ChargeOwner,
    pub state: MappingViewState,
}

impl KernelMappingView {
    /// InitialLayoutSealed record → pager 派生视图的唯一机械投影。AS-local epoch
    /// 必须仍由 FaultAuthority 在安装时分配，所以输入 epoch 固定为 0。
    pub const fn from_initial_record(record: MappingRecord, state: MappingViewState) -> Self {
        Self {
            mapping: record.id,
            epoch: 0,
            base: record.base,
            size: record.size,
            object: record.binding.object,
            object_page_base: record.binding.object_page_base,
            kind: record.binding.kind,
            max_perms: MappingViewPerms {
                read: record.read,
                write: record.write,
                execute: record.execute,
            },
            content_sealed: record.content_sealed,
            share: record.binding.share,
            security_scope: record.binding.security_scope,
            security_class: record.binding.security_class,
            workspace: record.binding.workspace,
            charge_owner: record.charge_owner,
            state,
        }
    }
}

/// 内核直接决定的 MemoryViolation 事实（不派发、不产生 IPC、不占用
/// FaultWait 槽）。与 D90 不同：violation 是既决事实，不是"先派发失败再杀"。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryViolationReason {
    /// 地址不在任何 active/reserved view 中（含 guard 区与未注册区间）。
    AddressNotInView,
    /// AS 未注册/代际不匹配：内核配置面契约破坏，不是进程违规（调用者
    /// 不得据此杀进程；正常派发路径在判定前已完成 AS 检查）。
    SpaceUnbound,
    /// access 超过 MM 预先安装的 MaxPermissions。
    MaxPermissionsExceeded {
        access: AccessKind,
        allowed: MappingViewPerms,
    },
    /// 内核态自身的 fault 永远不能伪装成用户 fault 派发给 MM。
    SupervisorFault,
}

/// 内核派发前的结构化拒绝（不排队、不产生 IPC、不占用 FaultWait 槽）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultRejectReason {
    /// Thread 未注册或键不匹配（无内核铸造的 binding 记录）。
    ThreadNotBound,
    /// 注册的 AddressSpace 已不在本 authority（generation 不匹配/未注册）。
    SpaceNotBound,
    /// 该 Thread 的 FaultWait 槽已被一个 pending fault 占用（结构性单槽）。
    ThreadFaultPending,
    /// FaultBudgetPolicy 超限（每 Thread/每 AS 有界；0 = fail-closed）。
    BudgetExhausted,
    /// AS 已 freeze 提交：不再接受新 fault。
    SpaceFrozen,
    /// pager 死亡后 binding 失效：fail-closed 拒绝新 fault。
    PagerDead,
    /// ServicePager 尚未由一次性 boot entropy key arm。
    ReplyKeyUnarmed,
}

/// fault 派发的决定：派发（thread 进入 FaultBlocked）或内核结构化终局。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatchDecision {
    /// 已派发：FaultWait 槽被占用，可信 FaultContext 交予 MM。
    Dispatched(FaultContext),
    /// 内核直接 MemoryViolation（既决事实；C3 决定 D90 处置）。
    Violation(MemoryViolationReason),
    /// BootWired fault：bootstrap invariant 破坏，不产生 reply capability。
    BootstrapInvariant,
    /// 结构化拒绝（budget/未注册/冻结/pager 死亡）：不无界排队。
    Rejected(FaultRejectReason),
}

/// 内核铸造的一次性 fault 回复句柄（exact fault bound；内核内部句柄，不
/// 新增 wire HandleType）。字段私有：只有本 authority 能铸造；MM 只能回传
/// 从 FaultContext 收到的句柄，stale/duplicate/replay 全部结构化拒绝。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FaultReplyHandle {
    slot: u32,
    generation: u32,
    authenticator: [u8; 16],
}

impl core::fmt::Debug for FaultReplyHandle {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("FaultReplyHandle")
            .field("slot", &self.slot)
            .field("generation", &self.generation)
            .field("authenticator", &"<redacted>")
            .finish()
    }
}

impl FaultReplyHandle {
    fn from_fault(
        key: FaultCapabilityKey,
        fault: FaultId,
        pager: ObjectRef,
        address_space: AddressSpaceId,
    ) -> Self {
        Self {
            slot: fault.slot,
            generation: fault.generation,
            authenticator: fault_reply_authenticator(key, fault, pager, address_space),
        }
    }
}

/// 内核从 thread 槽/generation 产生的 fault 审计身份。它可以被观察和预测；
/// 授权性只来自带 MAC 且 exact-pager bound 的 [`FaultReplyHandle`]。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultId {
    pub slot: u32,
    pub generation: u32,
}

/// fault 发生的执行上下文（内核从注册对象生成，不接受调用方自报）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultOrigin {
    pub subject: ExecutionSubject,
    pub workspace: WorkspaceId,
    pub package_instance: PackageInstanceId,
}

/// 内核生成的可信 FaultContext（§2.19.6 字段集）。全部身份/epoch 字段来自
/// 内核注册对象与视图快照；调用方只提供 trap 事实（地址/PC/access/kind/
/// supervisor 标记）与 thread 路由键。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultContext {
    pub fault: FaultId,
    pub process: ObjectRef,
    pub lifecycle_epoch: LifecycleEpoch,
    pub thread: ObjectRef,
    pub address_space: AddressSpaceId,
    pub pager_epoch: PagerEpoch,
    pub mapping: MappingId,
    pub mapping_epoch: u32,
    pub fault_page_gva: u64,
    pub instruction_pc: u64,
    pub access: AccessKind,
    pub kind: FaultKind,
    pub origin: FaultOrigin,
    pub charge_owner: ChargeOwner,
    pub reply: FaultReplyHandle,
}

/// MM 的 Fail 结果分类（§2.19.7）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultFailReason {
    BackingUnavailable,
    IntegrityViolation,
}

/// page authority 保存并认证的 resident claims。它不进入
/// [`ResidentPageHandle`]；Install gate 必须按 opaque slot/generation 解析 live
/// state，不能读取调用者随句柄带回的 claims 副本。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResidentPageClaims {
    pub(crate) object: MemoryObjectId,
    /// exact MemoryObject 页；同一对象的相邻 resident capability 不能替换。
    pub(crate) object_page_index: u64,
    pub(crate) share: PageShareMode,
    pub(crate) security_class: MemorySecurityClass,
    pub(crate) security_scope: SecurityScopeId,
    pub(crate) workspace: WorkspaceId,
    pub(crate) source: ResidentPageSource,
}

/// ResidentPage handle 的 kernel-only integrity domain。它不是 secret bearer key：
/// production 从 authenticated kernel-boot binding facts 做域分离派生，真正授权仍来自
/// private construction、唯一 authority lookup 与 generational state。
#[derive(Clone, Copy)]
pub struct ResidentCapabilityKey([u8; 32]);

impl ResidentCapabilityKey {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_boot_binding(
        generation: BootGenerationId,
        bundle_digest: [u8; 32],
        kernel_binding_digest: [u8; 32],
        boot_attempt: u64,
        physical_slot_generation: u64,
        source_lease_epoch: u64,
        source_bytes: u64,
        trust_policy_epoch: u64,
        generation_sequence: u64,
    ) -> Option<Self> {
        if digest_is_zero_const(&bundle_digest)
            || digest_is_zero_const(&kernel_binding_digest)
            || boot_attempt == 0
            || physical_slot_generation == 0
            || source_lease_epoch == 0
            || source_bytes == 0
            || trust_policy_epoch == 0
            || generation_sequence == 0
        {
            return None;
        }

        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS ResidentCapabilityKey BootBinding v1\0");
        hasher.update(&generation.raw().to_le_bytes());
        hasher.update(&bundle_digest);
        hasher.update(&kernel_binding_digest);
        hasher.update(&boot_attempt.to_le_bytes());
        hasher.update(&physical_slot_generation.to_le_bytes());
        hasher.update(&source_lease_epoch.to_le_bytes());
        hasher.update(&source_bytes.to_le_bytes());
        hasher.update(&trust_policy_epoch.to_le_bytes());
        hasher.update(&generation_sequence.to_le_bytes());
        let key = *hasher.finalize().as_bytes();
        if digest_is_zero_const(&key) {
            return None;
        }
        Some(Self(key))
    }

    #[cfg(test)]
    pub(crate) const fn for_test() -> Self {
        Self([0x6d; 32])
    }
}

fn resident_page_integrity_tag(
    key: ResidentCapabilityKey,
    slot: u32,
    generation: u32,
    authorization_epoch: u32,
    claims: ResidentPageClaims,
) -> [u8; 16] {
    let mut hasher = blake3::Hasher::new_keyed(&key.0);
    hasher.update(b"ScriptOS ResidentPageHandle v2\0");
    hasher.update(&slot.to_le_bytes());
    hasher.update(&generation.to_le_bytes());
    hasher.update(&authorization_epoch.to_le_bytes());
    hasher.update(&claims.object.slot.to_le_bytes());
    hasher.update(&claims.object.generation.to_le_bytes());
    hasher.update(&claims.object_page_index.to_le_bytes());
    hasher.update(&[claims.share as u8]);
    hasher.update(&[claims.security_class.raw()]);
    hasher.update(&claims.security_scope.raw().to_le_bytes());
    hasher.update(&claims.workspace.raw().to_le_bytes());
    hasher.update(&[claims.source as u8]);
    let digest = hasher.finalize();
    let mut integrity_tag = [0u8; 16];
    integrity_tag.copy_from_slice(&digest.as_bytes()[..16]);
    integrity_tag
}

/// 短生命周期、不可伪造的 resident page capability。它只带 opaque
/// page slot/generation、单调 authorization epoch 与 integrity tag；不是 `gpa`/`hpa`，也不
/// 回显 claims 或可供用户选择的 VA。prepare 只在内核 authority 内解析 workspace
/// `gpa`，`hpa` 留在 HiveBase。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ResidentPageHandle {
    pub(crate) slot: u32,
    pub(crate) generation: u32,
    pub(crate) authorization_epoch: u32,
    pub(crate) integrity_tag: [u8; 16],
}

impl core::fmt::Debug for ResidentPageHandle {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("ResidentPageHandle")
            .field("slot", &self.slot)
            .field("generation", &self.generation)
            .field("authorization_epoch", &self.authorization_epoch)
            .field("integrity_tag", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl ResidentPageHandle {
    /// kernel page authority 的唯一构造面；integrity tag 必须由该
    /// authority 用自有 key 绑定全部 claims 与 generation。
    #[allow(dead_code)] // C3 page authority 尚未接入本 C2 机制 slice。
    pub(crate) const fn from_authority(
        slot: u32,
        generation: u32,
        authorization_epoch: u32,
        integrity_tag: [u8; 16],
    ) -> Option<Self> {
        if generation == 0 || authorization_epoch == 0 {
            None
        } else {
            Some(Self {
                slot,
                generation,
                authorization_epoch,
                integrity_tag,
            })
        }
    }

    #[cfg(test)]
    fn for_test(
        slot: u32,
        object: MemoryObjectId,
        object_page_index: u64,
        share: PageShareMode,
        security_class: MemorySecurityClass,
        security_scope: SecurityScopeId,
        workspace: WorkspaceId,
        source: ResidentPageSource,
    ) -> Self {
        let claims = ResidentPageClaims {
            object,
            object_page_index,
            share,
            security_class,
            security_scope,
            workspace,
            source,
        };
        Self::from_authority(
            slot,
            1,
            1,
            resident_page_integrity_tag(ResidentCapabilityKey::for_test(), slot, 1, 1, claims),
        )
        .expect("test resident generation is non-zero")
    }
}

/// HiveBase typed gateway 已验证过的单页 backing receipt。字段不公开，尤其
/// `gpa` 不进入 MM/VU wire；当前只有 host fixture 构造，C3 接入真实 gateway
/// 后由 authenticated extent/page receipt 生成。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResidentBackingReceipt {
    workspace: WorkspaceId,
    hivebase_workspace: WorkspaceResourceIdentity,
    gpa: u64,
    source: ResidentPageSource,
    operation: u64,
}

/// 当前 boot source 与 root/mapping/page 的 exact 物化身份。它不是 capability；
/// 只作为 resident backing/content receipt 的不可改写绑定域。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootResidentPageIdentity {
    generation: BootGenerationId,
    source_lease_epoch: u64,
    root_index: u32,
    mapping_index: u32,
    page_index: u32,
}

/// boot import transport 的专用 resident identity。它与 semantic
/// [`BootResidentPageIdentity`] 分型：没有 MemoryObject/MappingId/workspace claims，
/// 因而永远不能取得普通 install handle、进入 fault、DMA 或 MM registry。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootTransportPageIdentity {
    generation: BootGenerationId,
    source_lease_epoch: u64,
    address_space: AddressSpaceId,
    page_index: u32,
    binding_digest: [u8; 32],
}

impl BootTransportPageIdentity {
    pub(crate) const fn new(
        generation: BootGenerationId,
        source_lease_epoch: u64,
        address_space: AddressSpaceId,
        page_index: u32,
        binding_digest: [u8; 32],
    ) -> Option<Self> {
        if generation.raw() == 0
            || source_lease_epoch == 0
            || address_space.generation == 0
            || digest_is_zero_const(&binding_digest)
        {
            None
        } else {
            Some(Self {
                generation,
                source_lease_epoch,
                address_space,
                page_index,
                binding_digest,
            })
        }
    }

    pub(crate) const fn generation(self) -> BootGenerationId {
        self.generation
    }

    pub(crate) const fn source_lease_epoch(self) -> u64 {
        self.source_lease_epoch
    }

    pub(crate) const fn address_space(self) -> AddressSpaceId {
        self.address_space
    }

    pub(crate) const fn page_index(self) -> u32 {
        self.page_index
    }

    pub(crate) const fn binding_digest(self) -> [u8; 32] {
        self.binding_digest
    }
}

const fn digest_is_zero_const(digest: &[u8; 32]) -> bool {
    let mut nonzero = 0u8;
    let mut index = 0usize;
    while index < digest.len() {
        nonzero |= digest[index];
        index += 1;
    }
    nonzero == 0
}

/// HiveBase 对专用 transport page 交付的 fresh backing receipt。物理 backing 地址只在
/// resident authority 内消费，不进入 window binding、Native ABI 或 MM stream。
pub(crate) struct BootTransportBackingReceipt {
    identity: BootTransportPageIdentity,
    page: vm::ResidentPageId,
    gpa: u64,
    operation: u64,
}

impl BootTransportBackingReceipt {
    pub(crate) const fn from_hivebase(
        identity: BootTransportPageIdentity,
        page: vm::ResidentPageId,
        gpa: u64,
        operation: u64,
    ) -> Option<Self> {
        if page.generation_for_authority() == 0
            || gpa == 0
            || gpa & (vm::PAGE_SIZE - 1) != 0
            || operation == 0
        {
            None
        } else {
            Some(Self {
                identity,
                page,
                gpa,
                operation,
            })
        }
    }

    pub(crate) const fn identity(&self) -> BootTransportPageIdentity {
        self.identity
    }

    pub(crate) const fn page(&self) -> vm::ResidentPageId {
        self.page
    }

    pub(crate) const fn operation(&self) -> u64 {
        self.operation
    }
}

/// trusted transport writer 已完成本页 explicit LE encoding、尾页 tail-zero 与
/// write-window revoke 后的一次性 receipt。整窗 transfer digest/source seal 仍由
/// window authority 的 final seal receipt 单独核对。
pub(crate) struct BootTransportContentReceipt {
    identity: BootTransportPageIdentity,
    page: vm::ResidentPageId,
    backing_operation: u64,
    content_operation: u64,
    page_digest: [u8; 32],
    seal_epoch: u64,
}

impl BootTransportContentReceipt {
    pub(crate) const fn from_hivebase(
        identity: BootTransportPageIdentity,
        page: vm::ResidentPageId,
        backing_operation: u64,
        content_operation: u64,
        page_digest: [u8; 32],
        seal_epoch: u64,
    ) -> Option<Self> {
        if backing_operation == 0
            || content_operation == 0
            || digest_is_zero_const(&page_digest)
            || seal_epoch == 0
        {
            None
        } else {
            Some(Self {
                identity,
                page,
                backing_operation,
                content_operation,
                page_digest,
                seal_epoch,
            })
        }
    }
}

impl BootResidentPageIdentity {
    pub(crate) const fn new(
        generation: BootGenerationId,
        source_lease_epoch: u64,
        root_index: u32,
        mapping_index: u32,
        page_index: u32,
    ) -> Option<Self> {
        if generation.raw() == 0 || source_lease_epoch == 0 {
            None
        } else {
            Some(Self {
                generation,
                source_lease_epoch,
                root_index,
                mapping_index,
                page_index,
            })
        }
    }

    pub(crate) const fn generation(self) -> BootGenerationId {
        self.generation
    }

    pub(crate) const fn source_lease_epoch(self) -> u64 {
        self.source_lease_epoch
    }

    pub(crate) const fn root_index(self) -> u32 {
        self.root_index
    }

    pub(crate) const fn mapping_index(self) -> u32 {
        self.mapping_index
    }

    pub(crate) const fn page_index(self) -> u32 {
        self.page_index
    }
}

impl ResidentPageSource {
    pub(crate) const fn boot_import_tag(self) -> Option<u64> {
        match self {
            Self::FreshExclusiveUninitialized => None,
            Self::OwnedInitialized => Some(1),
            Self::VerifiedImmutable => Some(2),
        }
    }
}

/// materializer 从 exact RootImageMapping 推导出的单页内容操作。它只声明 gateway
/// 必须完成什么，不证明操作已经发生。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootResidentContentPolicy {
    ZeroPrivate,
    CopyPrivate {
        root_image_digest: [u8; 32],
        source_offset: u64,
        source_bytes: u32,
    },
    CopySealed {
        root_image_digest: [u8; 32],
        source_offset: u64,
        source_bytes: u32,
    },
}

/// 绑定 reserved resident slot 的最终对象 claims。`source` 不在调用输入中；
/// 它只能由 content policy + typed gateway receipt 推导。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootResidentClaims {
    pub(crate) object: MemoryObjectId,
    pub(crate) object_page_index: u64,
    pub(crate) kind: MappingObjectKind,
    pub(crate) share: PageShareMode,
    pub(crate) security_class: MemorySecurityClass,
    pub(crate) security_scope: SecurityScopeId,
    pub(crate) workspace: WorkspaceId,
}

/// HiveBase backing gateway 对一个已经 reserved 的 resident identity 交付 fresh backing。
/// 该 receipt 不实现 Clone/Copy，也不携带最终 source；它只证明 exact
/// guest-physical backing operation。
pub(crate) struct BootResidentBackingReceipt {
    identity: BootResidentPageIdentity,
    page: vm::ResidentPageId,
    workspace: WorkspaceId,
    hivebase_workspace: WorkspaceResourceIdentity,
    gpa: u64,
    operation: u64,
}

impl BootResidentBackingReceipt {
    pub(crate) const fn from_hivebase(
        identity: BootResidentPageIdentity,
        page: vm::ResidentPageId,
        workspace: WorkspaceId,
        hivebase_workspace: WorkspaceResourceIdentity,
        gpa: u64,
        operation: u64,
    ) -> Option<Self> {
        if workspace.raw() == 0
            || page.generation_for_authority() == 0
            || gpa == 0
            || gpa & (vm::PAGE_SIZE - 1) != 0
            || operation == 0
        {
            None
        } else {
            Some(Self {
                identity,
                page,
                workspace,
                hivebase_workspace,
                gpa,
                operation,
            })
        }
    }

    pub(crate) const fn identity(&self) -> BootResidentPageIdentity {
        self.identity
    }

    pub(crate) const fn page(&self) -> vm::ResidentPageId {
        self.page
    }

    pub(crate) const fn operation(&self) -> u64 {
        self.operation
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ResidentContentResult {
    OwnedInitialized,
    VerifiedImmutable { seal_epoch: u64 },
}

/// trusted content gateway 完成 exact zero/copy/tail-zero/digest/write-window revoke 后
/// 返回的一次性 receipt。普通调用点不能只提交 bool 或自行选择 ResidentPageSource。
pub(crate) struct ResidentContentReceipt {
    identity: BootResidentPageIdentity,
    page: vm::ResidentPageId,
    backing_operation: u64,
    object: MemoryObjectId,
    object_page_index: u64,
    policy: BootResidentContentPolicy,
    content_operation: u64,
    content_digest: [u8; 32],
    result: ResidentContentResult,
}

impl ResidentContentReceipt {
    pub(crate) fn owned_initialized(
        identity: BootResidentPageIdentity,
        page: vm::ResidentPageId,
        backing_operation: u64,
        object: MemoryObjectId,
        object_page_index: u64,
        policy: BootResidentContentPolicy,
        content_operation: u64,
        content_digest: [u8; 32],
    ) -> Option<Self> {
        if backing_operation == 0
            || object.generation == 0
            || content_operation == 0
            || content_digest.iter().all(|byte| *byte == 0)
            || matches!(policy, BootResidentContentPolicy::CopySealed { .. })
        {
            None
        } else {
            Some(Self {
                identity,
                page,
                backing_operation,
                object,
                object_page_index,
                policy,
                content_operation,
                content_digest,
                result: ResidentContentResult::OwnedInitialized,
            })
        }
    }

    pub(crate) fn verified_immutable(
        identity: BootResidentPageIdentity,
        page: vm::ResidentPageId,
        backing_operation: u64,
        object: MemoryObjectId,
        object_page_index: u64,
        policy: BootResidentContentPolicy,
        content_operation: u64,
        content_digest: [u8; 32],
        seal_epoch: u64,
    ) -> Option<Self> {
        if backing_operation == 0
            || object.generation == 0
            || content_operation == 0
            || content_digest.iter().all(|byte| *byte == 0)
            || seal_epoch == 0
            || !matches!(policy, BootResidentContentPolicy::CopySealed { .. })
        {
            None
        } else {
            Some(Self {
                identity,
                page,
                backing_operation,
                object,
                object_page_index,
                policy,
                content_operation,
                content_digest,
                result: ResidentContentResult::VerifiedImmutable { seal_epoch },
            })
        }
    }
}

/// HiveBase 已完成旧 backing 整页擦除并撤销旧 backing operation 后返回的
/// typed receipt。它绑定 resident page generation 与原 operation；仅凭“当前无
/// attachment”不能回收页，因为 bytes 仍可能属于原安全域。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResidentScrubRequest {
    page: vm::ResidentPageId,
    backing_operation: u64,
}

impl ResidentScrubRequest {
    pub(crate) const fn new(page: vm::ResidentPageId, backing_operation: u64) -> Option<Self> {
        if backing_operation == 0 {
            None
        } else {
            Some(Self {
                page,
                backing_operation,
            })
        }
    }

    pub(crate) const fn page(self) -> vm::ResidentPageId {
        self.page
    }

    pub(crate) const fn backing_operation(self) -> u64 {
        self.backing_operation
    }
}

/// HiveBase 已完成上述 exact request 后返回的 move-only receipt。
#[derive(Debug, PartialEq, Eq)]
pub struct ScrubbedResidentReceipt {
    page: vm::ResidentPageId,
    backing_operation: u64,
}

impl ScrubbedResidentReceipt {
    pub(crate) const fn from_hivebase(
        page: vm::ResidentPageId,
        backing_operation: u64,
    ) -> Option<Self> {
        if backing_operation == 0 {
            None
        } else {
            Some(Self {
                page,
                backing_operation,
            })
        }
    }

    pub(crate) const fn page(&self) -> vm::ResidentPageId {
        self.page
    }

    pub(crate) const fn backing_operation(&self) -> u64 {
        self.backing_operation
    }
}

impl ResidentBackingReceipt {
    #[allow(dead_code)] // Runtime fault/page-in HiveBase gateway remains a later production slice.
    pub(crate) const fn from_hivebase(
        workspace: WorkspaceId,
        hivebase_workspace: WorkspaceResourceIdentity,
        gpa: u64,
        source: ResidentPageSource,
        operation: u64,
    ) -> Option<Self> {
        if workspace.raw() == 0 || operation == 0 {
            None
        } else {
            Some(Self {
                workspace,
                hivebase_workspace,
                gpa,
                source,
                operation,
            })
        }
    }
}

/// 一个 PTE 对 resident page 的 exact 生命周期引用。D90/unmap 必须以同一
/// `(AS generation, MappingId/epoch, GVA)` 释放，不能只凭页号减引用计数。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResidentAttachment {
    pub(crate) address_space: AddressSpaceId,
    pub(crate) mapping: MappingId,
    pub(crate) mapping_epoch: u32,
    pub(crate) gva: u64,
    pub(crate) charge_owner: ChargeOwner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ResidentBulkCustody {
    owner: ResidentAttachment,
    provider: ResidentAttachment,
    mode: PageShareMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResidentTeardownKey {
    process: ObjectRef,
    exit_operation: ExitOperationId,
    lifecycle_epoch: LifecycleEpoch,
    address_space: AddressSpaceId,
}

impl ResidentTeardownKey {
    const fn new(
        process: ObjectRef,
        exit_operation: ExitOperationId,
        lifecycle_epoch: LifecycleEpoch,
        address_space: AddressSpaceId,
    ) -> Option<Self> {
        if process.kind as u16 != HandleType::Process as u16
            || process.generation == 0
            || address_space.generation == 0
        {
            None
        } else {
            Some(Self {
                process,
                exit_operation,
                lifecycle_epoch,
                address_space,
            })
        }
    }

    pub(crate) const fn process(self) -> ObjectRef {
        self.process
    }

    pub(crate) const fn exit_operation(self) -> ExitOperationId {
        self.exit_operation
    }

    pub(crate) const fn lifecycle_epoch(self) -> LifecycleEpoch {
        self.lifecycle_epoch
    }

    pub(crate) const fn address_space(self) -> AddressSpaceId {
        self.address_space
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResidentDetachDispositionKind {
    RequiresScrub,
    RetainedSharedCandidate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResidentDetachFact<const ATTACHMENTS: usize> {
    teardown_key: ResidentTeardownKey,
    page: vm::ResidentPageId,
    resolved: vm::ResolvedResidentPage,
    backing_operation: u64,
    hivebase_workspace: WorkspaceResourceIdentity,
    boot_identity: Option<BootResidentPageIdentity>,
    content_operation: u64,
    content_digest: [u8; 32],
    seal_epoch: u64,
    claims: ResidentPageClaims,
    disposition: ResidentDetachDispositionKind,
    detached_attachment_count: usize,
    remaining_attachment_count: usize,
    attachments_before_detach: [Option<ResidentAttachment>; ATTACHMENTS],
}

impl<const ATTACHMENTS: usize> ResidentDetachFact<ATTACHMENTS> {
    pub(crate) const fn teardown_key(self) -> ResidentTeardownKey {
        self.teardown_key
    }

    pub(crate) const fn page(self) -> vm::ResidentPageId {
        self.page
    }

    pub(crate) const fn resolved(self) -> vm::ResolvedResidentPage {
        self.resolved
    }

    pub(crate) const fn backing_operation(self) -> u64 {
        self.backing_operation
    }

    pub(crate) const fn hivebase_workspace(self) -> WorkspaceResourceIdentity {
        self.hivebase_workspace
    }

    pub(crate) const fn boot_identity(self) -> Option<BootResidentPageIdentity> {
        self.boot_identity
    }

    pub(crate) const fn content_operation(self) -> u64 {
        self.content_operation
    }

    pub(crate) const fn content_digest(self) -> [u8; 32] {
        self.content_digest
    }

    pub(crate) const fn seal_epoch(self) -> u64 {
        self.seal_epoch
    }

    pub(crate) const fn claims(self) -> ResidentPageClaims {
        self.claims
    }

    pub(crate) const fn disposition(self) -> ResidentDetachDispositionKind {
        self.disposition
    }

    pub(crate) const fn detached_attachment_count(self) -> usize {
        self.detached_attachment_count
    }

    pub(crate) const fn remaining_attachment_count(self) -> usize {
        self.remaining_attachment_count
    }

    pub(crate) const fn attachments_before_detach(
        self,
    ) -> [Option<ResidentAttachment>; ATTACHMENTS] {
        self.attachments_before_detach
    }

    pub(crate) fn detached_attachments(self) -> [Option<ResidentAttachment>; ATTACHMENTS] {
        Self::filter_attachments(
            &self.attachments_before_detach,
            self.teardown_key.address_space(),
            true,
        )
        .1
    }

    pub(crate) fn remaining_attachments(self) -> [Option<ResidentAttachment>; ATTACHMENTS] {
        Self::filter_attachments(
            &self.attachments_before_detach,
            self.teardown_key.address_space(),
            false,
        )
        .1
    }

    fn filter_attachments(
        attachments: &[Option<ResidentAttachment>; ATTACHMENTS],
        address_space: AddressSpaceId,
        matched_address_space: bool,
    ) -> (usize, [Option<ResidentAttachment>; ATTACHMENTS]) {
        let mut filtered = [None; ATTACHMENTS];
        let mut count = 0usize;
        for attachment in attachments.iter().flatten().copied() {
            if (attachment.address_space == address_space) != matched_address_space {
                continue;
            }
            filtered[count] = Some(attachment);
            count += 1;
        }
        (count, filtered)
    }
}

#[derive(Clone, Copy)]
enum ResidentPageSlot<const ATTACHMENTS: usize> {
    Vacant {
        next_generation: u32,
    },
    /// BootGeneration joint capacity 已占住 exact identity；尚未接收 guest-physical backing。
    Reserved {
        generation: u32,
        identity: BootResidentPageIdentity,
    },
    /// Fresh backing 已绑定，但 zero/copy/seal receipt 尚未消费，因此不能铸 install handle。
    Materializing {
        generation: u32,
        identity: BootResidentPageIdentity,
        claims: BootResidentClaims,
        policy: BootResidentContentPolicy,
        resolved: vm::ResolvedResidentPage,
        backing_operation: u64,
        hivebase_workspace: WorkspaceResourceIdentity,
        content_prepared: bool,
    },
    /// boot import transport capacity；与 semantic Reserved 分型，不能被普通
    /// backing/content/install API 识别。
    TransportReserved {
        generation: u32,
        identity: BootTransportPageIdentity,
    },
    /// fresh transport backing 已绑定，等待 sealed page-content receipt。
    TransportMaterializing {
        generation: u32,
        identity: BootTransportPageIdentity,
        resolved: vm::ResolvedResidentPage,
        backing_operation: u64,
        content_prepared: bool,
    },
    /// sealed transport page。只允许一个 exact MM AS/GVA/binding attachment；
    /// 不存在 ordinary authorization epoch、claims、DMA pin 或 share mode。
    TransportLive {
        generation: u32,
        identity: BootTransportPageIdentity,
        resolved: vm::ResolvedResidentPage,
        backing_operation: u64,
        content_operation: u64,
        page_digest: [u8; 32],
        seal_epoch: u64,
        install_prepared: bool,
        attachment: Option<BootTransportAttachment>,
    },
    Live {
        generation: u32,
        authorization_epoch: u32,
        claims: ResidentPageClaims,
        resolved: vm::ResolvedResidentPage,
        backing_operation: u64,
        hivebase_workspace: WorkspaceResourceIdentity,
        boot_identity: Option<BootResidentPageIdentity>,
        content_operation: u64,
        content_digest: [u8; 32],
        seal_epoch: u64,
        install_prepared: bool,
        /// DMA pin 与普通 PTE attachment 正交。prepared 阶段先保留 exact page；
        /// commit 后 `dma_pin` 阻止 recycle/migration，直到 HiveBase unpin receipt
        /// 已由上层 composite 消费。
        dma_pin_prepared: Option<DmaPinId>,
        dma_pin: Option<DmaPinId>,
        /// 普通 install/release/DMA pin 不能越过 MM-backed Buffer 的 live custody。
        /// 该 journal 只保存 exact attachment identities；PTE/TLB相位由 lifecycle/VM
        /// 与 Buffer generation 的同一 outer transaction 保存。
        bulk_custody: Option<ResidentBulkCustody>,
        private_owner: Option<AddressSpaceId>,
        attachments: [Option<ResidentAttachment>; ATTACHMENTS],
    },
    Detached {
        fact: ResidentDetachFact<ATTACHMENTS>,
    },
    /// generation 已耗尽的槽永不复用，避免回绕后旧 identity 重新变为有效。
    Retired,
}

impl<const ATTACHMENTS: usize> ResidentPageSlot<ATTACHMENTS> {
    const fn vacant() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// ResidentPage capacity 的 exact linear token。它只证明槽已经 Reserved；必须绑定 backing
/// 或 abort，不能复制或凭 free count 重建。
#[must_use = "a boot resident slot must be bound or aborted"]
pub(crate) struct PreparedResidentSlot {
    page_slot: usize,
    generation: u32,
    identity: BootResidentPageIdentity,
    page: vm::ResidentPageId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootTransportAttachment {
    address_space: AddressSpaceId,
    gva: u64,
    binding_digest: [u8; 32],
}

/// exact transport resident capacity token；不能交给 semantic backing API。
#[must_use = "a boot transport resident slot must be bound or aborted"]
pub(crate) struct PreparedBootTransportSlot {
    page_slot: usize,
    generation: u32,
    identity: BootTransportPageIdentity,
    page: vm::ResidentPageId,
}

impl PreparedBootTransportSlot {
    pub(crate) const fn page(&self) -> vm::ResidentPageId {
        self.page
    }
}

#[must_use = "a materializing boot transport page must be sealed or scrubbed"]
pub(crate) struct MaterializingBootTransportPage {
    page_slot: usize,
    generation: u32,
    identity: BootTransportPageIdentity,
    page: vm::ResidentPageId,
    resolved: vm::ResolvedResidentPage,
    backing_operation: u64,
}

#[must_use = "a prepared boot transport abort must consume its exact scrub receipt"]
pub(crate) struct PreparedBootTransportMaterializingAbort {
    page_slot: usize,
    generation: u32,
    identity: BootTransportPageIdentity,
    page: vm::ResidentPageId,
    backing_operation: u64,
    next_generation: Option<u32>,
}

impl MaterializingBootTransportPage {
    pub(crate) const fn identity(&self) -> BootTransportPageIdentity {
        self.identity
    }

    pub(crate) const fn page(&self) -> vm::ResidentPageId {
        self.page
    }

    pub(crate) const fn backing_operation(&self) -> u64 {
        self.backing_operation
    }

    pub(crate) const fn resolved(&self) -> vm::ResolvedResidentPage {
        self.resolved
    }
}

#[must_use = "prepared boot transport content must be committed or aborted"]
pub(crate) struct PreparedBootTransportContent {
    page_slot: usize,
    generation: u32,
    identity: BootTransportPageIdentity,
    page: vm::ResidentPageId,
    backing_operation: u64,
    content_operation: u64,
    page_digest: [u8; 32],
    seal_epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootTransportPageFact {
    identity: BootTransportPageIdentity,
    page: vm::ResolvedResidentPage,
    backing_operation: u64,
    content_operation: u64,
    page_digest: [u8; 32],
    seal_epoch: u64,
}

impl BootTransportPageFact {
    pub(crate) const fn identity(self) -> BootTransportPageIdentity {
        self.identity
    }

    pub(crate) const fn page(self) -> vm::ResolvedResidentPage {
        self.page
    }

    pub(crate) const fn backing_operation(self) -> u64 {
        self.backing_operation
    }

    pub(crate) const fn content_operation(self) -> u64 {
        self.content_operation
    }

    pub(crate) const fn page_digest(self) -> [u8; 32] {
        self.page_digest
    }

    pub(crate) const fn seal_epoch(self) -> u64 {
        self.seal_epoch
    }
}

/// Ready/typed teardown 的 resident half：effect-free 预检同时固定 exact
/// attachment 与 scrub receipt；VM PTE clear+fence 后才可一次消费并 recycle backing。
#[must_use = "a prepared boot transport retirement must follow exact PTE closure"]
pub(crate) struct PreparedBootTransportRetire {
    page_slot: usize,
    generation: u32,
    page: vm::ResidentPageId,
    backing_operation: u64,
    attachment: BootTransportAttachment,
    next_generation: Option<u32>,
}

impl PreparedResidentSlot {
    pub(crate) const fn page(&self) -> vm::ResidentPageId {
        self.page
    }
}

/// backing 已进入 authority、content 尚未提交的 linear token。
#[must_use = "a materializing resident page must consume content or be aborted"]
pub(crate) struct MaterializingResidentPage {
    page_slot: usize,
    generation: u32,
    identity: BootResidentPageIdentity,
    page: vm::ResidentPageId,
    resolved: vm::ResolvedResidentPage,
    backing_operation: u64,
}

impl MaterializingResidentPage {
    pub(crate) const fn page(&self) -> vm::ResidentPageId {
        self.page
    }

    pub(crate) const fn resolved(&self) -> vm::ResolvedResidentPage {
        self.resolved
    }

    pub(crate) const fn backing_operation(&self) -> u64 {
        self.backing_operation
    }
}

/// content receipt 已验证且独占 Materializing slot 后的不可失败提交计划。
#[must_use = "prepared resident content must be committed or aborted"]
pub(crate) struct PreparedResidentContent {
    page_slot: usize,
    generation: u32,
    identity: BootResidentPageIdentity,
    page: vm::ResidentPageId,
    backing_operation: u64,
    content_operation: u64,
    content_digest: [u8; 32],
    source: ResidentPageSource,
    seal_epoch: u64,
}

/// exact scrub receipt 已消费后的 Materializing backing 回收计划。
#[must_use = "prepared materializing abort must be committed"]
pub(crate) struct PreparedMaterializingAbort {
    page_slot: usize,
    generation: u32,
    identity: BootResidentPageIdentity,
    page: vm::ResidentPageId,
    backing_operation: u64,
    next_generation: Option<u32>,
}

/// content 提交后的 compact live fact；它不拥有 resident slot，只供 materializer journal/
/// handoff digest 绑定 exact live identity。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootResidentPageFact {
    identity: BootResidentPageIdentity,
    page: vm::ResolvedResidentPage,
    backing_operation: u64,
    content_operation: u64,
    content_digest: [u8; 32],
    source: ResidentPageSource,
    seal_epoch: u64,
}

impl BootResidentPageFact {
    pub(crate) const fn identity(self) -> BootResidentPageIdentity {
        self.identity
    }

    pub(crate) const fn page(self) -> vm::ResolvedResidentPage {
        self.page
    }

    pub(crate) const fn source(self) -> ResidentPageSource {
        self.source
    }

    pub(crate) const fn backing_operation(self) -> u64 {
        self.backing_operation
    }

    pub(crate) const fn content_operation(self) -> u64 {
        self.content_operation
    }

    pub(crate) const fn content_digest(self) -> [u8; 32] {
        self.content_digest
    }

    pub(crate) const fn seal_epoch(self) -> u64 {
        self.seal_epoch
    }
}

/// `prepare_fault_install` 生成的线性 page-authority 计划。字段私有；调用方
/// 只能把它与同一 fault gate 的 charge/PTE plan 一起提交或丢弃。
pub struct PreparedResidentInstall {
    page_slot: usize,
    generation: u32,
    authorization_epoch: u32,
    claims: ResidentPageClaims,
    attachment_index: usize,
    attachment: ResidentAttachment,
    resolved: vm::ResolvedResidentPage,
    requires_zero: bool,
}

impl PreparedResidentInstall {
    pub const fn resolved(&self) -> vm::ResolvedResidentPage {
        self.resolved
    }

    pub const fn requires_zero(&self) -> bool {
        self.requires_zero
    }
}

/// exact attachment release 的不可失败提交计划。
#[must_use = "a prepared resident release must be committed or discarded before mutation"]
pub struct PreparedResidentRelease {
    page_slot: usize,
    generation: u32,
    attachment_index: usize,
    attachment: ResidentAttachment,
}

/// MM-backed Buffer publication 对一页 resident attachment 的线性计划。
/// prepare 只占住 page-authority mutation 位，不改变任何 attachment；outer gate
/// 完成 owner PTE restriction/unmap 后才能 commit，并必须在 provider PTE 的 V 位
/// 发布以前完成。token 不可复制，不能跨 mutation gate 保存。
#[must_use = "prepared bulk resident custody must commit or abort before PTE publication"]
pub(crate) struct PreparedResidentBulkPublication {
    page_slot: usize,
    generation: u32,
    authorization_epoch: u32,
    claims: ResidentPageClaims,
    resolved: vm::ResolvedResidentPage,
    owner_attachment_index: usize,
    provider_attachment_index: usize,
    owner_attachment: ResidentAttachment,
    provider_attachment: ResidentAttachment,
    mode: PageShareMode,
}

impl PreparedResidentBulkPublication {
    pub(crate) const fn resolved(&self) -> vm::ResolvedResidentPage {
        self.resolved
    }
}

/// provider PTE closure 后，把 resident attachment 精确恢复给 owner 的线性计划。
/// prepare 不改变 attachment；commit 必须先于 owner PTE 重新发布。
#[must_use = "prepared bulk resident return must commit or abort before owner PTE restoration"]
pub(crate) struct PreparedResidentBulkReturn {
    page_slot: usize,
    generation: u32,
    authorization_epoch: u32,
    claims: ResidentPageClaims,
    resolved: vm::ResolvedResidentPage,
    owner_attachment_index: usize,
    provider_attachment_index: usize,
    owner_attachment: ResidentAttachment,
    provider_attachment: ResidentAttachment,
    mode: PageShareMode,
}

impl PreparedResidentBulkReturn {
    pub(crate) const fn resolved(&self) -> vm::ResolvedResidentPage {
        self.resolved
    }
}

impl PreparedResidentRelease {
    pub(crate) fn page(&self) -> vm::ResidentPageId {
        vm::ResidentPageId::new(self.page_slot as u32, self.generation)
            .expect("prepared resident release generation is non-zero")
    }

    pub(crate) const fn address_space(&self) -> AddressSpaceId {
        self.attachment.address_space
    }

    pub(crate) const fn gva(&self) -> u64 {
        self.attachment.gva
    }
}

/// exact scrub receipt 已验证后的不可失败回收计划。
pub struct PreparedResidentRecycle {
    page_slot: usize,
    generation: u32,
    page: vm::ResidentPageId,
    backing_operation: u64,
    teardown_key: Option<ResidentTeardownKey>,
    next_generation: Option<u32>,
}

#[must_use = "a prepared resident detach must commit exactly once under the same outer gate"]
pub(crate) struct PreparedResidentDetach<const ATTACHMENTS: usize> {
    page_slot: usize,
    fact: ResidentDetachFact<ATTACHMENTS>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResidentDetachOutcome<const ATTACHMENTS: usize> {
    RequiresScrub(ResidentDetachFact<ATTACHMENTS>),
    RetainedSharedCandidate(ResidentDetachFact<ATTACHMENTS>),
}

#[derive(Clone, Copy)]
struct PreparedResidentDmaPage {
    page_slot: usize,
    generation: u32,
    resolved: vm::ResolvedResidentPage,
    backing_operation: u64,
    hivebase_workspace: WorkspaceResourceIdentity,
}

/// ResidentPage authority 对一个 exact page set 的线性 pin reservation。
/// token 不可 Copy/Clone；上层只能在 HiveBase backing pin 发布前 abort，或在
/// exact grant 验证后 commit。
pub(crate) struct PreparedResidentDmaPin {
    pin: DmaPinId,
    page_count: usize,
    pages: [Option<PreparedResidentDmaPage>; MAX_RESIDENT_DMA_PIN_PAGES],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResidentDmaBackingFact {
    pub(crate) page: vm::ResolvedResidentPage,
    pub(crate) backing_operation: u64,
    pub(crate) hivebase_workspace: WorkspaceResourceIdentity,
}

impl PreparedResidentDmaPin {
    pub(crate) const fn page_count(&self) -> usize {
        self.page_count
    }

    pub(crate) fn backing_fact(&self, index: usize) -> Option<ResidentDmaBackingFact> {
        self.pages.get(index).and_then(|page| {
            page.map(|page| ResidentDmaBackingFact {
                page: page.resolved,
                backing_operation: page.backing_operation,
                hivebase_workspace: page.hivebase_workspace,
            })
        })
    }
}

pub(crate) struct PreparedResidentDmaUnpin {
    pin: DmaPinId,
    page_count: usize,
    pages: [Option<PreparedResidentDmaPage>; MAX_RESIDENT_DMA_PIN_PAGES],
}

/// kernel 内唯一 resident page authority。它把 HiveBase backing receipt 转成
/// generational page identity，MAC-seal 每次 install authorization，并保存 exact
/// lifecycle attachments。它不决定 MemoryObject、GVA、权限或 commitment；这些
/// 仍由 SYSTEM MM/KernelMappingView/charge gate 决定。
pub struct ResidentPageAuthority<const PAGES: usize, const ATTACHMENTS: usize> {
    key: ResidentCapabilityKey,
    pages: [ResidentPageSlot<ATTACHMENTS>; PAGES],
}

pub type ProductionResidentPageAuthority =
    ResidentPageAuthority<PRODUCTION_RESIDENT_PAGES, PRODUCTION_RESIDENT_ATTACHMENTS_PER_PAGE>;

impl<const PAGES: usize, const ATTACHMENTS: usize> ResidentPageAuthority<PAGES, ATTACHMENTS> {
    pub const fn new(key: ResidentCapabilityKey) -> Self {
        Self {
            key,
            pages: [ResidentPageSlot::vacant(); PAGES],
        }
    }

    /// Construct the large resident arena directly in its final static storage. The caller must
    /// publish no reference until this returns; every slot begins at generation one and no
    /// synthetic backing or attachment is created.
    pub(crate) fn init_in_place(out: &mut MaybeUninit<Self>, key: ResidentCapabilityKey) {
        let this = out.as_mut_ptr();
        // SAFETY: `out` is unpublished and uninitialized. Every field is written exactly once,
        // and no reference to `Self` is formed before the complete slot loop finishes.
        unsafe {
            core::ptr::addr_of_mut!((*this).key).write(key);
            let pages =
                core::ptr::addr_of_mut!((*this).pages).cast::<ResidentPageSlot<ATTACHMENTS>>();
            for index in 0..PAGES {
                pages.add(index).write(ResidentPageSlot::vacant());
            }
        }
    }

    /// 在唯一 resident arena 中占住专用 boot transport identity。该 token 的类型
    /// 阻止调用者把 transport backing 送入 ordinary MemoryObject materialization。
    pub(crate) fn reserve_boot_transport_page(
        &mut self,
        identity: BootTransportPageIdentity,
    ) -> Result<PreparedBootTransportSlot, KernelStatus> {
        if self.pages.iter().any(|slot| match slot {
            ResidentPageSlot::TransportReserved {
                identity: existing, ..
            }
            | ResidentPageSlot::TransportMaterializing {
                identity: existing, ..
            }
            | ResidentPageSlot::TransportLive {
                identity: existing, ..
            } => *existing == identity,
            _ => false,
        }) {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let Some(page_slot) = self
            .pages
            .iter()
            .position(|slot| matches!(slot, ResidentPageSlot::Vacant { .. }))
        else {
            return Err(KernelStatus::ResourceExhausted);
        };
        let generation = match self.pages[page_slot] {
            ResidentPageSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected transport resident slot must be vacant"),
        };
        let page = vm::ResidentPageId::new(page_slot as u32, generation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        self.pages[page_slot] = ResidentPageSlot::TransportReserved {
            generation,
            identity,
        };
        Ok(PreparedBootTransportSlot {
            page_slot,
            generation,
            identity,
            page,
        })
    }

    pub(crate) fn abort_reserved_boot_transport_page(
        &mut self,
        reserved: PreparedBootTransportSlot,
    ) {
        let ResidentPageSlot::TransportReserved {
            generation,
            identity,
        } = self.pages[reserved.page_slot]
        else {
            unreachable!("transport reservation token must own its exact slot")
        };
        assert_eq!(generation, reserved.generation);
        assert_eq!(identity, reserved.identity);
        self.pages[reserved.page_slot] = ResidentPageSlot::Vacant {
            next_generation: generation,
        };
    }

    pub(crate) fn preflight_boot_transport_backing(
        &self,
        reserved: &PreparedBootTransportSlot,
        receipt: &BootTransportBackingReceipt,
    ) -> Result<(), KernelStatus> {
        let Some(ResidentPageSlot::TransportReserved {
            generation,
            identity,
        }) = self.pages.get(reserved.page_slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != reserved.generation
            || *identity != reserved.identity
            || receipt.identity != reserved.identity
            || receipt.page != reserved.page
            || receipt.operation == 0
            || vm::ResolvedResidentPage::new(reserved.page, receipt.gpa).is_none()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if self.pages.iter().any(|slot| {
            matches!(
                slot,
                ResidentPageSlot::Materializing { resolved, .. }
                    | ResidentPageSlot::Live { resolved, .. }
                    | ResidentPageSlot::TransportMaterializing { resolved, .. }
                    | ResidentPageSlot::TransportLive { resolved, .. }
                    if resolved.gpa_for_authority() == receipt.gpa
            )
        }) {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
    }

    pub(crate) fn commit_boot_transport_backing(
        &mut self,
        reserved: PreparedBootTransportSlot,
        receipt: BootTransportBackingReceipt,
    ) -> MaterializingBootTransportPage {
        assert!(self
            .preflight_boot_transport_backing(&reserved, &receipt)
            .is_ok());
        let resolved = vm::ResolvedResidentPage::new(reserved.page, receipt.gpa)
            .expect("transport backing preflight fixed an aligned physical address");
        self.pages[reserved.page_slot] = ResidentPageSlot::TransportMaterializing {
            generation: reserved.generation,
            identity: reserved.identity,
            resolved,
            backing_operation: receipt.operation,
            content_prepared: false,
        };
        MaterializingBootTransportPage {
            page_slot: reserved.page_slot,
            generation: reserved.generation,
            identity: reserved.identity,
            page: reserved.page,
            resolved,
            backing_operation: receipt.operation,
        }
    }

    /// A transport backing that never reached Live still owns a guest-physical write window.
    /// It may therefore return to Vacant only after an exact HiveBase scrub receipt advances the
    /// resident generation; it can never be downgraded to the original Reserved token.
    pub(crate) fn prepare_abort_boot_transport_materializing(
        &self,
        materializing: &MaterializingBootTransportPage,
        scrubbed: &ScrubbedResidentReceipt,
    ) -> Result<PreparedBootTransportMaterializingAbort, KernelStatus> {
        let Some(ResidentPageSlot::TransportMaterializing {
            generation,
            identity,
            resolved,
            backing_operation,
            content_prepared,
        }) = self.pages.get(materializing.page_slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != materializing.generation
            || *identity != materializing.identity
            || *resolved != materializing.resolved
            || *backing_operation != materializing.backing_operation
            || *content_prepared
            || scrubbed.page != materializing.page
            || scrubbed.backing_operation != *backing_operation
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedBootTransportMaterializingAbort {
            page_slot: materializing.page_slot,
            generation: materializing.generation,
            identity: materializing.identity,
            page: materializing.page,
            backing_operation: materializing.backing_operation,
            next_generation: generation.checked_add(1),
        })
    }

    pub(crate) fn commit_abort_boot_transport_materializing(
        &mut self,
        materializing: MaterializingBootTransportPage,
        prepared: PreparedBootTransportMaterializingAbort,
        scrubbed: ScrubbedResidentReceipt,
    ) {
        assert_eq!(prepared.page_slot, materializing.page_slot);
        assert_eq!(prepared.generation, materializing.generation);
        assert_eq!(prepared.identity, materializing.identity);
        assert_eq!(prepared.page, materializing.page);
        assert_eq!(prepared.backing_operation, materializing.backing_operation);
        assert_eq!(scrubbed.page, prepared.page);
        assert_eq!(scrubbed.backing_operation, prepared.backing_operation);
        let ResidentPageSlot::TransportMaterializing {
            generation,
            identity,
            resolved,
            backing_operation,
            content_prepared,
        } = self.pages[materializing.page_slot]
        else {
            unreachable!("transport abort token must own TransportMaterializing state")
        };
        assert_eq!(generation, materializing.generation);
        assert_eq!(identity, materializing.identity);
        assert_eq!(resolved, materializing.resolved);
        assert_eq!(backing_operation, materializing.backing_operation);
        assert!(!content_prepared);
        self.pages[materializing.page_slot] = match prepared.next_generation {
            Some(next_generation) => ResidentPageSlot::Vacant { next_generation },
            None => ResidentPageSlot::Retired,
        };
    }

    pub(crate) fn prepare_boot_transport_content(
        &mut self,
        materializing: &MaterializingBootTransportPage,
        receipt: BootTransportContentReceipt,
    ) -> Result<PreparedBootTransportContent, KernelStatus> {
        let Some(ResidentPageSlot::TransportMaterializing {
            generation,
            identity,
            resolved,
            backing_operation,
            content_prepared,
        }) = self.pages.get_mut(materializing.page_slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != materializing.generation
            || *identity != materializing.identity
            || *resolved != materializing.resolved
            || *backing_operation != materializing.backing_operation
            || receipt.identity != *identity
            || receipt.page != materializing.page
            || receipt.backing_operation != *backing_operation
            || receipt.content_operation == 0
            || digest_is_zero_const(&receipt.page_digest)
            || receipt.seal_epoch == 0
            || *content_prepared
        {
            return Err(KernelStatus::OperationDenied);
        }
        *content_prepared = true;
        Ok(PreparedBootTransportContent {
            page_slot: materializing.page_slot,
            generation: materializing.generation,
            identity: materializing.identity,
            page: materializing.page,
            backing_operation: materializing.backing_operation,
            content_operation: receipt.content_operation,
            page_digest: receipt.page_digest,
            seal_epoch: receipt.seal_epoch,
        })
    }

    pub(crate) fn abort_boot_transport_content(&mut self, prepared: PreparedBootTransportContent) {
        let ResidentPageSlot::TransportMaterializing {
            generation,
            identity,
            resolved,
            backing_operation,
            content_prepared,
        } = &mut self.pages[prepared.page_slot]
        else {
            unreachable!("prepared transport content must retain materializing slot")
        };
        assert_eq!(*generation, prepared.generation);
        assert_eq!(*identity, prepared.identity);
        assert_eq!(resolved.resident_id(), prepared.page);
        assert_eq!(*backing_operation, prepared.backing_operation);
        assert!(*content_prepared);
        *content_prepared = false;
    }

    pub(crate) fn commit_boot_transport_content_attached(
        &mut self,
        materializing: MaterializingBootTransportPage,
        prepared: PreparedBootTransportContent,
        address_space: AddressSpaceId,
        gva: u64,
        binding_digest: [u8; 32],
    ) -> BootTransportPageFact {
        assert_eq!(prepared.page_slot, materializing.page_slot);
        assert_eq!(prepared.generation, materializing.generation);
        assert_eq!(prepared.identity, materializing.identity);
        assert_eq!(prepared.page, materializing.page);
        assert_eq!(prepared.backing_operation, materializing.backing_operation);
        assert_eq!(prepared.identity.address_space, address_space);
        assert_eq!(prepared.identity.binding_digest, binding_digest);
        assert_eq!(gva & (vm::PAGE_SIZE - 1), 0);
        let ResidentPageSlot::TransportMaterializing {
            generation,
            identity,
            resolved,
            backing_operation,
            content_prepared,
        } = self.pages[prepared.page_slot]
        else {
            unreachable!("transport content commit must own materializing state")
        };
        assert!(content_prepared);
        self.pages[prepared.page_slot] = ResidentPageSlot::TransportLive {
            generation,
            identity,
            resolved,
            backing_operation,
            content_operation: prepared.content_operation,
            page_digest: prepared.page_digest,
            seal_epoch: prepared.seal_epoch,
            install_prepared: false,
            attachment: Some(BootTransportAttachment {
                address_space,
                gva,
                binding_digest,
            }),
        };
        BootTransportPageFact {
            identity,
            page: resolved,
            backing_operation,
            content_operation: prepared.content_operation,
            page_digest: prepared.page_digest,
            seal_epoch: prepared.seal_epoch,
        }
    }

    pub(crate) fn prepare_boot_transport_retire(
        &self,
        fact: BootTransportPageFact,
        address_space: AddressSpaceId,
        gva: u64,
        binding_digest: [u8; 32],
    ) -> Result<PreparedBootTransportRetire, KernelStatus> {
        let page = fact.page.resident_id();
        let page_slot = page.slot_for_authority() as usize;
        let Some(ResidentPageSlot::TransportLive {
            generation,
            identity,
            resolved,
            backing_operation,
            content_operation,
            page_digest,
            seal_epoch,
            install_prepared,
            attachment,
        }) = self.pages.get(page_slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        let expected_attachment = BootTransportAttachment {
            address_space,
            gva,
            binding_digest,
        };
        if *generation != page.generation_for_authority()
            || *identity != fact.identity
            || *resolved != fact.page
            || *backing_operation != fact.backing_operation
            || *content_operation != fact.content_operation
            || *page_digest != fact.page_digest
            || *seal_epoch != fact.seal_epoch
            || *install_prepared
            || *attachment != Some(expected_attachment)
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedBootTransportRetire {
            page_slot,
            generation: *generation,
            page,
            backing_operation: *backing_operation,
            attachment: expected_attachment,
            next_generation: generation.checked_add(1),
        })
    }

    /// PTE closure 与 HiveBase scrub 都完成后的 effect-free recycle gate。两份
    /// move-only fact 必须仍指向 prepare 时固定的 exact backing/attachment。
    pub(crate) fn preflight_boot_transport_recycle(
        &self,
        prepared: &PreparedBootTransportRetire,
        closed: &BootImportWindowPageClosedFact,
        scrubbed: &ScrubbedResidentReceipt,
    ) -> Result<(), KernelStatus> {
        let Some(ResidentPageSlot::TransportLive {
            generation,
            backing_operation,
            install_prepared,
            attachment,
            ..
        }) = self.pages.get(prepared.page_slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != prepared.generation
            || *backing_operation != prepared.backing_operation
            || *install_prepared
            || *attachment != Some(prepared.attachment)
            || closed.page() != prepared.page
            || closed.address_space() != prepared.attachment.address_space
            || closed.gva() != prepared.attachment.gva
            || scrubbed.page != prepared.page
            || scrubbed.backing_operation != prepared.backing_operation
        {
            return Err(KernelStatus::OperationDenied);
        }
        if let Some(projection) = closed.projection() {
            if projection.gva > closed.gva()
                || !projection
                    .mapped_bytes()
                    .and_then(|bytes| projection.gva.checked_add(bytes))
                    .is_some_and(|end| closed.gva() < end)
            {
                return Err(KernelStatus::OperationDenied);
            }
        }
        Ok(())
    }

    /// 调用前 exact PTE 必须已 clear 并完成 fence。token 与 scrub receipt 一次消费，
    /// 因而不存在 detached-but-unscrubbed 的可冒充 Vacant 状态。
    pub(crate) fn commit_boot_transport_retire(
        &mut self,
        prepared: PreparedBootTransportRetire,
        closed: BootImportWindowPageClosedFact,
        scrubbed: ScrubbedResidentReceipt,
    ) {
        assert!(self
            .preflight_boot_transport_recycle(&prepared, &closed, &scrubbed)
            .is_ok());
        let ResidentPageSlot::TransportLive {
            generation,
            backing_operation,
            install_prepared,
            attachment,
            ..
        } = self.pages[prepared.page_slot]
        else {
            unreachable!("transport retire preflight fixed live transport page")
        };
        assert_eq!(generation, prepared.generation);
        assert_eq!(backing_operation, prepared.backing_operation);
        assert!(!install_prepared);
        assert_eq!(attachment, Some(prepared.attachment));
        self.pages[prepared.page_slot] = match prepared.next_generation {
            Some(next_generation) => ResidentPageSlot::Vacant { next_generation },
            None => ResidentPageSlot::Retired,
        };
    }

    /// BootGeneration 全代 capacity 阶段占住一个真实 resident slot。它只铸 exact
    /// ResidentPageId，不接收 backing、不产生 install handle。
    pub(crate) fn reserve_boot_page(
        &mut self,
        identity: BootResidentPageIdentity,
    ) -> Result<PreparedResidentSlot, KernelStatus> {
        if self.pages.iter().any(|slot| match slot {
            ResidentPageSlot::Reserved {
                identity: existing, ..
            }
            | ResidentPageSlot::Materializing {
                identity: existing, ..
            } => *existing == identity,
            ResidentPageSlot::Live {
                boot_identity: Some(existing),
                ..
            } => *existing == identity,
            _ => false,
        }) {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let Some(page_slot) = self
            .pages
            .iter()
            .position(|slot| matches!(slot, ResidentPageSlot::Vacant { .. }))
        else {
            return Err(KernelStatus::ResourceExhausted);
        };
        let generation = match self.pages[page_slot] {
            ResidentPageSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected boot resident slot must be vacant"),
        };
        let page = vm::ResidentPageId::new(page_slot as u32, generation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        self.pages[page_slot] = ResidentPageSlot::Reserved {
            generation,
            identity,
        };
        Ok(PreparedResidentSlot {
            page_slot,
            generation,
            identity,
            page,
        })
    }

    /// backing 尚未产生时撤销 exact resident capacity。ResidentPageId 从未离开
    /// materializer/VM prepared token，因此可以把同一 generation 原样还给 Vacant。
    pub(crate) fn abort_reserved_boot_page(&mut self, reserved: PreparedResidentSlot) {
        let ResidentPageSlot::Reserved {
            generation,
            identity,
        } = self.pages[reserved.page_slot]
        else {
            unreachable!("boot resident reservation token must own a Reserved slot")
        };
        assert_eq!(generation, reserved.generation);
        assert_eq!(identity, reserved.identity);
        assert_eq!(reserved.page.generation_for_authority(), generation);
        self.pages[reserved.page_slot] = ResidentPageSlot::Vacant {
            next_generation: generation,
        };
    }

    /// effect-free 验证 backing receipt 与最终 claims/content policy。调用方必须在同一
    /// outer mutation gate 中紧接着调用 `commit_reserved_boot_backing`，或保留 token abort。
    pub(crate) fn preflight_reserved_boot_backing(
        &self,
        reserved: &PreparedResidentSlot,
        receipt: &BootResidentBackingReceipt,
        claims: BootResidentClaims,
        policy: BootResidentContentPolicy,
    ) -> Result<(), KernelStatus> {
        let Some(ResidentPageSlot::Reserved {
            generation,
            identity,
        }) = self.pages.get(reserved.page_slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != reserved.generation
            || *identity != reserved.identity
            || receipt.identity != reserved.identity
            || receipt.page != reserved.page
            || receipt.workspace != claims.workspace
            || claims.object.generation == 0
            || claims.security_scope.raw() == 0
            || receipt.operation == 0
            || !boot_content_policy_matches_claims(policy, claims)
            || vm::ResolvedResidentPage::new(reserved.page, receipt.gpa).is_none()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if self.pages.iter().any(|slot| {
            matches!(
                slot,
                ResidentPageSlot::Materializing { resolved, .. }
                    | ResidentPageSlot::Live { resolved, .. }
                    | ResidentPageSlot::TransportMaterializing { resolved, .. }
                    | ResidentPageSlot::TransportLive { resolved, .. }
                    if resolved.gpa_for_authority() == receipt.gpa
            )
        }) {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
    }

    /// backing prepare 的不可失败半段：Reserved -> Materializing。receipt 被消费，
    /// 但尚不产生 Live source/authorization handle。
    pub(crate) fn commit_reserved_boot_backing(
        &mut self,
        reserved: PreparedResidentSlot,
        receipt: BootResidentBackingReceipt,
        claims: BootResidentClaims,
        policy: BootResidentContentPolicy,
    ) -> MaterializingResidentPage {
        assert!(self
            .preflight_reserved_boot_backing(&reserved, &receipt, claims, policy)
            .is_ok());
        let resolved = vm::ResolvedResidentPage::new(reserved.page, receipt.gpa)
            .expect("preflight fixed a representable resident guest-physical address");
        self.pages[reserved.page_slot] = ResidentPageSlot::Materializing {
            generation: reserved.generation,
            identity: reserved.identity,
            claims,
            policy,
            resolved,
            backing_operation: receipt.operation,
            hivebase_workspace: receipt.hivebase_workspace,
            content_prepared: false,
        };
        MaterializingResidentPage {
            page_slot: reserved.page_slot,
            generation: reserved.generation,
            identity: reserved.identity,
            page: reserved.page,
            resolved,
            backing_operation: receipt.operation,
        }
    }

    /// content gateway receipt 的唯一验证/占用点。失败不改变 Materializing slot；成功只把
    /// content_prepared 置位，最终 Live publication 仍由单独 commit 消费。
    pub(crate) fn prepare_boot_content(
        &mut self,
        materializing: &MaterializingResidentPage,
        receipt: ResidentContentReceipt,
    ) -> Result<PreparedResidentContent, KernelStatus> {
        let Some(ResidentPageSlot::Materializing {
            generation,
            identity,
            claims,
            policy,
            resolved,
            backing_operation,
            content_prepared,
            ..
        }) = self.pages.get_mut(materializing.page_slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != materializing.generation
            || *identity != materializing.identity
            || *resolved != materializing.resolved
            || *backing_operation != materializing.backing_operation
            || receipt.identity != *identity
            || receipt.page != materializing.page
            || receipt.backing_operation != *backing_operation
            || receipt.object != claims.object
            || receipt.object_page_index != claims.object_page_index
            || receipt.policy != *policy
            || *content_prepared
        {
            return Err(KernelStatus::OperationDenied);
        }
        let (source, seal_epoch) = match (receipt.result, *policy) {
            (
                ResidentContentResult::OwnedInitialized,
                BootResidentContentPolicy::ZeroPrivate
                | BootResidentContentPolicy::CopyPrivate { .. },
            ) => (ResidentPageSource::OwnedInitialized, 0),
            (
                ResidentContentResult::VerifiedImmutable { seal_epoch },
                BootResidentContentPolicy::CopySealed { .. },
            ) if seal_epoch != 0 => (ResidentPageSource::VerifiedImmutable, seal_epoch),
            _ => return Err(KernelStatus::OperationDenied),
        };
        *content_prepared = true;
        Ok(PreparedResidentContent {
            page_slot: materializing.page_slot,
            generation: materializing.generation,
            identity: materializing.identity,
            page: materializing.page,
            backing_operation: materializing.backing_operation,
            content_operation: receipt.content_operation,
            content_digest: receipt.content_digest,
            source,
            seal_epoch,
        })
    }

    pub(crate) fn abort_boot_content(&mut self, prepared: PreparedResidentContent) {
        let ResidentPageSlot::Materializing {
            generation,
            identity,
            resolved,
            backing_operation,
            content_prepared,
            ..
        } = &mut self.pages[prepared.page_slot]
        else {
            unreachable!("prepared content must own a Materializing resident slot")
        };
        assert_eq!(*generation, prepared.generation);
        assert_eq!(*identity, prepared.identity);
        assert_eq!(resolved.resident_id(), prepared.page);
        assert_eq!(*backing_operation, prepared.backing_operation);
        assert!(*content_prepared);
        *content_prepared = false;
    }

    /// Materializing -> Live 的不可失败提交。只有这里可以根据 typed receipt 固定最终
    /// ResidentPageSource 并铸造后续 install authorization 所需的 live state。
    pub(crate) fn commit_boot_content(
        &mut self,
        materializing: MaterializingResidentPage,
        prepared: PreparedResidentContent,
    ) -> BootResidentPageFact {
        assert_eq!(prepared.page_slot, materializing.page_slot);
        assert_eq!(prepared.generation, materializing.generation);
        assert_eq!(prepared.identity, materializing.identity);
        assert_eq!(prepared.page, materializing.page);
        assert_eq!(prepared.backing_operation, materializing.backing_operation);
        let ResidentPageSlot::Materializing {
            generation,
            identity,
            claims,
            policy: _,
            resolved,
            backing_operation,
            hivebase_workspace,
            content_prepared,
        } = self.pages[prepared.page_slot]
        else {
            unreachable!("prepared content commit must own Materializing state")
        };
        assert_eq!(generation, prepared.generation);
        assert_eq!(identity, prepared.identity);
        assert_eq!(resolved, materializing.resolved);
        assert_eq!(backing_operation, prepared.backing_operation);
        assert!(content_prepared);
        let live_claims = ResidentPageClaims {
            object: claims.object,
            object_page_index: claims.object_page_index,
            share: claims.share,
            security_class: claims.security_class,
            security_scope: claims.security_scope,
            workspace: claims.workspace,
            source: prepared.source,
        };
        self.pages[prepared.page_slot] = ResidentPageSlot::Live {
            generation,
            authorization_epoch: 1,
            claims: live_claims,
            resolved,
            backing_operation,
            hivebase_workspace,
            boot_identity: Some(identity),
            content_operation: prepared.content_operation,
            content_digest: prepared.content_digest,
            seal_epoch: prepared.seal_epoch,
            install_prepared: false,
            dma_pin_prepared: None,
            dma_pin: None,
            bulk_custody: None,
            private_owner: None,
            attachments: [None; ATTACHMENTS],
        };
        BootResidentPageFact {
            identity,
            page: resolved,
            backing_operation,
            content_operation: prepared.content_operation,
            content_digest: prepared.content_digest,
            source: prepared.source,
            seal_epoch: prepared.seal_epoch,
        }
    }

    /// content 未提交时只有 exact scrub receipt 才能回收 Materializing backing。由于
    /// guest-physical write window 已经存在，回收必须推进 page generation，不能退回原
    /// Reserved identity。
    pub(crate) fn prepare_abort_materializing(
        &self,
        materializing: &MaterializingResidentPage,
        scrubbed: &ScrubbedResidentReceipt,
    ) -> Result<PreparedMaterializingAbort, KernelStatus> {
        let Some(ResidentPageSlot::Materializing {
            generation,
            identity,
            resolved,
            backing_operation,
            content_prepared,
            ..
        }) = self.pages.get(materializing.page_slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != materializing.generation
            || *identity != materializing.identity
            || *resolved != materializing.resolved
            || *backing_operation != materializing.backing_operation
            || *content_prepared
            || scrubbed.page != materializing.page
            || scrubbed.backing_operation != *backing_operation
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedMaterializingAbort {
            page_slot: materializing.page_slot,
            generation: materializing.generation,
            identity: materializing.identity,
            page: materializing.page,
            backing_operation: materializing.backing_operation,
            next_generation: generation.checked_add(1),
        })
    }

    pub(crate) fn commit_abort_materializing(
        &mut self,
        materializing: MaterializingResidentPage,
        prepared: PreparedMaterializingAbort,
        scrubbed: ScrubbedResidentReceipt,
    ) {
        assert_eq!(prepared.page_slot, materializing.page_slot);
        assert_eq!(prepared.generation, materializing.generation);
        assert_eq!(prepared.identity, materializing.identity);
        assert_eq!(prepared.page, materializing.page);
        assert_eq!(prepared.backing_operation, materializing.backing_operation);
        assert_eq!(scrubbed.page, prepared.page);
        assert_eq!(scrubbed.backing_operation, prepared.backing_operation);
        let ResidentPageSlot::Materializing {
            generation,
            identity,
            resolved,
            backing_operation,
            content_prepared,
            ..
        } = self.pages[materializing.page_slot]
        else {
            unreachable!("materializing abort token must own Materializing state")
        };
        assert_eq!(generation, materializing.generation);
        assert_eq!(identity, materializing.identity);
        assert_eq!(resolved, materializing.resolved);
        assert_eq!(backing_operation, materializing.backing_operation);
        assert!(!content_prepared);
        self.pages[materializing.page_slot] = match prepared.next_generation {
            Some(next_generation) => ResidentPageSlot::Vacant { next_generation },
            None => ResidentPageSlot::Retired,
        };
    }

    /// gateway receipt + MM 已决定的对象绑定全部验证后一次发布 page slot。
    /// 失败不消费槽；同一 live backing address 不能获得第二个 resident identity。
    pub fn register_backing(
        &mut self,
        receipt: ResidentBackingReceipt,
        object: MemoryObjectId,
        object_page_index: u64,
        share: PageShareMode,
        security_class: MemorySecurityClass,
        security_scope: SecurityScopeId,
    ) -> Result<(vm::ResolvedResidentPage, ResidentPageHandle), KernelStatus> {
        if object.generation == 0 || security_scope.raw() == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if receipt.source == ResidentPageSource::FreshExclusiveUninitialized
            && share != PageShareMode::Private
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if security_class == MemorySecurityClass::SystemSecret && share != PageShareMode::Private {
            return Err(KernelStatus::OperationDenied);
        }
        if security_class == MemorySecurityClass::SystemSecret
            && receipt.source == ResidentPageSource::VerifiedImmutable
        {
            return Err(KernelStatus::OperationDenied);
        }
        if self.pages.iter().any(|slot| {
            matches!(
                slot,
                ResidentPageSlot::Materializing { resolved, .. }
                    | ResidentPageSlot::Live { resolved, .. }
                    | ResidentPageSlot::TransportMaterializing { resolved, .. }
                    | ResidentPageSlot::TransportLive { resolved, .. }
                    if resolved.gpa_for_authority() == receipt.gpa
            )
        }) {
            return Err(KernelStatus::OperationDenied);
        }
        let Some(page_slot) = self
            .pages
            .iter()
            .position(|slot| matches!(slot, ResidentPageSlot::Vacant { .. }))
        else {
            return Err(KernelStatus::ResourceExhausted);
        };
        let generation = match self.pages[page_slot] {
            ResidentPageSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected resident page slot must be vacant"),
        };
        let page = vm::ResidentPageId::new(page_slot as u32, generation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let resolved = vm::ResolvedResidentPage::new(page, receipt.gpa)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let claims = ResidentPageClaims {
            object,
            object_page_index,
            share,
            security_class,
            security_scope,
            workspace: receipt.workspace,
            source: receipt.source,
        };
        self.pages[page_slot] = ResidentPageSlot::Live {
            generation,
            authorization_epoch: 1,
            claims,
            resolved,
            backing_operation: receipt.operation,
            hivebase_workspace: receipt.hivebase_workspace,
            boot_identity: None,
            content_operation: 0,
            content_digest: [0; 32],
            seal_epoch: 0,
            install_prepared: false,
            dma_pin_prepared: None,
            dma_pin: None,
            bulk_custody: None,
            private_owner: None,
            attachments: [None; ATTACHMENTS],
        };
        let handle = self.authorize_install(page)?;
        Ok((resolved, handle))
    }

    /// 为 live page 的当前 claims 铸造一次 install authorization。成功 install
    /// 推进 authorization epoch，因此旧 handle 不能跨 fault 重放。
    pub fn authorize_install(
        &self,
        page: vm::ResidentPageId,
    ) -> Result<ResidentPageHandle, KernelStatus> {
        let slot = page.slot_for_authority() as usize;
        let Some(ResidentPageSlot::Live {
            generation,
            authorization_epoch,
            claims,
            install_prepared,
            bulk_custody,
            ..
        }) = self.pages.get(slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != page.generation_for_authority()
            || *authorization_epoch == u32::MAX
            || *install_prepared
            || bulk_custody.is_some()
        {
            return Err(KernelStatus::StaleHandle);
        }
        ResidentPageHandle::from_authority(
            slot as u32,
            *generation,
            *authorization_epoch,
            resident_page_integrity_tag(
                self.key,
                slot as u32,
                *generation,
                *authorization_epoch,
                *claims,
            ),
        )
        .ok_or(KernelStatus::ResourceExhausted)
    }

    /// install preflight 在 page authority 内原子占用当前 authorization epoch。
    /// 调用方应先完成所有其他可失败 preflight，再调用此方法；之后只能执行
    /// `commit_fault_install` 或 `abort_fault_install`，不能丢弃 token。
    pub fn prepare_fault_install(
        &mut self,
        request: &FaultInstallRequest,
    ) -> Result<PreparedResidentInstall, KernelStatus> {
        self.prepare_resident_install(ResidentInstallRequest::from_fault(*request))
    }

    fn prepare_resident_install(
        &mut self,
        request: ResidentInstallRequest,
    ) -> Result<PreparedResidentInstall, KernelStatus> {
        let prepared = self.preflight_resident_install(request)?;
        let ResidentPageSlot::Live {
            generation,
            authorization_epoch,
            claims,
            install_prepared,
            attachments,
            ..
        } = &mut self.pages[prepared.page_slot]
        else {
            unreachable!("install preflight fixed a live resident page")
        };
        assert_eq!(*generation, prepared.generation);
        assert_eq!(*authorization_epoch, prepared.authorization_epoch);
        assert_eq!(*claims, prepared.claims);
        assert!(!*install_prepared);
        assert!(attachments[prepared.attachment_index].is_none());
        *install_prepared = true;
        Ok(prepared)
    }

    /// Effect-free half of the resident install gate. The exact attachment slot and
    /// authorization epoch are selected here, but become reserved only in
    /// `prepare_resident_install`; callers may therefore use this only while holding the same
    /// outer mutation gate through the subsequent prepare/commit sequence.
    fn preflight_resident_install(
        &self,
        request: ResidentInstallRequest,
    ) -> Result<PreparedResidentInstall, KernelStatus> {
        let handle = request.resident;
        let page_slot = handle.slot as usize;
        let Some(ResidentPageSlot::Live {
            generation,
            authorization_epoch,
            claims,
            resolved,
            install_prepared,
            bulk_custody,
            private_owner,
            attachments,
            ..
        }) = self.pages.get(page_slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        let expected_integrity_tag = resident_page_integrity_tag(
            self.key,
            handle.slot,
            *generation,
            *authorization_epoch,
            *claims,
        );
        if handle.generation != *generation
            || handle.authorization_epoch != *authorization_epoch
            || !constant_time_eq::constant_time_eq_16(
                &expected_integrity_tag,
                &handle.integrity_tag,
            )
            || claims.object != request.expected_object
            || claims.object_page_index != request.object_page_index
            || claims.share != request.expected_share
            || claims.security_class != request.expected_security_class
            || claims.security_scope != request.expected_security_scope
            || claims.workspace != request.expected_workspace
            || !resident_source_matches(&request, claims.source)
        {
            return Err(KernelStatus::OperationDenied);
        }
        if *install_prepared || bulk_custody.is_some() {
            return Err(KernelStatus::AlreadyCompleted);
        }
        if request.charge_owner.workspace != request.expected_workspace {
            return Err(KernelStatus::OperationDenied);
        }
        if claims.source == ResidentPageSource::VerifiedImmutable && request.final_permissions.write
        {
            return Err(KernelStatus::OperationDenied);
        }
        if claims.share == PageShareMode::ReadBorrowed && request.final_permissions.write {
            return Err(KernelStatus::OperationDenied);
        }
        if claims.share == PageShareMode::WriteTransferred
            && attachments.iter().any(Option::is_some)
        {
            return Err(KernelStatus::OperationDenied);
        }
        if claims.share == PageShareMode::Private
            && private_owner.is_some_and(|owner| owner != request.address_space)
        {
            return Err(KernelStatus::OperationDenied);
        }
        if claims.source == ResidentPageSource::FreshExclusiveUninitialized
            && attachments.iter().any(Option::is_some)
        {
            return Err(KernelStatus::OperationDenied);
        }
        let attachment = ResidentAttachment {
            address_space: request.address_space,
            mapping: request.mapping,
            mapping_epoch: request.mapping_epoch,
            gva: request.fault_page_gva,
            charge_owner: request.charge_owner,
        };
        if attachments.iter().flatten().any(|item| *item == attachment) {
            return Err(KernelStatus::AlreadyCompleted);
        }
        if attachments.iter().flatten().any(|item| {
            item.address_space == attachment.address_space && item.gva == attachment.gva
        }) {
            // 一个 AS generation/GVA 只能有一个 resident PTE owner；不能靠换
            // MappingId/ChargeOwner 在 authority 中制造第二份 attachment。
            return Err(KernelStatus::OperationDenied);
        }
        let Some(attachment_index) = attachments.iter().position(Option::is_none) else {
            return Err(KernelStatus::ResourceExhausted);
        };
        Ok(PreparedResidentInstall {
            page_slot,
            generation: *generation,
            authorization_epoch: *authorization_epoch,
            claims: *claims,
            attachment_index,
            attachment,
            resolved: *resolved,
            requires_zero: request.materialization == PageMaterialization::FreshAnonymousZero,
        })
    }

    /// Building/boot composite gate 的 kernel-internal 入口。调用方给出已由
    /// authority 解析的 resident identity 与 sealed MappingRecord；本方法自行
    /// 选择 fresh-zero/existing materialization 并复用与 fault 完全相同的 claims/
    /// MAC/authorization-epoch gate，不能为启动路径另开宽松规则。
    pub fn prepare_initial_install(
        &mut self,
        resolved: vm::ResolvedResidentPage,
        address_space: AddressSpaceId,
        record: MappingRecord,
        gva: u64,
    ) -> Result<PreparedResidentInstall, KernelStatus> {
        let request = self.initial_install_request(resolved, address_space, record, gva)?;
        self.prepare_resident_install(request)
    }

    fn initial_install_request(
        &self,
        resolved: vm::ResolvedResidentPage,
        address_space: AddressSpaceId,
        record: MappingRecord,
        gva: u64,
    ) -> Result<ResidentInstallRequest, KernelStatus> {
        if gva & (vm::PAGE_SIZE - 1) != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let end = record
            .base
            .checked_add(record.size)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if gva < record.base || gva >= end {
            return Err(KernelStatus::OperationDenied);
        }
        let page = resolved.resident_id();
        let page_slot = page.slot_for_authority() as usize;
        let source = match self.pages.get(page_slot) {
            Some(ResidentPageSlot::Live {
                generation,
                claims,
                resolved: found,
                ..
            }) if *generation == page.generation_for_authority() && *found == resolved => {
                claims.source
            }
            _ => return Err(KernelStatus::StaleHandle),
        };
        let materialization = match (record.binding.kind, source) {
            (
                MappingObjectKind::Anonymous | MappingObjectKind::Stack,
                ResidentPageSource::FreshExclusiveUninitialized,
            ) => PageMaterialization::FreshAnonymousZero,
            (
                MappingObjectKind::Anonymous | MappingObjectKind::Stack,
                ResidentPageSource::OwnedInitialized,
            )
            | (
                MappingObjectKind::SealedPackage | MappingObjectKind::FileRevision,
                ResidentPageSource::VerifiedImmutable,
            ) => PageMaterialization::ExistingResident,
            _ => return Err(KernelStatus::OperationDenied),
        };
        let object_page_index = record
            .binding
            .object_page_base
            .checked_add((gva - record.base) / vm::PAGE_SIZE)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let resident = self.authorize_install(page)?;
        Ok(ResidentInstallRequest {
            address_space,
            mapping: record.id,
            mapping_epoch: record.generation,
            fault_page_gva: gva,
            object_page_index,
            final_permissions: MappingViewPerms {
                read: record.read,
                write: record.write,
                execute: record.execute,
            },
            materialization,
            resident,
            expected_object: record.binding.object,
            expected_object_kind: record.binding.kind,
            expected_share: record.binding.share,
            expected_security_class: record.binding.security_class,
            expected_security_scope: record.binding.security_scope,
            expected_workspace: record.binding.workspace,
            charge_owner: record.charge_owner,
        })
    }

    /// 不可失败提交。Fresh 页的调用方必须已经在 PTE `V` 发布前完成整页清零；
    /// authority 随后把 source 推进到 OwnedInitialized、发布 attachment 并消费
    /// authorization epoch。
    pub fn commit_fault_install(
        &mut self,
        prepared: PreparedResidentInstall,
    ) -> vm::ResolvedResidentPage {
        let ResidentPageSlot::Live {
            generation,
            authorization_epoch,
            claims,
            install_prepared,
            private_owner,
            attachments,
            ..
        } = &mut self.pages[prepared.page_slot]
        else {
            unreachable!("install preflight fixed a live resident page")
        };
        assert_eq!(*generation, prepared.generation);
        assert_eq!(*authorization_epoch, prepared.authorization_epoch);
        assert_eq!(*claims, prepared.claims);
        assert!(*install_prepared);
        assert!(attachments[prepared.attachment_index].is_none());
        if prepared.requires_zero {
            assert_eq!(
                claims.source,
                ResidentPageSource::FreshExclusiveUninitialized
            );
            claims.source = ResidentPageSource::OwnedInitialized;
        } else {
            assert_ne!(
                claims.source,
                ResidentPageSource::FreshExclusiveUninitialized
            );
        }
        if claims.share == PageShareMode::Private && private_owner.is_none() {
            *private_owner = Some(prepared.attachment.address_space);
        }
        attachments[prepared.attachment_index] = Some(prepared.attachment);
        *install_prepared = false;
        *authorization_epoch = authorization_epoch
            .checked_add(1)
            .expect("preflight rejected terminal authorization epoch");
        prepared.resolved
    }

    /// 在 PTE 可见性发布前取消 install reservation。它不消费 authorization
    /// epoch，允许 recovery 在确认没有 PTE/page-ref/charge 事实后重试同一请求。
    pub fn abort_fault_install(&mut self, prepared: PreparedResidentInstall) {
        let ResidentPageSlot::Live {
            generation,
            authorization_epoch,
            claims,
            install_prepared,
            attachments,
            ..
        } = &mut self.pages[prepared.page_slot]
        else {
            unreachable!("install preflight fixed a live resident page")
        };
        assert_eq!(*generation, prepared.generation);
        assert_eq!(*authorization_epoch, prepared.authorization_epoch);
        assert_eq!(*claims, prepared.claims);
        assert!(*install_prepared);
        assert!(attachments[prepared.attachment_index].is_none());
        *install_prepared = false;
    }

    fn canonicalize_attachment_set(
        attachments: &[Option<ResidentAttachment>; ATTACHMENTS],
    ) -> Result<(usize, [Option<ResidentAttachment>; ATTACHMENTS]), KernelStatus> {
        let mut canonical: [Option<ResidentAttachment>; ATTACHMENTS] = [None; ATTACHMENTS];
        let mut count = 0usize;
        for attachment in attachments.iter().flatten().copied() {
            if attachment.gva & (vm::PAGE_SIZE - 1) != 0 {
                return Err(KernelStatus::OperationDenied);
            }
            let mut insert = count;
            while insert > 0 {
                let prev = canonical[insert - 1].expect("canonical prefix is dense");
                let prev_key = (
                    prev.address_space.slot,
                    prev.address_space.generation,
                    prev.gva,
                    prev.mapping.raw(),
                    prev.mapping_epoch,
                );
                let next_key = (
                    attachment.address_space.slot,
                    attachment.address_space.generation,
                    attachment.gva,
                    attachment.mapping.raw(),
                    attachment.mapping_epoch,
                );
                if prev.address_space == attachment.address_space && prev.gva == attachment.gva {
                    return Err(KernelStatus::OperationDenied);
                }
                if prev_key <= next_key {
                    break;
                }
                canonical[insert] = Some(prev);
                insert -= 1;
            }
            canonical[insert] = Some(attachment);
            count += 1;
        }
        Ok((count, canonical))
    }

    pub(crate) fn prepare_address_space_detach(
        &self,
        page: vm::ResidentPageId,
        teardown_key: ResidentTeardownKey,
    ) -> Result<
        (
            PreparedResidentDetach<ATTACHMENTS>,
            ResidentDetachFact<ATTACHMENTS>,
        ),
        KernelStatus,
    > {
        let page_slot = page.slot_for_authority() as usize;
        let Some(ResidentPageSlot::Live {
            generation,
            claims,
            resolved,
            backing_operation,
            hivebase_workspace,
            boot_identity,
            content_operation,
            content_digest,
            seal_epoch,
            install_prepared,
            dma_pin_prepared,
            dma_pin,
            bulk_custody,
            private_owner,
            attachments,
            ..
        }) = self.pages.get(page_slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != page.generation_for_authority() {
            return Err(KernelStatus::StaleHandle);
        }
        if *install_prepared
            || dma_pin_prepared.is_some()
            || dma_pin.is_some()
            || bulk_custody.is_some()
        {
            return Err(KernelStatus::OperationDenied);
        }
        let (attachment_count_before_detach, attachments_before_detach) =
            Self::canonicalize_attachment_set(attachments)?;
        if claims.share == PageShareMode::WriteTransferred && attachment_count_before_detach != 1 {
            return Err(KernelStatus::OperationDenied);
        }
        let (detached_attachment_count, _) = ResidentDetachFact::filter_attachments(
            &attachments_before_detach,
            teardown_key.address_space(),
            true,
        );
        if detached_attachment_count == 0 {
            return Err(KernelStatus::OperationDenied);
        }
        let (remaining_attachment_count, _) = ResidentDetachFact::filter_attachments(
            &attachments_before_detach,
            teardown_key.address_space(),
            false,
        );
        let disposition = if remaining_attachment_count == 0 {
            ResidentDetachDispositionKind::RequiresScrub
        } else if claims.security_class == MemorySecurityClass::Ordinary
            && claims.share == PageShareMode::ReadBorrowed
            && private_owner.is_none()
        {
            ResidentDetachDispositionKind::RetainedSharedCandidate
        } else {
            return Err(KernelStatus::OperationDenied);
        };
        let fact = ResidentDetachFact {
            teardown_key,
            page,
            resolved: *resolved,
            backing_operation: *backing_operation,
            hivebase_workspace: *hivebase_workspace,
            boot_identity: *boot_identity,
            content_operation: *content_operation,
            content_digest: *content_digest,
            seal_epoch: *seal_epoch,
            claims: *claims,
            disposition,
            detached_attachment_count,
            remaining_attachment_count,
            attachments_before_detach,
        };
        let prepared = PreparedResidentDetach { page_slot, fact };
        Ok((prepared, fact))
    }

    fn validate_prepared_address_space_detach(
        &self,
        prepared: &PreparedResidentDetach<ATTACHMENTS>,
    ) -> Result<(), KernelStatus> {
        let Some(ResidentPageSlot::Live {
            generation,
            claims,
            resolved,
            backing_operation,
            hivebase_workspace,
            boot_identity,
            content_operation,
            content_digest,
            seal_epoch,
            install_prepared,
            dma_pin_prepared,
            dma_pin,
            bulk_custody,
            private_owner,
            attachments,
            ..
        }) = self.pages.get(prepared.page_slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if prepared.fact.page()
            != vm::ResidentPageId::new(prepared.page_slot as u32, *generation)
                .expect("live prepared detach generation stays non-zero")
            || *resolved != prepared.fact.resolved()
            || *backing_operation != prepared.fact.backing_operation()
            || *hivebase_workspace != prepared.fact.hivebase_workspace()
            || *boot_identity != prepared.fact.boot_identity()
            || *content_operation != prepared.fact.content_operation()
            || *content_digest != prepared.fact.content_digest()
            || *seal_epoch != prepared.fact.seal_epoch()
            || *claims != prepared.fact.claims()
            || *install_prepared
            || dma_pin_prepared.is_some()
            || dma_pin.is_some()
            || bulk_custody.is_some()
        {
            return Err(KernelStatus::OperationDenied);
        }
        let (attachment_count_before_detach, attachments_before_detach) =
            Self::canonicalize_attachment_set(attachments)?;
        if claims.share == PageShareMode::WriteTransferred && attachment_count_before_detach != 1 {
            return Err(KernelStatus::OperationDenied);
        }
        let (detached_count, _) = ResidentDetachFact::filter_attachments(
            &attachments_before_detach,
            prepared.fact.teardown_key().address_space(),
            true,
        );
        if detached_count == 0 {
            return Err(KernelStatus::OperationDenied);
        }
        let (remaining_count, _) = ResidentDetachFact::filter_attachments(
            &attachments_before_detach,
            prepared.fact.teardown_key().address_space(),
            false,
        );
        let expected = ResidentDetachFact {
            teardown_key: prepared.fact.teardown_key(),
            page: prepared.fact.page(),
            resolved: *resolved,
            backing_operation: *backing_operation,
            hivebase_workspace: *hivebase_workspace,
            boot_identity: *boot_identity,
            content_operation: *content_operation,
            content_digest: *content_digest,
            seal_epoch: *seal_epoch,
            claims: *claims,
            disposition: if remaining_count == 0 {
                ResidentDetachDispositionKind::RequiresScrub
            } else if claims.security_class == MemorySecurityClass::Ordinary
                && claims.share == PageShareMode::ReadBorrowed
                && private_owner.is_none()
            {
                ResidentDetachDispositionKind::RetainedSharedCandidate
            } else {
                return Err(KernelStatus::OperationDenied);
            },
            detached_attachment_count: detached_count,
            remaining_attachment_count: remaining_count,
            attachments_before_detach,
        };
        if attachment_count_before_detach
            != prepared.fact.detached_attachment_count()
                + prepared.fact.remaining_attachment_count()
        {
            return Err(KernelStatus::OperationDenied);
        }
        if expected != prepared.fact {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
    }

    pub(crate) fn commit_address_space_detach(
        &mut self,
        prepared: PreparedResidentDetach<ATTACHMENTS>,
    ) -> ResidentDetachOutcome<ATTACHMENTS> {
        self.validate_prepared_address_space_detach(&prepared)
            .expect("address-space detach commit requires an exact prepared token");
        let slot = self.pages[prepared.page_slot];
        let ResidentPageSlot::Live {
            generation,
            authorization_epoch,
            claims,
            resolved,
            backing_operation,
            hivebase_workspace,
            boot_identity,
            content_operation,
            content_digest,
            seal_epoch,
            install_prepared,
            dma_pin_prepared,
            dma_pin,
            bulk_custody,
            private_owner,
            attachments,
        } = slot
        else {
            unreachable!("address-space detach commit requires its exact live page")
        };
        assert_eq!(generation, prepared.fact.page().generation_for_authority());
        assert_eq!(resolved, prepared.fact.resolved());
        assert_eq!(backing_operation, prepared.fact.backing_operation());
        assert_eq!(hivebase_workspace, prepared.fact.hivebase_workspace());
        assert_eq!(boot_identity, prepared.fact.boot_identity());
        assert_eq!(content_operation, prepared.fact.content_operation());
        assert_eq!(content_digest, prepared.fact.content_digest());
        assert_eq!(seal_epoch, prepared.fact.seal_epoch());
        assert_eq!(claims, prepared.fact.claims());
        assert!(!install_prepared);
        assert!(dma_pin_prepared.is_none());
        assert!(dma_pin.is_none());
        assert!(bulk_custody.is_none());
        let (attachment_count_before_detach, attachments_before_detach) =
            Self::canonicalize_attachment_set(&attachments)
                .expect("detach preflight fixed a canonical attachment set");
        assert_eq!(
            attachments_before_detach,
            prepared.fact.attachments_before_detach()
        );
        if claims.share == PageShareMode::WriteTransferred {
            assert_eq!(attachment_count_before_detach, 1);
        }
        let (prepared_count, canonical_target) = ResidentDetachFact::filter_attachments(
            &attachments_before_detach,
            prepared.fact.teardown_key().address_space(),
            true,
        );
        assert_eq!(prepared_count, prepared.fact.detached_attachment_count());
        assert_eq!(canonical_target, prepared.fact.detached_attachments());
        let mut next_attachments = attachments;
        for slot in &mut next_attachments {
            if slot.is_some_and(|attachment| {
                attachment.address_space == prepared.fact.teardown_key().address_space()
            }) {
                *slot = None;
            }
        }
        let (remaining_count, canonical_remaining) = ResidentDetachFact::filter_attachments(
            &attachments_before_detach,
            prepared.fact.teardown_key().address_space(),
            false,
        );
        assert_eq!(remaining_count, prepared.fact.remaining_attachment_count());
        assert_eq!(canonical_remaining, prepared.fact.remaining_attachments());
        match prepared.fact.disposition() {
            ResidentDetachDispositionKind::RequiresScrub => {
                assert_eq!(remaining_count, 0);
                self.pages[prepared.page_slot] = ResidentPageSlot::Detached {
                    fact: prepared.fact,
                };
                ResidentDetachOutcome::RequiresScrub(prepared.fact)
            }
            ResidentDetachDispositionKind::RetainedSharedCandidate => {
                assert!(remaining_count > 0);
                assert_eq!(claims.share, PageShareMode::ReadBorrowed);
                assert_eq!(claims.security_class, MemorySecurityClass::Ordinary);
                assert!(private_owner.is_none());
                self.pages[prepared.page_slot] = ResidentPageSlot::Live {
                    generation,
                    authorization_epoch,
                    claims,
                    resolved,
                    backing_operation,
                    hivebase_workspace: prepared.fact.hivebase_workspace(),
                    boot_identity: prepared.fact.boot_identity(),
                    content_operation: prepared.fact.content_operation(),
                    content_digest: prepared.fact.content_digest(),
                    seal_epoch: prepared.fact.seal_epoch(),
                    install_prepared,
                    dma_pin_prepared,
                    dma_pin,
                    bulk_custody,
                    private_owner,
                    attachments: next_attachments,
                };
                ResidentDetachOutcome::RetainedSharedCandidate(prepared.fact)
            }
        }
    }

    pub(crate) fn detached_scrub_request(
        &self,
        teardown_key: ResidentTeardownKey,
        page: vm::ResidentPageId,
    ) -> Result<ResidentScrubRequest, KernelStatus> {
        let page_slot = page.slot_for_authority() as usize;
        let Some(ResidentPageSlot::Detached { fact }) = self.pages.get(page_slot) else {
            return Err(KernelStatus::StaleHandle);
        };
        if fact.page() != page
            || fact.teardown_key() != teardown_key
            || fact.disposition() != ResidentDetachDispositionKind::RequiresScrub
        {
            return Err(KernelStatus::OperationDenied);
        }
        ResidentScrubRequest::new(page, fact.backing_operation())
            .ok_or(KernelStatus::OperationDenied)
    }

    /// Locate the first exact-lineage detached page at or above the persisted minimum slot.
    /// Any still-detached page below that cursor proves that the caller attempted to skip work or
    /// that persisted progress drifted. Recycled earlier slots need not remain allocated.
    pub(crate) fn next_detached_scrub_request(
        &self,
        teardown_key: ResidentTeardownKey,
        next_slot: u32,
    ) -> Result<Option<ResidentScrubRequest>, KernelStatus> {
        let start = usize::try_from(next_slot).map_err(|_| KernelStatus::ResourceExhausted)?;
        if start > self.pages.len() {
            return Err(KernelStatus::StaleHandle);
        }
        if self.pages[..start].iter().any(|slot| {
                matches!(slot, ResidentPageSlot::Detached { fact } if fact.teardown_key() == teardown_key)
        }) {
            return Err(KernelStatus::OperationDenied);
        }
        for (slot, page_slot) in self.pages.iter().enumerate().skip(start) {
            let ResidentPageSlot::Detached { fact } = page_slot else {
                continue;
            };
            if fact.teardown_key() != teardown_key {
                continue;
            }
            if fact.disposition() != ResidentDetachDispositionKind::RequiresScrub {
                return Err(KernelStatus::OperationDenied);
            }
            let page_slot = u32::try_from(slot).map_err(|_| KernelStatus::ResourceExhausted)?;
            let page = vm::ResidentPageId::new(page_slot, fact.page().generation_for_authority())
                .ok_or(KernelStatus::OperationDenied)?;
            if fact.page() != page {
                return Err(KernelStatus::StaleHandle);
            }
            return ResidentScrubRequest::new(page, fact.backing_operation())
                .map(Some)
                .ok_or(KernelStatus::OperationDenied);
        }
        Ok(None)
    }

    pub(crate) fn detached_fact(
        &self,
        teardown_key: ResidentTeardownKey,
        page: vm::ResidentPageId,
    ) -> Result<ResidentDetachFact<ATTACHMENTS>, KernelStatus> {
        let page_slot = page.slot_for_authority() as usize;
        let Some(ResidentPageSlot::Detached { fact }) = self.pages.get(page_slot) else {
            return Err(KernelStatus::StaleHandle);
        };
        if fact.page() != page
            || fact.teardown_key() != teardown_key
            || fact.disposition() != ResidentDetachDispositionKind::RequiresScrub
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(*fact)
    }

    /// Effect-free resident half of one target-leaf check. The lifecycle composite must supply
    /// `site` from its current sealed mapping and VM leaf; this observation is not a reclaim proof
    /// and cannot by itself authorize detach.
    pub(crate) fn inspect_reclaim_site(
        &self,
        seed: &PreparedAddressSpaceReclaimVmSeed,
        site: ResidentReclaimSite,
        visit_remaining: &mut dyn FnMut(
            ResidentReclaimAttachmentObservation,
        ) -> Result<(), KernelStatus>,
    ) -> Result<ResidentReclaimPageObservation, KernelStatus> {
        let teardown_key = reclaim_teardown_key_from_seed(seed)?;
        if teardown_key.address_space() != site.address_space {
            return Err(KernelStatus::StalePermit);
        }
        if site.gva & (vm::PAGE_SIZE - 1) != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let expected_perms = MappingViewPerms {
            read: site.record.read,
            write: site.record.write,
            execute: site.record.execute,
        };
        if site.perms
            != (vm::PagePerms {
                read: expected_perms.read,
                write: expected_perms.write,
                execute: expected_perms.execute,
            })
        {
            return Err(KernelStatus::OperationDenied);
        }
        let end = site
            .record
            .base
            .checked_add(site.record.size)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if site.gva < site.record.base || site.gva >= end {
            return Err(KernelStatus::OperationDenied);
        }
        let expected_object_page_index = site
            .record
            .binding
            .object_page_base
            .checked_add((site.gva - site.record.base) / PAGE_SIZE)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let expected_attachment = ResidentAttachment {
            address_space: site.address_space,
            mapping: site.record.id,
            mapping_epoch: site.record.generation,
            gva: site.gva,
            charge_owner: site.record.charge_owner,
        };
        let (_, fact) = self.prepare_address_space_detach(site.page, teardown_key)?;
        if fact.claims().object != site.record.binding.object
            || fact.claims().object_page_index != expected_object_page_index
            || fact.claims().share != site.record.binding.share
            || fact.claims().security_class != site.record.binding.security_class
            || fact.claims().security_scope != site.record.binding.security_scope
            || fact.claims().workspace != site.record.binding.workspace
            || required_resident_source(
                PageMaterialization::ExistingResident,
                site.record.binding.kind,
            ) != Some(fact.claims().source)
        {
            return Err(KernelStatus::OperationDenied);
        }
        let mut detached_matches = 0u32;
        for attachment in fact.detached_attachments().into_iter().flatten() {
            if attachment == expected_attachment {
                detached_matches += 1;
            }
        }
        if detached_matches != 1 {
            return Err(KernelStatus::OperationDenied);
        }
        for attachment in fact.remaining_attachments().into_iter().flatten() {
            visit_remaining(ResidentReclaimAttachmentObservation {
                page: fact.page(),
                address_space: attachment.address_space,
                mapping: attachment.mapping,
                mapping_epoch: attachment.mapping_epoch,
                gva: attachment.gva,
                charge_owner: attachment.charge_owner,
            })?;
        }
        Ok(ResidentReclaimPageObservation {
            page: fact.page(),
            object: fact.claims().object,
            object_page_index: fact.claims().object_page_index,
            resolved: fact.resolved(),
            backing_operation: fact.backing_operation(),
            hivebase_workspace: fact.hivebase_workspace(),
            boot_identity: fact.boot_identity(),
            content_operation: fact.content_operation(),
            content_digest: fact.content_digest(),
            seal_epoch: fact.seal_epoch(),
            share: fact.claims().share,
            security_class: fact.claims().security_class,
            security_scope: fact.claims().security_scope,
            workspace: fact.claims().workspace,
            source: fact.claims().source,
            disposition: fact.disposition(),
            detached_attachment_count: fact.detached_attachment_count() as u32,
            remaining_attachment_count: fact.remaining_attachment_count() as u32,
        })
    }

    /// Visit every attachment owned by the seed's target AddressSpace in canonical
    /// `(ResidentPageId, attachment)` order. Attachments for one resident page are contiguous, so
    /// an outer proof can retain only the previous page id instead of a global leaf journal.
    /// Returning `Err` has no effect on resident authority state.
    pub(crate) fn for_each_reclaim_target_attachment(
        &self,
        seed: &PreparedAddressSpaceReclaimVmSeed,
        visit: &mut dyn FnMut(ResidentReclaimAttachmentObservation) -> Result<(), KernelStatus>,
    ) -> Result<(), KernelStatus> {
        let teardown_key = reclaim_teardown_key_from_seed(seed)?;
        let address_space = teardown_key.address_space();
        for (page_slot, slot) in self.pages.iter().enumerate() {
            let ResidentPageSlot::Live {
                generation,
                attachments,
                ..
            } = slot
            else {
                continue;
            };
            if !attachments
                .iter()
                .flatten()
                .any(|attachment| attachment.address_space == address_space)
            {
                continue;
            }
            let page = vm::ResidentPageId::new(page_slot as u32, *generation)
                .ok_or(KernelStatus::OperationDenied)?;
            let (_, fact) = self.prepare_address_space_detach(page, teardown_key)?;
            for attachment in fact.detached_attachments().into_iter().flatten() {
                visit(ResidentReclaimAttachmentObservation {
                    page: fact.page(),
                    address_space: attachment.address_space,
                    mapping: attachment.mapping,
                    mapping_epoch: attachment.mapping_epoch,
                    gva: attachment.gva,
                    charge_owner: attachment.charge_owner,
                })?;
            }
        }
        Ok(())
    }

    /// Return the next live resident page that still carries at least one attachment owned by the
    /// seed's target AddressSpace, in canonical `ResidentPageId(slot, generation)` order. A
    /// detached page from the same teardown lineage is accepted as the previous cursor so the
    /// caller can advance after a successful detach without reconstructing any raw authority.
    pub(crate) fn next_reclaim_target_page(
        &self,
        seed: &PreparedAddressSpaceReclaimVmSeed,
        after_detached: Option<vm::ResidentPageId>,
    ) -> Result<Option<vm::ResidentPageId>, KernelStatus> {
        let teardown_key = reclaim_teardown_key_from_seed(seed)?;
        let start_slot = self.validate_reclaim_cursor(teardown_key, after_detached)?;
        let address_space = teardown_key.address_space();
        for (page_slot, slot) in self.pages.iter().enumerate().skip(start_slot) {
            let ResidentPageSlot::Live {
                generation,
                attachments,
                ..
            } = slot
            else {
                continue;
            };
            if !attachments
                .iter()
                .flatten()
                .any(|attachment| attachment.address_space == address_space)
            {
                continue;
            }
            let page = vm::ResidentPageId::new(page_slot as u32, *generation)
                .ok_or(KernelStatus::OperationDenied)?;
            let (_prepared, _fact) = self.prepare_address_space_detach(page, teardown_key)?;
            return Ok(Some(page));
        }
        Ok(None)
    }

    /// Effect-free seed-bound detach helper for one exact resident page. This keeps teardown-key
    /// derivation private to resident authority and lets the outer D130 transaction stay on
    /// canonical page ids rather than raw teardown material.
    pub(crate) fn prepare_reclaim_target_detach(
        &self,
        seed: &PreparedAddressSpaceReclaimVmSeed,
        page: vm::ResidentPageId,
    ) -> Result<
        (
            PreparedResidentDetach<ATTACHMENTS>,
            ResidentDetachFact<ATTACHMENTS>,
        ),
        KernelStatus,
    > {
        let teardown_key = reclaim_teardown_key_from_seed(seed)?;
        self.prepare_address_space_detach(page, teardown_key)
    }

    fn validate_reclaim_cursor(
        &self,
        teardown_key: ResidentTeardownKey,
        after_detached: Option<vm::ResidentPageId>,
    ) -> Result<usize, KernelStatus> {
        let Some(after_detached) = after_detached else {
            return Ok(0);
        };
        let page_slot = after_detached.slot_for_authority() as usize;
        let Some(slot) = self.pages.get(page_slot) else {
            return Err(KernelStatus::StaleHandle);
        };
        match slot {
            ResidentPageSlot::Detached { fact }
                if fact.page() == after_detached && fact.teardown_key() == teardown_key => {}
            ResidentPageSlot::Live { generation, .. }
                if *generation == after_detached.generation_for_authority() =>
            {
                return Err(KernelStatus::OperationDenied);
            }
            ResidentPageSlot::Detached { .. } => return Err(KernelStatus::OperationDenied),
            _ => return Err(KernelStatus::StaleHandle),
        }
        page_slot
            .checked_add(1)
            .ok_or(KernelStatus::ResourceExhausted)
    }

    pub fn prepare_release(
        &self,
        page: vm::ResidentPageId,
        attachment: ResidentAttachment,
    ) -> Result<PreparedResidentRelease, KernelStatus> {
        let page_slot = page.slot_for_authority() as usize;
        let Some(ResidentPageSlot::Live {
            generation,
            install_prepared,
            bulk_custody,
            attachments,
            ..
        }) = self.pages.get(page_slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != page.generation_for_authority() {
            return Err(KernelStatus::StaleHandle);
        }
        if *install_prepared || bulk_custody.is_some() {
            return Err(KernelStatus::OperationDenied);
        }
        let Some(attachment_index) = attachments
            .iter()
            .position(|item| item.is_some_and(|existing| existing == attachment))
        else {
            return Err(KernelStatus::OperationDenied);
        };
        Ok(PreparedResidentRelease {
            page_slot,
            generation: *generation,
            attachment_index,
            attachment,
        })
    }

    /// D90/unmap 从 PTE walk 得到的可信最小定位键。完整 mapping epoch 与
    /// ChargeOwner 仍以 authority 保存的 attachment 为准，不接受退出路径重报。
    pub fn prepare_release_at(
        &self,
        page: vm::ResidentPageId,
        address_space: AddressSpaceId,
        gva: u64,
    ) -> Result<PreparedResidentRelease, KernelStatus> {
        if gva & (vm::PAGE_SIZE - 1) != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let page_slot = page.slot_for_authority() as usize;
        let Some(ResidentPageSlot::Live {
            generation,
            install_prepared,
            bulk_custody,
            attachments,
            ..
        }) = self.pages.get(page_slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != page.generation_for_authority() {
            return Err(KernelStatus::StaleHandle);
        }
        if *install_prepared || bulk_custody.is_some() {
            return Err(KernelStatus::OperationDenied);
        }
        let mut matches = attachments.iter().enumerate().filter(|(_, item)| {
            item.is_some_and(|existing| {
                existing.address_space == address_space && existing.gva == gva
            })
        });
        let Some((attachment_index, Some(attachment))) = matches.next() else {
            return Err(KernelStatus::OperationDenied);
        };
        if matches.next().is_some() {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedResidentRelease {
            page_slot,
            generation: *generation,
            attachment_index,
            attachment: *attachment,
        })
    }

    pub fn commit_release(&mut self, prepared: PreparedResidentRelease) {
        let ResidentPageSlot::Live {
            generation,
            attachments,
            ..
        } = &mut self.pages[prepared.page_slot]
        else {
            unreachable!("release preflight fixed a live resident page")
        };
        assert_eq!(*generation, prepared.generation);
        assert_eq!(
            attachments[prepared.attachment_index],
            Some(prepared.attachment)
        );
        attachments[prepared.attachment_index] = None;
    }

    /// MM-backed Buffer 的resident half。调用方必须从同一 lifecycle projection传入
    /// owner/provider MappingRecord；本authority仍按自己的live claims和exact owner
    /// attachment逐项重查。任何别名、DMA pin或并发install都在PTE mutation前拒绝。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_bulk_publication(
        &mut self,
        page: vm::ResidentPageId,
        owner_space: AddressSpaceId,
        owner_record: MappingRecord,
        owner_gva: u64,
        provider_space: AddressSpaceId,
        provider_record: MappingRecord,
        provider_gva: u64,
        mode: PageShareMode,
    ) -> Result<PreparedResidentBulkPublication, KernelStatus> {
        if owner_record.binding.security_class == MemorySecurityClass::SystemSecret {
            return Err(KernelStatus::OperationDenied);
        }
        let (owner_attachment, provider_attachment, object_page_index) = bulk_resident_attachments(
            owner_space,
            owner_record,
            owner_gva,
            provider_space,
            provider_record,
            provider_gva,
            mode,
        )?;
        let page_slot = page.slot_for_authority() as usize;
        let Some(ResidentPageSlot::Live {
            generation,
            authorization_epoch,
            claims,
            resolved,
            install_prepared,
            dma_pin_prepared,
            dma_pin,
            bulk_custody,
            private_owner,
            attachments,
            ..
        }) = self.pages.get(page_slot).copied()
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if generation != page.generation_for_authority() {
            return Err(KernelStatus::StaleHandle);
        }
        if authorization_epoch == u32::MAX
            || install_prepared
            || dma_pin_prepared.is_some()
            || dma_pin.is_some()
            || bulk_custody.is_some()
            || claims.object != owner_record.binding.object
            || claims.object_page_index != object_page_index
            || claims.share != owner_record.binding.share
            || claims.security_class != owner_record.binding.security_class
            || claims.security_scope != owner_record.binding.security_scope
            || claims.workspace != owner_record.binding.workspace
            || (mode == PageShareMode::WriteTransferred
                && claims.source == ResidentPageSource::VerifiedImmutable)
            || (claims.share == PageShareMode::Private && private_owner != Some(owner_space))
        {
            return Err(KernelStatus::OperationDenied);
        }
        let mut owner_matches = attachments
            .iter()
            .enumerate()
            .filter(|(_, item)| item.is_some_and(|attachment| attachment == owner_attachment));
        let Some((owner_attachment_index, _)) = owner_matches.next() else {
            return Err(KernelStatus::OperationDenied);
        };
        if owner_matches.next().is_some() || attachments.iter().flatten().count() != 1 {
            // 任一额外alias都可能保留写权限；不能只冻结调用方报告的那一张mapping。
            return Err(KernelStatus::OperationDenied);
        }
        let provider_attachment_index = match mode {
            PageShareMode::ReadBorrowed => attachments
                .iter()
                .position(Option::is_none)
                .ok_or(KernelStatus::ResourceExhausted)?,
            PageShareMode::WriteTransferred => owner_attachment_index,
            PageShareMode::Private => return Err(KernelStatus::InvalidDescriptor),
        };
        let ResidentPageSlot::Live {
            generation: current_generation,
            authorization_epoch: current_authorization_epoch,
            claims: current_claims,
            install_prepared: current_install_prepared,
            bulk_custody: current_bulk_custody,
            attachments: current_attachments,
            ..
        } = &mut self.pages[page_slot]
        else {
            unreachable!("bulk publication preflight fixed a live resident page")
        };
        assert_eq!(*current_generation, generation);
        assert_eq!(*current_authorization_epoch, authorization_epoch);
        assert_eq!(*current_claims, claims);
        assert!(!*current_install_prepared);
        assert!(current_bulk_custody.is_none());
        assert_eq!(*current_attachments, attachments);
        *current_install_prepared = true;
        Ok(PreparedResidentBulkPublication {
            page_slot,
            generation,
            authorization_epoch,
            claims,
            resolved,
            owner_attachment_index,
            provider_attachment_index,
            owner_attachment,
            provider_attachment,
            mode,
        })
    }

    pub(crate) fn abort_bulk_publication(&mut self, prepared: PreparedResidentBulkPublication) {
        let ResidentPageSlot::Live {
            generation,
            authorization_epoch,
            claims,
            install_prepared,
            bulk_custody,
            attachments,
            ..
        } = &mut self.pages[prepared.page_slot]
        else {
            unreachable!("bulk publication abort requires its exact live page")
        };
        assert_eq!(*generation, prepared.generation);
        assert_eq!(*authorization_epoch, prepared.authorization_epoch);
        assert_eq!(*claims, prepared.claims);
        assert!(*install_prepared);
        assert!(bulk_custody.is_none());
        assert_eq!(
            attachments[prepared.owner_attachment_index],
            Some(prepared.owner_attachment)
        );
        if prepared.mode == PageShareMode::ReadBorrowed {
            assert!(attachments[prepared.provider_attachment_index].is_none());
        }
        *install_prepared = false;
    }

    /// owner PTE已经按mode完成restriction/unmap后调用，provider PTE尚未发布。
    /// attachment先于PTE V位发布，避免硬件观察到没有resident owner的leaf。
    pub(crate) fn commit_bulk_publication(
        &mut self,
        prepared: PreparedResidentBulkPublication,
    ) -> vm::ResolvedResidentPage {
        let ResidentPageSlot::Live {
            generation,
            authorization_epoch,
            claims,
            install_prepared,
            dma_pin_prepared,
            dma_pin,
            bulk_custody,
            attachments,
            ..
        } = &mut self.pages[prepared.page_slot]
        else {
            unreachable!("bulk publication commit requires its exact live page")
        };
        assert_eq!(*generation, prepared.generation);
        assert_eq!(*authorization_epoch, prepared.authorization_epoch);
        assert_eq!(*claims, prepared.claims);
        assert!(*install_prepared);
        assert!(dma_pin_prepared.is_none() && dma_pin.is_none());
        assert!(bulk_custody.is_none());
        assert_eq!(
            attachments[prepared.owner_attachment_index],
            Some(prepared.owner_attachment)
        );
        match prepared.mode {
            PageShareMode::ReadBorrowed => {
                assert!(attachments[prepared.provider_attachment_index].is_none());
                attachments[prepared.provider_attachment_index] =
                    Some(prepared.provider_attachment);
            }
            PageShareMode::WriteTransferred => {
                assert_eq!(
                    prepared.provider_attachment_index,
                    prepared.owner_attachment_index
                );
                attachments[prepared.owner_attachment_index] = Some(prepared.provider_attachment);
            }
            PageShareMode::Private => unreachable!("bulk prepare rejects Private mode"),
        }
        *bulk_custody = Some(ResidentBulkCustody {
            owner: prepared.owner_attachment,
            provider: prepared.provider_attachment,
            mode: prepared.mode,
        });
        *install_prepared = false;
        *authorization_epoch = authorization_epoch
            .checked_add(1)
            .expect("bulk preflight rejected terminal authorization epoch");
        prepared.resolved
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_bulk_return(
        &mut self,
        page: vm::ResidentPageId,
        owner_space: AddressSpaceId,
        owner_record: MappingRecord,
        owner_gva: u64,
        provider_space: AddressSpaceId,
        provider_record: MappingRecord,
        provider_gva: u64,
        mode: PageShareMode,
    ) -> Result<PreparedResidentBulkReturn, KernelStatus> {
        if owner_record.binding.security_class == MemorySecurityClass::SystemSecret {
            return Err(KernelStatus::OperationDenied);
        }
        let (owner_attachment, provider_attachment, object_page_index) = bulk_resident_attachments(
            owner_space,
            owner_record,
            owner_gva,
            provider_space,
            provider_record,
            provider_gva,
            mode,
        )?;
        let page_slot = page.slot_for_authority() as usize;
        let Some(ResidentPageSlot::Live {
            generation,
            authorization_epoch,
            claims,
            resolved,
            install_prepared,
            dma_pin_prepared,
            dma_pin,
            bulk_custody,
            attachments,
            ..
        }) = self.pages.get(page_slot).copied()
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if generation != page.generation_for_authority() {
            return Err(KernelStatus::StaleHandle);
        }
        let expected_custody = ResidentBulkCustody {
            owner: owner_attachment,
            provider: provider_attachment,
            mode,
        };
        if authorization_epoch == u32::MAX
            || install_prepared
            || dma_pin_prepared.is_some()
            || dma_pin.is_some()
            || bulk_custody != Some(expected_custody)
            || claims.object != owner_record.binding.object
            || claims.object_page_index != object_page_index
            || claims.share != owner_record.binding.share
            || claims.security_class != owner_record.binding.security_class
            || claims.security_scope != owner_record.binding.security_scope
            || claims.workspace != owner_record.binding.workspace
        {
            return Err(KernelStatus::OperationDenied);
        }
        let provider_attachment_index = attachments
            .iter()
            .position(|item| *item == Some(provider_attachment))
            .ok_or(KernelStatus::OperationDenied)?;
        let owner_attachment_index = match mode {
            PageShareMode::ReadBorrowed => attachments
                .iter()
                .position(|item| *item == Some(owner_attachment))
                .filter(|owner| *owner != provider_attachment_index)
                .ok_or(KernelStatus::OperationDenied)?,
            PageShareMode::WriteTransferred => provider_attachment_index,
            PageShareMode::Private => return Err(KernelStatus::InvalidDescriptor),
        };
        let expected_count = if mode == PageShareMode::ReadBorrowed {
            2
        } else {
            1
        };
        if attachments.iter().flatten().count() != expected_count {
            return Err(KernelStatus::OperationDenied);
        }
        let ResidentPageSlot::Live {
            install_prepared: current_install_prepared,
            bulk_custody: current_bulk_custody,
            attachments: current_attachments,
            ..
        } = &mut self.pages[page_slot]
        else {
            unreachable!("bulk return preflight fixed a live resident page")
        };
        assert!(!*current_install_prepared);
        assert_eq!(*current_bulk_custody, Some(expected_custody));
        assert_eq!(*current_attachments, attachments);
        *current_install_prepared = true;
        Ok(PreparedResidentBulkReturn {
            page_slot,
            generation,
            authorization_epoch,
            claims,
            resolved,
            owner_attachment_index,
            provider_attachment_index,
            owner_attachment,
            provider_attachment,
            mode,
        })
    }

    pub(crate) fn abort_bulk_return(&mut self, prepared: PreparedResidentBulkReturn) {
        let ResidentPageSlot::Live {
            generation,
            authorization_epoch,
            claims,
            install_prepared,
            bulk_custody,
            attachments,
            ..
        } = &mut self.pages[prepared.page_slot]
        else {
            unreachable!("bulk return abort requires its exact live page")
        };
        assert_eq!(*generation, prepared.generation);
        assert_eq!(*authorization_epoch, prepared.authorization_epoch);
        assert_eq!(*claims, prepared.claims);
        assert!(*install_prepared);
        assert_eq!(
            *bulk_custody,
            Some(ResidentBulkCustody {
                owner: prepared.owner_attachment,
                provider: prepared.provider_attachment,
                mode: prepared.mode,
            })
        );
        assert_eq!(
            attachments[prepared.provider_attachment_index],
            Some(prepared.provider_attachment)
        );
        *install_prepared = false;
    }

    /// provider PTE已撤销并shootdown后调用；WriteTransferred随后才能重新发布
    /// owner PTE，ReadBorrowed则随后恢复owner原权限。
    pub(crate) fn commit_bulk_return(
        &mut self,
        prepared: PreparedResidentBulkReturn,
    ) -> vm::ResolvedResidentPage {
        let ResidentPageSlot::Live {
            generation,
            authorization_epoch,
            claims,
            install_prepared,
            bulk_custody,
            attachments,
            ..
        } = &mut self.pages[prepared.page_slot]
        else {
            unreachable!("bulk return commit requires its exact live page")
        };
        assert_eq!(*generation, prepared.generation);
        assert_eq!(*authorization_epoch, prepared.authorization_epoch);
        assert_eq!(*claims, prepared.claims);
        assert!(*install_prepared);
        assert_eq!(
            *bulk_custody,
            Some(ResidentBulkCustody {
                owner: prepared.owner_attachment,
                provider: prepared.provider_attachment,
                mode: prepared.mode,
            })
        );
        assert_eq!(
            attachments[prepared.provider_attachment_index],
            Some(prepared.provider_attachment)
        );
        match prepared.mode {
            PageShareMode::ReadBorrowed => {
                assert_eq!(
                    attachments[prepared.owner_attachment_index],
                    Some(prepared.owner_attachment)
                );
                attachments[prepared.provider_attachment_index] = None;
            }
            PageShareMode::WriteTransferred => {
                assert_eq!(
                    prepared.provider_attachment_index,
                    prepared.owner_attachment_index
                );
                attachments[prepared.owner_attachment_index] = Some(prepared.owner_attachment);
            }
            PageShareMode::Private => unreachable!("bulk prepare rejects Private mode"),
        }
        *bulk_custody = None;
        *install_prepared = false;
        *authorization_epoch = authorization_epoch
            .checked_add(1)
            .expect("bulk return preflight rejected terminal authorization epoch");
        prepared.resolved
    }

    /// SYSTEM MM 已固定 object window 后，resident authority 只按自己的 live
    /// claims 解析 exact page set。调用者提供的 `resolved_pages` 必须来自受信
    /// kernel path；即便如此，本方法仍逐页核对 identity/object index/scope/source，
    /// 并在完整 preflight 后一次保留，失败不留下部分 pin。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_dma_pin(
        &mut self,
        pin: DmaPinId,
        object: MemoryObjectId,
        first_object_page: u64,
        workspace: WorkspaceId,
        security_scope: SecurityScopeId,
        expected_security_class: MemorySecurityClass,
        expected_share: PageShareMode,
        resolved_pages: &[vm::ResolvedResidentPage],
    ) -> Result<PreparedResidentDmaPin, KernelStatus> {
        if pin.generation == 0
            || object.generation == 0
            || security_scope.raw() == 0
            || resolved_pages.is_empty()
            || resolved_pages.len() > MAX_RESIDENT_DMA_PIN_PAGES
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut pages = [None; MAX_RESIDENT_DMA_PIN_PAGES];
        let mut pin_hivebase_workspace = None;
        for (index, resolved) in resolved_pages.iter().copied().enumerate() {
            let page_id = resolved.resident_id();
            if pages[..index].iter().flatten().any(|page| {
                let page: &PreparedResidentDmaPage = page;
                page.resolved.resident_id() == page_id
            }) {
                return Err(KernelStatus::OperationDenied);
            }
            let page_slot = page_id.slot_for_authority() as usize;
            let Some(ResidentPageSlot::Live {
                generation,
                claims,
                resolved: found,
                backing_operation,
                hivebase_workspace,
                install_prepared,
                dma_pin_prepared,
                dma_pin,
                bulk_custody,
                ..
            }) = self.pages.get(page_slot)
            else {
                return Err(KernelStatus::StaleHandle);
            };
            let expected_object_page = first_object_page
                .checked_add(index as u64)
                .ok_or(KernelStatus::InvalidDescriptor)?;
            if *generation != page_id.generation_for_authority()
                || *found != resolved
                || claims.object != object
                || claims.object_page_index != expected_object_page
                || claims.workspace != workspace
                || claims.security_scope != security_scope
                || claims.security_class != expected_security_class
                || claims.share != expected_share
                || expected_security_class == MemorySecurityClass::SystemSecret
                || claims.source != ResidentPageSource::OwnedInitialized
                || *backing_operation == 0
                || *install_prepared
                || dma_pin_prepared.is_some()
                || dma_pin.is_some()
                || bulk_custody.is_some()
            {
                return Err(KernelStatus::OperationDenied);
            }
            match pin_hivebase_workspace {
                None => pin_hivebase_workspace = Some(*hivebase_workspace),
                Some(expected) if expected == *hivebase_workspace => {}
                Some(_) => return Err(KernelStatus::OperationDenied),
            }
            pages[index] = Some(PreparedResidentDmaPage {
                page_slot,
                generation: *generation,
                resolved,
                backing_operation: *backing_operation,
                hivebase_workspace: *hivebase_workspace,
            });
        }
        for page in pages.iter().flatten() {
            let ResidentPageSlot::Live {
                dma_pin_prepared, ..
            } = &mut self.pages[page.page_slot]
            else {
                unreachable!("pin preflight fixed exact live resident pages")
            };
            debug_assert!(dma_pin_prepared.is_none());
            *dma_pin_prepared = Some(pin);
        }
        Ok(PreparedResidentDmaPin {
            pin,
            page_count: resolved_pages.len(),
            pages,
        })
    }

    /// Reconstruct the move-only witness for an exact resident-page reservation that deliberately
    /// survived an uncertain HiveBase outcome. This does not create a second reservation: every
    /// page must still name the same pin in `dma_pin_prepared`, and all immutable MM claims and
    /// backing facts are rechecked before the witness is returned.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resume_prepared_dma_pin(
        &self,
        pin: DmaPinId,
        object: MemoryObjectId,
        first_object_page: u64,
        workspace: WorkspaceId,
        security_scope: SecurityScopeId,
        expected_security_class: MemorySecurityClass,
        expected_share: PageShareMode,
        resolved_pages: &[vm::ResolvedResidentPage],
    ) -> Result<PreparedResidentDmaPin, KernelStatus> {
        if pin.generation == 0
            || object.generation == 0
            || security_scope.raw() == 0
            || resolved_pages.is_empty()
            || resolved_pages.len() > MAX_RESIDENT_DMA_PIN_PAGES
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut pages = [None; MAX_RESIDENT_DMA_PIN_PAGES];
        let mut pin_hivebase_workspace = None;
        for (index, resolved) in resolved_pages.iter().copied().enumerate() {
            let page_id = resolved.resident_id();
            if pages[..index].iter().flatten().any(|page| {
                let page: &PreparedResidentDmaPage = page;
                page.resolved.resident_id() == page_id
            }) {
                return Err(KernelStatus::OperationDenied);
            }
            let page_slot = page_id.slot_for_authority() as usize;
            let Some(ResidentPageSlot::Live {
                generation,
                claims,
                resolved: found,
                backing_operation,
                hivebase_workspace,
                install_prepared,
                dma_pin_prepared,
                dma_pin,
                bulk_custody,
                ..
            }) = self.pages.get(page_slot)
            else {
                return Err(KernelStatus::StaleHandle);
            };
            let expected_object_page = first_object_page
                .checked_add(index as u64)
                .ok_or(KernelStatus::InvalidDescriptor)?;
            if *generation != page_id.generation_for_authority()
                || *found != resolved
                || claims.object != object
                || claims.object_page_index != expected_object_page
                || claims.workspace != workspace
                || claims.security_scope != security_scope
                || claims.security_class != expected_security_class
                || claims.share != expected_share
                || expected_security_class == MemorySecurityClass::SystemSecret
                || claims.source != ResidentPageSource::OwnedInitialized
                || *backing_operation == 0
                || *install_prepared
                || *dma_pin_prepared != Some(pin)
                || dma_pin.is_some()
                || bulk_custody.is_some()
            {
                return Err(KernelStatus::OperationDenied);
            }
            match pin_hivebase_workspace {
                None => pin_hivebase_workspace = Some(*hivebase_workspace),
                Some(expected) if expected == *hivebase_workspace => {}
                Some(_) => return Err(KernelStatus::OperationDenied),
            }
            pages[index] = Some(PreparedResidentDmaPage {
                page_slot,
                generation: *generation,
                resolved,
                backing_operation: *backing_operation,
                hivebase_workspace: *hivebase_workspace,
            });
        }
        Ok(PreparedResidentDmaPin {
            pin,
            page_count: resolved_pages.len(),
            pages,
        })
    }

    pub(crate) fn commit_dma_pin(&mut self, prepared: PreparedResidentDmaPin) {
        for page in prepared.pages[..prepared.page_count].iter().flatten() {
            let ResidentPageSlot::Live {
                generation,
                resolved,
                backing_operation,
                dma_pin_prepared,
                dma_pin,
                ..
            } = &mut self.pages[page.page_slot]
            else {
                unreachable!("pin commit requires exact live resident page")
            };
            assert_eq!(*generation, page.generation);
            assert_eq!(*resolved, page.resolved);
            assert_eq!(*backing_operation, page.backing_operation);
            assert_eq!(*dma_pin_prepared, Some(prepared.pin));
            assert!(dma_pin.is_none());
            *dma_pin_prepared = None;
            *dma_pin = Some(prepared.pin);
        }
    }

    pub(crate) fn abort_dma_pin(&mut self, prepared: PreparedResidentDmaPin) {
        for page in prepared.pages[..prepared.page_count].iter().flatten() {
            let ResidentPageSlot::Live {
                generation,
                resolved,
                dma_pin_prepared,
                dma_pin,
                ..
            } = &mut self.pages[page.page_slot]
            else {
                unreachable!("pin abort requires exact live resident page")
            };
            assert_eq!(*generation, page.generation);
            assert_eq!(*resolved, page.resolved);
            assert_eq!(*dma_pin_prepared, Some(prepared.pin));
            assert!(dma_pin.is_none());
            *dma_pin_prepared = None;
        }
    }

    pub(crate) fn prepare_dma_unpin(
        &self,
        pin: DmaPinId,
        resident_pages: &[vm::ResidentPageId],
    ) -> Result<PreparedResidentDmaUnpin, KernelStatus> {
        if pin.generation == 0
            || resident_pages.is_empty()
            || resident_pages.len() > MAX_RESIDENT_DMA_PIN_PAGES
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut pages = [None; MAX_RESIDENT_DMA_PIN_PAGES];
        for (index, page_id) in resident_pages.iter().copied().enumerate() {
            if resident_pages[..index].contains(&page_id) {
                return Err(KernelStatus::OperationDenied);
            }
            let page_slot = page_id.slot_for_authority() as usize;
            let Some(ResidentPageSlot::Live {
                generation,
                resolved,
                backing_operation,
                hivebase_workspace,
                install_prepared,
                dma_pin_prepared,
                dma_pin,
                bulk_custody,
                ..
            }) = self.pages.get(page_slot)
            else {
                return Err(KernelStatus::StaleHandle);
            };
            if *generation != page_id.generation_for_authority()
                || *install_prepared
                || dma_pin_prepared.is_some()
                || *dma_pin != Some(pin)
                || bulk_custody.is_some()
            {
                return Err(KernelStatus::OperationDenied);
            }
            pages[index] = Some(PreparedResidentDmaPage {
                page_slot,
                generation: *generation,
                resolved: *resolved,
                backing_operation: *backing_operation,
                hivebase_workspace: *hivebase_workspace,
            });
        }
        Ok(PreparedResidentDmaUnpin {
            pin,
            page_count: resident_pages.len(),
            pages,
        })
    }

    pub(crate) fn commit_dma_unpin(&mut self, prepared: PreparedResidentDmaUnpin) {
        for page in prepared.pages[..prepared.page_count].iter().flatten() {
            let ResidentPageSlot::Live {
                generation,
                resolved,
                backing_operation,
                dma_pin_prepared,
                dma_pin,
                ..
            } = &mut self.pages[page.page_slot]
            else {
                unreachable!("unpin commit requires exact live resident page")
            };
            assert_eq!(*generation, page.generation);
            assert_eq!(*resolved, page.resolved);
            assert_eq!(*backing_operation, page.backing_operation);
            assert!(dma_pin_prepared.is_none());
            assert_eq!(*dma_pin, Some(prepared.pin));
            *dma_pin = None;
        }
    }

    /// 回收 preflight 同时要求 exact page generation、exact backing operation、
    /// 零 attachment 与 HiveBase scrub receipt。private-owner 绑定不能靠 unmap
    /// 清除；只能随已擦除的整个 page identity 一起销毁。
    pub fn prepare_recycle(
        &self,
        page: vm::ResidentPageId,
        scrubbed: &ScrubbedResidentReceipt,
    ) -> Result<PreparedResidentRecycle, KernelStatus> {
        let page_slot = page.slot_for_authority() as usize;
        let Some(ResidentPageSlot::Live {
            generation,
            backing_operation,
            install_prepared,
            dma_pin_prepared,
            dma_pin,
            bulk_custody,
            attachments,
            ..
        }) = self.pages.get(page_slot)
        else {
            return Err(KernelStatus::StaleHandle);
        };
        if *generation != page.generation_for_authority() {
            return Err(KernelStatus::StaleHandle);
        }
        if scrubbed.page != page || scrubbed.backing_operation != *backing_operation {
            return Err(KernelStatus::OperationDenied);
        }
        if *install_prepared
            || dma_pin_prepared.is_some()
            || dma_pin.is_some()
            || bulk_custody.is_some()
            || attachments.iter().any(Option::is_some)
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedResidentRecycle {
            page_slot,
            generation: *generation,
            page,
            backing_operation: *backing_operation,
            teardown_key: None,
            next_generation: generation.checked_add(1),
        })
    }

    pub(crate) fn prepare_detached_recycle(
        &self,
        teardown_key: ResidentTeardownKey,
        page: vm::ResidentPageId,
        scrubbed: &ScrubbedResidentReceipt,
    ) -> Result<PreparedResidentRecycle, KernelStatus> {
        let page_slot = page.slot_for_authority() as usize;
        let Some(ResidentPageSlot::Detached { fact }) = self.pages.get(page_slot) else {
            return Err(KernelStatus::StaleHandle);
        };
        if fact.page() != page
            || fact.teardown_key() != teardown_key
            || fact.disposition() != ResidentDetachDispositionKind::RequiresScrub
            || fact.remaining_attachment_count() != 0
            || scrubbed.page != page
            || scrubbed.backing_operation != fact.backing_operation()
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(PreparedResidentRecycle {
            page_slot,
            generation: page.generation_for_authority(),
            page,
            backing_operation: fact.backing_operation(),
            teardown_key: Some(teardown_key),
            next_generation: page.generation_for_authority().checked_add(1),
        })
    }

    /// 不可失败回收提交。generation 可推进时回到 Vacant；耗尽时永久 Retired，
    /// 绝不 wrap 为旧 generation。
    pub fn commit_recycle(
        &mut self,
        prepared: PreparedResidentRecycle,
        scrubbed: ScrubbedResidentReceipt,
    ) {
        match (prepared.teardown_key, &self.pages[prepared.page_slot]) {
            (
                None,
                ResidentPageSlot::Live {
                    generation,
                    backing_operation,
                    dma_pin_prepared,
                    dma_pin,
                    bulk_custody,
                    attachments,
                    ..
                },
            ) => {
                assert_eq!(*generation, prepared.generation);
                assert_eq!(*backing_operation, prepared.backing_operation);
                assert_eq!(scrubbed.page, prepared.page);
                assert_eq!(scrubbed.backing_operation, prepared.backing_operation);
                assert!(dma_pin_prepared.is_none());
                assert!(dma_pin.is_none());
                assert!(bulk_custody.is_none());
                assert!(attachments.iter().all(Option::is_none));
            }
            (Some(teardown_key), ResidentPageSlot::Detached { fact }) => {
                assert_eq!(fact.page(), prepared.page);
                assert_eq!(fact.page().generation_for_authority(), prepared.generation);
                assert_eq!(fact.backing_operation(), prepared.backing_operation);
                assert_eq!(fact.teardown_key(), teardown_key);
                assert_eq!(
                    fact.disposition(),
                    ResidentDetachDispositionKind::RequiresScrub
                );
                assert_eq!(fact.remaining_attachment_count(), 0);
                assert_eq!(scrubbed.page, prepared.page);
                assert_eq!(scrubbed.backing_operation, prepared.backing_operation);
            }
            (None, _) => unreachable!("ordinary recycle preflight fixed a live resident page"),
            (Some(_), _) => {
                unreachable!("detached recycle preflight fixed an exact detached resident page")
            }
        }
        self.pages[prepared.page_slot] = match prepared.next_generation {
            Some(next_generation) => ResidentPageSlot::Vacant { next_generation },
            None => ResidentPageSlot::Retired,
        };
    }

    #[cfg(test)]
    fn attachment_count(&self, page: vm::ResidentPageId) -> usize {
        match self.pages[page.slot_for_authority() as usize] {
            ResidentPageSlot::Live { attachments, .. } => attachments.iter().flatten().count(),
            ResidentPageSlot::Detached { .. } => 0,
            _ => 0,
        }
    }

    #[cfg(test)]
    fn source(&self, page: vm::ResidentPageId) -> Option<ResidentPageSource> {
        match self.pages[page.slot_for_authority() as usize] {
            ResidentPageSlot::Live { claims, .. } => Some(claims.source),
            ResidentPageSlot::Detached { fact } => Some(fact.claims().source),
            _ => None,
        }
    }

    #[cfg(test)]
    fn is_detached(&self, page: vm::ResidentPageId) -> bool {
        matches!(
            self.pages[page.slot_for_authority() as usize],
            ResidentPageSlot::Detached { fact }
                if fact.page() == page
        )
    }

    /// recovery snapshot 使用的 HiveBase backing operation identity；不暴露地址。
    pub fn backing_operation(&self, page: vm::ResidentPageId) -> Option<u64> {
        match self.pages[page.slot_for_authority() as usize] {
            ResidentPageSlot::Live {
                backing_operation, ..
            } => Some(backing_operation),
            ResidentPageSlot::Detached { fact } => Some(fact.backing_operation()),
            _ => None,
        }
    }

    /// BootRootMaterializer/handoff 的 compact live snapshot。只有 exact boot-origin Live
    /// page 才有该事实；普通 fault/register page 不会被误收入 generation handoff。
    pub(crate) fn boot_fact(&self, page: vm::ResidentPageId) -> Option<BootResidentPageFact> {
        match self.pages.get(page.slot_for_authority() as usize)? {
            ResidentPageSlot::Live {
                generation,
                claims,
                resolved,
                backing_operation,
                boot_identity: Some(identity),
                content_operation,
                content_digest,
                seal_epoch,
                ..
            } if *generation == page.generation_for_authority() => Some(BootResidentPageFact {
                identity: *identity,
                page: *resolved,
                backing_operation: *backing_operation,
                content_operation: *content_operation,
                content_digest: *content_digest,
                source: claims.source,
                seal_epoch: *seal_epoch,
            }),
            _ => None,
        }
    }
}

/// MM 请求的安装形态。它只表达需求；page authority 的 live source 与
/// KernelMappingView 共同决定能否机械执行，不能靠 MM 选择此枚举绕过清零。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageMaterialization {
    /// 首次匿名/stack 页：必须是 fresh exclusive，kernel commit 清零整页。
    FreshAnonymousZero,
    /// 已保存 bytes 的 resident 页或 exact verified immutable backing。
    ExistingResident,
}

/// §2.19.7 InstallPage：reply 已固定目标进程与 GVA（不携带任意 pid/va）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallPage {
    /// 本 fault 页在视图对象内的页下标（必须精确等于 fault 页偏移）。
    pub object_page_index: u64,
    /// 最终权限：不得超过视图/对象天花板；X 只来自 sealed executable。
    pub final_permissions: MappingViewPerms,
    /// MM 认为当前有效的 mapping epoch（必须等于内核视图 epoch）。
    pub expected_mapping_epoch: u32,
    pub materialization: PageMaterialization,
    pub resident: ResidentPageHandle,
}

/// 安装 gate 收到的全部 kernel-stamped 事实。reply 固定 AS/GVA/thread；
/// `resident` 只是一项待 page authority 解析的 capability，不携带裸 `gpa`/`hpa`。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultInstallRequest {
    pub thread: ObjectRef,
    pub address_space: AddressSpaceId,
    pub mapping: MappingId,
    pub mapping_epoch: u32,
    pub fault_page_gva: u64,
    pub object_page_index: u64,
    pub final_permissions: MappingViewPerms,
    pub materialization: PageMaterialization,
    pub resident: ResidentPageHandle,
    pub(crate) expected_object: MemoryObjectId,
    pub(crate) expected_object_kind: MappingObjectKind,
    pub(crate) expected_share: PageShareMode,
    pub(crate) expected_security_class: MemorySecurityClass,
    pub(crate) expected_security_scope: SecurityScopeId,
    pub(crate) expected_workspace: WorkspaceId,
    pub charge_owner: ChargeOwner,
}

/// page authority 实际消费的机械字段子集。Fault path 的 Thread/FaultWait 绑定
/// 由外层 `FaultInstallCommit` 校验；Building path 不伪造一个不存在的 Thread。
#[derive(Clone, Copy)]
struct ResidentInstallRequest {
    address_space: AddressSpaceId,
    mapping: MappingId,
    mapping_epoch: u32,
    fault_page_gva: u64,
    object_page_index: u64,
    final_permissions: MappingViewPerms,
    materialization: PageMaterialization,
    resident: ResidentPageHandle,
    expected_object: MemoryObjectId,
    expected_object_kind: MappingObjectKind,
    expected_share: PageShareMode,
    expected_security_class: MemorySecurityClass,
    expected_security_scope: SecurityScopeId,
    expected_workspace: WorkspaceId,
    charge_owner: ChargeOwner,
}

impl ResidentInstallRequest {
    const fn from_fault(request: FaultInstallRequest) -> Self {
        Self {
            address_space: request.address_space,
            mapping: request.mapping,
            mapping_epoch: request.mapping_epoch,
            fault_page_gva: request.fault_page_gva,
            object_page_index: request.object_page_index,
            final_permissions: request.final_permissions,
            materialization: request.materialization,
            resident: request.resident,
            expected_object: request.expected_object,
            expected_object_kind: request.expected_object_kind,
            expected_share: request.expected_share,
            expected_security_class: request.expected_security_class,
            expected_security_scope: request.expected_security_scope,
            expected_workspace: request.expected_workspace,
            charge_owner: request.charge_owner,
        }
    }
}

/// Caller-supplied half of a resident observation. Only the lifecycle composite may treat the
/// current MappingRecord and VM leaf as authoritative.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResidentReclaimSite {
    pub(crate) page: vm::ResidentPageId,
    pub(crate) address_space: AddressSpaceId,
    pub(crate) record: MappingRecord,
    pub(crate) gva: u64,
    pub(crate) perms: vm::PagePerms,
}

/// Read-only page facts returned by resident authority. This is deliberately not a typed proof or
/// detachable capability; the outer lifecycle/VM multiset check must still succeed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResidentReclaimPageObservation {
    pub(crate) page: vm::ResidentPageId,
    pub(crate) object: MemoryObjectId,
    pub(crate) object_page_index: u64,
    pub(crate) resolved: vm::ResolvedResidentPage,
    pub(crate) backing_operation: u64,
    pub(crate) hivebase_workspace: WorkspaceResourceIdentity,
    pub(crate) boot_identity: Option<BootResidentPageIdentity>,
    pub(crate) content_operation: u64,
    pub(crate) content_digest: [u8; 32],
    pub(crate) seal_epoch: u64,
    pub(crate) share: PageShareMode,
    pub(crate) security_class: MemorySecurityClass,
    pub(crate) security_scope: SecurityScopeId,
    pub(crate) workspace: WorkspaceId,
    pub(crate) source: ResidentPageSource,
    pub(crate) disposition: ResidentDetachDispositionKind,
    pub(crate) detached_attachment_count: u32,
    pub(crate) remaining_attachment_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResidentReclaimAttachmentObservation {
    pub(crate) page: vm::ResidentPageId,
    pub(crate) address_space: AddressSpaceId,
    pub(crate) mapping: MappingId,
    pub(crate) mapping_epoch: u32,
    pub(crate) gva: u64,
    pub(crate) charge_owner: ChargeOwner,
}

#[allow(clippy::too_many_arguments)]
fn bulk_resident_attachments(
    owner_space: AddressSpaceId,
    owner_record: MappingRecord,
    owner_gva: u64,
    provider_space: AddressSpaceId,
    provider_record: MappingRecord,
    provider_gva: u64,
    mode: PageShareMode,
) -> Result<(ResidentAttachment, ResidentAttachment, u64), KernelStatus> {
    if mode == PageShareMode::Private
        || owner_space == provider_space
        || owner_record.id == provider_record.id
        || owner_record.generation == 0
        || provider_record.generation == 0
        || !owner_record.read
        || owner_record.execute
        || !provider_record.read
        || provider_record.execute
        || (mode == PageShareMode::WriteTransferred
            && (!owner_record.write || !provider_record.write))
        || owner_record.binding.object != provider_record.binding.object
        || owner_record.binding.kind != provider_record.binding.kind
        || owner_record.binding.share != provider_record.binding.share
        || owner_record.binding.security_class != provider_record.binding.security_class
        || owner_record.binding.security_scope != provider_record.binding.security_scope
        || owner_record.binding.workspace != provider_record.binding.workspace
        || owner_record.content_sealed != provider_record.content_sealed
        || owner_record.charge_owner.workspace != owner_record.binding.workspace
        || provider_record.charge_owner.workspace != provider_record.binding.workspace
        || !matches!(
            provider_record.population,
            crate::lifecycle::MappingPopulation::CustodyLatent
        )
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    vm::validate_page_range(owner_record.base, owner_record.size)
        .map_err(|_| KernelStatus::InvalidDescriptor)?;
    vm::validate_page_range(provider_record.base, provider_record.size)
        .map_err(|_| KernelStatus::InvalidDescriptor)?;
    if owner_gva & (vm::PAGE_SIZE - 1) != 0 || provider_gva & (vm::PAGE_SIZE - 1) != 0 {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let owner_end = owner_record
        .base
        .checked_add(owner_record.size)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    let provider_end = provider_record
        .base
        .checked_add(provider_record.size)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    if owner_gva < owner_record.base
        || owner_gva >= owner_end
        || provider_gva < provider_record.base
        || provider_gva >= provider_end
    {
        return Err(KernelStatus::OperationDenied);
    }
    let owner_object_page = owner_record
        .binding
        .object_page_base
        .checked_add((owner_gva - owner_record.base) / vm::PAGE_SIZE)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    let provider_object_page = provider_record
        .binding
        .object_page_base
        .checked_add((provider_gva - provider_record.base) / vm::PAGE_SIZE)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    if owner_object_page != provider_object_page {
        return Err(KernelStatus::OperationDenied);
    }
    Ok((
        ResidentAttachment {
            address_space: owner_space,
            mapping: owner_record.id,
            mapping_epoch: owner_record.generation,
            gva: owner_gva,
            charge_owner: owner_record.charge_owner,
        },
        ResidentAttachment {
            address_space: provider_space,
            mapping: provider_record.id,
            mapping_epoch: provider_record.generation,
            gva: provider_gva,
            charge_owner: provider_record.charge_owner,
        },
        owner_object_page,
    ))
}

pub(crate) fn reclaim_teardown_key_from_seed(
    seed: &PreparedAddressSpaceReclaimVmSeed,
) -> Result<ResidentTeardownKey, KernelStatus> {
    ResidentTeardownKey::new(
        seed.process(),
        seed.exit(),
        seed.lifecycle_epoch(),
        seed.address_space(),
    )
    .ok_or(KernelStatus::OperationDenied)
}

impl<const PAGES: usize, const ATTACHMENTS: usize> ResidentPageLifecycle
    for ResidentPageAuthority<PAGES, ATTACHMENTS>
{
    fn preflight_release(&self, site: ResidentReleaseSite) -> Result<(), KernelStatus> {
        self.prepare_release_at(site.page, site.address_space, site.gva)
            .map(|_| ())
    }

    fn commit_release(&mut self, site: ResidentReleaseSite) {
        let prepared = self
            .prepare_release_at(site.page, site.address_space, site.gva)
            .expect("same-gate resident release preflight must remain valid");
        ResidentPageAuthority::commit_release(self, prepared);
    }
}

/// production fault 回复的唯一副作用 gate。prepare 必须完成 capability、页代际、
/// PTE 空位、page-ref/charge reserve 与线程 FaultBlocked 的全部可失败预检；成功
/// 返回后，commit_install 与 publish_terminal 都必须不可失败并在同一内核临界区
/// 执行。commit_install 对 FreshAnonymousZero 先机械清零完整页，再负责 resident
/// attachment + PTE(V 最后发布) + TLB/I-cache；
/// publish_terminal 最后把 exact thread 从 FaultBlocked 放回 Ready/终止路径。
pub trait FaultInstallCommit {
    /// one-shot InstallPrepared token。不要求 Copy；正式 VM plan 必须被
    /// commit 消耗，防止同一 page ref/charge/PTE 计划重放。
    type Prepared;

    fn prepare_install(
        &mut self,
        request: FaultInstallRequest,
    ) -> Result<Self::Prepared, KernelStatus>;

    fn commit_install(&mut self, prepared: Self::Prepared);

    fn publish_terminal(&mut self, thread: ObjectRef, outcome: FaultReplyOutcome);
}

/// MM 的 typed 回复结果（§2.19.7 Install/Reject/Fail/Cancel）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultReplyResult {
    Install(InstallPage),
    Reject(MemoryViolationReason),
    Fail(FaultFailReason),
    Cancel,
}

/// 一次性 reply 的终态（内核机械校验通过后的结构化结果）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultReplyOutcome {
    Installed,
    Rejected(MemoryViolationReason),
    Failed(FaultFailReason),
    Cancelled,
}

/// 每 Thread 内嵌 FaultWait 槽的观察相位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultWaitPhase {
    /// 槽空闲/代际耗尽（thread 未注册或已释放）。
    Unbound,
    /// 已注册、无 pending fault。
    Bound,
    /// FaultBlocked：至多一个 pending fault。
    Pending,
    /// 上一个 fault 的终态（已被消费的 one-shot 结果，供观察）。
    Terminal(FaultReplyOutcome),
}

/// 注册 AS 的 fault 观察相位。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressSpaceFaultPhase {
    /// 未注册（本 authority 槽空闲或 generation 不匹配）。
    Vacant,
    Staged,
    Unpublished,
    Published,
    Frozen,
    PagerDead,
}

#[derive(Clone, Copy)]
struct AddressSpaceFaultSlot<const VIEWS: usize> {
    /// Vacant 时是 last-forbidden generation floor；Staged+ 时是 exact generation。
    generation: u32,
    phase: AddressSpaceFaultPhase,
    pager_mode: Option<InitialPagerMode>,
    owner: Option<ThreadKey>,
    owner_identity: Option<(ObjectRef, LifecycleEpoch, FaultOrigin)>,
    initial_view_digest: [u8; 32],
    initial_view_count: u32,
    /// 本 AS 当前 pending fault 数（budget 对账；terminal/reclaim 归还）。
    pending: u32,
    /// AS-local 视图 epoch 分配器（严格单调，不回落）。
    next_epoch: u32,
    views: [Option<KernelMappingView>; VIEWS],
}

impl<const VIEWS: usize> AddressSpaceFaultSlot<VIEWS> {
    const fn vacant() -> Self {
        Self::vacant_at(0, 1)
    }

    const fn vacant_at(generation: u32, next_epoch: u32) -> Self {
        Self {
            generation,
            phase: AddressSpaceFaultPhase::Vacant,
            pager_mode: None,
            owner: None,
            owner_identity: None,
            initial_view_digest: [0; 32],
            initial_view_count: 0,
            pending: 0,
            next_epoch,
            views: [None; VIEWS],
        }
    }
}

/// 内核铸造的 thread → fault 上下文绑定（bind_thread 注册；C3 在
/// StartCommit 发布 gate 内、从 lifecycle 权威的 kernel-stamped 事实构造）。
#[derive(Clone, Copy)]
struct FaultThreadBinding {
    thread: ThreadKey,
    process: ObjectRef,
    lifecycle_epoch: LifecycleEpoch,
    address_space: AddressSpaceId,
    origin: FaultOrigin,
    dispatchable: bool,
}

/// 一次 pending fault 的内核记录（dispatch 快照；身份与 epoch 全部来自
/// 注册对象，不是调用方自报）。fault 事实（PC/access/kind）只进入派发给
/// MM 的 FaultContext；内核 reply 校验只需要页/映射/epoch 快照。
#[derive(Clone, Copy)]
struct FaultRecord {
    binding: FaultThreadBinding,
    pager_epoch: PagerEpoch,
    mapping: MappingId,
    mapping_epoch: u32,
    fault_page_gva: u64,
    access: AccessKind,
    kind: FaultKind,
}

/// 每 Thread 内嵌的 FaultWait 槽（固定数组；fault 路径零临时分配）。
/// `generation` 是每槽单调 fault 代际：FaultId/FaultReplyHandle 由此产生，
/// stale/replay 按代际结构化拒绝。
#[derive(Clone, Copy)]
enum FaultWaitSlot {
    /// thread 未注册/已释放。两条代际独立单调：Thread generation 防 D90
    /// 后旧 ThreadKey 重绑，fault generation 防同一槽的一次性 reply 重放。
    Idle {
        next_thread_generation: u32,
        next_fault_generation: u32,
    },
    /// 已注册、无 pending fault；`next_fault_generation` 同代际计数器。
    Bound {
        binding: FaultThreadBinding,
        next_fault_generation: u32,
    },
    /// FaultBlocked：至多一个 pending fault。
    Pending {
        generation: u32,
        record: FaultRecord,
    },
    /// 已消费的 one-shot 终态（保留供观察；重复 reply = AlreadyCompleted）。
    Terminal {
        generation: u32,
        record: FaultRecord,
        outcome: FaultReplyOutcome,
    },
    Retired {
        last_thread_generation: u32,
    },
}

/// PAGER-1 内核侧 fault 派发权威。`THREADS`/`ADDRESS_SPACES`/`VIEWS` 是实现
/// 参数（production 容量由 C3 接入时按真实表核算）；每 Thread 内嵌一个
/// FaultWait 槽，fault 路径零临时分配。
pub struct FaultDispatchAuthority<
    const THREADS: usize,
    const ADDRESS_SPACES: usize,
    const VIEWS: usize,
> {
    capability_key: FaultReplyKeyState,
    threads: [FaultWaitSlot; THREADS],
    address_spaces: [AddressSpaceFaultSlot<VIEWS>; ADDRESS_SPACES],
}

/// 初始 view 集的线性 staged 证明。该 token 故意不实现 Clone/Copy/Serialize；
/// 它只能被本 authority 消费为 unpublished lease 或 abort。
pub(crate) struct InitialViewToken<const VIEWS: usize> {
    slot: u32,
    generation: u32,
    pager_mode: InitialPagerMode,
    digest: [u8; 32],
    count: u32,
    epochs: [u32; VIEWS],
}

/// 初始 view 集的线性 unpublished lease。只有消费该 lease 才能 publish 或 rollback。
pub(crate) struct UnpublishedViewLease<const VIEWS: usize> {
    slot: u32,
    generation: u32,
    pager_mode: InitialPagerMode,
    digest: [u8; 32],
    count: u32,
    epochs: [u32; VIEWS],
}

pub(crate) struct PreparedInitialPublish<const VIEWS: usize> {
    slot: u32,
    generation: u32,
    pager_mode: InitialPagerMode,
    digest: [u8; 32],
    count: u32,
    epochs: [u32; VIEWS],
    thread: ThreadKey,
    binding: FaultThreadBinding,
    next_fault_generation: u32,
}

impl<const VIEWS: usize> InitialViewToken<VIEWS> {
    pub(crate) fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub(crate) fn count(&self) -> u32 {
        self.count
    }
    pub(crate) fn epoch(&self, index: usize) -> Option<u32> {
        (index < self.count as usize)
            .then(|| self.epochs.get(index).copied())
            .flatten()
    }
}

impl<const VIEWS: usize> UnpublishedViewLease<VIEWS> {
    pub(crate) fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub(crate) fn count(&self) -> u32 {
        self.count
    }
    pub(crate) fn epoch(&self, index: usize) -> Option<u32> {
        (index < self.count as usize)
            .then(|| self.epochs.get(index).copied())
            .flatten()
    }
}

impl<const THREADS: usize, const ADDRESS_SPACES: usize, const VIEWS: usize>
    FaultDispatchAuthority<THREADS, ADDRESS_SPACES, VIEWS>
{
    pub const fn unarmed() -> Self {
        Self {
            capability_key: FaultReplyKeyState::Unarmed,
            threads: [FaultWaitSlot::Idle {
                next_thread_generation: 1,
                next_fault_generation: 1,
            }; THREADS],
            address_spaces: [AddressSpaceFaultSlot::vacant(); ADDRESS_SPACES],
        }
    }

    /// 一次性 arm：全零 key 和任何 re-arm 都 fail closed。
    pub fn arm(&mut self, capability_key: FaultCapabilityKey) -> Result<(), KernelStatus> {
        if capability_key.0.iter().all(|byte| *byte == 0) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        match self.capability_key {
            FaultReplyKeyState::Unarmed => {
                self.capability_key = FaultReplyKeyState::Armed(capability_key);
                Ok(())
            }
            FaultReplyKeyState::Armed(_) => Err(KernelStatus::AlreadyCompleted),
        }
    }

    fn armed_key(&self) -> Option<FaultCapabilityKey> {
        match self.capability_key {
            FaultReplyKeyState::Armed(key) => Some(key),
            FaultReplyKeyState::Unarmed => None,
        }
    }

    #[cfg(test)]
    fn armed_for_test() -> Self {
        let mut authority = Self::unarmed();
        authority.arm(FaultCapabilityKey::for_test()).unwrap();
        authority
    }

    #[cfg(test)]
    fn install_initial_fixture(
        &mut self,
        space: AddressSpaceId,
        binding: PagerBinding,
        views: &[KernelMappingView],
    ) -> Result<(), KernelStatus> {
        let token =
            self.prepare_initial_views(space, InitialPagerMode::ServicePager(binding), views)?;
        let lease = self.commit_initial_views(token);
        let owner_generation = match self.threads[3] {
            FaultWaitSlot::Idle {
                next_thread_generation,
                ..
            } => next_thread_generation,
            _ => return Err(KernelStatus::OperationDenied),
        };
        let prepared = self.preflight_publish_initial_views(
            &lease,
            ThreadKey::new(3, owner_generation).expect("test owner thread key"),
            ObjectRef::new(HandleType::Process, 0, 1).expect("test process"),
            LifecycleEpoch::new(3).expect("test lifecycle epoch"),
            FaultOrigin {
                subject: ExecutionSubject::User(UserId::new(10).expect("test user")),
                workspace: WorkspaceId::new(20).expect("test workspace"),
                package_instance: PackageInstanceId::new(30).expect("test package"),
            },
        )?;
        self.commit_publish_initial_views(lease, prepared);
        Ok(())
    }

    pub(crate) fn prepare_initial_views(
        &mut self,
        space: AddressSpaceId,
        pager_mode: InitialPagerMode,
        views: &[KernelMappingView],
    ) -> Result<InitialViewToken<VIEWS>, KernelStatus> {
        if !initial_pager_mode_is_well_formed(pager_mode, space)
            || views.is_empty()
            || views.len() > VIEWS
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let slot = self
            .address_spaces
            .get_mut(space.slot as usize)
            .ok_or(KernelStatus::InvalidHandle)?;
        if slot.phase != AddressSpaceFaultPhase::Vacant {
            return if slot.generation == space.generation {
                Err(KernelStatus::AlreadyCompleted)
            } else if slot.generation > space.generation {
                Err(KernelStatus::StaleHandle)
            } else {
                Err(KernelStatus::OperationDenied)
            };
        }
        if space.generation == 0 || space.generation <= slot.generation {
            return Err(KernelStatus::StaleHandle);
        }
        if slot.pending != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        let mut installed = [None; VIEWS];
        let mut next_epoch = slot.next_epoch;
        for (index, source) in views.iter().copied().enumerate() {
            let mut view = validate_new_view(source, &installed)?;
            if index > 0 && views[index - 1].mapping.raw() >= view.mapping.raw() {
                return Err(KernelStatus::InvalidDescriptor);
            }
            if next_epoch == u32::MAX {
                return Err(KernelStatus::ResourceExhausted);
            }
            view.epoch = next_epoch;
            next_epoch += 1;
            installed[index] = Some(view);
        }
        let epochs = installed_epochs(&installed);
        let digest = hash_initial_view_set(space, pager_mode, &installed, views.len(), &epochs);
        *slot = AddressSpaceFaultSlot {
            generation: space.generation,
            phase: AddressSpaceFaultPhase::Staged,
            pager_mode: Some(pager_mode),
            owner: None,
            owner_identity: None,
            initial_view_digest: digest,
            initial_view_count: views.len() as u32,
            pending: 0,
            next_epoch,
            views: installed,
        };
        Ok(InitialViewToken {
            slot: space.slot,
            generation: space.generation,
            pager_mode,
            digest,
            count: views.len() as u32,
            epochs,
        })
    }

    pub(crate) fn commit_initial_views(
        &mut self,
        token: InitialViewToken<VIEWS>,
    ) -> UnpublishedViewLease<VIEWS> {
        let slot = self
            .initial_slot_mut(
                token.slot,
                token.generation,
                token.pager_mode,
                token.digest,
                token.count,
            )
            .expect("commit initial views requires exact token identity");
        assert_eq!(slot.phase, AddressSpaceFaultPhase::Staged);
        assert_eq!(slot.pending, 0);
        assert!(slot.owner.is_none());
        assert!(slot.owner_identity.is_none());
        assert_eq!(installed_epochs(&slot.views), token.epochs);
        slot.phase = AddressSpaceFaultPhase::Unpublished;
        UnpublishedViewLease {
            slot: token.slot,
            generation: token.generation,
            pager_mode: token.pager_mode,
            digest: token.digest,
            count: token.count,
            epochs: token.epochs,
        }
    }

    pub(crate) fn initial_view(
        &self,
        token: &InitialViewToken<VIEWS>,
        mapping: MappingId,
    ) -> Result<KernelMappingView, KernelStatus> {
        let slot = self.initial_slot(
            token.slot,
            token.generation,
            token.pager_mode,
            token.digest,
            token.count,
        )?;
        if slot.phase != AddressSpaceFaultPhase::Staged {
            return Err(KernelStatus::StaleHandle);
        }
        slot.views
            .iter()
            .flatten()
            .copied()
            .find(|view| view.mapping == mapping)
            .ok_or(KernelStatus::InvalidHandle)
    }

    pub(crate) fn abort_initial_views(&mut self, token: InitialViewToken<VIEWS>) {
        let slot = self
            .initial_slot_mut(
                token.slot,
                token.generation,
                token.pager_mode,
                token.digest,
                token.count,
            )
            .expect("abort initial views requires exact token identity");
        assert_eq!(slot.phase, AddressSpaceFaultPhase::Staged);
        assert_eq!(slot.pending, 0);
        assert!(slot.owner.is_none());
        assert!(slot.owner_identity.is_none());
        assert_eq!(installed_epochs(&slot.views), token.epochs);
        let next_epoch = slot.next_epoch;
        *slot = AddressSpaceFaultSlot::vacant_at(token.generation.saturating_sub(1), next_epoch);
    }

    pub(crate) fn rollback_unpublished_views(&mut self, lease: UnpublishedViewLease<VIEWS>) {
        let slot = self
            .initial_slot_mut(
                lease.slot,
                lease.generation,
                lease.pager_mode,
                lease.digest,
                lease.count,
            )
            .expect("rollback unpublished views requires exact lease identity");
        assert_eq!(slot.phase, AddressSpaceFaultPhase::Unpublished);
        assert_eq!(slot.pending, 0);
        assert!(slot.owner.is_none());
        assert!(slot.owner_identity.is_none());
        assert_eq!(installed_epochs(&slot.views), lease.epochs);
        let next_epoch = slot.next_epoch;
        *slot = AddressSpaceFaultSlot::vacant_at(lease.generation.saturating_sub(1), next_epoch);
    }

    /// Effect-free publish preflight. The lease remains available for rollback on every error.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn preflight_publish_initial_views(
        &self,
        lease: &UnpublishedViewLease<VIEWS>,
        thread: ThreadKey,
        process: ObjectRef,
        lifecycle_epoch: LifecycleEpoch,
        origin: FaultOrigin,
    ) -> Result<PreparedInitialPublish<VIEWS>, KernelStatus> {
        let pager_mode = lease.pager_mode;
        if matches!(pager_mode, InitialPagerMode::ServicePager(_)) && self.armed_key().is_none() {
            return Err(KernelStatus::OperationDenied);
        }
        if thread.generation == 0
            || process.kind != HandleType::Process
            || process.generation == 0
            || lifecycle_epoch.raw() == 0
            || origin.workspace.raw() == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if let InitialPagerMode::BootWired { generation, role } = pager_mode {
            if origin.subject != (ExecutionSubject::BootRoot { generation, role }) {
                return Err(KernelStatus::OperationDenied);
            }
        }
        let slot = self.initial_slot(
            lease.slot,
            lease.generation,
            pager_mode,
            lease.digest,
            lease.count,
        )?;
        if slot.phase != AddressSpaceFaultPhase::Unpublished
            || installed_epochs(&slot.views) != lease.epochs
        {
            return Err(KernelStatus::StaleHandle);
        }
        if slot.pending != 0 || slot.owner.is_some() || slot.owner_identity.is_some() {
            return Err(KernelStatus::OperationDenied);
        }
        let Some(thread_slot) = self.threads.get(thread.slot as usize) else {
            return Err(KernelStatus::InvalidHandle);
        };
        let next_fault_generation = match *thread_slot {
            FaultWaitSlot::Idle {
                next_thread_generation,
                next_fault_generation,
            } if thread.generation == next_thread_generation => next_fault_generation,
            FaultWaitSlot::Idle { .. } => return Err(KernelStatus::StaleHandle),
            FaultWaitSlot::Retired { .. } => return Err(KernelStatus::ResourceExhausted),
            _ => return Err(KernelStatus::OperationDenied),
        };
        Ok(PreparedInitialPublish {
            slot: lease.slot,
            generation: lease.generation,
            pager_mode,
            digest: lease.digest,
            count: lease.count,
            epochs: lease.epochs,
            thread,
            binding: FaultThreadBinding {
                thread,
                process,
                lifecycle_epoch,
                address_space: AddressSpaceId {
                    slot: lease.slot,
                    generation: lease.generation,
                },
                origin,
                dispatchable: matches!(pager_mode, InitialPagerMode::ServicePager(_)),
            },
            next_fault_generation,
        })
    }

    /// Commit the already-preflighted publish. All fallible checks belong to preflight;
    /// consuming the lease here cannot lose the only rollback authority.
    pub(crate) fn commit_publish_initial_views(
        &mut self,
        lease: UnpublishedViewLease<VIEWS>,
        prepared: PreparedInitialPublish<VIEWS>,
    ) {
        assert_eq!(prepared.slot, lease.slot);
        assert_eq!(prepared.generation, lease.generation);
        assert_eq!(prepared.pager_mode, lease.pager_mode);
        assert_eq!(prepared.digest, lease.digest);
        assert_eq!(prepared.count, lease.count);
        assert_eq!(prepared.epochs, lease.epochs);
        assert_eq!(prepared.thread, prepared.binding.thread);
        assert_eq!(
            prepared.binding.address_space,
            AddressSpaceId {
                slot: lease.slot,
                generation: lease.generation,
            }
        );
        assert_eq!(
            prepared.binding.dispatchable,
            matches!(lease.pager_mode, InitialPagerMode::ServicePager(_))
        );
        let slot = self
            .initial_slot(
                lease.slot,
                lease.generation,
                lease.pager_mode,
                lease.digest,
                lease.count,
            )
            .expect("publish commit requires exact lease identity");
        assert_eq!(slot.phase, AddressSpaceFaultPhase::Unpublished);
        assert_eq!(installed_epochs(&slot.views), lease.epochs);
        assert_eq!(slot.pending, 0);
        assert!(slot.owner.is_none());
        assert!(slot.owner_identity.is_none());
        assert!(matches!(
            self.threads.get(prepared.thread.slot as usize),
            Some(FaultWaitSlot::Idle {
                next_thread_generation,
                next_fault_generation,
            }) if *next_thread_generation == prepared.thread.generation
                && *next_fault_generation == prepared.next_fault_generation
        ));
        let slot = self
            .initial_slot_mut(
                lease.slot,
                lease.generation,
                lease.pager_mode,
                lease.digest,
                lease.count,
            )
            .expect("publish commit follows exact preflight");
        slot.phase = AddressSpaceFaultPhase::Published;
        slot.owner = Some(prepared.thread);
        slot.owner_identity = Some((
            prepared.binding.process,
            prepared.binding.lifecycle_epoch,
            prepared.binding.origin,
        ));
        self.threads[prepared.thread.slot as usize] = FaultWaitSlot::Bound {
            binding: prepared.binding,
            next_fault_generation: prepared.next_fault_generation,
        };
    }

    fn initial_slot(
        &self,
        slot_index: u32,
        generation: u32,
        pager_mode: InitialPagerMode,
        digest: [u8; 32],
        count: u32,
    ) -> Result<&AddressSpaceFaultSlot<VIEWS>, KernelStatus> {
        let Some(slot) = self.address_spaces.get(slot_index as usize) else {
            return Err(KernelStatus::InvalidHandle);
        };
        if slot.generation != generation
            || slot.pager_mode != Some(pager_mode)
            || slot.initial_view_digest != digest
            || slot.initial_view_count != count
        {
            return Err(KernelStatus::StaleHandle);
        }
        Ok(slot)
    }

    fn initial_slot_mut(
        &mut self,
        slot_index: u32,
        generation: u32,
        pager_mode: InitialPagerMode,
        digest: [u8; 32],
        count: u32,
    ) -> Result<&mut AddressSpaceFaultSlot<VIEWS>, KernelStatus> {
        let Some(slot) = self.address_spaces.get_mut(slot_index as usize) else {
            return Err(KernelStatus::InvalidHandle);
        };
        if slot.generation != generation
            || slot.pager_mode != Some(pager_mode)
            || slot.initial_view_digest != digest
            || slot.initial_view_count != count
        {
            return Err(KernelStatus::StaleHandle);
        }
        Ok(slot)
    }

    /// 运行期安装一条视图（MM 铸造路径；C3）。epoch 由内核从 AS-local 单调
    /// 计数分配并随返回值交回 MM；冻结后拒绝。
    pub fn install_view(
        &mut self,
        space: AddressSpaceId,
        mut view: KernelMappingView,
    ) -> Result<KernelMappingView, KernelStatus> {
        let armed = self.armed_key().is_some();
        let slot = locate_registered_mut(&mut self.address_spaces, space)?;
        if slot.phase != AddressSpaceFaultPhase::Published
            || !matches!(slot.pager_mode, Some(InitialPagerMode::ServicePager(_)))
            || !armed
        {
            return Err(KernelStatus::OperationDenied);
        }
        if slot.next_epoch == u32::MAX {
            // epoch 空间耗尽：不回绕、不重复使用旧 epoch。
            return Err(KernelStatus::ResourceExhausted);
        }
        let valid = validate_new_view(view, &slot.views)?;
        let Some(index) = slot.views.iter().position(|item| item.is_none()) else {
            return Err(KernelStatus::ResourceExhausted);
        };
        view = valid;
        view.epoch = slot.next_epoch;
        slot.next_epoch += 1;
        slot.views[index] = Some(view);
        Ok(view)
    }

    /// 撤销一条视图（MM 铸造路径；C3）。撤销只移除派发源；pending fault 的
    /// Install reply 此后结构化失败（后到者失败、既有结果不被覆盖）。
    pub fn revoke_view(
        &mut self,
        space: AddressSpaceId,
        mapping: MappingId,
    ) -> Result<(), KernelStatus> {
        let armed = self.armed_key().is_some();
        let slot = locate_registered_mut(&mut self.address_spaces, space)?;
        if slot.phase != AddressSpaceFaultPhase::Published
            || !matches!(slot.pager_mode, Some(InitialPagerMode::ServicePager(_)))
            || !armed
        {
            return Err(KernelStatus::OperationDenied);
        }
        let Some(index) = slot
            .views
            .iter()
            .position(|item| item.is_some_and(|view| view.mapping == mapping))
        else {
            return Err(KernelStatus::InvalidHandle);
        };
        slot.views[index] = None;
        Ok(())
    }

    /// D90 freeze 提交（C3 在 freeze gate 内调用；幂等）。冻结后：新 fault
    /// 结构化拒绝、视图只读、pending fault 的 Install/Reject/Fail reply 以
    /// Cancelled 结构化失败（冻结先赢）、FaultWait 保留到 release_thread 回收。
    pub fn freeze_address_space(&mut self, space: AddressSpaceId) -> Result<(), KernelStatus> {
        let slot = locate_registered_mut(&mut self.address_spaces, space)?;
        if slot.phase == AddressSpaceFaultPhase::Frozen {
            return Ok(());
        }
        if !matches!(
            slot.phase,
            AddressSpaceFaultPhase::Published | AddressSpaceFaultPhase::PagerDead
        ) {
            return Err(KernelStatus::OperationDenied);
        }
        slot.phase = AddressSpaceFaultPhase::Frozen;
        Ok(())
    }

    /// pager 死亡（binding 失效）：pending FaultWait 全部保留（返回其数量），
    /// 后续 reply 以 ProviderDead 结构化失败，新 fault 拒绝派发；
    /// 内核经 `reclaim_fault` 回收。PAGER-1 不重建 binding（recovery 属 C3）。
    pub fn pager_died(&mut self, space: AddressSpaceId) -> Result<usize, KernelStatus> {
        let slot = locate_registered_mut(&mut self.address_spaces, space)?;
        if slot.phase == AddressSpaceFaultPhase::PagerDead
            && matches!(slot.pager_mode, Some(InitialPagerMode::ServicePager(_)))
        {
            return Ok(slot.pending as usize);
        }
        if slot.phase != AddressSpaceFaultPhase::Published
            || !matches!(slot.pager_mode, Some(InitialPagerMode::ServicePager(_)))
        {
            return Err(KernelStatus::OperationDenied);
        }
        slot.phase = AddressSpaceFaultPhase::PagerDead;
        Ok(slot.pending as usize)
    }

    /// D90 的 fault-domain generation 回收门。只有 exact AddressSpace 已冻结、
    /// pending fault 已结清，且所有 Thread FaultWait 都先解绑后，才允许撤下
    /// PagerBinding/视图并开放下一 generation。`pending == 0` 本身绝不构成
    /// 地址空间死亡事实。
    pub fn release_address_space(&mut self, space: AddressSpaceId) -> Result<(), KernelStatus> {
        let slot = locate_registered(&self.address_spaces, space)?;
        if slot.phase != AddressSpaceFaultPhase::Frozen || slot.pending != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        let thread_still_bound = self.threads.iter().any(|thread| match thread {
            FaultWaitSlot::Bound { binding, .. }
            | FaultWaitSlot::Pending {
                record: FaultRecord { binding, .. },
                ..
            }
            | FaultWaitSlot::Terminal {
                record: FaultRecord { binding, .. },
                ..
            } => binding.address_space == space,
            FaultWaitSlot::Idle { .. } | FaultWaitSlot::Retired { .. } => false,
        });
        if thread_still_bound {
            return Err(KernelStatus::OperationDenied);
        }
        let slot = &mut self.address_spaces[space.slot as usize];
        let next_epoch = slot.next_epoch;
        *slot = AddressSpaceFaultSlot::vacant_at(space.generation, next_epoch);
        Ok(())
    }

    /// 注册 AS 的 fault 观察相位（测试与 PM 观察用，不进 wire）。
    pub fn address_space_fault_phase(
        &self,
        space: AddressSpaceId,
    ) -> Result<AddressSpaceFaultPhase, KernelStatus> {
        let slot = locate_registered(&self.address_spaces, space)?;
        Ok(slot.phase)
    }

    /// 本 AS 当前 pending fault 数（budget 对账观察）。
    pub fn address_space_pending(&self, space: AddressSpaceId) -> Result<u32, KernelStatus> {
        let slot = locate_registered(&self.address_spaces, space)?;
        Ok(slot.pending)
    }

    /// 注册 thread → fault 上下文绑定（内核铸造路径；C3 在 StartCommit 发布
    /// gate 内、以 lifecycle 权威的 kernel-stamped 事实构造 identity 与
    /// origin，不接受调用方自报）。要求 AS 已注册且 generation 匹配；同一
    /// thread 重复注册幂等拒绝，槽占用/代际耗尽结构化拒绝。
    #[allow(clippy::too_many_arguments)]
    pub fn bind_thread(
        &mut self,
        thread: ThreadKey,
        process: ObjectRef,
        lifecycle_epoch: LifecycleEpoch,
        address_space: AddressSpaceId,
        origin: FaultOrigin,
    ) -> Result<(), KernelStatus> {
        if thread.generation == 0
            || process.kind != HandleType::Process
            || process.generation == 0
            || lifecycle_epoch.raw() == 0
            || origin.workspace.raw() == 0
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        // 仅能在同一已发布 owner 下绑定后续 thread；首 thread 不能绕过 publish gate。
        let Some(space_slot) = self.address_spaces.get(address_space.slot as usize) else {
            return Err(KernelStatus::InvalidHandle);
        };
        if space_slot.generation != address_space.generation {
            return Err(KernelStatus::StaleHandle);
        }
        if space_slot.phase != AddressSpaceFaultPhase::Published || self.armed_key().is_none() {
            return Err(KernelStatus::OperationDenied);
        }
        if !matches!(
            space_slot.pager_mode,
            Some(InitialPagerMode::ServicePager(_))
        ) || space_slot.owner_identity != Some((process, lifecycle_epoch, origin))
        {
            return Err(KernelStatus::OperationDenied);
        }
        let Some(slot) = self.threads.get_mut(thread.slot as usize) else {
            return Err(KernelStatus::InvalidHandle);
        };
        match *slot {
            FaultWaitSlot::Idle {
                next_thread_generation,
                next_fault_generation,
            } => {
                if thread.generation != next_thread_generation {
                    return Err(KernelStatus::StaleHandle);
                }
                *slot = FaultWaitSlot::Bound {
                    binding: FaultThreadBinding {
                        thread,
                        process,
                        lifecycle_epoch,
                        address_space,
                        origin,
                        dispatchable: true,
                    },
                    next_fault_generation,
                };
                Ok(())
            }
            FaultWaitSlot::Bound { binding, .. } if binding.thread == thread => {
                Err(KernelStatus::AlreadyCompleted)
            }
            FaultWaitSlot::Bound { .. }
            | FaultWaitSlot::Pending { .. }
            | FaultWaitSlot::Terminal { .. } => Err(KernelStatus::OperationDenied),
            FaultWaitSlot::Retired { .. } => Err(KernelStatus::ResourceExhausted),
        }
    }

    /// 释放 thread 槽（D90 finalize 的 fault 面；C3 在 release gate 内调用，
    /// 幂等）。pending fault 以 Cancelled 终态回收（FaultWait 不泄漏、不
    /// 无限等待）；Terminal 保留的终态随释放一并交回。
    pub fn release_thread(
        &mut self,
        thread: ThreadKey,
    ) -> Result<Option<FaultReplyOutcome>, KernelStatus> {
        enum Action {
            AlreadyFree,
            FreeBound {
                next_fault_generation: u32,
            },
            CancelPending {
                generation: u32,
                record: FaultRecord,
            },
            FreeTerminal {
                generation: u32,
                outcome: FaultReplyOutcome,
            },
            Foreign,
        }
        let action = match self.threads.get(thread.slot as usize) {
            None => return Err(KernelStatus::InvalidHandle),
            Some(FaultWaitSlot::Idle {
                next_thread_generation,
                ..
            }) if thread.generation < *next_thread_generation => Action::AlreadyFree,
            Some(FaultWaitSlot::Retired {
                last_thread_generation,
            }) if thread.generation == *last_thread_generation => Action::AlreadyFree,
            Some(FaultWaitSlot::Bound {
                binding,
                next_fault_generation,
            }) if binding.thread == thread => Action::FreeBound {
                next_fault_generation: *next_fault_generation,
            },
            Some(FaultWaitSlot::Pending { generation, record })
                if record.binding.thread == thread =>
            {
                Action::CancelPending {
                    generation: *generation,
                    record: *record,
                }
            }
            Some(FaultWaitSlot::Terminal {
                generation,
                record,
                outcome,
            }) if record.binding.thread == thread => Action::FreeTerminal {
                generation: *generation,
                outcome: *outcome,
            },
            Some(_) => Action::Foreign,
        };
        match action {
            Action::AlreadyFree => Ok(None),
            Action::FreeBound {
                next_fault_generation,
            } => {
                self.threads[thread.slot as usize] =
                    released_fault_slot(thread.generation, next_fault_generation);
                Ok(None)
            }
            Action::CancelPending { generation, record } => {
                self.decrement_pending(record.binding.address_space);
                self.threads[thread.slot as usize] =
                    released_fault_slot_after_fault(record.binding.thread.generation, generation);
                Ok(Some(FaultReplyOutcome::Cancelled))
            }
            Action::FreeTerminal {
                generation,
                outcome,
            } => {
                self.threads[thread.slot as usize] =
                    released_fault_slot_after_fault(thread.generation, generation);
                Ok(Some(outcome))
            }
            Action::Foreign => Err(KernelStatus::StaleHandle),
        }
    }

    /// fault 派发（C3 在 trap 内、Running → FaultBlocked 的同一 gate 调用）。
    ///
    /// 调用方只提供 trap 事实与 thread 路由键；Process/Thread/AddressSpace/
    /// pager/mapping/epoch/origin/charge owner 全部由内核从注册对象与视图
    /// 生成。判定顺序：supervisor 永不派发 → thread/AS 注册 → 冻结/pager
    /// 存活 → budget → view 命中与 MaxPermissions；不派发的 fault 走内核
    /// MemoryViolation 决策或结构化拒绝，不产生 IPC、不占用 FaultWait 槽。
    pub fn dispatch_fault(
        &mut self,
        thread: ThreadKey,
        fault_page_gva: u64,
        instruction_pc: u64,
        access: AccessKind,
        kind: FaultKind,
        supervisor: bool,
    ) -> DispatchDecision {
        if supervisor {
            // 内核态 fault 永远不能伪装成用户 fault 派发给 MM。
            return DispatchDecision::Violation(MemoryViolationReason::SupervisorFault);
        }
        // —— 判定（全只读，无 mutation）——
        enum Ready {
            Fresh(FaultThreadBinding, u32),
            Next(FaultThreadBinding, u32),
        }
        let ready = match self.threads.get(thread.slot as usize) {
            None | Some(FaultWaitSlot::Idle { .. }) | Some(FaultWaitSlot::Retired { .. }) => {
                return DispatchDecision::Rejected(FaultRejectReason::ThreadNotBound);
            }
            Some(FaultWaitSlot::Bound {
                binding,
                next_fault_generation,
            }) => {
                if binding.thread != thread {
                    return DispatchDecision::Rejected(FaultRejectReason::ThreadNotBound);
                }
                if !binding.dispatchable {
                    return DispatchDecision::BootstrapInvariant;
                }
                Ready::Fresh(*binding, *next_fault_generation)
            }
            Some(FaultWaitSlot::Pending { record, .. }) => {
                if record.binding.thread != thread {
                    return DispatchDecision::Rejected(FaultRejectReason::ThreadNotBound);
                }
                return DispatchDecision::Rejected(FaultRejectReason::ThreadFaultPending);
            }
            Some(FaultWaitSlot::Terminal {
                generation, record, ..
            }) => {
                if record.binding.thread != thread {
                    return DispatchDecision::Rejected(FaultRejectReason::ThreadNotBound);
                }
                Ready::Next(record.binding, *generation)
            }
        };
        let (binding, generation) = match ready {
            Ready::Fresh(binding, generation) => (binding, generation),
            Ready::Next(binding, generation) => {
                let Some(next) = generation.checked_add(1) else {
                    // 代际空间耗尽：保持 exact Terminal 供 D90 释放，不能在
                    // live Thread 尚未 finalize 时把 binding 静默改成 Retired。
                    return DispatchDecision::Rejected(FaultRejectReason::BudgetExhausted);
                };
                (binding, next)
            }
        };
        if generation == u32::MAX {
            // 最后一个可用代际留给 slot 生命周期边界，不签发 fault。
            return DispatchDecision::Rejected(FaultRejectReason::BudgetExhausted);
        }
        let space_slot = match self.address_spaces.get(binding.address_space.slot as usize) {
            Some(slot)
                if slot.generation == binding.address_space.generation
                    && matches!(
                        slot.phase,
                        AddressSpaceFaultPhase::Published
                            | AddressSpaceFaultPhase::Frozen
                            | AddressSpaceFaultPhase::PagerDead
                    ) =>
            {
                slot
            }
            _ => return DispatchDecision::Rejected(FaultRejectReason::SpaceNotBound),
        };
        if !matches!(
            space_slot.pager_mode,
            Some(InitialPagerMode::ServicePager(_))
        ) {
            return DispatchDecision::BootstrapInvariant;
        }
        if self.armed_key().is_none() {
            return DispatchDecision::Rejected(FaultRejectReason::ReplyKeyUnarmed);
        }
        if space_slot.phase == AddressSpaceFaultPhase::Frozen {
            return DispatchDecision::Rejected(FaultRejectReason::SpaceFrozen);
        }
        if space_slot.phase == AddressSpaceFaultPhase::PagerDead {
            return DispatchDecision::Rejected(FaultRejectReason::PagerDead);
        }
        // view 判定先于 budget：Violation 是既决事实，与资源状态无关--
        // 随机地址/超权限无论 budget 是否耗尽都得到同一类别（不泄漏
        // budget 状态，也不让资源耗尽改变进程违规的归因）。
        let view = match self.classify_fault(binding.address_space, fault_page_gva, access) {
            Ok(view) => view,
            Err(reason) => return DispatchDecision::Violation(reason),
        };
        let service_binding = match space_slot.pager_mode {
            Some(InitialPagerMode::ServicePager(binding)) => binding,
            _ => unreachable!("dispatch requires ServicePager mode"),
        };
        let budget = service_binding.budget;
        if budget.per_thread == 0
            || budget.per_address_space == 0
            || space_slot.pending >= budget.per_address_space
        {
            return DispatchDecision::Rejected(FaultRejectReason::BudgetExhausted);
        }
        // —— 提交（同一 gate 内一次完成）——
        let fault = FaultId {
            slot: thread.slot,
            generation,
        };
        let record = FaultRecord {
            binding,
            pager_epoch: service_binding.epoch,
            mapping: view.mapping,
            mapping_epoch: view.epoch,
            fault_page_gva: fault_page_gva & !(PAGE_SIZE - 1),
            access,
            kind,
        };
        let pager_epoch = record.pager_epoch;
        let reply_key = self.armed_key().expect("dispatch requires armed reply key");
        let thread_slot = &mut self.threads[thread.slot as usize];
        *thread_slot = FaultWaitSlot::Pending { generation, record };
        let space_slot = &mut self.address_spaces[binding.address_space.slot as usize];
        debug_assert!(space_slot.pending < u32::MAX);
        space_slot.pending += 1;
        DispatchDecision::Dispatched(FaultContext {
            fault,
            process: binding.process,
            lifecycle_epoch: binding.lifecycle_epoch,
            thread: ObjectRef::new(HandleType::Thread, thread.slot, thread.generation)
                .expect("matched binding carries a non-zero thread generation"),
            address_space: binding.address_space,
            pager_epoch,
            mapping: view.mapping,
            mapping_epoch: view.epoch,
            fault_page_gva: record.fault_page_gva,
            instruction_pc,
            access: record.access,
            kind: record.kind,
            origin: binding.origin,
            charge_owner: view.charge_owner,
            reply: FaultReplyHandle::from_fault(
                reply_key,
                fault,
                service_binding.pager,
                binding.address_space,
            ),
        })
    }

    /// 一次性 fault 回复（C3 把 MM 的 typed 结果送回；唯一 terminal 线性化
    /// 点）。stale/duplicate/replay 结构化拒绝且不改变已消费状态；pager
    /// 死亡/freeze/撤销竞争后到者失败、既有结果不被覆盖。
    pub fn reply_fault_authorized<C: FaultInstallCommit>(
        &mut self,
        caller: ObjectRef,
        handle: FaultReplyHandle,
        result: FaultReplyResult,
        commit: &mut C,
    ) -> Result<FaultReplyOutcome, KernelStatus> {
        let Some(reply_key) = self.armed_key() else {
            return Err(KernelStatus::OperationDenied);
        };
        // one-shot 状态检查（先只读，不消费）。即使 generation 猜中，也必须
        // 先通过 exact pager + MAC 校验，不能用错误类别充当 capability oracle。
        let (generation, record, already_terminal) = match self.threads.get(handle.slot as usize) {
            None => return Err(KernelStatus::InvalidHandle),
            Some(FaultWaitSlot::Pending { generation, record })
                if *generation == handle.generation =>
            {
                (*generation, *record, false)
            }
            Some(FaultWaitSlot::Pending { .. }) => return Err(KernelStatus::StaleHandle),
            Some(FaultWaitSlot::Terminal {
                generation, record, ..
            }) if *generation == handle.generation => (*generation, *record, true),
            Some(_) => return Err(KernelStatus::StaleHandle),
        };
        let binding =
            match self.address_spaces[record.binding.address_space.slot as usize].pager_mode {
                Some(InitialPagerMode::ServicePager(binding)) => binding,
                _ => return Err(KernelStatus::StaleHandle),
            };
        if caller != binding.pager
            || !fault_reply_authenticator_matches(
                reply_key,
                handle,
                binding.pager,
                record.binding.address_space,
            )
        {
            return Err(KernelStatus::OperationDenied);
        }
        if already_terminal {
            return Err(KernelStatus::AlreadyCompleted);
        }
        // binding/AS 当前事实重查（dispatch 快照 vs 内核现状）。
        let space_slot = match self
            .address_spaces
            .get(record.binding.address_space.slot as usize)
        {
            Some(slot)
                if slot.generation == record.binding.address_space.generation
                    && matches!(
                        slot.phase,
                        AddressSpaceFaultPhase::Published
                            | AddressSpaceFaultPhase::Frozen
                            | AddressSpaceFaultPhase::PagerDead
                    ) =>
            {
                slot
            }
            _ => return Err(KernelStatus::StaleHandle),
        };
        if space_slot.phase == AddressSpaceFaultPhase::PagerDead {
            // pager 死亡后 binding 失效：FaultWait 保留，reply 结构化失败。
            return Err(KernelStatus::ProviderDead);
        }
        let (outcome, prepared_install) = match result {
            // MM 的 Cancel 与内核终态合意：冻结与否都消费 one-shot。
            FaultReplyResult::Cancel => (FaultReplyOutcome::Cancelled, None),
            other => {
                if space_slot.phase == AddressSpaceFaultPhase::Frozen {
                    // freeze 先赢：Install/Reject/Fail 以 Cancelled 结构化
                    // 失败，FaultWait 保留到 release_thread 回收。
                    return Err(KernelStatus::Cancelled);
                }
                match other {
                    FaultReplyResult::Install(install) => {
                        // mapping/revoke 竞争：视图必须仍覆盖该 fault 页且
                        // 仍是同一 mapping/epoch；后到者失败，不覆盖既有结果。
                        let Some(view) = locate_view(&space_slot.views, record.fault_page_gva)
                        else {
                            return Err(KernelStatus::OperationDenied);
                        };
                        if view.mapping != record.mapping {
                            return Err(KernelStatus::OperationDenied);
                        }
                        if view.epoch != record.mapping_epoch {
                            // 已撤销+重装（epoch 前进）：reply 引用旧 mapping。
                            return Err(KernelStatus::StaleHandle);
                        }
                        if install.expected_mapping_epoch != view.epoch {
                            return Err(KernelStatus::StaleHandle);
                        }
                        validate_install(&view, record.fault_page_gva, record.access, &install)?;
                        let thread = ObjectRef::new(
                            HandleType::Thread,
                            record.binding.thread.slot,
                            record.binding.thread.generation,
                        )
                        .expect("bound thread generation is non-zero");
                        let prepared = commit.prepare_install(FaultInstallRequest {
                            thread,
                            address_space: record.binding.address_space,
                            mapping: record.mapping,
                            mapping_epoch: record.mapping_epoch,
                            fault_page_gva: record.fault_page_gva,
                            object_page_index: install.object_page_index,
                            final_permissions: install.final_permissions,
                            materialization: install.materialization,
                            resident: install.resident,
                            expected_object: view.object,
                            expected_object_kind: view.kind,
                            expected_share: view.share,
                            expected_security_class: view.security_class,
                            expected_security_scope: view.security_scope,
                            expected_workspace: view.workspace,
                            charge_owner: view.charge_owner,
                        })?;
                        (FaultReplyOutcome::Installed, Some(prepared))
                    }
                    FaultReplyResult::Reject(reason) => {
                        // SupervisorFault 与 SpaceUnbound 是内核配置/陷入面事实：
                        // 前者从不派发，后者也不形成进程违规。即使 exact pager
                        // 持有合法 reply，也不能伪造这两类 kernel-stamped reason。
                        if matches!(
                            reason,
                            MemoryViolationReason::SupervisorFault
                                | MemoryViolationReason::SpaceUnbound
                        ) {
                            return Err(KernelStatus::OperationDenied);
                        }
                        (FaultReplyOutcome::Rejected(reason), None)
                    }
                    FaultReplyResult::Fail(reason) => (FaultReplyOutcome::Failed(reason), None),
                    FaultReplyResult::Cancel => unreachable!("Cancel handled above"),
                }
            }
        };
        if let Some(prepared) = prepared_install {
            // prepare 成功后不再执行任何可失败步骤。PTE/page ref/charge/TLB/
            // I-cache 在 FaultWait terminal 与 wake 发布前一次提交。
            commit.commit_install(prepared);
        }
        self.terminalize(handle.slot as usize, generation, record, outcome);
        let thread = ObjectRef::new(
            HandleType::Thread,
            record.binding.thread.slot,
            record.binding.thread.generation,
        )
        .expect("bound thread generation is non-zero");
        commit.publish_terminal(thread, outcome);
        Ok(outcome)
    }

    /// host fixture compatibility：用严格检查 claims 的内存 gate 证明 fault
    /// 状态机；production 不编译此入口，因而不可能绕过真实 PTE commit。
    #[cfg(test)]
    pub fn reply_fault(
        &mut self,
        handle: FaultReplyHandle,
        result: FaultReplyResult,
    ) -> Result<FaultReplyOutcome, KernelStatus> {
        if handle.slot as usize >= THREADS {
            return Err(KernelStatus::InvalidHandle);
        }
        let caller = self
            .threads
            .get(handle.slot as usize)
            .and_then(|slot| match slot {
                FaultWaitSlot::Pending { record, .. } | FaultWaitSlot::Terminal { record, .. } => {
                    match self.address_spaces[record.binding.address_space.slot as usize].pager_mode
                    {
                        Some(InitialPagerMode::ServicePager(binding)) => Some(binding.pager),
                        _ => None,
                    }
                }
                _ => None,
            })
            .ok_or(KernelStatus::StaleHandle)?;
        let mut gate = TestFaultInstallCommit::default();
        self.reply_fault_authorized(caller, handle, result, &mut gate)
    }

    /// 内核回收一个仍 pending 的 fault（pager 死亡/binding 失效后的恢复面；
    /// 不无限等待）。只有 pending 可回收；已消费终态 = AlreadyCompleted。
    #[allow(dead_code)] // C3 D90/pager-death 路由接入后的唯一回收点。
    pub(crate) fn reclaim_fault_with<C: FaultInstallCommit>(
        &mut self,
        handle: FaultReplyHandle,
        commit: &mut C,
    ) -> Result<FaultReplyOutcome, KernelStatus> {
        let (generation, record) = match self.threads.get(handle.slot as usize) {
            None => return Err(KernelStatus::InvalidHandle),
            Some(FaultWaitSlot::Pending { generation, record })
                if *generation == handle.generation =>
            {
                (*generation, *record)
            }
            Some(FaultWaitSlot::Pending { .. }) => return Err(KernelStatus::StaleHandle),
            Some(FaultWaitSlot::Terminal { generation, .. })
                if *generation == handle.generation =>
            {
                return Err(KernelStatus::AlreadyCompleted);
            }
            Some(_) => return Err(KernelStatus::StaleHandle),
        };
        self.terminalize(
            handle.slot as usize,
            generation,
            record,
            FaultReplyOutcome::Cancelled,
        );
        let thread = ObjectRef::new(
            HandleType::Thread,
            record.binding.thread.slot,
            record.binding.thread.generation,
        )
        .expect("bound thread generation is non-zero");
        commit.publish_terminal(thread, FaultReplyOutcome::Cancelled);
        Ok(FaultReplyOutcome::Cancelled)
    }

    #[cfg(test)]
    pub fn reclaim_fault(
        &mut self,
        handle: FaultReplyHandle,
    ) -> Result<FaultReplyOutcome, KernelStatus> {
        let mut gate = TestFaultInstallCommit::default();
        self.reclaim_fault_with(handle, &mut gate)
    }

    /// 每 Thread FaultWait 槽的观察相位（测试与 PM 观察用，不进 wire）。
    pub fn fault_state(&self, thread: ThreadKey) -> Result<FaultWaitPhase, KernelStatus> {
        let Some(slot) = self.threads.get(thread.slot as usize) else {
            return Err(KernelStatus::InvalidHandle);
        };
        match slot {
            FaultWaitSlot::Idle {
                next_thread_generation,
                ..
            } if thread.generation <= *next_thread_generation => Ok(FaultWaitPhase::Unbound),
            FaultWaitSlot::Retired {
                last_thread_generation,
            } if thread.generation <= *last_thread_generation => Ok(FaultWaitPhase::Unbound),
            FaultWaitSlot::Bound { binding, .. } if binding.thread == thread => {
                Ok(FaultWaitPhase::Bound)
            }
            FaultWaitSlot::Pending { record, .. } if record.binding.thread == thread => {
                Ok(FaultWaitPhase::Pending)
            }
            FaultWaitSlot::Terminal {
                outcome, record, ..
            } if record.binding.thread == thread => Ok(FaultWaitPhase::Terminal(*outcome)),
            _ => Err(KernelStatus::StaleHandle),
        }
    }

    /// pending fault 的唯一 terminal 线性化点：消费 one-shot、AS budget 归还。
    fn terminalize(
        &mut self,
        thread_slot: usize,
        generation: u32,
        record: FaultRecord,
        outcome: FaultReplyOutcome,
    ) {
        self.decrement_pending(record.binding.address_space);
        self.threads[thread_slot] = FaultWaitSlot::Terminal {
            generation,
            record,
            outcome,
        };
    }

    fn decrement_pending(&mut self, space: AddressSpaceId) {
        let slot = self
            .address_spaces
            .get_mut(space.slot as usize)
            .expect("pending fault must reference an in-range AddressSpace");
        assert_eq!(
            slot.generation, space.generation,
            "stale fault must not debit a reused AddressSpace generation"
        );
        assert!(
            matches!(
                slot.phase,
                AddressSpaceFaultPhase::Published
                    | AddressSpaceFaultPhase::Frozen
                    | AddressSpaceFaultPhase::PagerDead
            ),
            "pending fault cannot outlive its AddressSpace registration"
        );
        slot.pending = slot
            .pending
            .checked_sub(1)
            .expect("pending fault accounting underflow");
    }

    /// 派发前的机械判定：地址页是否落在某条 view 内且 access 未超
    /// MaxPermissions。只读判定，不产生任何 mutation/IPC。
    ///
    /// 注意类别归因：AS 未注册/代际不匹配是**内核配置面契约破坏**，
    /// 与"进程触碰未授权地址"的既决违规不同--返回
    /// [`MemoryViolationReason::SpaceUnbound`] 供调用者区分（不得据此把
    /// 内核接线错误当成进程违规处置）。dispatch_fault 内部在调用本判定
    /// 前已完成 AS 注册检查，正常路径不会触达该分支。
    pub fn classify_fault(
        &self,
        space: AddressSpaceId,
        gva: u64,
        access: AccessKind,
    ) -> Result<KernelMappingView, MemoryViolationReason> {
        let slot = match self.address_spaces.get(space.slot as usize) {
            Some(slot)
                if slot.generation == space.generation
                    && matches!(
                        slot.phase,
                        AddressSpaceFaultPhase::Published
                            | AddressSpaceFaultPhase::Frozen
                            | AddressSpaceFaultPhase::PagerDead
                    ) =>
            {
                slot
            }
            _ => return Err(MemoryViolationReason::SpaceUnbound),
        };
        let page = gva & !(PAGE_SIZE - 1);
        let Some(view) = locate_view(&slot.views, page) else {
            return Err(MemoryViolationReason::AddressNotInView);
        };
        if !view.max_perms.allows(access) {
            return Err(MemoryViolationReason::MaxPermissionsExceeded {
                access,
                allowed: view.max_perms,
            });
        }
        Ok(view)
    }
}

fn fault_reply_authenticator(
    key: FaultCapabilityKey,
    fault: FaultId,
    pager: ObjectRef,
    address_space: AddressSpaceId,
) -> [u8; 16] {
    let mut hasher = blake3::Hasher::new_keyed(&key.0);
    hasher.update(b"ScriptOS/FaultReplyCapability/v1\0");
    hasher.update(&fault.slot.to_le_bytes());
    hasher.update(&fault.generation.to_le_bytes());
    hasher.update(&(pager.kind as u16).to_le_bytes());
    hasher.update(&pager.slot.to_le_bytes());
    hasher.update(&pager.generation.to_le_bytes());
    hasher.update(&address_space.slot.to_le_bytes());
    hasher.update(&address_space.generation.to_le_bytes());
    let digest = hasher.finalize();
    let mut authenticator = [0u8; 16];
    authenticator.copy_from_slice(&digest.as_bytes()[..16]);
    authenticator
}

fn fault_reply_authenticator_matches(
    key: FaultCapabilityKey,
    handle: FaultReplyHandle,
    pager: ObjectRef,
    address_space: AddressSpaceId,
) -> bool {
    let expected = fault_reply_authenticator(
        key,
        FaultId {
            slot: handle.slot,
            generation: handle.generation,
        },
        pager,
        address_space,
    );
    constant_time_eq::constant_time_eq_16(&expected, &handle.authenticator)
}

#[cfg(test)]
#[derive(Default)]
struct TestFaultInstallCommit {
    committed: bool,
    zeroed: bool,
    required_zero: bool,
}

fn boot_content_policy_matches_claims(
    policy: BootResidentContentPolicy,
    claims: BootResidentClaims,
) -> bool {
    match policy {
        BootResidentContentPolicy::ZeroPrivate => {
            matches!(
                claims.kind,
                MappingObjectKind::Anonymous | MappingObjectKind::Stack
            ) && claims.share == PageShareMode::Private
        }
        BootResidentContentPolicy::CopyPrivate {
            root_image_digest,
            source_offset,
            source_bytes,
        } => {
            claims.kind == MappingObjectKind::Anonymous
                && claims.share == PageShareMode::Private
                && claims.security_class == MemorySecurityClass::Ordinary
                && !root_image_digest.iter().all(|byte| *byte == 0)
                && source_bytes != 0
                && source_bytes as u64 <= vm::PAGE_SIZE
                && source_offset.checked_add(source_bytes as u64).is_some()
        }
        BootResidentContentPolicy::CopySealed {
            root_image_digest,
            source_offset,
            source_bytes,
        } => {
            claims.kind == MappingObjectKind::SealedPackage
                && claims.share == PageShareMode::ReadBorrowed
                && claims.security_class == MemorySecurityClass::Ordinary
                && !root_image_digest.iter().all(|byte| *byte == 0)
                && source_bytes != 0
                && source_bytes as u64 <= vm::PAGE_SIZE
                && source_offset.checked_add(source_bytes as u64).is_some()
        }
    }
}

fn required_resident_source(
    materialization: PageMaterialization,
    object_kind: MappingObjectKind,
) -> Option<ResidentPageSource> {
    match (materialization, object_kind) {
        (
            PageMaterialization::FreshAnonymousZero,
            MappingObjectKind::Anonymous | MappingObjectKind::Stack,
        ) => Some(ResidentPageSource::FreshExclusiveUninitialized),
        (
            PageMaterialization::ExistingResident,
            MappingObjectKind::Anonymous | MappingObjectKind::Stack,
        ) => Some(ResidentPageSource::OwnedInitialized),
        (
            PageMaterialization::ExistingResident,
            MappingObjectKind::SealedPackage | MappingObjectKind::FileRevision,
        ) => Some(ResidentPageSource::VerifiedImmutable),
        (PageMaterialization::FreshAnonymousZero, _) => None,
    }
}

fn resident_source_matches(request: &ResidentInstallRequest, source: ResidentPageSource) -> bool {
    required_resident_source(request.materialization, request.expected_object_kind) == Some(source)
}

#[cfg(test)]
fn test_resident_handle_matches(request: &FaultInstallRequest) -> bool {
    let Some(source) =
        required_resident_source(request.materialization, request.expected_object_kind)
    else {
        return false;
    };
    let resident = request.resident;
    let claims = ResidentPageClaims {
        object: request.expected_object,
        object_page_index: request.object_page_index,
        share: request.expected_share,
        security_class: request.expected_security_class,
        security_scope: request.expected_security_scope,
        workspace: request.expected_workspace,
        source,
    };
    let expected = resident_page_integrity_tag(
        ResidentCapabilityKey::for_test(),
        resident.slot,
        resident.generation,
        resident.authorization_epoch,
        claims,
    );
    resident.generation != 0
        && resident.authorization_epoch != 0
        && constant_time_eq::constant_time_eq_16(&expected, &resident.integrity_tag)
}

#[cfg(test)]
impl FaultInstallCommit for TestFaultInstallCommit {
    type Prepared = FaultInstallRequest;

    fn prepare_install(
        &mut self,
        request: FaultInstallRequest,
    ) -> Result<Self::Prepared, KernelStatus> {
        if !test_resident_handle_matches(&request) {
            return Err(KernelStatus::OperationDenied);
        }
        self.required_zero = request.materialization == PageMaterialization::FreshAnonymousZero;
        Ok(request)
    }

    fn commit_install(&mut self, prepared: Self::Prepared) {
        if prepared.materialization == PageMaterialization::FreshAnonymousZero {
            self.zeroed = true;
        }
        self.committed = true;
    }

    fn publish_terminal(&mut self, _thread: ObjectRef, outcome: FaultReplyOutcome) {
        if outcome == FaultReplyOutcome::Installed {
            assert!(self.committed, "wake must follow resident/PTE commit");
            assert!(
                !self.required_zero || self.zeroed,
                "fresh anonymous zeroing must precede PTE/wake publication"
            );
        }
    }
}

fn locate_registered<const VIEWS: usize, const ADDRESS_SPACES: usize>(
    slots: &[AddressSpaceFaultSlot<VIEWS>; ADDRESS_SPACES],
    space: AddressSpaceId,
) -> Result<&AddressSpaceFaultSlot<VIEWS>, KernelStatus> {
    let Some(slot) = slots.get(space.slot as usize) else {
        return Err(KernelStatus::InvalidHandle);
    };
    if slot.generation != space.generation || slot.phase == AddressSpaceFaultPhase::Vacant {
        return Err(KernelStatus::StaleHandle);
    }
    Ok(slot)
}

fn initial_pager_mode_is_well_formed(mode: InitialPagerMode, space: AddressSpaceId) -> bool {
    match mode {
        InitialPagerMode::BootWired { generation, role } => {
            generation.raw() != 0 && role.raw() != 0
        }
        InitialPagerMode::ServicePager(binding) => {
            binding.is_well_formed() && binding.address_space == space
        }
    }
}

fn installed_epochs<const VIEWS: usize>(
    views: &[Option<KernelMappingView>; VIEWS],
) -> [u32; VIEWS] {
    let mut epochs = [0; VIEWS];
    for (index, view) in views.iter().enumerate() {
        if let Some(view) = view {
            epochs[index] = view.epoch;
        }
    }
    epochs
}

fn hash_initial_view_set<const VIEWS: usize>(
    space: AddressSpaceId,
    mode: InitialPagerMode,
    views: &[Option<KernelMappingView>; VIEWS],
    count: usize,
    epochs: &[u32; VIEWS],
) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS/InitialAddressSpaceViewSet/v1\0");
    hasher.update(&space.slot.to_le_bytes());
    hasher.update(&space.generation.to_le_bytes());
    match mode {
        InitialPagerMode::BootWired { generation, role } => {
            hasher.update(&[0]);
            hasher.update(&generation.raw().to_le_bytes());
            hasher.update(&role.raw().to_le_bytes());
        }
        InitialPagerMode::ServicePager(binding) => {
            hasher.update(&[1]);
            hasher.update(&binding.address_space.slot.to_le_bytes());
            hasher.update(&binding.address_space.generation.to_le_bytes());
            hasher.update(&(binding.endpoint.kind as u16).to_le_bytes());
            hasher.update(&binding.endpoint.slot.to_le_bytes());
            hasher.update(&binding.endpoint.generation.to_le_bytes());
            hasher.update(&binding.pager.slot.to_le_bytes());
            hasher.update(&binding.pager.generation.to_le_bytes());
            hasher.update(&binding.epoch.raw().to_le_bytes());
            hasher.update(&binding.budget.per_thread.to_le_bytes());
            hasher.update(&binding.budget.per_address_space.to_le_bytes());
        }
    }
    hasher.update(&(count as u32).to_le_bytes());
    for index in 0..count {
        let view = views[index].expect("view count matches populated prefix");
        hasher.update(&view.mapping.raw().to_le_bytes());
        hasher.update(&view.base.to_le_bytes());
        hasher.update(&view.size.to_le_bytes());
        hasher.update(&view.object.slot.to_le_bytes());
        hasher.update(&view.object.generation.to_le_bytes());
        hasher.update(&view.object_page_base.to_le_bytes());
        hasher.update(&(view.kind as u8).to_le_bytes());
        hasher.update(&[
            view.max_perms.read as u8,
            view.max_perms.write as u8,
            view.max_perms.execute as u8,
        ]);
        hasher.update(&[
            view.content_sealed as u8,
            view.share as u8,
            view.security_class.raw(),
        ]);
        hasher.update(&view.security_scope.raw().to_le_bytes());
        hasher.update(&view.workspace.raw().to_le_bytes());
        match view.charge_owner.subject {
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
        hasher.update(&view.charge_owner.workspace.raw().to_le_bytes());
        hasher.update(&view.charge_owner.package_instance.raw().to_le_bytes());
        hasher.update(&[view.state as u8]);
        hasher.update(&epochs[index].to_le_bytes());
    }
    *hasher.finalize().as_bytes()
}

fn locate_registered_mut<const VIEWS: usize, const ADDRESS_SPACES: usize>(
    slots: &mut [AddressSpaceFaultSlot<VIEWS>; ADDRESS_SPACES],
    space: AddressSpaceId,
) -> Result<&mut AddressSpaceFaultSlot<VIEWS>, KernelStatus> {
    let Some(slot) = slots.get_mut(space.slot as usize) else {
        return Err(KernelStatus::InvalidHandle);
    };
    if slot.generation != space.generation || slot.phase == AddressSpaceFaultPhase::Vacant {
        return Err(KernelStatus::StaleHandle);
    }
    Ok(slot)
}

/// 视图良构校验（不含 epoch——内核分配）：range canonical/4KiB 对齐/无溢出、
/// 权限非空、W+X 永禁、X 只来自 sealed executable、share/kind 一致性、id 与
/// 区间不重复。
fn validate_new_view<const VIEWS: usize>(
    view: KernelMappingView,
    existing: &[Option<KernelMappingView>; VIEWS],
) -> Result<KernelMappingView, KernelStatus> {
    vm::validate_page_range(view.base, view.size).map_err(map_range_error)?;
    if view.epoch != 0 {
        // epoch 是内核分配的 AS-local 事实，安装输入必须为 0（不可自选）。
        return Err(KernelStatus::InvalidDescriptor);
    }
    if view.security_class == MemorySecurityClass::SystemSecret
        && (!matches!(
            view.kind,
            MappingObjectKind::Anonymous | MappingObjectKind::Stack
        ) || view.share != PageShareMode::Private
            || !view.max_perms.read
            || !view.max_perms.write
            || view.max_perms.execute
            || view.content_sealed)
    {
        return Err(KernelStatus::OperationDenied);
    }
    if view.max_perms.is_empty() || (view.max_perms.write && !view.max_perms.read) {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if view.max_perms.is_wx() {
        return Err(KernelStatus::OperationDenied);
    }
    if view.max_perms.execute && !view.content_sealed {
        return Err(KernelStatus::OperationDenied);
    }
    if view.content_sealed
        && (view.kind != MappingObjectKind::SealedPackage || view.max_perms.write)
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if view.share == PageShareMode::ReadBorrowed && view.max_perms.write {
        return Err(KernelStatus::OperationDenied);
    }
    if matches!(
        view.kind,
        MappingObjectKind::Anonymous | MappingObjectKind::Stack
    ) && view.share != PageShareMode::Private
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let object_pages = view.size / PAGE_SIZE;
    if view.object.generation == 0
        || view.object_page_base.checked_add(object_pages).is_none()
        || view.security_scope.raw() == 0
        || view.workspace.raw() == 0
        || view.charge_owner.workspace != view.workspace
        || view.charge_owner.package_instance.raw() == 0
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let end = view.base + view.size; // validate_page_range 已证明无溢出
    for item in existing.iter().flatten() {
        if item.mapping == view.mapping {
            return Err(KernelStatus::OperationDenied);
        }
        let item_end = item.base + item.size;
        if view.base < item_end && item.base < end {
            return Err(KernelStatus::OperationDenied);
        }
    }
    Ok(view)
}

fn map_range_error(_error: vm::VmError) -> KernelStatus {
    KernelStatus::InvalidDescriptor
}

/// 视图查找：返回覆盖该页的第一条（安装期已保证两两不重叠）。
fn locate_view<const VIEWS: usize>(
    views: &[Option<KernelMappingView>; VIEWS],
    page: u64,
) -> Option<KernelMappingView> {
    views.iter().flatten().copied().find(|view| {
        page >= view.base && page < view.base + view.size // 安装期已校验无溢出
    })
}

/// InstallPage 的纯描述校验（§2.19.7）：exact fault page 绑定、
/// FinalPermissions 不超过天花板、W+X 永禁、X 只来自 sealed executable。
/// ResidentPageHandle 的 integrity-tag/live generation/claims/`gpa` 校验只允许发生在
/// [`FaultInstallCommit::prepare_install`]，这里绝不把句柄内字段当权威。
fn validate_install(
    view: &KernelMappingView,
    fault_page: u64,
    fault_access: AccessKind,
    install: &InstallPage,
) -> Result<(), KernelStatus> {
    // exact fault page 绑定：page index 必须等于本 fault 页在视图内的偏移。
    let offset = fault_page
        .checked_sub(view.base)
        .ok_or(KernelStatus::OperationDenied)?;
    let page_index = view
        .object_page_base
        .checked_add(offset / PAGE_SIZE)
        .ok_or(KernelStatus::InvalidDescriptor)?;
    if page_index != install.object_page_index {
        return Err(KernelStatus::OperationDenied);
    }
    let final_permissions = install.final_permissions;
    if final_permissions.is_empty() || (final_permissions.write && !final_permissions.read) {
        return Err(KernelStatus::InvalidDescriptor);
    }
    if final_permissions.is_wx() {
        return Err(KernelStatus::OperationDenied);
    }
    if !final_permissions.allows(fault_access) {
        // 不解决本次 access 的“安装”会制造无界重复 fault loop。
        return Err(KernelStatus::OperationDenied);
    }
    let max = view.max_perms;
    if (final_permissions.read && !max.read)
        || (final_permissions.write && !max.write)
        || (final_permissions.execute && !max.execute)
    {
        return Err(KernelStatus::OperationDenied);
    }
    if final_permissions.execute && !view.content_sealed {
        return Err(KernelStatus::OperationDenied);
    }
    if view.share == PageShareMode::ReadBorrowed && final_permissions.write {
        return Err(KernelStatus::OperationDenied);
    }
    // Opaque handle 不回显 source。这里只固定 materialization 与 view kind 的
    // 组合；live source/claims/MAC 必须由 FaultInstallCommit 内的 page
    // authority 解析后重查。
    if install.materialization == PageMaterialization::FreshAnonymousZero
        && !matches!(
            view.kind,
            MappingObjectKind::Anonymous | MappingObjectKind::Stack
        )
    {
        return Err(KernelStatus::OperationDenied);
    }
    Ok(())
}

/// D90 释放后的双代际推进：Thread slot 与 fault one-shot 任一代际无法继续，
/// 整个 FaultWait 槽即退休，不回绕复用旧 reply authenticator。
fn released_fault_slot(thread_generation: u32, next_fault_generation: u32) -> FaultWaitSlot {
    match thread_generation.checked_add(1) {
        Some(next_thread_generation) if next_fault_generation != u32::MAX => FaultWaitSlot::Idle {
            next_thread_generation,
            next_fault_generation,
        },
        _ => FaultWaitSlot::Retired {
            last_thread_generation: thread_generation,
        },
    }
}

fn released_fault_slot_after_fault(thread_generation: u32, fault_generation: u32) -> FaultWaitSlot {
    match fault_generation.checked_add(1) {
        Some(next_fault_generation) => {
            released_fault_slot(thread_generation, next_fault_generation)
        }
        None => FaultWaitSlot::Retired {
            last_thread_generation: thread_generation,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: u64 = 4096;

    type FaultAuthority = FaultDispatchAuthority<4, 2, 8>;

    const CODE_BASE: u64 = 0x0000_4000_0000;

    #[test]
    fn resident_integrity_domain_is_boot_bound_and_in_place_arena_starts_vacant() {
        let generation = BootGenerationId::new(7).unwrap();
        let exact = ResidentCapabilityKey::from_boot_binding(
            generation, [0x11; 32], [0x22; 32], 3, 4, 5, 4096, 6, 7,
        )
        .unwrap();
        let replay = ResidentCapabilityKey::from_boot_binding(
            generation, [0x11; 32], [0x22; 32], 3, 4, 5, 4096, 6, 7,
        )
        .unwrap();
        let different_generation_sequence = ResidentCapabilityKey::from_boot_binding(
            generation, [0x11; 32], [0x22; 32], 3, 4, 5, 4096, 6, 8,
        )
        .unwrap();
        assert_eq!(exact.0, replay.0);
        assert_ne!(exact.0, different_generation_sequence.0);
        assert!(ResidentCapabilityKey::from_boot_binding(
            generation, [0; 32], [0x22; 32], 3, 4, 5, 4096, 6, 7,
        )
        .is_none());

        let mut storage = MaybeUninit::<ResidentPageAuthority<2, 1>>::uninit();
        ResidentPageAuthority::init_in_place(&mut storage, exact);
        // SAFETY: the in-place initializer writes the key and every resident slot.
        let authority = unsafe { storage.assume_init() };
        assert_eq!(authority.key.0, replay.0);
        assert!(authority
            .pages
            .iter()
            .all(|slot| matches!(slot, ResidentPageSlot::Vacant { next_generation: 1 })));
    }

    #[test]
    fn resident_integrity_tag_binds_security_class() {
        let base = ResidentPageClaims {
            object: MemoryObjectId {
                slot: 7,
                generation: 1,
            },
            object_page_index: 0,
            share: PageShareMode::Private,
            security_class: MemorySecurityClass::Ordinary,
            security_scope: SecurityScopeId::new(70).unwrap(),
            workspace: WorkspaceId::new(20).unwrap(),
            source: ResidentPageSource::OwnedInitialized,
        };
        let mut secret = base;
        secret.security_class = MemorySecurityClass::SystemSecret;
        assert_ne!(
            resident_page_integrity_tag(ResidentCapabilityKey::for_test(), 0, 1, 1, base),
            resident_page_integrity_tag(ResidentCapabilityKey::for_test(), 0, 1, 1, secret)
        );
    }
    const CODE_SIZE: u64 = 0x2000;
    const STACK_BASE: u64 = 0x0000_4100_0000;
    const STACK_SIZE: u64 = 0x3000;

    fn space_id() -> AddressSpaceId {
        AddressSpaceId::new(0, 1).unwrap()
    }

    fn binding() -> PagerBinding {
        PagerBinding {
            address_space: space_id(),
            endpoint: ObjectRef::new(HandleType::Endpoint, 2, 1).unwrap(),
            pager: ObjectRef::new(HandleType::Process, 2, 1).unwrap(),
            epoch: PagerEpoch::new(1).unwrap(),
            budget: FaultBudgetPolicy {
                per_thread: 1,
                per_address_space: 2,
            },
        }
    }

    fn code_view() -> KernelMappingView {
        KernelMappingView {
            mapping: MappingId::new(100).unwrap(),
            epoch: 0,
            base: CODE_BASE,
            size: CODE_SIZE,
            object: MemoryObjectId {
                slot: 7,
                generation: 1,
            },
            object_page_base: 0,
            kind: MappingObjectKind::SealedPackage,
            max_perms: MappingViewPerms {
                read: true,
                write: false,
                execute: true,
            },
            content_sealed: true,
            share: PageShareMode::Private,
            security_class: MemorySecurityClass::Ordinary,
            security_scope: SecurityScopeId::new(70).unwrap(),
            workspace: WorkspaceId::new(20).unwrap(),
            charge_owner: charge_owner(),
            state: MappingViewState::Active,
        }
    }

    fn stack_view() -> KernelMappingView {
        KernelMappingView {
            mapping: MappingId::new(200).unwrap(),
            epoch: 0,
            base: STACK_BASE,
            size: STACK_SIZE,
            object: MemoryObjectId {
                slot: 8,
                generation: 1,
            },
            object_page_base: 0,
            kind: MappingObjectKind::Stack,
            max_perms: MappingViewPerms {
                read: true,
                write: true,
                execute: false,
            },
            content_sealed: false,
            share: PageShareMode::Private,
            security_class: MemorySecurityClass::Ordinary,
            security_scope: SecurityScopeId::new(70).unwrap(),
            workspace: WorkspaceId::new(20).unwrap(),
            charge_owner: charge_owner(),
            state: MappingViewState::Active,
        }
    }

    fn registered() -> FaultAuthority {
        let mut authority = FaultAuthority::armed_for_test();
        authority
            .install_initial_fixture(space_id(), binding(), &[code_view(), stack_view()])
            .unwrap();
        authority
    }

    #[test]
    fn initial_generation_floor_allows_skip_retry_and_advances_epochs() {
        let mut authority = FaultAuthority::unarmed();
        let skipped = AddressSpaceId::new(0, 5).unwrap();
        let first = authority
            .prepare_initial_views(
                skipped,
                InitialPagerMode::BootWired {
                    generation: BootGenerationId::new(9).unwrap(),
                    role: RootRoleId::new(10).unwrap(),
                },
                &[code_view()],
            )
            .unwrap();
        assert_eq!(first.epoch(0), Some(1));
        authority.abort_initial_views(first);
        let retry = authority
            .prepare_initial_views(
                skipped,
                InitialPagerMode::BootWired {
                    generation: BootGenerationId::new(9).unwrap(),
                    role: RootRoleId::new(10).unwrap(),
                },
                &[code_view()],
            )
            .unwrap();
        assert_eq!(retry.epoch(0), Some(2));
        assert_eq!(retry.epoch(1), None);
        let lease = authority.commit_initial_views(retry);
        authority.rollback_unpublished_views(lease);
        let retry_again = authority
            .prepare_initial_views(
                skipped,
                InitialPagerMode::BootWired {
                    generation: BootGenerationId::new(9).unwrap(),
                    role: RootRoleId::new(10).unwrap(),
                },
                &[code_view()],
            )
            .unwrap();
        assert_eq!(retry_again.epoch(0), Some(3));
        let lease = authority.commit_initial_views(retry_again);
        let owner_origin = FaultOrigin {
            subject: ExecutionSubject::BootRoot {
                generation: BootGenerationId::new(9).unwrap(),
                role: RootRoleId::new(10).unwrap(),
            },
            workspace: WorkspaceId::new(20).unwrap(),
            package_instance: PackageInstanceId::new(30).unwrap(),
        };
        let prepared = authority
            .preflight_publish_initial_views(
                &lease,
                thread_key(),
                process_ref(),
                epoch(),
                owner_origin,
            )
            .unwrap();
        authority.commit_publish_initial_views(lease, prepared);
        authority.freeze_address_space(skipped).unwrap();
        authority.release_thread(thread_key()).unwrap();
        authority.release_address_space(skipped).unwrap();
        assert!(authority
            .prepare_initial_views(
                skipped,
                InitialPagerMode::BootWired {
                    generation: BootGenerationId::new(9).unwrap(),
                    role: RootRoleId::new(10).unwrap(),
                },
                &[code_view()],
            )
            .is_err());
        let higher = AddressSpaceId::new(0, 6).unwrap();
        assert!(authority
            .prepare_initial_views(
                higher,
                InitialPagerMode::BootWired {
                    generation: BootGenerationId::new(9).unwrap(),
                    role: RootRoleId::new(10).unwrap(),
                },
                &[code_view()],
            )
            .is_ok());
    }

    #[test]
    fn bootwired_unarmed_publish_is_bootstrap_only_and_service_preflight_is_arm_gated() {
        let mut authority = FaultAuthority::unarmed();
        assert_eq!(
            authority.arm(FaultCapabilityKey([0; 32])),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(authority.arm(FaultCapabilityKey::for_test()), Ok(()));
        assert_eq!(
            authority.arm(FaultCapabilityKey::for_test()),
            Err(KernelStatus::AlreadyCompleted)
        );

        let mut unarmed_service = FaultAuthority::unarmed();
        let service_space = AddressSpaceId::new(0, 1).unwrap();
        let token = unarmed_service
            .prepare_initial_views(
                service_space,
                InitialPagerMode::ServicePager(binding()),
                &[code_view()],
            )
            .unwrap();
        let lease = unarmed_service.commit_initial_views(token);
        assert!(unarmed_service
            .preflight_publish_initial_views(&lease, thread_key(), process_ref(), epoch(), origin())
            .is_err());
        unarmed_service.rollback_unpublished_views(lease);

        let mut boot = FaultAuthority::unarmed();
        let space = AddressSpaceId::new(0, 1).unwrap();
        let mode = InitialPagerMode::BootWired {
            generation: BootGenerationId::new(9).unwrap(),
            role: RootRoleId::new(10).unwrap(),
        };
        let token = boot
            .prepare_initial_views(space, mode, &[code_view()])
            .unwrap();
        assert_eq!(
            boot.classify_fault(space, CODE_BASE, AccessKind::Read),
            Err(MemoryViolationReason::SpaceUnbound)
        );
        assert_eq!(
            boot.bind_thread(thread_key(), process_ref(), epoch(), space, origin()),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            boot.dispatch_fault(
                thread_key(),
                CODE_BASE,
                0,
                AccessKind::Read,
                FaultKind::NotPresent,
                false
            ),
            DispatchDecision::Rejected(FaultRejectReason::ThreadNotBound)
        );
        let lease = boot.commit_initial_views(token);
        assert_eq!(
            boot.classify_fault(space, CODE_BASE, AccessKind::Read),
            Err(MemoryViolationReason::SpaceUnbound)
        );
        assert_eq!(
            boot.bind_thread(thread_key(), process_ref(), epoch(), space, origin()),
            Err(KernelStatus::OperationDenied)
        );
        let wrong_origin = origin();
        assert!(boot
            .preflight_publish_initial_views(
                &lease,
                thread_key(),
                process_ref(),
                epoch(),
                wrong_origin,
            )
            .is_err());
        let root_origin = FaultOrigin {
            subject: ExecutionSubject::BootRoot {
                generation: BootGenerationId::new(9).unwrap(),
                role: RootRoleId::new(10).unwrap(),
            },
            workspace: WorkspaceId::new(20).unwrap(),
            package_instance: PackageInstanceId::new(30).unwrap(),
        };
        let prepared = boot
            .preflight_publish_initial_views(
                &lease,
                thread_key(),
                process_ref(),
                epoch(),
                root_origin,
            )
            .unwrap();
        boot.commit_publish_initial_views(lease, prepared);
        assert_eq!(
            boot.dispatch_fault(
                thread_key(),
                CODE_BASE,
                0,
                AccessKind::Execute,
                FaultKind::NotPresent,
                false
            ),
            DispatchDecision::BootstrapInvariant
        );
        assert_eq!(boot.address_space_pending(space), Ok(0));
    }

    #[test]
    fn initial_view_digest_binds_address_space_and_charge_subject() {
        let mut views = [Some(code_view()), None, None, None, None, None, None, None];
        let epochs = installed_epochs(&views);
        let space = space_id();
        let first = hash_initial_view_set(
            space,
            InitialPagerMode::ServicePager(binding()),
            &views,
            1,
            &epochs,
        );
        let different_space = hash_initial_view_set(
            AddressSpaceId::new(1, 1).unwrap(),
            InitialPagerMode::ServicePager(binding()),
            &views,
            1,
            &epochs,
        );
        assert_ne!(first, different_space);
        views[0].as_mut().unwrap().charge_owner.subject =
            ExecutionSubject::User(UserId::new(11).unwrap());
        let subject = hash_initial_view_set(
            space,
            InitialPagerMode::ServicePager(binding()),
            &views,
            1,
            &epochs,
        );
        assert_ne!(first, subject);
    }

    #[test]
    fn initial_publish_commit_rejects_cross_lease_before_mutation() {
        extern crate std;
        use std::panic::{catch_unwind, AssertUnwindSafe};

        let mut authority = FaultAuthority::armed_for_test();
        let space_a = AddressSpaceId::new(0, 1).unwrap();
        let space_b = AddressSpaceId::new(1, 1).unwrap();
        let token_a = authority
            .prepare_initial_views(
                space_a,
                InitialPagerMode::ServicePager(binding()),
                &[code_view()],
            )
            .unwrap();
        let mut binding_b = binding();
        binding_b.address_space = space_b;
        let token_b = authority
            .prepare_initial_views(
                space_b,
                InitialPagerMode::ServicePager(binding_b),
                &[code_view()],
            )
            .unwrap();
        let lease_a = authority.commit_initial_views(token_a);
        let lease_b = authority.commit_initial_views(token_b);
        let prepared_a = authority
            .preflight_publish_initial_views(
                &lease_a,
                thread_key(),
                process_ref(),
                epoch(),
                origin(),
            )
            .unwrap();
        let result = catch_unwind(AssertUnwindSafe(|| {
            authority.commit_publish_initial_views(lease_b, prepared_a);
        }));
        assert!(result.is_err());
        assert_eq!(
            authority.address_space_fault_phase(space_a),
            Ok(AddressSpaceFaultPhase::Unpublished)
        );
        assert_eq!(
            authority.address_space_fault_phase(space_b),
            Ok(AddressSpaceFaultPhase::Unpublished)
        );
        authority.rollback_unpublished_views(lease_a);
    }

    #[test]
    fn publish_rechecks_unpublished_owner_state_before_mutation() {
        extern crate std;
        use std::panic::{catch_unwind, AssertUnwindSafe};

        let mut authority = FaultAuthority::armed_for_test();
        let space = space_id();
        let token = authority
            .prepare_initial_views(
                space,
                InitialPagerMode::ServicePager(binding()),
                &[code_view()],
            )
            .unwrap();
        let lease = authority.commit_initial_views(token);

        authority.address_spaces[0].pending = 1;
        assert!(matches!(
            authority.preflight_publish_initial_views(
                &lease,
                thread_key(),
                process_ref(),
                epoch(),
                origin(),
            ),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(
            authority.address_space_fault_phase(space),
            Ok(AddressSpaceFaultPhase::Unpublished)
        );
        authority.address_spaces[0].pending = 0;

        authority.address_spaces[0].owner = Some(thread_key());
        assert!(matches!(
            authority.preflight_publish_initial_views(
                &lease,
                thread_key(),
                process_ref(),
                epoch(),
                origin(),
            ),
            Err(KernelStatus::OperationDenied)
        ));
        authority.address_spaces[0].owner = None;

        authority.address_spaces[0].owner_identity = Some((process_ref(), epoch(), origin()));
        assert!(matches!(
            authority.preflight_publish_initial_views(
                &lease,
                thread_key(),
                process_ref(),
                epoch(),
                origin(),
            ),
            Err(KernelStatus::OperationDenied)
        ));
        authority.address_spaces[0].owner_identity = None;

        let prepared = authority
            .preflight_publish_initial_views(&lease, thread_key(), process_ref(), epoch(), origin())
            .unwrap();
        authority.address_spaces[0].pending = 1;
        let result = catch_unwind(AssertUnwindSafe(|| {
            authority.commit_publish_initial_views(lease, prepared);
        }));
        assert!(result.is_err());
        assert_eq!(
            authority.address_space_fault_phase(space),
            Ok(AddressSpaceFaultPhase::Unpublished)
        );
    }

    #[test]
    fn linear_initial_consumers_fail_stop_before_mutation() {
        extern crate std;
        use std::panic::{catch_unwind, AssertUnwindSafe};

        let mut authority = FaultAuthority::unarmed();
        let space_a = AddressSpaceId::new(0, 1).unwrap();
        let space_b = AddressSpaceId::new(1, 1).unwrap();
        let mode_a = InitialPagerMode::BootWired {
            generation: BootGenerationId::new(9).unwrap(),
            role: RootRoleId::new(10).unwrap(),
        };
        let mode_b = InitialPagerMode::BootWired {
            generation: BootGenerationId::new(9).unwrap(),
            role: RootRoleId::new(11).unwrap(),
        };

        let token_a = authority
            .prepare_initial_views(space_a, mode_a, &[code_view()])
            .unwrap();
        let token_b = authority
            .prepare_initial_views(space_b, mode_b, &[code_view()])
            .unwrap();
        let cross_token = InitialViewToken {
            slot: token_b.slot,
            generation: token_a.generation,
            pager_mode: token_a.pager_mode,
            digest: token_a.digest,
            count: token_a.count,
            epochs: token_a.epochs,
        };
        let result = catch_unwind(AssertUnwindSafe(|| {
            authority.commit_initial_views(cross_token);
        }));
        assert!(result.is_err());
        assert_eq!(
            authority.address_space_fault_phase(space_a),
            Ok(AddressSpaceFaultPhase::Staged)
        );
        assert_eq!(
            authority.address_space_fault_phase(space_b),
            Ok(AddressSpaceFaultPhase::Staged)
        );
        authority.abort_initial_views(token_a);
        authority.abort_initial_views(token_b);

        let token_a = authority
            .prepare_initial_views(space_a, mode_a, &[code_view()])
            .unwrap();
        let token_b = authority
            .prepare_initial_views(space_b, mode_b, &[code_view()])
            .unwrap();
        let lease_a = authority.commit_initial_views(token_a);
        let lease_b = authority.commit_initial_views(token_b);
        let cross_lease = UnpublishedViewLease {
            slot: lease_b.slot,
            generation: lease_a.generation,
            pager_mode: lease_a.pager_mode,
            digest: lease_a.digest,
            count: lease_a.count,
            epochs: lease_a.epochs,
        };
        let result = catch_unwind(AssertUnwindSafe(|| {
            authority.rollback_unpublished_views(cross_lease);
        }));
        assert!(result.is_err());
        assert_eq!(
            authority.address_space_fault_phase(space_a),
            Ok(AddressSpaceFaultPhase::Unpublished)
        );
        assert_eq!(
            authority.address_space_fault_phase(space_b),
            Ok(AddressSpaceFaultPhase::Unpublished)
        );
        authority.rollback_unpublished_views(lease_a);
        authority.rollback_unpublished_views(lease_b);
    }

    #[test]
    fn subsequent_thread_bind_requires_exact_published_owner_identity() {
        let mut authority = registered();
        let foreign_process = ObjectRef::new(HandleType::Process, 1, 1).unwrap();
        let second = ThreadKey::new(1, 1).unwrap();
        assert_eq!(
            authority.bind_thread(second, foreign_process, epoch(), space_id(), origin()),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(authority.fault_state(second), Ok(FaultWaitPhase::Unbound));

        let third = ThreadKey::new(2, 1).unwrap();
        assert_eq!(
            authority.bind_thread(
                third,
                process_ref(),
                LifecycleEpoch::new(4).unwrap(),
                space_id(),
                origin()
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(authority.fault_state(third), Ok(FaultWaitPhase::Unbound));

        let fourth = ThreadKey::new(0, 1).unwrap();
        let mut foreign_origin = origin();
        foreign_origin.workspace = WorkspaceId::new(21).unwrap();
        assert_eq!(
            authority.bind_thread(fourth, process_ref(), epoch(), space_id(), foreign_origin),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(authority.fault_state(fourth), Ok(FaultWaitPhase::Unbound));
        assert_eq!(
            authority.bind_thread(fourth, process_ref(), epoch(), space_id(), origin()),
            Ok(())
        );
    }

    #[test]
    fn install_assigns_monotonic_epochs_and_returns_them() {
        let mut authority = registered();
        // 初始两条视图已占 epoch 1/2；运行期安装从 3 继续单调推进。
        let mut extra = stack_view();
        extra.mapping = MappingId::new(300).unwrap();
        extra.base = 0x0000_4200_0000;
        let installed = authority.install_view(space_id(), extra).unwrap();
        assert_eq!(installed.epoch, 3);
        let mut another = extra;
        another.mapping = MappingId::new(301).unwrap();
        another.base = 0x0000_4300_0000;
        let installed = authority.install_view(space_id(), another).unwrap();
        assert_eq!(installed.epoch, 4);
    }

    #[test]
    fn install_rejects_malformed_binding() {
        let mut authority = FaultAuthority::armed_for_test();
        // 归属 AS 与 seal 事实不一致。
        let mut wrong = binding();
        wrong.address_space = AddressSpaceId::new(1, 1).unwrap();
        assert_eq!(
            authority.install_initial_fixture(space_id(), wrong, &[code_view()]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // epoch 0 = 未发布 ready epoch。
        let mut no_epoch = binding();
        no_epoch.epoch = PagerEpoch(0);
        assert_eq!(
            authority.install_initial_fixture(space_id(), no_epoch, &[code_view()]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // endpoint 身份类型错误。
        let mut bad_endpoint = binding();
        bad_endpoint.endpoint = ObjectRef::new(HandleType::Clock, 2, 1).unwrap();
        assert_eq!(
            authority.install_initial_fixture(space_id(), bad_endpoint, &[code_view()]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 失败不留半安装：随后合法安装成功。
        authority
            .install_initial_fixture(space_id(), binding(), &[code_view()])
            .unwrap();
        assert_eq!(
            authority.address_space_fault_phase(space_id()),
            Ok(AddressSpaceFaultPhase::Published)
        );
    }

    #[test]
    fn install_rejects_duplicate_and_stale_registration() {
        let mut authority = registered();
        // 同 generation 重复安装（不可替换入口）。
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[code_view()]),
            Err(KernelStatus::AlreadyCompleted)
        );
        // 旧 generation 追认拒绝。
        assert_eq!(
            authority.install_initial_fixture(
                AddressSpaceId::new(0, 1).unwrap(),
                binding(),
                &[code_view()]
            ),
            Err(KernelStatus::AlreadyCompleted)
        );
        // 没有 pending fault 也不能把仍注册的旧 AS 当成已结清。
        let next = AddressSpaceId::new(0, 2).unwrap();
        let mut next_binding = binding();
        next_binding.address_space = next;
        assert_eq!(
            authority.install_initial_fixture(next, next_binding, &[code_view()]),
            Err(KernelStatus::OperationDenied)
        );
        // exact D90 顺序：freeze -> FaultWait 全解绑（本例没有 thread）-> release，
        // 随后才允许 exact 下一 generation 安装。
        authority.freeze_address_space(space_id()).unwrap();
        authority
            .release_thread(ThreadKey::new(3, 1).unwrap())
            .unwrap();
        authority.release_address_space(space_id()).unwrap();
        assert!(authority
            .install_initial_fixture(next, next_binding, &[code_view()])
            .is_ok());
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[code_view()]),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn address_space_release_requires_freeze_and_all_fault_waits_unbound() {
        let mut authority = registered();
        let thread = thread_key();
        authority
            .bind_thread(thread, process_ref(), epoch(), space_id(), origin())
            .unwrap();

        assert_eq!(
            authority.release_address_space(space_id()),
            Err(KernelStatus::OperationDenied)
        );
        authority.freeze_address_space(space_id()).unwrap();
        assert_eq!(
            authority.release_address_space(space_id()),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(authority.release_thread(thread), Ok(None));
        assert_eq!(
            authority.release_thread(ThreadKey::new(3, 1).unwrap()),
            Ok(None)
        );
        assert_eq!(authority.release_address_space(space_id()), Ok(()));
        assert_eq!(
            authority.address_space_fault_phase(space_id()),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn pager_death_blocks_new_mapping_views() {
        let mut authority = registered();
        authority.pager_died(space_id()).unwrap();
        let mut extra = stack_view();
        extra.mapping = MappingId::new(300).unwrap();
        extra.base = 0x0000_4200_0000;
        assert_eq!(
            authority.install_view(space_id(), extra),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn install_rejects_malformed_views() {
        let mut authority = FaultAuthority::armed_for_test();
        // 零长度。
        let mut view = code_view();
        view.size = 0;
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 非 canonical 基址。
        let mut view = code_view();
        view.base = 0xFFFF_FFFF_FFFF_F000;
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // W+X。
        let mut view = code_view();
        view.max_perms.write = true;
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[view]),
            Err(KernelStatus::OperationDenied)
        );
        // seal 是不可写状态，不是只要撤掉 X 就能恢复 W 的标签。
        let mut view = code_view();
        view.max_perms.execute = false;
        view.max_perms.write = true;
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 空权限。
        let mut view = code_view();
        view.max_perms = MappingViewPerms {
            read: false,
            write: false,
            execute: false,
        };
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // Sv39 W=1,R=0 是保留 leaf 编码，不能进入 pager 视图。
        let mut view = stack_view();
        view.max_perms.read = false;
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // X 但未 seal。
        let mut view = code_view();
        view.content_sealed = false;
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[view]),
            Err(KernelStatus::OperationDenied)
        );
        // content_sealed 标在匿名对象上。
        let mut view = stack_view();
        view.content_sealed = true;
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // ReadBorrowed 携带写权限。
        let mut view = stack_view();
        view.share = PageShareMode::ReadBorrowed;
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[view]),
            Err(KernelStatus::OperationDenied)
        );
        // 匿名对象共享模式。
        let mut view = stack_view();
        view.share = PageShareMode::WriteTransferred;
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 重复 id 与区间重叠。
        let mut clash = stack_view();
        clash.mapping = MappingId::new(100).unwrap();
        clash.base = CODE_BASE;
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[code_view(), clash]),
            Err(KernelStatus::OperationDenied)
        );
        let mut overlap = stack_view();
        overlap.mapping = MappingId::new(300).unwrap();
        overlap.base = CODE_BASE + 0x1000;
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[code_view(), overlap]),
            Err(KernelStatus::OperationDenied)
        );
        // 对象 generation 0。
        let mut view = code_view();
        view.object.generation = 0;
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // object page range 也必须 checked，不能在 GVA range 合法时绕回。
        let mut view = code_view();
        view.object_page_base = u64::MAX;
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // charge identity 必须属于同一 workspace；否则 fault reply 可把页费
        // 转嫁到另一个 workspace。
        let mut view = code_view();
        view.charge_owner.workspace = WorkspaceId::new(21).unwrap();
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[view]),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 失败不留半安装。
        assert_eq!(
            authority.address_space_fault_phase(space_id()),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn system_secret_views_require_private_rw_nx_unsealed_anonymous_or_stack() {
        let mut valid_stack = stack_view();
        valid_stack.security_class = MemorySecurityClass::SystemSecret;
        valid_stack.state = MappingViewState::Reserved;
        let mut authority = FaultAuthority::armed_for_test();
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[valid_stack]),
            Ok(())
        );

        let mut valid_anonymous = valid_stack;
        valid_anonymous.mapping = MappingId::new(300).unwrap();
        valid_anonymous.base = 0x0000_4200_0000;
        valid_anonymous.kind = MappingObjectKind::Anonymous;
        valid_anonymous.state = MappingViewState::Active;
        let mut authority = FaultAuthority::armed_for_test();
        assert_eq!(
            authority.install_initial_fixture(space_id(), binding(), &[valid_anonymous]),
            Ok(())
        );

        for malformed in 0..5 {
            let mut view = valid_anonymous;
            view.mapping = MappingId::new(310 + malformed).unwrap();
            view.base = 0x0000_4300_0000 + malformed as u64 * 0x10_0000;
            match malformed {
                0 => view.kind = MappingObjectKind::SealedPackage,
                1 => view.share = PageShareMode::ReadBorrowed,
                2 => view.max_perms.write = false,
                3 => view.max_perms.execute = true,
                4 => view.content_sealed = true,
                _ => unreachable!(),
            }
            let mut authority = FaultAuthority::armed_for_test();
            assert_eq!(
                authority.install_initial_fixture(space_id(), binding(), &[view]),
                Err(KernelStatus::OperationDenied)
            );
        }
    }

    #[test]
    fn initial_mapping_record_projects_one_exact_fault_view() {
        let layout = crate::lifecycle::testutil::fixture_layout(
            crate::lifecycle::LaunchOperationId::new(50).unwrap(),
            crate::lifecycle::AssemblyRevision::new(60).unwrap(),
        );
        let record = layout.mappings[0].expect("fixture entry record");
        let view = KernelMappingView::from_initial_record(record, MappingViewState::Active);
        assert_eq!(view.mapping, record.id);
        assert_eq!(view.epoch, 0);
        assert_eq!(view.object, record.binding.object);
        assert_eq!(view.object_page_base, record.binding.object_page_base);
        assert_eq!(view.kind, record.binding.kind);
        assert_eq!(view.share, record.binding.share);
        assert_eq!(view.security_scope, record.binding.security_scope);
        assert_eq!(view.security_class, record.binding.security_class);
        assert_eq!(view.workspace, record.binding.workspace);
        assert_eq!(view.charge_owner, record.charge_owner);

        let mut authority = FaultAuthority::armed_for_test();
        authority
            .install_initial_fixture(space_id(), binding(), &[view])
            .unwrap();
        let mut expected = view;
        expected.epoch = 1;
        assert_eq!(
            authority.classify_fault(space_id(), record.base, AccessKind::Execute),
            Ok(expected)
        );
    }

    #[test]
    fn revoke_removes_exact_view_and_denies_unknown() {
        let mut authority = registered();
        authority
            .revoke_view(space_id(), MappingId::new(100).unwrap())
            .unwrap();
        assert_eq!(
            authority.classify_fault(space_id(), CODE_BASE, AccessKind::Execute),
            Err(MemoryViolationReason::AddressNotInView)
        );
        assert_eq!(
            authority.revoke_view(space_id(), MappingId::new(100).unwrap()),
            Err(KernelStatus::InvalidHandle)
        );
        assert_eq!(
            authority.revoke_view(space_id(), MappingId::new(999).unwrap()),
            Err(KernelStatus::InvalidHandle)
        );
        // 未注册 AS。
        assert_eq!(
            authority.revoke_view(
                AddressSpaceId::new(1, 1).unwrap(),
                MappingId::new(100).unwrap()
            ),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn freeze_is_idempotent_and_blocks_view_mutation() {
        let mut authority = registered();
        authority.freeze_address_space(space_id()).unwrap();
        authority.freeze_address_space(space_id()).unwrap();
        assert_eq!(
            authority.address_space_fault_phase(space_id()),
            Ok(AddressSpaceFaultPhase::Frozen)
        );
        let mut extra = stack_view();
        extra.mapping = MappingId::new(300).unwrap();
        extra.base = 0x0000_4200_0000;
        assert_eq!(
            authority.install_view(space_id(), extra),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.revoke_view(space_id(), MappingId::new(100).unwrap()),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn pager_death_preserves_registration_and_reports_pending() {
        let mut authority = registered();
        assert_eq!(authority.pager_died(space_id()), Ok(0));
        assert_eq!(
            authority.address_space_fault_phase(space_id()),
            Ok(AddressSpaceFaultPhase::PagerDead)
        );
        // 幂等：再次报告仍保留状态。
        assert_eq!(authority.pager_died(space_id()), Ok(0));
        // 视图仍可观察（撤销/freeze 与 pager 死亡正交）。
        assert_eq!(
            authority.classify_fault(space_id(), CODE_BASE, AccessKind::Execute),
            Ok(code_view_with_epoch(1))
        );
    }

    fn code_view_with_epoch(epoch: u32) -> KernelMappingView {
        let mut view = code_view();
        view.epoch = epoch;
        view
    }

    #[test]
    fn classify_gates_on_membership_and_max_permissions() {
        let authority = registered();
        // view 命中 + 权限内 → 返回该视图。
        assert_eq!(
            authority.classify_fault(space_id(), CODE_BASE + PAGE, AccessKind::Execute),
            Ok(code_view_with_epoch(1))
        );
        // Reserved 视图同样可命中（stack 增长带由 MM 决定 commit）。
        let mut reserved = stack_view();
        reserved.state = MappingViewState::Reserved;
        let mut authority = FaultAuthority::armed_for_test();
        authority
            .install_initial_fixture(space_id(), binding(), &[reserved])
            .unwrap();
        assert_eq!(
            authority.classify_fault(space_id(), STACK_BASE, AccessKind::Write),
            Ok({
                let mut view = reserved;
                view.epoch = 1;
                view
            })
        );
        // 未命中（含区间紧邻的下一页）→ MemoryViolation。
        let authority = registered();
        assert_eq!(
            authority.classify_fault(space_id(), CODE_BASE + CODE_SIZE, AccessKind::Execute),
            Err(MemoryViolationReason::AddressNotInView)
        );
        // 超过 MaxPermissions → MemoryViolation（结构化携带 access/allowed）。
        assert_eq!(
            authority.classify_fault(space_id(), CODE_BASE, AccessKind::Write),
            Err(MemoryViolationReason::MaxPermissionsExceeded {
                access: AccessKind::Write,
                allowed: code_view().max_perms,
            })
        );
        // 非对齐 gva 归页后仍命中。
        assert_eq!(
            authority.classify_fault(space_id(), CODE_BASE + 0x123, AccessKind::Read),
            Ok(code_view_with_epoch(1))
        );
    }

    // ---- dispatch / FaultContext / FaultReply one-shot ----

    fn origin() -> FaultOrigin {
        FaultOrigin {
            subject: ExecutionSubject::User(UserId::new(10).unwrap()),
            workspace: WorkspaceId::new(20).unwrap(),
            package_instance: PackageInstanceId::new(30).unwrap(),
        }
    }

    fn charge_owner() -> ChargeOwner {
        ChargeOwner {
            subject: ExecutionSubject::User(UserId::new(10).unwrap()),
            workspace: WorkspaceId::new(20).unwrap(),
            package_instance: PackageInstanceId::new(30).unwrap(),
        }
    }

    fn process_ref() -> ObjectRef {
        ObjectRef::new(HandleType::Process, 0, 1).unwrap()
    }

    fn thread_key() -> ThreadKey {
        ThreadKey::new(0, 1).unwrap()
    }

    fn epoch() -> LifecycleEpoch {
        LifecycleEpoch::new(3).unwrap()
    }

    fn exit_id() -> ExitOperationId {
        ExitOperationId::new(81).unwrap()
    }

    fn teardown_key(space: AddressSpaceId) -> ResidentTeardownKey {
        ResidentTeardownKey::new(process_ref(), exit_id(), epoch(), space).unwrap()
    }

    fn bind(authority: &mut FaultAuthority, thread: ThreadKey) {
        authority
            .bind_thread(thread, process_ref(), epoch(), space_id(), origin())
            .unwrap();
    }

    fn resident_with(
        object_slot: u32,
        object_page_index: u64,
        share: PageShareMode,
        workspace: WorkspaceId,
    ) -> ResidentPageHandle {
        resident_with_scope(
            object_slot,
            object_page_index,
            share,
            SecurityScopeId::new(70).unwrap(),
            workspace,
        )
    }

    fn resident_with_scope(
        object_slot: u32,
        object_page_index: u64,
        share: PageShareMode,
        security_scope: SecurityScopeId,
        workspace: WorkspaceId,
    ) -> ResidentPageHandle {
        resident_from_source(
            object_slot,
            object_page_index,
            share,
            MemorySecurityClass::Ordinary,
            security_scope,
            workspace,
            ResidentPageSource::VerifiedImmutable,
        )
    }

    fn resident_from_source(
        object_slot: u32,
        object_page_index: u64,
        share: PageShareMode,
        security_class: MemorySecurityClass,
        security_scope: SecurityScopeId,
        workspace: WorkspaceId,
        source: ResidentPageSource,
    ) -> ResidentPageHandle {
        ResidentPageHandle::for_test(
            object_slot,
            MemoryObjectId {
                slot: object_slot,
                generation: 1,
            },
            object_page_index,
            share,
            security_class,
            security_scope,
            workspace,
            source,
        )
    }

    fn resident(object_slot: u32, object_page_index: u64) -> ResidentPageHandle {
        resident_with(
            object_slot,
            object_page_index,
            PageShareMode::Private,
            WorkspaceId::new(20).unwrap(),
        )
    }

    fn fresh_anonymous_resident(object_slot: u32, object_page_index: u64) -> ResidentPageHandle {
        resident_from_source(
            object_slot,
            object_page_index,
            PageShareMode::Private,
            MemorySecurityClass::Ordinary,
            SecurityScopeId::new(70).unwrap(),
            WorkspaceId::new(20).unwrap(),
            ResidentPageSource::FreshExclusiveUninitialized,
        )
    }

    fn install_code(page_index: u64) -> FaultReplyResult {
        FaultReplyResult::Install(InstallPage {
            object_page_index: page_index,
            final_permissions: code_view().max_perms,
            expected_mapping_epoch: 1,
            materialization: PageMaterialization::ExistingResident,
            resident: resident(7, page_index),
        })
    }

    fn install_stack(page_index: u64) -> FaultReplyResult {
        FaultReplyResult::Install(InstallPage {
            object_page_index: page_index,
            final_permissions: stack_view().max_perms,
            expected_mapping_epoch: 2,
            materialization: PageMaterialization::FreshAnonymousZero,
            resident: fresh_anonymous_resident(8, page_index),
        })
    }

    fn resident_request(
        resident: ResidentPageHandle,
        view: KernelMappingView,
        mapping_epoch: u32,
        fault_page_gva: u64,
        object_page_index: u64,
        materialization: PageMaterialization,
    ) -> FaultInstallRequest {
        FaultInstallRequest {
            thread: ObjectRef::new(HandleType::Thread, 0, 1).unwrap(),
            address_space: space_id(),
            mapping: view.mapping,
            mapping_epoch,
            fault_page_gva,
            object_page_index,
            final_permissions: view.max_perms,
            materialization,
            resident,
            expected_object: view.object,
            expected_object_kind: view.kind,
            expected_share: view.share,
            expected_security_class: view.security_class,
            expected_security_scope: view.security_scope,
            expected_workspace: view.workspace,
            charge_owner: view.charge_owner,
        }
    }

    fn resident_attachment(request: &FaultInstallRequest) -> ResidentAttachment {
        ResidentAttachment {
            address_space: request.address_space,
            mapping: request.mapping,
            mapping_epoch: request.mapping_epoch,
            gva: request.fault_page_gva,
            charge_owner: request.charge_owner,
        }
    }

    fn reclaim_seed(address_space: AddressSpaceId) -> PreparedAddressSpaceReclaimVmSeed {
        let mut vm = vm::VmCore::<4>::new();
        let root = vm.alloc_root().unwrap();
        PreparedAddressSpaceReclaimVmSeed::synthetic_for_resident_tests(
            process_ref(),
            exit_id(),
            epoch(),
            address_space,
            root,
        )
    }

    fn mapping_record(
        view: KernelMappingView,
        mapping: u64,
        generation: u32,
        base: u64,
        size: u64,
        perms: MappingViewPerms,
        population: crate::lifecycle::MappingPopulation,
    ) -> MappingRecord {
        MappingRecord {
            id: MappingId::new(mapping).unwrap(),
            generation,
            binding: crate::lifecycle::MappingObjectBinding {
                object: view.object,
                object_page_base: view.object_page_base,
                kind: view.kind,
                share: view.share,
                security_scope: view.security_scope,
                workspace: view.workspace,
                security_class: view.security_class,
            },
            charge_owner: view.charge_owner,
            read: perms.read,
            write: perms.write,
            execute: perms.execute,
            content_sealed: view.content_sealed,
            base,
            size,
            population,
            alignment: PAGE,
            guard_low_size: 0,
            guard_high_size: 0,
        }
    }

    fn bulk_record(
        view: KernelMappingView,
        mapping: u64,
        generation: u32,
        base: u64,
        write: bool,
    ) -> MappingRecord {
        MappingRecord {
            id: MappingId::new(mapping).unwrap(),
            generation,
            binding: crate::lifecycle::MappingObjectBinding {
                object: view.object,
                object_page_base: view.object_page_base,
                kind: view.kind,
                share: view.share,
                security_scope: view.security_scope,
                workspace: view.workspace,
                security_class: view.security_class,
            },
            charge_owner: view.charge_owner,
            read: true,
            write,
            execute: false,
            content_sealed: false,
            base,
            size: PAGE,
            population: crate::lifecycle::MappingPopulation::CustodyLatent,
            alignment: PAGE,
            guard_low_size: 0,
            guard_high_size: 0,
        }
    }

    fn installed_private_bulk_page() -> (
        ResidentPageAuthority<1, 3>,
        vm::ResolvedResidentPage,
        MappingRecord,
    ) {
        let mut pages = ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let view = stack_view();
        let owner_record = bulk_record(view, 700, 4, STACK_BASE, true);
        let receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_1000_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            71,
        )
        .unwrap();
        let (resolved, _) = pages
            .register_backing(
                receipt,
                view.object,
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let prepared = pages
            .prepare_initial_install(resolved, space_id(), owner_record, owner_record.base)
            .unwrap();
        pages.commit_fault_install(prepared);
        (pages, resolved, owner_record)
    }

    fn detached_private_page() -> (
        ResidentPageAuthority<1, 3>,
        vm::ResolvedResidentPage,
        ResidentTeardownKey,
    ) {
        let mut pages = ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let view = stack_view();
        let receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_2000_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            73,
        )
        .unwrap();
        let (resolved, _) = pages
            .register_backing(
                receipt,
                view.object,
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let record = mapping_record(
            view,
            710,
            4,
            STACK_BASE,
            PAGE,
            view.max_perms,
            crate::lifecycle::MappingPopulation::DownwardStack {
                committed_size: PAGE,
            },
        );
        let prepared = pages
            .prepare_initial_install(resolved, space_id(), record, record.base)
            .unwrap();
        pages.commit_fault_install(prepared);
        let key = teardown_key(space_id());
        let (prepared, _) = pages
            .prepare_address_space_detach(resolved.resident_id(), key)
            .unwrap();
        assert!(matches!(
            pages.commit_address_space_detach(prepared),
            ResidentDetachOutcome::RequiresScrub(_)
        ));
        (pages, resolved, key)
    }

    #[test]
    fn boot_resident_is_uninstallable_until_typed_seal_receipt_commits() {
        let mut pages: ResidentPageAuthority<1, 1> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let identity =
            BootResidentPageIdentity::new(BootGenerationId::new(7).unwrap(), 11, 1, 2, 3).unwrap();
        let reserved = pages.reserve_boot_page(identity).unwrap();
        let page = reserved.page();
        assert_eq!(
            pages.authorize_install(page),
            Err(KernelStatus::StaleHandle)
        );

        // A real Reserved slot is capacity: ordinary registration cannot observe the original
        // Vacant count and steal it while the boot transaction is still unpublished.
        let ordinary = ResidentBackingReceipt::from_hivebase(
            WorkspaceId::new(20).unwrap(),
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0003_0000_0000,
            ResidentPageSource::OwnedInitialized,
            40,
        )
        .unwrap();
        assert_eq!(
            pages.register_backing(
                ordinary,
                MemoryObjectId::new(8, 1).unwrap(),
                0,
                PageShareMode::Private,
                MemorySecurityClass::Ordinary,
                SecurityScopeId::new(9).unwrap(),
            ),
            Err(KernelStatus::ResourceExhausted)
        );

        let claims = BootResidentClaims {
            object: MemoryObjectId::new(4, 1).unwrap(),
            object_page_index: 9,
            kind: MappingObjectKind::SealedPackage,
            share: PageShareMode::ReadBorrowed,
            security_class: MemorySecurityClass::Ordinary,
            security_scope: SecurityScopeId::new(5).unwrap(),
            workspace: WorkspaceId::new(20).unwrap(),
        };
        let policy = BootResidentContentPolicy::CopySealed {
            root_image_digest: [0x41; 32],
            source_offset: 0x2000,
            source_bytes: vm::PAGE_SIZE as u32,
        };
        let backing = BootResidentBackingReceipt::from_hivebase(
            identity,
            page,
            claims.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0003_1000_0000,
            41,
        )
        .unwrap();
        pages
            .preflight_reserved_boot_backing(&reserved, &backing, claims, policy)
            .unwrap();
        let materializing = pages.commit_reserved_boot_backing(reserved, backing, claims, policy);
        assert_eq!(
            pages.authorize_install(page),
            Err(KernelStatus::StaleHandle)
        );

        assert!(ResidentContentReceipt::owned_initialized(
            identity,
            page,
            41,
            claims.object,
            claims.object_page_index,
            policy,
            50,
            [0x51; 32],
        )
        .is_none());
        let sealed = ResidentContentReceipt::verified_immutable(
            identity,
            page,
            41,
            claims.object,
            claims.object_page_index,
            policy,
            51,
            [0x52; 32],
            61,
        )
        .unwrap();
        let prepared = pages.prepare_boot_content(&materializing, sealed).unwrap();
        assert_eq!(
            pages.authorize_install(page),
            Err(KernelStatus::StaleHandle)
        );
        let fact = pages.commit_boot_content(materializing, prepared);
        assert_eq!(fact.page().resident_id(), page);
        assert_eq!(fact.source(), ResidentPageSource::VerifiedImmutable);
        assert_eq!(pages.boot_fact(page), Some(fact));
        assert_eq!(
            pages.source(page),
            Some(ResidentPageSource::VerifiedImmutable)
        );
        assert!(pages.authorize_install(page).is_ok());

        // Even a gateway-capable test cannot replay the old receipt after the slot is Live.
        let replay = ResidentContentReceipt::verified_immutable(
            identity,
            page,
            41,
            claims.object,
            claims.object_page_index,
            policy,
            51,
            [0x52; 32],
            61,
        )
        .unwrap();
        assert!(matches!(
            pages.prepare_boot_content(
                &MaterializingResidentPage {
                    page_slot: page.slot_for_authority() as usize,
                    generation: page.generation_for_authority(),
                    identity,
                    page,
                    resolved: fact.page(),
                    backing_operation: 41,
                },
                replay,
            ),
            Err(KernelStatus::StaleHandle)
        ));
    }

    #[test]
    fn boot_content_policy_cannot_relabel_sealed_or_private_claims() {
        let workspace = WorkspaceId::new(20).unwrap();
        let object = MemoryObjectId::new(4, 1).unwrap();
        let scope = SecurityScopeId::new(5).unwrap();
        let stack = BootResidentClaims {
            object,
            object_page_index: 0,
            kind: MappingObjectKind::Stack,
            share: PageShareMode::Private,
            security_class: MemorySecurityClass::Ordinary,
            security_scope: scope,
            workspace,
        };
        let sealed = BootResidentClaims {
            kind: MappingObjectKind::SealedPackage,
            share: PageShareMode::ReadBorrowed,
            ..stack
        };
        let secret = BootResidentClaims {
            security_class: MemorySecurityClass::SystemSecret,
            ..stack
        };
        let zero = BootResidentContentPolicy::ZeroPrivate;
        let copy_sealed = BootResidentContentPolicy::CopySealed {
            root_image_digest: [0x70; 32],
            source_offset: 0,
            source_bytes: vm::PAGE_SIZE as u32,
        };
        let copy_private = BootResidentContentPolicy::CopyPrivate {
            root_image_digest: [0x71; 32],
            source_offset: 0,
            source_bytes: vm::PAGE_SIZE as u32,
        };
        assert!(boot_content_policy_matches_claims(zero, stack));
        assert!(!boot_content_policy_matches_claims(zero, sealed));
        assert!(boot_content_policy_matches_claims(copy_sealed, sealed));
        assert!(!boot_content_policy_matches_claims(copy_sealed, stack));
        assert!(boot_content_policy_matches_claims(zero, secret));
        assert!(!boot_content_policy_matches_claims(copy_private, secret));
        assert!(!boot_content_policy_matches_claims(copy_sealed, secret));
    }

    #[test]
    fn boot_materializing_abort_requires_exact_scrub_and_advances_generation() {
        let mut pages: ResidentPageAuthority<1, 1> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let identity =
            BootResidentPageIdentity::new(BootGenerationId::new(8).unwrap(), 12, 0, 0, 0).unwrap();
        let reserved = pages.reserve_boot_page(identity).unwrap();
        let first_page = reserved.page();
        let claims = BootResidentClaims {
            object: MemoryObjectId::new(5, 1).unwrap(),
            object_page_index: 0,
            kind: MappingObjectKind::Anonymous,
            share: PageShareMode::Private,
            security_class: MemorySecurityClass::Ordinary,
            security_scope: SecurityScopeId::new(6).unwrap(),
            workspace: WorkspaceId::new(20).unwrap(),
        };
        let policy = BootResidentContentPolicy::CopyPrivate {
            root_image_digest: [0x61; 32],
            source_offset: 0x3000,
            source_bytes: vm::PAGE_SIZE as u32,
        };
        let backing = BootResidentBackingReceipt::from_hivebase(
            identity,
            first_page,
            claims.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0003_2000_0000,
            71,
        )
        .unwrap();
        pages
            .preflight_reserved_boot_backing(&reserved, &backing, claims, policy)
            .unwrap();
        let materializing = pages.commit_reserved_boot_backing(reserved, backing, claims, policy);
        let initialized = ResidentContentReceipt::owned_initialized(
            identity,
            first_page,
            71,
            claims.object,
            claims.object_page_index,
            policy,
            72,
            [0x62; 32],
        )
        .unwrap();
        let prepared = pages
            .prepare_boot_content(&materializing, initialized)
            .unwrap();
        pages.abort_boot_content(prepared);
        let wrong = ScrubbedResidentReceipt::from_hivebase(first_page, 72).unwrap();
        assert_eq!(
            pages
                .prepare_abort_materializing(&materializing, &wrong)
                .err(),
            Some(KernelStatus::OperationDenied)
        );
        let exact = ScrubbedResidentReceipt::from_hivebase(first_page, 71).unwrap();
        let abort = pages
            .prepare_abort_materializing(&materializing, &exact)
            .unwrap();
        pages.commit_abort_materializing(materializing, abort, exact);

        let next_identity =
            BootResidentPageIdentity::new(BootGenerationId::new(9).unwrap(), 13, 0, 0, 0).unwrap();
        let next = pages.reserve_boot_page(next_identity).unwrap();
        assert_eq!(
            next.page().slot_for_authority(),
            first_page.slot_for_authority()
        );
        assert_ne!(
            next.page().generation_for_authority(),
            first_page.generation_for_authority()
        );
        pages.abort_reserved_boot_page(next);
    }

    #[test]
    fn resident_authority_consumes_fresh_handle_and_binds_private_owner() {
        let mut pages: ResidentPageAuthority<2, 2> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let view = stack_view();
        let receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_0000_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            41,
        )
        .unwrap();
        let (resolved, fresh) = pages
            .register_backing(
                receipt,
                view.object,
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let page = resolved.resident_id();
        assert_eq!(pages.backing_operation(page), Some(41));
        let request = resident_request(
            fresh,
            view,
            2,
            STACK_BASE,
            0,
            PageMaterialization::FreshAnonymousZero,
        );
        let record = MappingRecord {
            id: view.mapping,
            generation: 2,
            binding: crate::lifecycle::MappingObjectBinding {
                object: view.object,
                object_page_base: view.object_page_base,
                kind: view.kind,
                share: view.share,
                security_scope: view.security_scope,
                workspace: view.workspace,
                security_class: view.security_class,
            },
            charge_owner: view.charge_owner,
            read: true,
            write: true,
            execute: false,
            content_sealed: false,
            base: STACK_BASE,
            size: PAGE,
            population: crate::lifecycle::MappingPopulation::DownwardStack {
                committed_size: PAGE,
            },
            alignment: 16,
            guard_low_size: PAGE,
            guard_high_size: PAGE,
        };
        let attachment = resident_attachment(&request);
        let prepared = pages
            .prepare_initial_install(resolved, space_id(), record, STACK_BASE)
            .unwrap();
        assert!(prepared.requires_zero());
        assert_eq!(prepared.resolved().resident_id(), page);
        assert!(matches!(
            pages.prepare_fault_install(&request),
            Err(KernelStatus::AlreadyCompleted)
        ));
        assert!(matches!(
            pages.authorize_install(page),
            Err(KernelStatus::StaleHandle)
        ));
        pages.abort_fault_install(prepared);
        let mut cross_object = record;
        cross_object.binding.object.slot += 1;
        assert!(matches!(
            pages.prepare_initial_install(resolved, space_id(), cross_object, STACK_BASE),
            Err(KernelStatus::OperationDenied)
        ));
        let prepared = pages
            .prepare_initial_install(resolved, space_id(), record, STACK_BASE)
            .unwrap();
        assert_eq!(pages.commit_fault_install(prepared).resident_id(), page);
        assert_eq!(
            pages.source(page),
            Some(ResidentPageSource::OwnedInitialized)
        );
        assert_eq!(pages.attachment_count(page), 1);

        // 成功 install 同时改变 source 并推进 authorization epoch：旧 fresh
        // handle 无法作为 fresh 或 existing 重放。
        assert!(matches!(
            pages.prepare_fault_install(&request),
            Err(KernelStatus::OperationDenied)
        ));
        assert!(matches!(
            pages.prepare_release_at(page, AddressSpaceId::new(1, 1).unwrap(), attachment.gva),
            Err(KernelStatus::OperationDenied)
        ));
        assert!(matches!(
            pages.prepare_release_at(page, attachment.address_space, attachment.gva + PAGE),
            Err(KernelStatus::OperationDenied)
        ));
        let release = pages
            .prepare_release_at(page, attachment.address_space, attachment.gva)
            .unwrap();
        pages.commit_release(release);
        assert_eq!(pages.attachment_count(page), 0);

        // 同一 private owner 可以用新 authorization 重装既有 bytes。
        let initialized = pages.authorize_install(page).unwrap();
        let existing = resident_request(
            initialized,
            view,
            2,
            STACK_BASE,
            0,
            PageMaterialization::ExistingResident,
        );
        let prepared = pages.prepare_fault_install(&existing).unwrap();
        assert!(!prepared.requires_zero());
        pages.commit_fault_install(prepared);
        let existing_attachment = resident_attachment(&existing);
        let release = pages
            .prepare_release_at(
                page,
                existing_attachment.address_space,
                existing_attachment.gva,
            )
            .unwrap();
        pages.commit_release(release);

        // Private owner 在首次发布时绑定 exact AddressSpace generation；即使
        // attachment 已释放，也不能把同一未 scrub 页交给另一个 AS。
        let mut foreign = existing;
        foreign.resident = pages.authorize_install(page).unwrap();
        foreign.address_space = AddressSpaceId::new(1, 1).unwrap();
        assert!(matches!(
            pages.prepare_fault_install(&foreign),
            Err(KernelStatus::OperationDenied)
        ));

        // 尚有 attachment 时不能回收；全部释放后也必须出示绑定 exact page
        // generation/旧 backing operation 的 scrub receipt。
        let reinstalled = pages.authorize_install(page).unwrap();
        let reinstalled = resident_request(
            reinstalled,
            view,
            2,
            STACK_BASE,
            0,
            PageMaterialization::ExistingResident,
        );
        let prepared = pages.prepare_fault_install(&reinstalled).unwrap();
        pages.commit_fault_install(prepared);
        let scrubbed = ScrubbedResidentReceipt::from_hivebase(page, 41).unwrap();
        assert!(matches!(
            pages.prepare_recycle(page, &scrubbed),
            Err(KernelStatus::OperationDenied)
        ));
        let reinstalled_attachment = resident_attachment(&reinstalled);
        let release = pages
            .prepare_release_at(
                page,
                reinstalled_attachment.address_space,
                reinstalled_attachment.gva,
            )
            .unwrap();
        pages.commit_release(release);
        let wrong_operation = ScrubbedResidentReceipt::from_hivebase(page, 42).unwrap();
        assert!(matches!(
            pages.prepare_recycle(page, &wrong_operation),
            Err(KernelStatus::OperationDenied)
        ));
        let scrubbed = ScrubbedResidentReceipt::from_hivebase(page, 41).unwrap();
        let recycle = pages.prepare_recycle(page, &scrubbed).unwrap();
        pages.commit_recycle(recycle, scrubbed);
        assert!(matches!(
            pages.authorize_install(page),
            Err(KernelStatus::StaleHandle)
        ));

        // 同一物理 backing 可在 HiveBase 重新授权后复用，但 resident identity
        // generation 必须推进；旧 page id 与旧 handle 都不能 ABA 复活。
        let replacement = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_0000_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            43,
        )
        .unwrap();
        let (replacement, _) = pages
            .register_backing(
                replacement,
                view.object,
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let replacement_page = replacement.resident_id();
        assert_ne!(replacement_page, page);
        assert!(matches!(
            pages.prepare_fault_install(&foreign),
            Err(KernelStatus::OperationDenied | KernelStatus::StaleHandle)
        ));
    }

    #[test]
    fn bulk_resident_custody_is_exact_linear_and_blocks_ambient_page_operations() {
        let provider_space = AddressSpaceId::new(1, 1).unwrap();

        for mode in [PageShareMode::ReadBorrowed, PageShareMode::WriteTransferred] {
            let (mut pages, resolved, owner_record) = installed_private_bulk_page();
            let page = resolved.resident_id();
            let provider_record = bulk_record(
                stack_view(),
                701,
                9,
                0x5000_0000,
                mode == PageShareMode::WriteTransferred,
            );
            let prepared = pages
                .prepare_bulk_publication(
                    page,
                    space_id(),
                    owner_record,
                    owner_record.base,
                    provider_space,
                    provider_record,
                    provider_record.base,
                    mode,
                )
                .unwrap();
            assert_eq!(prepared.resolved(), resolved);
            assert_eq!(pages.attachment_count(page), 1);
            assert_eq!(
                pages.authorize_install(page),
                Err(KernelStatus::StaleHandle)
            );
            pages.abort_bulk_publication(prepared);
            assert!(pages.authorize_install(page).is_ok());

            let prepared = pages
                .prepare_bulk_publication(
                    page,
                    space_id(),
                    owner_record,
                    owner_record.base,
                    provider_space,
                    provider_record,
                    provider_record.base,
                    mode,
                )
                .unwrap();
            assert_eq!(pages.commit_bulk_publication(prepared), resolved);
            assert_eq!(
                pages.attachment_count(page),
                if mode == PageShareMode::ReadBorrowed {
                    2
                } else {
                    1
                }
            );
            assert_eq!(
                pages.authorize_install(page),
                Err(KernelStatus::StaleHandle)
            );
            assert!(matches!(
                pages.prepare_release_at(page, space_id(), owner_record.base),
                Err(KernelStatus::OperationDenied)
            ));
            assert!(matches!(
                pages.prepare_dma_pin(
                    DmaPinId {
                        slot: 0,
                        generation: 1,
                    },
                    owner_record.binding.object,
                    owner_record.binding.object_page_base,
                    owner_record.binding.workspace,
                    owner_record.binding.security_scope,
                    owner_record.binding.security_class,
                    owner_record.binding.share,
                    &[resolved],
                ),
                Err(KernelStatus::OperationDenied)
            ));

            let returning = pages
                .prepare_bulk_return(
                    page,
                    space_id(),
                    owner_record,
                    owner_record.base,
                    provider_space,
                    provider_record,
                    provider_record.base,
                    mode,
                )
                .unwrap();
            assert_eq!(returning.resolved(), resolved);
            pages.abort_bulk_return(returning);
            let returning = pages
                .prepare_bulk_return(
                    page,
                    space_id(),
                    owner_record,
                    owner_record.base,
                    provider_space,
                    provider_record,
                    provider_record.base,
                    mode,
                )
                .unwrap();
            assert_eq!(pages.commit_bulk_return(returning), resolved);
            assert_eq!(pages.attachment_count(page), 1);
            assert!(pages.authorize_install(page).is_ok());
            assert!(pages
                .prepare_release_at(page, space_id(), owner_record.base)
                .is_ok());
        }
    }

    #[test]
    fn bulk_resident_custody_rejects_aliases_and_forged_provider_projection() {
        let (mut pages, resolved, owner_record) = installed_private_bulk_page();
        let page = resolved.resident_id();
        let provider_space = AddressSpaceId::new(1, 1).unwrap();
        let mut provider_record = bulk_record(stack_view(), 701, 9, 0x5000_0000, false);
        provider_record.binding.object_page_base = 1;
        assert!(matches!(
            pages.prepare_bulk_publication(
                page,
                space_id(),
                owner_record,
                owner_record.base,
                provider_space,
                provider_record,
                provider_record.base,
                PageShareMode::ReadBorrowed,
            ),
            Err(KernelStatus::OperationDenied)
        ));

        let alias = bulk_record(stack_view(), 702, 5, STACK_BASE + 2 * PAGE, true);
        let alias_install = pages
            .prepare_initial_install(resolved, space_id(), alias, alias.base)
            .unwrap();
        pages.commit_fault_install(alias_install);
        assert_eq!(pages.attachment_count(page), 2);
        let provider_record = bulk_record(stack_view(), 701, 9, 0x5000_0000, false);
        assert!(matches!(
            pages.prepare_bulk_publication(
                page,
                space_id(),
                owner_record,
                owner_record.base,
                provider_space,
                provider_record,
                provider_record.base,
                PageShareMode::ReadBorrowed,
            ),
            Err(KernelStatus::OperationDenied)
        ));
    }

    #[test]
    fn resident_authority_rejects_forgery_cross_claims_and_attachment_exhaustion() {
        let mut pages: ResidentPageAuthority<2, 2> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let mut view = code_view();
        view.share = PageShareMode::ReadBorrowed;
        let receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_0000_1000,
            ResidentPageSource::VerifiedImmutable,
            42,
        )
        .unwrap();
        let (resolved, handle) = pages
            .register_backing(
                receipt,
                view.object,
                0,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let page = resolved.resident_id();
        let request = resident_request(
            handle,
            view,
            1,
            CODE_BASE,
            0,
            PageMaterialization::ExistingResident,
        );

        let mut forged = request;
        forged.resident.integrity_tag[0] ^= 1;
        assert!(matches!(
            pages.prepare_fault_install(&forged),
            Err(KernelStatus::OperationDenied)
        ));
        let mut cross_object = request;
        cross_object.expected_object.slot += 1;
        assert!(matches!(
            pages.prepare_fault_install(&cross_object),
            Err(KernelStatus::OperationDenied)
        ));
        let mut cross_charge = request;
        cross_charge.charge_owner.workspace = WorkspaceId::new(21).unwrap();
        assert!(matches!(
            pages.prepare_fault_install(&cross_charge),
            Err(KernelStatus::OperationDenied)
        ));
        let mut writable = request;
        writable.final_permissions.write = true;
        writable.final_permissions.execute = false;
        assert!(matches!(
            pages.prepare_fault_install(&writable),
            Err(KernelStatus::OperationDenied)
        ));

        let first = pages.prepare_fault_install(&request).unwrap();
        pages.commit_fault_install(first);
        assert_eq!(pages.attachment_count(page), 1);
        let mut duplicate_pte = request;
        duplicate_pte.resident = pages.authorize_install(page).unwrap();
        duplicate_pte.mapping = MappingId::new(103).unwrap();
        assert!(matches!(
            pages.prepare_fault_install(&duplicate_pte),
            Err(KernelStatus::OperationDenied)
        ));
        let second_handle = pages.authorize_install(page).unwrap();
        let mut second = request;
        second.resident = second_handle;
        second.address_space = AddressSpaceId::new(1, 1).unwrap();
        second.mapping = MappingId::new(101).unwrap();
        second.fault_page_gva += PAGE;
        let second = pages.prepare_fault_install(&second).unwrap();
        pages.commit_fault_install(second);
        assert_eq!(pages.attachment_count(page), 2);
        let mut third = request;
        third.resident = pages.authorize_install(page).unwrap();
        third.address_space = AddressSpaceId::new(1, 2).unwrap();
        third.mapping = MappingId::new(102).unwrap();
        third.fault_page_gva += 2 * PAGE;
        assert!(matches!(
            pages.prepare_fault_install(&third),
            Err(KernelStatus::ResourceExhausted)
        ));

        // 同一 live backing 不能经第二张 gateway receipt 获得另一个 page identity。
        let duplicate = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_0000_1000,
            ResidentPageSource::VerifiedImmutable,
            43,
        )
        .unwrap();
        assert!(matches!(
            pages.register_backing(
                duplicate,
                MemoryObjectId {
                    slot: 9,
                    generation: 1,
                },
                0,
                PageShareMode::ReadBorrowed,
                view.security_class,
                view.security_scope,
            ),
            Err(KernelStatus::OperationDenied)
        ));
    }

    #[test]
    fn resident_secret_rejects_verified_immutable_backing() {
        let mut pages: ResidentPageAuthority<1, 1> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let receipt = ResidentBackingReceipt::from_hivebase(
            WorkspaceId::new(20).unwrap(),
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_6000_0000,
            ResidentPageSource::VerifiedImmutable,
            91,
        )
        .unwrap();
        assert_eq!(
            pages.register_backing(
                receipt,
                MemoryObjectId::new(9, 1).unwrap(),
                0,
                PageShareMode::Private,
                MemorySecurityClass::SystemSecret,
                SecurityScopeId::new(70).unwrap(),
            ),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn d130_detach_prepares_same_address_space_aliases_once() {
        let mut pages: ResidentPageAuthority<1, 3> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let view = stack_view();
        let receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_3000_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            81,
        )
        .unwrap();
        let (resolved, _) = pages
            .register_backing(
                receipt,
                view.object,
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let page = resolved.resident_id();
        let primary = mapping_record(
            view,
            720,
            5,
            STACK_BASE,
            PAGE,
            view.max_perms,
            crate::lifecycle::MappingPopulation::DownwardStack {
                committed_size: PAGE,
            },
        );
        let alias = mapping_record(
            view,
            721,
            6,
            STACK_BASE + 2 * PAGE,
            PAGE,
            view.max_perms,
            crate::lifecycle::MappingPopulation::FullyMapped,
        );
        let prepared = pages
            .prepare_initial_install(resolved, space_id(), primary, primary.base)
            .unwrap();
        pages.commit_fault_install(prepared);
        let prepared = pages
            .prepare_initial_install(resolved, space_id(), alias, alias.base)
            .unwrap();
        pages.commit_fault_install(prepared);
        let key = teardown_key(space_id());
        let (prepared, fact) = pages.prepare_address_space_detach(page, key).unwrap();
        let attachments = fact.detached_attachments();
        assert_eq!(fact.teardown_key(), key);
        assert_eq!(fact.teardown_key().process(), process_ref());
        assert_eq!(fact.teardown_key().exit_operation(), exit_id());
        assert_eq!(fact.teardown_key().lifecycle_epoch(), epoch());
        assert_eq!(fact.resolved(), resolved);
        assert_eq!(fact.backing_operation(), 81);
        assert_eq!(
            fact.hivebase_workspace(),
            WorkspaceResourceIdentity::new(1, 1).unwrap()
        );
        assert_eq!(fact.boot_identity(), None);
        assert_eq!(fact.content_operation(), 0);
        assert_eq!(fact.content_digest(), [0; 32]);
        assert_eq!(fact.seal_epoch(), 0);
        assert_eq!(
            fact.disposition(),
            ResidentDetachDispositionKind::RequiresScrub
        );
        assert_eq!(fact.detached_attachment_count(), 2);
        assert_eq!(fact.remaining_attachment_count(), 0);
        assert_eq!(attachments[0].unwrap().gva, primary.base);
        assert_eq!(attachments[1].unwrap().gva, alias.base);
        assert!(attachments[2].is_none());
        let outcome = pages.commit_address_space_detach(prepared);
        let ResidentDetachOutcome::RequiresScrub(detached) = outcome else {
            panic!("same-AS aliases must collapse into one detached disposition");
        };
        assert_eq!(detached.page(), page);
        assert_eq!(detached.claims().share, PageShareMode::Private);
        assert_eq!(detached.detached_attachment_count(), 2);
        assert_eq!(detached.remaining_attachment_count(), 0);
        assert!(pages.is_detached(page));
        assert_eq!(pages.attachment_count(page), 0);
        let persisted = pages.detached_fact(key, page).unwrap();
        assert_eq!(persisted, detached);
        assert_eq!(persisted.detached_attachments(), attachments);
    }

    #[test]
    fn d130_zero_ref_detached_blocks_ambient_operations_until_exact_scrub() {
        let (mut pages, resolved, key) = detached_private_page();
        let page = resolved.resident_id();
        assert!(pages.is_detached(page));
        assert_eq!(
            pages.authorize_install(page),
            Err(KernelStatus::StaleHandle)
        );
        assert!(matches!(
            pages.prepare_dma_pin(
                DmaPinId {
                    slot: 0,
                    generation: 1,
                },
                stack_view().object,
                stack_view().object_page_base,
                stack_view().workspace,
                stack_view().security_scope,
                stack_view().security_class,
                stack_view().share,
                &[resolved],
            ),
            Err(KernelStatus::StaleHandle)
        ));
        let scrubbed = ScrubbedResidentReceipt::from_hivebase(page, 73).unwrap();
        assert!(matches!(
            pages.prepare_recycle(page, &scrubbed),
            Err(KernelStatus::StaleHandle)
        ));
        let detached = pages.detached_fact(key, page).unwrap();
        assert_eq!(detached.page(), page);
        assert_eq!(
            detached.hivebase_workspace(),
            WorkspaceResourceIdentity::new(1, 1).unwrap()
        );
        assert_eq!(detached.boot_identity(), None);
        assert_eq!(detached.content_operation(), 0);
        assert_eq!(detached.content_digest(), [0; 32]);
        assert_eq!(detached.seal_epoch(), 0);
        assert_eq!(detached.detached_attachment_count(), 1);
        assert_eq!(detached.detached_attachments()[0].unwrap().gva, STACK_BASE);
        assert_eq!(detached.remaining_attachment_count(), 0);
        assert_eq!(
            pages.detached_scrub_request(key, page),
            Ok(ResidentScrubRequest::new(page, 73).unwrap())
        );
    }

    #[test]
    fn d130_detached_scrub_is_exact_idempotent_and_wrong_inputs_have_zero_effect() {
        let (mut pages, resolved, key) = detached_private_page();
        let page = resolved.resident_id();
        let request = pages.detached_scrub_request(key, page).unwrap();
        assert_eq!(pages.detached_scrub_request(key, page).unwrap(), request);
        let wrong_scrub = ScrubbedResidentReceipt::from_hivebase(page, 74).unwrap();
        assert!(matches!(
            pages.prepare_detached_recycle(key, page, &wrong_scrub),
            Err(KernelStatus::OperationDenied)
        ));
        assert!(pages.is_detached(page));
        assert_eq!(pages.backing_operation(page), Some(73));
        let scrubbed = ScrubbedResidentReceipt::from_hivebase(page, 73).unwrap();
        let recycle = pages
            .prepare_detached_recycle(key, page, &scrubbed)
            .unwrap();
        pages.commit_recycle(recycle, scrubbed);
        assert!(!pages.is_detached(page));
        assert_eq!(
            pages.authorize_install(page),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn d130_read_borrowed_detach_retains_only_other_address_space_attachments() {
        let mut pages: ResidentPageAuthority<1, 3> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let mut view = code_view();
        view.share = PageShareMode::ReadBorrowed;
        let receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_4000_0000,
            ResidentPageSource::VerifiedImmutable,
            82,
        )
        .unwrap();
        let (resolved, handle) = pages
            .register_backing(
                receipt,
                view.object,
                0,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let page = resolved.resident_id();
        let owner_request = resident_request(
            handle,
            view,
            1,
            CODE_BASE,
            0,
            PageMaterialization::ExistingResident,
        );
        let prepared = pages.prepare_fault_install(&owner_request).unwrap();
        pages.commit_fault_install(prepared);
        let provider_space = AddressSpaceId::new(1, 1).unwrap();
        let mut provider_request = owner_request;
        provider_request.resident = pages.authorize_install(page).unwrap();
        provider_request.address_space = provider_space;
        provider_request.mapping = MappingId::new(101).unwrap();
        provider_request.mapping_epoch = 2;
        provider_request.fault_page_gva = 0x5000_0000;
        let prepared = pages.prepare_fault_install(&provider_request).unwrap();
        pages.commit_fault_install(prepared);
        let provider_attachment = resident_attachment(&provider_request);

        // A secret claim must never take the retained-shared path, even if an internal
        // projection is corrupted after publication.
        if let ResidentPageSlot::Live { claims, .. } = &mut pages.pages[0] {
            claims.security_class = MemorySecurityClass::SystemSecret;
        } else {
            panic!("registered page must be live");
        }
        assert!(matches!(
            pages.prepare_address_space_detach(page, teardown_key(space_id())),
            Err(KernelStatus::OperationDenied)
        ));
        if let ResidentPageSlot::Live { claims, .. } = &mut pages.pages[0] {
            claims.security_class = MemorySecurityClass::Ordinary;
        } else {
            panic!("registered page must remain live");
        }

        let (prepared, fact) = pages
            .prepare_address_space_detach(page, teardown_key(space_id()))
            .unwrap();
        let owner_attachment = resident_attachment(&owner_request);
        assert_eq!(fact.claims().share, PageShareMode::ReadBorrowed);
        assert_eq!(
            fact.disposition(),
            ResidentDetachDispositionKind::RetainedSharedCandidate
        );
        assert_eq!(fact.detached_attachment_count(), 1);
        assert_eq!(fact.remaining_attachment_count(), 1);
        assert_eq!(fact.detached_attachments()[0], Some(owner_attachment));
        assert_eq!(fact.remaining_attachments()[0], Some(provider_attachment));
        let outcome = pages.commit_address_space_detach(prepared);
        let ResidentDetachOutcome::RetainedSharedCandidate(retained) = outcome else {
            panic!("read-borrowed pages with remaining attachments must stay live");
        };
        assert_eq!(retained.claims().share, PageShareMode::ReadBorrowed);
        assert_eq!(retained.detached_attachment_count(), 1);
        assert_eq!(retained.remaining_attachment_count(), 1);
        assert_eq!(retained.detached_attachments()[0], Some(owner_attachment));
        assert_eq!(
            retained.remaining_attachments()[0],
            Some(provider_attachment)
        );
        assert!(matches!(
            pages.prepare_release_at(
                page,
                owner_request.address_space,
                owner_request.fault_page_gva
            ),
            Err(KernelStatus::OperationDenied)
        ));
        let release = pages
            .prepare_release_at(
                page,
                provider_attachment.address_space,
                provider_attachment.gva,
            )
            .unwrap();
        pages.commit_release(release);
        assert_eq!(pages.attachment_count(page), 0);
    }

    #[test]
    fn d130_reclaim_inspection_reports_exact_page_and_remaining_owner() {
        let mut pages: ResidentPageAuthority<1, 3> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let mut view = code_view();
        view.share = PageShareMode::ReadBorrowed;
        let receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_4100_0000,
            ResidentPageSource::VerifiedImmutable,
            83,
        )
        .unwrap();
        let (resolved, handle) = pages
            .register_backing(
                receipt,
                view.object,
                0,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let page = resolved.resident_id();
        let owner_request = resident_request(
            handle,
            view,
            7,
            CODE_BASE,
            0,
            PageMaterialization::ExistingResident,
        );
        let prepared = pages.prepare_fault_install(&owner_request).unwrap();
        pages.commit_fault_install(prepared);
        let provider_space = AddressSpaceId::new(1, 1).unwrap();
        let mut provider_request = owner_request;
        provider_request.resident = pages.authorize_install(page).unwrap();
        provider_request.address_space = provider_space;
        provider_request.mapping = MappingId::new(131).unwrap();
        provider_request.mapping_epoch = 8;
        provider_request.fault_page_gva = 0x5000_0000;
        let prepared = pages.prepare_fault_install(&provider_request).unwrap();
        pages.commit_fault_install(prepared);

        let owner_record = mapping_record(
            view,
            owner_request.mapping.raw(),
            owner_request.mapping_epoch,
            owner_request.fault_page_gva,
            PAGE,
            owner_request.final_permissions,
            crate::lifecycle::MappingPopulation::FullyMapped,
        );
        let mut remaining = [None; 2];
        let mut remaining_count = 0usize;
        let observation = pages
            .inspect_reclaim_site(
                &reclaim_seed(space_id()),
                ResidentReclaimSite {
                    page,
                    address_space: space_id(),
                    record: owner_record,
                    gva: owner_request.fault_page_gva,
                    perms: vm::PagePerms {
                        read: owner_request.final_permissions.read,
                        write: owner_request.final_permissions.write,
                        execute: owner_request.final_permissions.execute,
                    },
                },
                &mut |attachment| {
                    remaining[remaining_count] = Some(attachment);
                    remaining_count += 1;
                    Ok(())
                },
            )
            .unwrap();

        assert_eq!(observation.page, page);
        assert_eq!(observation.object, view.object);
        assert_eq!(observation.object_page_index, 0);
        assert_eq!(observation.resolved, resolved);
        assert_eq!(observation.backing_operation, 83);
        assert_eq!(
            observation.hivebase_workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap()
        );
        assert_eq!(observation.boot_identity, None);
        assert_eq!(observation.content_operation, 0);
        assert_eq!(observation.content_digest, [0; 32]);
        assert_eq!(observation.seal_epoch, 0);
        assert_eq!(observation.share, PageShareMode::ReadBorrowed);
        assert_eq!(observation.security_class, view.security_class);
        assert_eq!(observation.security_scope, view.security_scope);
        assert_eq!(observation.workspace, view.workspace);
        assert_eq!(observation.source, ResidentPageSource::VerifiedImmutable);
        assert_eq!(
            observation.disposition,
            ResidentDetachDispositionKind::RetainedSharedCandidate
        );
        assert_eq!(observation.detached_attachment_count, 1);
        assert_eq!(observation.remaining_attachment_count, 1);
        assert_eq!(remaining_count, 1);
        assert_eq!(
            remaining[0],
            Some(ResidentReclaimAttachmentObservation {
                page,
                address_space: provider_request.address_space,
                mapping: provider_request.mapping,
                mapping_epoch: provider_request.mapping_epoch,
                gva: provider_request.fault_page_gva,
                charge_owner: provider_request.charge_owner,
            })
        );
    }

    #[test]
    fn d130_reclaim_inspection_rejects_mapping_or_charge_drift() {
        let mut pages: ResidentPageAuthority<1, 2> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let view = stack_view();
        let record = mapping_record(
            view,
            740,
            9,
            STACK_BASE,
            PAGE,
            view.max_perms,
            crate::lifecycle::MappingPopulation::DownwardStack {
                committed_size: PAGE,
            },
        );
        let receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_4200_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            84,
        )
        .unwrap();
        let (resolved, _) = pages
            .register_backing(
                receipt,
                view.object,
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let prepared = pages
            .prepare_initial_install(resolved, space_id(), record, record.base)
            .unwrap();
        pages.commit_fault_install(prepared);
        let page = resolved.resident_id();

        let mut wrong_epoch = record;
        wrong_epoch.generation += 1;
        assert_eq!(
            pages.inspect_reclaim_site(
                &reclaim_seed(space_id()),
                ResidentReclaimSite {
                    page,
                    address_space: space_id(),
                    record: wrong_epoch,
                    gva: record.base,
                    perms: vm::PagePerms {
                        read: record.read,
                        write: record.write,
                        execute: record.execute,
                    },
                },
                &mut |_| Ok(()),
            ),
            Err(KernelStatus::OperationDenied)
        );

        let mut wrong_charge = record;
        wrong_charge.charge_owner.workspace = WorkspaceId::new(99).unwrap();
        assert_eq!(
            pages.inspect_reclaim_site(
                &reclaim_seed(space_id()),
                ResidentReclaimSite {
                    page,
                    address_space: space_id(),
                    record: wrong_charge,
                    gva: record.base,
                    perms: vm::PagePerms {
                        read: record.read,
                        write: record.write,
                        execute: record.execute,
                    },
                },
                &mut |_| Ok(()),
            ),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn d130_reclaim_inspection_rejects_illegal_source_kind_pairs() {
        let mut stack_pages: ResidentPageAuthority<1, 2> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let stack_view = stack_view();
        let stack_record = mapping_record(
            stack_view,
            741,
            10,
            STACK_BASE,
            PAGE,
            stack_view.max_perms,
            crate::lifecycle::MappingPopulation::DownwardStack {
                committed_size: PAGE,
            },
        );
        let stack_receipt = ResidentBackingReceipt::from_hivebase(
            stack_view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_4210_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            86,
        )
        .unwrap();
        let (stack_resolved, _) = stack_pages
            .register_backing(
                stack_receipt,
                stack_view.object,
                stack_view.object_page_base,
                stack_view.share,
                stack_view.security_class,
                stack_view.security_scope,
            )
            .unwrap();
        let prepared = stack_pages
            .prepare_initial_install(stack_resolved, space_id(), stack_record, stack_record.base)
            .unwrap();
        stack_pages.commit_fault_install(prepared);
        let stack_page = stack_resolved.resident_id();
        match &mut stack_pages.pages[stack_page.slot_for_authority() as usize] {
            ResidentPageSlot::Live { claims, .. } => {
                claims.source = ResidentPageSource::VerifiedImmutable;
            }
            _ => unreachable!("installed stack page must stay live"),
        }
        assert_eq!(
            stack_pages.inspect_reclaim_site(
                &reclaim_seed(space_id()),
                ResidentReclaimSite {
                    page: stack_page,
                    address_space: space_id(),
                    record: stack_record,
                    gva: stack_record.base,
                    perms: vm::PagePerms {
                        read: stack_record.read,
                        write: stack_record.write,
                        execute: stack_record.execute,
                    },
                },
                &mut |_| Ok(()),
            ),
            Err(KernelStatus::OperationDenied)
        );

        let mut code_pages: ResidentPageAuthority<1, 2> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let code_view = code_view();
        let code_record = mapping_record(
            code_view,
            742,
            11,
            CODE_BASE,
            PAGE,
            code_view.max_perms,
            crate::lifecycle::MappingPopulation::FullyMapped,
        );
        let code_receipt = ResidentBackingReceipt::from_hivebase(
            code_view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_4220_0000,
            ResidentPageSource::VerifiedImmutable,
            87,
        )
        .unwrap();
        let (code_resolved, _) = code_pages
            .register_backing(
                code_receipt,
                code_view.object,
                code_view.object_page_base,
                code_view.share,
                code_view.security_class,
                code_view.security_scope,
            )
            .unwrap();
        let prepared = code_pages
            .prepare_initial_install(code_resolved, space_id(), code_record, code_record.base)
            .unwrap();
        code_pages.commit_fault_install(prepared);
        let code_page = code_resolved.resident_id();
        match &mut code_pages.pages[code_page.slot_for_authority() as usize] {
            ResidentPageSlot::Live { claims, .. } => {
                claims.source = ResidentPageSource::OwnedInitialized;
            }
            _ => unreachable!("installed code page must stay live"),
        }
        assert_eq!(
            code_pages.inspect_reclaim_site(
                &reclaim_seed(space_id()),
                ResidentReclaimSite {
                    page: code_page,
                    address_space: space_id(),
                    record: code_record,
                    gva: code_record.base,
                    perms: vm::PagePerms {
                        read: code_record.read,
                        write: code_record.write,
                        execute: code_record.execute,
                    },
                },
                &mut |_| Ok(()),
            ),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn d130_reclaim_target_attachment_enumeration_preserves_alias_multiplicity() {
        let mut pages: ResidentPageAuthority<1, 3> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let view = stack_view();
        let receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_4300_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            85,
        )
        .unwrap();
        let (resolved, _) = pages
            .register_backing(
                receipt,
                view.object,
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let page = resolved.resident_id();
        let primary = mapping_record(
            view,
            750,
            10,
            STACK_BASE,
            PAGE,
            view.max_perms,
            crate::lifecycle::MappingPopulation::DownwardStack {
                committed_size: PAGE,
            },
        );
        let alias = mapping_record(
            view,
            751,
            11,
            STACK_BASE + 2 * PAGE,
            PAGE,
            view.max_perms,
            crate::lifecycle::MappingPopulation::FullyMapped,
        );
        let prepared = pages
            .prepare_initial_install(resolved, space_id(), primary, primary.base)
            .unwrap();
        pages.commit_fault_install(prepared);
        let prepared = pages
            .prepare_initial_install(resolved, space_id(), alias, alias.base)
            .unwrap();
        pages.commit_fault_install(prepared);

        let mut attachments = [None; 3];
        let mut count = 0usize;
        pages
            .for_each_reclaim_target_attachment(&reclaim_seed(space_id()), &mut |attachment| {
                attachments[count] = Some(attachment);
                count += 1;
                Ok(())
            })
            .unwrap();

        assert_eq!(count, 2);
        assert_eq!(
            attachments[0],
            Some(ResidentReclaimAttachmentObservation {
                page,
                address_space: space_id(),
                mapping: primary.id,
                mapping_epoch: primary.generation,
                gva: primary.base,
                charge_owner: primary.charge_owner,
            })
        );
        assert_eq!(
            attachments[1],
            Some(ResidentReclaimAttachmentObservation {
                page,
                address_space: space_id(),
                mapping: alias.id,
                mapping_epoch: alias.generation,
                gva: alias.base,
                charge_owner: alias.charge_owner,
            })
        );
    }

    #[test]
    fn d130_reclaim_target_page_cursor_visits_alias_page_once_and_is_stable() {
        let mut pages: ResidentPageAuthority<1, 3> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let view = stack_view();
        let receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_4310_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            88,
        )
        .unwrap();
        let (resolved, _) = pages
            .register_backing(
                receipt,
                view.object,
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let page = resolved.resident_id();
        let primary = mapping_record(
            view,
            752,
            12,
            STACK_BASE,
            PAGE,
            view.max_perms,
            crate::lifecycle::MappingPopulation::DownwardStack {
                committed_size: PAGE,
            },
        );
        let alias = mapping_record(
            view,
            753,
            13,
            STACK_BASE + 2 * PAGE,
            PAGE,
            view.max_perms,
            crate::lifecycle::MappingPopulation::FullyMapped,
        );
        let prepared = pages
            .prepare_initial_install(resolved, space_id(), primary, primary.base)
            .unwrap();
        pages.commit_fault_install(prepared);
        let prepared = pages
            .prepare_initial_install(resolved, space_id(), alias, alias.base)
            .unwrap();
        pages.commit_fault_install(prepared);

        let seed = reclaim_seed(space_id());
        assert_eq!(
            pages.next_reclaim_target_page(&seed, None).unwrap(),
            Some(page)
        );
        assert_eq!(
            pages.next_reclaim_target_page(&seed, Some(page)),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            pages.next_reclaim_target_page(&seed, None).unwrap(),
            Some(page)
        );
    }

    #[test]
    fn d130_reclaim_target_page_cursor_advances_after_detach_commit() {
        let mut pages: ResidentPageAuthority<2, 2> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let view = stack_view();
        let first_receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_4320_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            89,
        )
        .unwrap();
        let second_receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_4330_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            90,
        )
        .unwrap();
        let (first_resolved, _) = pages
            .register_backing(
                first_receipt,
                view.object,
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let (second_resolved, _) = pages
            .register_backing(
                second_receipt,
                MemoryObjectId {
                    slot: view.object.slot + 1,
                    generation: view.object.generation,
                },
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let first_page = first_resolved.resident_id();
        let second_page = second_resolved.resident_id();
        let first_record = mapping_record(
            view,
            754,
            14,
            STACK_BASE,
            PAGE,
            view.max_perms,
            crate::lifecycle::MappingPopulation::DownwardStack {
                committed_size: PAGE,
            },
        );
        let mut second_view = view;
        second_view.object = MemoryObjectId {
            slot: view.object.slot + 1,
            generation: view.object.generation,
        };
        let second_record = mapping_record(
            second_view,
            755,
            15,
            STACK_BASE + 2 * PAGE,
            PAGE,
            second_view.max_perms,
            crate::lifecycle::MappingPopulation::DownwardStack {
                committed_size: PAGE,
            },
        );
        let prepared = pages
            .prepare_initial_install(first_resolved, space_id(), first_record, first_record.base)
            .unwrap();
        pages.commit_fault_install(prepared);
        let prepared = pages
            .prepare_initial_install(
                second_resolved,
                space_id(),
                second_record,
                second_record.base,
            )
            .unwrap();
        pages.commit_fault_install(prepared);

        let seed = reclaim_seed(space_id());
        assert_eq!(
            pages.next_reclaim_target_page(&seed, None).unwrap(),
            Some(first_page)
        );
        let (prepared, fact) = pages
            .prepare_reclaim_target_detach(&seed, first_page)
            .unwrap();
        assert_eq!(fact.page(), first_page);
        let ResidentDetachOutcome::RequiresScrub(detached) =
            pages.commit_address_space_detach(prepared)
        else {
            panic!("zero-reference page must detach into scrub state");
        };
        assert_eq!(detached.page(), first_page);
        assert_eq!(
            pages
                .next_reclaim_target_page(&seed, Some(first_page))
                .unwrap(),
            Some(second_page)
        );
        assert_eq!(
            pages.next_reclaim_target_page(&seed, Some(second_page)),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn d130_reclaim_target_page_cursor_skips_foreign_pages() {
        let mut pages: ResidentPageAuthority<2, 2> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let view = stack_view();
        let target_receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_4340_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            91,
        )
        .unwrap();
        let foreign_receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_4350_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            92,
        )
        .unwrap();
        let (target_resolved, _) = pages
            .register_backing(
                target_receipt,
                view.object,
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let (foreign_resolved, _) = pages
            .register_backing(
                foreign_receipt,
                MemoryObjectId {
                    slot: view.object.slot + 1,
                    generation: view.object.generation,
                },
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let target_record = mapping_record(
            view,
            756,
            16,
            STACK_BASE,
            PAGE,
            view.max_perms,
            crate::lifecycle::MappingPopulation::DownwardStack {
                committed_size: PAGE,
            },
        );
        let mut foreign_view = view;
        foreign_view.object = MemoryObjectId {
            slot: view.object.slot + 1,
            generation: view.object.generation,
        };
        let foreign_record = mapping_record(
            foreign_view,
            757,
            17,
            STACK_BASE + 2 * PAGE,
            PAGE,
            foreign_view.max_perms,
            crate::lifecycle::MappingPopulation::DownwardStack {
                committed_size: PAGE,
            },
        );
        let prepared = pages
            .prepare_initial_install(
                target_resolved,
                space_id(),
                target_record,
                target_record.base,
            )
            .unwrap();
        pages.commit_fault_install(prepared);
        let foreign_space = AddressSpaceId::new(9, 1).unwrap();
        let prepared = pages
            .prepare_initial_install(
                foreign_resolved,
                foreign_space,
                foreign_record,
                foreign_record.base,
            )
            .unwrap();
        pages.commit_fault_install(prepared);

        let seed = reclaim_seed(space_id());
        assert_eq!(
            pages.next_reclaim_target_page(&seed, None).unwrap(),
            Some(target_resolved.resident_id())
        );
        assert_eq!(
            pages.next_reclaim_target_page(&seed, Some(target_resolved.resident_id())),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn d130_reclaim_target_page_cursor_rejects_foreign_or_stale_previous_page() {
        let mut pages: ResidentPageAuthority<2, 2> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let view = stack_view();
        let target_receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_4360_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            93,
        )
        .unwrap();
        let foreign_receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_4370_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            94,
        )
        .unwrap();
        let (target_resolved, _) = pages
            .register_backing(
                target_receipt,
                view.object,
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let (foreign_resolved, _) = pages
            .register_backing(
                foreign_receipt,
                MemoryObjectId {
                    slot: view.object.slot + 1,
                    generation: view.object.generation,
                },
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let target_record = mapping_record(
            view,
            758,
            18,
            STACK_BASE,
            PAGE,
            view.max_perms,
            crate::lifecycle::MappingPopulation::DownwardStack {
                committed_size: PAGE,
            },
        );
        let mut foreign_view = view;
        foreign_view.object = MemoryObjectId {
            slot: view.object.slot + 1,
            generation: view.object.generation,
        };
        let foreign_record = mapping_record(
            foreign_view,
            759,
            19,
            STACK_BASE + 2 * PAGE,
            PAGE,
            foreign_view.max_perms,
            crate::lifecycle::MappingPopulation::DownwardStack {
                committed_size: PAGE,
            },
        );
        let prepared = pages
            .prepare_initial_install(
                target_resolved,
                space_id(),
                target_record,
                target_record.base,
            )
            .unwrap();
        pages.commit_fault_install(prepared);
        let foreign_space = AddressSpaceId::new(9, 1).unwrap();
        let prepared = pages
            .prepare_initial_install(
                foreign_resolved,
                foreign_space,
                foreign_record,
                foreign_record.base,
            )
            .unwrap();
        pages.commit_fault_install(prepared);

        let seed = reclaim_seed(space_id());
        assert_eq!(
            pages.next_reclaim_target_page(&seed, Some(foreign_resolved.resident_id())),
            Err(KernelStatus::OperationDenied)
        );
        let stale = vm::ResidentPageId::new(
            target_resolved.resident_id().slot_for_authority(),
            target_resolved.resident_id().generation_for_authority() + 1,
        )
        .unwrap();
        assert_eq!(
            pages.next_reclaim_target_page(&seed, Some(stale)),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn d130_private_and_write_transferred_remaining_attachments_are_rejected_without_effect() {
        let (mut private_pages, resolved, owner_record) = installed_private_bulk_page();
        let page = resolved.resident_id();
        let owner_attachment = ResidentAttachment {
            address_space: space_id(),
            mapping: owner_record.id,
            mapping_epoch: owner_record.generation,
            gva: owner_record.base,
            charge_owner: owner_record.charge_owner,
        };
        let foreign_attachment = ResidentAttachment {
            address_space: AddressSpaceId::new(1, 1).unwrap(),
            mapping: MappingId::new(730).unwrap(),
            mapping_epoch: 1,
            gva: 0x6000_0000,
            charge_owner: owner_record.charge_owner,
        };
        private_pages.pages[page.slot_for_authority() as usize] =
            match private_pages.pages[page.slot_for_authority() as usize] {
                ResidentPageSlot::Live {
                    generation,
                    authorization_epoch,
                    claims,
                    resolved,
                    backing_operation,
                    hivebase_workspace,
                    boot_identity,
                    content_operation,
                    content_digest,
                    seal_epoch,
                    install_prepared,
                    dma_pin_prepared,
                    dma_pin,
                    bulk_custody,
                    private_owner,
                    ..
                } => ResidentPageSlot::Live {
                    generation,
                    authorization_epoch,
                    claims,
                    resolved,
                    backing_operation,
                    hivebase_workspace,
                    boot_identity,
                    content_operation,
                    content_digest,
                    seal_epoch,
                    install_prepared,
                    dma_pin_prepared,
                    dma_pin,
                    bulk_custody,
                    private_owner,
                    attachments: [Some(owner_attachment), Some(foreign_attachment), None],
                },
                _ => unreachable!("fixture returns a live page"),
            };
        assert!(matches!(
            private_pages.prepare_address_space_detach(page, teardown_key(space_id())),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(private_pages.attachment_count(page), 2);

        let mut write_pages: ResidentPageAuthority<1, 2> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let mut view = stack_view();
        view.share = PageShareMode::WriteTransferred;
        let receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_5000_0000,
            ResidentPageSource::OwnedInitialized,
            83,
        )
        .unwrap();
        let (resolved, handle) = write_pages
            .register_backing(
                receipt,
                view.object,
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let page = resolved.resident_id();
        let request = resident_request(
            handle,
            view,
            4,
            STACK_BASE,
            0,
            PageMaterialization::ExistingResident,
        );
        let prepared = write_pages.prepare_fault_install(&request).unwrap();
        write_pages.commit_fault_install(prepared);
        let owner_attachment = resident_attachment(&request);
        let foreign_attachment = ResidentAttachment {
            address_space: AddressSpaceId::new(1, 1).unwrap(),
            mapping: MappingId::new(731).unwrap(),
            mapping_epoch: 1,
            gva: 0x7000_0000,
            charge_owner: request.charge_owner,
        };
        write_pages.pages[page.slot_for_authority() as usize] =
            match write_pages.pages[page.slot_for_authority() as usize] {
                ResidentPageSlot::Live {
                    generation,
                    authorization_epoch,
                    claims,
                    resolved,
                    backing_operation,
                    hivebase_workspace,
                    boot_identity,
                    content_operation,
                    content_digest,
                    seal_epoch,
                    install_prepared,
                    dma_pin_prepared,
                    dma_pin,
                    bulk_custody,
                    private_owner,
                    ..
                } => ResidentPageSlot::Live {
                    generation,
                    authorization_epoch,
                    claims,
                    resolved,
                    backing_operation,
                    hivebase_workspace,
                    boot_identity,
                    content_operation,
                    content_digest,
                    seal_epoch,
                    install_prepared,
                    dma_pin_prepared,
                    dma_pin,
                    bulk_custody,
                    private_owner,
                    attachments: [Some(owner_attachment), Some(foreign_attachment)],
                },
                _ => unreachable!("write-transferred fixture must stay live"),
            };
        assert!(matches!(
            write_pages.prepare_address_space_detach(page, teardown_key(space_id())),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(write_pages.attachment_count(page), 2);
    }

    #[test]
    fn d130_detach_rejects_install_dma_and_bulk_intermediate_states() {
        let mut install_pages: ResidentPageAuthority<1, 1> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let view = stack_view();
        let receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_6000_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            84,
        )
        .unwrap();
        let (resolved, _) = install_pages
            .register_backing(
                receipt,
                view.object,
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let record = mapping_record(
            view,
            740,
            7,
            STACK_BASE,
            PAGE,
            view.max_perms,
            crate::lifecycle::MappingPopulation::DownwardStack {
                committed_size: PAGE,
            },
        );
        let prepared = install_pages
            .prepare_initial_install(resolved, space_id(), record, record.base)
            .unwrap();
        assert!(matches!(
            install_pages
                .prepare_address_space_detach(resolved.resident_id(), teardown_key(space_id())),
            Err(KernelStatus::OperationDenied)
        ));
        install_pages.abort_fault_install(prepared);

        let (mut dma_pages, dma_resolved, owner_record) = installed_private_bulk_page();
        let page = dma_resolved.resident_id();
        let pin = DmaPinId {
            slot: 0,
            generation: 1,
        };
        let prepared_pin = dma_pages
            .prepare_dma_pin(
                pin,
                owner_record.binding.object,
                owner_record.binding.object_page_base,
                owner_record.binding.workspace,
                owner_record.binding.security_scope,
                owner_record.binding.security_class,
                owner_record.binding.share,
                &[dma_resolved],
            )
            .unwrap();
        assert!(matches!(
            dma_pages.prepare_address_space_detach(page, teardown_key(space_id())),
            Err(KernelStatus::OperationDenied)
        ));
        dma_pages.abort_dma_pin(prepared_pin);
        let prepared_pin = dma_pages
            .prepare_dma_pin(
                pin,
                owner_record.binding.object,
                owner_record.binding.object_page_base,
                owner_record.binding.workspace,
                owner_record.binding.security_scope,
                owner_record.binding.security_class,
                owner_record.binding.share,
                &[dma_resolved],
            )
            .unwrap();
        dma_pages.commit_dma_pin(prepared_pin);
        assert!(matches!(
            dma_pages.prepare_address_space_detach(page, teardown_key(space_id())),
            Err(KernelStatus::OperationDenied)
        ));

        let (mut bulk_pages, bulk_resolved, owner_record) = installed_private_bulk_page();
        let provider_space = AddressSpaceId::new(1, 1).unwrap();
        let provider_record = bulk_record(stack_view(), 741, 9, 0x5000_0000, false);
        let prepared = bulk_pages
            .prepare_bulk_publication(
                bulk_resolved.resident_id(),
                space_id(),
                owner_record,
                owner_record.base,
                provider_space,
                provider_record,
                provider_record.base,
                PageShareMode::ReadBorrowed,
            )
            .unwrap();
        bulk_pages.commit_bulk_publication(prepared);
        assert!(matches!(
            bulk_pages.prepare_address_space_detach(
                bulk_resolved.resident_id(),
                teardown_key(space_id())
            ),
            Err(KernelStatus::OperationDenied)
        ));
    }

    #[test]
    fn d130_detached_generation_max_retires_the_slot() {
        let mut pages: ResidentPageAuthority<1, 1> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let key = teardown_key(space_id());
        let page = vm::ResidentPageId::new(0, u32::MAX).unwrap();
        let resolved = vm::ResolvedResidentPage::new(page, 0x0000_0002_7000_0000).unwrap();
        pages.pages[0] = ResidentPageSlot::Detached {
            fact: ResidentDetachFact {
                teardown_key: key,
                page,
                resolved,
                backing_operation: 85,
                hivebase_workspace: WorkspaceResourceIdentity::new(1, 1).unwrap(),
                boot_identity: None,
                content_operation: 0,
                content_digest: [0; 32],
                seal_epoch: 0,
                claims: ResidentPageClaims {
                    object: stack_view().object,
                    object_page_index: 0,
                    share: PageShareMode::Private,
                    security_class: MemorySecurityClass::Ordinary,
                    security_scope: stack_view().security_scope,
                    workspace: stack_view().workspace,
                    source: ResidentPageSource::OwnedInitialized,
                },
                disposition: ResidentDetachDispositionKind::RequiresScrub,
                detached_attachment_count: 1,
                remaining_attachment_count: 0,
                attachments_before_detach: [Some(ResidentAttachment {
                    address_space: space_id(),
                    mapping: MappingId::new(752).unwrap(),
                    mapping_epoch: 1,
                    gva: STACK_BASE,
                    charge_owner: charge_owner(),
                })],
            },
        };
        let scrubbed = ScrubbedResidentReceipt::from_hivebase(page, 85).unwrap();
        let recycle = pages
            .prepare_detached_recycle(key, page, &scrubbed)
            .unwrap();
        pages.commit_recycle(recycle, scrubbed);
        assert!(matches!(pages.pages[0], ResidentPageSlot::Retired));
    }

    #[test]
    fn d130_detach_validation_catches_token_mismatch_before_mutation() {
        let mut pages: ResidentPageAuthority<1, 3> =
            ResidentPageAuthority::new(ResidentCapabilityKey::for_test());
        let view = stack_view();
        let receipt = ResidentBackingReceipt::from_hivebase(
            view.workspace,
            WorkspaceResourceIdentity::new(1, 1).unwrap(),
            0x0000_0002_8000_0000,
            ResidentPageSource::FreshExclusiveUninitialized,
            86,
        )
        .unwrap();
        let (resolved, _) = pages
            .register_backing(
                receipt,
                view.object,
                view.object_page_base,
                view.share,
                view.security_class,
                view.security_scope,
            )
            .unwrap();
        let page = resolved.resident_id();
        let first = mapping_record(
            view,
            750,
            8,
            STACK_BASE,
            PAGE,
            view.max_perms,
            crate::lifecycle::MappingPopulation::DownwardStack {
                committed_size: PAGE,
            },
        );
        let second = mapping_record(
            view,
            751,
            9,
            STACK_BASE + 3 * PAGE,
            PAGE,
            view.max_perms,
            crate::lifecycle::MappingPopulation::FullyMapped,
        );
        let prepared = pages
            .prepare_initial_install(resolved, space_id(), first, first.base)
            .unwrap();
        pages.commit_fault_install(prepared);
        let prepared = pages
            .prepare_initial_install(resolved, space_id(), second, second.base)
            .unwrap();
        pages.commit_fault_install(prepared);
        let (mut prepared, _) = pages
            .prepare_address_space_detach(page, teardown_key(space_id()))
            .unwrap();
        prepared.fact = ResidentDetachFact {
            backing_operation: prepared.fact.backing_operation() + 1,
            ..prepared.fact
        };
        assert_eq!(
            pages.validate_prepared_address_space_detach(&prepared),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(pages.attachment_count(page), 2);
        assert!(!pages.is_detached(page));
    }

    fn dispatched_code(authority: &mut FaultAuthority, thread: ThreadKey) -> FaultContext {
        match authority.dispatch_fault(
            thread,
            CODE_BASE + PAGE,
            0x1234,
            AccessKind::Execute,
            FaultKind::NotPresent,
            false,
        ) {
            DispatchDecision::Dispatched(context) => context,
            other => panic!("expected dispatch, got {other:?}"),
        }
    }

    fn dispatched_stack(authority: &mut FaultAuthority, thread: ThreadKey) -> FaultContext {
        match authority.dispatch_fault(
            thread,
            STACK_BASE + PAGE,
            0x5678,
            AccessKind::Write,
            FaultKind::NotPresent,
            false,
        ) {
            DispatchDecision::Dispatched(context) => context,
            other => panic!("expected dispatched stack fault, got {other:?}"),
        }
    }

    #[test]
    fn dispatch_builds_trusted_context_from_registered_state() {
        let mut authority = registered();
        bind(&mut authority, thread_key());
        let context = dispatched_code(&mut authority, thread_key());
        assert_eq!(
            context.fault,
            FaultId {
                slot: 0,
                generation: 1
            }
        );
        assert_eq!(context.process, process_ref());
        assert_eq!(context.lifecycle_epoch, epoch());
        assert_eq!(
            context.thread,
            ObjectRef::new(HandleType::Thread, 0, 1).unwrap()
        );
        assert_eq!(context.address_space, space_id());
        assert_eq!(context.pager_epoch, PagerEpoch::new(1).unwrap());
        assert_eq!(context.mapping, MappingId::new(100).unwrap());
        assert_eq!(context.mapping_epoch, 1);
        assert_eq!(context.fault_page_gva, CODE_BASE + PAGE);
        assert_eq!(context.instruction_pc, 0x1234);
        assert_eq!(context.access, AccessKind::Execute);
        assert_eq!(context.kind, FaultKind::NotPresent);
        assert_eq!(context.origin, origin());
        assert_eq!(context.charge_owner, charge_owner());
        assert_eq!(
            context.reply,
            FaultReplyHandle::from_fault(
                FaultCapabilityKey::for_test(),
                context.fault,
                binding().pager,
                space_id(),
            )
        );
        // FaultWait 占用 + AS budget 对账。
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Pending)
        );
        assert_eq!(authority.address_space_pending(space_id()), Ok(1));
    }

    #[test]
    fn dispatch_rejects_unbound_and_foreign_threads() {
        let mut authority = registered();
        // 未注册 thread。
        assert_eq!(
            authority.dispatch_fault(
                thread_key(),
                CODE_BASE,
                0,
                AccessKind::Execute,
                FaultKind::NotPresent,
                false,
            ),
            DispatchDecision::Rejected(FaultRejectReason::ThreadNotBound)
        );
        // 越界槽。
        assert_eq!(
            authority.dispatch_fault(
                ThreadKey::new(9, 1).unwrap(),
                CODE_BASE,
                0,
                AccessKind::Execute,
                FaultKind::NotPresent,
                false,
            ),
            DispatchDecision::Rejected(FaultRejectReason::ThreadNotBound)
        );
        // 键不匹配（同槽不同 generation）。
        bind(&mut authority, thread_key());
        assert_eq!(
            authority.dispatch_fault(
                ThreadKey::new(0, 2).unwrap(),
                CODE_BASE,
                0,
                AccessKind::Execute,
                FaultKind::NotPresent,
                false,
            ),
            DispatchDecision::Rejected(FaultRejectReason::ThreadNotBound)
        );
    }

    #[test]
    fn supervisor_fault_never_dispatches() {
        let mut authority = registered();
        bind(&mut authority, thread_key());
        assert_eq!(
            authority.dispatch_fault(
                thread_key(),
                CODE_BASE,
                0,
                AccessKind::Execute,
                FaultKind::NotPresent,
                true,
            ),
            DispatchDecision::Violation(MemoryViolationReason::SupervisorFault)
        );
        // 未产生 IPC 状态：槽未占用、预算未扣。
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Bound)
        );
        assert_eq!(authority.address_space_pending(space_id()), Ok(0));
    }

    #[test]
    fn violation_decisions_do_not_consume_fault_wait() {
        let mut authority = registered();
        bind(&mut authority, thread_key());
        // view 未命中。
        assert_eq!(
            authority.dispatch_fault(
                thread_key(),
                CODE_BASE + CODE_SIZE,
                0,
                AccessKind::Execute,
                FaultKind::NotPresent,
                false,
            ),
            DispatchDecision::Violation(MemoryViolationReason::AddressNotInView)
        );
        // 超过 MaxPermissions。
        assert_eq!(
            authority.dispatch_fault(
                thread_key(),
                CODE_BASE,
                0,
                AccessKind::Write,
                FaultKind::Permission,
                false,
            ),
            DispatchDecision::Violation(MemoryViolationReason::MaxPermissionsExceeded {
                access: AccessKind::Write,
                allowed: code_view().max_perms,
            })
        );
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Bound)
        );
        assert_eq!(authority.address_space_pending(space_id()), Ok(0));
    }

    #[test]
    fn reserved_view_dispatch_allowed() {
        let mut reserved = stack_view();
        reserved.state = MappingViewState::Reserved;
        let mut authority = FaultAuthority::armed_for_test();
        authority
            .install_initial_fixture(space_id(), binding(), &[reserved])
            .unwrap();
        bind(&mut authority, thread_key());
        let decision = authority.dispatch_fault(
            thread_key(),
            STACK_BASE + PAGE,
            0,
            AccessKind::Write,
            FaultKind::NotPresent,
            false,
        );
        let DispatchDecision::Dispatched(context) = decision else {
            panic!("reserved view fault must dispatch, got {decision:?}");
        };
        assert_eq!(context.mapping, MappingId::new(200).unwrap());
        assert_eq!(context.mapping_epoch, 1);
    }

    #[test]
    fn budget_rejects_beyond_policy() {
        let mut authority = registered();
        let first = thread_key();
        let second = ThreadKey::new(1, 1).unwrap();
        let third = ThreadKey::new(2, 1).unwrap();
        bind(&mut authority, first);
        bind(&mut authority, second);
        bind(&mut authority, third);
        // per_address_space = 2：前两个 pending 合法。
        let first_handle = dispatched_code(&mut authority, first).reply;
        let _ = match authority.dispatch_fault(
            second,
            STACK_BASE,
            0,
            AccessKind::Write,
            FaultKind::NotPresent,
            false,
        ) {
            DispatchDecision::Dispatched(context) => context,
            other => panic!("second fault must dispatch, got {other:?}"),
        };
        // 第三个超限：结构化拒绝，不排队。
        assert_eq!(
            authority.dispatch_fault(
                third,
                STACK_BASE,
                0,
                AccessKind::Write,
                FaultKind::NotPresent,
                false,
            ),
            DispatchDecision::Rejected(FaultRejectReason::BudgetExhausted)
        );
        assert_eq!(authority.address_space_pending(space_id()), Ok(2));
        // 终态归还后预算恢复。
        assert_eq!(
            authority.reclaim_fault(first_handle),
            Ok(FaultReplyOutcome::Cancelled)
        );
        assert_eq!(authority.address_space_pending(space_id()), Ok(1));
    }

    #[test]
    fn per_thread_zero_policy_is_fail_closed() {
        let mut authority = FaultAuthority::armed_for_test();
        let mut closed = binding();
        closed.budget.per_thread = 0;
        authority
            .install_initial_fixture(space_id(), closed, &[code_view()])
            .unwrap();
        bind(&mut authority, thread_key());
        assert_eq!(
            authority.dispatch_fault(
                thread_key(),
                CODE_BASE,
                0,
                AccessKind::Execute,
                FaultKind::NotPresent,
                false,
            ),
            DispatchDecision::Rejected(FaultRejectReason::BudgetExhausted)
        );
    }

    /// 对抗性锁定（§2.19.6）：Violation 是既决事实，判定先于 budget--
    /// budget 耗尽时随机地址仍得到 Violation（不泄漏 budget 状态，也不把
    /// 进程违规归因成资源耗尽）。
    #[test]
    fn violations_precede_budget_regardless_of_exhaustion() {
        let mut authority = FaultAuthority::armed_for_test();
        let mut tight = binding();
        tight.budget.per_thread = 0; // budget fail-closed
        authority
            .install_initial_fixture(space_id(), tight, &[code_view()])
            .unwrap();
        bind(&mut authority, thread_key());
        // 不在 view 的地址：budget 已耗尽仍必须是 Violation。
        assert_eq!(
            authority.dispatch_fault(
                thread_key(),
                0x7f00_0000_0000, // 远离任何 view
                0,
                AccessKind::Read,
                FaultKind::NotPresent,
                false,
            ),
            DispatchDecision::Violation(MemoryViolationReason::AddressNotInView)
        );
        // 超 MaxPermissions 的地址同样先决为 Violation。
        assert_eq!(
            authority.dispatch_fault(
                thread_key(),
                CODE_BASE,
                0,
                AccessKind::Write, // code view 只读执行
                FaultKind::Permission,
                false,
            ),
            DispatchDecision::Violation(MemoryViolationReason::MaxPermissionsExceeded {
                access: AccessKind::Write,
                allowed: code_view().max_perms,
            })
        );
    }

    /// 对抗性锁定：classify_fault 对未注册 AS 返回 SpaceUnbound（内核配置面
    /// 契约破坏），不得与进程违规（AddressNotInView）混淆归因。
    #[test]
    fn classify_fault_distinguishes_unbound_space_from_violation() {
        let authority = registered();
        assert_eq!(
            authority.classify_fault(space_id(), 0x7f00_0000_0000, AccessKind::Read),
            Err(MemoryViolationReason::AddressNotInView)
        );
        let ghost = AddressSpaceId::new(9, 1).unwrap();
        assert_eq!(
            authority.classify_fault(ghost, CODE_BASE, AccessKind::Execute),
            Err(MemoryViolationReason::SpaceUnbound)
        );
    }

    #[test]
    fn second_dispatch_while_pending_rejected() {
        let mut authority = registered();
        bind(&mut authority, thread_key());
        let _ = dispatched_code(&mut authority, thread_key());
        // 单线程同时至多一个 pending fault（结构性单槽）。
        assert_eq!(
            authority.dispatch_fault(
                thread_key(),
                CODE_BASE,
                0,
                AccessKind::Execute,
                FaultKind::NotPresent,
                false,
            ),
            DispatchDecision::Rejected(FaultRejectReason::ThreadFaultPending)
        );
    }

    #[test]
    fn fault_ids_advance_and_are_replay_safe() {
        let mut authority = registered();
        bind(&mut authority, thread_key());
        let first = dispatched_code(&mut authority, thread_key());
        // 终态后再次派发：代际前进，FaultId 不可猜。
        let first_handle = first.reply;
        assert_eq!(
            authority.reply_fault(first_handle, install_code(1)),
            Ok(FaultReplyOutcome::Installed)
        );
        let second = dispatched_code(&mut authority, thread_key());
        assert_eq!(second.fault.generation, 2);
        assert_ne!(second.fault, first.fault);
        // replay 旧句柄（代际已前进）：结构化拒绝。
        assert_eq!(
            authority.reply_fault(first_handle, install_code(1)),
            Err(KernelStatus::StaleHandle)
        );
        // 伪造未来代际 / 越界槽：结构化拒绝。
        assert_eq!(
            authority.reply_fault(
                FaultReplyHandle {
                    slot: 0,
                    generation: 99,
                    authenticator: [0; 16],
                },
                install_code(1)
            ),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            authority.reply_fault(
                FaultReplyHandle {
                    slot: 9,
                    generation: 1,
                    authenticator: [0; 16],
                },
                install_code(1)
            ),
            Err(KernelStatus::InvalidHandle)
        );
    }

    #[test]
    fn duplicate_reply_returns_already_completed_without_mutation() {
        let mut authority = registered();
        bind(&mut authority, thread_key());
        let handle = dispatched_code(&mut authority, thread_key()).reply;
        assert_eq!(
            authority.reply_fault(handle, install_code(1)),
            Ok(FaultReplyOutcome::Installed)
        );
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Terminal(FaultReplyOutcome::Installed))
        );
        assert_eq!(authority.address_space_pending(space_id()), Ok(0));
        // 重复 reply：AlreadyCompleted，且不覆盖已消费状态。
        assert_eq!(
            authority.reply_fault(handle, install_code(1)),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(
            authority.reply_fault(handle, FaultReplyResult::Cancel),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Terminal(FaultReplyOutcome::Installed))
        );
        assert_eq!(authority.address_space_pending(space_id()), Ok(0));
    }

    #[derive(Default)]
    struct RecordingInstallGate {
        fail_prepare: bool,
        phase: u8,
        request: Option<FaultInstallRequest>,
    }

    impl FaultInstallCommit for RecordingInstallGate {
        type Prepared = FaultInstallRequest;

        fn prepare_install(
            &mut self,
            request: FaultInstallRequest,
        ) -> Result<Self::Prepared, KernelStatus> {
            assert_eq!(self.phase, 0);
            if self.fail_prepare {
                return Err(KernelStatus::ResourceExhausted);
            }
            if !test_resident_handle_matches(&request) {
                return Err(KernelStatus::OperationDenied);
            }
            self.request = Some(request);
            self.phase = 1;
            Ok(request)
        }

        fn commit_install(&mut self, prepared: Self::Prepared) {
            assert_eq!(self.phase, 1);
            assert_eq!(self.request, Some(prepared));
            self.phase = 2;
        }

        fn publish_terminal(&mut self, thread: ObjectRef, outcome: FaultReplyOutcome) {
            assert_eq!(self.phase, 2, "wake must be published after PTE commit");
            assert_eq!(thread.kind, HandleType::Thread);
            assert_eq!(outcome, FaultReplyOutcome::Installed);
            self.phase = 3;
        }
    }

    #[test]
    fn reply_capability_and_install_commit_are_one_atomic_authorized_gate() {
        let mut authority = registered();
        bind(&mut authority, thread_key());
        let context = dispatched_code(&mut authority, thread_key());

        // exact pager identity is part of authority; possession of copied bits alone
        // does not authorize another process.
        let foreign = ObjectRef::new(HandleType::Process, 3, 1).unwrap();
        let mut gate = RecordingInstallGate::default();
        assert_eq!(
            authority.reply_fault_authorized(foreign, context.reply, install_code(1), &mut gate,),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(gate.phase, 0);
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Pending)
        );

        // Guessing slot/generation but changing the MAC is equally effect-free.
        let mut forged = context.reply;
        forged.authenticator[0] ^= 1;
        assert_eq!(
            authority.reply_fault_authorized(binding().pager, forged, install_code(1), &mut gate,),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(authority.address_space_pending(space_id()), Ok(1));

        // Any fallible page/PTE/charge preflight occurs before FaultWait terminalization.
        gate.fail_prepare = true;
        assert_eq!(
            authority.reply_fault_authorized(
                binding().pager,
                context.reply,
                install_code(1),
                &mut gate,
            ),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Pending)
        );
        assert_eq!(authority.address_space_pending(space_id()), Ok(1));

        gate.fail_prepare = false;
        assert_eq!(
            authority.reply_fault_authorized(
                binding().pager,
                context.reply,
                install_code(1),
                &mut gate,
            ),
            Ok(FaultReplyOutcome::Installed)
        );
        assert_eq!(gate.phase, 3);
        let request = gate.request.unwrap();
        assert_eq!(request.address_space, space_id());
        assert_eq!(request.mapping, MappingId::new(100).unwrap());
        assert_eq!(request.fault_page_gva, CODE_BASE + PAGE);
        assert_eq!(
            request.materialization,
            PageMaterialization::ExistingResident
        );
        assert_eq!(request.charge_owner, charge_owner());
        assert_eq!(authority.address_space_pending(space_id()), Ok(0));
    }

    #[test]
    fn install_reply_enforces_view_and_page_binding() {
        let mut authority = registered();
        bind(&mut authority, thread_key());
        let handle = dispatched_code(&mut authority, thread_key()).reply;
        // 对象身份不一致。
        let mut wrong_object = install_code(1);
        let FaultReplyResult::Install(page) = &mut wrong_object else {
            unreachable!()
        };
        page.resident = resident(9, 1);
        assert_eq!(
            authority.reply_fault(handle, wrong_object),
            Err(KernelStatus::OperationDenied)
        );
        // workspace 不一致。
        let mut wrong_workspace = install_code(1);
        let FaultReplyResult::Install(page) = &mut wrong_workspace else {
            unreachable!()
        };
        page.resident = resident_with(7, 1, PageShareMode::Private, WorkspaceId::new(99).unwrap());
        assert_eq!(
            authority.reply_fault(handle, wrong_workspace),
            Err(KernelStatus::OperationDenied)
        );
        // share 不一致。
        let mut wrong_share = install_code(1);
        let FaultReplyResult::Install(page) = &mut wrong_share else {
            unreachable!()
        };
        page.resident = resident_with(
            7,
            1,
            PageShareMode::ReadBorrowed,
            WorkspaceId::new(20).unwrap(),
        );
        assert_eq!(
            authority.reply_fault(handle, wrong_share),
            Err(KernelStatus::OperationDenied)
        );
        // security scope 不一致；workspace 相同也不得代替 exact scope。
        let mut wrong_scope = install_code(1);
        let FaultReplyResult::Install(page) = &mut wrong_scope else {
            unreachable!()
        };
        page.resident = resident_with_scope(
            7,
            1,
            PageShareMode::Private,
            SecurityScopeId::new(71).unwrap(),
            WorkspaceId::new(20).unwrap(),
        );
        assert_eq!(
            authority.reply_fault(handle, wrong_scope),
            Err(KernelStatus::OperationDenied)
        );
        // 同一 MemoryObject 的另一页 capability 也不能替换当前 object page。
        let mut wrong_resident_page = install_code(1);
        let FaultReplyResult::Install(page) = &mut wrong_resident_page else {
            unreachable!()
        };
        page.resident = resident(7, 2);
        assert_eq!(
            authority.reply_fault(handle, wrong_resident_page),
            Err(KernelStatus::OperationDenied)
        );
        // page index 不是本 fault 页。
        assert_eq!(
            authority.reply_fault(handle, install_code(0)),
            Err(KernelStatus::OperationDenied)
        );
        // 权限超过天花板（code 视图不可写）。
        let mut escalate = install_code(1);
        let FaultReplyResult::Install(page) = &mut escalate else {
            unreachable!()
        };
        page.final_permissions.write = true;
        assert_eq!(
            authority.reply_fault(handle, escalate),
            Err(KernelStatus::OperationDenied)
        );
        // W+X。
        let mut wx = install_code(1);
        let FaultReplyResult::Install(page) = &mut wx else {
            unreachable!()
        };
        page.final_permissions = MappingViewPerms {
            read: true,
            write: true,
            execute: true,
        };
        assert_eq!(
            authority.reply_fault(handle, wx),
            Err(KernelStatus::OperationDenied)
        );
        // 最终 PTE 权限同样不能表达 Sv39 保留的 W-only leaf。
        let mut write_only = install_code(1);
        let FaultReplyResult::Install(page) = &mut write_only else {
            unreachable!()
        };
        page.final_permissions = MappingViewPerms {
            read: false,
            write: true,
            execute: false,
        };
        assert_eq!(
            authority.reply_fault(handle, write_only),
            Err(KernelStatus::InvalidDescriptor)
        );
        // Execute fault 必须安装能解决本次 access 的权限，不得用
        // R-only 制造无界重复 fault loop。
        let mut unresolved = install_code(1);
        let FaultReplyResult::Install(page) = &mut unresolved else {
            unreachable!()
        };
        page.final_permissions.execute = false;
        assert_eq!(
            authority.reply_fault(handle, unresolved),
            Err(KernelStatus::OperationDenied)
        );
        // 全部失败均不消费 one-shot：记录保留、预算未动。
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Pending)
        );
        assert_eq!(authority.address_space_pending(space_id()), Ok(1));
        // 之后合法 Install 仍可成功（one-shot 未被破坏）。
        assert_eq!(
            authority.reply_fault(handle, install_code(1)),
            Ok(FaultReplyOutcome::Installed)
        );
    }

    #[test]
    fn anonymous_zero_requires_fresh_source_and_zeroes_before_publication() {
        let mut authority = registered();
        bind(&mut authority, thread_key());
        let context = dispatched_stack(&mut authority, thread_key());
        let mut gate = TestFaultInstallCommit::default();
        assert_eq!(
            authority.reply_fault_authorized(
                binding().pager,
                context.reply,
                install_stack(1),
                &mut gate,
            ),
            Ok(FaultReplyOutcome::Installed)
        );
        assert!(gate.zeroed);
        assert!(gate.committed);

        // MM 不能把 fresh/uninitialized handle 改称 ExistingResident 以跳过清零。
        let mut authority = registered();
        bind(&mut authority, thread_key());
        let context = dispatched_stack(&mut authority, thread_key());
        let mut forged_existing = install_stack(1);
        let FaultReplyResult::Install(page) = &mut forged_existing else {
            unreachable!()
        };
        page.materialization = PageMaterialization::ExistingResident;
        assert_eq!(
            authority.reply_fault(context.reply, forged_existing),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Pending)
        );

        // 真正的已有匿名页必须由 page authority 以 OwnedInitialized 新代际签发。
        let mut existing = install_stack(1);
        let FaultReplyResult::Install(page) = &mut existing else {
            unreachable!()
        };
        page.materialization = PageMaterialization::ExistingResident;
        page.resident = resident_from_source(
            8,
            1,
            PageShareMode::Private,
            MemorySecurityClass::Ordinary,
            SecurityScopeId::new(70).unwrap(),
            WorkspaceId::new(20).unwrap(),
            ResidentPageSource::OwnedInitialized,
        );
        assert_eq!(
            authority.reply_fault(context.reply, existing),
            Ok(FaultReplyOutcome::Installed)
        );
    }

    #[test]
    fn sealed_or_file_views_cannot_request_anonymous_zeroing() {
        let mut authority = registered();
        bind(&mut authority, thread_key());
        let context = dispatched_code(&mut authority, thread_key());
        let mut zero_code = install_code(1);
        let FaultReplyResult::Install(page) = &mut zero_code else {
            unreachable!()
        };
        page.materialization = PageMaterialization::FreshAnonymousZero;
        page.resident = resident_from_source(
            7,
            1,
            PageShareMode::Private,
            MemorySecurityClass::Ordinary,
            SecurityScopeId::new(70).unwrap(),
            WorkspaceId::new(20).unwrap(),
            ResidentPageSource::FreshExclusiveUninitialized,
        );
        assert_eq!(
            authority.reply_fault(context.reply, zero_code),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Pending)
        );
    }

    #[test]
    fn mm_stack_growth_plan_and_kernel_zero_install_form_one_host_closed_loop() {
        use layout_core::{LayoutGenerator, RegionKind, VirtualLayoutRegistry};
        use sos_services::mm_core::{AnonymousFaultPlan, CommitmentLedger, ThreadStackReservation};

        // Exact-fit window forces the service-side reservation to match the kernel
        // view while still exercising both permanent guard pages.
        let mut registry = VirtualLayoutRegistry::<1>::new();
        let region = registry
            .place(
                RegionKind::Stack,
                STACK_SIZE,
                PAGE,
                PAGE,
                PAGE,
                STACK_BASE - PAGE,
                STACK_BASE + STACK_SIZE + PAGE,
                &mut LayoutGenerator::deterministic(0xface).rng(),
            )
            .unwrap();
        let mut ledger = CommitmentLedger::new(STACK_SIZE, STACK_SIZE).unwrap();
        let mut stack = ThreadStackReservation::<3>::new(region, 1, &mut ledger).unwrap();
        let old_frontier = stack.committed_frontier();
        let fault_page = old_frontier - PAGE;
        assert_eq!(fault_page, STACK_BASE + PAGE);
        let prepared = match stack.prepare_fault(fault_page, &mut ledger).unwrap() {
            AnonymousFaultPlan::Prepared(prepared) => prepared,
            other => panic!("expected fresh stack growth, got {other:?}"),
        };
        assert_eq!(stack.committed_frontier(), old_frontier);

        let object_slot = u32::try_from(stack.object_id()).unwrap();
        let mut view = stack_view();
        view.object = MemoryObjectId {
            slot: object_slot,
            generation: prepared.object_generation(),
        };
        let mut authority = FaultAuthority::armed_for_test();
        authority
            .install_initial_fixture(space_id(), binding(), &[view])
            .unwrap();
        bind(&mut authority, thread_key());
        let context = match authority.dispatch_fault(
            thread_key(),
            fault_page,
            0x7778,
            AccessKind::Write,
            FaultKind::NotPresent,
            false,
        ) {
            DispatchDecision::Dispatched(context) => context,
            other => panic!("expected dispatched growth fault, got {other:?}"),
        };
        let install = FaultReplyResult::Install(InstallPage {
            object_page_index: prepared.page_index() as u64,
            final_permissions: stack_view().max_perms,
            expected_mapping_epoch: 1,
            materialization: PageMaterialization::FreshAnonymousZero,
            resident: fresh_anonymous_resident(object_slot, prepared.page_index() as u64),
        });
        let mut gate = TestFaultInstallCommit::default();
        assert_eq!(
            authority.reply_fault_authorized(binding().pager, context.reply, install, &mut gate),
            Ok(FaultReplyOutcome::Installed)
        );
        assert!(gate.zeroed);

        // MM publishes the new frontier only after observing the kernel install fact.
        stack.commit_materialization(prepared, 0x5151).unwrap();
        assert_eq!(stack.committed_frontier(), fault_page);
        assert_eq!(ledger.committed_bytes(), 2 * PAGE);
        assert_eq!(ledger.resident_bytes(), PAGE);
    }

    #[test]
    fn install_page_index_includes_the_mapping_object_offset() {
        let mut authority = FaultAuthority::armed_for_test();
        let mut view = code_view();
        view.object_page_base = 40;
        authority
            .install_initial_fixture(space_id(), binding(), &[view])
            .unwrap();
        bind(&mut authority, thread_key());
        let context = dispatched_code(&mut authority, thread_key());

        assert_eq!(
            authority.reply_fault(context.reply, install_code(1)),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.reply_fault(context.reply, install_code(41)),
            Ok(FaultReplyOutcome::Installed)
        );
    }

    #[test]
    fn install_rejects_execute_without_sealed_object() {
        let mut authority = registered();
        bind(&mut authority, thread_key());
        // stack 视图（非 executable 对象）上安装 X。
        let context = match authority.dispatch_fault(
            thread_key(),
            STACK_BASE,
            0,
            AccessKind::Write,
            FaultKind::NotPresent,
            false,
        ) {
            DispatchDecision::Dispatched(context) => context,
            other => panic!("expected dispatch, got {other:?}"),
        };
        let mut executable = install_stack(0);
        let FaultReplyResult::Install(page) = &mut executable else {
            unreachable!()
        };
        page.final_permissions.execute = true;
        assert_eq!(
            authority.reply_fault(context.reply, executable),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn revoke_and_reinstall_races_are_structured() {
        let mut authority = registered();
        bind(&mut authority, thread_key());
        let handle = dispatched_code(&mut authority, thread_key()).reply;
        // revoke 竞争：Install 后到者失败，记录不被覆盖。
        authority
            .revoke_view(space_id(), MappingId::new(100).unwrap())
            .unwrap();
        assert_eq!(
            authority.reply_fault(handle, install_code(1)),
            Err(KernelStatus::OperationDenied)
        );
        // 撤销+重装同一 mapping/range（epoch 前进）：旧 mapping epoch 的
        // reply 一律 stale。
        authority.install_view(space_id(), code_view()).unwrap();
        assert_eq!(
            authority.reply_fault(handle, install_code(1)),
            Err(KernelStatus::StaleHandle)
        );
        // 记录始终保留，可由内核回收。
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Pending)
        );
        assert_eq!(
            authority.reclaim_fault(handle),
            Ok(FaultReplyOutcome::Cancelled)
        );
    }

    #[test]
    fn freeze_wins_over_reply_and_preserves_fault_wait() {
        let mut authority = registered();
        let second_thread = ThreadKey::new(1, 1).unwrap();
        bind(&mut authority, thread_key());
        bind(&mut authority, second_thread);
        let handle = dispatched_code(&mut authority, thread_key()).reply;
        authority.freeze_address_space(space_id()).unwrap();
        // freeze 先赢：Install/Reject/Fail 以 Cancelled 结构化失败。
        assert_eq!(
            authority.reply_fault(handle, install_code(1)),
            Err(KernelStatus::Cancelled)
        );
        assert_eq!(
            authority.reply_fault(
                handle,
                FaultReplyResult::Reject(MemoryViolationReason::AddressNotInView)
            ),
            Err(KernelStatus::Cancelled)
        );
        // FaultWait 保留（不泄漏、不无限等待）；release_thread 回收。
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Pending)
        );
        assert_eq!(
            authority.release_thread(thread_key()),
            Ok(Some(FaultReplyOutcome::Cancelled))
        );
        assert_eq!(authority.address_space_pending(space_id()), Ok(0));
        // 冻结 AS 不再接受新 fault（production Thread slot 已推进 generation，
        // 重新注册后仍 fail-closed）。
        let next_thread = second_thread;
        assert_eq!(
            authority.dispatch_fault(
                next_thread,
                CODE_BASE,
                0,
                AccessKind::Execute,
                FaultKind::NotPresent,
                false,
            ),
            DispatchDecision::Rejected(FaultRejectReason::SpaceFrozen)
        );
    }

    #[test]
    fn pager_death_preserves_fault_wait() {
        let mut authority = registered();
        bind(&mut authority, thread_key());
        let handle = dispatched_code(&mut authority, thread_key()).reply;
        // pager 死亡：binding 失效但 FaultWait 全部保留。
        assert_eq!(authority.pager_died(space_id()), Ok(1));
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Pending)
        );
        assert_eq!(authority.address_space_pending(space_id()), Ok(1));
        // 旧 pager holder 的 reply 结构化失败（ProviderDead），不消费。
        assert_eq!(
            authority.reply_fault(handle, install_code(1)),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Pending)
        );
        // 内核回收（恢复面）；之后新 fault fail-closed 拒绝。
        assert_eq!(
            authority.reclaim_fault(handle),
            Ok(FaultReplyOutcome::Cancelled)
        );
        assert_eq!(
            authority.dispatch_fault(
                thread_key(),
                CODE_BASE,
                0,
                AccessKind::Execute,
                FaultKind::NotPresent,
                false,
            ),
            DispatchDecision::Rejected(FaultRejectReason::PagerDead)
        );
    }

    #[test]
    fn reject_fail_and_cancel_produce_typed_terminals() {
        let mut authority = registered();
        bind(&mut authority, thread_key());
        let handle = dispatched_code(&mut authority, thread_key()).reply;
        // Pager 不能把只由内核盖章的 supervisor/configuration reason 伪装成
        // process-facing MemoryViolation；拒绝后 one-shot 仍为 Pending。
        assert_eq!(
            authority.reply_fault(
                handle,
                FaultReplyResult::Reject(MemoryViolationReason::SupervisorFault)
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.reply_fault(
                handle,
                FaultReplyResult::Reject(MemoryViolationReason::SpaceUnbound)
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Pending)
        );
        assert_eq!(
            authority.reply_fault(
                handle,
                FaultReplyResult::Reject(MemoryViolationReason::AddressNotInView)
            ),
            Ok(FaultReplyOutcome::Rejected(
                MemoryViolationReason::AddressNotInView
            ))
        );
        // 第二次 fault：Fail。
        let handle = dispatched_code(&mut authority, thread_key()).reply;
        assert_eq!(
            authority.reply_fault(
                handle,
                FaultReplyResult::Fail(FaultFailReason::BackingUnavailable)
            ),
            Ok(FaultReplyOutcome::Failed(
                FaultFailReason::BackingUnavailable
            ))
        );
        // 第三次 fault：Cancel。
        let handle = dispatched_code(&mut authority, thread_key()).reply;
        assert_eq!(
            authority.reply_fault(handle, FaultReplyResult::Cancel),
            Ok(FaultReplyOutcome::Cancelled)
        );
        // 终态保留 + 重复 = AlreadyCompleted。
        assert_eq!(
            authority.reply_fault(handle, FaultReplyResult::Cancel),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Terminal(FaultReplyOutcome::Cancelled))
        );
        assert_eq!(authority.address_space_pending(space_id()), Ok(0));
    }

    #[test]
    fn release_thread_roundtrips_and_rebinds() {
        let mut authority = registered();
        bind(&mut authority, thread_key());
        let handle = dispatched_code(&mut authority, thread_key()).reply;
        assert_eq!(
            authority.release_thread(thread_key()),
            Ok(Some(FaultReplyOutcome::Cancelled))
        );
        assert_eq!(
            authority.fault_state(thread_key()),
            Ok(FaultWaitPhase::Unbound)
        );
        assert_eq!(authority.address_space_pending(space_id()), Ok(0));
        // 释放后旧句柄 replay = StaleHandle。
        assert_eq!(
            authority.reclaim_fault(handle),
            Err(KernelStatus::StaleHandle)
        );
        // D90 后旧 Thread generation 不能重绑；production Thread slot 推进
        // generation 后才可绑定，fault generation 继续前进而不重放。
        assert_eq!(
            authority.bind_thread(thread_key(), process_ref(), epoch(), space_id(), origin()),
            Err(KernelStatus::StaleHandle)
        );
        let next_thread = ThreadKey::new(thread_key().slot, 2).unwrap();
        bind(&mut authority, next_thread);
        let context = dispatched_code(&mut authority, next_thread);
        assert_eq!(context.fault.generation, 2);
        // 从未绑定过的当前 generation 不是“已经释放”，不得用幂等成功
        // 掩盖 D90 传错 Thread identity。
        assert_eq!(
            authority.release_thread(ThreadKey::new(2, 1).unwrap()),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            authority.release_thread(next_thread),
            Ok(Some(FaultReplyOutcome::Cancelled))
        );
        // exact 已释放 Thread generation 重复提交仍幂等。
        assert_eq!(authority.release_thread(next_thread), Ok(None));
    }

    #[test]
    fn bind_requires_registered_space_and_rejects_slot_misuse() {
        let mut authority = FaultAuthority::armed_for_test();
        // AS 未注册：不可绑定。
        assert_eq!(
            authority.bind_thread(thread_key(), process_ref(), epoch(), space_id(), origin()),
            Err(KernelStatus::StaleHandle)
        );
        authority
            .install_initial_fixture(space_id(), binding(), &[code_view()])
            .unwrap();
        // 良构性：generation 0 的 thread 键 / 错误 process 类型。
        assert_eq!(
            authority.bind_thread(
                ThreadKey {
                    slot: 0,
                    generation: 0
                },
                process_ref(),
                epoch(),
                space_id(),
                origin()
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            authority.bind_thread(
                thread_key(),
                ObjectRef::new(HandleType::Clock, 0, 1).unwrap(),
                epoch(),
                space_id(),
                origin()
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        // 正常绑定 + 重复绑定幂等拒绝 + 占用槽拒绝。
        bind(&mut authority, thread_key());
        assert_eq!(
            authority.bind_thread(thread_key(), process_ref(), epoch(), space_id(), origin()),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(
            authority.bind_thread(
                ThreadKey::new(0, 2).unwrap(),
                process_ref(),
                epoch(),
                space_id(),
                origin()
            ),
            Err(KernelStatus::OperationDenied)
        );
    }
}
