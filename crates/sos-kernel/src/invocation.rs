//! InvocationHandle 的 typed、generational、可等待内核对象。
//!
//! 这里实现 IPC-1 的最小权威纵切片：调用身份、caller/provider/Endpoint 绑定、
//! deadline、唯一 terminal transition、引用生命周期，以及和唯一 wait core 的连接。
//! Endpoint 队列、ReplyHandle 与 attachment transfer 由 `ipc_core` 在本状态机之上
//! 组合；本模块不重复持有 HandleTable，也不实现 production trap dispatcher。

use core::mem::MaybeUninit;

use crate::capability::{HandleTableSnapshotId, ObjectAccess, ObjectRef};
use crate::lifecycle::{
    AddressSpaceId, AssemblyRevision, BootGenerationId, ChargeOwner, ExecutionSubject, LifecycleEpoch,
    PackageInstanceId, PermitIssuer, RootRoleId, SealedCaller, StartFact, WorkspaceId,
};
use crate::wait::{PreparedReadinessBatch, WaitCore, WaitObjectAccess, WaitSourceId, WakeBatch};
use security::{Deadline, RevocationStamp, Rights};
use shared::audit_record::InvocationAuditRecord as WireInvocationAuditRecord;
pub use shared::invocation_policy::BulkTerminalDisposition;
pub use shared::kernel_abi::INVOCATION_TERMINAL;
use shared::kernel_abi::{
    HandleType, InvokeMode, KernelStatus, OperationId, RawHandle, ReceivedCallerIdentity,
    AUDIT_STREAM_READABLE,
    AUDIT_STREAM_RIGHT_WAIT, MAX_DESCRIPTOR_WORDS, MAX_HANDLE_ATTACHMENTS, MAX_INLINE_WORDS,
};

/// Invocation interface revision 1 的 rights。位义只属于该 interface。
pub const INVOCATION_WAIT: Rights = Rights::from_bits(1 << 0);
pub const INVOCATION_CANCEL: Rights = Rights::from_bits(1 << 1);
pub const INVOCATION_TAKE_RESULT: Rights = Rights::from_bits(1 << 2);
pub(crate) const AUDIT_RECORD_READABLE: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallId {
    pub slot: u32,
    pub generation: u32,
}

/// Domain-separated digest of every grant actually consumed by one dispatch.
/// It is immutable provenance, not a replacement for live revocation checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationGrantDigest([u8; 32]);

impl InvocationGrantDigest {
    pub(crate) const fn from_authority(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn bytes(self) -> [u8; 32] {
        self.0
    }
}

/// Content identity of one complete canonical operation-policy set.  The
/// registry, never a caller or Endpoint payload, is the only producer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicySetDigest([u8; 32]);

impl PolicySetDigest {
    pub(crate) const fn from_authority(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub const fn bytes(self) -> [u8; 32] {
        self.0
    }
}

/// Kernel-minted root audit identity. CallId is arena-local and generational;
/// this sequence is independent and never reused by slot recycling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditTraceId {
    pub clock_epoch: u32,
    pub sequence: u64,
}

/// Kernel-minted identity of one audit event. A delegated chain shares one
/// AuditTraceId, while every hop owns a distinct, globally ordered event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditEventId {
    pub clock_epoch: u32,
    pub sequence: u64,
}

/// Fixed-dimension reservation ceiling carried by one invocation. These units
/// are not interchangeable and do not represent resources already consumed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationBudgetSet {
    pub cpu_ticks: u64,
    pub resident_pages: u64,
    pub io_bytes: u64,
    pub io_queue_entries: u64,
}

impl InvocationBudgetSet {
    const ZERO: Self = Self::new(0, 0, 0, 0);

    pub const fn new(
        cpu_ticks: u64,
        resident_pages: u64,
        io_bytes: u64,
        io_queue_entries: u64,
    ) -> Self {
        Self {
            cpu_ticks,
            resident_pages,
            io_bytes,
            io_queue_entries,
        }
    }

    fn checked_add(self, other: Self) -> Option<Self> {
        Some(Self {
            cpu_ticks: self.cpu_ticks.checked_add(other.cpu_ticks)?,
            resident_pages: self.resident_pages.checked_add(other.resident_pages)?,
            io_bytes: self.io_bytes.checked_add(other.io_bytes)?,
            io_queue_entries: self.io_queue_entries.checked_add(other.io_queue_entries)?,
        })
    }

    fn checked_sub(self, other: Self) -> Option<Self> {
        Some(Self {
            cpu_ticks: self.cpu_ticks.checked_sub(other.cpu_ticks)?,
            resident_pages: self.resident_pages.checked_sub(other.resident_pages)?,
            io_bytes: self.io_bytes.checked_sub(other.io_bytes)?,
            io_queue_entries: self.io_queue_entries.checked_sub(other.io_queue_entries)?,
        })
    }

    const fn fits_within(self, limit: Self) -> bool {
        self.cpu_ticks <= limit.cpu_ticks
            && self.resident_pages <= limit.resident_pages
            && self.io_bytes <= limit.io_bytes
            && self.io_queue_entries <= limit.io_queue_entries
    }

    const fn is_zero(self) -> bool {
        self.cpu_ticks == 0
            && self.resident_pages == 0
            && self.io_bytes == 0
            && self.io_queue_entries == 0
    }
}

/// Trusted result of immutable operation-policy evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationPolicyDecision {
    pub operation_units: u64,
    /// Maximum `deadline - dispatch_now` admitted by this operation policy.
    pub maximum_call_ticks: u64,
    pub reservation: InvocationBudgetSet,
    pub per_origin_outstanding_limit: u32,
    pub per_origin_budget_limit: InvocationBudgetSet,
    /// Absolute maximum depth accepted by this immutable operation policy.
    pub maximum_delegation_depth: u8,
    pub bulk_terminal_disposition: BulkTerminalDisposition,
}

impl InvocationPolicyDecision {
    pub(crate) fn is_well_formed(self) -> bool {
        self.operation_units != 0
            && self.maximum_call_ticks != 0
            && self.reservation.cpu_ticks != 0
            && self.per_origin_outstanding_limit != 0
            && self.reservation.fits_within(self.per_origin_budget_limit)
    }
}

/// Exact registry result consumed by one dispatch.  The digest identifies the
/// immutable set from which the accounting decision was selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationPolicyAuthorization {
    pub decision: InvocationPolicyDecision,
    pub policy_set_digest: PolicySetDigest,
}

/// Kernel-composed accounting domain. The provider publication, not payload,
/// supplies every field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationChargeDomain {
    pub provider_package_instance_id: [u64; 2],
    pub provider_workspace_id: [u64; 2],
    pub invocation_policy_id: u64,
}

impl InvocationChargeDomain {
    fn is_well_formed(self) -> bool {
        self.provider_package_instance_id != [0; 2]
            && self.provider_workspace_id != [0; 2]
            && self.invocation_policy_id != 0
    }
}

/// Fixed-size delegation provenance. Full hop records belong in the bounded
/// audit stream; an Invocation never carries an unbounded principal array.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DelegationChain {
    pub depth: u8,
    pub parent_call: Option<CallId>,
    pub digest: [u8; 32],
}

/// A local sealed caller or a remote identity admitted from the protected channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvocationCallerIdentity {
    Local(SealedCaller),
    Peer(ReceivedCallerIdentity),
}

impl InvocationCallerIdentity {
    pub(crate) const fn local(self) -> Option<SealedCaller> {
        match self {
            Self::Local(caller) => Some(caller),
            Self::Peer(_) => None,
        }
    }

    pub(crate) const fn local_process(self) -> Option<ObjectRef> {
        match self.local() {
            Some(caller) => Some(caller.process),
            None => None,
        }
    }

    pub(crate) fn received_identity(self) -> Result<ReceivedCallerIdentity, KernelStatus> {
        match self {
            Self::Local(caller) => caller.received_identity(),
            Self::Peer(identity) if identity.is_well_formed() => Ok(identity),
            Self::Peer(_) => Err(KernelStatus::InvalidDescriptor),
        }
    }
}

/// Immutable context delivered with a request. Every field is minted from
/// kernel authority state before the request becomes visible to the provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallContext {
    pub call: CallId,
    pub origin: InvocationCallerIdentity,
    pub current_sender: InvocationCallerIdentity,
    pub caller_table: Option<HandleTableSnapshotId>,
    pub peer_source: Option<shared::caller_source::CallerSource>,
    pub invocation_grant: InvocationGrantDigest,
    pub delegation: DelegationChain,
    pub charge_owner: InvocationCallerIdentity,
    pub budget: InvocationBudgetSet,
    pub delegation_limit: u8,
    pub audit_trace: AuditTraceId,
    pub deadline: Deadline,
    pub revocation: RevocationStamp,
}

/// A local provider is an owned Process. A protected peer advertisement supplies only its
/// received identity; the local import Endpoint is the source-side custody object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvocationProviderIdentity {
    Local(SealedCaller),
    Peer(ReceivedCallerIdentity),
}

impl InvocationProviderIdentity {
    pub(crate) const fn local(self) -> Option<SealedCaller> {
        match self {
            Self::Local(caller) => Some(caller),
            Self::Peer(_) => None,
        }
    }

    fn received_identity(self) -> Result<ReceivedCallerIdentity, KernelStatus> {
        match self {
            Self::Local(caller) => caller.received_identity(),
            Self::Peer(identity) if identity.is_well_formed() => Ok(identity),
            Self::Peer(_) => Err(KernelStatus::InvalidDescriptor),
        }
    }
}

/// Immutable provider/interface facts copied from a local sealed publication or a protected
/// peer advertisement. No field is accepted from the invocation payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationAuditBinding {
    pub provider_identity: InvocationProviderIdentity,
    pub provider_package_instance_id: [u64; 2],
    pub provider_workspace_id: [u64; 2],
    pub interface_id: [u64; 2],
    pub interface_revision: u32,
    pub operation_set_id: u64,
    pub invocation_policy_id: u64,
    pub policy_set_digest: PolicySetDigest,
    pub mode: InvokeMode,
}

impl InvocationAuditBinding {
    fn is_well_formed(
        self,
        provider: ObjectRef,
        request: InvocationRequest,
        expects_reply: bool,
    ) -> bool {
        (match self.provider_identity {
            InvocationProviderIdentity::Local(identity) => {
                provider.kind == HandleType::Process
                    && identity.process == provider
                    && self.provider_package_instance_id == [identity.package_instance.raw(), 0]
                    && self.provider_workspace_id == [identity.workspace.workspace.raw(), 0]
            }
            InvocationProviderIdentity::Peer(identity) => {
                provider.kind == HandleType::Endpoint
                    && identity.is_well_formed()
                    && identity.subject_kind == shared::kernel_abi::ReceivedSubjectKind::BootRoot
                    && self.provider_package_instance_id == [identity.package_instance_id, 0]
                    && self.provider_workspace_id == [identity.workspace_id, 0]
            }
        })
            && self.interface_id != [0; 2]
            && self.interface_revision == request.expected_interface_revision
            && self.operation_set_id != 0
            && self.invocation_policy_id != 0
            && matches!(
                (self.mode, expects_reply),
                (InvokeMode::Start, true) | (InvokeMode::Send, false)
            )
    }
}

/// Payload-free terminal outcome stored in the bounded kernel audit capsule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationAuditOutcome {
    pub transport: KernelStatus,
    pub provider_status: u32,
    pub result_attachment_count: u8,
}

/// Drainable audit fact for one completed invocation. Inline/descriptor/result
/// payload words are intentionally absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationAuditRecord {
    pub event: AuditEventId,
    pub context: CallContext,
    pub provider: InvocationProviderIdentity,
    pub endpoint: ObjectRef,
    pub endpoint_epoch: u64,
    pub provider_package_instance_id: [u64; 2],
    pub provider_workspace_id: [u64; 2],
    pub interface_id: [u64; 2],
    pub interface_revision: u32,
    pub operation_set_id: u64,
    pub invocation_policy_id: u64,
    pub policy_set_digest: PolicySetDigest,
    pub operation: OperationId,
    pub operation_units: u64,
    pub mode: InvokeMode,
    pub request_attachment_count: u8,
    pub dispatched_at: Deadline,
    pub received_at: Option<Deadline>,
    pub terminal_at: Deadline,
    pub outcome: InvocationAuditOutcome,
}

impl InvocationAuditRecord {
    /// Read-only authority-free projection; decoding the wire record cannot mint kernel facts.
    pub(crate) fn to_wire_record(&self) -> Result<WireInvocationAuditRecord, KernelStatus> {
        let parent_call = self
            .context
            .delegation
            .parent_call
            .map(|call| (call.slot, call.generation));
        let record = WireInvocationAuditRecord {
            event_clock_epoch: self.event.clock_epoch,
            event_sequence: self.event.sequence,
            call_slot: self.context.call.slot,
            call_generation: self.context.call.generation,
            origin: self.context.origin.received_identity()?,
            current_sender: self.context.current_sender.received_identity()?,
            caller_table_digest: self
                .context
                .caller_table
                .map_or([0; 32], HandleTableSnapshotId::bytes),
            invocation_grant_digest: self.context.invocation_grant.bytes(),
            delegation_depth: self.context.delegation.depth,
            delegation_limit: self.context.delegation_limit,
            parent_call,
            delegation_chain_digest: self.context.delegation.digest,
            charge_owner: self.context.charge_owner.received_identity()?,
            reservation_cpu_ticks: self.context.budget.cpu_ticks,
            reservation_resident_pages: self.context.budget.resident_pages,
            reservation_io_bytes: self.context.budget.io_bytes,
            reservation_io_queue_entries: self.context.budget.io_queue_entries,
            audit_trace_clock_epoch: self.context.audit_trace.clock_epoch,
            audit_trace_sequence: self.context.audit_trace.sequence,
            context_deadline: shared::kernel_abi::AbsoluteDeadline::new(
                self.context.deadline.ticks,
                self.context.deadline.clock_epoch,
            ),
            revocation_authority: self.context.revocation.authority,
            revocation_epoch: self.context.revocation.epoch,
            provider: self.provider.received_identity()?,
            endpoint_kind: self.endpoint.kind,
            endpoint_slot: self.endpoint.slot,
            endpoint_generation: self.endpoint.generation,
            endpoint_epoch: self.endpoint_epoch,
            provider_package_instance_id: self.provider_package_instance_id,
            provider_workspace_id: self.provider_workspace_id,
            interface_id: self.interface_id,
            interface_revision: self.interface_revision,
            operation_id: self.operation.0,
            operation_set_id: self.operation_set_id,
            invocation_policy_id: self.invocation_policy_id,
            policy_set_digest: self.policy_set_digest.bytes(),
            operation_units: self.operation_units,
            mode: self.mode,
            request_attachment_count: self.request_attachment_count,
            result_attachment_count: self.outcome.result_attachment_count,
            received_at: self.received_at.map(|deadline| {
                shared::kernel_abi::AbsoluteDeadline::new(deadline.ticks, deadline.clock_epoch)
            }),
            dispatched_at: shared::kernel_abi::AbsoluteDeadline::new(
                self.dispatched_at.ticks,
                self.dispatched_at.clock_epoch,
            ),
            terminal_at: shared::kernel_abi::AbsoluteDeadline::new(
                self.terminal_at.ticks,
                self.terminal_at.clock_epoch,
            ),
            transport: self.outcome.transport,
            provider_status: self.outcome.provider_status,
        };
        record.validate()?;
        Ok(record)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct InvocationAuditDraft {
    event: AuditEventId,
    context: CallContext,
    endpoint: ObjectRef,
    endpoint_epoch: u64,
    binding: InvocationAuditBinding,
    operation: OperationId,
    operation_units: u64,
    request_attachment_count: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ActiveInvocationAudit {
    draft: InvocationAuditDraft,
    dispatched_at: Deadline,
    received_at: Option<Deadline>,
}

#[derive(Clone, Copy)]
enum InvocationAuditSlot {
    Vacant,
    Reserved(InvocationAuditDraft),
    Dispatched(ActiveInvocationAudit),
    Terminal(InvocationAuditRecord),
}

// The spool is the maximum number of unacknowledged records in this machine profile. A slot
// holds only the closure fact after Drain transfers the actual record to Audit.
const AUDIT_WINDOW_MAX: usize = shared::system_boot::AUDIT_SPOOL_RECORD_CAPACITY as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AuditWindowState {
    Vacant,
    Pending,
    TerminalUndelivered,
    Delivered,
    Withdrawn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AuditPrefix {
    pub cut: u64,
    pub delivered: u32,
    pub withdrawn: u32,
}

/// Effect-free snapshot of the oldest currently drainable terminal audit capsule.
///
/// The token is move-only. The slot index is only a storage location; the complete event identity
/// and record snapshot prevent a consumed slot from authorizing removal of a later occupant.
#[must_use = "a prepared terminal audit drain must be revalidated before commit"]
pub(crate) struct PreparedTerminalAuditDrain {
    slot: usize,
    record: InvocationAuditRecord,
    audit_source: WaitSourceId,
    source_sequence: u64,
    source_readiness: u32,
    has_other_terminal: bool,
}

impl PreparedTerminalAuditDrain {
    pub(crate) const fn record(&self) -> &InvocationAuditRecord {
        &self.record
    }
}

impl InvocationAuditSlot {
    const fn vacant() -> Self {
        Self::Vacant
    }
}

/// 不可变 terminal fact。inline/status 可重复观察；attachment_count 只声明
/// 绑定 exact Invocation 的一次性 TakeResult reservation 数量。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationResult {
    pub transport: KernelStatus,
    pub provider_status: u32,
    pub inline: [u64; 2],
    pub attachment_count: u8,
}

/// Endpoint schema 校验后固化进 invocation 的不可变 provider request。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationRequest {
    pub expected_interface_revision: u32,
    pub operation: OperationId,
    pub inline_count: u8,
    pub inline: [u64; MAX_INLINE_WORDS as usize],
    pub descriptor_word_count: u8,
    pub descriptor_words: [u64; MAX_DESCRIPTOR_WORDS as usize],
    pub attachment_count: u8,
}

impl InvocationRequest {
    pub(crate) fn is_well_formed(self) -> bool {
        if self.expected_interface_revision == 0
            || self.inline_count > MAX_INLINE_WORDS
            || self.descriptor_word_count as u16 > MAX_DESCRIPTOR_WORDS
            || self.attachment_count > MAX_HANDLE_ATTACHMENTS
            || self.operation.0 >= 0xffff_ff00
        {
            return false;
        }
        self.inline[self.inline_count as usize..]
            .iter()
            .all(|word| *word == 0)
            && self.descriptor_words[self.descriptor_word_count as usize..]
                .iter()
                .all(|word| *word == 0)
    }

    pub(crate) fn set_descriptor_words(&mut self, words: &[u64]) -> Result<(), KernelStatus> {
        if words.len() > MAX_DESCRIPTOR_WORDS as usize {
            return Err(KernelStatus::InvalidDescriptor);
        }
        self.descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        self.descriptor_words[..words.len()].copy_from_slice(words);
        self.descriptor_word_count = words.len() as u8;
        Ok(())
    }
}

/// Endpoint dispatch 在发布 Invocation 前已经固化的不可变身份和期限绑定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationBinding {
    pub caller: InvocationCallerIdentity,
    pub caller_table: Option<HandleTableSnapshotId>,
    pub peer_source: Option<shared::caller_source::CallerSource>,
    pub invocation_grant: InvocationGrantDigest,
    pub provider: ObjectRef,
    pub endpoint: ObjectRef,
    pub endpoint_epoch: u64,
    pub deadline: Deadline,
    pub revocation: RevocationStamp,
    pub request: InvocationRequest,
    pub charge_domain: InvocationChargeDomain,
    pub policy: InvocationPolicyDecision,
    pub audit: InvocationAuditBinding,
    /// `true` 为 Invoke：caller 将持有 InvocationHandle，Receive 铸造 ReplyHandle。
    /// `false` 为 Send：入队成功即对 caller 完成，对象只由 continuation 与 queue 持有。
    pub expects_reply: bool,
}

fn first_hop_context(
    call: CallId,
    audit_trace: AuditTraceId,
    binding: InvocationBinding,
) -> CallContext {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS DelegationChain root v3\0");
    hasher.update(&call.slot.to_le_bytes());
    hasher.update(&call.generation.to_le_bytes());
    hasher.update(&audit_trace.clock_epoch.to_le_bytes());
    hasher.update(&audit_trace.sequence.to_le_bytes());
    hash_invocation_caller(&mut hasher, binding.caller);
    hasher.update(
        &binding
            .caller_table
            .map_or([0; 32], HandleTableSnapshotId::bytes),
    );
    hasher.update(&binding.invocation_grant.bytes());
    if let Some(source) = binding.peer_source { hasher.update(&source.encode()); }
    let digest = *hasher.finalize().as_bytes();
    CallContext {
        call,
        origin: binding.caller,
        current_sender: binding.caller,
        caller_table: binding.caller_table,
        peer_source: binding.peer_source,
        invocation_grant: binding.invocation_grant,
        delegation: DelegationChain {
            depth: 0,
            parent_call: None,
            digest,
        },
        charge_owner: binding.caller,
        budget: binding.policy.reservation,
        delegation_limit: binding.policy.maximum_delegation_depth,
        audit_trace,
        deadline: binding.deadline,
        revocation: binding.revocation,
    }
}

fn delegated_context(
    call: CallId,
    event: AuditEventId,
    parent_call: CallId,
    parent: CallContext,
    binding: InvocationBinding,
    delegation_limit: u8,
) -> CallContext {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS DelegationChain delegated v3\0");
    hasher.update(&parent.delegation.digest);
    hasher.update(&parent_call.slot.to_le_bytes());
    hasher.update(&parent_call.generation.to_le_bytes());
    hash_invocation_caller(&mut hasher, binding.caller);
    hasher.update(&call.slot.to_le_bytes());
    hasher.update(&call.generation.to_le_bytes());
    hasher.update(&event.clock_epoch.to_le_bytes());
    hasher.update(&event.sequence.to_le_bytes());
    hasher.update(&binding.invocation_grant.bytes());
    if let Some(source) = binding.peer_source { hasher.update(&source.encode()); }
    let digest = *hasher.finalize().as_bytes();
    CallContext {
        call,
        origin: parent.origin,
        current_sender: binding.caller,
        caller_table: binding.caller_table,
        peer_source: binding.peer_source,
        invocation_grant: binding.invocation_grant,
        delegation: DelegationChain {
            depth: parent.delegation.depth + 1,
            parent_call: Some(parent_call),
            digest,
        },
        charge_owner: parent.charge_owner,
        budget: binding.policy.reservation,
        delegation_limit,
        audit_trace: parent.audit_trace,
        deadline: binding.deadline,
        revocation: binding.revocation,
    }
}

fn hash_sealed_caller(hasher: &mut blake3::Hasher, caller: SealedCaller) {
    hasher.update(&(caller.process.kind as u16).to_le_bytes());
    hasher.update(&caller.process.slot.to_le_bytes());
    hasher.update(&caller.process.generation.to_le_bytes());
    match caller.subject {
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
        ExecutionSubject::System {
            assembly,
            package_instance,
        } => {
            hasher.update(&[2]);
            hasher.update(&assembly.raw().to_le_bytes());
            hasher.update(&package_instance.raw().to_le_bytes());
        }
    }
    hasher.update(&caller.workspace.workspace.raw().to_le_bytes());
    hasher.update(&caller.workspace.generation.to_le_bytes());
    hasher.update(&caller.package_instance.raw().to_le_bytes());
    match caller.issuer {
        PermitIssuer::Assembler { assembly } => {
            hasher.update(&[0]);
            hasher.update(&assembly.raw().to_le_bytes());
        }
        PermitIssuer::BootServiceSet { generation } => {
            hasher.update(&[1]);
            hasher.update(&generation.raw().to_le_bytes());
        }
    }
}

fn hash_invocation_caller(hasher: &mut blake3::Hasher, caller: InvocationCallerIdentity) {
    match caller {
        InvocationCallerIdentity::Local(caller) => hash_sealed_caller(hasher, caller),
        InvocationCallerIdentity::Peer(identity) => {
            hasher.update(b"ScriptOS protected peer caller v1\0");
            hasher.update(&identity.to_le_bytes());
        }
    }
}

/// ReplyHandle/可信 provider execution path 必须导出的 exact 回复权威。
/// 该记录永远不能从 provider payload 反序列化取得。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplyAuthority {
    pub provider: ObjectRef,
    pub endpoint: ObjectRef,
    pub endpoint_epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvocationReplyBinding {
    pub call: CallId,
    /// Local caller Process, when one exists. Peer caller identity stays in CallContext.
    pub caller: Option<ObjectRef>,
    pub authority: ReplyAuthority,
    pub deadline: Deadline,
}

impl InvocationResult {
    pub const fn provider(provider_status: u32, inline: [u64; 2], attachment_count: u8) -> Self {
        Self {
            transport: KernelStatus::Success,
            provider_status,
            inline,
            attachment_count,
        }
    }

    const fn transport(status: KernelStatus) -> Self {
        Self {
            transport: status,
            provider_status: 0,
            inline: [0; 2],
            attachment_count: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InvocationState {
    Pending,
    Terminal(InvocationResult),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InvocationTerminalCause {
    ProviderReply,
    Cancel,
    Deadline,
    ProviderDeath,
    OneWay,
    TransportFailure,
}

/// Effect-free proof that one exact Pending Invocation may cross its unique terminal transition.
/// The token is deliberately move-only: an IPC/lifecycle outer transaction may prepare result
/// attachments and MM-backed Buffer return around it, then publish the terminal fact exactly once
/// after every fallible check has completed.
#[must_use = "a prepared Invocation terminal must be committed inside the same IPC authority gate"]
pub(crate) struct PreparedInvocationTerminal {
    object: ObjectRef,
    call: CallId,
    result: InvocationResult,
    now: Deadline,
    cause: InvocationTerminalCause,
    wait_source: WaitSourceId,
    source_sequence: u64,
    source_readiness: u32,
    audit_wait_source: WaitSourceId,
    audit_source_sequence: u64,
    audit_source_readiness: u32,
    live: LiveInvocation,
    audit: ActiveInvocationAudit,
    charge: InvocationChargeSlot,
    parent_slot: Option<InvocationSlot>,
}

/// Exact read-only delivery snapshot for the live Pending head selected by Receive. It proves
/// that `mark_received` can be a mechanical tail after the joint readiness publication.
#[must_use = "a prepared Invocation delivery must be committed or discarded with Receive"]
pub(crate) struct PreparedInvocationDelivery {
    object: ObjectRef,
    live: LiveInvocation,
    audit: ActiveInvocationAudit,
}

impl PreparedInvocationDelivery {
    pub(crate) const fn object(&self) -> ObjectRef {
        self.object
    }

    pub(crate) const fn context(&self) -> CallContext {
        self.live.context
    }

    pub(crate) const fn request(&self) -> InvocationRequest {
        self.live.request
    }

    pub(crate) const fn binding(&self) -> Result<InvocationReplyBinding, KernelStatus> {
        Ok(InvocationReplyBinding {
            call: self.live.call,
            caller: self.live.context.current_sender.local_process(),
            authority: ReplyAuthority {
                provider: self.live.provider,
                endpoint: self.live.endpoint,
                endpoint_epoch: self.live.endpoint_epoch,
            },
            deadline: self.live.deadline,
        })
    }

    pub(crate) const fn expects_reply(&self) -> bool {
        self.live.expects_reply
    }

    pub(crate) const fn bulk_terminal_disposition(&self) -> BulkTerminalDisposition {
        self.live.bulk_terminal_disposition
    }
}

/// Short-lived readiness half of an Invocation terminal transaction. It binds the exact
/// invocation source to B3a's nonterminal `INVOCATION_TERMINAL` publication without making the
/// terminal fact visible or spreading a readiness const generic through long-lived objects.
#[must_use = "an invocation readiness preview must be committed with its terminal"]
pub(crate) struct PreparedInvocationTerminalReadiness<const THREADS: usize> {
    invocation: ObjectRef,
    wait_source: WaitSourceId,
    readiness: PreparedReadinessBatch<THREADS, 2>,
}

impl<const THREADS: usize> PreparedInvocationTerminalReadiness<THREADS> {
    pub(crate) const fn invocation(&self) -> ObjectRef {
        self.invocation
    }

    pub(crate) const fn wait_source(&self) -> WaitSourceId {
        self.wait_source
    }

    pub(crate) const fn wakes(&self) -> &WakeBatch<THREADS> {
        self.readiness.wakes()
    }

    pub(crate) const fn wait_preview(&self) -> &PreparedReadinessBatch<THREADS, 2> {
        &self.readiness
    }
}

impl PreparedInvocationTerminal {
    pub(crate) const fn object(&self) -> ObjectRef {
        self.object
    }

    pub(crate) const fn result(&self) -> InvocationResult {
        self.result
    }

    pub(crate) const fn cause(&self) -> InvocationTerminalCause {
        self.cause
    }

    pub(crate) const fn wait_event(&self) -> (WaitSourceId, u32, bool) {
        (self.wait_source, INVOCATION_TERMINAL, false)
    }

    pub(crate) const fn audit_wait_event(&self) -> Option<(WaitSourceId, u32, bool)> {
        if self.audit_source_readiness == 0 {
            Some((self.audit_wait_source, AUDIT_RECORD_READABLE, false))
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InvocationChargeKey {
    owner: ChargeOwner,
    peer_workspace_generation: u32,
    domain: InvocationChargeDomain,
}

impl InvocationChargeKey {
    fn new(
        owner: InvocationCallerIdentity,
        domain: InvocationChargeDomain,
    ) -> Result<Self, KernelStatus> {
        let peer_workspace_generation = match owner {
            InvocationCallerIdentity::Local(_) => 0,
            InvocationCallerIdentity::Peer(identity) => identity.workspace_generation,
        };
        let owner = match owner {
            InvocationCallerIdentity::Local(owner) => ChargeOwner {
                subject: owner.subject,
                workspace: owner.workspace.workspace,
                package_instance: owner.package_instance,
            },
            InvocationCallerIdentity::Peer(identity) if identity.is_well_formed() => {
                let package_instance = PackageInstanceId::new(identity.package_instance_id)
                    .ok_or(KernelStatus::InvalidDescriptor)?;
                let subject = match identity.subject_kind {
                    shared::kernel_abi::ReceivedSubjectKind::BootRoot => ExecutionSubject::BootRoot {
                        generation: BootGenerationId::new(identity.subject_primary).ok_or(KernelStatus::InvalidDescriptor)?,
                        role: RootRoleId::new(identity.subject_role).ok_or(KernelStatus::InvalidDescriptor)?,
                    },
                    shared::kernel_abi::ReceivedSubjectKind::System => ExecutionSubject::System {
                        assembly: AssemblyRevision::new(identity.subject_primary).ok_or(KernelStatus::InvalidDescriptor)?,
                        package_instance,
                    },
                    _ => return Err(KernelStatus::InvalidDescriptor),
                };
                ChargeOwner {
                    subject,
                    workspace: WorkspaceId::new(identity.workspace_id)
                        .ok_or(KernelStatus::InvalidDescriptor)?,
                    package_instance,
                }
            }
            InvocationCallerIdentity::Peer(_) => return Err(KernelStatus::InvalidDescriptor),
        };
        Ok(Self { owner, peer_workspace_generation, domain })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InvocationChargeSlot {
    Vacant,
    Active {
        key: InvocationChargeKey,
        outstanding_limit: u32,
        budget_limit: InvocationBudgetSet,
        outstanding: u32,
        reserved: InvocationBudgetSet,
    },
}

impl InvocationChargeSlot {
    const fn vacant() -> Self {
        Self::Vacant
    }
}

#[derive(Clone, Copy)]
struct ChargeReservationPlan {
    slot: usize,
    key: InvocationChargeKey,
    policy: InvocationPolicyDecision,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct LiveInvocation {
    generation: u32,
    call: CallId,
    context: CallContext,
    /// Immutable provider/interface provenance. This is kept with the live object rather than
    /// recovered from the drainable audit slot, so audit consumption cannot erase authorization
    /// facts needed by later lifecycle operations.
    audit_binding: InvocationAuditBinding,
    audit_slot: usize,
    charge_slot: usize,
    charge_key: InvocationChargeKey,
    parent: Option<ObjectRef>,
    // The sealed BootRoot that began this work, inherited through exact live Reply guards.
    // OwnGuard does not change delegation, origin, or charge accounting.
    work_root_role: u64,
    delegated_reserved: InvocationBudgetSet,
    provider: ObjectRef,
    endpoint: ObjectRef,
    endpoint_epoch: u64,
    deadline: Deadline,
    bulk_terminal_disposition: BulkTerminalDisposition,
    request: InvocationRequest,
    wait_source: WaitSourceId,
    revocation: RevocationStamp,
    /// Invoke：caller handle + continuation；Send：仅 continuation。queue ref 另 retain。
    references: u32,
    expects_reply: bool,
    state: InvocationState,
    /// 只对 Terminal 有意义；所有 duplicate InvocationHandle 共享这一个
    /// object-level 消费位，不能分别领取同一组返回 handle。
    result_taken: bool,
}

// no_std kernel arena 必须保持 fixed-capacity、无堆分配；Live variant 的大部分空间是
// ABI-bounded descriptor words，不能按 Clippy 建议 Box 后改变 fault/reclaim 边界。
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum InvocationSlot {
    Vacant { next_generation: u32 },
    Live(LiveInvocation),
    Retired,
}

impl InvocationSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AuditStreamBinding {
    object: ObjectRef,
    generation: BootGenerationId,
    root_index: u32,
    role: RootRoleId,
    process: ObjectRef,
    lifecycle_epoch: LifecycleEpoch,
    address_space: AddressSpaceId,
    initial_handle_table: Option<HandleTableSnapshotId>,
    record_capacity: u64,
    revocation: RevocationStamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AuditStreamObservation {
    Vacant {
        next_generation: u32,
    },
    Minted(AuditStreamBinding),
    Prepared(AuditStreamBinding),
    Active {
        binding: AuditStreamBinding,
        source: WaitSourceId,
        start: StartFact,
    },
    Retired,
}

impl AuditStreamObservation {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

pub(crate) struct PreparedAuditStreamActivation {
    binding: AuditStreamBinding,
    source: crate::wait::PreparedWaitSource,
}

/// Exact generation-local fact emitted only when the next Invocation audit record would exceed
/// the current outstanding window capacity after the captured acknowledged prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditCapacityFailure {
    generation: BootGenerationId,
    capacity: u64,
    acknowledged_cut: u64,
    attempted_sequence: u64,
}

impl AuditCapacityFailure {
    pub const fn generation(self) -> BootGenerationId {
        self.generation
    }

    pub const fn capacity(self) -> u64 {
        self.capacity
    }

    pub const fn acknowledged_cut(self) -> u64 {
        self.acknowledged_cut
    }

    pub const fn attempted_sequence(self) -> u64 {
        self.attempted_sequence
    }
}

pub struct InvocationArena<const N: usize> {
    slots: [InvocationSlot; N],
    audit_slots: [InvocationAuditSlot; N],
    charge_slots: [InvocationChargeSlot; N],
    audit_stream: AuditStreamObservation,
    next_audit_event_sequence: u64,
    audit_window: [AuditWindowState; AUDIT_WINDOW_MAX],
    acknowledged_audit_cut: u64,
    sealed_audit_prefix: Option<AuditPrefix>,
    last_acknowledged_audit_prefix: Option<AuditPrefix>,
    audit_admission: Option<(BootGenerationId, u64, WaitSourceId)>,
    boot_checkpoint: Option<u64>,
    boot_services_ready: bool,
}

impl<const N: usize> InvocationArena<N> {
    pub const fn new() -> Self {
        Self {
            slots: [InvocationSlot::fresh(); N],
            audit_slots: [InvocationAuditSlot::vacant(); N],
            charge_slots: [InvocationChargeSlot::vacant(); N],
            audit_stream: AuditStreamObservation::fresh(),
            next_audit_event_sequence: 1,
            audit_window: [AuditWindowState::Vacant; AUDIT_WINDOW_MAX],
            acknowledged_audit_cut: 0,
            sealed_audit_prefix: None,
            last_acknowledged_audit_prefix: None,
            audit_admission: None,
            boot_checkpoint: None,
            boot_services_ready: false,
        }
    }

    pub(crate) fn init_in_place(out: &mut MaybeUninit<Self>) {
        let this = out.as_mut_ptr();
        // SAFETY: every fixed-capacity slot and scalar is initialized once before publication.
        unsafe {
            let slots = core::ptr::addr_of_mut!((*this).slots).cast::<InvocationSlot>();
            let audits = core::ptr::addr_of_mut!((*this).audit_slots).cast::<InvocationAuditSlot>();
            let charges =
                core::ptr::addr_of_mut!((*this).charge_slots).cast::<InvocationChargeSlot>();
            for index in 0..N {
                slots.add(index).write(InvocationSlot::fresh());
                audits.add(index).write(InvocationAuditSlot::vacant());
                charges.add(index).write(InvocationChargeSlot::vacant());
            }
            core::ptr::addr_of_mut!((*this).audit_stream).write(AuditStreamObservation::fresh());
            core::ptr::addr_of_mut!((*this).next_audit_event_sequence).write(1);
            let window = core::ptr::addr_of_mut!((*this).audit_window).cast::<AuditWindowState>();
            for index in 0..AUDIT_WINDOW_MAX {
                window.add(index).write(AuditWindowState::Vacant);
            }
            core::ptr::addr_of_mut!((*this).acknowledged_audit_cut).write(0);
            core::ptr::addr_of_mut!((*this).sealed_audit_prefix).write(None);
            core::ptr::addr_of_mut!((*this).last_acknowledged_audit_prefix).write(None);
            core::ptr::addr_of_mut!((*this).audit_admission).write(None);
            core::ptr::addr_of_mut!((*this).boot_checkpoint).write(None);
            core::ptr::addr_of_mut!((*this).boot_services_ready).write(false);
        }
    }

    fn audit_window_index(sequence: u64, capacity: u64) -> usize {
        debug_assert!(sequence != 0 && capacity != 0 && capacity <= AUDIT_WINDOW_MAX as u64);
        ((sequence - 1) % capacity) as usize
    }

    #[cfg(test)]
    pub(crate) fn with_audit_capacity_for_test<
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    >(
        record_capacity: u64,
        waits: &mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Self {
        let mut arena = Self::new();
        InvocationAuthority::new(&mut arena, waits)
            .bind_generation_audit_admission(BootGenerationId::new(1).unwrap(), record_capacity)
            .unwrap();
        arena
    }

    pub(crate) fn current_revocation(
        &self,
        object: ObjectRef,
    ) -> Result<RevocationStamp, KernelStatus> {
        if object.kind == HandleType::AuditStream {
            return self.audit_stream_revocation(object);
        }
        validate_typed_ref(object, HandleType::Invocation)?;
        match self.slots.get(object.slot as usize) {
            Some(InvocationSlot::Live(live)) if live.generation == object.generation => {
                Ok(live.revocation)
            }
            Some(InvocationSlot::Live(_))
            | Some(InvocationSlot::Vacant { .. })
            | Some(InvocationSlot::Retired) => Err(KernelStatus::StaleHandle),
            None => Err(KernelStatus::InvalidHandle),
        }
    }

    pub(crate) fn resolve_wait_source(
        &self,
        object: ObjectRef,
        granted_rights: Rights,
        interests: u32,
    ) -> Result<crate::wait::WaitSourceId, KernelStatus> {
        if object.kind == HandleType::AuditStream {
            return self.audit_stream_wait_source(object, granted_rights, interests);
        }
        validate_typed_ref(object, HandleType::Invocation)?;
        let live = match self.slots.get(object.slot as usize) {
            Some(InvocationSlot::Live(live)) if live.generation == object.generation => live,
            Some(InvocationSlot::Live(_))
            | Some(InvocationSlot::Vacant { .. })
            | Some(InvocationSlot::Retired) => return Err(KernelStatus::StaleHandle),
            None => return Err(KernelStatus::InvalidHandle),
        };
        if !granted_rights.contains(INVOCATION_WAIT) {
            return Err(KernelStatus::OperationDenied);
        }
        if interests == 0 || interests & !INVOCATION_TERMINAL != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(live.wait_source)
    }

    fn audit_stream_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        validate_audit_stream_ref(object)?;
        match self.audit_stream {
            AuditStreamObservation::Minted(binding) | AuditStreamObservation::Prepared(binding)
                if binding.object == object =>
            {
                Ok(binding.revocation)
            }
            AuditStreamObservation::Active { binding, .. } if binding.object == object => {
                Ok(binding.revocation)
            }
            AuditStreamObservation::Vacant { .. }
            | AuditStreamObservation::Retired
            | AuditStreamObservation::Minted(_)
            | AuditStreamObservation::Prepared(_)
            | AuditStreamObservation::Active { .. } => Err(KernelStatus::StaleHandle),
        }
    }

    fn audit_stream_wait_source(
        &self,
        object: ObjectRef,
        granted_rights: Rights,
        interests: u32,
    ) -> Result<WaitSourceId, KernelStatus> {
        validate_audit_stream_ref(object)?;
        if !granted_rights.contains(Rights::from_bits(AUDIT_STREAM_RIGHT_WAIT))
            || granted_rights.bits() & !shared::kernel_abi::AUDIT_STREAM_KNOWN_RIGHTS != 0
        {
            return Err(KernelStatus::OperationDenied);
        }
        if interests != AUDIT_STREAM_READABLE {
            return Err(KernelStatus::InvalidDescriptor);
        }
        match self.audit_stream {
            AuditStreamObservation::Active {
                binding, source, ..
            } if binding.object == object => Ok(source),
            _ => Err(KernelStatus::StaleHandle),
        }
    }

    /// Mint the sole generation-local AuditStream observation. This records the authoritative
    /// revocation stamp before initial-handle staging; the table snapshot is sealed separately.
    pub(crate) fn mint_audit_stream(
        &mut self,
        generation: BootGenerationId,
        root_index: u32,
        role: RootRoleId,
        process: ObjectRef,
        lifecycle_epoch: LifecycleEpoch,
        address_space: AddressSpaceId,
        record_capacity: u64,
    ) -> Result<ObjectRef, KernelStatus> {
        validate_typed_ref(process, HandleType::Process)?;
        if generation.raw() == 0
            || role.raw() == 0
            || lifecycle_epoch.raw() == 0
            || address_space.generation == 0
            || record_capacity == 0
            || record_capacity > AUDIT_WINDOW_MAX as u64
            || record_capacity
                .checked_mul(shared::audit_record::INVOCATION_AUDIT_RECORD_BYTES as u64)
                .is_none()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if self.audit_admission.is_some()
            || self.next_audit_event_sequence != 1
            || self
                .slots
                .iter()
                .any(|slot| !matches!(slot, InvocationSlot::Vacant { .. }))
            || self
                .audit_slots
                .iter()
                .any(|slot| !matches!(slot, InvocationAuditSlot::Vacant))
            || self
                .charge_slots
                .iter()
                .any(|slot| !matches!(slot, InvocationChargeSlot::Vacant))
        {
            return Err(KernelStatus::OperationDenied);
        }
        let next_generation = match self.audit_stream {
            AuditStreamObservation::Vacant { next_generation }
                if next_generation != 0 && next_generation as u64 <= RawHandle::GENERATION_MASK =>
            {
                next_generation
            }
            AuditStreamObservation::Vacant { .. } | AuditStreamObservation::Retired => {
                return Err(KernelStatus::ResourceExhausted)
            }
            AuditStreamObservation::Minted(_)
            | AuditStreamObservation::Prepared(_)
            | AuditStreamObservation::Active { .. } => return Err(KernelStatus::OperationDenied),
        };
        let object = ObjectRef::new(HandleType::AuditStream, 0, next_generation)
            .expect("validated AuditStream generation must be representable");
        let revocation = RevocationStamp::new(
            RawHandle::new(object.slot, object.generation, object.kind)
                .expect("validated AuditStream object must encode")
                .raw(),
            1,
        );
        self.audit_stream = AuditStreamObservation::Minted(AuditStreamBinding {
            object,
            generation,
            root_index,
            role,
            process,
            lifecycle_epoch,
            address_space,
            initial_handle_table: None,
            record_capacity,
            revocation,
        });
        Ok(object)
    }

    /// Seal the exact initial-handle table snapshot after staging has committed.
    pub(crate) fn commit_audit_initial_table_binding(
        &mut self,
        object: ObjectRef,
        initial_handle_table: HandleTableSnapshotId,
    ) -> Result<(), KernelStatus> {
        validate_audit_stream_ref(object)?;
        let AuditStreamObservation::Minted(mut binding) = self.audit_stream else {
            return Err(KernelStatus::OperationDenied);
        };
        if binding.object != object {
            return Err(KernelStatus::StaleHandle);
        }
        binding.initial_handle_table = Some(initial_handle_table);
        self.audit_stream = AuditStreamObservation::Prepared(binding);
        Ok(())
    }

    pub(crate) fn preflight_audit_unpublished_return(
        &self,
        object: ObjectRef,
    ) -> Result<(), KernelStatus> {
        validate_audit_stream_ref(object)?;
        match self.audit_stream {
            AuditStreamObservation::Minted(binding) | AuditStreamObservation::Prepared(binding)
                if binding.object == object =>
            {
                Ok(())
            }
            AuditStreamObservation::Minted(_)
            | AuditStreamObservation::Prepared(_)
            | AuditStreamObservation::Active { .. }
            | AuditStreamObservation::Vacant { .. }
            | AuditStreamObservation::Retired => Err(KernelStatus::StaleHandle),
        }
    }

    fn release_active_audit_stream(&mut self, object: ObjectRef) {
        validate_audit_stream_ref(object).expect("AuditStream release type must be exact");
        let binding = match self.audit_stream {
            AuditStreamObservation::Active { binding, .. } if binding.object == object => binding,
            _ => panic!("release requires an exact live AuditStream observation"),
        };
        // The readiness source and audit admission intentionally remain generation-owned until
        // reboot; only the sole user observation is revoked and its object generation advances.
        self.audit_stream = next_audit_stream_state(binding.object.generation);
    }
}

impl<const N: usize> Default for InvocationArena<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> ObjectAccess for InvocationArena<N> {
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        InvocationArena::current_revocation(self, object)
    }

    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        self.current_revocation(object)?;
        Err(KernelStatus::WrongHandleType)
    }

    fn read_buffer_exact(&self, object: ObjectRef, _output: &mut [u8]) -> Result<(), KernelStatus> {
        self.current_revocation(object)?;
        Err(KernelStatus::WrongHandleType)
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind == HandleType::AuditStream {
            self.current_revocation(object)?;
            return Err(KernelStatus::OperationDenied);
        }
        Err(KernelStatus::UnsupportedOperation)
    }

    fn release(&mut self, object: ObjectRef) {
        if object.kind == HandleType::AuditStream {
            match self.audit_stream {
                AuditStreamObservation::Minted(binding)
                | AuditStreamObservation::Prepared(binding)
                    if binding.object == object =>
                {
                    self.audit_stream = next_audit_stream_state(object.generation);
                }
                AuditStreamObservation::Active { binding, .. } if binding.object == object => {
                    self.release_active_audit_stream(object);
                }
                _ => debug_assert!(false, "release requires an exact AuditStream object"),
            }
        } else {
            debug_assert!(false, "InvocationArena does not own this object kind");
        }
    }
}

impl<const N: usize> WaitObjectAccess for InvocationArena<N> {
    fn resolve_wait_source(
        &self,
        object: ObjectRef,
        granted_rights: Rights,
        interests: u32,
    ) -> Result<WaitSourceId, KernelStatus> {
        InvocationArena::resolve_wait_source(self, object, granted_rights, interests)
    }
}

fn validate_audit_stream_ref(object: ObjectRef) -> Result<(), KernelStatus> {
    validate_typed_ref(object, HandleType::AuditStream)?;
    if object.slot != 0 {
        return Err(KernelStatus::InvalidHandle);
    }
    Ok(())
}

fn next_audit_stream_state(generation: u32) -> AuditStreamObservation {
    if generation as u64 >= RawHandle::GENERATION_MASK {
        AuditStreamObservation::Retired
    } else {
        AuditStreamObservation::Vacant {
            next_generation: generation + 1,
        }
    }
}

/// Invocation arena 和 WaitCore 的联合 authority gate。
///
/// 终结对象、发布 readiness、解除内部 continuation 引用和最终销毁 source 必须在
/// 这个 gate 内完成；SMP 阶段可以给 gate 加锁，但不得拆成可交错的两条路径。
pub struct InvocationAuthority<
    'a,
    const INVOCATIONS: usize,
    const THREADS: usize,
    const SOURCES: usize,
    const REGISTRATIONS: usize,
> {
    arena: &'a mut InvocationArena<INVOCATIONS>,
    waits: &'a mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
}

impl<
        'a,
        const INVOCATIONS: usize,
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    > InvocationAuthority<'a, INVOCATIONS, THREADS, SOURCES, REGISTRATIONS>
{
    pub fn new(
        arena: &'a mut InvocationArena<INVOCATIONS>,
        waits: &'a mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Self {
        Self { arena, waits }
    }

    /// Preflight the source reservation for the materialized AuditStream observation. The
    /// observation remains Prepared and this method performs no arena or WaitCore mutation.
    pub(crate) fn preflight_audit_stream_activation(
        &self,
        object: ObjectRef,
        generation: BootGenerationId,
        root_index: u32,
        role: RootRoleId,
        process: ObjectRef,
        lifecycle_epoch: LifecycleEpoch,
        address_space: AddressSpaceId,
        initial_handle_table: HandleTableSnapshotId,
    ) -> Result<PreparedAuditStreamActivation, KernelStatus> {
        validate_typed_ref(process, HandleType::Process)?;
        validate_audit_stream_ref(object)?;
        let binding = match self.arena.audit_stream {
            AuditStreamObservation::Prepared(binding) if binding.object == object => binding,
            AuditStreamObservation::Prepared(_) => return Err(KernelStatus::StaleHandle),
            AuditStreamObservation::Minted(_)
            | AuditStreamObservation::Active { .. }
            | AuditStreamObservation::Vacant { .. }
            | AuditStreamObservation::Retired => return Err(KernelStatus::OperationDenied),
        };
        if binding.generation != generation
            || binding.root_index != root_index
            || binding.role != role
            || binding.process != process
            || binding.lifecycle_epoch != lifecycle_epoch
            || binding.address_space != address_space
            || binding.initial_handle_table != Some(initial_handle_table)
            || self.arena.audit_admission.is_some()
            || self.arena.next_audit_event_sequence != 1
            || self
                .arena
                .slots
                .iter()
                .any(|slot| !matches!(slot, InvocationSlot::Vacant { .. }))
            || self
                .arena
                .audit_slots
                .iter()
                .any(|slot| !matches!(slot, InvocationAuditSlot::Vacant))
            || self
                .arena
                .charge_slots
                .iter()
                .any(|slot| !matches!(slot, InvocationChargeSlot::Vacant))
        {
            return Err(KernelStatus::OperationDenied);
        }
        let source = self.waits.preflight_create_source()?;
        Ok(PreparedAuditStreamActivation { binding, source })
    }

    /// Publish the source and AuditStream observation after every outer StartCommit preflight.
    /// All checks are assertions because the prepared source and StartFact are linear tokens
    /// held under the same authority gate; there is no fallible tail after the first mutation.
    pub(crate) fn commit_audit_stream_activation(
        &mut self,
        prepared: PreparedAuditStreamActivation,
        start: StartFact,
    ) -> ObjectRef {
        let binding = match self.arena.audit_stream {
            AuditStreamObservation::Prepared(binding) if binding == prepared.binding => binding,
            _ => panic!("prepared AuditStream observation changed before commit"),
        };
        assert_eq!(start.process, binding.process);
        assert_eq!(start.context.process, binding.process);
        assert_eq!(start.lifecycle_epoch, binding.lifecycle_epoch);
        assert_eq!(start.address_space, binding.address_space);
        assert_eq!(
            start.issuer,
            PermitIssuer::BootServiceSet {
                generation: binding.generation,
            }
        );
        assert_eq!(
            start.context.subject,
            ExecutionSubject::BootRoot {
                generation: binding.generation,
                role: binding.role,
            }
        );
        let source = self.waits.commit_create_source(prepared.source);
        assert!(self.arena.audit_admission.is_none());
        self.arena.audit_admission = Some((binding.generation, binding.record_capacity, source));
        self.arena.audit_stream = AuditStreamObservation::Active {
            binding,
            source,
            start,
        };
        binding.object
    }

    /// Revalidate the immutable Audit root binding before Drain or Wait consumption.
    pub(crate) fn authorize_audit_stream(
        &self,
        object: ObjectRef,
        start: &StartFact,
        generation: BootGenerationId,
        root_index: u32,
        role: RootRoleId,
        initial_handle_table: HandleTableSnapshotId,
    ) -> Result<WaitSourceId, KernelStatus> {
        validate_audit_stream_ref(object)?;
        let (binding, source, active_start) = match self.arena.audit_stream {
            AuditStreamObservation::Active {
                binding,
                source,
                start,
            } if binding.object == object => (binding, source, start),
            AuditStreamObservation::Active { .. } => return Err(KernelStatus::StaleHandle),
            _ => return Err(KernelStatus::StaleHandle),
        };
        if *start != active_start
            || binding.generation != generation
            || binding.root_index != root_index
            || binding.role != role
            || binding.initial_handle_table != Some(initial_handle_table)
            || start.process != binding.process
            || start.context.process != binding.process
            || start.lifecycle_epoch != binding.lifecycle_epoch
            || start.address_space != binding.address_space
            || start.context.subject
                != (ExecutionSubject::BootRoot {
                    generation: binding.generation,
                    role: binding.role,
                })
        {
            return Err(KernelStatus::OperationDenied);
        }
        let (admission_generation, admission_capacity, admission_source) = self
            .arena
            .audit_admission
            .ok_or(KernelStatus::AuditUnavailable)?;
        if admission_generation != binding.generation
            || admission_capacity != binding.record_capacity
            || admission_source != source
        {
            return Err(KernelStatus::AuditUnavailable);
        }
        self.waits
            .source_snapshot(source)
            .map_err(|_| KernelStatus::AuditUnavailable)?;
        Ok(source)
    }

    /// Bind one generation's materialized audit capacity and its kernel-owned readiness source.
    /// The caller remains responsible for proving the spool reservation before entering this gate.
    #[cfg(test)]
    pub(crate) fn bind_generation_audit_admission(
        &mut self,
        generation: BootGenerationId,
        record_capacity: u64,
    ) -> Result<WaitSourceId, KernelStatus> {
        if record_capacity == 0
            || record_capacity > AUDIT_WINDOW_MAX as u64
            || record_capacity
                .checked_mul(shared::audit_record::INVOCATION_AUDIT_RECORD_BYTES as u64)
                .is_none()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        match self.arena.audit_admission {
            Some((current_generation, current_capacity, source))
                if (current_generation, current_capacity) == (generation, record_capacity) =>
            {
                self.waits.source_snapshot(source)?;
                return Ok(source);
            }
            Some(_) => return Err(KernelStatus::OperationDenied),
            None => {}
        }
        if self.arena.next_audit_event_sequence != 1
            || self
                .arena
                .slots
                .iter()
                .any(|slot| !matches!(slot, InvocationSlot::Vacant { .. }))
            || self
                .arena
                .audit_slots
                .iter()
                .any(|slot| !matches!(slot, InvocationAuditSlot::Vacant))
            || self
                .arena
                .charge_slots
                .iter()
                .any(|slot| !matches!(slot, InvocationChargeSlot::Vacant))
        {
            return Err(KernelStatus::OperationDenied);
        }
        let prepared_source = self.waits.preflight_create_source()?;
        let source = self.waits.commit_create_source(prepared_source);
        self.arena.audit_admission = Some((generation, record_capacity, source));
        Ok(source)
    }

    fn preflight_charge_reservation(
        &self,
        key: InvocationChargeKey,
        policy: InvocationPolicyDecision,
    ) -> Result<ChargeReservationPlan, KernelStatus> {
        let mut matched = None;
        for (slot, state) in self.arena.charge_slots.iter().enumerate() {
            let InvocationChargeSlot::Active {
                key: found_key,
                outstanding_limit,
                budget_limit,
                outstanding,
                reserved,
            } = *state
            else {
                continue;
            };
            if found_key != key {
                continue;
            }
            if matched.is_some()
                || outstanding_limit != policy.per_origin_outstanding_limit
                || budget_limit != policy.per_origin_budget_limit
            {
                return Err(KernelStatus::OperationDenied);
            }
            let next_outstanding = outstanding
                .checked_add(1)
                .ok_or(KernelStatus::ResourceExhausted)?;
            let next_reserved = reserved
                .checked_add(policy.reservation)
                .ok_or(KernelStatus::ResourceExhausted)?;
            if next_outstanding > outstanding_limit || !next_reserved.fits_within(budget_limit) {
                return Err(KernelStatus::ResourceExhausted);
            }
            matched = Some(slot);
        }
        let slot = match matched {
            Some(slot) => slot,
            None => self
                .arena
                .charge_slots
                .iter()
                .position(|slot| matches!(slot, InvocationChargeSlot::Vacant))
                .ok_or(KernelStatus::ResourceExhausted)?,
        };
        Ok(ChargeReservationPlan { slot, key, policy })
    }

    fn commit_charge_reservation(&mut self, plan: ChargeReservationPlan) {
        self.arena.charge_slots[plan.slot] = match self.arena.charge_slots[plan.slot] {
            InvocationChargeSlot::Vacant => InvocationChargeSlot::Active {
                key: plan.key,
                outstanding_limit: plan.policy.per_origin_outstanding_limit,
                budget_limit: plan.policy.per_origin_budget_limit,
                outstanding: 1,
                reserved: plan.policy.reservation,
            },
            InvocationChargeSlot::Active {
                key,
                outstanding_limit,
                budget_limit,
                outstanding,
                reserved,
            } => {
                assert_eq!(key, plan.key, "preflighted charge slot changed under gate");
                assert_eq!(
                    outstanding_limit, plan.policy.per_origin_outstanding_limit,
                    "immutable charge outstanding ceiling changed under gate"
                );
                assert_eq!(
                    budget_limit, plan.policy.per_origin_budget_limit,
                    "immutable charge budget ceiling changed under gate"
                );
                InvocationChargeSlot::Active {
                    key,
                    outstanding_limit,
                    budget_limit,
                    outstanding: outstanding
                        .checked_add(1)
                        .expect("preflighted outstanding reservation must fit"),
                    reserved: reserved
                        .checked_add(plan.policy.reservation)
                        .expect("preflighted resource reservation must fit"),
                }
            }
        };
    }

    fn preflight_charge_release(&self, live: LiveInvocation) -> Result<(), KernelStatus> {
        match self.arena.charge_slots.get(live.charge_slot).copied() {
            Some(InvocationChargeSlot::Active {
                key,
                outstanding,
                reserved,
                ..
            }) if key == live.charge_key
                && outstanding != 0
                && reserved.checked_sub(live.context.budget).is_some() =>
            {
                Ok(())
            }
            Some(InvocationChargeSlot::Vacant | InvocationChargeSlot::Active { .. }) | None => {
                Err(KernelStatus::OperationDenied)
            }
        }
    }

    fn commit_charge_release(&mut self, live: LiveInvocation) {
        let InvocationChargeSlot::Active {
            key,
            outstanding_limit,
            budget_limit,
            outstanding,
            reserved,
        } = self.arena.charge_slots[live.charge_slot]
        else {
            unreachable!("preflighted charge slot must remain active under gate")
        };
        let next_outstanding = outstanding - 1;
        let next_reserved = reserved
            .checked_sub(live.context.budget)
            .expect("preflighted charge release must not underflow");
        self.arena.charge_slots[live.charge_slot] = if next_outstanding == 0 {
            assert!(
                next_reserved.is_zero(),
                "last outstanding invocation must release the complete reservation"
            );
            InvocationChargeSlot::Vacant
        } else {
            InvocationChargeSlot::Active {
                key,
                outstanding_limit,
                budget_limit,
                outstanding: next_outstanding,
                reserved: next_reserved,
            }
        };
    }

    fn validate_create_binding(
        &self,
        binding: InvocationBinding,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        match binding.caller {
            InvocationCallerIdentity::Local(caller) => {
                validate_typed_ref(caller.process, HandleType::Process)?;
                if binding.caller_table.is_none()
                    || !caller.subject.matches_issuer(caller.issuer, caller.package_instance)
                {
                    return Err(KernelStatus::InvalidDescriptor);
                }
            }
            InvocationCallerIdentity::Peer(identity)
                if binding.caller_table.is_none()
                    && identity.is_well_formed()
                    && match identity.subject_kind {
                        shared::kernel_abi::ReceivedSubjectKind::BootRoot => binding.peer_source.is_none(),
                        shared::kernel_abi::ReceivedSubjectKind::System => binding.peer_source.is_some()
                            && identity.issuer_kind == shared::kernel_abi::ReceivedIssuerKind::Assembler,
                        _ => false,
                    } => {}
            InvocationCallerIdentity::Peer(_) => return Err(KernelStatus::InvalidDescriptor),
        }
        validate_typed_ref(
            binding.provider,
            match binding.audit.provider_identity {
                InvocationProviderIdentity::Local(_) => HandleType::Process,
                InvocationProviderIdentity::Peer(_) => HandleType::Endpoint,
            },
        )?;
        validate_typed_ref(binding.endpoint, HandleType::Endpoint)?;
        if match binding.audit.provider_identity {
                InvocationProviderIdentity::Local(identity) => !identity.subject.matches_issuer(
                    identity.issuer,
                    identity.package_instance,
                ),
                InvocationProviderIdentity::Peer(_) => false,
            }
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if binding.endpoint_epoch == 0
            || !binding.request.is_well_formed()
            || !binding.charge_domain.is_well_formed()
            || !binding.policy.is_well_formed()
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if binding.charge_domain.provider_package_instance_id
            != binding.audit.provider_package_instance_id
            || binding.charge_domain.provider_workspace_id != binding.audit.provider_workspace_id
            || binding.charge_domain.invocation_policy_id != binding.audit.invocation_policy_id
            || !binding.audit.is_well_formed(
                binding.provider,
                binding.request,
                binding.expects_reply,
            )
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if let InvocationProviderIdentity::Peer(identity) = binding.audit.provider_identity {
            if binding.provider != binding.endpoint
                || identity.workspace_id == binding.caller.received_identity()?.workspace_id
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
        }
        match (binding.caller, binding.audit.provider_identity) {
            (InvocationCallerIdentity::Peer(_), InvocationProviderIdentity::Peer(_)) => {
                return Err(KernelStatus::InvalidDescriptor)
            }
            (InvocationCallerIdentity::Peer(caller), InvocationProviderIdentity::Local(provider))
                if caller.workspace_id == provider.workspace.workspace.raw() => {
                return Err(KernelStatus::InvalidDescriptor)
            }
            _ => {}
        }
        if binding.deadline.clock_epoch != now.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if now.ticks >= binding.deadline.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        if binding.deadline.ticks - now.ticks > binding.policy.maximum_call_ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        Ok(())
    }

    fn preflight_audit_admission(
        &self,
        failure: &mut Option<AuditCapacityFailure>,
    ) -> Result<u64, KernelStatus> {
        let (generation, capacity, source) = self
            .arena
            .audit_admission
            .ok_or(KernelStatus::AuditUnavailable)?;
        let (_, readiness) = self
            .waits
            .source_snapshot(source)
            .map_err(|_| KernelStatus::AuditUnavailable)?;
        let has_terminal = self
            .arena
            .audit_slots
            .iter()
            .any(|slot| matches!(slot, InvocationAuditSlot::Terminal(_)));
        if readiness
            != if has_terminal {
                AUDIT_RECORD_READABLE
            } else {
                0
            }
        {
            return Err(KernelStatus::AuditUnavailable);
        }
        let sequence = self.arena.next_audit_event_sequence;
        let outstanding = sequence
            .checked_sub(self.arena.acknowledged_audit_cut)
            .and_then(|count| count.checked_sub(1))
            .ok_or(KernelStatus::AuditUnavailable)?;
        if sequence == 0 || outstanding >= capacity {
            if outstanding == capacity {
                *failure = Some(AuditCapacityFailure {
                    generation,
                    capacity,
                    acknowledged_cut: self.arena.acknowledged_audit_cut,
                    attempted_sequence: sequence,
                });
            }
            return Err(KernelStatus::AuditUnavailable);
        }
        if self.arena.audit_window
            [InvocationArena::<INVOCATIONS>::audit_window_index(sequence, capacity)]
            != AuditWindowState::Vacant
        {
            return Err(KernelStatus::AuditUnavailable);
        }
        sequence
            .checked_add(1)
            .ok_or(KernelStatus::AuditUnavailable)
    }

    pub(crate) fn revalidate_audit_capacity_failure(
        &self,
        failure: &AuditCapacityFailure,
    ) -> Result<(), KernelStatus> {
        let (generation, capacity, source) = self
            .arena
            .audit_admission
            .ok_or(KernelStatus::StalePermit)?;
        let (_, readiness) = self
            .waits
            .source_snapshot(source)
            .map_err(|_| KernelStatus::StalePermit)?;
        let has_terminal = self
            .arena
            .audit_slots
            .iter()
            .any(|slot| matches!(slot, InvocationAuditSlot::Terminal(_)));
        let outstanding = self
            .arena
            .next_audit_event_sequence
            .checked_sub(self.arena.acknowledged_audit_cut)
            .and_then(|count| count.checked_sub(1));
        if generation != failure.generation
            || capacity != failure.capacity
            || self.arena.acknowledged_audit_cut != failure.acknowledged_cut
            || outstanding != Some(capacity)
            || self.arena.next_audit_event_sequence != failure.attempted_sequence
            || readiness
                != if has_terminal {
                    AUDIT_RECORD_READABLE
                } else {
                    0
                }
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// The received call admits work by its exact provider while it remains Pending. This
    /// check borrows no budget, adds no ancestry and does not consume its provider Reply.
    pub(crate) fn preflight_own_guard(
        &self,
        query: ObjectRef,
        caller: SealedCaller,
        deadline: Deadline,
    ) -> Result<(), KernelStatus> {
        let live = self.locate(query)?;
        if live.state != InvocationState::Pending || !live.expects_reply {
            return Err(KernelStatus::AlreadyCompleted);
        }
        match self.arena.audit_slots[live.audit_slot] {
            InvocationAuditSlot::Dispatched(audit)
                if audit.draft.context.call == live.call
                    && audit.received_at.is_some()
                    && audit.draft.binding.provider_identity
                        == InvocationProviderIdentity::Local(caller) => {}
            _ => return Err(KernelStatus::OperationDenied),
        }
        if caller.process != live.provider {
            return Err(KernelStatus::OperationDenied);
        }
        if deadline.clock_epoch != live.deadline.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if deadline.ticks > live.deadline.ticks {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
    }

    fn preflight_delegation(
        &self,
        parent: ObjectRef,
        binding: InvocationBinding,
    ) -> Result<(CallId, CallContext, u8), KernelStatus> {
        if !binding.expects_reply
            || binding.audit.mode != InvokeMode::Start
            || matches!(binding.audit.provider_identity, InvocationProviderIdentity::Peer(_))
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        self.preflight_own_guard(
            parent,
            binding.caller.local().ok_or(KernelStatus::OperationDenied)?,
            binding.deadline,
        )?;
        let parent_live = self.locate(parent)?;
        let depth = parent_live
            .context
            .delegation
            .depth
            .checked_add(1)
            .ok_or(KernelStatus::OperationDenied)?;
        let delegation_limit = core::cmp::min(
            parent_live.context.delegation_limit,
            binding.policy.maximum_delegation_depth,
        );
        if depth > delegation_limit {
            return Err(KernelStatus::OperationDenied);
        }
        if !binding
            .policy
            .reservation
            .fits_within(parent_live.context.budget)
        {
            return Err(KernelStatus::ResourceExhausted);
        }
        let next_reserved = parent_live
            .delegated_reserved
            .checked_add(binding.policy.reservation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        if !next_reserved.fits_within(parent_live.context.budget) {
            return Err(KernelStatus::ResourceExhausted);
        }

        // Only active, exact-generation ancestors participate. A terminal or
        // reclaimed ancestor cannot authorize new work and ends the active chain.
        let mut cursor = Some(parent);
        for _ in 0..INVOCATIONS {
            let Some(object) = cursor else {
                break;
            };
            let Some(InvocationSlot::Live(ancestor)) =
                self.arena.slots.get(object.slot as usize).copied()
            else {
                cursor = None;
                break;
            };
            if ancestor.generation != object.generation
                || ancestor.state != InvocationState::Pending
            {
                cursor = None;
                break;
            }
            if ancestor.provider == binding.provider {
                return Err(KernelStatus::ReentrantCall);
            }
            cursor = ancestor.parent;
        }
        if cursor.is_some() {
            return Err(KernelStatus::ReentrantCall);
        }
        Ok((parent_live.call, parent_live.context, delegation_limit))
    }

    fn commit_parent_reservation(&mut self, parent: ObjectRef, reservation: InvocationBudgetSet) {
        let InvocationSlot::Live(mut live) = self.arena.slots[parent.slot as usize] else {
            unreachable!("preflighted parent must remain live under gate")
        };
        assert_eq!(live.generation, parent.generation);
        assert_eq!(live.state, InvocationState::Pending);
        live.delegated_reserved = live
            .delegated_reserved
            .checked_add(reservation)
            .expect("preflighted delegated reservation must fit");
        self.arena.slots[parent.slot as usize] = InvocationSlot::Live(live);
    }

    fn preflight_parent_release(&self, live: LiveInvocation) -> Result<(), KernelStatus> {
        let Some(parent) = live.parent else {
            return Ok(());
        };
        let Some(InvocationSlot::Live(parent_live)) =
            self.arena.slots.get(parent.slot as usize).copied()
        else {
            return Ok(());
        };
        if parent_live.generation != parent.generation
            || parent_live.state != InvocationState::Pending
        {
            return Ok(());
        }
        parent_live
            .delegated_reserved
            .checked_sub(live.context.budget)
            .ok_or(KernelStatus::OperationDenied)?;
        Ok(())
    }

    fn commit_parent_release(&mut self, live: LiveInvocation) {
        let Some(parent) = live.parent else {
            return;
        };
        let Some(InvocationSlot::Live(mut parent_live)) =
            self.arena.slots.get(parent.slot as usize).copied()
        else {
            return;
        };
        if parent_live.generation != parent.generation
            || parent_live.state != InvocationState::Pending
        {
            return;
        }
        parent_live.delegated_reserved = parent_live
            .delegated_reserved
            .checked_sub(live.context.budget)
            .expect("preflighted delegated release must not underflow");
        self.arena.slots[parent.slot as usize] = InvocationSlot::Live(parent_live);
    }

    /// 创建时同时分配 wait source。Invoke 的两个初始引用属于将要发布给 caller 的
    /// InvocationHandle 与 Pending continuation；Send 只有 continuation，因为 caller
    /// 不会得到 InvocationHandle。source pool 耗尽时 arena 不变。
    pub fn create(
        &mut self,
        binding: InvocationBinding,
        now: Deadline,
    ) -> Result<ObjectRef, KernelStatus> {
        let mut failure = None;
        self.create_with_audit_failure(binding, None, now, &mut failure)
    }

    pub fn create_delegated(
        &mut self,
        binding: InvocationBinding,
        parent: ObjectRef,
        now: Deadline,
    ) -> Result<ObjectRef, KernelStatus> {
        let mut failure = None;
        self.create_with_audit_failure(binding, Some(parent), now, &mut failure)
    }

    pub(crate) fn create_with_audit_failure(
        &mut self,
        binding: InvocationBinding,
        parent: Option<ObjectRef>,
        now: Deadline,
        failure: &mut Option<AuditCapacityFailure>,
    ) -> Result<ObjectRef, KernelStatus> {
        self.create_with_work_guard(binding, parent, None, now, failure)
    }

    pub(crate) fn create_with_work_guard(
        &mut self,
        binding: InvocationBinding,
        parent: Option<ObjectRef>,
        own_guard_parent: Option<ObjectRef>,
        now: Deadline,
        failure: &mut Option<AuditCapacityFailure>,
    ) -> Result<ObjectRef, KernelStatus> {
        *failure = None;
        self.validate_create_binding(binding, now)?;
        if parent.is_some() && own_guard_parent.is_some() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if let Some(guard) = own_guard_parent {
            self.preflight_own_guard(
                guard,
                binding.caller.local().ok_or(KernelStatus::OperationDenied)?,
                binding.deadline,
            )?;
        }
        let next_audit_event_sequence = self.preflight_audit_admission(failure)?;
        let delegation = match parent {
            Some(parent) => Some((parent, self.preflight_delegation(parent, binding)?)),
            None => None,
        };
        let work_root_role = if let Some(parent) = parent.or(own_guard_parent) {
            self.locate(parent)?.work_root_role
        } else {
            match binding.caller {
                InvocationCallerIdentity::Local(caller) => match caller.subject {
                    ExecutionSubject::BootRoot { role, .. } => role.raw(),
                    ExecutionSubject::System { .. } | ExecutionSubject::User(_) => 0,
                },
                InvocationCallerIdentity::Peer(identity) => {
                    if identity.subject_kind == shared::kernel_abi::ReceivedSubjectKind::BootRoot {
                        identity.subject_role
                    } else {
                        0
                    }
                }
            }
        };
        let slot = self
            .arena
            .slots
            .iter()
            .position(|slot| matches!(slot, InvocationSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let audit_slot = self
            .arena
            .audit_slots
            .iter()
            .position(|slot| matches!(slot, InvocationAuditSlot::Vacant))
            // Drain releases these capsules without acknowledging the cumulative window.
            // No Invocation or reservation exists yet, so this is recoverable backpressure.
            .ok_or(KernelStatus::WouldBlock)?;
        let charge_owner = delegation
            .map(|(_, (_, context, _))| context.charge_owner)
            .unwrap_or(binding.caller);
        let charge_key = InvocationChargeKey::new(charge_owner, binding.charge_domain)?;
        let charge_plan = self.preflight_charge_reservation(charge_key, binding.policy)?;
        let generation = match self.arena.slots[slot] {
            InvocationSlot::Vacant { next_generation } => next_generation,
            InvocationSlot::Live(_) | InvocationSlot::Retired => unreachable!(),
        };
        let wait_source = self.waits.create_source()?;
        self.commit_charge_reservation(charge_plan);
        if let Some((parent, _)) = delegation {
            self.commit_parent_reservation(parent, binding.policy.reservation);
        }
        let call = CallId {
            slot: slot as u32,
            generation,
        };
        let event = AuditEventId {
            clock_epoch: now.clock_epoch,
            sequence: self.arena.next_audit_event_sequence,
        };
        let window_index = InvocationArena::<INVOCATIONS>::audit_window_index(
            event.sequence,
            self.arena
                .audit_admission
                .expect("admission was preflighted")
                .1,
        );
        debug_assert_eq!(
            self.arena.audit_window[window_index],
            AuditWindowState::Vacant
        );
        self.arena.audit_window[window_index] = AuditWindowState::Pending;
        self.arena.next_audit_event_sequence = next_audit_event_sequence;
        let context = match delegation {
            Some((_, (parent_call, parent_context, limit))) => {
                delegated_context(call, event, parent_call, parent_context, binding, limit)
            }
            None => first_hop_context(
                call,
                AuditTraceId {
                    clock_epoch: event.clock_epoch,
                    sequence: event.sequence,
                },
                binding,
            ),
        };
        self.arena.audit_slots[audit_slot] = InvocationAuditSlot::Reserved(InvocationAuditDraft {
            event,
            context,
            endpoint: binding.endpoint,
            endpoint_epoch: binding.endpoint_epoch,
            binding: binding.audit,
            operation: binding.request.operation,
            operation_units: binding.policy.operation_units,
            request_attachment_count: binding.request.attachment_count,
        });
        self.arena.slots[slot] = InvocationSlot::Live(LiveInvocation {
            generation,
            call,
            context,
            audit_binding: binding.audit,
            audit_slot,
            charge_slot: charge_plan.slot,
            charge_key,
            parent,
            work_root_role,
            delegated_reserved: InvocationBudgetSet::ZERO,
            provider: binding.provider,
            endpoint: binding.endpoint,
            endpoint_epoch: binding.endpoint_epoch,
            deadline: binding.deadline,
            bulk_terminal_disposition: binding.policy.bulk_terminal_disposition,
            request: binding.request,
            wait_source,
            revocation: binding.revocation,
            references: if binding.expects_reply { 2 } else { 1 },
            expects_reply: binding.expects_reply,
            state: InvocationState::Pending,
            result_taken: false,
        });
        Ok(
            ObjectRef::new(HandleType::Invocation, slot as u32, generation)
                .expect("live invocation generation is nonzero"),
        )
    }

    /// Resolve the public call selector to the original live generation. The result
    /// still grants nothing; a typed caller must join its actual BorrowScope/Reply.
    pub(crate) fn object_for_call(&self, call: CallId) -> Result<ObjectRef, KernelStatus> {
        let object = ObjectRef::new(HandleType::Invocation, call.slot, call.generation)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if self.locate(object)?.call != call { return Err(KernelStatus::StalePermit); }
        Ok(object)
    }

    pub fn call_id(&self, object: ObjectRef) -> Result<CallId, KernelStatus> {
        Ok(self.locate(object)?.call)
    }

    pub(crate) fn bulk_terminal_disposition(
        &self,
        object: ObjectRef,
    ) -> Result<BulkTerminalDisposition, KernelStatus> {
        Ok(self.locate(object)?.bulk_terminal_disposition)
    }

    pub fn call_context(&self, object: ObjectRef) -> Result<CallContext, KernelStatus> {
        Ok(self.locate(object)?.context)
    }

    /// Returns the immutable provider/interface provenance of an exact live Invocation.
    ///
    /// This deliberately reads the live object, not the bounded drainable audit capsule. The
    /// latter may be consumed by audit collection while a caller-owned Invocation reference is
    /// still live.
    pub(crate) fn audit_binding(
        &self,
        object: ObjectRef,
    ) -> Result<InvocationAuditBinding, KernelStatus> {
        Ok(self.locate(object)?.audit_binding)
    }

    /// Endpoint enqueue and attachment publication have committed. This is the
    /// sole `Reserved -> Dispatched` audit transition.
    pub(crate) fn publish_dispatched(
        &mut self,
        object: ObjectRef,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        self.preflight_publish_dispatched(object)?;
        self.commit_publish_dispatched(object, now);
        Ok(())
    }

    /// IPC outer transaction 的 audit visibility 只读半段。Reserved draft 必须仍与
    /// exact Invocation/CallId 绑定；成功后同一 arena gate 内只能 commit 或撤销整个
    /// unpublished create。
    pub(crate) fn preflight_publish_dispatched(
        &self,
        object: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let live = *self.locate(object)?;
        match self.arena.audit_slots[live.audit_slot] {
            InvocationAuditSlot::Reserved(draft) if draft.context.call == live.call => Ok(()),
            InvocationAuditSlot::Vacant
            | InvocationAuditSlot::Reserved(_)
            | InvocationAuditSlot::Dispatched(_)
            | InvocationAuditSlot::Terminal(_) => Err(KernelStatus::OperationDenied),
        }
    }

    /// [`Self::preflight_publish_dispatched`] 后的不可失败 audit 发布。
    pub(crate) fn commit_publish_dispatched(&mut self, object: ObjectRef, now: Deadline) {
        let live = *self
            .locate(object)
            .expect("dispatch preflight fixed the Invocation identity");
        let audit = match self.arena.audit_slots[live.audit_slot] {
            InvocationAuditSlot::Reserved(draft) if draft.context.call == live.call => draft,
            InvocationAuditSlot::Vacant
            | InvocationAuditSlot::Reserved(_)
            | InvocationAuditSlot::Dispatched(_)
            | InvocationAuditSlot::Terminal(_) => {
                unreachable!("dispatch preflight fixed the reserved audit capsule")
            }
        };
        self.arena.audit_slots[live.audit_slot] =
            InvocationAuditSlot::Dispatched(ActiveInvocationAudit {
                draft: audit,
                dispatched_at: now,
                received_at: None,
            });
    }

    /// Records the first exact provider delivery. A duplicate Receive cannot
    /// rewrite audit time or provenance.
    pub(crate) fn mark_received(
        &mut self,
        object: ObjectRef,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        let prepared = self.preflight_receive_delivery(object)?;
        self.commit_mark_received(prepared, now);
        Ok(())
    }

    /// Snapshot every immutable request/context fact and the exact dispatched audit capsule for
    /// the one Pending Invocation that a bounded Receive may deliver.
    pub(crate) fn preflight_receive_delivery(
        &self,
        object: ObjectRef,
    ) -> Result<PreparedInvocationDelivery, KernelStatus> {
        let live = *self.locate(object)?;
        if live.state != InvocationState::Pending {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let audit = match self.arena.audit_slots[live.audit_slot] {
            InvocationAuditSlot::Dispatched(audit)
                if audit.draft.context.call == live.call && audit.received_at.is_none() =>
            {
                audit
            }
            InvocationAuditSlot::Vacant
            | InvocationAuditSlot::Reserved(_)
            | InvocationAuditSlot::Dispatched(_)
            | InvocationAuditSlot::Terminal(_) => return Err(KernelStatus::OperationDenied),
        };
        Ok(PreparedInvocationDelivery {
            object,
            live,
            audit,
        })
    }

    /// Infallible delivery marker after the outer Receive transaction has committed its one
    /// joint WaitCore publication. Snapshot drift is an authority violation and fails stop.
    pub(crate) fn commit_mark_received(
        &mut self,
        prepared: PreparedInvocationDelivery,
        now: Deadline,
    ) {
        let mut prepared = prepared;
        self.commit_mark_received_in_place(&mut prepared, now);
    }

    /// In-place delivery marker used by the bounded formal Receive path.  The delivery proof is
    /// retained in its operation-local slot while the audit capsule is updated.
    pub(crate) fn commit_mark_received_in_place(
        &mut self,
        prepared: &mut PreparedInvocationDelivery,
        now: Deadline,
    ) {
        self.assert_receive_delivery_snapshot(&prepared);
        let mut audit = prepared.audit;
        audit.received_at = Some(now);
        self.arena.audit_slots[prepared.live.audit_slot] = InvocationAuditSlot::Dispatched(audit);
    }

    pub(crate) fn revalidate_receive_delivery_snapshot(
        &self,
        prepared: &PreparedInvocationDelivery,
    ) -> Result<(), KernelStatus> {
        let live = *self
            .locate(prepared.object)
            .map_err(|_| KernelStatus::StalePermit)?;
        if live != prepared.live {
            return Err(KernelStatus::StalePermit);
        }
        match self.arena.audit_slots[live.audit_slot] {
            InvocationAuditSlot::Dispatched(audit) if audit == prepared.audit => Ok(()),
            InvocationAuditSlot::Vacant
            | InvocationAuditSlot::Reserved(_)
            | InvocationAuditSlot::Dispatched(_)
            | InvocationAuditSlot::Terminal(_) => Err(KernelStatus::StalePermit),
        }
    }

    pub(crate) fn assert_receive_delivery_snapshot(&self, prepared: &PreparedInvocationDelivery) {
        self.revalidate_receive_delivery_snapshot(prepared)
            .expect("prepared Receive delivery snapshot must remain exact");
    }

    /// Fix the oldest completed trace without exposing or consuming it. Earlier active calls do
    /// not block a later terminal record from being selected.
    pub(crate) fn prepare_terminal_audit_drain(
        &self,
    ) -> Result<PreparedTerminalAuditDrain, KernelStatus> {
        let mut output = MaybeUninit::uninit();
        // SAFETY: success initializes every field; failure leaves the output unobserved.
        unsafe { self.prepare_terminal_audit_drain_into(output.as_mut_ptr())? };
        // SAFETY: the successful prepare above initialized the complete token.
        Ok(unsafe { output.assume_init() })
    }

    /// Direct-output form for a later copyout outer gate's final scratch slot. This method has
    /// no arena effect; the formal consumer must still prove its complete RV64 stack bound.
    pub(crate) unsafe fn prepare_terminal_audit_drain_into(
        &self,
        output: *mut PreparedTerminalAuditDrain,
    ) -> Result<(), KernelStatus> {
        let slot = self
            .arena
            .audit_slots
            .iter()
            .enumerate()
            .filter_map(|(slot, state)| match state {
                InvocationAuditSlot::Terminal(record) => Some((slot, record.event.sequence)),
                InvocationAuditSlot::Vacant
                | InvocationAuditSlot::Reserved(_)
                | InvocationAuditSlot::Dispatched(_) => None,
            })
            .min_by_key(|(_, sequence)| *sequence)
            .map(|(slot, _)| slot)
            .ok_or(KernelStatus::WouldBlock)?;
        let InvocationAuditSlot::Terminal(record) = self.arena.audit_slots[slot] else {
            unreachable!()
        };
        let (_, _, audit_source) = self
            .arena
            .audit_admission
            .ok_or(KernelStatus::AuditUnavailable)?;
        let (source_sequence, source_readiness) = self.waits.source_snapshot(audit_source)?;
        if source_readiness != AUDIT_RECORD_READABLE {
            return Err(KernelStatus::StalePermit);
        }
        let has_other_terminal = self
            .arena
            .audit_slots
            .iter()
            .enumerate()
            .any(|(index, state)| {
                index != slot && matches!(state, InvocationAuditSlot::Terminal(_))
            });
        // SAFETY: the caller supplied writable storage for one token. Every field is initialized
        // exactly once and the pointer is not read by this method.
        unsafe {
            core::ptr::addr_of_mut!((*output).slot).write(slot);
            core::ptr::addr_of_mut!((*output).record).write(record);
            core::ptr::addr_of_mut!((*output).audit_source).write(audit_source);
            core::ptr::addr_of_mut!((*output).source_sequence).write(source_sequence);
            core::ptr::addr_of_mut!((*output).source_readiness).write(source_readiness);
            core::ptr::addr_of_mut!((*output).has_other_terminal).write(has_other_terminal);
        }
        Ok(())
    }

    /// Revalidate the complete source snapshot after an outer gate has prepared copyout and its
    /// joint resources, but before the first delivery effect. Slot reuse and record drift are
    /// stale prepared facts.
    pub(crate) fn revalidate_terminal_audit_drain(
        &self,
        prepared: &PreparedTerminalAuditDrain,
    ) -> Result<(), KernelStatus> {
        let exact_record = matches!(
            self.arena.audit_slots.get(prepared.slot),
            Some(InvocationAuditSlot::Terminal(record)) if *record == prepared.record
        );
        let has_other_terminal = self
            .arena
            .audit_slots
            .iter()
            .enumerate()
            .any(|(index, state)| {
                index != prepared.slot && matches!(state, InvocationAuditSlot::Terminal(_))
            });
        if exact_record
            && has_other_terminal == prepared.has_other_terminal
            && self
                .waits
                .source_snapshot(prepared.audit_source)
                .map_err(|_| KernelStatus::StalePermit)?
                == (prepared.source_sequence, prepared.source_readiness)
            && prepared.source_readiness == AUDIT_RECORD_READABLE
        {
            Ok(())
        } else {
            Err(KernelStatus::StalePermit)
        }
    }

    /// Consume only the exact slot fixed by prepare. The outer authority gate must call this
    /// immediately after successful revalidation, once copyout can no longer fail.
    pub(crate) fn commit_terminal_audit_drain(
        &mut self,
        prepared: PreparedTerminalAuditDrain,
    ) -> InvocationAuditRecord {
        self.revalidate_terminal_audit_drain(&prepared)
            .expect("terminal audit drain source must remain exact after revalidation");
        let (_, capacity, _) = self.arena.audit_admission.expect("Audit source is active");
        let window_index = InvocationArena::<INVOCATIONS>::audit_window_index(
            prepared.record.event.sequence,
            capacity,
        );
        assert_eq!(
            self.arena.audit_window[window_index],
            AuditWindowState::TerminalUndelivered
        );
        self.arena.audit_window[window_index] = AuditWindowState::Delivered;
        self.arena.audit_slots[prepared.slot] = InvocationAuditSlot::Vacant;
        if !prepared.has_other_terminal {
            self.waits
                .consume_readiness_exact(
                    prepared.audit_source,
                    prepared.source_sequence,
                    AUDIT_RECORD_READABLE,
                )
                .expect("last audit drain must consume the exact readable source");
        }
        prepared.record
    }

    /// Internal/test convenience wrapper. Production copyout must retain the prepared token until
    /// the destination record is complete and only then commit it.
    pub fn take_terminal_audit(&mut self) -> Result<InvocationAuditRecord, KernelStatus> {
        let prepared = self.prepare_terminal_audit_drain()?;
        self.revalidate_terminal_audit_drain(&prepared)?;
        Ok(self.commit_terminal_audit_drain(prepared))
    }

    fn audit_checkpoint_capacity(&self, generation: BootGenerationId) -> Result<u64, KernelStatus> {
        match self.arena.audit_admission {
            Some((found, capacity, _)) if found == generation => Ok(capacity),
            Some(_) => Err(KernelStatus::StaleHandle),
            None => Err(KernelStatus::AuditUnavailable),
        }
    }

    /// Called after the original last required ReportNodeReady Reply has committed. No new
    /// Invocation is created here, so its own Terminal can never become a checkpoint hole.
    pub(crate) fn update_boot_checkpoint(&mut self, generation: BootGenerationId, ready: bool)
        -> Result<[u64; 3], KernelStatus> {
        self.audit_checkpoint_capacity(generation)?;
        if ready && self.arena.boot_checkpoint.is_none() {
            let cut = self.arena.next_audit_event_sequence - 1;
            if cut == 0 { return Err(KernelStatus::WrongState); }
            self.arena.boot_checkpoint = Some(cut);
        }
        self.arena.boot_services_ready = ready;
        self.read_boot_checkpoint(generation)
    }

    pub(crate) fn read_boot_checkpoint(&self, generation: BootGenerationId)
        -> Result<[u64; 3], KernelStatus> {
        self.audit_checkpoint_capacity(generation)?;
        Ok([self.arena.boot_checkpoint.unwrap_or(0), self.arena.acknowledged_audit_cut,
            u64::from(self.arena.boot_services_ready)])
    }

    /// Observe the creation-order prefix whose records have all moved to Audit (or whose
    /// invocations were withdrawn before dispatch). A later delivered event cannot skip a hole.
    pub(crate) fn read_audit_progress(
        &self,
        generation: BootGenerationId,
    ) -> Result<(AuditPrefix, u64), KernelStatus> {
        let capacity = self.audit_checkpoint_capacity(generation)?;
        let mut prefix = AuditPrefix {
            cut: self.arena.acknowledged_audit_cut,
            delivered: 0,
            withdrawn: 0,
        };
        for sequence in (prefix.cut + 1)..self.arena.next_audit_event_sequence {
            let state = self.arena.audit_window
                [InvocationArena::<INVOCATIONS>::audit_window_index(sequence, capacity)];
            match state {
                AuditWindowState::Delivered => prefix.delivered += 1,
                AuditWindowState::Withdrawn => prefix.withdrawn += 1,
                AuditWindowState::Pending | AuditWindowState::TerminalUndelivered => break,
                AuditWindowState::Vacant => return Err(KernelStatus::AuditUnavailable),
            }
            prefix.cut = sequence;
        }
        Ok((
            prefix,
            self.arena
                .sealed_audit_prefix
                .map_or(0, |sealed| sealed.cut),
        ))
    }

    /// Fix one unique in-flight cut. The caller must persist that exact prefix before ack.
    pub(crate) fn seal_audit_prefix(
        &mut self,
        generation: BootGenerationId,
        cut: u64,
    ) -> Result<AuditPrefix, KernelStatus> {
        let capacity = self.audit_checkpoint_capacity(generation)?;
        if let Some(sealed) = self.arena.sealed_audit_prefix {
            return if sealed.cut == cut {
                Ok(sealed)
            } else {
                Err(KernelStatus::OperationDenied)
            };
        }
        if cut <= self.arena.acknowledged_audit_cut || cut >= self.arena.next_audit_event_sequence {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut prefix = AuditPrefix {
            cut,
            delivered: 0,
            withdrawn: 0,
        };
        for sequence in (self.arena.acknowledged_audit_cut + 1)..=cut {
            match self.arena.audit_window
                [InvocationArena::<INVOCATIONS>::audit_window_index(sequence, capacity)]
            {
                AuditWindowState::Delivered => prefix.delivered += 1,
                AuditWindowState::Withdrawn => prefix.withdrawn += 1,
                AuditWindowState::Pending | AuditWindowState::TerminalUndelivered => {
                    return Err(KernelStatus::WrongState)
                }
                AuditWindowState::Vacant => return Err(KernelStatus::AuditUnavailable),
            }
        }
        self.arena.sealed_audit_prefix = Some(prefix);
        Ok(prefix)
    }

    /// Exact, idempotent acknowledgement returns capacity only for the persisted cut. A stale
    /// or future cut cannot clear a later event occupying the same bounded ring position.
    pub(crate) fn acknowledge_audit_prefix(
        &mut self,
        generation: BootGenerationId,
        cut: u64,
    ) -> Result<AuditPrefix, KernelStatus> {
        let capacity = self.audit_checkpoint_capacity(generation)?;
        if let Some(last) = self.arena.last_acknowledged_audit_prefix {
            if last.cut == cut {
                return Ok(last);
            }
        }
        let sealed = self
            .arena
            .sealed_audit_prefix
            .ok_or(KernelStatus::WrongState)?;
        if sealed.cut != cut {
            return Err(KernelStatus::InvalidDescriptor);
        }
        for sequence in (self.arena.acknowledged_audit_cut + 1)..=cut {
            let index = InvocationArena::<INVOCATIONS>::audit_window_index(sequence, capacity);
            if !matches!(
                self.arena.audit_window[index],
                AuditWindowState::Delivered | AuditWindowState::Withdrawn
            ) {
                return Err(KernelStatus::AuditUnavailable);
            }
        }
        for sequence in (self.arena.acknowledged_audit_cut + 1)..=cut {
            let index = InvocationArena::<INVOCATIONS>::audit_window_index(sequence, capacity);
            self.arena.audit_window[index] = AuditWindowState::Vacant;
        }
        self.arena.acknowledged_audit_cut = cut;
        self.arena.sealed_audit_prefix = None;
        self.arena.last_acknowledged_audit_prefix = Some(sealed);
        Ok(sealed)
    }

    pub fn audit_occupancy(&self) -> usize {
        self.arena
            .audit_slots
            .iter()
            .filter(|slot| !matches!(slot, InvocationAuditSlot::Vacant))
            .count()
    }

    pub fn request(&self, object: ObjectRef) -> Result<InvocationRequest, KernelStatus> {
        Ok(self.locate(object)?.request)
    }

    /// Read-only B3 request projection from the original exact Pending Invocation. This does not
    /// publish a channel request, approve an export, copy a Buffer, or change its custody. The
    /// enclosing channel commit must authenticate `binding`, preflight the actual Ordinary RW
    /// Borrow and copy under the same object gate, and retain this Invocation until terminal.
    /// In particular, the returned source offset never becomes a receiver-local Buffer offset.
    pub fn local_workspace_request_snapshot<'copy>(
        &self,
        object: ObjectRef,
        binding: shared::local_workspace_channel::RequestBinding,
        input: &'copy [u8],
    ) -> Result<(shared::local_workspace_channel::Request<'copy>, u64), KernelStatus> {
        use shared::local_workspace_channel::{normalize_request_words, Request};
        let live = self.locate(object)?;
        if live.state != InvocationState::Pending
            || !live.expects_reply
            || live.context.delegation.depth != 0
            || live.context.origin != live.context.current_sender
            || live.context.origin != live.context.charge_owner
        {
            return Err(KernelStatus::OperationDenied);
        }
        if !live.request.is_well_formed()
            || live.request.descriptor_word_count as usize
                > shared::local_workspace_channel::MAX_DESCRIPTOR_WORDS
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut descriptor_words = [0; shared::local_workspace_channel::MAX_DESCRIPTOR_WORDS];
        descriptor_words.copy_from_slice(
            &live.request.descriptor_words[..shared::local_workspace_channel::MAX_DESCRIPTOR_WORDS],
        );
        let (copy, source_offset) = normalize_request_words(
            live.audit_binding.interface_id,
            live.request.expected_interface_revision,
            live.request.operation,
            live.request.inline_count,
            live.request.descriptor_word_count,
            live.request.attachment_count,
            &mut descriptor_words,
        )
        .map_err(|_| KernelStatus::InvalidDescriptor)?;
        let context = live.context;
        let request = Request {
            binding,
            interface_id: live.audit_binding.interface_id,
            interface_revision: live.request.expected_interface_revision,
            operation: live.request.operation,
            call_slot: live.call.slot,
            call_generation: live.call.generation,
            audit_trace_epoch: context.audit_trace.clock_epoch,
            audit_trace_sequence: context.audit_trace.sequence,
            deadline: shared::kernel_abi::AbsoluteDeadline::new(
                context.deadline.ticks,
                context.deadline.clock_epoch,
            ),
            origin: context.origin.received_identity()?,
            caller_source: context.peer_source,
            invocation_grant: context.invocation_grant.bytes(),
            budget: [
                context.budget.cpu_ticks,
                context.budget.resident_pages,
                context.budget.io_bytes,
                context.budget.io_queue_entries,
            ],
            inline_count: live.request.inline_count,
            descriptor_word_count: live.request.descriptor_word_count,
            inline_words: live.request.inline,
            descriptor_words,
            copy,
            input,
        };
        if matches!(copy, shared::local_workspace_channel::BorrowCopy::Input { .. })
            && input.is_empty()
        {
            request.validate_metadata()
        } else {
            request.validate()
        }
        .map_err(|_| KernelStatus::InvalidDescriptor)?;
        Ok((request, source_offset))
    }

    pub fn reply_binding(&self, object: ObjectRef) -> Result<InvocationReplyBinding, KernelStatus> {
        let live = self.locate(object)?;
        if matches!(
            live.audit_binding.provider_identity,
            InvocationProviderIdentity::Peer(_)
        ) {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(InvocationReplyBinding {
            call: live.call,
            caller: live.context.current_sender.local_process(),
            authority: ReplyAuthority {
                provider: live.provider,
                endpoint: live.endpoint,
                endpoint_epoch: live.endpoint_epoch,
            },
            deadline: live.deadline,
        })
    }

    /// The protected source terminal uses the original imported Endpoint, never a local Reply.
    pub(crate) fn peer_reply_authority(
        &self,
        object: ObjectRef,
    ) -> Result<ReplyAuthority, KernelStatus> {
        let live = self.locate(object)?;
        if !matches!(live.audit_binding.provider_identity, InvocationProviderIdentity::Peer(_))
            || live.provider != live.endpoint
        {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(ReplyAuthority {
            provider: live.provider,
            endpoint: live.endpoint,
            endpoint_epoch: live.endpoint_epoch,
        })
    }

    pub fn reference_count(&self, object: ObjectRef) -> Result<u32, KernelStatus> {
        Ok(self.locate(object)?.references)
    }

    pub fn is_pending(&self, object: ObjectRef) -> Result<bool, KernelStatus> {
        Ok(self.locate(object)?.state == InvocationState::Pending)
    }

    pub(crate) fn expects_reply(&self, object: ObjectRef) -> Result<bool, KernelStatus> {
        Ok(self.locate(object)?.expects_reply)
    }

    pub fn result(&self, object: ObjectRef) -> Result<InvocationResult, KernelStatus> {
        match self.locate(object)?.state {
            InvocationState::Pending => Err(KernelStatus::WouldBlock),
            InvocationState::Terminal(result) => Ok(result),
        }
    }

    pub(crate) fn result_is_available(&self, object: ObjectRef) -> Result<bool, KernelStatus> {
        let live = self.locate(object)?;
        match live.state {
            InvocationState::Pending => Err(KernelStatus::WouldBlock),
            InvocationState::Terminal(_) => Ok(!live.result_taken),
        }
    }

    /// Composite TakeResult/abandon 在完成 caller table delivery/cleanup 的同一 gate
    /// 内调用。它只推进 object-level 消费位，不修改 terminal fact。
    pub(crate) fn commit_result_taken(
        &mut self,
        object: ObjectRef,
    ) -> Result<InvocationResult, KernelStatus> {
        let live = *self.locate(object)?;
        let result = match live.state {
            InvocationState::Pending => return Err(KernelStatus::WouldBlock),
            InvocationState::Terminal(_) if live.result_taken => {
                return Err(KernelStatus::AlreadyCompleted)
            }
            InvocationState::Terminal(result) => result,
        };
        let mut consumed = live;
        consumed.result_taken = true;
        self.arena.slots[object.slot as usize] = InvocationSlot::Live(consumed);
        Ok(result)
    }

    /// Reply 必须同时证明 exact provider Process、Endpoint generation 与 Endpoint
    /// epoch；CallId/ObjectRef 猜中任何一个整数都不足以伪造回复。
    pub(crate) fn reply(
        &mut self,
        object: ObjectRef,
        authority: ReplyAuthority,
        now: Deadline,
        provider_status: u32,
        inline: [u64; 2],
        attachment_count: u8,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        let prepared = self.prepare_reply(
            object,
            authority,
            now,
            provider_status,
            inline,
            attachment_count,
        )?;
        Ok(self.commit_terminal(prepared))
    }

    /// Reply half of the split terminal transaction. It authenticates the exact provider route,
    /// decides provider-vs-deadline outcome, and proves audit/charge/wait publication capacity
    /// without changing Invocation or WaitCore state.
    pub(crate) fn prepare_reply(
        &self,
        object: ObjectRef,
        authority: ReplyAuthority,
        now: Deadline,
        provider_status: u32,
        inline: [u64; 2],
        attachment_count: u8,
    ) -> Result<PreparedInvocationTerminal, KernelStatus> {
        let live = *self.locate(object)?;
        if !live.expects_reply
            || live.provider != authority.provider
            || live.endpoint != authority.endpoint
            || live.endpoint_epoch != authority.endpoint_epoch
        {
            return Err(KernelStatus::OperationDenied);
        }
        let deadline_result = deadline_result(live.deadline, now);
        let result = deadline_result.unwrap_or_else(|| {
            InvocationResult::provider(provider_status, inline, attachment_count)
        });
        let cause = if deadline_result.is_some() {
            InvocationTerminalCause::Deadline
        } else {
            InvocationTerminalCause::ProviderReply
        };
        self.prepare_terminal(object, result, now, cause)
    }

    /// 权限检查在 HandleTable dispatcher 完成；这里提交 exact Invocation generation
    /// 的唯一 terminal transition；已到期时按 Deadline 仲裁。
    pub(crate) fn cancel(
        &mut self,
        object: ObjectRef,
        now: Deadline,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        let prepared = self.prepare_cancel(object, now)?;
        Ok(self.commit_terminal(prepared))
    }

    pub(crate) fn prepare_cancel(
        &self,
        object: ObjectRef,
        now: Deadline,
    ) -> Result<PreparedInvocationTerminal, KernelStatus> {
        let deadline_result = deadline_result(self.locate(object)?.deadline, now);
        let result =
            deadline_result.unwrap_or_else(|| InvocationResult::transport(KernelStatus::Cancelled));
        let cause = if deadline_result.is_some() {
            InvocationTerminalCause::Deadline
        } else {
            InvocationTerminalCause::Cancel
        };
        self.prepare_terminal(object, result, now, cause)
    }

    /// Send 被 exact provider Receive 领取后，入队对象在同一 gate 内进入 Success
    /// terminal。这不是 provider 业务回复，也不接受 payload；Invoke 对象拒绝这条路径。
    pub(crate) fn complete_one_way(
        &mut self,
        object: ObjectRef,
        now: Deadline,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        let live = *self.locate(object)?;
        if live.expects_reply {
            return Err(KernelStatus::OperationDenied);
        }
        self.terminal(
            object,
            InvocationResult::transport(KernelStatus::Success),
            now,
            InvocationTerminalCause::OneWay,
        )
    }

    /// Composite Receive 在 request attachment 已撤销/死亡、因此永远不能交付时使用。
    /// status 是 kernel-observed transport failure，不接受 provider payload。
    pub(crate) fn fail_transport(
        &mut self,
        object: ObjectRef,
        status: KernelStatus,
        now: Deadline,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        let prepared = self.prepare_transport_failure(object, status, now)?;
        Ok(self.commit_terminal(prepared))
    }

    /// Effect-free transport terminal used by Receive/lifecycle composites that must first
    /// return request custody and close an optional bulk mapping.
    pub(crate) fn prepare_transport_failure(
        &self,
        object: ObjectRef,
        status: KernelStatus,
        now: Deadline,
    ) -> Result<PreparedInvocationTerminal, KernelStatus> {
        if matches!(
            status,
            KernelStatus::Success | KernelStatus::WouldBlock | KernelStatus::AlreadyCompleted
        ) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        self.prepare_terminal(
            object,
            InvocationResult::transport(status),
            now,
            InvocationTerminalCause::TransportFailure,
        )
    }

    /// provider Process 死亡事实由 D90/lifecycle authority 送入。所有匹配的 Pending
    /// invocation 在同一 gate 内各终结一次；重复死亡通知不改写既有结果。
    pub(crate) fn provider_died(
        &mut self,
        provider: ObjectRef,
        now: Deadline,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        self.preflight_provider_died(provider)?;
        Ok(self.commit_provider_died(provider, now))
    }

    /// Provider death may touch every invocation owned by one Process. The outer IPC composite
    /// calls this before invalidating even the first Endpoint, so an inconsistent audit, charge or
    /// WaitSource cannot strand queue references in an already-dead Endpoint.
    pub(crate) fn preflight_provider_died(&self, provider: ObjectRef) -> Result<(), KernelStatus> {
        validate_typed_ref(provider, HandleType::Process)?;
        for slot in 0..INVOCATIONS {
            let object = match self.arena.slots[slot] {
                InvocationSlot::Live(live)
                    if live.provider == provider && live.state == InvocationState::Pending =>
                {
                    ObjectRef::new(HandleType::Invocation, slot as u32, live.generation)
                        .expect("live invocation generation is nonzero")
                }
                InvocationSlot::Vacant { .. }
                | InvocationSlot::Live(_)
                | InvocationSlot::Retired => continue,
            };
            self.preflight_terminal(
                object,
                InvocationResult::transport(KernelStatus::ProviderDead),
            )?;
        }
        Ok(())
    }

    /// Effect-free terminal plan for one exact provider-owned Invocation. D90 uses this narrow
    /// form because bulk mapping terminal cleanup may have to progress one Invocation at a time while the
    /// provider Endpoint set is already closed to new work.
    pub(crate) fn prepare_provider_dead(
        &self,
        object: ObjectRef,
        provider: ObjectRef,
        now: Deadline,
    ) -> Result<PreparedInvocationTerminal, KernelStatus> {
        validate_typed_ref(provider, HandleType::Process)?;
        let live = *self.locate(object)?;
        if live.provider != provider {
            return Err(KernelStatus::OperationDenied);
        }
        if live.state != InvocationState::Pending {
            return Err(KernelStatus::AlreadyCompleted);
        }
        self.prepare_terminal(
            object,
            InvocationResult::transport(KernelStatus::ProviderDead),
            now,
            InvocationTerminalCause::ProviderDeath,
        )
    }

    pub(crate) fn next_pending_provider_invocation(
        &self,
        provider: ObjectRef,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        validate_typed_ref(provider, HandleType::Process)?;
        for (slot, state) in self.arena.slots.iter().enumerate() {
            let InvocationSlot::Live(live) = state else {
                continue;
            };
            if live.provider != provider || live.state != InvocationState::Pending {
                continue;
            }
            return Ok(ObjectRef::new(
                HandleType::Invocation,
                slot as u32,
                live.generation,
            ));
        }
        Ok(None)
    }

    pub(crate) fn commit_provider_died(
        &mut self,
        provider: ObjectRef,
        now: Deadline,
    ) -> WakeBatch<THREADS> {
        let mut wakes = WakeBatch::new();
        for slot in 0..INVOCATIONS {
            let object = match self.arena.slots[slot] {
                InvocationSlot::Live(live)
                    if live.provider == provider && live.state == InvocationState::Pending =>
                {
                    ObjectRef::new(HandleType::Invocation, slot as u32, live.generation)
                        .expect("live invocation generation is nonzero")
                }
                InvocationSlot::Vacant { .. }
                | InvocationSlot::Live(_)
                | InvocationSlot::Retired => continue,
            };
            wakes.extend(
                self.terminal(
                    object,
                    InvocationResult::transport(KernelStatus::ProviderDead),
                    now,
                    InvocationTerminalCause::ProviderDeath,
                )
                .expect("provider-death preflight fixed every pending invocation"),
            );
        }
        wakes
    }

    /// Retained caller rows are obligations even after their terminal result is known.
    pub(crate) fn has_caller_invocations(&self, caller: ObjectRef) -> Result<bool, KernelStatus> {
        validate_typed_ref(caller, HandleType::Process)?;
        Ok(self.arena.slots.iter().any(|slot| matches!(slot,
            InvocationSlot::Live(live) if live.context.current_sender.local_process() == Some(caller))))
    }

    /// Composite lifecycle gate 在 terminal 前取得 exact generations，用来同步清理
    /// provider HandleTable 中的 request reservations/BorrowScope。
    pub(crate) fn provider_invocations(
        &self,
        provider: ObjectRef,
    ) -> Result<([Option<ObjectRef>; INVOCATIONS], usize), KernelStatus> {
        validate_typed_ref(provider, HandleType::Process)?;
        let mut objects = [None; INVOCATIONS];
        let mut count = 0;
        for (slot, state) in self.arena.slots.iter().enumerate() {
            let InvocationSlot::Live(live) = state else {
                continue;
            };
            if live.provider != provider {
                continue;
            }
            objects[count] = ObjectRef::new(HandleType::Invocation, slot as u32, live.generation);
            count += 1;
        }
        Ok((objects, count))
    }

    /// 只终结一个 exact Invocation；未到期保持无副作用并返回 WouldBlock。
    pub(crate) fn expire_if_due(
        &mut self,
        object: ObjectRef,
        now: Deadline,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        let prepared = self.prepare_expire_if_due(object, now)?;
        Ok(self.commit_terminal(prepared))
    }

    pub(crate) fn prepare_expire_if_due(
        &self,
        object: ObjectRef,
        now: Deadline,
    ) -> Result<PreparedInvocationTerminal, KernelStatus> {
        let live = *self.locate(object)?;
        if live.state != InvocationState::Pending {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let result = deadline_result(live.deadline, now).ok_or(KernelStatus::WouldBlock)?;
        self.prepare_terminal(object, result, now, InvocationTerminalCause::Deadline)
    }

    pub fn next_deadline(&self) -> Result<Option<Deadline>, KernelStatus> {
        let mut earliest: Option<Deadline> = None;
        for slot in &self.arena.slots {
            let InvocationSlot::Live(live) = slot else {
                continue;
            };
            if live.state != InvocationState::Pending {
                continue;
            }
            earliest = match earliest {
                None => Some(live.deadline),
                Some(found) if found.clock_epoch != live.deadline.clock_epoch => {
                    return Err(KernelStatus::ClockEpochMismatch)
                }
                Some(found) if live.deadline.ticks < found.ticks => Some(live.deadline),
                Some(found) => Some(found),
            };
        }
        Ok(earliest)
    }

    fn terminal(
        &mut self,
        object: ObjectRef,
        result: InvocationResult,
        now: Deadline,
        cause: InvocationTerminalCause,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        let prepared = self.prepare_terminal(object, result, now, cause)?;
        Ok(self.commit_terminal(prepared))
    }

    fn prepare_terminal(
        &self,
        object: ObjectRef,
        result: InvocationResult,
        now: Deadline,
        cause: InvocationTerminalCause,
    ) -> Result<PreparedInvocationTerminal, KernelStatus> {
        self.preflight_terminal(object, result)?;
        let live = *self.locate(object)?;
        let audit = match self.arena.audit_slots[live.audit_slot] {
            InvocationAuditSlot::Dispatched(audit) if audit.draft.context.call == live.call => {
                audit
            }
            InvocationAuditSlot::Vacant
            | InvocationAuditSlot::Reserved(_)
            | InvocationAuditSlot::Dispatched(_)
            | InvocationAuditSlot::Terminal(_) => unreachable!("terminal preflight fixed audit"),
        };
        let charge = self.arena.charge_slots[live.charge_slot];
        let parent_slot = live
            .parent
            .and_then(|parent| self.arena.slots.get(parent.slot as usize).copied());
        let (source_sequence, source_readiness) = self.waits.source_snapshot(live.wait_source)?;
        let (_, _, audit_wait_source) = self
            .arena
            .audit_admission
            .ok_or(KernelStatus::AuditUnavailable)?;
        let (audit_source_sequence, audit_source_readiness) =
            self.waits.source_snapshot(audit_wait_source)?;
        let has_terminal_audit = self
            .arena
            .audit_slots
            .iter()
            .any(|slot| matches!(slot, InvocationAuditSlot::Terminal(_)));
        if audit_source_readiness
            != if has_terminal_audit {
                AUDIT_RECORD_READABLE
            } else {
                0
            }
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(PreparedInvocationTerminal {
            object,
            call: live.call,
            result,
            now,
            cause,
            wait_source: live.wait_source,
            source_sequence,
            source_readiness,
            audit_wait_source,
            audit_source_sequence,
            audit_source_readiness,
            live,
            audit,
            charge,
            parent_slot,
        })
    }

    /// Read-only readiness half for an exact pending terminal. This is deliberately separate
    /// from `PreparedInvocationTerminal` so the terminal token remains independent of the wait
    /// arena's event capacity while the outer IPC gate can validate future publication first.
    pub(crate) fn preflight_terminal_readiness(
        &self,
        prepared: &PreparedInvocationTerminal,
    ) -> Result<PreparedInvocationTerminalReadiness<THREADS>, KernelStatus> {
        let mut output = core::mem::MaybeUninit::uninit();
        unsafe {
            self.preflight_terminal_readiness_into(prepared, output.as_mut_ptr())?;
            Ok(output.assume_init())
        }
    }

    pub(crate) unsafe fn preflight_terminal_readiness_into(
        &self,
        prepared: &PreparedInvocationTerminal,
        output: *mut PreparedInvocationTerminalReadiness<THREADS>,
    ) -> Result<(), KernelStatus> {
        self.preflight_terminal(prepared.object, prepared.result)?;
        let live = *self.locate(prepared.object)?;
        if live.wait_source != prepared.wait_source
            || self.waits.source_snapshot(live.wait_source)?
                != (prepared.source_sequence, prepared.source_readiness)
        {
            return Err(KernelStatus::StalePermit);
        }
        core::ptr::addr_of_mut!((*output).invocation).write(prepared.object);
        core::ptr::addr_of_mut!((*output).wait_source).write(live.wait_source);
        let events = [
            (live.wait_source, INVOCATION_TERMINAL, false),
            (prepared.audit_wait_source, AUDIT_RECORD_READABLE, false),
        ];
        let event_count = if prepared.audit_source_readiness == 0 {
            2
        } else {
            1
        };
        self.waits.preflight_publish_readiness_batch_into(
            &events[..event_count],
            core::ptr::addr_of_mut!((*output).readiness),
        )
    }

    /// Fail-stop read-only fence for an outer multi-source transaction. It repeats every
    /// terminal precondition, including accounting/parent/source capacity, and binds the exact
    /// Pending/call/source snapshot before the outer transaction performs its first WaitCore
    /// mutation.
    pub(crate) fn assert_terminal_snapshot_before_joint(
        &self,
        prepared: &PreparedInvocationTerminal,
    ) {
        self.revalidate_terminal_snapshot_before_joint(prepared)
            .expect("prepared Invocation terminal snapshot must remain exact");
    }

    pub(crate) fn revalidate_terminal_snapshot_before_joint(
        &self,
        prepared: &PreparedInvocationTerminal,
    ) -> Result<(), KernelStatus> {
        self.preflight_terminal(prepared.object, prepared.result)
            .map_err(|_| KernelStatus::StalePermit)?;
        let live = *self
            .locate(prepared.object)
            .map_err(|_| KernelStatus::StalePermit)?;
        if live != prepared.live
            || self.arena.charge_slots[live.charge_slot] != prepared.charge
            || live
                .parent
                .and_then(|parent| self.arena.slots.get(parent.slot as usize).copied())
                != prepared.parent_slot
        {
            return Err(KernelStatus::StalePermit);
        }
        let InvocationAuditSlot::Dispatched(audit) = self.arena.audit_slots[live.audit_slot] else {
            return Err(KernelStatus::StalePermit);
        };
        if audit != prepared.audit || live.audit_binding != audit.draft.binding {
            return Err(KernelStatus::StalePermit);
        }
        if self
            .waits
            .source_snapshot(prepared.wait_source)
            .map_err(|_| KernelStatus::StalePermit)?
            != (prepared.source_sequence, prepared.source_readiness)
        {
            return Err(KernelStatus::StalePermit);
        }
        if self
            .waits
            .source_snapshot(prepared.audit_wait_source)
            .map_err(|_| KernelStatus::StalePermit)?
            != (
                prepared.audit_source_sequence,
                prepared.audit_source_readiness,
            )
            || self
                .arena
                .audit_slots
                .iter()
                .any(|slot| matches!(slot, InvocationAuditSlot::Terminal(_)))
                != (prepared.audit_source_readiness == AUDIT_RECORD_READABLE)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Bounded Receive only wins Deadline terminals. Bind the authority-minted cause, result and
    /// clock observation to the exact live deadline before the outer joint publication begins.
    pub(crate) fn assert_receive_deadline_terminal_snapshot_before_joint(
        &self,
        prepared: &PreparedInvocationTerminal,
        now: Deadline,
    ) {
        self.revalidate_receive_deadline_terminal_snapshot_before_joint(prepared, now)
            .expect("prepared Receive deadline terminal snapshot must remain exact");
    }

    pub(crate) fn revalidate_receive_deadline_terminal_snapshot_before_joint(
        &self,
        prepared: &PreparedInvocationTerminal,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        self.revalidate_terminal_snapshot_before_joint(prepared)?;
        if prepared.cause != InvocationTerminalCause::Deadline
            || prepared.now != now
            || deadline_result(prepared.live.deadline, now) != Some(prepared.result)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Bind a prepared transport failure to its exact kernel-observed status and clock sample.
    pub(crate) fn revalidate_transport_failure_terminal_snapshot_before_joint(
        &self,
        prepared: &PreparedInvocationTerminal,
        status: KernelStatus,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        self.revalidate_terminal_snapshot_before_joint(prepared)?;
        if matches!(
            status,
            KernelStatus::Success | KernelStatus::WouldBlock | KernelStatus::AlreadyCompleted
        ) || prepared.cause != InvocationTerminalCause::TransportFailure
            || prepared.now != now
            || prepared.result != InvocationResult::transport(status)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Infallible half of the split terminal transaction. The caller must keep InvocationArena,
    /// WaitCore and every outer resource authority inside one non-interleaved runtime gate between
    /// prepare and commit.
    pub(crate) fn commit_terminal(
        &mut self,
        prepared: PreparedInvocationTerminal,
    ) -> WakeBatch<THREADS> {
        let readiness = self
            .preflight_terminal_readiness(&prepared)
            .expect("prepared Invocation terminal readiness must remain committable");
        self.commit_terminal_with_readiness(prepared, readiness)
    }

    /// Infallible terminal commit after the exact future readiness publication was preflighted.
    /// The audit, charge, parent, source, and invocation identities are asserted before the
    /// first WaitCore mutation; the remaining tail cannot return a recoverable error.
    pub(crate) fn commit_terminal_with_readiness(
        &mut self,
        prepared: PreparedInvocationTerminal,
        readiness: PreparedInvocationTerminalReadiness<THREADS>,
    ) -> WakeBatch<THREADS> {
        let (wakes, destroy_slot) =
            self.commit_terminal_with_readiness_keep_source(prepared, readiness);
        if let Some(slot) = destroy_slot {
            self.destroy_zero_ref_expect_empty(slot);
        }
        wakes
    }

    /// Joint readiness plus Invocation/audit/accounting. Zero-ref source teardown is returned
    /// so `destroy_source` can run as a sibling of the live Reply/Receive commit frame.
    #[inline(never)]
    pub(crate) fn commit_terminal_with_readiness_keep_source(
        &mut self,
        prepared: PreparedInvocationTerminal,
        readiness: PreparedInvocationTerminalReadiness<THREADS>,
    ) -> (WakeBatch<THREADS>, Option<usize>) {
        self.assert_terminal_snapshot_before_joint(&prepared);
        assert_eq!(readiness.invocation, prepared.object);
        assert_eq!(readiness.wait_source, prepared.wait_source);
        let expected_wakes = *readiness.wakes();
        // 首次 terminal publish 把 source sequence 从 0 推到 1；所有可失败验证均已
        // 在此前完成。联合 gate 使 waiter 不会观察到“ready 但对象仍 Pending”。
        let wakes = self
            .waits
            .commit_publish_readiness_batch(readiness.readiness);
        assert_eq!(wakes, expected_wakes);
        let destroy_slot = self.commit_terminal_state_after_joint_readiness(prepared);
        (wakes, destroy_slot)
    }

    /// Commit only the Invocation/audit/accounting half of a terminal transition. The exact
    /// source snapshot carried by `prepared` must already have advanced once to
    /// `INVOCATION_TERMINAL` through the outer joint WaitCore batch.
    pub(crate) fn commit_terminal_state_after_joint_readiness(
        &mut self,
        prepared: PreparedInvocationTerminal,
    ) -> Option<usize> {
        let mut prepared = prepared;
        self.commit_terminal_state_after_joint_readiness_in_place(&mut prepared)
    }

    /// In-place terminal tail for an outer bounded transaction.  The terminal proof stays in its
    /// caller-owned slot, avoiding a by-value aggregate move on the formal Receive stack.
    /// Returns the arena slot whose wait source must be destroyed after this frame returns.
    pub(crate) fn commit_terminal_state_after_joint_readiness_in_place(
        &mut self,
        prepared: &mut PreparedInvocationTerminal,
    ) -> Option<usize> {
        let expected_sequence = prepared
            .source_sequence
            .checked_add(1)
            .expect("prepared terminal source sequence must be advanceable");
        assert_eq!(
            self.waits
                .source_snapshot(prepared.wait_source)
                .expect("prepared terminal source must remain live after joint readiness"),
            (expected_sequence, INVOCATION_TERMINAL)
        );
        let expected_audit_sequence = if prepared.audit_source_readiness == 0 {
            prepared
                .audit_source_sequence
                .checked_add(1)
                .expect("prepared audit source sequence must be advanceable")
        } else {
            prepared.audit_source_sequence
        };
        assert_eq!(
            self.waits
                .source_snapshot(prepared.audit_wait_source)
                .expect("generation audit source must remain live after joint readiness"),
            (expected_audit_sequence, AUDIT_RECORD_READABLE)
        );
        // A preceding terminal in the same joint batch may already have released the same charge
        // domain (or parent reservation). Those shared snapshots were checked for every token
        // before the joint publication; only this invocation's local state must remain unchanged
        // while the mechanical tails run in FIFO order.
        self.assert_terminal_local_snapshot(&prepared);
        let object = prepared.object;
        let result = prepared.result;
        let now = prepared.now;
        let live = prepared.live;
        let audit = prepared.audit;
        let slot = object.slot as usize;
        let mut terminal = live;
        terminal.state = InvocationState::Terminal(result);
        terminal.references = terminal
            .references
            .checked_sub(1)
            .expect("Pending invocation owns continuation reference");
        self.arena.slots[slot] = InvocationSlot::Live(terminal);
        self.arena.audit_slots[live.audit_slot] =
            InvocationAuditSlot::Terminal(InvocationAuditRecord {
                event: audit.draft.event,
                context: audit.draft.context,
                provider: audit.draft.binding.provider_identity,
                endpoint: audit.draft.endpoint,
                endpoint_epoch: audit.draft.endpoint_epoch,
                provider_package_instance_id: audit.draft.binding.provider_package_instance_id,
                provider_workspace_id: audit.draft.binding.provider_workspace_id,
                interface_id: audit.draft.binding.interface_id,
                interface_revision: audit.draft.binding.interface_revision,
                operation_set_id: audit.draft.binding.operation_set_id,
                invocation_policy_id: audit.draft.binding.invocation_policy_id,
                policy_set_digest: audit.draft.binding.policy_set_digest,
                operation: audit.draft.operation,
                operation_units: audit.draft.operation_units,
                mode: audit.draft.binding.mode,
                request_attachment_count: audit.draft.request_attachment_count,
                dispatched_at: audit.dispatched_at,
                received_at: audit.received_at,
                terminal_at: now,
                outcome: InvocationAuditOutcome {
                    transport: result.transport,
                    provider_status: result.provider_status,
                    result_attachment_count: result.attachment_count,
                },
            });
        let (_, capacity, _) = self.arena.audit_admission.expect("Audit source is active");
        let window_index = InvocationArena::<INVOCATIONS>::audit_window_index(
            audit.draft.event.sequence,
            capacity,
        );
        assert_eq!(
            self.arena.audit_window[window_index],
            AuditWindowState::Pending
        );
        self.arena.audit_window[window_index] = AuditWindowState::TerminalUndelivered;
        self.commit_charge_release(live);
        self.commit_parent_release(live);
        if terminal.references == 0 {
            Some(slot)
        } else {
            None
        }
    }

    /// Zero-ref Invocation teardown. Sibling of live terminal/Reply/Start frames so
    /// `WaitCore::destroy_source` is not nested under those frames.
    #[inline(never)]
    pub(crate) fn destroy_zero_ref_expect_empty(&mut self, slot: usize) {
        let wakes = self
            .destroy_zero_ref(slot)
            .expect("zero-reference source destruction must remain exact");
        assert!(wakes.as_slice().is_empty());
    }

    fn assert_terminal_object_snapshot(&self, prepared: &PreparedInvocationTerminal) {
        let live = self.assert_terminal_local_snapshot(prepared);
        assert!(self.arena.charge_slots[live.charge_slot] == prepared.charge);
        let parent_slot = live
            .parent
            .and_then(|parent| self.arena.slots.get(parent.slot as usize).copied());
        assert!(parent_slot == prepared.parent_slot);
    }

    fn assert_terminal_local_snapshot(
        &self,
        prepared: &PreparedInvocationTerminal,
    ) -> LiveInvocation {
        let live = *self
            .locate(prepared.object)
            .expect("prepared Invocation terminal must remain live");
        assert!(live == prepared.live);
        let audit = match self.arena.audit_slots[live.audit_slot] {
            InvocationAuditSlot::Dispatched(audit) => audit,
            InvocationAuditSlot::Vacant
            | InvocationAuditSlot::Reserved(_)
            | InvocationAuditSlot::Terminal(_) => {
                unreachable!("prepared terminal audit must remain dispatched")
            }
        };
        assert!(audit == prepared.audit);
        assert_eq!(
            live.audit_binding, audit.draft.binding,
            "live Invocation provenance must remain bound to its audit capsule"
        );
        live
    }

    fn preflight_terminal(
        &self,
        object: ObjectRef,
        _result: InvocationResult,
    ) -> Result<(), KernelStatus> {
        let live = *self.locate(object)?;
        if live.state != InvocationState::Pending {
            return Err(KernelStatus::AlreadyCompleted);
        }
        match self.arena.audit_slots[live.audit_slot] {
            InvocationAuditSlot::Dispatched(audit) if audit.draft.context.call == live.call => {}
            InvocationAuditSlot::Vacant
            | InvocationAuditSlot::Reserved(_)
            | InvocationAuditSlot::Dispatched(_)
            | InvocationAuditSlot::Terminal(_) => return Err(KernelStatus::OperationDenied),
        }
        self.preflight_charge_release(live)?;
        self.preflight_parent_release(live)?;
        self.waits.preflight_publish_readiness(live.wait_source)?;
        if live.references == 1 {
            self.waits.preflight_destroy_source(live.wait_source)?;
        }
        Ok(())
    }

    /// InvokeStart/Send 的 Endpoint queue 尚未发布时使用。只允许回滚刚创建、仍
    /// Pending、且从未暴露 WaitSource 的对象。Invoke 此时 references=2，Send 为 1。
    /// `destroy_source` runs as a sibling of the unpublished state tail.
    pub(crate) fn abort_unpublished_create(
        &mut self,
        object: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let live = self.preflight_abort_unpublished_create(object)?;
        let wakes = self.waits.destroy_source(live.wait_source)?;
        debug_assert!(wakes.as_slice().is_empty());
        self.commit_abort_unpublished_create(object, live);
        Ok(())
    }

    #[inline(never)]
    fn preflight_abort_unpublished_create(
        &self,
        object: ObjectRef,
    ) -> Result<LiveInvocation, KernelStatus> {
        let live = *self.locate(object)?;
        let unpublished_refs = if live.expects_reply { 2 } else { 1 };
        if live.state != InvocationState::Pending || live.references != unpublished_refs {
            return Err(KernelStatus::OperationDenied);
        }
        if !matches!(
            self.arena.audit_slots[live.audit_slot],
            InvocationAuditSlot::Reserved(draft) if draft.context.call == live.call
        ) {
            return Err(KernelStatus::OperationDenied);
        }
        self.preflight_charge_release(live)?;
        self.preflight_parent_release(live)?;
        Ok(live)
    }

    #[inline(never)]
    fn commit_abort_unpublished_create(&mut self, object: ObjectRef, live: LiveInvocation) {
        let InvocationAuditSlot::Reserved(draft) = self.arena.audit_slots[live.audit_slot] else {
            unreachable!("unpublished audit was preflighted");
        };
        let (_, capacity, _) = self.arena.audit_admission.expect("Audit source is active");
        let window_index =
            InvocationArena::<INVOCATIONS>::audit_window_index(draft.event.sequence, capacity);
        assert_eq!(
            self.arena.audit_window[window_index],
            AuditWindowState::Pending
        );
        self.arena.audit_window[window_index] = AuditWindowState::Withdrawn;
        self.arena.audit_slots[live.audit_slot] = InvocationAuditSlot::Vacant;
        self.commit_charge_release(live);
        self.commit_parent_release(live);
        self.arena.slots[object.slot as usize] = if live.generation == u32::MAX {
            InvocationSlot::Retired
        } else {
            InvocationSlot::Vacant {
                next_generation: live.generation + 1,
            }
        };
    }

    fn locate(&self, object: ObjectRef) -> Result<&LiveInvocation, KernelStatus> {
        validate_typed_ref(object, HandleType::Invocation)?;
        let slot = object.slot as usize;
        match self.arena.slots.get(slot) {
            Some(InvocationSlot::Live(live)) if live.generation == object.generation => Ok(live),
            Some(InvocationSlot::Live(_))
            | Some(InvocationSlot::Vacant { .. })
            | Some(InvocationSlot::Retired) => Err(KernelStatus::StaleHandle),
            None => Err(KernelStatus::InvalidHandle),
        }
    }

    fn destroy_zero_ref(&mut self, slot: usize) -> Result<WakeBatch<THREADS>, KernelStatus> {
        let live = match self.arena.slots[slot] {
            InvocationSlot::Live(live) => live,
            InvocationSlot::Vacant { .. } | InvocationSlot::Retired => {
                return Err(KernelStatus::StaleHandle)
            }
        };
        if live.references != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        let wakes = self.waits.destroy_source(live.wait_source)?;
        self.arena.slots[slot] = if live.generation == u32::MAX {
            InvocationSlot::Retired
        } else {
            InvocationSlot::Vacant {
                next_generation: live.generation + 1,
            }
        };
        Ok(wakes)
    }
}

impl<
        const INVOCATIONS: usize,
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    > ObjectAccess for InvocationAuthority<'_, INVOCATIONS, THREADS, SOURCES, REGISTRATIONS>
{
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        if object.kind == HandleType::AuditStream {
            return self.arena.current_revocation(object);
        }
        Ok(self.locate(object)?.revocation)
    }

    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        if object.kind == HandleType::AuditStream {
            self.arena.current_revocation(object)?;
            return Err(KernelStatus::WrongHandleType);
        }
        self.locate(object)?;
        Err(KernelStatus::WrongHandleType)
    }

    fn read_buffer_exact(&self, object: ObjectRef, _output: &mut [u8]) -> Result<(), KernelStatus> {
        if object.kind == HandleType::AuditStream {
            self.arena.current_revocation(object)?;
            return Err(KernelStatus::WrongHandleType);
        }
        self.locate(object)?;
        Err(KernelStatus::WrongHandleType)
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind == HandleType::AuditStream {
            self.arena.current_revocation(object)?;
            return Err(KernelStatus::OperationDenied);
        }
        let live = *self.locate(object)?;
        let references = live
            .references
            .checked_add(1)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let mut retained = live;
        retained.references = references;
        self.arena.slots[object.slot as usize] = InvocationSlot::Live(retained);
        Ok(())
    }

    fn release(&mut self, object: ObjectRef) {
        if object.kind == HandleType::AuditStream {
            self.arena.release(object);
            return;
        }
        let live = match self.locate(object) {
            Ok(live) => *live,
            Err(_) => {
                debug_assert!(false, "release requires an exact live object reference");
                return;
            }
        };
        let mut released = live;
        released.references = released
            .references
            .checked_sub(1)
            .expect("live object reference count cannot underflow");
        let slot = object.slot as usize;
        self.arena.slots[slot] = InvocationSlot::Live(released);
        if released.references == 0 {
            self.destroy_zero_ref_expect_empty(slot);
        }
    }
}

impl<
        const INVOCATIONS: usize,
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    > WaitObjectAccess for InvocationAuthority<'_, INVOCATIONS, THREADS, SOURCES, REGISTRATIONS>
{
    fn resolve_wait_source(
        &self,
        object: ObjectRef,
        granted_rights: Rights,
        interests: u32,
    ) -> Result<WaitSourceId, KernelStatus> {
        self.arena
            .resolve_wait_source(object, granted_rights, interests)
    }
}

fn validate_typed_ref(object: ObjectRef, expected: HandleType) -> Result<(), KernelStatus> {
    if object.generation == 0 {
        return Err(KernelStatus::InvalidHandle);
    }
    if object.kind != expected {
        return Err(KernelStatus::WrongHandleType);
    }
    Ok(())
}

fn deadline_result(deadline: Deadline, now: Deadline) -> Option<InvocationResult> {
    if deadline.clock_epoch != now.clock_epoch {
        Some(InvocationResult::transport(
            KernelStatus::ClockEpochMismatch,
        ))
    } else if now.ticks >= deadline.ticks {
        Some(InvocationResult::transport(KernelStatus::DeadlineExceeded))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifecycle::{
        BoundExecutionContext, InitialGrantDigest, LaunchOperationId, PackageInstanceId,
        WorkspaceGeneration, WorkspaceId,
    };
    use crate::wait::{ThreadKey, WaitCommit, WaitSpec, WaitStart};

    type Arena = InvocationArena<4>;
    type Core = WaitCore<4, 8, 8>;

    fn object(kind: HandleType, slot: u32) -> ObjectRef {
        ObjectRef::new(kind, slot, 1).unwrap()
    }

    fn revocation() -> RevocationStamp {
        RevocationStamp::new(9, 1)
    }

    fn audit_start_fact(
        process: ObjectRef,
        generation: BootGenerationId,
        role: RootRoleId,
        lifecycle_epoch: LifecycleEpoch,
        address_space: AddressSpaceId,
    ) -> StartFact {
        let workspace = WorkspaceGeneration {
            workspace: WorkspaceId::new(2).unwrap(),
            generation: 1,
        };
        let package_instance = PackageInstanceId::new(3).unwrap();
        StartFact {
            process,
            thread: object(HandleType::Thread, 2),
            launch: LaunchOperationId::new(4).unwrap(),
            lifecycle_epoch,
            initial_grant_digest: InitialGrantDigest::from_bytes([1; 32]),
            initial_layout_seal_digest: [2; 32],
            address_space,
            issuer: PermitIssuer::BootServiceSet { generation },
            context: BoundExecutionContext {
                subject: ExecutionSubject::BootRoot { generation, role },
                workspace,
                package_instance,
                process,
            },
            abi_revision: shared::kernel_abi::KERNEL_ABI_REVISION,
            start_commit_sequence: 1,
        }
    }

    fn sealed(process: ObjectRef) -> SealedCaller {
        use crate::lifecycle::{
            AssemblyRevision, ExecutionSubject, PackageInstanceId, PermitIssuer, UserId,
            WorkspaceId,
        };
        SealedCaller {
            process,
            subject: ExecutionSubject::User(UserId::new(1).unwrap()),
            workspace: crate::lifecycle::WorkspaceGeneration {
                workspace: WorkspaceId::new(2).unwrap(),
                generation: 1,
            },
            package_instance: PackageInstanceId::new(3).unwrap(),
            issuer: PermitIssuer::Assembler {
                assembly: AssemblyRevision::new(5).unwrap(),
            },
        }
    }

    fn binding(
        caller: ObjectRef,
        provider: ObjectRef,
        endpoint: ObjectRef,
        endpoint_epoch: u64,
        deadline: Deadline,
    ) -> InvocationBinding {
        InvocationBinding {
            caller: InvocationCallerIdentity::Local(sealed(caller)),
            caller_table: Some(crate::capability::HandleTable::<1>::new().snapshot_id()),
            peer_source: None,
            invocation_grant: InvocationGrantDigest::from_authority([0xA5; 32]),
            provider,
            endpoint,
            endpoint_epoch,
            deadline,
            revocation: revocation(),
            charge_domain: InvocationChargeDomain {
                provider_package_instance_id: [3, 0],
                provider_workspace_id: [2, 0],
                invocation_policy_id: 11,
            },
            policy: InvocationPolicyDecision {
                operation_units: 1,
                maximum_call_ticks: 1_000,
                reservation: InvocationBudgetSet::new(10, 1, 64, 1),
                per_origin_outstanding_limit: 4,
                per_origin_budget_limit: InvocationBudgetSet::new(40, 4, 256, 4),
                maximum_delegation_depth: 4,
                bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
            },
            audit: InvocationAuditBinding {
                provider_identity: InvocationProviderIdentity::Local(sealed(provider)),
                provider_package_instance_id: [3, 0],
                provider_workspace_id: [2, 0],
                interface_id: [7, 0],
                interface_revision: 1,
                operation_set_id: 10,
                invocation_policy_id: 11,
                policy_set_digest: PolicySetDigest::from_authority([0xA5; 32]),
                mode: InvokeMode::Start,
            },
            expects_reply: true,
            request: InvocationRequest {
                expected_interface_revision: 1,
                operation: OperationId(7),
                inline_count: 1,
                inline: [0x55, 0],
                descriptor_word_count: 0,
                descriptor_words: [0; MAX_DESCRIPTOR_WORDS as usize],
                attachment_count: 0,
            },
        }
    }

    fn root_delegation_digest_for_workspace_generation(generation: u32) -> [u8; 32] {
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut input = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        let mut identity = input.caller.local().unwrap();
        identity.workspace.generation = generation;
        input.caller = InvocationCallerIdentity::Local(identity);
        first_hop_context(
            CallId {
                slot: 0,
                generation: 1,
            },
            AuditTraceId {
                clock_epoch: 6,
                sequence: 1,
            },
            input,
        )
        .delegation
        .digest
    }

    fn delegated_digest_for_workspace_generation(generation: u32) -> [u8; 32] {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let origin = object(HandleType::Process, 1);
        let provider_a = object(HandleType::Process, 2);
        let provider_b = object(HandleType::Process, 3);
        let endpoint_a = object(HandleType::Endpoint, 4);
        let endpoint_b = object(HandleType::Endpoint, 5);
        let mut root = binding(origin, provider_a, endpoint_a, 9, Deadline::new(100, 6));
        root.policy.reservation = InvocationBudgetSet::new(10, 2, 100, 2);
        let mut provider_identity = root.audit.provider_identity.local().unwrap();
        provider_identity.workspace.generation = generation;
        root.audit.provider_identity = InvocationProviderIdentity::Local(provider_identity);
        let mut child = binding(provider_a, provider_b, endpoint_b, 10, Deadline::new(80, 6));
        child.policy.reservation = InvocationBudgetSet::new(6, 1, 60, 1);
        let mut identity = child.caller.local().unwrap();
        identity.workspace.generation = generation;
        child.caller = InvocationCallerIdentity::Local(identity);

        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let root = authority.create(root, Deadline::new(1, 6)).unwrap();
        authority
            .publish_dispatched(root, Deadline::new(2, 6))
            .unwrap();
        authority.mark_received(root, Deadline::new(3, 6)).unwrap();
        let child = authority
            .create_delegated(child, root, Deadline::new(4, 6))
            .unwrap();
        authority.call_context(child).unwrap().delegation.digest
    }

    #[test]
    fn own_guard_carries_sealed_work_root_without_changing_own_context() {
        use crate::lifecycle::{PermitIssuer, RootRoleId};

        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let origin = object(HandleType::Process, 1);
        let provider_a = object(HandleType::Process, 2);
        let provider_b = object(HandleType::Process, 3);
        let provider_c = object(HandleType::Process, 4);
        let mut root = binding(
            origin,
            provider_a,
            object(HandleType::Endpoint, 5),
            9,
            Deadline::new(100, 6),
        );
        let generation = BootGenerationId::new(1).unwrap();
        let mut identity = root.caller.local().unwrap();
        identity.subject = ExecutionSubject::BootRoot {
            generation,
            role: RootRoleId::new(3).unwrap(),
        };
        identity.issuer = PermitIssuer::BootServiceSet { generation };
        root.caller = InvocationCallerIdentity::Local(identity);
        let child = binding(
            provider_a,
            provider_b,
            object(HandleType::Endpoint, 6),
            10,
            Deadline::new(80, 6),
        );
        let grandchild = binding(
            provider_b,
            provider_c,
            object(HandleType::Endpoint, 7),
            11,
            Deadline::new(70, 6),
        );

        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let root = authority.create(root, Deadline::new(1, 6)).unwrap();
        authority.publish_dispatched(root, Deadline::new(2, 6)).unwrap();
        authority.mark_received(root, Deadline::new(3, 6)).unwrap();
        assert_eq!(authority.locate(root).unwrap().work_root_role, 3);
        let rejected = binding(
            provider_c,
            provider_b,
            object(HandleType::Endpoint, 8),
            12,
            Deadline::new(80, 6),
        );
        let before = authority.audit_occupancy();
        assert_eq!(
            authority.create_with_work_guard(
                rejected,
                None,
                Some(root),
                Deadline::new(4, 6),
                &mut None,
            ),
            Err(KernelStatus::OperationDenied),
        );
        assert_eq!(authority.audit_occupancy(), before);
        let child = authority
            .create_with_work_guard(child, None, Some(root), Deadline::new(4, 6), &mut None)
            .unwrap();
        assert_eq!(authority.locate(child).unwrap().work_root_role, 3);
        let context = authority.call_context(child).unwrap();
        assert_eq!(context.origin.local(), Some(sealed(provider_a)));
        assert_eq!(context.delegation.parent_call, None);
        authority.publish_dispatched(child, Deadline::new(5, 6)).unwrap();
        authority.mark_received(child, Deadline::new(6, 6)).unwrap();
        let grandchild = authority
            .create_with_work_guard(grandchild, None, Some(child), Deadline::new(7, 6), &mut None)
            .unwrap();
        assert_eq!(authority.locate(grandchild).unwrap().work_root_role, 3);
        assert_eq!(
            authority.call_context(grandchild).unwrap().origin,
            InvocationCallerIdentity::Local(sealed(provider_b))
        );
    }

    fn reply_authority(
        provider: ObjectRef,
        endpoint: ObjectRef,
        endpoint_epoch: u64,
    ) -> ReplyAuthority {
        ReplyAuthority {
            provider,
            endpoint,
            endpoint_epoch,
        }
    }

    fn local_workspace_binding() -> shared::local_workspace_channel::RequestBinding {
        use shared::local_workspace_channel::{KernelInstance, RequestBinding};
        RequestBinding {
            machine_epoch: 7,
            channel_generation: 8,
            sequence: 9,
            export_id: 10,
            export_generation: 11,
            source: KernelInstance {
                workspace_id: 2,
                workspace_generation: 1,
                kernel_generation: 12,
                kernel_revision: [13; 32],
            },
            destination: KernelInstance {
                workspace_id: 14,
                workspace_generation: 1,
                kernel_generation: 15,
                kernel_revision: [16; 32],
            },
        }
    }

    #[test]
    fn peer_provider_is_retained_without_a_local_process_identity() {
        use shared::raw_store_service as raw;
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut admitted = binding(caller, endpoint, endpoint, 9, Deadline::new(100, 6));
        let mut peer = sealed(object(HandleType::Process, 2)).received_identity().unwrap();
        peer.subject_kind = shared::kernel_abi::ReceivedSubjectKind::BootRoot;
        peer.issuer_kind = shared::kernel_abi::ReceivedIssuerKind::BootServiceSet;
        peer.subject_primary = 15;
        peer.subject_role = 5;
        peer.issuer_revision = 15;
        peer.workspace_id = 14;
        peer.package_instance_id = 17;
        admitted.audit.provider_identity = InvocationProviderIdentity::Peer(peer);
        admitted.audit.provider_workspace_id = [14, 0];
        admitted.audit.provider_package_instance_id = [17, 0];
        admitted.charge_domain.provider_workspace_id = [14, 0];
        admitted.charge_domain.provider_package_instance_id = [17, 0];
        admitted.audit.interface_id = raw::RAW_STORE_SERVICE_INTERFACE_ID;
        admitted.request.operation = raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY;
        admitted.request.inline_count = 0;
        admitted.request.inline = [0; 2];
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let mut forged_local = admitted;
        forged_local.provider = object(HandleType::Process, 2);
        assert_eq!(
            authority.create(forged_local, Deadline::new(1, 6)),
            Err(KernelStatus::WrongHandleType)
        );
        let mut same_workspace = admitted;
        let mut same_peer = peer;
        same_peer.workspace_id = admitted.caller.local().unwrap().workspace.workspace.raw();
        same_workspace.audit.provider_identity = InvocationProviderIdentity::Peer(same_peer);
        same_workspace.audit.provider_workspace_id = [same_peer.workspace_id, 0];
        same_workspace.charge_domain.provider_workspace_id = [same_peer.workspace_id, 0];
        assert_eq!(
            authority.create(same_workspace, Deadline::new(1, 6)),
            Err(KernelStatus::InvalidDescriptor)
        );
        let invocation = authority.create(admitted, Deadline::new(1, 6)).unwrap();
        assert_eq!(authority.reply_binding(invocation), Err(KernelStatus::OperationDenied));
        let local_provider = object(HandleType::Process, 2);
        assert_eq!(authority.provider_invocations(local_provider).unwrap().1, 0);
        authority.provider_died(local_provider, Deadline::new(2, 6)).unwrap();
        let (snapshot, _) = authority
            .local_workspace_request_snapshot(invocation, local_workspace_binding(), &[])
            .unwrap();
        assert_eq!(snapshot.origin, admitted.caller.received_identity().unwrap());
        authority.publish_dispatched(invocation, Deadline::new(2, 6)).unwrap();
        authority.cancel(invocation, Deadline::new(3, 6)).unwrap();
        let record = authority.take_terminal_audit().unwrap();
        assert_eq!(record.provider, InvocationProviderIdentity::Peer(peer));
        assert_eq!(record.to_wire_record().unwrap().provider, peer);
    }

    #[test]
    fn peer_caller_uses_local_budget_and_audit_without_a_proxy_process() {
        use shared::kernel_abi::{ReceivedIssuerKind, ReceivedSubjectKind};
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut admitted = binding(
            object(HandleType::Process, 1),
            provider,
            endpoint,
            9,
            Deadline::new(100, 6),
        );
        let mut peer = admitted.caller.received_identity().unwrap();
        peer.subject_kind = ReceivedSubjectKind::BootRoot;
        peer.issuer_kind = ReceivedIssuerKind::BootServiceSet;
        peer.subject_primary = 15;
        peer.subject_role = 11;
        peer.issuer_revision = 15;
        peer.workspace_id = 14;
        admitted.caller = InvocationCallerIdentity::Peer(peer);
        admitted.caller_table = None;
        admitted.policy.per_origin_outstanding_limit = 1;
        admitted.policy.per_origin_budget_limit = admitted.policy.reservation;
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let mut forged_table = admitted;
        forged_table.caller_table = Some(crate::capability::HandleTable::<1>::new().snapshot_id());
        assert_eq!(
            authority.create(forged_table, Deadline::new(1, 6)),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut same_workspace = admitted;
        let mut same_peer = peer;
        same_peer.workspace_id = admitted.audit.provider_workspace_id[0];
        same_workspace.caller = InvocationCallerIdentity::Peer(same_peer);
        assert_eq!(
            authority.create(same_workspace, Deadline::new(1, 6)),
            Err(KernelStatus::InvalidDescriptor)
        );
        let invocation = authority.create(admitted, Deadline::new(1, 6)).unwrap();
        let mut next_incarnation = admitted;
        let mut next_peer = peer;
        next_peer.workspace_generation += 1;
        next_incarnation.caller = InvocationCallerIdentity::Peer(next_peer);
        let next = authority.create(next_incarnation, Deadline::new(1, 6)).unwrap();
        let context = authority.call_context(invocation).unwrap();
        assert_eq!(context.origin, InvocationCallerIdentity::Peer(peer));
        assert_eq!(context.caller_table, None);
        assert_eq!(context.budget, admitted.policy.reservation);
        assert_eq!(authority.reply_binding(invocation).unwrap().caller, None);
        let envelope = crate::ipc_core::prepare_received_invocation_envelope(
            true,
            context.call,
            None,
            endpoint,
            9,
            context,
            authority.request(invocation).unwrap(),
            0,
            [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        ).unwrap();
        assert_eq!(envelope.origin, peer);
        assert_eq!(envelope.current_sender, peer);
        assert!(!authority.has_caller_invocations(object(HandleType::Process, 1)).unwrap());
        authority.publish_dispatched(invocation, Deadline::new(2, 6)).unwrap();
        assert_eq!(
            authority.preflight_receive_delivery(invocation).unwrap().binding(),
            authority.reply_binding(invocation)
        );
        authority.cancel(invocation, Deadline::new(3, 6)).unwrap();
        authority.abort_unpublished_create(next).unwrap();
        let record = authority.take_terminal_audit().unwrap().to_wire_record().unwrap();
        assert_eq!(record.origin, peer);
        assert_eq!(record.charge_owner, peer);
        assert_eq!(record.caller_table_digest, [0; 32]);
    }

    #[test]
    fn local_workspace_snapshot_uses_exact_pending_invocation_facts() {
        use shared::local_workspace_channel::{BorrowCopy, Request};
        use shared::raw_store_service as raw;
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut admitted = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        admitted.audit.interface_id = raw::RAW_STORE_SERVICE_INTERFACE_ID;
        admitted.request.operation = raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY;
        admitted.request.inline_count = 0;
        admitted.request.inline = [0; 2];
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let invocation = authority.create(admitted, Deadline::new(1, 6)).unwrap();
        let context = authority.call_context(invocation).unwrap();
        let refs = authority.reference_count(invocation).unwrap();
        let audit = authority.audit_occupancy();
        let route = local_workspace_binding();
        let (snapshot, offset) = authority
            .local_workspace_request_snapshot(invocation, route, &[])
            .unwrap();
        assert_eq!(snapshot.origin, context.origin.received_identity().unwrap());
        assert_eq!(snapshot.call_slot, context.call.slot);
        assert_eq!(snapshot.call_generation, context.call.generation);
        assert_eq!(snapshot.audit_trace_sequence, context.audit_trace.sequence);
        assert_eq!(snapshot.invocation_grant, context.invocation_grant.bytes());
        assert_eq!(snapshot.budget, [10, 1, 64, 1]);
        assert_eq!((snapshot.copy, offset), (BorrowCopy::None, 0));
        let mut encoded = [0u8; shared::local_workspace_channel::HEADER_BYTES];
        assert_eq!(snapshot.encode(&mut encoded).unwrap(), encoded.len());
        let decoded = Request::decode(&encoded)
            .unwrap()
            .require_binding(route)
            .unwrap();
        let local = crate::ipc_core::prepare_received_invocation_envelope(
            true,
            context.call,
            Some(caller),
            endpoint,
            9,
            context,
            authority.request(invocation).unwrap(),
            0,
            [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
        )
        .unwrap();
        assert_eq!(
            decoded.raw_request(local).unwrap(),
            raw::RawStoreEndpointRequest::DescribeCapacity
        );
        assert_eq!(authority.reference_count(invocation), Ok(refs));
        assert_eq!(authority.audit_occupancy(), audit);
        assert_eq!(authority.call_context(invocation), Ok(context));
        let mut foreign = route;
        foreign.source.workspace_generation += 1;
        assert_eq!(
            authority.local_workspace_request_snapshot(invocation, foreign, &[]),
            Err(KernelStatus::InvalidDescriptor)
        );
        let stale = ObjectRef {
            generation: invocation.generation + 1,
            ..invocation
        };
        assert_eq!(
            authority.local_workspace_request_snapshot(stale, route, &[]),
            Err(KernelStatus::StaleHandle)
        );
        authority
            .publish_dispatched(invocation, Deadline::new(2, 6))
            .unwrap();
        authority
            .expire_if_due(invocation, Deadline::new(100, 6))
            .unwrap();
        assert_eq!(
            authority.local_workspace_request_snapshot(invocation, route, &[]),
            Err(KernelStatus::OperationDenied)
        );
        // Terminal immutable observations remain readable; they cannot be projected as a new request.
        assert_eq!(authority.request(invocation).unwrap(), admitted.request);
    }

    #[test]
    fn local_workspace_snapshot_normalizes_only_buffer_offset_and_rejects_other_modes() {
        use shared::local_workspace_channel::BorrowCopy;
        use shared::package_catalog_service as catalog;
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut admitted = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        admitted.audit.interface_id = catalog::INTERFACE_ID;
        admitted.audit.interface_revision = catalog::INTERFACE_REVISION;
        admitted.request.expected_interface_revision = catalog::INTERFACE_REVISION;
        admitted.request.operation = catalog::READ_CATALOG_RANGE;
        admitted.request.inline_count = 0;
        admitted.request.inline = [0; 2];
        admitted.request.descriptor_word_count = 3;
        admitted.request.descriptor_words[..3].copy_from_slice(&[5, 123, 37]);
        admitted.request.attachment_count = 1;
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let invocation = authority.create(admitted, Deadline::new(1, 6)).unwrap();
        let route = local_workspace_binding();
        let (snapshot, offset) = authority
            .local_workspace_request_snapshot(invocation, route, &[])
            .unwrap();
        assert_eq!(snapshot.copy, BorrowCopy::Output { bytes: 123 });
        assert_eq!(offset, 37);
        assert_eq!(&snapshot.descriptor_words[..3], &[5, 123, 0]);
        assert_eq!(authority.request(invocation), Ok(admitted.request));
        assert_eq!(
            authority.local_workspace_request_snapshot(invocation, route, &[1]),
            Err(KernelStatus::InvalidDescriptor)
        );
        authority
            .publish_dispatched(invocation, Deadline::new(2, 6))
            .unwrap();
        authority
            .mark_received(invocation, Deadline::new(3, 6))
            .unwrap();
        let mut child = binding(provider, caller, endpoint, 9, Deadline::new(80, 6));
        child.policy.reservation = InvocationBudgetSet::new(5, 0, 1, 0);
        child.audit.interface_id = shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID;
        child.request.operation = shared::raw_store_service::RAW_STORE_OPERATION_DESCRIBE_CAPACITY;
        child.request.inline_count = 0;
        child.request.inline = [0; 2];
        let delegated = authority
            .create_delegated(child, invocation, Deadline::new(4, 6))
            .unwrap();
        assert_eq!(
            authority.local_workspace_request_snapshot(delegated, route, &[]),
            Err(KernelStatus::OperationDenied)
        );
        let mut send = child;
        send.expects_reply = false;
        send.audit.mode = InvokeMode::Send;
        let send = authority.create(send, Deadline::new(5, 6)).unwrap();
        assert_eq!(
            authority.local_workspace_request_snapshot(send, route, &[]),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn local_workspace_input_snapshot_supports_staged_prefix_and_checks_full_bytes() {
        use shared::local_workspace_channel::BorrowCopy;
        use shared::raw_store_service as raw;
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let mut admitted = binding(
            object(HandleType::Process, 1),
            object(HandleType::Process, 2),
            object(HandleType::Endpoint, 3),
            9,
            Deadline::new(100, 6),
        );
        admitted.audit.interface_id = raw::RAW_STORE_SERVICE_INTERFACE_ID;
        admitted.audit.interface_revision = raw::RAW_STORE_SERVICE_INTERFACE_REVISION;
        admitted.request.expected_interface_revision = raw::RAW_STORE_SERVICE_INTERFACE_REVISION;
        admitted.request.operation = raw::RAW_STORE_OPERATION_WRITE_OBJECT_CHUNK;
        admitted.request.inline_count = 2;
        admitted.request.descriptor_word_count = 2;
        admitted.request.descriptor_words[..2].copy_from_slice(&[4, 123]);
        admitted.request.attachment_count = 1;
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let invocation = authority.create(admitted, Deadline::new(1, 6)).unwrap();
        let route = local_workspace_binding();
        let (prefix, offset) = authority
            .local_workspace_request_snapshot(invocation, route, &[])
            .unwrap();
        assert_eq!(prefix.copy, BorrowCopy::Input { bytes: 4 });
        assert_eq!(offset, 123);
        assert_eq!(&prefix.descriptor_words[..2], &[4, 0]);
        assert_eq!(
            authority.local_workspace_request_snapshot(invocation, route, &[1]),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert!(authority
            .local_workspace_request_snapshot(invocation, route, &[1, 2, 3, 4])
            .is_ok());
    }

    #[test]
    fn exact_reply_wakes_once_and_inline_result_survives_duplicate_handles() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let thread = ThreadKey::new(0, 1).unwrap();
        waits.bind_thread(thread).unwrap();
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        assert_eq!(
            authority.create(
                binding(caller, provider, endpoint, 9, Deadline::new(1, 6)),
                Deadline::new(1, 6),
            ),
            Err(KernelStatus::DeadlineExceeded)
        );
        assert_eq!(
            authority.create(
                binding(caller, provider, endpoint, 9, Deadline::new(100, 7)),
                Deadline::new(1, 6),
            ),
            Err(KernelStatus::ClockEpochMismatch)
        );
        let mut reserved_operation = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        reserved_operation.request.operation = OperationId(0xffff_ff00);
        assert_eq!(
            authority.create(reserved_operation, Deadline::new(1, 6)),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut overlong = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        overlong.policy.maximum_call_ticks = 98;
        assert_eq!(
            authority.create(overlong, Deadline::new(1, 6)),
            Err(KernelStatus::DeadlineExceeded)
        );
        let mut forged_provider = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        forged_provider.audit.provider_identity = InvocationProviderIdentity::Local(sealed(caller));
        assert_eq!(
            authority.create(forged_provider, Deadline::new(1, 6)),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut zero_cpu = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        zero_cpu.policy.reservation.cpu_ticks = 0;
        assert_eq!(
            authority.create(zero_cpu, Deadline::new(1, 6)),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(authority.audit_occupancy(), 0);
        let invocation = authority
            .create(
                binding(caller, provider, endpoint, 7, Deadline::new(100, 4)),
                Deadline::new(1, 4),
            )
            .unwrap();
        authority
            .publish_dispatched(invocation, Deadline::new(1, 4))
            .unwrap();
        assert_eq!(authority.call_id(invocation).unwrap().slot, 0);
        assert_eq!(
            authority.request(invocation).unwrap(),
            binding(caller, provider, endpoint, 7, Deadline::new(100, 4)).request
        );
        authority.retain(invocation).unwrap();
        assert_eq!(authority.reference_count(invocation), Ok(3));

        let source = authority
            .resolve_wait_source(invocation, INVOCATION_WAIT, INVOCATION_TERMINAL)
            .unwrap();
        let started = authority
            .waits
            .prepare_wait(
                thread,
                &[WaitSpec {
                    source,
                    interests: INVOCATION_TERMINAL,
                    observed_sequence: 0,
                    user_key: 44,
                }],
                Deadline::new(90, 4),
                Deadline::new(1, 4),
            )
            .unwrap();
        let WaitStart::Prepared(wait) = started else {
            panic!("pending invocation must register")
        };
        let expected = InvocationResult::provider(12, [0xAA, 0xBB], 0);
        let prepared = authority
            .prepare_reply(
                invocation,
                reply_authority(provider, endpoint, 7),
                Deadline::new(10, 4),
                12,
                [0xAA, 0xBB],
                0,
            )
            .unwrap();
        let source_before = authority.waits.source_snapshot(source).unwrap();
        assert!(matches!(
            authority.preflight_terminal_readiness(&prepared),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(authority.is_pending(invocation), Ok(true));
        assert_eq!(authority.waits.source_snapshot(source), Ok(source_before));
        assert_eq!(
            authority.waits.commit_wait(wait, Deadline::new(2, 4)),
            Ok(WaitCommit::Waiting)
        );
        assert_eq!(prepared.object(), invocation);
        assert_eq!(prepared.result(), expected);
        assert_eq!(authority.is_pending(invocation), Ok(true));
        assert_eq!(authority.result(invocation), Err(KernelStatus::WouldBlock));
        let readiness = authority.preflight_terminal_readiness(&prepared).unwrap();
        assert_eq!(readiness.wakes().as_slice(), &[wait]);
        assert_eq!(authority.waits.source_snapshot(source), Ok(source_before));
        assert_eq!(
            authority
                .commit_terminal_with_readiness(prepared, readiness)
                .as_slice(),
            &[wait]
        );
        assert_eq!(authority.result(invocation), Ok(expected));
        assert_eq!(authority.waits.take_result(wait).unwrap().user_key, 44);
        assert_eq!(
            authority.reply(
                invocation,
                reply_authority(provider, endpoint, 7),
                Deadline::new(11, 4),
                99,
                [0; 2],
                0,
            ),
            Err(KernelStatus::AlreadyCompleted)
        );

        authority.release(invocation);
        assert_eq!(authority.result(invocation), Ok(expected));
        authority.release(invocation);
        assert_eq!(authority.result(invocation), Err(KernelStatus::StaleHandle));
    }

    #[test]
    fn prepare_reply_uses_provider_reply_cause_before_deadline_even_with_nonzero_status() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let invocation = authority
            .create(
                binding(caller, provider, endpoint, 7, Deadline::new(100, 4)),
                Deadline::new(1, 4),
            )
            .unwrap();
        authority
            .publish_dispatched(invocation, Deadline::new(2, 4))
            .unwrap();
        authority
            .mark_received(invocation, Deadline::new(3, 4))
            .unwrap();
        let prepared = authority
            .prepare_reply(
                invocation,
                reply_authority(provider, endpoint, 7),
                Deadline::new(10, 4),
                99,
                [0x11, 0x22],
                0,
            )
            .unwrap();
        assert_eq!(prepared.cause(), InvocationTerminalCause::ProviderReply);
        assert_eq!(
            prepared.result(),
            InvocationResult::provider(99, [0x11, 0x22], 0)
        );
    }

    #[test]
    fn prepare_reply_uses_deadline_cause_for_expired_and_epoch_mismatched_now() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);

        let expired = authority
            .create(
                binding(caller, provider, endpoint, 7, Deadline::new(100, 4)),
                Deadline::new(1, 4),
            )
            .unwrap();
        authority
            .publish_dispatched(expired, Deadline::new(2, 4))
            .unwrap();
        authority
            .mark_received(expired, Deadline::new(3, 4))
            .unwrap();
        let expired_prepared = authority
            .prepare_reply(
                expired,
                reply_authority(provider, endpoint, 7),
                Deadline::new(100, 4),
                7,
                [0; 2],
                0,
            )
            .unwrap();
        assert_eq!(expired_prepared.cause(), InvocationTerminalCause::Deadline);
        assert_eq!(
            expired_prepared.result(),
            InvocationResult::transport(KernelStatus::DeadlineExceeded)
        );

        let mismatched_epoch = authority
            .create(
                binding(caller, provider, endpoint, 8, Deadline::new(100, 4)),
                Deadline::new(4, 4),
            )
            .unwrap();
        authority
            .publish_dispatched(mismatched_epoch, Deadline::new(5, 4))
            .unwrap();
        authority
            .mark_received(mismatched_epoch, Deadline::new(6, 4))
            .unwrap();
        let mismatched_prepared = authority
            .prepare_reply(
                mismatched_epoch,
                reply_authority(provider, endpoint, 8),
                Deadline::new(10, 5),
                8,
                [0; 2],
                0,
            )
            .unwrap();
        assert_eq!(
            mismatched_prepared.cause(),
            InvocationTerminalCause::Deadline
        );
        assert_eq!(
            mismatched_prepared.result(),
            InvocationResult::transport(KernelStatus::ClockEpochMismatch)
        );
    }

    #[test]
    fn root_call_context_is_immutable_and_trace_survives_slot_reuse() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let expected = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);

        let first = authority.create(expected, Deadline::new(1, 6)).unwrap();
        authority
            .publish_dispatched(first, Deadline::new(1, 6))
            .unwrap();
        let first_context = authority.call_context(first).unwrap();
        assert_eq!(first_context.call, authority.call_id(first).unwrap());
        assert_eq!(first_context.origin, expected.caller);
        assert_eq!(first_context.current_sender, expected.caller);
        assert_eq!(first_context.charge_owner, expected.caller);
        assert_eq!(first_context.budget, expected.policy.reservation);
        assert_eq!(first_context.caller_table, expected.caller_table);
        assert_eq!(first_context.invocation_grant, expected.invocation_grant);
        assert_eq!(first_context.delegation.depth, 0);
        assert_eq!(first_context.delegation.parent_call, None);
        assert_ne!(first_context.delegation.digest, [0; 32]);
        assert_eq!(first_context.audit_trace.clock_epoch, 6);
        assert_eq!(first_context.audit_trace.sequence, 1);

        authority.cancel(first, Deadline::new(2, 6)).unwrap();
        authority.release(first);
        let second = authority.create(expected, Deadline::new(2, 6)).unwrap();
        let second_context = authority.call_context(second).unwrap();
        assert_eq!(second.slot, first.slot);
        assert_ne!(second.generation, first.generation);
        assert_eq!(second_context.audit_trace.clock_epoch, 6);
        assert_eq!(second_context.audit_trace.sequence, 2);
        assert_ne!(
            second_context.delegation.digest,
            first_context.delegation.digest
        );
    }

    #[test]
    fn root_and_delegated_digests_bind_workspace_generation() {
        assert_ne!(
            root_delegation_digest_for_workspace_generation(1),
            root_delegation_digest_for_workspace_generation(2)
        );
        assert_ne!(
            delegated_digest_for_workspace_generation(1),
            delegated_digest_for_workspace_generation(2)
        );
    }

    #[test]
    fn delegated_calls_inherit_provenance_bound_siblings_and_reject_active_cycles() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let origin = object(HandleType::Process, 1);
        let provider_a = object(HandleType::Process, 2);
        let provider_b = object(HandleType::Process, 3);
        let endpoint_a = object(HandleType::Endpoint, 4);
        let endpoint_b = object(HandleType::Endpoint, 5);
        let mut root_binding = binding(origin, provider_a, endpoint_a, 9, Deadline::new(100, 6));
        root_binding.policy.reservation = InvocationBudgetSet::new(10, 2, 100, 2);
        let mut child_binding =
            binding(provider_a, provider_b, endpoint_b, 10, Deadline::new(80, 6));
        child_binding.policy.reservation = InvocationBudgetSet::new(6, 1, 60, 1);
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);

        let root = authority.create(root_binding, Deadline::new(1, 6)).unwrap();
        authority
            .publish_dispatched(root, Deadline::new(2, 6))
            .unwrap();
        assert_eq!(
            authority.create_delegated(child_binding, root, Deadline::new(3, 6)),
            Err(KernelStatus::OperationDenied)
        );
        authority.mark_received(root, Deadline::new(3, 6)).unwrap();

        let mut denied_depth = child_binding;
        denied_depth.policy.maximum_delegation_depth = 0;
        assert_eq!(
            authority.create_delegated(denied_depth, root, Deadline::new(4, 6)),
            Err(KernelStatus::OperationDenied)
        );
        let mut late_child = child_binding;
        late_child.deadline = Deadline::new(101, 6);
        assert_eq!(
            authority.create_delegated(late_child, root, Deadline::new(4, 6)),
            Err(KernelStatus::OperationDenied)
        );

        let child = authority
            .create_delegated(child_binding, root, Deadline::new(4, 6))
            .unwrap();
        let root_context = authority.call_context(root).unwrap();
        let child_context = authority.call_context(child).unwrap();
        assert_eq!(child_context.origin, root_context.origin);
        assert_eq!(child_context.charge_owner, root_context.charge_owner);
        assert_eq!(child_context.current_sender.local(), Some(sealed(provider_a)));
        assert_eq!(child_context.audit_trace, root_context.audit_trace);
        assert_eq!(child_context.delegation.depth, 1);
        assert_eq!(
            child_context.delegation.parent_call,
            Some(root_context.call)
        );
        assert_ne!(
            child_context.delegation.digest,
            root_context.delegation.digest
        );
        assert_eq!(child_context.deadline, Deadline::new(80, 6));

        let mut sibling = child_binding;
        sibling.policy.reservation = InvocationBudgetSet::new(5, 1, 50, 1);
        assert_eq!(
            authority.create_delegated(sibling, root, Deadline::new(5, 6)),
            Err(KernelStatus::ResourceExhausted)
        );

        authority
            .publish_dispatched(child, Deadline::new(5, 6))
            .unwrap();
        authority.mark_received(child, Deadline::new(6, 6)).unwrap();
        let mut cycle = binding(provider_b, provider_a, endpoint_a, 9, Deadline::new(70, 6));
        cycle.policy.reservation = InvocationBudgetSet::new(2, 1, 20, 1);
        assert_eq!(
            authority.create_delegated(cycle, child, Deadline::new(7, 6)),
            Err(KernelStatus::ReentrantCall)
        );

        authority.cancel(child, Deadline::new(8, 6)).unwrap();
        let replacement = authority
            .create_delegated(sibling, root, Deadline::new(9, 6))
            .unwrap();
        authority
            .publish_dispatched(replacement, Deadline::new(9, 6))
            .unwrap();
        authority.cancel(root, Deadline::new(10, 6)).unwrap();
        authority.cancel(replacement, Deadline::new(11, 6)).unwrap();

        let root_audit = authority.take_terminal_audit().unwrap();
        let child_audit = authority.take_terminal_audit().unwrap();
        let replacement_audit = authority.take_terminal_audit().unwrap();
        assert_eq!(root_audit.event.sequence, 1);
        assert_eq!(child_audit.event.sequence, 2);
        assert_eq!(replacement_audit.event.sequence, 3);
        assert_eq!(
            child_audit.context.audit_trace,
            root_audit.context.audit_trace
        );
        assert_eq!(
            replacement_audit.context.audit_trace,
            root_audit.context.audit_trace
        );
        let child_wire = child_audit.to_wire_record().unwrap();
        assert_eq!(
            child_wire.parent_call,
            Some((
                root_audit.context.call.slot,
                root_audit.context.call.generation,
            ))
        );
        assert_eq!(
            child_wire.delegation_chain_digest,
            child_audit.context.delegation.digest
        );

        authority.release(root);
        authority.release(child);
        authority.release(replacement);
    }

    #[test]
    fn audit_event_sequence_exhaustion_fails_closed_without_wrap() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        arena.next_audit_event_sequence = u64::MAX;
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let expected = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);

        assert_eq!(
            authority.create(expected, Deadline::new(1, 6)),
            Err(KernelStatus::AuditUnavailable)
        );
        assert_eq!(authority.audit_occupancy(), 0);
        assert_eq!(authority.arena.next_audit_event_sequence, u64::MAX);
    }

    #[test]
    fn unbound_audit_admission_rejects_create_without_effects() {
        let mut in_place = MaybeUninit::<Arena>::uninit();
        Arena::init_in_place(&mut in_place);
        // SAFETY: init_in_place initializes every arena field.
        let in_place = unsafe { in_place.assume_init() };
        assert_eq!(in_place.audit_admission, None);

        let mut arena = Arena::new();
        let mut waits = Core::new();
        let expected = binding(
            object(HandleType::Process, 1),
            object(HandleType::Process, 2),
            object(HandleType::Endpoint, 3),
            9,
            Deadline::new(100, 6),
        );
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        assert_eq!(
            authority.create(expected, Deadline::new(1, 6)),
            Err(KernelStatus::AuditUnavailable)
        );
        assert_eq!(authority.audit_occupancy(), 0);
        assert_eq!(authority.arena.next_audit_event_sequence, 1);
        authority
            .bind_generation_audit_admission(BootGenerationId::new(1).unwrap(), 1)
            .unwrap();
        assert!(authority.create(expected, Deadline::new(1, 6)).is_ok());
    }

    #[test]
    fn audit_installation_exhaustion_leaves_no_binding_and_replay_uses_one_source() {
        let mut arena = Arena::new();
        let mut waits = WaitCore::<1, 1, 1>::new();
        let occupied = waits.create_source().unwrap();
        let generation = BootGenerationId::new(1).unwrap();
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        assert_eq!(
            authority.bind_generation_audit_admission(generation, 4),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(authority.arena.audit_admission, None);
        assert_eq!(authority.arena.next_audit_event_sequence, 1);
        assert_eq!(authority.waits.source_snapshot(occupied), Ok((0, 0)));
        authority.waits.destroy_source(occupied).unwrap();
        let source = authority
            .bind_generation_audit_admission(generation, 4)
            .unwrap();
        assert_eq!(authority.waits.source_snapshot(source), Ok((0, 0)));
        // Even with no free source slots, exact replay succeeds without replacing the source.
        assert_eq!(
            authority.waits.create_source(),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(
            authority.bind_generation_audit_admission(generation, 4),
            Ok(source)
        );
        assert_eq!(authority.waits.source_snapshot(source), Ok((0, 0)));
        assert_eq!(authority.arena.next_audit_event_sequence, 1);
    }

    #[test]
    fn failed_wait_source_allocation_does_not_consume_audit_admission() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(1, &mut waits);
        let released = waits.create_source().unwrap();
        for _ in 1..7 {
            waits.create_source().unwrap();
        }
        let expected = binding(
            object(HandleType::Process, 1),
            object(HandleType::Process, 2),
            object(HandleType::Endpoint, 3),
            9,
            Deadline::new(100, 6),
        );
        {
            let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
            assert_eq!(
                authority.create(expected, Deadline::new(1, 6)),
                Err(KernelStatus::ResourceExhausted)
            );
            assert_eq!(authority.arena.next_audit_event_sequence, 1);
            assert_eq!(authority.audit_occupancy(), 0);
        }
        assert!(waits
            .destroy_source(released)
            .unwrap()
            .as_slice()
            .is_empty());
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        assert!(authority.create(expected, Deadline::new(1, 6)).is_ok());
        assert_eq!(authority.arena.next_audit_event_sequence, 2);
    }

    #[test]
    fn aborted_and_drained_records_do_not_return_audit_admission() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(2, &mut waits);
        let expected = binding(
            object(HandleType::Process, 1),
            object(HandleType::Process, 2),
            object(HandleType::Endpoint, 3),
            9,
            Deadline::new(100, 6),
        );
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let aborted = authority.create(expected, Deadline::new(1, 6)).unwrap();
        authority.abort_unpublished_create(aborted).unwrap();
        let terminal = authority.create(expected, Deadline::new(2, 6)).unwrap();
        authority
            .publish_dispatched(terminal, Deadline::new(3, 6))
            .unwrap();
        authority.cancel(terminal, Deadline::new(4, 6)).unwrap();
        authority.take_terminal_audit().unwrap();
        authority.release(terminal);
        assert_eq!(authority.result(terminal), Err(KernelStatus::StaleHandle));
        assert_eq!(authority.audit_occupancy(), 0);
        assert_eq!(
            authority.create(expected, Deadline::new(5, 6)),
            Err(KernelStatus::AuditUnavailable)
        );
    }

    #[test]
    fn cumulative_audit_capacity_failure_is_exact_effect_free_and_revalidated() {
        let generation = BootGenerationId::new(1).unwrap();
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(1, &mut waits);
        let expected = binding(
            object(HandleType::Process, 1),
            object(HandleType::Process, 2),
            object(HandleType::Endpoint, 3),
            9,
            Deadline::new(100, 6),
        );
        let source = arena.audit_admission.unwrap().2;
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        authority.create(expected, Deadline::new(1, 6)).unwrap();
        let slots_before = authority.arena.slots;
        let audit_occupancy_before = authority.audit_occupancy();
        let charges_before = authority.arena.charge_slots;
        let source_before = authority.waits.source_snapshot(source).unwrap();
        let sequence_before = authority.arena.next_audit_event_sequence;
        let mut failure = None;

        assert_eq!(
            authority.create_with_audit_failure(expected, None, Deadline::new(2, 6), &mut failure,),
            Err(KernelStatus::AuditUnavailable)
        );
        let failure = failure.unwrap();
        assert_eq!(failure.generation(), generation);
        assert_eq!(failure.capacity(), 1);
        assert_eq!(failure.attempted_sequence(), 2);
        assert!(authority.arena.slots == slots_before);
        assert_eq!(authority.audit_occupancy(), audit_occupancy_before);
        assert!(authority.arena.charge_slots == charges_before);
        assert_eq!(authority.waits.source_snapshot(source), Ok(source_before));
        assert_eq!(authority.arena.next_audit_event_sequence, sequence_before);
        assert_eq!(
            authority.revalidate_audit_capacity_failure(&failure),
            Ok(())
        );

        let mut reused = Some(failure);
        let invalid = InvocationBinding {
            deadline: Deadline::new(2, 6),
            ..expected
        };
        assert_eq!(
            authority.create_with_audit_failure(invalid, None, Deadline::new(2, 6), &mut reused,),
            Err(KernelStatus::DeadlineExceeded)
        );
        assert_eq!(reused, None);
        authority.waits.destroy_source(source).unwrap();
        assert_eq!(
            authority.revalidate_audit_capacity_failure(&failure),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn cumulative_audit_capacity_failure_preserves_nonempty_source_for_drain() {
        let generation = BootGenerationId::new(1).unwrap();
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(1, &mut waits);
        let source = arena.audit_admission.unwrap().2;
        let expected = binding(
            object(HandleType::Process, 1),
            object(HandleType::Process, 2),
            object(HandleType::Endpoint, 3),
            9,
            Deadline::new(100, 6),
        );
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);

        let invocation = authority.create(expected, Deadline::new(1, 6)).unwrap();
        authority
            .publish_dispatched(invocation, Deadline::new(2, 6))
            .unwrap();
        authority.cancel(invocation, Deadline::new(3, 6)).unwrap();
        let prepared = authority.prepare_terminal_audit_drain().unwrap();
        let record_before = *prepared.record();
        let slots_before = authority.arena.slots;
        let occupancy_before = authority.audit_occupancy();
        let source_before = authority.waits.source_snapshot(source).unwrap();
        let sequence_before = authority.arena.next_audit_event_sequence;
        assert_eq!(source_before, (1, AUDIT_RECORD_READABLE));
        assert_eq!(occupancy_before, 1);
        assert_eq!(sequence_before, 2);

        let mut failure = None;
        assert_eq!(
            authority.create_with_audit_failure(expected, None, Deadline::new(4, 6), &mut failure,),
            Err(KernelStatus::AuditUnavailable)
        );
        let failure = failure.unwrap();
        assert_eq!(failure.generation(), generation);
        assert_eq!(failure.capacity(), 1);
        assert_eq!(failure.attempted_sequence(), 2);
        assert!(authority.arena.slots == slots_before);
        assert_eq!(authority.audit_occupancy(), occupancy_before);
        assert_eq!(authority.waits.source_snapshot(source), Ok(source_before));
        assert_eq!(authority.arena.next_audit_event_sequence, sequence_before);
        assert_eq!(
            authority.revalidate_audit_capacity_failure(&failure),
            Ok(())
        );
        authority
            .revalidate_terminal_audit_drain(&prepared)
            .unwrap();
        assert_eq!(
            authority.commit_terminal_audit_drain(prepared),
            record_before
        );
        assert_eq!(authority.audit_occupancy(), 0);
        assert_eq!(authority.waits.source_snapshot(source), Ok((1, 0)));
        assert_eq!(authority.arena.next_audit_event_sequence, sequence_before);
    }

    #[test]
    fn undrained_audit_capsules_backpressure_without_refunding_the_window() {
        let mut waits = Core::new();
        let mut arena = InvocationArena::<1>::with_audit_capacity_for_test(2, &mut waits);
        let source = arena.audit_admission.unwrap().2;
        let expected = binding(
            object(HandleType::Process, 1),
            object(HandleType::Process, 2),
            object(HandleType::Endpoint, 3),
            9,
            Deadline::new(100, 6),
        );
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let first = authority.create(expected, Deadline::new(1, 6)).unwrap();
        authority
            .publish_dispatched(first, Deadline::new(2, 6))
            .unwrap();
        authority.cancel(first, Deadline::new(3, 6)).unwrap();
        authority.release(first);

        let slots = authority.arena.slots;
        let InvocationAuditSlot::Terminal(capsule) = authority.arena.audit_slots[0] else {
            panic!("the completed invocation must retain its undrained record");
        };
        let window = authority.arena.audit_window;
        let charges = authority.arena.charge_slots;
        let readiness = authority.waits.source_snapshot(source).unwrap();
        let mut failure = None;
        assert_eq!(
            authority.create_with_audit_failure(expected, None, Deadline::new(4, 6), &mut failure),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(failure, None);
        assert!(authority.arena.slots == slots);
        assert!(matches!(
            authority.arena.audit_slots[0],
            InvocationAuditSlot::Terminal(record) if record == capsule
        ));
        assert!(authority.arena.audit_window == window);
        assert!(authority.arena.charge_slots == charges);
        assert_eq!(authority.arena.next_audit_event_sequence, 2);
        assert_eq!(authority.waits.source_snapshot(source), Ok(readiness));

        assert_eq!(
            authority
                .take_terminal_audit()
                .unwrap()
                .context
                .audit_trace
                .sequence,
            1
        );
        let second = authority.create(expected, Deadline::new(5, 6)).unwrap();
        authority
            .publish_dispatched(second, Deadline::new(6, 6))
            .unwrap();
        authority.cancel(second, Deadline::new(7, 6)).unwrap();
        authority.release(second);
        // The full cumulative window takes precedence even when the capsule is also occupied.
        assert_eq!(
            authority.create_with_audit_failure(expected, None, Deadline::new(8, 6), &mut failure),
            Err(KernelStatus::AuditUnavailable)
        );
        let full = failure.unwrap();
        assert_eq!(full.capacity(), 2);
        assert_eq!(full.acknowledged_cut(), 0);
        assert_eq!(full.attempted_sequence(), 3);
        assert_eq!(
            authority
                .take_terminal_audit()
                .unwrap()
                .context
                .audit_trace
                .sequence,
            2
        );
        assert_eq!(
            authority.create_with_audit_failure(expected, None, Deadline::new(9, 6), &mut failure),
            Err(KernelStatus::AuditUnavailable)
        );
        assert_eq!(failure, Some(full));
    }

    #[test]
    fn non_cumulative_create_rejection_does_not_emit_audit_capacity_failure() {
        let mut waits = Core::new();
        let mut arena = InvocationArena::<1>::with_audit_capacity_for_test(64, &mut waits);
        let expected = binding(
            object(HandleType::Process, 1),
            object(HandleType::Process, 2),
            object(HandleType::Endpoint, 3),
            9,
            Deadline::new(100, 6),
        );
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        authority.create(expected, Deadline::new(1, 6)).unwrap();
        let mut failure = None;
        assert_eq!(
            authority.create_with_audit_failure(expected, None, Deadline::new(2, 6), &mut failure,),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(failure, None);
    }

    #[test]
    fn invalid_audit_admission_state_never_emits_capacity_failure() {
        let expected = binding(
            object(HandleType::Process, 1),
            object(HandleType::Process, 2),
            object(HandleType::Endpoint, 3),
            9,
            Deadline::new(100, 6),
        );
        let stale = AuditCapacityFailure {
            generation: BootGenerationId::new(1).unwrap(),
            capacity: 1,
            acknowledged_cut: 0,
            attempted_sequence: 2,
        };

        let mut waits = Core::new();
        let mut arena = Arena::new();
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let mut failure = Some(stale);
        assert_eq!(
            authority.create_with_audit_failure(expected, None, Deadline::new(1, 6), &mut failure),
            Err(KernelStatus::AuditUnavailable)
        );
        assert_eq!(failure, None);

        for mode in 0..4 {
            let mut waits = Core::new();
            let mut arena = Arena::with_audit_capacity_for_test(4, &mut waits);
            let source = arena.audit_admission.unwrap().2;
            match mode {
                0 => {
                    waits.destroy_source(source).unwrap();
                }
                1 => {
                    waits
                        .publish_readiness(source, AUDIT_RECORD_READABLE)
                        .unwrap();
                }
                2 => arena.next_audit_event_sequence = 0,
                3 => arena.next_audit_event_sequence = u64::MAX,
                _ => unreachable!(),
            }
            let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
            let mut failure = Some(stale);
            assert_eq!(
                authority.create_with_audit_failure(
                    expected,
                    None,
                    Deadline::new(1, 6),
                    &mut failure,
                ),
                Err(KernelStatus::AuditUnavailable),
                "mode {mode}"
            );
            assert_eq!(failure, None, "mode {mode}");
        }
    }

    #[test]
    fn full_terminal_audit_slots_do_not_emit_capacity_failure() {
        let mut waits = Core::new();
        let mut arena = InvocationArena::<2>::with_audit_capacity_for_test(64, &mut waits);
        let expected = binding(
            object(HandleType::Process, 1),
            object(HandleType::Process, 2),
            object(HandleType::Endpoint, 3),
            9,
            Deadline::new(100, 6),
        );
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        for ticks in [1, 3] {
            let invocation = authority.create(expected, Deadline::new(ticks, 6)).unwrap();
            authority
                .publish_dispatched(invocation, Deadline::new(ticks, 6))
                .unwrap();
            authority
                .cancel(invocation, Deadline::new(ticks + 1, 6))
                .unwrap();
            authority.release(invocation);
        }
        assert!(authority
            .arena
            .slots
            .iter()
            .any(|slot| matches!(slot, InvocationSlot::Vacant { .. })));
        assert_eq!(authority.audit_occupancy(), 2);
        let mut failure = None;
        assert_eq!(
            authority.create_with_audit_failure(expected, None, Deadline::new(5, 6), &mut failure,),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(failure, None);
    }

    #[test]
    fn exact_audit_rebind_is_replay_but_change_and_overflow_are_rejected() {
        let generation = BootGenerationId::new(1).unwrap();
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(4, &mut waits);
        arena.next_audit_event_sequence = 3;
        let source = arena.audit_admission.unwrap().2;
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        assert_eq!(
            authority
                .bind_generation_audit_admission(generation, 4)
                .unwrap(),
            source
        );
        assert_eq!(arena.next_audit_event_sequence, 3);
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        assert_eq!(
            authority.bind_generation_audit_admission(generation, 5),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.bind_generation_audit_admission(BootGenerationId::new(2).unwrap(), 4),
            Err(KernelStatus::OperationDenied)
        );
        let mut fresh = Arena::new();
        let mut fresh_waits = Core::new();
        assert_eq!(
            InvocationAuthority::new(&mut fresh, &mut fresh_waits)
                .bind_generation_audit_admission(generation, u64::MAX),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn startup_checkpoint_keeps_one_cut_and_waits_for_original_terminal_drain_ack() {
        let generation = BootGenerationId::new(1).unwrap();
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(3, &mut waits);
        let expected = binding(object(HandleType::Process, 1), object(HandleType::Process, 2),
            object(HandleType::Endpoint, 3), 9, Deadline::new(100, 6));
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let trigger = authority.create(expected, Deadline::new(1, 6)).unwrap();
        authority.publish_dispatched(trigger, Deadline::new(2, 6)).unwrap();
        authority.cancel(trigger, Deadline::new(3, 6)).unwrap();
        // Trigger terminal precedes cut capture. Drain is still required; no fake closure.
        assert_eq!(authority.update_boot_checkpoint(generation, true), Ok([1, 0, 1]));
        assert_eq!(authority.seal_audit_prefix(generation, 1), Err(KernelStatus::WrongState));
        let maintenance = authority.create(expected, Deadline::new(4, 6)).unwrap();
        assert_eq!(authority.update_boot_checkpoint(generation, true), Ok([1, 0, 1]));
        authority.take_terminal_audit().unwrap();
        let prefix = authority.seal_audit_prefix(generation, 1).unwrap();
        assert_eq!(prefix.delivered, 1);
        authority.acknowledge_audit_prefix(generation, 1).unwrap();
        assert_eq!(authority.read_boot_checkpoint(generation), Ok([1, 1, 1]));
        assert_eq!(authority.update_boot_checkpoint(generation, false), Ok([1, 1, 0]));
        assert_eq!(authority.update_boot_checkpoint(generation, true), Ok([1, 1, 1]));
        assert_eq!(authority.read_boot_checkpoint(BootGenerationId::new(2).unwrap()), Err(KernelStatus::StaleHandle));
        // The outstanding maintenance call is after the business cut and cannot move it.
        assert_eq!(authority.read_audit_progress(generation).unwrap().0.cut, 1);
        authority.abort_unpublished_create(maintenance).unwrap();
    }

    #[test]
    fn audit_prefix_requires_closed_creation_order_and_exact_ack_before_reuse() {
        let generation = BootGenerationId::new(1).unwrap();
        let wrong_generation = BootGenerationId::new(2).unwrap();
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(3, &mut waits);
        let expected = binding(
            object(HandleType::Process, 1),
            object(HandleType::Process, 2),
            object(HandleType::Endpoint, 3),
            9,
            Deadline::new(100, 6),
        );
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let first = authority.create(expected, Deadline::new(1, 6)).unwrap();
        let withdrawn = authority.create(expected, Deadline::new(2, 6)).unwrap();
        authority.abort_unpublished_create(withdrawn).unwrap();
        let third = authority.create(expected, Deadline::new(3, 6)).unwrap();
        authority
            .publish_dispatched(third, Deadline::new(4, 6))
            .unwrap();
        authority.cancel(third, Deadline::new(5, 6)).unwrap();
        assert_eq!(authority.take_terminal_audit().unwrap().event.sequence, 3);
        assert_eq!(
            authority.read_audit_progress(generation).unwrap().0.cut,
            0,
            "a later delivered record cannot skip the first pending event"
        );
        assert_eq!(
            authority.seal_audit_prefix(generation, 2),
            Err(KernelStatus::WrongState)
        );
        let mut failure = None;
        assert_eq!(
            authority.create_with_audit_failure(expected, None, Deadline::new(6, 6), &mut failure,),
            Err(KernelStatus::AuditUnavailable)
        );
        assert!(failure.is_some());

        authority
            .publish_dispatched(first, Deadline::new(6, 6))
            .unwrap();
        authority.cancel(first, Deadline::new(7, 6)).unwrap();
        assert_eq!(authority.read_audit_progress(generation).unwrap().0.cut, 0);
        assert_eq!(
            authority.seal_audit_prefix(generation, 1),
            Err(KernelStatus::WrongState),
            "Terminal is not delivered until Drain succeeds"
        );
        assert_eq!(authority.take_terminal_audit().unwrap().event.sequence, 1);
        let (progress, in_flight) = authority.read_audit_progress(generation).unwrap();
        assert_eq!(
            (progress.cut, progress.delivered, progress.withdrawn),
            (3, 2, 1)
        );
        assert_eq!(in_flight, 0);
        assert_eq!(
            authority.read_audit_progress(wrong_generation),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            authority.seal_audit_prefix(generation, 4),
            Err(KernelStatus::InvalidDescriptor)
        );
        let sealed = authority.seal_audit_prefix(generation, 2).unwrap();
        assert_eq!((sealed.cut, sealed.delivered, sealed.withdrawn), (2, 1, 1));
        assert_eq!(authority.seal_audit_prefix(generation, 2), Ok(sealed));
        assert_eq!(
            authority.seal_audit_prefix(generation, 3),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(authority.read_audit_progress(generation).unwrap().1, 2);
        assert_eq!(
            authority.acknowledge_audit_prefix(generation, 3),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            authority.acknowledge_audit_prefix(generation, 2),
            Ok(sealed)
        );
        assert_eq!(
            authority.acknowledge_audit_prefix(generation, 2),
            Ok(sealed)
        );
        authority.release(first);
        authority.release(third);
        let fourth = authority.create(expected, Deadline::new(8, 6)).unwrap();
        assert_eq!(
            authority.call_context(fourth).unwrap().audit_trace.sequence,
            4
        );
        let fifth = authority.create(expected, Deadline::new(9, 6)).unwrap();
        assert_eq!(
            authority.call_context(fifth).unwrap().audit_trace.sequence,
            5
        );
        assert_eq!(
            authority.acknowledge_audit_prefix(generation, 2),
            Ok(sealed)
        );
        let mut failure = None;
        assert_eq!(
            authority
                .create_with_audit_failure(expected, None, Deadline::new(10, 6), &mut failure,),
            Err(KernelStatus::AuditUnavailable),
            "duplicate ack cannot refund the same positions twice"
        );
        let capacity_failure = failure.expect("the exact acknowledged boundary must mint a fact");
        assert_eq!(capacity_failure.generation(), generation);
        assert_eq!(capacity_failure.capacity(), 3);
        assert_eq!(capacity_failure.acknowledged_cut(), 2);
        assert_eq!(capacity_failure.attempted_sequence(), 6);
        assert_eq!(
            authority.revalidate_audit_capacity_failure(&capacity_failure),
            Ok(())
        );
        let wrong_baseline = AuditCapacityFailure {
            acknowledged_cut: 1,
            ..capacity_failure
        };
        assert_eq!(
            authority.revalidate_audit_capacity_failure(&wrong_baseline),
            Err(KernelStatus::StalePermit),
            "the captured cut must match the actual Arena, even with the same attempt and capacity"
        );
        assert_eq!(
            authority.acknowledge_audit_prefix(wrong_generation, 2),
            Err(KernelStatus::StaleHandle)
        );
        let remaining = authority.seal_audit_prefix(generation, 3).unwrap();
        assert_eq!((remaining.delivered, remaining.withdrawn), (1, 0));
        authority.acknowledge_audit_prefix(generation, 3).unwrap();
        assert_eq!(
            authority.revalidate_audit_capacity_failure(&capacity_failure),
            Err(KernelStatus::StalePermit),
            "advancing the acknowledged cut invalidates the old capacity fact"
        );
    }

    #[test]
    fn terminal_audit_drain_skips_active_holes_and_prepare_has_no_effect() {
        let mut waits = Core::new();
        let mut arena = InvocationArena::<2>::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let expected = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);

        assert!(matches!(
            authority.prepare_terminal_audit_drain(),
            Err(KernelStatus::WouldBlock)
        ));
        let active = authority.create(expected, Deadline::new(1, 6)).unwrap();
        authority
            .publish_dispatched(active, Deadline::new(2, 6))
            .unwrap();
        assert!(matches!(
            authority.prepare_terminal_audit_drain(),
            Err(KernelStatus::WouldBlock)
        ));

        let terminal = authority.create(expected, Deadline::new(3, 6)).unwrap();
        authority
            .publish_dispatched(terminal, Deadline::new(4, 6))
            .unwrap();
        authority.cancel(terminal, Deadline::new(5, 6)).unwrap();
        let prepared = authority.prepare_terminal_audit_drain().unwrap();
        assert_eq!(prepared.record().event.sequence, 2);
        assert_eq!(authority.audit_occupancy(), 2);
        authority
            .revalidate_terminal_audit_drain(&prepared)
            .unwrap();
        drop(prepared);
        assert_eq!(authority.audit_occupancy(), 2);

        authority.cancel(active, Deadline::new(6, 6)).unwrap();
        assert_eq!(authority.take_terminal_audit().unwrap().event.sequence, 1);
        assert_eq!(authority.take_terminal_audit().unwrap().event.sequence, 2);
    }

    #[test]
    fn audit_source_publishes_only_first_terminal_and_last_drain_clears_it() {
        let mut waits = Core::new();
        let mut arena = InvocationArena::<2>::with_audit_capacity_for_test(4, &mut waits);
        let audit_source = arena.audit_admission.unwrap().2;
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let first = authority
            .create(
                binding(caller, provider, endpoint, 9, Deadline::new(100, 6)),
                Deadline::new(1, 6),
            )
            .unwrap();
        let second = authority
            .create(
                binding(caller, provider, endpoint, 10, Deadline::new(100, 6)),
                Deadline::new(2, 6),
            )
            .unwrap();
        authority
            .publish_dispatched(first, Deadline::new(3, 6))
            .unwrap();
        authority
            .publish_dispatched(second, Deadline::new(4, 6))
            .unwrap();

        let prepared_first = authority
            .prepare_cancel(first, Deadline::new(5, 6))
            .unwrap();
        assert_eq!(
            prepared_first.audit_wait_event(),
            Some((audit_source, AUDIT_RECORD_READABLE, false))
        );
        authority.commit_terminal(prepared_first);
        assert_eq!(authority.waits.source_snapshot(audit_source), Ok((1, 1)));

        let prepared_second = authority
            .prepare_cancel(second, Deadline::new(6, 6))
            .unwrap();
        assert_eq!(prepared_second.audit_wait_event(), None);
        authority.commit_terminal(prepared_second);
        assert_eq!(authority.waits.source_snapshot(audit_source), Ok((1, 1)));

        let first_drain = authority.prepare_terminal_audit_drain().unwrap();
        assert!(first_drain.has_other_terminal);
        authority.commit_terminal_audit_drain(first_drain);
        assert_eq!(authority.waits.source_snapshot(audit_source), Ok((1, 1)));
        let last_drain = authority.prepare_terminal_audit_drain().unwrap();
        assert!(!last_drain.has_other_terminal);
        authority.commit_terminal_audit_drain(last_drain);
        assert_eq!(authority.waits.source_snapshot(audit_source), Ok((1, 0)));
    }

    #[test]
    fn prepared_last_audit_drain_stales_when_another_terminal_arrives() {
        let mut waits = Core::new();
        let mut arena = InvocationArena::<2>::with_audit_capacity_for_test(4, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let first = authority
            .create(
                binding(caller, provider, endpoint, 9, Deadline::new(100, 6)),
                Deadline::new(1, 6),
            )
            .unwrap();
        let second = authority
            .create(
                binding(caller, provider, endpoint, 10, Deadline::new(100, 6)),
                Deadline::new(2, 6),
            )
            .unwrap();
        authority
            .publish_dispatched(first, Deadline::new(3, 6))
            .unwrap();
        authority
            .publish_dispatched(second, Deadline::new(4, 6))
            .unwrap();
        authority.cancel(first, Deadline::new(5, 6)).unwrap();
        let stale = authority.prepare_terminal_audit_drain().unwrap();
        assert!(!stale.has_other_terminal);
        authority.cancel(second, Deadline::new(6, 6)).unwrap();
        assert_eq!(
            authority.revalidate_terminal_audit_drain(&stale),
            Err(KernelStatus::StalePermit)
        );
    }

    #[test]
    fn stale_terminal_audit_drain_cannot_consume_reused_slot() {
        let mut waits = Core::new();
        let mut arena = InvocationArena::<1>::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let expected = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);

        let first = authority.create(expected, Deadline::new(1, 6)).unwrap();
        authority
            .publish_dispatched(first, Deadline::new(2, 6))
            .unwrap();
        authority.cancel(first, Deadline::new(3, 6)).unwrap();
        let stale = authority.prepare_terminal_audit_drain().unwrap();

        assert_eq!(authority.take_terminal_audit().unwrap(), *stale.record());
        assert_eq!(
            authority.revalidate_terminal_audit_drain(&stale),
            Err(KernelStatus::StalePermit)
        );
        authority.release(first);
        let replacement = authority.create(expected, Deadline::new(4, 6)).unwrap();
        authority
            .publish_dispatched(replacement, Deadline::new(5, 6))
            .unwrap();
        authority.cancel(replacement, Deadline::new(6, 6)).unwrap();

        assert_eq!(
            authority.revalidate_terminal_audit_drain(&stale),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(authority.audit_occupancy(), 1);
        assert_eq!(authority.take_terminal_audit().unwrap().event.sequence, 2);
        assert_eq!(authority.audit_occupancy(), 0);
    }

    #[test]
    fn terminal_audit_drain_commit_releases_capacity_for_reuse() {
        let mut waits = Core::new();
        let mut arena = InvocationArena::<1>::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let expected = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);

        let invocation = authority.create(expected, Deadline::new(1, 6)).unwrap();
        authority
            .publish_dispatched(invocation, Deadline::new(2, 6))
            .unwrap();
        authority.cancel(invocation, Deadline::new(3, 6)).unwrap();
        let prepared = authority.prepare_terminal_audit_drain().unwrap();
        let expected_record = *prepared.record();
        authority
            .revalidate_terminal_audit_drain(&prepared)
            .unwrap();
        assert_eq!(
            authority.commit_terminal_audit_drain(prepared),
            expected_record
        );
        assert_eq!(authority.audit_occupancy(), 0);
        authority.release(invocation);
        assert!(authority.create(expected, Deadline::new(4, 6)).is_ok());
    }

    #[test]
    fn audit_capsule_is_reserved_before_dispatch_and_survives_invocation_reclaim() {
        let mut waits = Core::new();
        let mut arena = InvocationArena::<1>::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let expected = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);

        let invocation = authority.create(expected, Deadline::new(1, 6)).unwrap();
        let call = authority.call_id(invocation).unwrap();
        assert_eq!(authority.audit_occupancy(), 1);
        assert_eq!(
            authority.cancel(invocation, Deadline::new(2, 6)),
            Err(KernelStatus::OperationDenied)
        );
        assert!(authority.is_pending(invocation).unwrap());
        authority
            .publish_dispatched(invocation, Deadline::new(2, 6))
            .unwrap();
        authority
            .mark_received(invocation, Deadline::new(3, 6))
            .unwrap();
        authority
            .reply(
                invocation,
                reply_authority(provider, endpoint, 9),
                Deadline::new(4, 6),
                12,
                [0xAAAA, 0xBBBB],
                0,
            )
            .unwrap();
        authority.release(invocation);
        assert_eq!(authority.result(invocation), Err(KernelStatus::StaleHandle));
        assert_eq!(authority.audit_occupancy(), 1);
        assert_eq!(
            authority.create(expected, Deadline::new(5, 6)),
            Err(KernelStatus::WouldBlock)
        );

        let record = authority.take_terminal_audit().unwrap();
        assert_eq!(record.context.call, call);
        assert_eq!(record.provider, InvocationProviderIdentity::Local(sealed(provider)));
        assert_eq!(record.endpoint, endpoint);
        assert_eq!(record.endpoint_epoch, 9);
        assert_eq!(record.provider_package_instance_id, [3, 0]);
        assert_eq!(record.provider_workspace_id, [2, 0]);
        assert_eq!(record.interface_id, [7, 0]);
        assert_eq!(record.interface_revision, 1);
        assert_eq!(record.operation_set_id, 10);
        assert_eq!(record.invocation_policy_id, 11);
        assert_eq!(record.policy_set_digest.bytes(), [0xA5; 32]);
        assert_eq!(record.operation, OperationId(7));
        assert_eq!(record.operation_units, 1);
        assert_eq!(record.mode, InvokeMode::Start);
        assert_eq!(record.context.budget, expected.policy.reservation);
        assert_eq!(record.request_attachment_count, 0);
        assert_eq!(record.dispatched_at, Deadline::new(2, 6));
        assert_eq!(record.received_at, Some(Deadline::new(3, 6)));
        assert_eq!(record.terminal_at, Deadline::new(4, 6));
        assert_eq!(record.outcome.transport, KernelStatus::Success);
        assert_eq!(record.outcome.provider_status, 12);
        assert_eq!(record.outcome.result_attachment_count, 0);
        assert_eq!(authority.audit_occupancy(), 0);
        assert_eq!(
            authority.take_terminal_audit(),
            Err(KernelStatus::WouldBlock)
        );

        let next = authority.create(expected, Deadline::new(5, 6)).unwrap();
        assert_eq!(
            authority.call_context(next).unwrap().audit_trace.sequence,
            2
        );
    }

    #[test]
    fn ordinary_system_terminal_audit_projects_all_identities_and_rejects_aliases_without_consuming(
    ) {
        use crate::lifecycle::{AssemblyRevision, PackageInstanceId};
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut expected = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        let system = |mut identity: SealedCaller| {
            let PermitIssuer::Assembler { assembly } = identity.issuer else {
                unreachable!()
            };
            identity.subject = ExecutionSubject::System {
                assembly,
                package_instance: identity.package_instance,
            };
            identity
        };
        expected.caller = InvocationCallerIdentity::Local(system(expected.caller.local().unwrap()));
        expected.audit.provider_identity = InvocationProviderIdentity::Local(system(expected.audit.provider_identity.local().unwrap()));
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        for provider_alias in [false, true] {
            let mut bad = expected;
            if provider_alias {
                let mut identity = bad.audit.provider_identity.local().unwrap();
                identity.issuer = PermitIssuer::Assembler { assembly: AssemblyRevision::new(6).unwrap() };
                bad.audit.provider_identity = InvocationProviderIdentity::Local(identity);
            } else {
                let mut identity = bad.caller.local().unwrap();
                identity.issuer = PermitIssuer::Assembler { assembly: AssemblyRevision::new(6).unwrap() };
                bad.caller = InvocationCallerIdentity::Local(identity);
            }
            assert_eq!(
                authority.create(bad, Deadline::new(1, 6)),
                Err(KernelStatus::InvalidDescriptor)
            );
            assert_eq!(authority.audit_occupancy(), 0);
        }
        let invocation = authority.create(expected, Deadline::new(1, 6)).unwrap();
        authority
            .publish_dispatched(invocation, Deadline::new(2, 6))
            .unwrap();
        authority.cancel(invocation, Deadline::new(3, 6)).unwrap();
        let prepared = authority.prepare_terminal_audit_drain().unwrap();
        let wire = prepared.record().to_wire_record().unwrap();
        for identity in [
            wire.origin,
            wire.current_sender,
            wire.charge_owner,
            wire.provider,
        ] {
            assert_eq!(
                identity.subject_kind,
                shared::kernel_abi::ReceivedSubjectKind::System
            );
            assert!(identity.is_well_formed());
        }
        for position in 0..4 {
            let mut malformed = *prepared.record();
            if position == 3 {
                let mut identity = malformed.provider.local().unwrap();
                identity.package_instance = PackageInstanceId::new(4).unwrap();
                malformed.provider = InvocationProviderIdentity::Local(identity);
            } else {
                let caller = match position {
                    0 => &mut malformed.context.origin,
                    1 => &mut malformed.context.current_sender,
                    _ => &mut malformed.context.charge_owner,
                };
                let mut identity = caller.local().unwrap();
                identity.package_instance = PackageInstanceId::new(4).unwrap();
                *caller = InvocationCallerIdentity::Local(identity);
            }
            assert_eq!(
                malformed.to_wire_record(),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        authority
            .revalidate_terminal_audit_drain(&prepared)
            .unwrap();
        assert_eq!(authority.audit_occupancy(), 1);
    }

    #[test]
    fn prepared_start_audit_projects_to_complete_canonical_wire_record() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut expected = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        expected.invocation_grant = InvocationGrantDigest::from_authority([0xB6; 32]);
        expected.audit.policy_set_digest = PolicySetDigest::from_authority([0xC7; 32]);
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let invocation = authority.create(expected, Deadline::new(1, 6)).unwrap();
        authority
            .publish_dispatched(invocation, Deadline::new(2, 6))
            .unwrap();
        authority
            .mark_received(invocation, Deadline::new(3, 6))
            .unwrap();
        authority
            .reply(
                invocation,
                reply_authority(provider, endpoint, 9),
                Deadline::new(4, 6),
                12,
                [0; 2],
                1,
            )
            .unwrap();

        let prepared = authority.prepare_terminal_audit_drain().unwrap();
        let wire = prepared.record().to_wire_record().unwrap();
        let mut bytes = [0u8; shared::audit_record::INVOCATION_AUDIT_RECORD_BYTES];
        wire.encode_into(&mut bytes).unwrap();
        let decoded = WireInvocationAuditRecord::decode(&bytes).unwrap();
        assert_eq!(decoded, wire);
        assert_eq!((decoded.event_clock_epoch, decoded.event_sequence), (6, 1));
        assert_eq!((decoded.call_slot, decoded.call_generation), (0, 1));
        let caller_identity = sealed(caller).received_identity().unwrap();
        assert_eq!(decoded.origin, caller_identity);
        assert_eq!(decoded.current_sender, caller_identity);
        assert_eq!(decoded.charge_owner, caller_identity);
        assert_eq!(
            decoded.provider,
            sealed(provider).received_identity().unwrap()
        );
        assert_eq!(decoded.caller_table_digest, expected.caller_table.unwrap().bytes());
        assert_eq!(decoded.invocation_grant_digest, [0xB6; 32]);
        assert_eq!((decoded.delegation_depth, decoded.delegation_limit), (0, 4));
        assert_eq!(decoded.parent_call, None);
        assert_eq!(
            decoded.delegation_chain_digest,
            prepared.record().context.delegation.digest
        );
        assert_eq!(
            (
                decoded.reservation_cpu_ticks,
                decoded.reservation_resident_pages,
                decoded.reservation_io_bytes,
                decoded.reservation_io_queue_entries,
            ),
            (10, 1, 64, 1)
        );
        assert_eq!(
            (
                decoded.audit_trace_clock_epoch,
                decoded.audit_trace_sequence
            ),
            (6, 1)
        );
        assert_eq!(
            decoded.context_deadline,
            shared::kernel_abi::AbsoluteDeadline::new(100, 6)
        );
        assert_eq!(
            (decoded.revocation_authority, decoded.revocation_epoch),
            (9, 1)
        );
        assert_eq!(decoded.endpoint_kind, HandleType::Endpoint);
        assert_eq!(
            (
                decoded.endpoint_slot,
                decoded.endpoint_generation,
                decoded.endpoint_epoch
            ),
            (3, 1, 9)
        );
        assert_eq!(decoded.provider_package_instance_id, [3, 0]);
        assert_eq!(decoded.provider_workspace_id, [2, 0]);
        assert_eq!(decoded.interface_id, [7, 0]);
        assert_eq!(decoded.interface_revision, 1);
        assert_eq!(decoded.operation_id, 7);
        assert_eq!(decoded.operation_set_id, 10);
        assert_eq!(decoded.invocation_policy_id, 11);
        assert_eq!(decoded.policy_set_digest, [0xC7; 32]);
        assert_eq!(decoded.operation_units, 1);
        assert_eq!(decoded.mode, InvokeMode::Start);
        assert_eq!(
            (
                decoded.request_attachment_count,
                decoded.result_attachment_count
            ),
            (0, 1)
        );
        assert_eq!(
            decoded.dispatched_at,
            shared::kernel_abi::AbsoluteDeadline::new(2, 6)
        );
        assert_eq!(
            decoded.received_at,
            Some(shared::kernel_abi::AbsoluteDeadline::new(3, 6))
        );
        assert_eq!(
            decoded.terminal_at,
            shared::kernel_abi::AbsoluteDeadline::new(4, 6)
        );
        assert_eq!(decoded.transport, KernelStatus::Success);
        assert_eq!(decoded.provider_status, 12);
        authority
            .revalidate_terminal_audit_drain(&prepared)
            .unwrap();
        assert_eq!(authority.audit_occupancy(), 1);
    }

    #[test]
    fn prepared_send_audit_projects_absent_received_time_without_consuming_source() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut send = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        send.expects_reply = false;
        send.audit.mode = InvokeMode::Send;
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let invocation = authority.create(send, Deadline::new(1, 6)).unwrap();
        authority
            .publish_dispatched(invocation, Deadline::new(2, 6))
            .unwrap();
        authority
            .complete_one_way(invocation, Deadline::new(3, 6))
            .unwrap();

        let prepared = authority.prepare_terminal_audit_drain().unwrap();
        let wire = prepared.record().to_wire_record().unwrap();
        let mut bytes = [0u8; shared::audit_record::INVOCATION_AUDIT_RECORD_BYTES];
        wire.encode_into(&mut bytes).unwrap();
        assert_eq!(WireInvocationAuditRecord::decode(&bytes).unwrap(), wire);
        assert_eq!(wire.mode, InvokeMode::Send);
        assert_eq!(wire.received_at, None);
        assert_eq!(wire.transport, KernelStatus::Success);
        authority
            .revalidate_terminal_audit_drain(&prepared)
            .unwrap();
        assert_eq!(authority.audit_occupancy(), 1);
    }

    #[test]
    fn invalid_process_kind_rejects_wire_projection_without_consuming_source() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let expected = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let invocation = authority.create(expected, Deadline::new(1, 6)).unwrap();
        authority
            .publish_dispatched(invocation, Deadline::new(2, 6))
            .unwrap();
        authority.cancel(invocation, Deadline::new(3, 6)).unwrap();

        let prepared = authority.prepare_terminal_audit_drain().unwrap();
        for identity_index in 0..4 {
            let mut forged = *prepared.record();
            match identity_index {
                0..=2 => {
                    let caller = match identity_index {
                        0 => &mut forged.context.origin,
                        1 => &mut forged.context.current_sender,
                        _ => &mut forged.context.charge_owner,
                    };
                    let mut identity = caller.local().unwrap();
                    identity.process.kind = HandleType::Thread;
                    *caller = InvocationCallerIdentity::Local(identity);
                }
                3 => {
                    let mut provider = forged.provider.local().unwrap();
                    provider.process.kind = HandleType::Thread;
                    forged.provider = InvocationProviderIdentity::Local(provider);
                }
                _ => unreachable!(),
            }
            assert_eq!(
                forged.to_wire_record(),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        let mut zero_generation = *prepared.record();
        let mut provider = zero_generation.provider.local().unwrap();
        provider.process.generation = 0;
        zero_generation.provider = InvocationProviderIdentity::Local(provider);
        assert_eq!(
            zero_generation.to_wire_record(),
            Err(KernelStatus::InvalidDescriptor)
        );
        authority
            .revalidate_terminal_audit_drain(&prepared)
            .unwrap();
        assert_eq!(authority.audit_occupancy(), 1);
    }

    #[test]
    fn live_audit_binding_survives_terminal_audit_drain_and_rejects_stale_generation() {
        let mut waits = Core::new();
        let mut arena = InvocationArena::<1>::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let expected = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        let expected_audit = expected.audit;
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);

        let invocation = authority.create(expected, Deadline::new(1, 6)).unwrap();
        assert_eq!(authority.audit_binding(invocation), Ok(expected_audit));
        authority
            .publish_dispatched(invocation, Deadline::new(2, 6))
            .unwrap();
        authority
            .mark_received(invocation, Deadline::new(3, 6))
            .unwrap();
        authority
            .reply(
                invocation,
                reply_authority(provider, endpoint, 9),
                Deadline::new(4, 6),
                12,
                [0xAAAA, 0xBBBB],
                0,
            )
            .unwrap();

        let record = authority.take_terminal_audit().unwrap();
        assert_eq!(authority.audit_binding(invocation), Ok(expected_audit));
        assert_eq!(record.provider, expected_audit.provider_identity);
        assert_eq!(
            record.provider_package_instance_id,
            expected_audit.provider_package_instance_id
        );
        assert_eq!(
            record.provider_workspace_id,
            expected_audit.provider_workspace_id
        );
        assert_eq!(record.interface_id, expected_audit.interface_id);
        assert_eq!(record.interface_revision, expected_audit.interface_revision);
        assert_eq!(record.operation_set_id, expected_audit.operation_set_id);
        assert_eq!(
            record.invocation_policy_id,
            expected_audit.invocation_policy_id
        );
        assert_eq!(record.policy_set_digest, expected_audit.policy_set_digest);
        assert_eq!(record.mode, expected_audit.mode);

        authority.release(invocation);
        assert_eq!(
            authority.audit_binding(invocation),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn per_origin_resource_reservation_cannot_be_bypassed_by_another_process() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let sibling_process = object(HandleType::Process, 4);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut limited = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        limited.policy.per_origin_outstanding_limit = 1;
        limited.policy.per_origin_budget_limit = InvocationBudgetSet::new(20, 2, 128, 2);
        let mut sibling = limited;
        sibling.caller = InvocationCallerIdentity::Local(sealed(sibling_process));
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);

        let first = authority.create(limited, Deadline::new(1, 6)).unwrap();
        assert_eq!(
            authority.create(sibling, Deadline::new(2, 6)),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(authority.audit_occupancy(), 1);
        authority
            .publish_dispatched(first, Deadline::new(2, 6))
            .unwrap();
        authority.cancel(first, Deadline::new(3, 6)).unwrap();
        authority.release(first);

        let after_terminal = authority.create(sibling, Deadline::new(4, 6)).unwrap();
        assert_eq!(
            authority
                .call_context(after_terminal)
                .unwrap()
                .audit_trace
                .sequence,
            2
        );
        authority.abort_unpublished_create(after_terminal).unwrap();

        let mut dimension_limited = limited;
        dimension_limited.policy.per_origin_outstanding_limit = 2;
        dimension_limited.policy.per_origin_budget_limit = limited.policy.reservation;
        let mut dimension_sibling = dimension_limited;
        dimension_sibling.caller = InvocationCallerIdentity::Local(sealed(sibling_process));
        let dimension_first = authority
            .create(dimension_limited, Deadline::new(5, 6))
            .unwrap();

        let mut inconsistent = dimension_sibling;
        inconsistent.policy.per_origin_budget_limit = InvocationBudgetSet::new(20, 2, 128, 2);
        assert_eq!(
            authority.create(inconsistent, Deadline::new(6, 6)),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.create(dimension_sibling, Deadline::new(6, 6)),
            Err(KernelStatus::ResourceExhausted)
        );
        authority.abort_unpublished_create(dimension_first).unwrap();
        assert_eq!(authority.audit_occupancy(), 1);
    }

    #[test]
    fn closing_last_user_handle_does_not_cancel_pending_work() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let invocation = authority
            .create(
                binding(caller, provider, endpoint, 1, Deadline::new(50, 2)),
                Deadline::new(1, 2),
            )
            .unwrap();
        authority
            .publish_dispatched(invocation, Deadline::new(1, 2))
            .unwrap();

        authority.release(invocation);
        assert_eq!(authority.reference_count(invocation), Ok(1));
        assert!(authority
            .reply(
                invocation,
                reply_authority(provider, endpoint, 1),
                Deadline::new(10, 2),
                0,
                [7, 8],
                0,
            )
            .unwrap()
            .as_slice()
            .is_empty());
        assert_eq!(authority.result(invocation), Err(KernelStatus::StaleHandle));
    }

    #[test]
    fn cancel_deadline_and_provider_death_each_win_one_terminal_transition() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let unrelated_caller = object(HandleType::Process, 4);
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let cancelled = authority
            .create(
                binding(caller, provider, endpoint, 1, Deadline::new(100, 5)),
                Deadline::new(1, 5),
            )
            .unwrap();
        let expired = authority
            .create(
                binding(caller, provider, endpoint, 1, Deadline::new(20, 5)),
                Deadline::new(1, 5),
            )
            .unwrap();
        let dead = authority
            .create(
                binding(caller, provider, endpoint, 1, Deadline::new(100, 5)),
                Deadline::new(1, 5),
            )
            .unwrap();

        authority
            .publish_dispatched(cancelled, Deadline::new(1, 5))
            .unwrap();
        authority
            .publish_dispatched(expired, Deadline::new(1, 5))
            .unwrap();
        authority
            .publish_dispatched(dead, Deadline::new(1, 5))
            .unwrap();
        assert_eq!(authority.has_caller_invocations(caller), Ok(true));
        assert_eq!(authority.has_caller_invocations(unrelated_caller), Ok(false));

        authority.cancel(cancelled, Deadline::new(2, 5)).unwrap();
        assert_eq!(
            authority.result(cancelled).unwrap().transport,
            KernelStatus::Cancelled
        );
        assert_eq!(
            authority.cancel(cancelled, Deadline::new(3, 5)),
            Err(KernelStatus::AlreadyCompleted)
        );
        authority
            .expire_if_due(expired, Deadline::new(20, 5))
            .unwrap();
        assert_eq!(
            authority.result(expired).unwrap().transport,
            KernelStatus::DeadlineExceeded
        );
        authority
            .provider_died(provider, Deadline::new(21, 5))
            .unwrap();
        assert_eq!(
            authority.result(dead).unwrap().transport,
            KernelStatus::ProviderDead
        );
        assert_eq!(
            authority.result(cancelled).unwrap().transport,
            KernelStatus::Cancelled
        );
        // The terminal result remains a caller obligation until its retained row is released.
        assert_eq!(authority.has_caller_invocations(caller), Ok(true));
        assert_eq!(authority.has_caller_invocations(unrelated_caller), Ok(false));

        authority.release(cancelled);
        authority.release(expired);
        authority.release(dead);
        assert_eq!(authority.has_caller_invocations(caller), Ok(false));
    }

    #[test]
    fn cancel_at_or_after_operation_deadline_uses_deadline_terminal() {
        for (now, expected) in [
            (Deadline::new(30, 5), KernelStatus::DeadlineExceeded),
            (Deadline::new(31, 5), KernelStatus::DeadlineExceeded),
            (Deadline::new(20, 6), KernelStatus::ClockEpochMismatch),
        ] {
            let mut waits = Core::new();
            let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
            let caller = object(HandleType::Process, 1);
            let provider = object(HandleType::Process, 2);
            let endpoint = object(HandleType::Endpoint, 3);
            let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
            let invocation = authority
                .create(
                    binding(caller, provider, endpoint, 1, Deadline::new(30, 5)),
                    Deadline::new(1, 5),
                )
                .unwrap();
            authority
                .publish_dispatched(invocation, Deadline::new(1, 5))
                .unwrap();

            let prepared = authority.prepare_cancel(invocation, now).unwrap();
            drop(prepared);
            assert_eq!(authority.is_pending(invocation), Ok(true));
            let prepared = authority.prepare_cancel(invocation, now).unwrap();
            authority.commit_terminal(prepared);
            assert_eq!(authority.result(invocation).unwrap().transport, expected);
            assert_eq!(
                authority.cancel(invocation, now),
                Err(KernelStatus::AlreadyCompleted)
            );
            authority.release(invocation);
        }
    }

    #[test]
    fn forged_reply_context_and_missing_wait_right_are_effect_free() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let invocation = authority
            .create(
                binding(caller, provider, endpoint, 9, Deadline::new(100, 6)),
                Deadline::new(1, 6),
            )
            .unwrap();
        authority
            .publish_dispatched(invocation, Deadline::new(1, 6))
            .unwrap();

        assert_eq!(
            authority.reply(
                invocation,
                reply_authority(object(HandleType::Process, 8), endpoint, 9),
                Deadline::new(2, 6),
                0,
                [0; 2],
                0,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.reply(
                invocation,
                reply_authority(provider, endpoint, 10),
                Deadline::new(2, 6),
                0,
                [0; 2],
                0,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(authority.result(invocation), Err(KernelStatus::WouldBlock));
        assert_eq!(
            authority.resolve_wait_source(invocation, Rights::NONE, INVOCATION_TERMINAL),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.resolve_wait_source(invocation, INVOCATION_WAIT, 2),
            Err(KernelStatus::InvalidDescriptor)
        );

        authority.release(invocation);
        authority
            .provider_died(provider, Deadline::new(3, 6))
            .unwrap();
        assert_eq!(authority.result(invocation), Err(KernelStatus::StaleHandle));
    }

    #[test]
    fn one_way_create_holds_only_continuation_and_cannot_be_replied() {
        let mut waits = Core::new();
        let mut arena = Arena::with_audit_capacity_for_test(64, &mut waits);
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let mut send = binding(caller, provider, endpoint, 3, Deadline::new(50, 2));
        send.expects_reply = false;
        send.audit.mode = InvokeMode::Send;
        let invocation = authority.create(send, Deadline::new(1, 2)).unwrap();
        assert_eq!(authority.reference_count(invocation), Ok(1));
        assert!(!authority.expects_reply(invocation).unwrap());
        assert_eq!(
            authority.reply(
                invocation,
                reply_authority(provider, endpoint, 3),
                Deadline::new(2, 2),
                0,
                [1, 2],
                0,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert!(authority.is_pending(invocation).unwrap());
        authority.retain(invocation).unwrap();
        assert_eq!(
            authority.abort_unpublished_create(invocation),
            Err(KernelStatus::OperationDenied)
        );
        authority.release(invocation);
        authority.abort_unpublished_create(invocation).unwrap();
        assert_eq!(authority.audit_occupancy(), 0);
        assert_eq!(
            authority.reference_count(invocation),
            Err(KernelStatus::StaleHandle)
        );

        let mut live = binding(caller, provider, endpoint, 4, Deadline::new(50, 2));
        live.expects_reply = false;
        live.audit.mode = InvokeMode::Send;
        let queued = authority.create(live, Deadline::new(1, 2)).unwrap();
        authority.retain(queued).unwrap();
        authority
            .publish_dispatched(queued, Deadline::new(1, 2))
            .unwrap();
        assert!(authority
            .complete_one_way(queued, Deadline::new(2, 2))
            .unwrap()
            .as_slice()
            .is_empty());
        assert_eq!(
            authority.result(queued).unwrap().transport,
            KernelStatus::Success
        );
        authority.release(queued);
        assert_eq!(authority.result(queued), Err(KernelStatus::StaleHandle));
    }

    #[test]
    fn audit_stream_materialization_activation_and_release_are_generation_scoped() {
        let mut waits = Core::new();
        let mut arena = Arena::new();
        let generation = BootGenerationId::new(7).unwrap();
        let role = RootRoleId::new(9).unwrap();
        let process = object(HandleType::Process, 1);
        let lifecycle_epoch = LifecycleEpoch::new(3).unwrap();
        let address_space = AddressSpaceId::new(4, 1).unwrap();
        let table = crate::capability::HandleTable::<1>::new().snapshot_id();
        let object = arena
            .mint_audit_stream(
                generation,
                2,
                role,
                process,
                lifecycle_epoch,
                address_space,
                64,
            )
            .unwrap();
        assert_eq!(
            arena.resolve_wait_source(
                object,
                Rights::from_bits(AUDIT_STREAM_RIGHT_WAIT),
                AUDIT_STREAM_READABLE
            ),
            Err(KernelStatus::StaleHandle)
        );
        arena
            .commit_audit_initial_table_binding(object, table)
            .unwrap();
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        assert_eq!(
            authority
                .preflight_audit_stream_activation(
                    object,
                    generation,
                    2,
                    RootRoleId::new(10).unwrap(),
                    process,
                    lifecycle_epoch,
                    address_space,
                    table,
                )
                .err(),
            Some(KernelStatus::OperationDenied)
        );
        let prepared = authority
            .preflight_audit_stream_activation(
                object,
                generation,
                2,
                role,
                process,
                lifecycle_epoch,
                address_space,
                table,
            )
            .unwrap();
        let start = audit_start_fact(process, generation, role, lifecycle_epoch, address_space);
        let live = authority.commit_audit_stream_activation(prepared, start);
        let source = authority
            .authorize_audit_stream(object, &start, generation, 2, role, table)
            .unwrap();
        assert_eq!(
            authority.resolve_wait_source(
                object,
                Rights::from_bits(AUDIT_STREAM_RIGHT_WAIT),
                AUDIT_STREAM_READABLE
            ),
            Ok(source)
        );
        let mut wrong_start = start;
        wrong_start.start_commit_sequence += 1;
        assert_eq!(
            authority.authorize_audit_stream(object, &wrong_start, generation, 2, role, table),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(live, object);
        authority.release(object);
        assert_eq!(
            authority.current_revocation(object),
            Err(KernelStatus::StaleHandle)
        );
        assert!(authority.waits.source_snapshot(source).is_ok());
        assert_eq!(
            authority.arena.mint_audit_stream(
                generation,
                2,
                role,
                process,
                lifecycle_epoch,
                address_space,
                64,
            ),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn audit_stream_authority_survives_unrelated_live_table_mutation() {
        let mut waits = Core::new();
        let mut arena = Arena::new();
        let generation = BootGenerationId::new(7).unwrap();
        let role = RootRoleId::new(9).unwrap();
        let process = object(HandleType::Process, 1);
        let lifecycle_epoch = LifecycleEpoch::new(3).unwrap();
        let address_space = AddressSpaceId::new(4, 1).unwrap();
        let rights = Rights::from_bits(AUDIT_STREAM_RIGHT_WAIT);
        let drain_right = Rights::from_bits(shared::kernel_abi::AUDIT_STREAM_RIGHT_DRAIN);
        let mut table = crate::capability::HandleTable::<2>::new();

        // This object is only a close hook for the unrelated dynamic File in this unit test.
        // InvocationArena owns AuditStream, not File, so it cannot be the close provider here.
        struct OrdinaryFileCloseHook {
            releases: usize,
        }

        impl ObjectAccess for OrdinaryFileCloseHook {
            fn current_revocation(
                &self,
                _object: ObjectRef,
            ) -> Result<RevocationStamp, KernelStatus> {
                Err(KernelStatus::ProviderDead)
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
                Ok(())
            }

            fn release(&mut self, _object: ObjectRef) {
                self.releases += 1;
            }
        }

        // This is the exact sole minted Stream object, installed in the actual table API.
        let stream = arena
            .mint_audit_stream(
                generation,
                2,
                role,
                process,
                lifecycle_epoch,
                address_space,
                64,
            )
            .unwrap();
        let minted_revocation = arena.current_revocation(stream).unwrap();
        let audit_grant = security::GrantCeiling::new(
            security::GrantBounds::new(rights, Deadline::new(100, 3), 1, 0),
            minted_revocation,
        );
        let stream_handle = table.issue(stream, audit_grant).unwrap();
        let original_snapshot = table.snapshot_id();
        arena
            .commit_audit_initial_table_binding(stream, original_snapshot)
            .unwrap();

        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let prepared = authority
            .preflight_audit_stream_activation(
                stream,
                generation,
                2,
                role,
                process,
                lifecycle_epoch,
                address_space,
                original_snapshot,
            )
            .unwrap();
        let start = audit_start_fact(process, generation, role, lifecycle_epoch, address_space);
        assert_eq!(
            authority.commit_audit_stream_activation(prepared, start),
            stream
        );
        let source = authority
            .authorize_audit_stream(stream, &start, generation, 2, role, original_snapshot)
            .unwrap();
        let original_revocation = authority.current_revocation(stream).unwrap();
        let initial_stream_capability = *table
            .resolve(stream_handle, HandleType::AuditStream, rights)
            .unwrap();
        let resolved_grant = table
            .resolve(stream_handle, HandleType::AuditStream, rights)
            .unwrap()
            .grant;
        assert_eq!(
            resolved_grant.permits(
                rights,
                Deadline::new(1, 3),
                1,
                authority.current_revocation(stream).unwrap(),
            ),
            Ok(())
        );
        assert_eq!(
            table
                .resolve(stream_handle, HandleType::AuditStream, drain_right)
                .err(),
            Some(KernelStatus::OperationDenied)
        );
        assert_eq!(
            initial_stream_capability.grant.permits(
                drain_right,
                Deadline::new(1, 3),
                1,
                original_revocation
            ),
            Err(security::GrantUseError::RightsDenied)
        );
        assert_eq!(
            initial_stream_capability.grant.permits(
                rights,
                Deadline::new(101, 3),
                1,
                original_revocation
            ),
            Err(security::GrantUseError::DeadlineExceeded)
        );
        let wrong_revocation =
            RevocationStamp::new(original_revocation.authority, original_revocation.epoch + 1);
        assert_eq!(
            initial_stream_capability.grant.permits(
                rights,
                Deadline::new(1, 3),
                1,
                wrong_revocation
            ),
            Err(security::GrantUseError::Revoked)
        );
        assert_eq!(
            authority.resolve_wait_source(stream, rights, AUDIT_STREAM_READABLE,),
            Ok(source)
        );
        assert_eq!(
            table
                .resolve(stream_handle, HandleType::AuditStream, rights)
                .unwrap()
                .object,
            stream
        );
        assert_eq!(
            table.unique_occupied_handle_for_object(stream).unwrap(),
            Some((stream_handle, initial_stream_capability))
        );

        // The actual final table API rejects a second table-level observation of this linear cap.
        let mut table_objects = OrdinaryFileCloseHook { releases: 0 };
        assert_eq!(
            table.duplicate(
                stream_handle,
                security::GrantBounds::new(rights, Deadline::new(90, 3), 1, 0),
                &mut table_objects,
            ),
            Err(KernelStatus::OperationDenied)
        );

        // Wrong Stream ObjectRef is rejected by the same authority used for runtime reads.
        let wrong_stream =
            ObjectRef::new(HandleType::AuditStream, 0, stream.generation + 1).unwrap();
        assert_eq!(
            authority.authorize_audit_stream(
                wrong_stream,
                &start,
                generation,
                2,
                role,
                original_snapshot,
            ),
            Err(KernelStatus::StaleHandle)
        );

        // Model an ordinary post-start live capability appearing and closing in this same table.
        let dynamic_object = object(HandleType::File, 3);
        let dynamic_grant = security::GrantCeiling::new(
            security::GrantBounds::new(Rights::NONE, Deadline::new(100, 3), 1, 0),
            RevocationStamp::new(0, 0),
        );
        let dynamic_handle = table.issue(dynamic_object, dynamic_grant).unwrap();
        assert!(table
            .resolve(dynamic_handle, HandleType::File, Rights::NONE)
            .is_ok());
        assert_ne!(table.snapshot_id(), original_snapshot);
        table.close(dynamic_handle, &mut table_objects).unwrap();
        assert_eq!(table_objects.releases, 1);
        assert!(matches!(
            table.resolve(dynamic_handle, HandleType::File, Rights::NONE),
            Err(KernelStatus::StaleHandle)
        ));
        let post_close_snapshot = table.snapshot_id();
        assert_ne!(post_close_snapshot, original_snapshot);

        // Dynamic table changes do not replace/revoke the immutable activation snapshot.
        let live_stream_capability = *table
            .resolve(stream_handle, HandleType::AuditStream, rights)
            .unwrap();
        assert_eq!(live_stream_capability, initial_stream_capability);
        assert_eq!(
            table.unique_occupied_handle_for_object(stream).unwrap(),
            Some((stream_handle, live_stream_capability))
        );
        assert_eq!(
            live_stream_capability.grant.permits(
                rights,
                Deadline::new(1, 3),
                1,
                authority.current_revocation(stream).unwrap()
            ),
            Ok(())
        );
        assert_eq!(
            authority.authorize_audit_stream(
                stream,
                &start,
                generation,
                2,
                role,
                original_snapshot
            ),
            Ok(source)
        );
        assert_eq!(
            authority.authorize_audit_stream(
                stream,
                &start,
                generation,
                2,
                role,
                post_close_snapshot
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.current_revocation(stream),
            Ok(original_revocation)
        );

        // Revocation is a separate terminal case from the stale dynamic raw handle above.
        authority.release(stream);
        assert_eq!(
            authority.current_revocation(stream),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            authority.authorize_audit_stream(
                stream,
                &start,
                generation,
                2,
                role,
                original_snapshot
            ),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn audit_stream_unpublished_return_advances_observation_generation() {
        let mut arena = Arena::new();
        let process = object(HandleType::Process, 1);
        let generation = BootGenerationId::new(7).unwrap();
        let role = RootRoleId::new(9).unwrap();
        let epoch = LifecycleEpoch::new(3).unwrap();
        let address_space = AddressSpaceId::new(4, 1).unwrap();
        let first = arena
            .mint_audit_stream(generation, 2, role, process, epoch, address_space, 1)
            .unwrap();
        arena.preflight_audit_unpublished_return(first).unwrap();
        ObjectAccess::release(&mut arena, first);
        assert_eq!(
            arena.current_revocation(first),
            Err(KernelStatus::StaleHandle)
        );
        let second = arena
            .mint_audit_stream(generation, 2, role, process, epoch, address_space, 1)
            .unwrap();
        assert_eq!(second.generation, first.generation + 1);
    }
}
