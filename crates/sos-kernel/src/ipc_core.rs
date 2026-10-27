//! Endpoint、Invocation、Reply 与 WaitCore 的唯一组合提交边界。
//!
//! 各 arena 模块分别证明对象内部状态；本模块负责跨 arena/HandleTable 的全成或全不成
//! 关系。它仍是 host-testable mechanism，不是 production trap dispatcher：
//! InvokeStart/Send/Receive 可由 formal `cap_invoke` 按 handle type/mode 分发；
//! host Blocking Invoke/Receive 融合走 WaitCore；production trap park 尚未接入。

use core::mem::MaybeUninit;

use crate::capability::{
    abort_request_attachments, abort_request_attachments_same, abort_result_attachments,
    borrowed_request_attachment,
    commit_publish_request_attachments, commit_publish_request_attachments_same,
    commit_publish_result_attachments_receipt, commit_release_request_attachments,
    commit_release_result_attachments, commit_request_attachment_delivery,
    commit_result_attachment_delivery, dispatch_cap_invoke, preflight_borrowed_request_attachment,
    preflight_publish_request_attachments, preflight_publish_request_attachments_same,
    preflight_publish_result_attachments, preflight_release_request_attachments,
    preflight_release_result_attachments, preflight_result_attachment_delivery,
    prepare_request_attachments, prepare_request_attachments_same, prepare_result_attachments,
    preview_request_attachment_delivery, preview_result_attachment_delivery,
    borrowed_request_attachment_excluding, published_request_attachment_grant,
    read_invocation_descriptor, release_request_attachments, release_result_attachments,
    Capability, HandleTable, HandleTableSnapshotId, ObjectAccess, ObjectRef,
    PreparedRequestAttachmentRelease, PreparedResultAttachmentRelease, TransferRequest, BUFFER_READ,
};
use crate::endpoint::{
    EndpointArena, EndpointAuthority, EndpointPublication, EndpointRoute, PreparedEndpointEnqueue,
    PreparedEndpointReceive, PreparedProviderClosingBatch, PublicationPermitArena,
    PublicationPermitId, ENDPOINT_INVOKE, ENDPOINT_RECEIVE, ENDPOINT_REQUEST_AVAILABLE,
    ENDPOINT_SEND,
};
use crate::invocation::{
    AuditCapacityFailure, BulkTerminalDisposition, CallContext, CallId, InvocationArena,
    InvocationAuditBinding, InvocationAuthority, InvocationBinding, InvocationBudgetSet,
    InvocationChargeDomain, InvocationGrantDigest, InvocationPolicyAuthorization,
    InvocationPolicyDecision, InvocationProviderIdentity, InvocationRequest, InvocationResult, PolicySetDigest,
    PreparedInvocationDelivery, PreparedInvocationTerminal, PreparedInvocationTerminalReadiness,
    ReplyAuthority, INVOCATION_CANCEL, INVOCATION_TAKE_RESULT, INVOCATION_TERMINAL,
    INVOCATION_WAIT,
};
use crate::lifecycle::{
    CallerIdentityAccess, OrdinaryStartPermitRequestTerminal, PreparedOrdinaryStartPermitMove,
    SealedCaller,
};
use crate::reply::{ReplyArena, REPLY_DELEGATE, REPLY_USE};
use crate::wait::{
    CancelCause, PreparedReadinessBatch, ThreadKey, WaitCommit, WaitCore, WaitId, WaitObjectAccess,
    WaitSpec, WaitStart, WakeBatch,
};
use security::{Deadline, GrantBounds, GrantCeiling, GrantUseError, RevocationStamp, Rights};
pub use shared::invocation_policy::InvocationCallKind;
use shared::kernel_abi::{
    CapInvokeRequest, HandleType, InvocationResultEnvelope, InvokeMode, KernelStatus, RawHandle,
    TransferMode,
    TrapResultWords, WaitControlRequest, INVOCATION_RESULT_ENVELOPE_MAX_BYTES,
    MAX_DESCRIPTOR_WORDS, MAX_HANDLE_ATTACHMENTS, MAX_INLINE_WORDS,
};

/// immutable operation-set registry 的内核侧查询 facet。实现只能查询 publication 已
/// 绑定的 exact fact，不得在稳态调用中重新按名字/最新版求解 provider；同一 boot
/// generation 的 exact publication/operation 必须重复返回相同 accounting ceilings。
pub trait InterfacePolicyAccess {
    fn authorize(
        &self,
        publication: EndpointPublication,
        request: InvocationRequest,
        attachments: &[TransferRequest],
        mode: InvokeMode,
        call_kind: InvocationCallKind,
    ) -> Result<InvocationPolicyAuthorization, KernelStatus>;

    /// Re-check the scalar shape of an already-created Invocation against the same sealed
    /// policy set. The initial `authorize` call remains the only path that validates attachment
    /// object/mode/grant facts; terminal callers must separately compare the returned digest and
    /// decision with the Invocation's immutable audit facts.
    fn authorize_recorded(
        &self,
        _publication: EndpointPublication,
        _request: InvocationRequest,
        _mode: InvokeMode,
        _call_kind: InvocationCallKind,
    ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
        Err(KernelStatus::UnsupportedOperation)
    }
}


#[allow(clippy::too_many_arguments)]
pub(crate) fn invocation_grant_digest<const HANDLES: usize>(
    table: &HandleTable<HANDLES>,
    endpoint: Capability,
    endpoint_epoch: u64,
    endpoint_revocation: RevocationStamp,
    required_right: Rights,
    descriptor: RawHandle,
    publication: EndpointPublication,
    request: InvocationRequest,
    attachments: &[TransferRequest],
    mode: InvokeMode,
    deadline: Deadline,
    observation_deadline: Deadline,
    invocation_revocation: RevocationStamp,
    policy: InvocationPolicyDecision,
    policy_set_digest: PolicySetDigest,
    context_proof: Option<Capability>,
) -> Result<InvocationGrantDigest, KernelStatus> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS InvocationGrant v3\0");
    hash_capability_grant(&mut hasher, endpoint);
    hasher.update(&endpoint_epoch.to_le_bytes());
    hasher.update(&endpoint_revocation.authority.to_le_bytes());
    hasher.update(&endpoint_revocation.epoch.to_le_bytes());
    hasher.update(&required_right.bits().to_le_bytes());
    for word in publication.package_instance_id {
        hasher.update(&word.to_le_bytes());
    }
    for word in publication.workspace_id {
        hasher.update(&word.to_le_bytes());
    }
    for word in publication.interface_id {
        hasher.update(&word.to_le_bytes());
    }
    hasher.update(&publication.interface_revision.to_le_bytes());
    hasher.update(&publication.operation_set_id.to_le_bytes());
    hasher.update(&publication.invocation_policy_id.to_le_bytes());
    hasher.update(&[mode as u8]);
    hasher.update(&request.expected_interface_revision.to_le_bytes());
    hasher.update(&request.operation.0.to_le_bytes());
    hasher.update(&[request.inline_count]);
    hasher.update(&request.descriptor_word_count.to_le_bytes());
    hasher.update(&[request.attachment_count]);
    hasher.update(&deadline.ticks.to_le_bytes());
    hasher.update(&deadline.clock_epoch.to_le_bytes());
    hasher.update(&observation_deadline.ticks.to_le_bytes());
    hasher.update(&observation_deadline.clock_epoch.to_le_bytes());
    hasher.update(&invocation_revocation.authority.to_le_bytes());
    hasher.update(&invocation_revocation.epoch.to_le_bytes());
    hasher.update(&policy.operation_units.to_le_bytes());
    hasher.update(&policy.maximum_call_ticks.to_le_bytes());
    hash_invocation_budget(&mut hasher, policy.reservation);
    hasher.update(&policy.per_origin_outstanding_limit.to_le_bytes());
    hash_invocation_budget(&mut hasher, policy.per_origin_budget_limit);
    hasher.update(&[policy.maximum_delegation_depth]);
    hasher.update(&[policy.bulk_terminal_disposition as u8]);
    hasher.update(&policy_set_digest.bytes());

    if descriptor == RawHandle::INVALID {
        hasher.update(&[0]);
    } else {
        let parts = descriptor.decode().ok_or(KernelStatus::InvalidHandle)?;
        let capability = *table.resolve(descriptor, parts.kind, Rights::NONE)?;
        hasher.update(&[1]);
        hash_capability_grant(&mut hasher, capability);
    }
    match context_proof {
        Some(capability) => {
            hasher.update(&[1]);
            hash_capability_grant(&mut hasher, capability);
        }
        None => {
            hasher.update(&[0]);
        }
    }
    hasher.update(&(attachments.len() as u64).to_le_bytes());
    for transfer in attachments {
        let parts = transfer
            .source
            .decode()
            .ok_or(KernelStatus::InvalidHandle)?;
        let capability = *table.resolve(transfer.source, parts.kind, Rights::NONE)?;
        hash_capability_grant(&mut hasher, capability);
        hasher.update(&[transfer.mode as u8]);
        hash_grant_bounds(&mut hasher, transfer.requested);
    }
    Ok(InvocationGrantDigest::from_authority(
        *hasher.finalize().as_bytes(),
    ))
}

fn hash_invocation_budget(hasher: &mut blake3::Hasher, budget: InvocationBudgetSet) {
    hasher.update(&budget.cpu_ticks.to_le_bytes());
    hasher.update(&budget.resident_pages.to_le_bytes());
    hasher.update(&budget.io_bytes.to_le_bytes());
    hasher.update(&budget.io_queue_entries.to_le_bytes());
}

fn hash_capability_grant(hasher: &mut blake3::Hasher, capability: Capability) {
    hasher.update(&(capability.object.kind as u16).to_le_bytes());
    hasher.update(&capability.object.slot.to_le_bytes());
    hasher.update(&capability.object.generation.to_le_bytes());
    hash_grant_bounds(hasher, capability.grant.bounds);
    hasher.update(&capability.grant.revocation.authority.to_le_bytes());
    hasher.update(&capability.grant.revocation.epoch.to_le_bytes());
}

fn hash_grant_bounds(hasher: &mut blake3::Hasher, bounds: GrantBounds) {
    hasher.update(&bounds.rights.bits().to_le_bytes());
    hasher.update(&bounds.deadline.ticks.to_le_bytes());
    hasher.update(&bounds.deadline.clock_epoch.to_le_bytes());
    hasher.update(&bounds.operation_budget_ceiling.to_le_bytes());
    hasher.update(&[bounds.delegation_depth]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvokeStartRequest {
    pub caller: ObjectRef,
    pub endpoint: RawHandle,
    pub request: InvocationRequest,
    pub descriptor: RawHandle,
    pub deadline: Deadline,
    pub invocation_revocation: RevocationStamp,
}

#[derive(Debug, PartialEq, Eq)]
pub struct InvokeStartResult<const THREADS: usize> {
    pub invocation: RawHandle,
    pub call: CallId,
    pub wakes: WakeBatch<THREADS>,
}

/// Invoke/Send 在 Endpoint、attachment 与 audit visibility 前的唯一 move-only token。
/// Invocation object、queue reference 与 handle reservations 已存在但对任一 Process
/// 都不可见；持有者必须在同一 IPC/table gate 内 commit 或 abort。attachment facts
/// 来自 descriptor 的一次 kernel copy 与 exact source capability 解析，供 production
/// outer gate 识别需要额外 custody 的对象，不能由调用 payload另行补充。
#[must_use = "a prepared caller invocation must be committed or aborted"]
pub(crate) struct PreparedCallerInvocation {
    caller: ObjectRef,
    invocation: ObjectRef,
    endpoint: ObjectRef,
    endpoint_epoch: u64,
    publication: EndpointPublication,
    provider: ObjectRef,
    call: CallId,
    deadline: Deadline,
    observation_deadline: Deadline,
    invocation_revocation: RevocationStamp,
    bulk_terminal_disposition: BulkTerminalDisposition,
    mode: InvokeMode,
    now: Deadline,
    own_guard: Option<(RawHandle, ObjectRef)>,
    attachment_count: usize,
    attachments: [Option<(ObjectRef, shared::kernel_abi::TransferMode, Rights)>;
        MAX_HANDLE_ATTACHMENTS as usize],
}

impl PreparedCallerInvocation {
    pub(crate) const fn caller(&self) -> ObjectRef {
        self.caller
    }

    pub(crate) const fn invocation(&self) -> ObjectRef {
        self.invocation
    }

    pub(crate) const fn endpoint(&self) -> ObjectRef {
        self.endpoint
    }

    pub(crate) const fn endpoint_epoch(&self) -> u64 {
        self.endpoint_epoch
    }

    pub(crate) const fn bulk_terminal_disposition(&self) -> BulkTerminalDisposition {
        self.bulk_terminal_disposition
    }

    pub(crate) const fn publication(&self) -> EndpointPublication {
        self.publication
    }

    pub(crate) const fn provider(&self) -> ObjectRef {
        self.provider
    }

    pub(crate) const fn call(&self) -> CallId {
        self.call
    }

    pub(crate) const fn deadline(&self) -> Deadline {
        self.deadline
    }

    pub(crate) const fn mode(&self) -> InvokeMode {
        self.mode
    }

    pub(crate) const fn now(&self) -> Deadline {
        self.now
    }

    pub(crate) const fn has_own_guard(&self) -> bool {
        self.own_guard.is_some()
    }

    pub(crate) fn attachments(
        &self,
    ) -> impl Iterator<Item = (ObjectRef, shared::kernel_abi::TransferMode, Rights)> + '_ {
        self.attachments[..self.attachment_count]
            .iter()
            .map(|attachment| attachment.expect("prepared attachment prefix is complete"))
    }

    /// Host-only bridge for the lifecycle/MM outer-composite regression. It supplies the same
    /// descriptor-derived immutable facts as production generic prepare, but does not impersonate
    /// an InvocationArena reservation or make any object/handle visible.
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn for_test_bulk_projection(
        caller: ObjectRef,
        invocation: ObjectRef,
        endpoint: ObjectRef,
        endpoint_epoch: u64,
        publication: EndpointPublication,
        provider: ObjectRef,
        bulk_terminal_disposition: BulkTerminalDisposition,
        facts: &[(ObjectRef, shared::kernel_abi::TransferMode, Rights)],
        deadline: Deadline,
        now: Deadline,
    ) -> Self {
        assert!(facts.len() <= MAX_HANDLE_ATTACHMENTS as usize);
        let mut attachments = [None; MAX_HANDLE_ATTACHMENTS as usize];
        for (slot, fact) in attachments.iter_mut().zip(facts.iter().copied()) {
            *slot = Some(fact);
        }
        Self {
            caller,
            invocation,
            endpoint,
            endpoint_epoch,
            publication,
            provider,
            call: CallId {
                slot: invocation.slot,
                generation: invocation.generation,
            },
            deadline,
            observation_deadline: deadline,
            invocation_revocation: RevocationStamp::new(1, 1),
            bulk_terminal_disposition,
            mode: InvokeMode::Start,
            now,
            own_guard: None,
            attachment_count: facts.len(),
            attachments,
        }
    }
}

/// Invisible create that still owns unpublished Invocation/queue refs. Attachment
/// teardown and `destroy_source` run as siblings of the live Start prepare frame.
#[derive(Clone, Copy)]
struct CreatedCallerAbort {
    invocation: ObjectRef,
    attachment_count: usize,
}

impl CreatedCallerAbort {
    const fn from_prepared(prepared: &PreparedCallerInvocation) -> Self {
        Self {
            invocation: prepared.invocation,
            attachment_count: prepared.attachment_count,
        }
    }
}

/// Private proof derived from the actual source entry, never from a payload bool.
/// The invoked capability remains Namespace while `endpoint` is its real shared route.
struct CallerInvokeAuthority {
    capability: Capability,
    endpoint: ObjectRef,
    namespace: Option<ObjectRef>,
}

/// InvokeStart prepared through the existing caller-invocation and endpoint-enqueue mechanisms;
/// bulk uses a dedicated producer and requires the lifecycle custody gate. Same-process routing carries no peer snapshot because there is
/// only one HandleTable authority; a distinct peer is bound to its exact table digest. The core
/// cannot derive Process ownership from a bare table: production's single `live_tables_mut` outer
/// gate binds that exact peer table to `route.provider`.
#[must_use = "a prepared InvokeStart must be committed or explicitly aborted"]
pub(crate) struct PreparedInvokeStart<const THREADS: usize> {
    caller: PreparedCallerInvocation,
    endpoint_enqueue: PreparedEndpointEnqueue<THREADS>,
    endpoint_handle: RawHandle,
    endpoint_capability: Capability,
    endpoint_revocation: RevocationStamp,
    route: EndpointRoute,
    caller_table_snapshot: HandleTableSnapshotId,
    distinct_peer_table_snapshot: Option<HandleTableSnapshotId>,
    request: InvocationRequest,
    context: CallContext,
}

impl<const THREADS: usize> PreparedInvokeStart<THREADS> {
    /// Borrow the caller-invocation proof for the lifecycle bulk outer gate. The borrow keeps the
    /// exact descriptor-derived attachment facts tied to this one prepared Start token; callers
    /// must retain the token until the IPC visibility tail has committed or aborted it.
    pub(crate) const fn caller_ref(&self) -> &PreparedCallerInvocation {
        &self.caller
    }

    pub(crate) const fn request_ref(&self) -> &InvocationRequest {
        &self.request
    }

    pub(crate) const fn invocation(&self) -> ObjectRef {
        self.caller.invocation()
    }

    pub(crate) const fn call(&self) -> CallId {
        self.caller.call()
    }

    pub(crate) const fn wait_preview(&self) -> &PreparedReadinessBatch<THREADS, 1> {
        self.endpoint_enqueue.wait_preview()
    }
}

/// Authority-bound one-shot TakeResult proof for the formal preview/copyout path. The encoded
/// envelope is authority-free and may be copied before commit; dropping the token consumes no
/// result state and does not publish any reserved result attachments.
#[must_use = "a prepared TakeResult must be committed or explicitly aborted"]
pub(crate) struct PreparedTakeResult {
    invocation_handle: RawHandle,
    capability: Capability,
    caller_table_snapshot: HandleTableSnapshotId,
    invocation_revocation: RevocationStamp,
    now: Deadline,
    result: InvocationResult,
    delivery_status: KernelStatus,
    attachments: [RawHandle; MAX_HANDLE_ATTACHMENTS as usize],
    encoded: [u8; INVOCATION_RESULT_ENVELOPE_MAX_BYTES],
    encoded_len: usize,
}

impl PreparedTakeResult {
    pub(crate) fn encoded(&self) -> &[u8] {
        &self.encoded[..self.encoded_len]
    }
}

/// Exact Invocation-handle close proof. `observer_count` is local to the current HandleTable. The
/// active-formal outer policy closes the world to Invocation attachment transfer/cross-table
/// migration. The last observer also carries the effect-free cleanup proof for an available
/// terminal result; dropping this token consumes neither the result nor its attachments.
#[must_use = "a prepared Invocation close must be committed or explicitly aborted"]
pub(crate) struct PreparedInvocationClose {
    invocation_handle: RawHandle,
    capability: Capability,
    caller_table_snapshot: HandleTableSnapshotId,
    observer_count: usize,
    pending: bool,
    terminal_result: Option<InvocationResult>,
    result_available: bool,
    abandoned_result_attachments: Option<PreparedResultAttachmentRelease>,
}

/// Send 入队成功只表示事件进入有界 FIFO，不表示 provider 已 Receive。
/// caller 不获得 InvocationHandle，因此不能 Cancel/TakeResult/等待 completion。
#[derive(Debug, PartialEq, Eq)]
pub struct SendResult<const THREADS: usize> {
    pub call: CallId,
    pub wakes: WakeBatch<THREADS>,
}

/// host Blocking 融合：严格等于 InvokeStart → wait(Invocation.Terminal) → TakeResult。
/// Waiting 表示 caller Thread 已挂在 WaitCore，生产 trap 不得把它当成 syscall
/// 已返回；complete_blocking 在 wake/deadline 之后领取结果并关闭内部 handle。
#[allow(clippy::large_enum_variant)]
#[derive(Debug, PartialEq, Eq)]
pub enum InvokeBlockingCommit<const THREADS: usize> {
    Completed {
        taken: TakeResultCommit,
        wakes: WakeBatch<THREADS>,
    },
    Waiting {
        invocation: RawHandle,
        call: CallId,
        wait: WaitId,
        wakes: WakeBatch<THREADS>,
    },
}

/// host 阻塞 Receive：等于 wait(Endpoint.RequestAvailable) → Receive。
#[allow(clippy::large_enum_variant)]
#[derive(Debug, PartialEq, Eq)]
pub enum ReceiveBlockingCommit<const THREADS: usize> {
    Delivered(ReceiveResult<THREADS>),
    Waiting {
        wait: WaitId,
        wakes: WakeBatch<THREADS>,
    },
}

/// formal `cap_invoke` 的机制结果。`result.words` 对应 `a0..a3`；WakeBatch 必须由
/// 外层调度提交，本函数不假装已经把 Thread 放进 ready queue。
#[derive(Debug, PartialEq, Eq)]
pub struct CapInvokeCommit<const THREADS: usize> {
    pub result: TrapResultWords,
    pub wakes: WakeBatch<THREADS>,
}

impl<const THREADS: usize> CapInvokeCommit<THREADS> {
    pub fn failure(status: KernelStatus) -> Self {
        trap_status(status)
    }
}

/// Provider table projection selected only after resolving the exact Endpoint publication.
/// `SameProcess` carries no second reference: the capability mechanism must use its dedicated
/// single-table transaction and must never alias the caller table as two `&mut` values.
pub enum InvocationPeerTable<'table, const HANDLES: usize> {
    SameProcess,
    Distinct(&'table mut HandleTable<HANDLES>),
}

/// Two-stage, bounded Receive copyout. `prepare` may fail before any delivery publication and
/// must leave the envelope revision invalid. `publish` runs only after the FIFO/handle/audit
/// commit and therefore cannot report a recoverable error.
pub trait ReceiveEnvelopeSink {
    fn prepare(&mut self, encoded: &[u8]) -> Result<(), KernelStatus>;
    fn publish(&mut self, revision: [u8; 4]);
}

/// Ephemeral preview of existing table reservations; it owns no transferred reference.
struct BoundedRequestAttachments {
    count: usize,
    control: Option<(ObjectRef, RawHandle)>,
    second: Option<(RawHandle, usize)>,
    ordinary: bool,
    namespace_user:bool,
}

fn namespace_bounded_request_attachments<const H: usize>(
    table: &HandleTable<H>, invocation: ObjectRef, request: InvocationRequest,
    publication: EndpointPublication, bulk: Option<ObjectRef>, disposition: BulkTerminalDisposition,
) -> Result<Option<BoundedRequestAttachments>, KernelStatus> {
    if publication.interface_id != shared::namespace::INTERFACE_ID { return Ok(None); }
    if shared::namespace::user_actions::is_operation(request.operation){
        if publication.interface_revision!=shared::namespace::INTERFACE_REVISION||publication.operation_set_id!=shared::namespace::OPERATION_SET_ID
            ||request.expected_interface_revision!=shared::namespace::INTERFACE_REVISION||bulk.is_some()||disposition!=BulkTerminalDisposition::NoBulk
            ||!shared::namespace::user_actions::request_shape(request.operation,request.inline_count,request.inline,request.descriptor_word_count,request.attachment_count){return Err(KernelStatus::InvalidDescriptor);}
        return Ok(Some(BoundedRequestAttachments{count:request.attachment_count as usize,control:None,second:None,ordinary:false,namespace_user:true}));
    }
    if matches!(request.operation, shared::namespace::REPORT_HANDOFF | shared::namespace::LAUNCH_NODE
        | shared::namespace::STOP_NODE | shared::namespace::REPORT_NODE_READY
        | shared::namespace::OBSERVE_NODE) {
        if publication.interface_revision != shared::namespace::INTERFACE_REVISION
            || publication.operation_set_id != shared::namespace::OPERATION_SET_ID
            || request.expected_interface_revision != shared::namespace::INTERFACE_REVISION
            || (request.operation == shared::namespace::REPORT_HANDOFF
                && (request.inline_count != 0 || request.inline.iter().any(|word| *word != 0)))
            || (request.operation == shared::namespace::LAUNCH_NODE
                && (request.inline_count != 1 || request.inline[0] == 0
                    || request.inline[0] > u32::MAX as u64 || request.inline[1] != 0))
            || (request.operation == shared::namespace::STOP_NODE
                && (request.inline_count != 2 || request.inline[0] == 0
                    || request.inline[0] > u32::MAX as u64 || request.inline[1] == 0))
            || (request.operation == shared::namespace::REPORT_NODE_READY
                && (request.inline_count != 0 || request.inline.iter().any(|word| *word != 0)))
            || (request.operation == shared::namespace::OBSERVE_NODE
                && (request.inline_count != 2 || request.inline[0] == 0
                    || request.inline[0] > u32::MAX as u64 || request.inline[1] == 0))
            || request.descriptor_word_count != 0
            || request.descriptor_words.iter().any(|word| *word != 0)
            || request.attachment_count != 1 || bulk.is_some()
            || disposition != BulkTerminalDisposition::NoBulk
        { return Err(KernelStatus::UnsupportedOperation); }
        let (namespace, handle, rights) = crate::capability::borrowed_namespace_request_attachment(table, invocation)?;
        let grant = crate::capability::published_request_attachment_grant(
            table, invocation, handle, shared::kernel_abi::TransferMode::Borrow)?;
        if namespace.kind != HandleType::Namespace || rights != Rights::NONE
            || grant.bounds.rights != Rights::NONE
            || grant.bounds.operation_budget_ceiling != 0
            || grant.bounds.delegation_depth != 0
        { return Err(KernelStatus::InvalidDescriptor); }
        return Ok(Some(BoundedRequestAttachments {
            count: 1, control: None, second: Some((handle, 0)), namespace_user:false, ordinary: false,
        }));
    }
    if publication.interface_revision != shared::namespace::INTERFACE_REVISION
        || publication.operation_set_id != shared::namespace::OPERATION_SET_ID
        || request.expected_interface_revision != shared::namespace::INTERFACE_REVISION
        || request.operation != shared::namespace::READ || request.inline_count != 2
        || request.descriptor_word_count != 1 || request.attachment_count != 2
        || request.descriptor_words[0] == 0 || request.descriptor_words[0] > shared::namespace::READ_MAX_BYTES
        || request.inline[1] == 0 || request.inline[1] > shared::namespace::READ_MAX_BYTES
        || request.inline[0].checked_add(request.inline[1]).is_none()
        || bulk.is_some() || disposition != BulkTerminalDisposition::NoBulk
    { return Err(KernelStatus::UnsupportedOperation); }
    let (namespace, ns_handle, ns_rights) = crate::capability::borrowed_namespace_request_attachment(table, invocation)?;
    let (path, path_handle, path_rights) = crate::capability::borrowed_request_attachment_excluding(table, invocation, namespace)?;
    let ns = crate::capability::published_request_attachment_grant(table, invocation, ns_handle, shared::kernel_abi::TransferMode::Borrow)?;
    let buffer = crate::capability::published_request_attachment_grant(table, invocation, path_handle, shared::kernel_abi::TransferMode::Borrow)?;
    if path.kind != HandleType::Buffer || path_rights != crate::capability::BUFFER_READ || ns_rights != Rights::NONE
        || ns.bounds.operation_budget_ceiling != 0 || ns.bounds.delegation_depth != 0
        || buffer.bounds.operation_budget_ceiling != 0 || buffer.bounds.delegation_depth != 0
        || ns.bounds.deadline != buffer.bounds.deadline
    { return Err(KernelStatus::InvalidDescriptor); }
    Ok(Some(BoundedRequestAttachments { count: 2, control: Some((path, path_handle)), second: Some((ns_handle, 1)), namespace_user:false, ordinary: false }))
}

#[cfg(feature = "c4-memory-import")]
fn bounded_request_attachments<const H: usize>(
    table: &HandleTable<H>,
    invocation: ObjectRef,
    request: InvocationRequest,
    publication: EndpointPublication,
    bulk: Option<ObjectRef>,
    disposition: BulkTerminalDisposition,
) -> Result<BoundedRequestAttachments, KernelStatus> {
    if let Some(shape) = namespace_bounded_request_attachments(table, invocation, request, publication, bulk, disposition)? {
        return Ok(shape);
    }
    use crate::capability::{
        borrowed_request_attachment_excluding, exact_borrowed_request_attachment,
        moved_source_request_attachment, published_request_attachment_grant, BUFFER_READ,
    };
    use shared::memory_service::{
        MmOrdinaryPhase as Phase, MM_SYSTEM_MEMORY_INTERFACE_REVISION,
        MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN,
    };
    let phase = if publication.interface_id == shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_ID
        && publication.interface_revision == MM_SYSTEM_MEMORY_INTERFACE_REVISION
        && request.operation == MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN
    {
        if request.expected_interface_revision != MM_SYSTEM_MEMORY_INTERFACE_REVISION
            || request.inline_count != 2
            || request.inline[0] == 0
            || request.inline[1] == 0
            || request.descriptor_word_count != 3
        {
            return Err(KernelStatus::UnsupportedOperation);
        }
        Some(
            Phase::from_raw(request.descriptor_words[0])
                .ok_or(KernelStatus::UnsupportedOperation)?,
        )
    } else {
        None
    };
    let ordinary = phase.is_some();
    let count = request.attachment_count as usize;
    let control;
    let second;
    if let Some(buffer) = bulk {
        if buffer.kind != HandleType::Buffer || disposition == BulkTerminalDisposition::NoBulk {
            return Err(KernelStatus::UnsupportedOperation);
        }
        if phase.is_some_and(|phase| !phase.is_chunk()) {
            return Err(KernelStatus::UnsupportedOperation);
        }
        if ordinary {
            if count != 2 || disposition != BulkTerminalDisposition::ReturnOnAnyTerminal {
                return Err(KernelStatus::UnsupportedOperation);
            }
            let (handle, rights) = exact_borrowed_request_attachment(table, invocation, buffer)?;
            let grant = published_request_attachment_grant(
                table,
                invocation,
                handle,
                shared::kernel_abi::TransferMode::Borrow,
            )?;
            if rights != BUFFER_READ
                || grant.bounds.operation_budget_ceiling != 1
                || grant.bounds.delegation_depth != 0
            {
                return Err(KernelStatus::StalePermit);
            }
            let (object, header, rights) =
                borrowed_request_attachment_excluding(table, invocation, buffer)?;
            if object.kind != HandleType::Buffer || rights != BUFFER_READ {
                return Err(KernelStatus::StalePermit);
            }
            control = Some((object, header));
            second = Some((handle, 1));
        } else {
            if count != 1 {
                return Err(KernelStatus::UnsupportedOperation);
            }
            let (handle, _) = if disposition == BulkTerminalDisposition::ConsumeOnAnyTerminal {
                crate::capability::consumed_buffer_request_attachment(table, invocation, buffer)?
            } else { preflight_borrowed_request_attachment(table, invocation, buffer)? };
            control = None;
            second = Some((handle, 0));
        }
    } else {
        if disposition != BulkTerminalDisposition::NoBulk {
            return Err(KernelStatus::UnsupportedOperation);
        }
        if count == 0 && !ordinary {
            control = None;
            second = None;
        } else {
            let expected = if matches!(phase, Some(Phase::SourceMove | Phase::EnvironmentView)) {
                2
            } else {
                1
            };
            if count != expected || phase.is_some_and(Phase::is_chunk) {
                return Err(KernelStatus::UnsupportedOperation);
            }
            let (object, handle, rights) =
                crate::capability::borrowed_control_request_attachment(table, invocation)?;
            if object.kind != HandleType::Buffer || rights != BUFFER_READ {
                return Err(KernelStatus::UnsupportedOperation);
            }
            control = Some((object, handle));
            second = if phase == Some(Phase::SourceMove) {
                Some((moved_source_request_attachment(table, invocation)?, 1))
            } else if phase == Some(Phase::EnvironmentView) {
                let (reference, raw, _) =
                    borrowed_request_attachment_excluding(table, invocation, object)?;
                if reference.kind != HandleType::ServiceReference {
                    return Err(KernelStatus::UnsupportedOperation);
                }
                Some((raw, 1))
            } else {
                None
            };
        }
    }
    if let Some(phase) = phase {
        let offset = request.descriptor_words[1];
        let length = request.descriptor_words[2];
        if match phase {
            Phase::Header => {
                offset != 0 || length != shared::memory_service::MM_ORDINARY_HEADER_BYTES as u64
            }
            Phase::Finalize | Phase::EnvironmentView => offset != 0 || length != 0,
            Phase::SourceMove => length != 0,
            _ => length == 0 || offset.checked_add(length).is_none(),
        } {
            return Err(KernelStatus::UnsupportedOperation);
        }
        let (_, handle) = control.ok_or(KernelStatus::StalePermit)?;
        let grant = published_request_attachment_grant(
            table,
            invocation,
            handle,
            shared::kernel_abi::TransferMode::Borrow,
        )?;
        if grant.bounds.rights != BUFFER_READ
            || grant.bounds.operation_budget_ceiling != 0
            || grant.bounds.delegation_depth != 0
        {
            return Err(KernelStatus::StalePermit);
        }
    }
    Ok(BoundedRequestAttachments {
        count,
        control,
        second,
        ordinary,namespace_user:false,
    })
}

#[cfg(not(feature = "c4-memory-import"))]
fn bounded_request_attachments<const H: usize>(
    table: &HandleTable<H>,
    invocation: ObjectRef,
    request: InvocationRequest,
    publication: EndpointPublication,
    bulk: Option<ObjectRef>,
    disposition: BulkTerminalDisposition,
) -> Result<BoundedRequestAttachments, KernelStatus> {
    if let Some(shape) = namespace_bounded_request_attachments(table, invocation, request, publication, bulk, disposition)? {
        return Ok(shape);
    }
    let count = request.attachment_count as usize;
    let (control, second) = if let Some(buffer) = bulk {
        if buffer.kind != HandleType::Buffer
            || count != 1
            || disposition == BulkTerminalDisposition::NoBulk
        {
            return Err(KernelStatus::UnsupportedOperation);
        }
        let (handle, _) = if disposition == BulkTerminalDisposition::ConsumeOnAnyTerminal {
            crate::capability::consumed_buffer_request_attachment(table, invocation, buffer)?
        } else { preflight_borrowed_request_attachment(table, invocation, buffer)? };
        (None, Some((handle, 0)))
    } else {
        if count > 1 || disposition != BulkTerminalDisposition::NoBulk {
            return Err(KernelStatus::UnsupportedOperation);
        }
        if count == 0 {
            (None, None)
        } else {
            let (object, handle, rights) = borrowed_request_attachment(table, invocation)?;
            if object.kind != HandleType::Buffer || rights != crate::capability::BUFFER_READ {
                return Err(KernelStatus::UnsupportedOperation);
            }
            (Some((object, handle)), None)
        }
    };
    Ok(BoundedRequestAttachments {
        count,
        control,
        second,
        namespace_user:false, ordinary: false,
    })
}

fn preview_bounded_request_attachments<O: ObjectAccess, const H: usize, const EP: usize, const Q: usize>(
    table: &HandleTable<H>,
    objects: &O,
    endpoints: &EndpointArena<EP, Q>,
    invocation: ObjectRef,
    shape: &BoundedRequestAttachments,
    handles: &mut [RawHandle],
    now: Deadline,
) -> Result<usize, KernelStatus> {
    if shape.namespace_user{
        let mut views=[None;shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize];
        let count=crate::capability::published_request_attachment_views(table,invocation,&mut views)?;
        if count!=shape.count||handles.len()<count{return Err(KernelStatus::StalePermit);}
        for (i,view) in views[..count].iter().enumerate(){let(raw,object,grant,mode)=view.ok_or(KernelStatus::StalePermit)?;
            let kind=match i{0=>HandleType::Namespace,1=>HandleType::Buffer,2=>HandleType::ByteSource,3|4=>HandleType::ByteSink,_=>HandleType::ServiceReference};
            if object.kind!=kind||mode!=if i<2{TransferMode::Borrow}else{TransferMode::Move}
                ||grant.bounds.rights!=Rights::from_bits(if i==0{0}else if i==1{1}else{3})
                ||grant.bounds.operation_budget_ceiling!=if i==0{0}else{1}||grant.bounds.delegation_depth!=0{return Err(KernelStatus::InvalidDescriptor);}
            let revocation=if matches!(kind,HandleType::Namespace|HandleType::ServiceReference){endpoints.current_revocation(object)?}else{objects.current_revocation(object)?};
            grant.permits(Rights::NONE,now,0,revocation).map_err(map_grant_use_error)?;handles[i]=raw;
        }return Ok(count);
    }
    if let Some((object, _)) = shape.control {
        let length = objects.buffer_len(object)?;
        #[cfg(feature = "c4-memory-import")]
        if shape.ordinary && length != shared::memory_service::MM_ORDINARY_HEADER_BYTES {
            return Err(KernelStatus::InvalidDescriptor);
        }
    }
    // Namespace requests borrow their exact view, with an optional path Buffer for Read.
    // Its real revocation comes from EndpointArena, never the Buffer authority.
    let count = if let (None, Some((namespace, 0))) = (shape.control, shape.second) {
        if namespace.decode().is_some_and(|parts| parts.kind == HandleType::Namespace) {
            if shape.count != 1 || handles.is_empty() { return Err(KernelStatus::StalePermit); }
            let (object, actual, rights) = crate::capability::borrowed_namespace_request_attachment(table, invocation)?;
            if actual != namespace || rights != Rights::NONE { return Err(KernelStatus::StalePermit); }
            let grant = published_request_attachment_grant(table, invocation, namespace, TransferMode::Borrow)?;
            grant.permits(Rights::NONE, now, 0, endpoints.current_revocation(object)?)
                .map_err(map_grant_use_error)?;
            handles[0] = namespace;
            1
        } else {
            preview_request_attachment_delivery(table, invocation, handles, objects, now)?
        }
    } else if let (Some((buffer, control)), Some((reference, 1))) = (shape.control, shape.second) {
        let kind = reference.decode().ok_or(KernelStatus::InvalidHandle)?.kind;
        if kind == HandleType::Namespace || (shape.ordinary && kind == HandleType::ServiceReference) {
            if shape.count != 2 || handles.len() < 2 { return Err(KernelStatus::StalePermit); }
            let expected_rights = if kind == HandleType::Namespace { Rights::NONE }
                else { Rights::from_bits(shared::environment_service::VIEW_READ) };
            let (object, actual, rights) =
                crate::capability::borrowed_request_attachment_excluding(table, invocation, buffer)?;
            if actual != reference || rights != expected_rights { return Err(KernelStatus::StalePermit); }
            let control_grant = published_request_attachment_grant(table, invocation, control, TransferMode::Borrow)?;
            let reference_grant = published_request_attachment_grant(table, invocation, reference, TransferMode::Borrow)?;
            control_grant.permits(BUFFER_READ, now, 0, objects.current_revocation(buffer)?).map_err(map_grant_use_error)?;
            reference_grant.permits(expected_rights, now, 0, endpoints.current_revocation(object)?).map_err(map_grant_use_error)?;
            handles[0] = control;
            handles[1] = reference;
            2
        } else {
            preview_request_attachment_delivery(table, invocation, handles, objects, now)?
        }
    } else {
        preview_request_attachment_delivery(table, invocation, handles, objects, now)?
    };
    if count != shape.count
        || shape
            .control
            .is_some_and(|(_, handle)| handles[0] != handle)
        || shape
            .second
            .is_some_and(|(handle, index)| handles[index] != handle)
    {
        return Err(KernelStatus::StalePermit);
    }
    Ok(count)
}

/// Original peer copy resources stay in the receiver Buffer authority and Invocation Borrow.
/// Their presence never classifies them as a local MM bulk loan.
pub(crate) fn preflight_peer_receive_borrow<O: ObjectAccess, const H: usize>(
    objects: &O, table: &HandleTable<H>, invocation: ObjectRef, provider: ObjectRef,
    context: CallContext, attachment_count: u8, disposition: BulkTerminalDisposition,
) -> Result<Option<(crate::buffer::PeerReceiveBufferBinding, RawHandle)>, KernelStatus> {
    if !matches!(context.current_sender, crate::invocation::InvocationCallerIdentity::Peer(_))
        || context.origin != context.current_sender || context.charge_owner != context.origin
        || context.caller_table.is_some()
    { return Err(KernelStatus::StalePermit); }
    if attachment_count == 0 {
        if disposition != BulkTerminalDisposition::NoBulk
            || !preflight_release_request_attachments(table, invocation)?.is_empty()
        { return Err(KernelStatus::StalePermit); }
        return Ok(None);
    }
    if attachment_count != 1 || disposition != BulkTerminalDisposition::ReturnOnAnyTerminal {
        return Err(KernelStatus::UnsupportedOperation);
    }
    let (buffer, handle, rights) = crate::capability::borrowed_request_attachment(table, invocation)?;
    let binding = objects.ipc_peer_receive_buffer_binding(buffer)?.ok_or(KernelStatus::StalePermit)?;
    let grant = published_request_attachment_grant(table, invocation, handle, TransferMode::Borrow)?;
    if binding.invocation() != invocation || binding.provider() != provider
        || rights != crate::capability::BUFFER_READ_WRITE || grant.bounds.deadline != context.deadline
        || grant.bounds.operation_budget_ceiling != 1 || grant.bounds.delegation_depth != 0
    { return Err(KernelStatus::StalePermit); }
    Ok(Some((binding, handle)))
}

/// The typed PM entrypoint selects this operation-local mode; generic Receive never admits
/// a zero-observation StartPermit through its ordinary grant-use preview.
fn bounded_request_attachments_for_receive<O: ObjectAccess, const H: usize>(
    objects: &O, table: &HandleTable<H>, invocation: ObjectRef, provider: ObjectRef,
    context: CallContext, request: InvocationRequest,
    publication: EndpointPublication, bulk: Option<ObjectRef>,
    disposition: BulkTerminalDisposition, ordinary_start_permit: bool,
) -> Result<BoundedRequestAttachments, KernelStatus> {
    if matches!(context.current_sender, crate::invocation::InvocationCallerIdentity::Peer(_)) {
        if ordinary_start_permit || bulk.is_some() { return Err(KernelStatus::StalePermit); }
        let peer = preflight_peer_receive_borrow(objects, table, invocation, provider,
            context, request.attachment_count, disposition)?;
        return Ok(BoundedRequestAttachments { count: usize::from(peer.is_some()), control: None,
            second: peer.map(|(_, handle)| (handle, 0)), namespace_user:false, ordinary: false });
    }
    if !ordinary_start_permit {
        return bounded_request_attachments(table, invocation, request, publication, bulk, disposition);
    }
    if !ordinary_pm_request_schema(publication, request)
        || bulk.is_some() || disposition != BulkTerminalDisposition::NoBulk
    { return Err(KernelStatus::UnsupportedOperation); }
    if request.operation != shared::process_service::START_ORDINARY {
        if !preflight_release_request_attachments(table, invocation)?.is_empty() {
            return Err(KernelStatus::StalePermit);
        }
        return Ok(BoundedRequestAttachments { count: 0, control: None, second: None, namespace_user:false, ordinary: false });
    }
    let release = preflight_release_request_attachments(table, invocation)?;
    let custody = crate::capability::prepare_release_ordinary_start_permit_request_attachments(
        table, &release)?.ok_or(KernelStatus::StalePermit)?;
    crate::capability::preview_ordinary_start_permit_request_attachment(table, &custody)?;
    let namespace = crate::capability::preview_ordinary_start_namespace_request_attachment(table, &custody)?;
    Ok(BoundedRequestAttachments { count: 2 + custody.extra_count(), control: None, second: Some((namespace, 1)), namespace_user:false, ordinary: false })
}

fn preview_bounded_request_attachments_for_receive<O: ObjectAccess, const H: usize, const EP: usize, const Q: usize>(
    table: &HandleTable<H>, objects: &O, endpoints: &EndpointArena<EP, Q>, invocation: ObjectRef,
    shape: &BoundedRequestAttachments, handles: &mut [RawHandle], now: Deadline,
    ordinary_start_permit: bool,
) -> Result<usize, KernelStatus> {
    if !ordinary_start_permit {
        return preview_bounded_request_attachments(table, objects, endpoints, invocation, shape, handles, now);
    }
    let release = preflight_release_request_attachments(table, invocation)?;
    let custody = crate::capability::prepare_release_ordinary_start_permit_request_attachments(
        table, &release)?.ok_or(KernelStatus::StalePermit)?;
    let handle = crate::capability::preview_ordinary_start_permit_request_attachment(table, &custody)?;
    let namespace = crate::capability::preview_ordinary_start_namespace_request_attachment(table, &custody)?;
    if shape.count != 2 + custody.extra_count() || shape.control.is_some() || shape.second != Some((namespace, 1))
        || handles.len() < shape.count
    { return Err(KernelStatus::StalePermit); }
    custody.namespace_grant().permits(custody.namespace_grant().bounds.rights, now, 1,
        endpoints.current_revocation(custody.namespace())?).map_err(map_grant_use_error)?;
    handles[0] = handle;
    handles[1] = namespace;
    for (index, (raw, object, grant)) in custody.initial_attachments().enumerate() {
        let revocation = if matches!(object.kind,HandleType::Endpoint|HandleType::ServiceReference) { endpoints.current_revocation(object)? }
            else { objects.current_revocation(object)? };
        grant.permits(grant.bounds.rights, now, 1, revocation).map_err(map_grant_use_error)?;
        handles[2 + index] = raw;
    }
    Ok(shape.count)
}

fn validate_ordinary_start_permit_receive_context(
    publication: EndpointPublication, request: InvocationRequest, context: CallContext,
    audit: InvocationAuditBinding, caller: ObjectRef, provider: ObjectRef,
    expects_reply: bool, disposition: BulkTerminalDisposition,
) -> Result<(), KernelStatus> {
    if !ordinary_pm_request_schema(publication, request)
        || audit.mode != InvokeMode::Start || !expects_reply
        || audit.interface_id != publication.interface_id
        || audit.interface_revision != publication.interface_revision
        || audit.operation_set_id != publication.operation_set_id
        || !matches!(audit.provider_identity, InvocationProviderIdentity::Local(identity) if identity.process == provider) || caller == provider
        || context.origin != context.current_sender || context.current_sender.local_process() != Some(caller)
        || context.delegation.depth != 0 || context.delegation.parent_call.is_some()
        || disposition != BulkTerminalDisposition::NoBulk
    { return Err(KernelStatus::UnsupportedOperation); }
    Ok(())
}

struct NoopReceiveEnvelopeSink;

impl ReceiveEnvelopeSink for NoopReceiveEnvelopeSink {
    fn prepare(&mut self, _encoded: &[u8]) -> Result<(), KernelStatus> {
        Ok(())
    }

    fn publish(&mut self, _revision: [u8; 4]) {}
}

// Receive 返回 kernel-owned bounded request/attachment arrays；no_std slow path 不用 Box，
// 也不返回指向 arena、会跨 gate 失效的借用。
#[allow(clippy::large_enum_variant)]
#[derive(Debug, PartialEq, Eq)]
pub enum ReceiveResult<const THREADS: usize> {
    Delivered {
        reply: RawHandle,
        envelope_bytes: usize,
        call: CallId,
        caller: Option<ObjectRef>,
        endpoint: ObjectRef,
        endpoint_epoch: u64,
        context: CallContext,
        request: InvocationRequest,
        attachment_count: u8,
        attachments: [RawHandle; MAX_HANDLE_ATTACHMENTS as usize],
        wakes: WakeBatch<THREADS>,
    },
    WouldBlock {
        wakes: WakeBatch<THREADS>,
    },
    /// 清扫 terminal queue prefix 后出现的失败。provider 未收到 request，但 dispatcher
    /// 必须先提交 `wakes`，不能把已有 effect 塞进普通 `Err` 丢失。
    Failed {
        status: KernelStatus,
        wakes: WakeBatch<THREADS>,
    },
}

/// Classification visible before a bounded Receive commits any kernel state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreparedBoundedReceiveOutcome {
    Delivered {
        invocation: ObjectRef,
        envelope_bytes: usize,
    },
    WouldBlock,
    /// Only the exact FIFO head may require an outer mapping/custody terminal. The bounded IPC
    /// commit must not consume this outcome; lifecycle cleanup precedes terminal publication.
    NeedsBulkTerminal {
        invocation: ObjectRef,
        cause: crate::invocation::InvocationTerminalCause,
        status: KernelStatus,
    },
}

/// Compact mechanical result for callers that keep the Receive transaction in scratch.  The
/// complete host-facing `ReceiveResult` remains available through the value wrapper; the formal
/// path only needs the delivery bit, reply handle, encoded length, and exact wake projection.
pub(crate) struct BoundedReceiveCommitOutcome<const THREADS: usize> {
    delivered: bool,
    reply: RawHandle,
    envelope_bytes: usize,
    wakes: WakeBatch<THREADS>,
}

impl<const THREADS: usize> BoundedReceiveCommitOutcome<THREADS> {
    pub(crate) const fn would_block(wakes: WakeBatch<THREADS>) -> Self {
        Self {
            delivered: false,
            reply: RawHandle::INVALID,
            envelope_bytes: 0,
            wakes,
        }
    }

    pub(crate) const fn delivered(&self) -> bool {
        self.delivered
    }

    pub(crate) const fn reply(&self) -> RawHandle {
        self.reply
    }

    pub(crate) const fn envelope_bytes(&self) -> usize {
        self.envelope_bytes
    }

    pub(crate) const fn wakes(&self) -> &WakeBatch<THREADS> {
        &self.wakes
    }
}

/// One move-only Receive transaction: a contiguous terminal FIFO prefix and at most one live
/// Pending head, together with their single joint readiness publication. `PREFIX` bounds the
/// selected queue entries; `EVENTS` bounds newly-won terminal sources, one Audit readable edge, and the endpoint source.
#[must_use = "a bounded Receive must be committed or explicitly aborted"]
pub(crate) struct PreparedBoundedReceive<
    const PREFIX: usize,
    const EVENTS: usize,
    const THREADS: usize,
> {
    endpoint_handle: RawHandle,
    endpoint_capability: Capability,
    provider_table_snapshot: HandleTableSnapshotId,
    now: Deadline,
    reply_revocation: RevocationStamp,
    endpoint: PreparedEndpointReceive<PREFIX>,
    terminals: [Option<PreparedInvocationTerminal>; PREFIX],
    request_releases: [Option<PreparedRequestAttachmentRelease>; PREFIX],
    terminal_count: usize,
    cleanup: [Option<ObjectRef>; PREFIX],
    cleanup_count: usize,
    completed: [Option<ObjectRef>; PREFIX],
    completed_count: usize,
    delivery: Option<PreparedInvocationDelivery>,
    bulk_buffer: Option<ObjectRef>,
    bulk_terminal: Option<(
        ObjectRef,
        crate::invocation::InvocationTerminalCause,
        KernelStatus,
    )>,
    attachments: [RawHandle; MAX_HANDLE_ATTACHMENTS as usize],
    encoded: [u8; shared::kernel_abi::RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES],
    envelope_bytes: usize,
    readiness: PreparedReadinessBatch<THREADS, EVENTS>,
}

impl<const PREFIX: usize, const EVENTS: usize, const THREADS: usize>
    PreparedBoundedReceive<PREFIX, EVENTS, THREADS>
{

    pub(crate) fn request_releases(
        &self,
    ) -> impl Iterator<Item = (usize, &PreparedRequestAttachmentRelease)> + '_ {
        self.request_releases[..self.terminal_count].iter().enumerate()
            .filter_map(|(index, release)| release.as_ref().map(|release| (index, release)))
    }

    pub(crate) fn request_terminal_status(&self, index: usize) -> KernelStatus {
        assert!(index < self.terminal_count);
        self.terminals[index].as_ref()
            .expect("prepared terminal prefix is occupied").result().transport
    }

    /// The caller must finish all joint revalidation before taking any prefix plan.
    pub(crate) fn take_request_release(&mut self, index: usize) -> Option<PreparedRequestAttachmentRelease> {
        assert!(index < self.terminal_count);
        assert!(self.terminals[index].is_some());
        self.request_releases[index].take()
    }
    pub(crate) fn outcome(&self) -> PreparedBoundedReceiveOutcome {
        if let Some((invocation, cause, status)) = self.bulk_terminal {
            return PreparedBoundedReceiveOutcome::NeedsBulkTerminal {
                invocation,
                cause,
                status,
            };
        }
        match self.delivery.as_ref() {
            Some(delivery) => PreparedBoundedReceiveOutcome::Delivered {
                invocation: delivery.object(),
                envelope_bytes: self.envelope_bytes,
            },
            None => PreparedBoundedReceiveOutcome::WouldBlock,
        }
    }

    pub(crate) fn encoded_envelope(&self) -> Option<&[u8]> {
        self.delivery
            .as_ref()
            .map(|_| &self.encoded[..self.envelope_bytes])
    }

    pub(crate) const fn wait_preview(&self) -> &PreparedReadinessBatch<THREADS, EVENTS> {
        &self.readiness
    }
}

/// Build the exact immutable envelope before any Receive publication. `attachments` must come
/// from `preview_request_attachment_delivery` while the same table/object gate is held.
pub(crate) fn prepare_received_invocation_envelope(
    expects_reply: bool,
    call: CallId,
    caller: Option<ObjectRef>,
    endpoint: ObjectRef,
    endpoint_epoch: u64,
    context: CallContext,
    request: InvocationRequest,
    attachment_count: u8,
    attachments: [RawHandle; MAX_HANDLE_ATTACHMENTS as usize],
) -> Result<shared::kernel_abi::ReceivedInvocationEnvelope, KernelStatus> {
    if call != context.call
        || caller != context.current_sender.local_process()
        || attachment_count != request.attachment_count
        || endpoint.kind != HandleType::Endpoint
        || endpoint.generation == 0
        || endpoint_epoch == 0
    {
        return Err(KernelStatus::InvalidDescriptor);
    }
    let envelope = shared::kernel_abi::ReceivedInvocationEnvelope {
        expects_reply,
        delegated: context.delegation.depth != 0,
        interface_revision: request.expected_interface_revision,
        operation: request.operation,
        inline_count: request.inline_count,
        descriptor_word_count: request.descriptor_word_count,
        attachment_count,
        delegation_depth: context.delegation.depth,
        deadline: shared::kernel_abi::AbsoluteDeadline::new(
            context.deadline.ticks,
            context.deadline.clock_epoch,
        ),
        call_slot: call.slot,
        call_generation: call.generation,
        audit_trace_epoch: context.audit_trace.clock_epoch,
        audit_trace_sequence: context.audit_trace.sequence,
        endpoint_slot: endpoint.slot,
        endpoint_generation: endpoint.generation,
        endpoint_epoch,
        origin: context.origin.received_identity()?,
        current_sender: context.current_sender.received_identity()?,
        inline_words: request.inline,
        descriptor_words: request.descriptor_words,
        attachments,
    };
    if envelope.is_well_formed() {
        Ok(envelope)
    } else {
        Err(KernelStatus::InvalidDescriptor)
    }
}

/// Host postcondition adapter for the split Receive mechanism. Production cannot call this after
/// delivery and then attempt fallible copyout; it must use the prepare helper above before FIFO
/// mutation and keep the encoded fixed array under the short-pin permit.
pub(crate) fn encode_received_invocation_envelope<const THREADS: usize>(
    received: &ReceiveResult<THREADS>,
    output: &mut [u8],
) -> Result<usize, KernelStatus> {
    let ReceiveResult::Delivered {
        reply,
        call,
        caller,
        endpoint,
        endpoint_epoch,
        context,
        request,
        attachment_count,
        attachments,
        ..
    } = received
    else {
        return Err(KernelStatus::WouldBlock);
    };
    prepare_received_invocation_envelope(
        *reply != RawHandle::INVALID,
        *call,
        *caller,
        *endpoint,
        *endpoint_epoch,
        *context,
        *request,
        *attachment_count,
        *attachments,
    )?
    .encode(output)
}

#[derive(Debug, PartialEq, Eq)]
pub struct ReplyCommit<const THREADS: usize> {
    /// `Success` 表示 provider result 成为 terminal；DeadlineExceeded 等表示另一个
    /// transport terminal 在 exact authorized reply attempt 中获胜。
    pub invocation_status: KernelStatus,
    pub wakes: WakeBatch<THREADS>,
}

impl<const THREADS: usize> ReplyCommit<THREADS> {
    /// Native20 provider reply status after the actual one-shot consumption commit.
    /// Keep the original transport winner in `invocation_status` for the Invocation
    /// result and audit. A losing authorized Reply still consumed its raw observation,
    /// including the exact deadline boundary, so Native reports `AlreadyCompleted`.
    /// Pre-effect authorization errors return `Err` and never produce this receipt.
    pub const fn native_reply_status(&self) -> KernelStatus {
        match self.invocation_status {
            KernelStatus::Success => KernelStatus::Success,
            _ => KernelStatus::AlreadyCompleted,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplyRequest {
    pub provider: ObjectRef,
    pub now: Deadline,
    pub provider_status: u32,
    pub inline: [u64; 2],
    /// result descriptor 只承载 Move/Delegate/DelegateExact attachments；当 count=0 时必须为 0。
    pub descriptor: RawHandle,
    pub attachment_count: u8,
}

/// Authenticated, effect-free Reply terminal decision plus any invisible result attachment
/// staging. `commit_reply_preterminal` closes the request BorrowScope and publishes/aborts result
/// staging; `commit_reply_terminal` alone may expose the Invocation terminal fact and consume the
/// one-shot ReplyHandle. A bulk MM outer gate inserts mapping terminal cleanup between prepare and those two
/// commit halves.
#[must_use = "a prepared Reply attempt must be aborted or committed inside one IPC authority gate"]
pub(crate) struct PreparedReplyAttempt<const THREADS: usize> {
    reply_handle: RawHandle,
    reply_capability: Capability,
    reply_object: ObjectRef,
    reply_revocation: RevocationStamp,
    provider: ObjectRef,
    invocation: ObjectRef,
    now: Deadline,
    provider_table_snapshot: HandleTableSnapshotId,
    caller_table_snapshot: HandleTableSnapshotId,
    invocation_status: KernelStatus,
    terminal: Option<PreparedInvocationTerminal>,
    terminal_readiness: Option<PreparedInvocationTerminalReadiness<THREADS>>,
    request_release: Option<PreparedRequestAttachmentRelease>,
    result_publish_count: usize,
    preterminal_committed: bool,
}

#[must_use = "a prepared peer Reply must be committed inside one IPC authority gate"]
pub(crate) struct PreparedPeerReply<const THREADS: usize> {
    reply_handle: RawHandle,
    reply_object: ObjectRef,
    invocation: ObjectRef,
    request: ReplyRequest,
    authority: ReplyAuthority,
    provider_table_snapshot: HandleTableSnapshotId,
    invocation_status: KernelStatus,
    terminal: Option<PreparedInvocationTerminal>,
    readiness: Option<PreparedInvocationTerminalReadiness<THREADS>>,
    request_release: Option<PreparedRequestAttachmentRelease>,
    #[cfg(feature = "c4-memory-import")]
    source_move: Option<(RawHandle, Capability)>,
}

#[must_use = "a peer enqueue preview must be committed or aborted inside the IPC gate"]
pub(crate) struct PreparedPeerEnqueue<const THREADS: usize> {
    invocation: ObjectRef,
    call: CallId,
    endpoint: PreparedEndpointEnqueue<THREADS>,
    now: Deadline,
}

impl<const THREADS: usize> PreparedPeerEnqueue<THREADS> {
    pub(crate) const fn invocation(&self) -> ObjectRef { self.invocation }
}

impl<const THREADS: usize> PreparedPeerReply<THREADS> {
    pub(crate) const fn terminal_won(&self) -> bool {
        self.terminal.is_some()
    }

    pub(crate) fn terminal_wait_preview(&self) -> Option<&PreparedReadinessBatch<THREADS, 2>> {
        self.readiness.as_ref().map(PreparedInvocationTerminalReadiness::wait_preview)
    }

    #[cfg(feature = "c4-memory-import")]
    pub(crate) const fn source_move(&self) -> Option<(RawHandle, Capability)> {
        self.source_move
    }
}

impl<const THREADS: usize> PreparedReplyAttempt<THREADS> {

    /// Borrow the original request-scope plan before the joint terminal revalidation.
    pub(crate) fn request_release(&self) -> Option<&PreparedRequestAttachmentRelease> {
        self.request_release.as_ref()
    }

    /// Only the outer typed lifecycle composite may consume this plan after every
    /// joint recheck and before the original IPC preterminal tail.
    pub(crate) fn take_request_release(&mut self) -> Option<PreparedRequestAttachmentRelease> {
        assert!(!self.preterminal_committed);
        self.request_release.take()
    }
    pub(crate) const fn invocation(&self) -> ObjectRef {
        self.invocation
    }

    pub(crate) const fn terminal_won(&self) -> bool {
        self.terminal.is_some()
    }

    pub(crate) fn terminal_cause(&self) -> Option<crate::invocation::InvocationTerminalCause> {
        self.terminal.as_ref().map(|terminal| terminal.cause())
    }

    pub(crate) fn terminal_wait_preview(&self) -> Option<&PreparedReadinessBatch<THREADS, 2>> {
        self.terminal_readiness
            .as_ref()
            .map(PreparedInvocationTerminalReadiness::wait_preview)
    }
}

fn readiness_preview_matches<const THREADS: usize>(
    expected: &PreparedReadinessBatch<THREADS, 2>,
    actual: &PreparedReadinessBatch<THREADS, 2>,
) -> bool {
    expected.wakes() == actual.wakes() && expected.entries().eq(actual.entries())
}

/// Split caller-authorized Cancel. It has no result staging or one-shot Reply object, but request
/// BorrowScope cleanup must still be delayed until the lifecycle/MM outer gate has restored a bulk
/// Buffer mapping.
#[must_use = "a prepared Cancel must commit inside one IPC authority gate"]
pub(crate) struct PreparedCancelAttempt<const THREADS: usize> {
    invocation_handle: RawHandle,
    invocation_capability: Capability,
    invocation_revocation: RevocationStamp,
    caller_table_snapshot: HandleTableSnapshotId,
    provider_table_snapshot: HandleTableSnapshotId,
    now: Deadline,
    invocation: ObjectRef,
    terminal: PreparedInvocationTerminal,
    terminal_readiness: PreparedInvocationTerminalReadiness<THREADS>,
    request_release: Option<PreparedRequestAttachmentRelease>,
    preterminal_committed: bool,
}

impl<const THREADS: usize> PreparedCancelAttempt<THREADS> {

    /// Borrow the original request-scope plan before the joint terminal revalidation.
    pub(crate) fn request_release(&self) -> Option<&PreparedRequestAttachmentRelease> {
        self.request_release.as_ref()
    }

    /// Only the outer typed lifecycle composite may consume this plan after every
    /// joint recheck and before the original IPC preterminal tail.
    pub(crate) fn take_request_release(&mut self) -> Option<PreparedRequestAttachmentRelease> {
        assert!(!self.preterminal_committed);
        self.request_release.take()
    }
    pub(crate) const fn invocation(&self) -> ObjectRef {
        self.invocation
    }

    pub(crate) const fn terminal_cause(&self) -> crate::invocation::InvocationTerminalCause {
        self.terminal.cause()
    }

    pub(crate) fn wait_preview(&self) -> &PreparedReadinessBatch<THREADS, 2> {
        self.terminal_readiness.wait_preview()
    }
}

/// Exact deadline or kernel-observed transport-failure terminal. Both producers share the same
/// request-custody release and readiness publication; the authority-minted terminal retains the
/// distinct cause and result.
#[must_use = "a prepared transport terminal must commit inside one IPC authority gate"]
pub(crate) struct PreparedTransportTerminalAttempt<const THREADS: usize> {
    invocation: ObjectRef,
    provider_table_snapshot: HandleTableSnapshotId,
    now: Deadline,
    terminal: PreparedInvocationTerminal,
    terminal_readiness: PreparedInvocationTerminalReadiness<THREADS>,
    request_release: Option<PreparedRequestAttachmentRelease>,
    preterminal_committed: bool,
}

impl<const THREADS: usize> PreparedTransportTerminalAttempt<THREADS> {

    /// Borrow the original request-scope plan before the joint terminal revalidation.
    pub(crate) fn request_release(&self) -> Option<&PreparedRequestAttachmentRelease> {
        self.request_release.as_ref()
    }

    /// Only the outer typed lifecycle composite may consume this plan after every
    /// joint recheck and before the original IPC preterminal tail.
    pub(crate) fn take_request_release(&mut self) -> Option<PreparedRequestAttachmentRelease> {
        assert!(!self.preterminal_committed);
        self.request_release.take()
    }
    pub(crate) const fn invocation(&self) -> ObjectRef {
        self.invocation
    }

    pub(crate) const fn terminal_cause(&self) -> crate::invocation::InvocationTerminalCause {
        self.terminal.cause()
    }

    pub(crate) const fn result(&self) -> InvocationResult {
        self.terminal.result()
    }

    pub(crate) fn wait_preview(&self) -> &PreparedReadinessBatch<THREADS, 2> {
        self.terminal_readiness.wait_preview()
    }
}

/// One exact ProviderDead terminal prepared after D90 has closed the provider to new execution.
/// Endpoint closure is durable and may span retries; this token keeps one Invocation Pending until
/// its request scope and any MM-backed bulk projection have been returned.
#[must_use = "a prepared provider-death Invocation must commit inside one IPC/D90 gate"]
pub(crate) struct PreparedProviderDeadAttempt<const THREADS: usize> {
    invocation: ObjectRef,
    terminal: PreparedInvocationTerminal,
    terminal_readiness: PreparedInvocationTerminalReadiness<THREADS>,
    request_release: Option<PreparedRequestAttachmentRelease>,
    preterminal_committed: bool,
}

impl<const THREADS: usize> PreparedProviderDeadAttempt<THREADS> {

    /// Borrow the original request-scope plan before the joint terminal revalidation.
    pub(crate) fn request_release(&self) -> Option<&PreparedRequestAttachmentRelease> {
        self.request_release.as_ref()
    }

    /// Only the outer typed lifecycle composite may consume this plan after every
    /// joint recheck and before the original IPC preterminal tail.
    pub(crate) fn take_request_release(&mut self) -> Option<PreparedRequestAttachmentRelease> {
        assert!(!self.preterminal_committed);
        self.request_release.take()
    }
    pub(crate) const fn invocation(&self) -> ObjectRef {
        self.invocation
    }

    pub(crate) const fn terminal_cause(&self) -> crate::invocation::InvocationTerminalCause {
        self.terminal.cause()
    }

    pub(crate) fn wait_preview(&self) -> &PreparedReadinessBatch<THREADS, 2> {
        self.terminal_readiness.wait_preview()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct TakeResultCommit {
    pub result: InvocationResult,
    /// terminal fact 已经成立后，attachment 取回仍可能因撤销/过期失败。
    /// 该失败也会一次性消费并释放整组 reservation。
    pub delivery_status: KernelStatus,
    pub attachment_count: u8,
    pub attachments: [RawHandle; MAX_HANDLE_ATTACHMENTS as usize],
}

#[must_use = "provider-death wakes and reclaim evidence must be consumed"]
#[derive(Debug, PartialEq, Eq)]
pub struct IpcProviderDeath<const THREADS: usize> {
    pub invalidated_endpoints: usize,
    pub drained_invocations: usize,
    pub wakes: WakeBatch<THREADS>,
    receipt: IpcReclaimReceipt,
}

impl<const THREADS: usize> IpcProviderDeath<THREADS> {
    pub const fn provider(&self) -> ObjectRef {
        self.receipt.provider()
    }

    pub fn into_parts(self) -> (usize, usize, WakeBatch<THREADS>, IpcReclaimReceipt) {
        (
            self.invalidated_endpoints,
            self.drained_invocations,
            self.wakes,
            self.receipt,
        )
    }

    /// Opaque proof that the IPC authority observed no remaining live Endpoint or Pending
    /// Invocation for the exact provider generation. Counts and wakes are operational output;
    /// they are deliberately not part of the stable reclaim identity and may be zero on retry.
    pub fn into_receipt(self) -> IpcReclaimReceipt {
        self.receipt
    }
}

/// Authority-minted D90 IPC reclaim evidence. It is not a wire object, capability or caller-
/// constructible fact: only the full Endpoint+Invocation+Reply+WaitCore provider-death gate may
/// mint it after its post-condition is true.
#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub struct IpcReclaimReceipt {
    provider: ObjectRef,
}

impl IpcReclaimReceipt {
    pub const fn provider(&self) -> ObjectRef {
        self.provider
    }

    #[cfg(test)]
    pub(crate) const fn for_test(provider: ObjectRef) -> Self {
        Self { provider }
    }
}

pub struct IpcAuthority<
    'a,
    const ENDPOINTS: usize,
    const QUEUE: usize,
    const INVOCATIONS: usize,
    const REPLIES: usize,
    const THREADS: usize,
    const SOURCES: usize,
    const REGISTRATIONS: usize,
> {
    endpoints: &'a mut EndpointArena<ENDPOINTS, QUEUE>,
    invocations: &'a mut InvocationArena<INVOCATIONS>,
    replies: &'a mut ReplyArena<REPLIES>,
    waits: &'a mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
}

impl<
        'a,
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const INVOCATIONS: usize,
        const REPLIES: usize,
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    > IpcAuthority<'a, ENDPOINTS, QUEUE, INVOCATIONS, REPLIES, THREADS, SOURCES, REGISTRATIONS>
{
    pub fn new(
        endpoints: &'a mut EndpointArena<ENDPOINTS, QUEUE>,
        invocations: &'a mut InvocationArena<INVOCATIONS>,
        replies: &'a mut ReplyArena<REPLIES>,
        waits: &'a mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Self {
        Self {
            endpoints,
            invocations,
            replies,
            waits,
        }
    }

    /// Narrow read-only view used by whole-authority lifecycle composites. Callers must finish
    /// every fallible WaitCore preflight before borrowing the IPC object router for commit.
    pub(crate) const fn wait_core(&self) -> &WaitCore<THREADS, SOURCES, REGISTRATIONS> {
        self.waits
    }

    /// Infallible WaitCore commit half for a previously prepared whole-authority transaction.
    pub(crate) fn wait_core_mut(&mut self) -> &mut WaitCore<THREADS, SOURCES, REGISTRATIONS> {
        self.waits
    }

    /// Borrow the existing IPC+external object composite for a short kernel-local commit gate.
    /// The returned router contains no new authority and cannot outlive this IPC borrow.
    pub(crate) fn object_router<'b, O: ObjectAccess>(
        &'b mut self,
        external: &'b mut O,
    ) -> IpcObjectRouter<
        'b,
        O,
        ENDPOINTS,
        QUEUE,
        INVOCATIONS,
        REPLIES,
        THREADS,
        SOURCES,
        REGISTRATIONS,
    > {
        IpcObjectRouter {
            endpoints: self.endpoints,
            invocations: self.invocations,
            replies: self.replies,
            waits: self.waits,
            external,
        }
    }

    pub fn publish_endpoint<I: CallerIdentityAccess, const PERMITS: usize>(
        &mut self,
        permits: &mut PublicationPermitArena<PERMITS>,
        identities: &I,
        permit: PublicationPermitId,
        endpoint: ObjectRef,
        provider: ObjectRef,
    ) -> Result<u64, KernelStatus> {
        EndpointAuthority::new(self.endpoints, self.waits)
            .publish_with_permit(permits, identities, permit, endpoint, provider)
    }

    /// slow-path InvokeStart。caller Endpoint grant、immutable operation policy、输出
    /// handle slot、Invocation/source 和 queue readiness 全部在 publish 前验证。
    #[allow(clippy::too_many_arguments)]
    pub fn invoke_start<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        request: InvokeStartRequest,
        now: Deadline,
    ) -> Result<InvokeStartResult<THREADS>, KernelStatus> {
        self.invoke_start_routed(
            caller_table,
            InvocationPeerTable::Distinct(provider_table),
            external_objects,
            policy,
            identities,
            request,
            now,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn invoke_start_routed<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        request: InvokeStartRequest,
        now: Deadline,
    ) -> Result<InvokeStartResult<THREADS>, KernelStatus> {
        if caller_table.available() == 0 {
            return Err(KernelStatus::HandleTableFull);
        }
        let mut provider_table = provider_table;
        let prepared = self.prepare_caller_invocation(
            caller_table,
            &mut provider_table,
            external_objects,
            policy,
            identities,
            &request,
            now,
            ENDPOINT_INVOKE,
            InvokeMode::Start,
            true,
        )?;
        if let Err(status) = preflight_direct_generic_attachments(&prepared, external_objects) {
            self.abort_caller_invocation(
                caller_table,
                &mut provider_table,
                external_objects,
                prepared,
            );
            return Err(status);
        }
        if let Err(status) = self.revalidate_caller_own_guard(caller_table, &prepared) {
            self.abort_caller_invocation(
                caller_table,
                &mut provider_table,
                external_objects,
                prepared,
            );
            return Err(status);
        }
        Ok(self.commit_invoke_start(caller_table, &mut provider_table, prepared))
    }

    /// Prepare the formal direct-Start slice without publishing FIFO, audit, handle, or endpoint
    /// readiness. The existing caller-invocation token owns the invisible create and rollback;
    /// this wrapper adds the exact table topology and future endpoint readiness proof.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_invoke_start<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        request: InvokeStartRequest,
        now: Deadline,
    ) -> Result<PreparedInvokeStart<THREADS>, KernelStatus> {
        let mut output = core::mem::MaybeUninit::uninit();
        unsafe {
            self.prepare_invoke_start_into(
                caller_table,
                provider_table,
                external_objects,
                policy,
                identities,
                request,
                now,
                &mut None,
                output.as_mut_ptr(),
            )?;
            Ok(output.assume_init())
        }
    }

    /// Direct-output form for a caller-owned operation scratch. The invisible Invocation stays
    /// the rollback owner until every field of `output` has been initialized. Abort/generic
    /// destroy run as siblings of the live prepare frame.
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn prepare_invoke_start_into<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        request: InvokeStartRequest,
        now: Deadline,
        audit_failure: &mut Option<AuditCapacityFailure>,
        output: *mut PreparedInvokeStart<THREADS>,
    ) -> Result<(), KernelStatus> {
        *audit_failure = None;
        let mut created = None;
        match self
            .prepare_invoke_start_live_into::<P, O, I, CALLER_HANDLES, PROVIDER_HANDLES, false>(
                caller_table,
                provider_table,
                external_objects,
                policy,
                identities,
                request,
                now,
                None,
                &mut created,
                audit_failure,
                output,
            ) {
            Ok(()) => Ok(()),
            Err(status) => {
                if let Some(token) = created {
                    self.abort_created_caller_invocation(
                        caller_table,
                        provider_table,
                        external_objects,
                        token,
                    );
                }
                Err(status)
            }
        }
    }

    /// Lifecycle-proof gated ordinary PM Start; the Invocation is still allocated by the original core.
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn prepare_ordinary_start_permit_invoke_start_into<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        request: InvokeStartRequest,
        now: Deadline,
        proof: &PreparedOrdinaryStartPermitMove,
        audit_failure: &mut Option<AuditCapacityFailure>,
        output: *mut PreparedInvokeStart<THREADS>,
    ) -> Result<(), KernelStatus> {
        *audit_failure = None;
        let mut created = None;
        match self
            .prepare_invoke_start_live_into::<P, O, I, CALLER_HANDLES, PROVIDER_HANDLES, false>(
                caller_table,
                provider_table,
                external_objects,
                policy,
                identities,
                request,
                now,
                Some(proof),
                &mut created,
                audit_failure,
                output,
            ) {
            Ok(()) => Ok(()),
            Err(status) => {
                if let Some(token) = created {
                    self.abort_created_caller_invocation(
                        caller_table,
                        provider_table,
                        external_objects,
                        token,
                    );
                }
                Err(status)
            }
        }
    }

    /// Direct-output bulk Start prepare. This shares the live caller producer and all of its
    /// route/table/request/context/reply preflight checks, while admitting exactly one borrowed
    /// Buffer attachment for the lifecycle-owned MM custody gate. The lifecycle remains the sole
    /// authority for deciding whether that Buffer is actually MM-backed and mappable.
    ///
    /// # Safety
    ///
    /// `output` must be aligned writable storage for an unpublished
    /// [`PreparedInvokeStart`], disjoint from all inputs. On error it is uninitialized and the
    /// method has already consumed any created-invocation rollback internally.
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn prepare_invoke_start_bulk_into<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        request: InvokeStartRequest,
        now: Deadline,
        audit_failure: &mut Option<AuditCapacityFailure>,
        output: *mut PreparedInvokeStart<THREADS>,
    ) -> Result<(), KernelStatus> {
        *audit_failure = None;
        let mut created = None;
        match self
            .prepare_invoke_start_live_into::<P, O, I, CALLER_HANDLES, PROVIDER_HANDLES, true>(
                caller_table,
                provider_table,
                external_objects,
                policy,
                identities,
                request,
                now,
                None,
                &mut created,
                audit_failure,
                output,
            ) {
            Ok(()) => Ok(()),
            Err(status) => {
                if let Some(token) = created {
                    self.abort_created_caller_invocation(
                        caller_table,
                        provider_table,
                        external_objects,
                        token,
                    );
                }
                Err(status)
            }
        }
    }

    /// Metadata authority is the real delivered Namespace Borrow, not call scalars.
    /// No retain, allocation, content copy or deadline renewal occurs here.
    pub(crate) fn namespace_borrow_binding<const H: usize>(
        &mut self, table: &HandleTable<H>, provider: ObjectRef, raw: RawHandle,
        call: CallId, now: Deadline,
    ) -> Result<crate::endpoint::NamespaceBinding, KernelStatus> {
        let capability = *table.resolve(raw, HandleType::Namespace, Rights::NONE)?;
        let invocation = InvocationAuthority::new(self.invocations, self.waits).object_for_call(call)?;
        if capability.borrowed_invocation()? != Some(invocation)
            || crate::capability::exact_borrowed_request_attachment(table, invocation, capability.object)?
                != (raw, Rights::NONE)
        { return Err(KernelStatus::OperationDenied); }
        self.namespace_scope_binding(table, provider, invocation, capability.object, raw, capability.grant, now)
    }

    fn namespace_scope_binding<const H: usize>(
        &mut self, table: &HandleTable<H>, provider: ObjectRef, invocation: ObjectRef,
        namespace: ObjectRef, raw: RawHandle, grant: GrantCeiling, now: Deadline,
    ) -> Result<crate::endpoint::NamespaceBinding, KernelStatus> {
        if crate::capability::exact_borrowed_request_attachment(table, invocation, namespace)?
            != (raw, Rights::NONE)
        { return Err(KernelStatus::OperationDenied); }
        let view = self.endpoints.namespace_binding(namespace)?;
        let endpoint = self.endpoints.namespace_endpoint(namespace)?;
        let current = self.endpoints.current_revocation(namespace)?;
        let route = EndpointAuthority::new(self.endpoints, self.waits).route(endpoint)?;
        let authority = InvocationAuthority::new(self.invocations, self.waits);
        if !authority.is_pending(invocation)? { return Err(KernelStatus::AlreadyCompleted); }
        let binding = authority.reply_binding(invocation)?;
        let context = authority.call_context(invocation)?;
        let request = authority.request(invocation)?;
        let audit = authority.audit_binding(invocation)?;
        if view.owner != provider || binding.authority.provider != provider || route.provider != provider
            || binding.caller != Some(view.target) || context.current_sender.local_process() != Some(view.target)
            || context.current_sender != context.origin || context.delegation.depth != 0
            || context.delegation.parent_call.is_some() || binding.authority.endpoint != endpoint
            || binding.authority.endpoint_epoch != route.endpoint_epoch
            || audit.interface_id != shared::namespace::INTERFACE_ID
            || audit.interface_revision != shared::namespace::INTERFACE_REVISION
            || audit.operation_set_id != shared::namespace::OPERATION_SET_ID
            || request.expected_interface_revision != shared::namespace::INTERFACE_REVISION
            || !matches!(request.operation, shared::namespace::READ | shared::namespace::REPORT_HANDOFF
                | shared::namespace::LAUNCH_NODE | shared::namespace::STOP_NODE
                | shared::namespace::REPORT_NODE_READY | shared::namespace::OBSERVE_NODE
                |shared::namespace::USER_LOOKUP|shared::namespace::USER_LAUNCH|shared::namespace::USER_OBSERVE|shared::namespace::USER_STOP)
            || grant.bounds.deadline != context.deadline
        { return Err(KernelStatus::StalePermit); }
        // CallContext.revocation names the Invocation observation, while this Borrow
        // must be checked against the actual Namespace source revocation.
        grant.permits(Rights::NONE, now, 0, current).map_err(map_grant_use_error)?;
        if now.clock_epoch != context.deadline.clock_epoch { return Err(KernelStatus::ClockEpochMismatch); }
        if now.ticks >= context.deadline.ticks { return Err(KernelStatus::DeadlineExceeded); }
        Ok(view)
    }

    fn preflight_namespace_receive<O: ObjectAccess, const H: usize>(
        &mut self, table: &HandleTable<H>, objects: &O, provider: ObjectRef,
        invocation: ObjectRef, now: Deadline,
    ) -> Result<(), KernelStatus> {
        let request = InvocationAuthority::new(self.invocations, self.waits).request(invocation)?;
        let audit = InvocationAuthority::new(self.invocations, self.waits).audit_binding(invocation)?;
        if audit.interface_id != shared::namespace::INTERFACE_ID { return Ok(()); }
        let (namespace, raw, rights) = crate::capability::borrowed_namespace_request_attachment(table, invocation)?;
        if rights != Rights::NONE { return Err(KernelStatus::OperationDenied); }
        let grant = published_request_attachment_grant(table, invocation, raw, TransferMode::Borrow)?;
        self.namespace_scope_binding(table, provider, invocation, namespace, raw, grant, now)?;
        if shared::namespace::user_actions::is_operation(request.operation){
            if !shared::namespace::user_actions::request_shape(request.operation,request.inline_count,request.inline,request.descriptor_word_count,request.attachment_count){return Err(KernelStatus::InvalidDescriptor);}
            if matches!(request.operation,shared::namespace::USER_LOOKUP|shared::namespace::USER_LAUNCH){
                let(body,_,rights)=borrowed_request_attachment_excluding(table,invocation,namespace)?;
                if body.kind!=HandleType::Buffer||rights!=BUFFER_READ||objects.buffer_len(body)?as u64!=request.inline[0]{return Err(KernelStatus::InvalidDescriptor);}
            }return Ok(());
        }
        if matches!(request.operation, shared::namespace::REPORT_HANDOFF | shared::namespace::LAUNCH_NODE
            | shared::namespace::STOP_NODE | shared::namespace::REPORT_NODE_READY
            | shared::namespace::OBSERVE_NODE) {
            return if (request.operation == shared::namespace::REPORT_HANDOFF
                    && request.inline_count == 0 && request.inline.iter().all(|word| *word == 0)
                    || request.operation == shared::namespace::LAUNCH_NODE
                    && request.inline_count == 1 && request.inline[0] != 0
                    && request.inline[0] <= u32::MAX as u64 && request.inline[1] == 0
                    || request.operation == shared::namespace::STOP_NODE
                    && request.inline_count == 2 && request.inline[0] != 0
                    && request.inline[0] <= u32::MAX as u64 && request.inline[1] != 0
                    || request.operation == shared::namespace::REPORT_NODE_READY
                    && request.inline_count == 0 && request.inline.iter().all(|word| *word == 0)
                    || request.operation == shared::namespace::OBSERVE_NODE
                    && request.inline_count == 2 && request.inline[0] != 0
                    && request.inline[0] <= u32::MAX as u64 && request.inline[1] != 0)
                && request.descriptor_word_count == 0
                && request.descriptor_words.iter().all(|word| *word == 0)
                && request.attachment_count == 1 {
                Ok(())
            } else {
                Err(KernelStatus::InvalidDescriptor)
            };
        }
        let (path, _, rights) = borrowed_request_attachment_excluding(table, invocation, namespace)?;
        if path.kind != HandleType::Buffer || rights != BUFFER_READ
            || request.descriptor_word_count != 1
            || objects.buffer_len(path)? as u64 != request.descriptor_words[0]
        { return Err(KernelStatus::InvalidDescriptor); }
        Ok(())
    }

    fn preflight_namespace_reply_result<O: ObjectAccess, const H: usize>(
        &mut self, table: &HandleTable<H>, objects: &O, invocation: ObjectRef,
        reply: ReplyRequest, attachments: &[TransferRequest],
    ) -> Result<(), KernelStatus> {
        let audit = InvocationAuthority::new(self.invocations, self.waits).audit_binding(invocation)?;
        if audit.interface_id != shared::namespace::INTERFACE_ID { return Ok(()); }
        let status = shared::namespace::NamespaceStatus::from_raw(reply.provider_status)
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if status != shared::namespace::NamespaceStatus::Ok {
            if reply.inline != [0; 2] || !attachments.is_empty() { return Err(KernelStatus::InvalidDescriptor); }
            return Ok(());
        }
        let (namespace, raw, rights) = crate::capability::borrowed_namespace_request_attachment(table, invocation)?;
        if rights != Rights::NONE { return Err(KernelStatus::OperationDenied); }
        let call = InvocationAuthority::new(self.invocations, self.waits).call_id(invocation)?;
        self.namespace_borrow_binding(table, reply.provider, raw, call, reply.now)?;
        let authority = InvocationAuthority::new(self.invocations, self.waits);
        let request = authority.request(invocation)?;
        let context = authority.call_context(invocation)?;
        if shared::namespace::user_actions::is_operation(request.operation){
            let bytes=match request.operation{
                shared::namespace::USER_LOOKUP if reply.inline==[shared::native_action::TARGET_BYTES as u64,0]&&attachments.len()==1=>shared::native_action::TARGET_BYTES,
                shared::namespace::USER_LAUNCH|shared::namespace::USER_STOP if reply.inline[0]!=0&&reply.inline[1]!=0&&attachments.is_empty()=>0,
                shared::namespace::USER_OBSERVE if reply.inline[0]!=0&&reply.inline[1]!=0&&attachments.len()<=1=>if attachments.is_empty(){0}else{shared::completion_record::COMPLETION_RECORD_BYTES},
                _=>return Err(KernelStatus::InvalidDescriptor),
            };
            if bytes!=0{let a=attachments[0];let cap=*table.resolve(a.source,HandleType::Buffer,BUFFER_READ)?;
                if cap.is_borrowed()||a.mode!=TransferMode::Move||a.requested!=GrantBounds::new(BUFFER_READ,context.deadline,0,0)
                    ||cap.grant.bounds!=a.requested||objects.buffer_len(cap.object)?!=bytes{return Err(KernelStatus::InvalidDescriptor);}}
            return Ok(());
        }
        if request.operation == shared::namespace::REPORT_HANDOFF {
            if !attachments.is_empty()
                || reply.inline[1] != 0
                || reply.inline[0] == 0
                || self.endpoints.namespace_endpoint(namespace)?
                    != authority.reply_binding(invocation)?.authority.endpoint
            { return Err(KernelStatus::InvalidDescriptor); }
            return Ok(());
        }
        if request.operation == shared::namespace::LAUNCH_NODE {
            if !attachments.is_empty() || reply.inline[0] == 0 || reply.inline[1] == 0
                || self.endpoints.namespace_endpoint(namespace)?
                    != authority.reply_binding(invocation)?.authority.endpoint
            { return Err(KernelStatus::InvalidDescriptor); }
            return Ok(());
        }
        if request.operation == shared::namespace::STOP_NODE {
            if !attachments.is_empty() || reply.inline[0] == 0
                || reply.inline[1] != request.inline[1]
                || self.endpoints.namespace_endpoint(namespace)?
                    != authority.reply_binding(invocation)?.authority.endpoint
            { return Err(KernelStatus::InvalidDescriptor); }
            return Ok(());
        }
        if request.operation == shared::namespace::REPORT_NODE_READY {
            if !attachments.is_empty() || reply.inline[0] == 0 || reply.inline[1] == 0
                || self.endpoints.namespace_endpoint(namespace)?
                    != authority.reply_binding(invocation)?.authority.endpoint
            { return Err(KernelStatus::InvalidDescriptor); }
            return Ok(());
        }
        if request.operation == shared::namespace::OBSERVE_NODE {
            if !attachments.is_empty() || reply.inline[1] == 0
                || shared::namespace::NodeObservation::from_raw(reply.inline[0]).is_none()
                || self.endpoints.namespace_endpoint(namespace)?
                    != authority.reply_binding(invocation)?.authority.endpoint
            { return Err(KernelStatus::InvalidDescriptor); }
            return Ok(());
        }
        let count = reply.inline[0];
        if count > request.inline[1] || count > shared::namespace::READ_MAX_BYTES || reply.inline[1] > 1
            || (count == 0 && (reply.inline[1] != 1 || !attachments.is_empty()))
            || (count != 0 && attachments.len() != 1)
        { return Err(KernelStatus::InvalidDescriptor); }
        if let Some(attachment) = attachments.first() {
            let buffer = *table.resolve(attachment.source, HandleType::Buffer, crate::capability::BUFFER_READ)?;
            if buffer.is_borrowed() || attachment.mode != shared::kernel_abi::TransferMode::Move
                || attachment.requested != GrantBounds::new(crate::capability::BUFFER_READ, context.deadline, 0, 0)
                || buffer.grant.bounds != attachment.requested
                || objects.buffer_len(buffer.object)? as u64 != count
            { return Err(KernelStatus::InvalidDescriptor); }
        }
        // The borrowed object identity remains joined even for the scalar-only EOF success.
        if self.endpoints.namespace_endpoint(namespace)? != authority.reply_binding(invocation)?.authority.endpoint {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    fn preflight_pm_completion_reply_result<O: ObjectAccess, const H: usize>(
        &mut self, table: &HandleTable<H>, objects: &O, invocation: ObjectRef,
        reply: ReplyRequest, attachments: &[TransferRequest],
    ) -> Result<(), KernelStatus> {
        let authority = InvocationAuthority::new(self.invocations, self.waits);
        let audit = authority.audit_binding(invocation)?;
        if audit.interface_id != shared::process_service::INTERFACE_ID { return Ok(()); }
        let request = authority.request(invocation)?;
        let context = authority.call_context(invocation)?;
        if request.operation != shared::process_service::FETCH_COMPLETION
            || reply.provider_status != 0 || reply.inline[0] == 0 {
            return if attachments.is_empty() { Ok(()) } else { Err(KernelStatus::InvalidDescriptor) };
        }
        let fetch = shared::process_service::FetchCompletionRequest::new(request.inline[0], request.inline[1])
            .ok_or(KernelStatus::InvalidDescriptor)?;
        if attachments.len() != 1 { return Err(KernelStatus::InvalidDescriptor); }
        let attachment = attachments[0];
        let buffer = *table.resolve(attachment.source, HandleType::Buffer, BUFFER_READ)?;
        if buffer.is_borrowed() || attachment.mode != TransferMode::Move
            || attachment.requested != GrantBounds::new(BUFFER_READ, context.deadline, 0, 0)
            || buffer.grant.bounds != attachment.requested
            || objects.buffer_len(buffer.object)? as u64 != fetch.chunk_bytes()
        { return Err(KernelStatus::InvalidDescriptor); }
        Ok(())
    }

    fn caller_invoke_authority<I: CallerIdentityAccess, const H: usize>(
        &self, table: &HandleTable<H>, identities: &I, request: &InvokeStartRequest,
        required: Rights, now: Deadline,
    ) -> Result<CallerInvokeAuthority, KernelStatus> {
        let kind = request.endpoint.decode().ok_or(KernelStatus::InvalidHandle)?.kind;
        if kind == HandleType::Endpoint {
            let capability = *table.resolve(request.endpoint, HandleType::Endpoint, required)?;
            return Ok(CallerInvokeAuthority { endpoint: capability.object, capability, namespace: None });
        }
        if kind != HandleType::Namespace || required != ENDPOINT_INVOKE
            || request.request.expected_interface_revision != shared::namespace::INTERFACE_REVISION
        { return Err(KernelStatus::UnsupportedOperation); }
        let namespace_right = match request.request.operation {
            shared::namespace::READ
                if request.request.inline_count == 2 && request.request.attachment_count == 2
                    && request.request.inline[1] != 0
                    && request.request.inline[1] <= shared::namespace::READ_MAX_BYTES
                    && request.request.inline[0].checked_add(request.request.inline[1]).is_some() =>
                shared::namespace::RIGHT_READ,
            shared::namespace::REPORT_HANDOFF
                if request.request.inline_count == 0 && request.request.attachment_count == 1
                    && request.request.inline == [0; shared::kernel_abi::MAX_INLINE_WORDS as usize] =>
                shared::namespace::RIGHT_REPORT_HANDOFF,
            shared::namespace::LAUNCH_NODE
                if request.request.inline_count == 1 && request.request.attachment_count == 1
                    && request.request.inline[0] != 0
                    && request.request.inline[0] <= u32::MAX as u64
                    && request.request.inline[1] == 0 =>
                shared::namespace::RIGHT_LAUNCH_NODE,
            shared::namespace::STOP_NODE
                if request.request.inline_count == 2 && request.request.attachment_count == 1
                    && request.request.inline[0] != 0
                    && request.request.inline[0] <= u32::MAX as u64
                    && request.request.inline[1] != 0 =>
                shared::namespace::RIGHT_STOP_NODE,
            shared::namespace::REPORT_NODE_READY
                if request.request.inline_count == 0 && request.request.attachment_count == 1
                    && request.request.inline == [0; shared::kernel_abi::MAX_INLINE_WORDS as usize] =>
                shared::namespace::RIGHT_REPORT_NODE_READY,
            shared::namespace::OBSERVE_NODE
                if request.request.inline_count == 2 && request.request.attachment_count == 1
                    && request.request.inline[0] != 0
                    && request.request.inline[0] <= u32::MAX as u64
                    && request.request.inline[1] != 0 =>
                shared::namespace::RIGHT_OBSERVE_NODE,
            operation if shared::namespace::user_actions::request_shape(operation,request.request.inline_count,request.request.inline,
                request.request.descriptor_word_count,request.request.attachment_count)=>shared::namespace::start_right(operation).ok_or(KernelStatus::OperationDenied)?,
            _ => return Err(KernelStatus::UnsupportedOperation),
        };
        let capability = *table.resolve(request.endpoint, HandleType::Namespace,
            Rights::from_bits(namespace_right))?;
        if capability.is_borrowed() { return Err(KernelStatus::OperationDenied); }
        let view = self.endpoints.namespace_binding(capability.object)?;
        let caller = identities.sealed_caller(request.caller)?;
        let (assembly,package_instance)=match caller.subject{
            crate::lifecycle::ExecutionSubject::System{assembly,package_instance}=>(assembly,package_instance),
            crate::lifecycle::ExecutionSubject::User(_)=>match caller.issuer{crate::lifecycle::PermitIssuer::Assembler{assembly}=>(assembly,caller.package_instance),_=>return Err(KernelStatus::OperationDenied)},
            _=>return Err(KernelStatus::OperationDenied),
        };
        if view.target != request.caller || caller.process != request.caller
            || view.assembly_revision != assembly.raw() || view.package_instance != package_instance.raw()
        { return Err(KernelStatus::OperationDenied); }
        let provider = identities.sealed_caller(view.owner)?;
        if !matches!(provider.subject, crate::lifecycle::ExecutionSubject::BootRoot { generation, .. }
            if generation == view.boot_generation)
            || provider.workspace != caller.workspace
        { return Err(KernelStatus::StalePermit); }
        let endpoint = self.endpoints.namespace_endpoint(capability.object)?;
        let current = self.endpoints.current_revocation(capability.object)?;
        capability.grant.permits(Rights::from_bits(namespace_right), request.deadline, 1, current)
            .map_err(map_grant_use_error)?;
        if request.deadline.clock_epoch != now.clock_epoch { return Err(KernelStatus::ClockEpochMismatch); }
        if request.deadline.ticks <= now.ticks { return Err(KernelStatus::DeadlineExceeded); }
        Ok(CallerInvokeAuthority { capability, endpoint, namespace: Some(capability.object) })
    }

    /// Live Start prepare shared by the ordinary NoBulk and lifecycle-gated bulk direct-output
    /// seams. Does not abort the invisible create.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn prepare_invoke_start_live_into<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
        const BULK: bool,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        request: InvokeStartRequest,
        now: Deadline,
        ordinary_start_permit: Option<&PreparedOrdinaryStartPermitMove>,
        created: &mut Option<CreatedCallerAbort>,
        audit_failure: &mut Option<AuditCapacityFailure>,
        output: *mut PreparedInvokeStart<THREADS>,
    ) -> Result<(), KernelStatus> {
        *audit_failure = None;
        // The shared caller producer validates the actual immutable descriptor and policy
        // before creating an Invocation. Its NoBulk gate admits only the existing exact
        // Header Borrow + Source Move ordinary phase, rather than guessing from count alone.
        validate_process(request.caller)?;
        let source = self.caller_invoke_authority(caller_table, identities, &request, ENDPOINT_INVOKE, now)?;
        let endpoint_capability = source.capability;
        let endpoint_revocation = self.endpoints.current_revocation(endpoint_capability.object)?;
        let route = EndpointAuthority::new(self.endpoints, self.waits).preflight_invoke(source.endpoint)?;
        match &*provider_table {
            InvocationPeerTable::SameProcess
                if route.provider == request.caller && CALLER_HANDLES == PROVIDER_HANDLES => {}
            InvocationPeerTable::Distinct(_)
                if route.provider != request.caller
                    && route.provider.slot != request.caller.slot => {}
            InvocationPeerTable::SameProcess | InvocationPeerTable::Distinct(_)
                if route.provider != request.caller
                    && route.provider.slot == request.caller.slot =>
            {
                return Err(KernelStatus::StalePermit)
            }
            InvocationPeerTable::SameProcess | InvocationPeerTable::Distinct(_) => {
                return Err(KernelStatus::OperationDenied)
            }
        }

        self.prepare_caller_invocation_live_into::<
            _,
            _,
            _,
            CALLER_HANDLES,
            PROVIDER_HANDLES,
            true,
        >(
            caller_table,
            provider_table,
            external_objects,
            policy,
            identities,
            &request,
            now,
            ENDPOINT_INVOKE,
            InvokeMode::Start,
            true,
            Some(BULK),
            ordinary_start_permit,
            created,
            audit_failure,
            core::ptr::addr_of_mut!((*output).caller),
        )?;
        // The shared producer has completed every caller-field write before this borrow. The
        // remaining outer fields are still unpublished, and any later error uses `created` to
        // abort the invisible Invocation without observing or dropping this partial token.
        let caller = unsafe { &*core::ptr::addr_of!((*output).caller) };
        let shape = if let Some(proof) = ordinary_start_permit {
            validate_ordinary_start_permit_prepared(caller, proof)
        } else if source.namespace.is_some() { validate_namespace_start_prepared(caller, endpoint_capability.object, request.request) }
            else if BULK { validate_bulk_start_prepared(caller) }
            else { validate_control_start_prepared(caller) };
        shape.map_err(|error| {
            *created = Some(CreatedCallerAbort::from_prepared(caller));
            error
        })?;
        if let Err(error) = unsafe {
            EndpointAuthority::new(self.endpoints, self.waits)
                .preflight_enqueue_bound_invocation_with_readiness_into(
                    caller.endpoint,
                    caller.invocation,
                    core::ptr::addr_of_mut!((*output).endpoint_enqueue),
                )
        } {
            *created = Some(CreatedCallerAbort::from_prepared(caller));
            return Err(error);
        }
        let invocation = caller.invocation();
        let (canonical_request, context) = {
            let authority = InvocationAuthority::new(self.invocations, self.waits);
            (
                authority
                    .request(invocation)
                    .expect("prepared direct Start must retain its canonical request"),
                authority
                    .call_context(invocation)
                    .expect("prepared direct Start must retain its call context"),
            )
        };
        let distinct_peer_table_snapshot = match &*provider_table {
            InvocationPeerTable::SameProcess => None,
            InvocationPeerTable::Distinct(provider) => Some(provider.snapshot_id()),
        };
        unsafe {
            core::ptr::addr_of_mut!((*output).endpoint_handle).write(request.endpoint);
            core::ptr::addr_of_mut!((*output).endpoint_capability).write(endpoint_capability);
            core::ptr::addr_of_mut!((*output).endpoint_revocation).write(endpoint_revocation);
            core::ptr::addr_of_mut!((*output).route).write(route);
            core::ptr::addr_of_mut!((*output).caller_table_snapshot)
                .write(caller_table.snapshot_id());
            core::ptr::addr_of_mut!((*output).distinct_peer_table_snapshot)
                .write(distinct_peer_table_snapshot);
            core::ptr::addr_of_mut!((*output).request).write(canonical_request);
            core::ptr::addr_of_mut!((*output).context).write(context);
        }
        *created = None;
        Ok(())
    }

    /// Roll back the invisible Invocation create after a future outer/copyout preflight fails.
    pub(crate) fn abort_invoke_start<
        O: ObjectAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        mut prepared: PreparedInvokeStart<THREADS>,
    ) {
        unsafe {
            self.abort_invoke_start_in_place(
                caller_table,
                provider_table,
                external_objects,
                &mut prepared,
            )
        }
    }

    #[inline(never)]
    pub(crate) unsafe fn abort_invoke_start_in_place<
        O: ObjectAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        prepared: *mut PreparedInvokeStart<THREADS>,
    ) {
        let token = CreatedCallerAbort {
            invocation: unsafe { (*prepared).caller.invocation },
            attachment_count: unsafe { (*prepared).caller.attachment_count },
        };
        self.abort_created_caller_invocation(caller_table, provider_table, external_objects, token);
    }

    /// Commit the exact future endpoint readiness, FIFO/audit visibility, and final caller handle.
    /// Every drift assertion precedes the first WaitCore/FIFO mutation.
    pub(crate) fn commit_prepared_invoke_start<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        mut prepared: PreparedInvokeStart<THREADS>,
    ) -> InvokeStartResult<THREADS> {
        let mut output = core::mem::MaybeUninit::uninit();
        unsafe {
            self.commit_prepared_invoke_start_in_place(
                caller_table,
                provider_table,
                &mut prepared,
                output.as_mut_ptr(),
            );
            output.assume_init()
        }
    }

    pub(crate) unsafe fn commit_prepared_invoke_start_in_place<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        prepared: *mut PreparedInvokeStart<THREADS>,
        output: *mut InvokeStartResult<THREADS>,
    ) {
        let prepared_ref = unsafe { &*prepared };
        self.revalidate_prepared_invoke_start(caller_table, provider_table, prepared_ref)
            .expect("prepared InvokeStart must remain exact at the commit boundary");
        unsafe {
            self.commit_prepared_invoke_start_visibility_tail(
                caller_table,
                provider_table,
                prepared,
                output,
            );
        }
    }

    /// Bulk counterpart of the ordinary Start visibility tail. Lifecycle must complete its
    /// MM-backed custody/PTE commit before calling this method and keep its execution lease held
    /// until this method returns. The ordinary commit entry deliberately remains NoBulk-only.
    ///
    /// # Safety
    ///
    /// `prepared` must point to a successful bulk prepare that remains inside the same authority
    /// gate, and `output` must be aligned writable storage for an uninitialized result.
    #[inline(never)]
    pub(crate) unsafe fn commit_prepared_bulk_invoke_start_in_place<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        prepared: *mut PreparedInvokeStart<THREADS>,
        output: *mut InvokeStartResult<THREADS>,
    ) {
        let prepared_ref = unsafe { &*prepared };
        self.revalidate_prepared_bulk_invoke_start(caller_table, provider_table, prepared_ref)
            .expect("prepared bulk InvokeStart must remain exact at the commit boundary");
        unsafe {
            self.commit_prepared_invoke_start_visibility_tail(
                caller_table,
                provider_table,
                prepared,
                output,
            );
        }
    }

    /// Shared mechanical visibility tail for ordinary and lifecycle-gated bulk Start. Both
    /// callers have completed their distinct revalidation before entering this helper; no
    /// recoverable check may remain between attachment/FIFO visibility and the caller handle.
    #[inline(never)]
    unsafe fn commit_prepared_invoke_start_visibility_tail<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        prepared: *mut PreparedInvokeStart<THREADS>,
        output: *mut InvokeStartResult<THREADS>,
    ) {
        let prepared_ref = unsafe { &*prepared };
        let invocation = prepared_ref.caller.invocation();
        let expected_wakes = *prepared_ref.endpoint_enqueue.wakes();
        let invocation_grant = prepared_invocation_handle_grant(&prepared_ref.caller);
        let caller = unsafe { core::ptr::read(core::ptr::addr_of!((*prepared).caller)) };
        let endpoint_enqueue =
            unsafe { core::ptr::read(core::ptr::addr_of!((*prepared).endpoint_enqueue)) };
        let (committed, call, wakes) = self.commit_caller_invocation_with_readiness(
            caller_table,
            provider_table,
            caller,
            endpoint_enqueue,
        );
        assert_eq!(wakes, expected_wakes);
        assert_eq!(committed, invocation);
        let invocation_handle = caller_table
            .issue(committed, invocation_grant)
            .expect("prepared InvokeStart fixed one encodable caller handle slot");
        unsafe {
            core::ptr::addr_of_mut!((*output).invocation).write(invocation_handle);
            core::ptr::addr_of_mut!((*output).call).write(call);
            core::ptr::addr_of_mut!((*output).wakes).write(wakes);
        }
    }

    /// Start token 的不可失败 visibility + caller InvocationHandle 发布。bulk outer gate
    /// 必须保持 execution lease 到本函数返回；Send 不得调用此入口。
    pub(crate) fn commit_invoke_start<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        prepared: PreparedCallerInvocation,
    ) -> InvokeStartResult<THREADS> {
        assert_eq!(
            prepared.mode,
            InvokeMode::Start,
            "only an Invoke Start token may publish a caller InvocationHandle"
        );
        let invocation_grant = prepared_invocation_handle_grant(&prepared);
        let (invocation, call, wakes) =
            self.commit_caller_invocation(caller_table, provider_table, prepared);
        let invocation_handle = caller_table
            .issue(invocation, invocation_grant)
            .expect("preflighted caller handle slot must publish");
        InvokeStartResult {
            invocation: invocation_handle,
            call,
            wakes,
        }
    }

    pub(crate) fn revalidate_prepared_invoke_start<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &HandleTable<CALLER_HANDLES>,
        provider_table: &InvocationPeerTable<'_, PROVIDER_HANDLES>,
        prepared: &PreparedInvokeStart<THREADS>,
    ) -> Result<(), KernelStatus> {
        if prepared.endpoint_capability.object.kind == HandleType::Namespace {
            validate_namespace_start_prepared(&prepared.caller, prepared.endpoint_capability.object, prepared.request)?;
        } else {
            validate_control_start_prepared(&prepared.caller)?;
        }
        self.revalidate_prepared_invoke_start_mode::<CALLER_HANDLES, PROVIDER_HANDLES, false>(
            caller_table,
            provider_table,
            prepared,
            prepared.caller.now,
        )
    }

    pub(crate) fn revalidate_prepared_ordinary_start_permit_invoke_start<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &HandleTable<CALLER_HANDLES>,
        provider_table: &InvocationPeerTable<'_, PROVIDER_HANDLES>,
        prepared: &PreparedInvokeStart<THREADS>,
        proof: &PreparedOrdinaryStartPermitMove,
    ) -> Result<(), KernelStatus> {
        validate_ordinary_start_permit_prepared(&prepared.caller, proof)?;
        if !ordinary_start_permit_request_schema(prepared.route.publication, prepared.request) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let InvocationPeerTable::Distinct(provider) = provider_table else {
            return Err(KernelStatus::OperationDenied);
        };
        crate::capability::revalidate_ordinary_start_permit_request_attachments(
            caller_table, *provider, prepared.invocation(), prepared.caller.endpoint(), proof)?;
        self.revalidate_prepared_invoke_start_mode::<CALLER_HANDLES, PROVIDER_HANDLES, false>(
            caller_table, provider_table, prepared, prepared.caller.now)
    }

    /// The same visibility tail as generic Start, after both typed and original core fences.
    pub(crate) unsafe fn commit_prepared_ordinary_start_permit_invoke_start_in_place<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        proof: &PreparedOrdinaryStartPermitMove,
        prepared: *mut PreparedInvokeStart<THREADS>,
        output: *mut InvokeStartResult<THREADS>,
    ) {
        self.revalidate_prepared_ordinary_start_permit_invoke_start(
            caller_table, provider_table, &*prepared, proof)
            .expect("typed ordinary Start remains exact before the original visibility tail");
        self.commit_prepared_invoke_start_visibility_tail(caller_table, provider_table, prepared, output);
    }

    /// Bulk Start revalidation retains the generic endpoint/request/context checks and additionally
    /// rechecks the complete staged attachment reservation set before lifecycle PTE publication.
    pub(crate) fn revalidate_prepared_bulk_invoke_start<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &HandleTable<CALLER_HANDLES>,
        provider_table: &InvocationPeerTable<'_, PROVIDER_HANDLES>,
        prepared: &PreparedInvokeStart<THREADS>,
    ) -> Result<(), KernelStatus> {
        validate_bulk_start_prepared(&prepared.caller)?;
        self.revalidate_prepared_invoke_start_mode::<CALLER_HANDLES, PROVIDER_HANDLES, true>(
            caller_table,
            provider_table,
            prepared,
            prepared.caller.now,
        )
    }

    /// Commit the final admission sample into this same token only after every authority,
    /// table, custody and guard check passes. A failed fresh sample leaves the token unchanged.
    pub(crate) fn revalidate_prepared_query_admission_at<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &HandleTable<CALLER_HANDLES>,
        provider_table: &InvocationPeerTable<'_, PROVIDER_HANDLES>,
        prepared: &mut PreparedInvokeStart<THREADS>,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        assert!(prepared.caller.has_own_guard());
        if prepared.caller.bulk_terminal_disposition() == BulkTerminalDisposition::NoBulk {
            validate_control_start_prepared(&prepared.caller)?;
            self.revalidate_prepared_invoke_start_mode::<CALLER_HANDLES, PROVIDER_HANDLES, false>(
                caller_table,
                provider_table,
                prepared,
                now,
            )?;
        } else {
            validate_bulk_start_prepared(&prepared.caller)?;
            self.revalidate_prepared_invoke_start_mode::<CALLER_HANDLES, PROVIDER_HANDLES, true>(
                caller_table,
                provider_table,
                prepared,
                now,
            )?;
        }
        prepared.caller.now = now;
        Ok(())
    }

    fn revalidate_prepared_invoke_start_mode<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
        const ALLOW_BULK: bool,
    >(
        &mut self,
        caller_table: &HandleTable<CALLER_HANDLES>,
        provider_table: &InvocationPeerTable<'_, PROVIDER_HANDLES>,
        prepared: &PreparedInvokeStart<THREADS>,
        admission_now: Deadline,
    ) -> Result<(), KernelStatus> {
        if caller_table.snapshot_id() != prepared.caller_table_snapshot {
            return Err(KernelStatus::StalePermit);
        }
        match (prepared.distinct_peer_table_snapshot, &*provider_table) {
            (None, InvocationPeerTable::SameProcess) => {}
            (Some(expected), InvocationPeerTable::Distinct(provider)) => {
                if provider.snapshot_id() != expected {
                    return Err(KernelStatus::StalePermit);
                }
            }
            (None, InvocationPeerTable::Distinct(_))
            | (Some(_), InvocationPeerTable::SameProcess) => {
                return Err(KernelStatus::StalePermit);
            }
        }
        if caller_table.available() == 0 {
            return Err(KernelStatus::HandleTableFull);
        }
        let required = if prepared.endpoint_capability.object.kind == HandleType::Namespace {
            Rights::from_bits(shared::namespace::start_right(prepared.request.operation)
                .ok_or(KernelStatus::StalePermit)?)
        } else {
            ENDPOINT_INVOKE
        };
        let endpoint_capability = match caller_table.resolve(
            prepared.endpoint_handle,
            prepared.endpoint_capability.object.kind,
            required,
        ) {
            Ok(capability) => *capability,
            Err(_) => return Err(KernelStatus::StalePermit),
        };
        if endpoint_capability != prepared.endpoint_capability {
            return Err(KernelStatus::StalePermit);
        }
        let endpoint = if prepared.endpoint_capability.object.kind == HandleType::Namespace {
            let view = self.endpoints.namespace_binding(prepared.endpoint_capability.object)?;
            if view.target != prepared.caller.caller() || view.owner != prepared.route.provider {
                return Err(KernelStatus::StalePermit);
            }
            validate_namespace_start_prepared(&prepared.caller, prepared.endpoint_capability.object, prepared.request)?;
            self.endpoints.namespace_endpoint(prepared.endpoint_capability.object)?
        } else { prepared.endpoint_capability.object };
        if self
            .endpoints
            .current_revocation(prepared.endpoint_capability.object)
            != Ok(prepared.endpoint_revocation)
            || EndpointAuthority::new(self.endpoints, self.waits)
                .route(endpoint)
                != Ok(prepared.route)
        {
            return Err(KernelStatus::StalePermit);
        }
        if prepared.caller.mode() != InvokeMode::Start
            || prepared.caller.observation_deadline
                != prepared.endpoint_capability.grant.bounds.deadline
            || prepared.caller.endpoint() != endpoint
            || prepared.caller.endpoint_epoch() != prepared.route.endpoint_epoch
            || prepared.caller.provider() != prepared.route.provider
            || prepared.caller.publication() != prepared.route.publication
            || (!ALLOW_BULK
                && prepared.caller.bulk_terminal_disposition() != BulkTerminalDisposition::NoBulk)
        {
            return Err(KernelStatus::StalePermit);
        }
        let invocation = prepared.caller.invocation();
        let authority = InvocationAuthority::new(self.invocations, self.waits);
        if authority.current_revocation(invocation) != Ok(prepared.caller.invocation_revocation)
            || authority.call_id(invocation) != Ok(prepared.caller.call())
            || authority.request(invocation) != Ok(prepared.request)
            || authority.call_context(invocation) != Ok(prepared.context)
            || authority.expects_reply(invocation) != Ok(true)
            || authority.is_pending(invocation) != Ok(true)
            || authority.reference_count(invocation) != Ok(3)
            || authority.bulk_terminal_disposition(invocation)
                != Ok(prepared.caller.bulk_terminal_disposition())
        {
            return Err(KernelStatus::StalePermit);
        }
        if prepared.caller.attachment_count != 0 {
            let attachment_count = match provider_table {
                InvocationPeerTable::SameProcess => {
                    preflight_publish_request_attachments_same(caller_table, invocation)
                }
                InvocationPeerTable::Distinct(provider) => {
                    preflight_publish_request_attachments(caller_table, *provider, invocation)
                }
            }
            .map_err(|_| KernelStatus::StalePermit)?;
            if attachment_count != prepared.caller.attachment_count {
                return Err(KernelStatus::StalePermit);
            }
        }
        let binding = match authority.reply_binding(invocation) {
            Ok(binding) => binding,
            Err(_) => return Err(KernelStatus::StalePermit),
        };
        if binding.call != prepared.caller.call()
            || binding.caller != Some(prepared.caller.caller())
            || binding.authority.provider != prepared.route.provider
            || binding.authority.endpoint != endpoint
            || binding.authority.endpoint_epoch != prepared.route.endpoint_epoch
            || binding.deadline != prepared.caller.deadline()
            || prepared.context.delegation.depth != 0
            || prepared.context.delegation.parent_call.is_some()
        {
            return Err(KernelStatus::StalePermit);
        }
        authority
            .preflight_publish_dispatched(invocation)
            .map_err(|_| KernelStatus::StalePermit)?;
        self.revalidate_caller_own_guard_at(caller_table, &prepared.caller, admission_now)?;
        Ok(())
    }

    /// slow-path Send。入队成功只表示事件进入有界 FIFO（背压为 `ResourceExhausted`，
    /// 禁止丢弃），不签发 caller InvocationHandle，也不表示 provider 已完成。
    #[allow(clippy::too_many_arguments)]
    pub fn send<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        request: InvokeStartRequest,
        now: Deadline,
    ) -> Result<SendResult<THREADS>, KernelStatus> {
        self.send_routed(
            caller_table,
            InvocationPeerTable::Distinct(provider_table),
            external_objects,
            policy,
            identities,
            request,
            now,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn send_routed<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        request: InvokeStartRequest,
        now: Deadline,
    ) -> Result<SendResult<THREADS>, KernelStatus> {
        let (_invocation, call, wakes) = self.enqueue_caller_invocation(
            caller_table,
            provider_table,
            external_objects,
            policy,
            identities,
            &request,
            now,
            ENDPOINT_SEND,
            InvokeMode::Send,
            false,
        )?;
        Ok(SendResult { call, wakes })
    }

    /// host Blocking 融合。内部走 InvokeStart，再把 caller Thread 挂到该
    /// Invocation 的 Terminal source；成功领取后关闭内部 InvocationHandle。
    /// 生产 `cap_invoke` Blocking 仍不得返回用户态 WouldBlock 来假装已完成。
    #[allow(clippy::too_many_arguments)]
    pub fn invoke_blocking<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        thread: ThreadKey,
        request: InvokeStartRequest,
        now: Deadline,
    ) -> Result<InvokeBlockingCommit<THREADS>, KernelStatus> {
        let started = self.invoke_start(
            caller_table,
            provider_table,
            external_objects,
            policy,
            identities,
            request,
            now,
        )?;
        let capability =
            *caller_table.resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)?;
        let source = InvocationAuthority::new(self.invocations, self.waits).resolve_wait_source(
            capability.object,
            capability.grant.bounds.rights,
            INVOCATION_TERMINAL,
        )?;
        let prepared = self.waits.prepare_wait(
            thread,
            &[WaitSpec {
                source,
                interests: INVOCATION_TERMINAL,
                observed_sequence: 0,
                user_key: 0,
            }],
            request.deadline,
            now,
        );
        let wait = match prepared {
            Ok(WaitStart::Immediate(_)) => {
                let taken = self.take_and_close_blocking(
                    caller_table,
                    external_objects,
                    started.invocation,
                    now,
                )?;
                return Ok(InvokeBlockingCommit::Completed {
                    taken,
                    wakes: started.wakes,
                });
            }
            Ok(WaitStart::Prepared(wait)) => wait,
            Err(error) => return Err(error),
        };
        match self.waits.commit_wait(wait, now)? {
            WaitCommit::Immediate(_) => {
                self.waits.take_result(wait)?;
                let taken = self.take_and_close_blocking(
                    caller_table,
                    external_objects,
                    started.invocation,
                    now,
                )?;
                Ok(InvokeBlockingCommit::Completed {
                    taken,
                    wakes: started.wakes,
                })
            }
            WaitCommit::Waiting => Ok(InvokeBlockingCommit::Waiting {
                invocation: started.invocation,
                call: started.call,
                wait,
                wakes: started.wakes,
            }),
        }
    }

    /// wake 或 deadline 之后结束 Blocking。WaitId 必须已经 Terminal 或现已到期。
    pub fn complete_blocking<O: ObjectAccess, const HANDLES: usize>(
        &mut self,
        caller_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        invocation_handle: RawHandle,
        wait: WaitId,
        now: Deadline,
    ) -> Result<TakeResultCommit, KernelStatus> {
        let wait_result = match self.waits.take_result(wait) {
            Ok(result) => result,
            Err(KernelStatus::WouldBlock) => {
                let _wakes = self.waits.expire_due(now);
                self.waits.take_result(wait)?
            }
            Err(error) => return Err(error),
        };
        let capability = *caller_table.resolve(
            invocation_handle,
            HandleType::Invocation,
            INVOCATION_TAKE_RESULT,
        )?;
        if wait_result.status == KernelStatus::ProcessExiting {
            return Err(KernelStatus::ProcessExiting);
        }
        if matches!(
            wait_result.status,
            KernelStatus::DeadlineExceeded | KernelStatus::ClockEpochMismatch
        ) {
            match InvocationAuthority::new(self.invocations, self.waits)
                .expire_if_due(capability.object, now)
            {
                Ok(_) | Err(KernelStatus::AlreadyCompleted) | Err(KernelStatus::WouldBlock) => {}
                Err(error) => return Err(error),
            }
        }
        self.take_and_close_blocking(caller_table, external_objects, invocation_handle, now)
    }

    fn take_and_close_blocking<O: ObjectAccess, const HANDLES: usize>(
        &mut self,
        caller_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        invocation_handle: RawHandle,
        now: Deadline,
    ) -> Result<TakeResultCommit, KernelStatus> {
        let taken = self.take_result(caller_table, external_objects, invocation_handle, now)?;
        self.close_invocation_handle(caller_table, external_objects, invocation_handle)?;
        Ok(taken)
    }

    /// Endpoint/Invocation wait facet 经同一 IPC gate 解析，再进入唯一 WaitCore。
    /// spec Buffer 仍由 IPC 外的 ObjectAccess 提供。
    pub fn prepare_wait_control<O: ObjectAccess, const HANDLES: usize>(
        &mut self,
        table: &HandleTable<HANDLES>,
        external_objects: &O,
        thread: ThreadKey,
        request: WaitControlRequest,
        now: Deadline,
    ) -> Result<WaitStart, KernelStatus> {
        let router = WaitResolveRouter {
            endpoints: self.endpoints,
            invocations: self.invocations,
            external: external_objects,
        };
        crate::wait::prepare_wait_control(table, &router, self.waits, thread, request, now)
    }

    pub fn commit_wait(&mut self, wait: WaitId, now: Deadline) -> Result<WaitCommit, KernelStatus> {
        self.waits.commit_wait(wait, now)
    }

    pub fn take_wait_result(
        &mut self,
        wait: WaitId,
    ) -> Result<crate::wait::WaitResult, KernelStatus> {
        self.waits.take_result(wait)
    }

    pub fn cancel_wait(&mut self, wait: WaitId, cause: CancelCause) -> Result<bool, KernelStatus> {
        self.waits.cancel_wait(wait, cause)
    }

    pub fn expire_waits(&mut self, now: Deadline) -> WakeBatch<THREADS> {
        self.waits.expire_due(now)
    }

    /// host 阻塞 Receive。空队列时把 provider Thread 挂到 Endpoint readiness；
    /// 已有 queued request 时立即 Receive。生产 trap 同样不得把 Waiting 当作用户返回。
    #[allow(clippy::too_many_arguments)]
    pub fn receive_blocking<O: ObjectAccess, const HANDLES: usize>(
        &mut self,
        provider_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        thread: ThreadKey,
        endpoint_handle: RawHandle,
        provider: ObjectRef,
        now: Deadline,
        deadline: Deadline,
        reply_revocation: RevocationStamp,
    ) -> Result<ReceiveBlockingCommit<THREADS>, KernelStatus> {
        let capability =
            *provider_table.resolve(endpoint_handle, HandleType::Endpoint, ENDPOINT_RECEIVE)?;
        let source = self.endpoints.resolve_wait_source(
            capability.object,
            capability.grant.bounds.rights,
            ENDPOINT_REQUEST_AVAILABLE,
        )?;
        let prepared = self.waits.prepare_wait(
            thread,
            &[WaitSpec {
                source,
                interests: ENDPOINT_REQUEST_AVAILABLE,
                observed_sequence: 0,
                user_key: 0,
            }],
            deadline,
            now,
        )?;
        let wait = match prepared {
            WaitStart::Immediate(result) => {
                if result.status != KernelStatus::Success {
                    return Err(result.status);
                }
                return self
                    .receive(
                        provider_table,
                        external_objects,
                        endpoint_handle,
                        provider,
                        now,
                        reply_revocation,
                    )
                    .map(ReceiveBlockingCommit::Delivered);
            }
            WaitStart::Prepared(wait) => wait,
        };
        match self.waits.commit_wait(wait, now)? {
            WaitCommit::Immediate(result) => {
                self.waits.take_result(wait)?;
                if result.status != KernelStatus::Success {
                    return Err(result.status);
                }
                self.receive(
                    provider_table,
                    external_objects,
                    endpoint_handle,
                    provider,
                    now,
                    reply_revocation,
                )
                .map(ReceiveBlockingCommit::Delivered)
            }
            WaitCommit::Waiting => Ok(ReceiveBlockingCommit::Waiting {
                wait,
                wakes: WakeBatch::new(),
            }),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn complete_receive_blocking<O: ObjectAccess, const HANDLES: usize>(
        &mut self,
        provider_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        endpoint_handle: RawHandle,
        provider: ObjectRef,
        wait: WaitId,
        now: Deadline,
        reply_revocation: RevocationStamp,
    ) -> Result<ReceiveResult<THREADS>, KernelStatus> {
        let wait_result = match self.waits.take_result(wait) {
            Ok(result) => result,
            Err(KernelStatus::WouldBlock) => {
                let _wakes = self.waits.expire_due(now);
                self.waits.take_result(wait)?
            }
            Err(error) => return Err(error),
        };
        if wait_result.status != KernelStatus::Success {
            return Err(wait_result.status);
        }
        self.receive(
            provider_table,
            external_objects,
            endpoint_handle,
            provider,
            now,
            reply_revocation,
        )
    }

    /// 第一阶段 ABI 解码之后的 typed `cap_invoke`。meta Close/Restrict/Duplicate
    /// 仍走共用 dispatcher；Endpoint 的 Start/Send/Receive 进入本 IPC gate。
    /// Blocking 的 host 融合是 [`Self::invoke_blocking`]；生产 trap 尚未把 Thread
    /// 挂起，因此 cap_invoke 的 Blocking 仍是 `UnsupportedOperation`。
    #[allow(clippy::too_many_arguments)]
    pub fn cap_invoke<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CURRENT: usize,
        const PEER: usize,
    >(
        &mut self,
        current_table: &mut HandleTable<CURRENT>,
        peer_table: &mut HandleTable<PEER>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        current_process: ObjectRef,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> CapInvokeCommit<THREADS> {
        self.cap_invoke_routed(
            current_table,
            InvocationPeerTable::Distinct(peer_table),
            external_objects,
            policy,
            identities,
            current_process,
            request,
            now,
            None,
        )
    }

    /// Production-capable variant. The caller derives `peer_table` from the exact Endpoint
    /// publication and supplies a current-AddressSpace sink only for Receive.
    #[allow(clippy::too_many_arguments)]
    pub fn cap_invoke_with_sink<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CURRENT: usize,
        const PEER: usize,
    >(
        &mut self,
        current_table: &mut HandleTable<CURRENT>,
        peer_table: InvocationPeerTable<'_, PEER>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        current_process: ObjectRef,
        request: CapInvokeRequest,
        now: Deadline,
        receive_sink: &mut dyn ReceiveEnvelopeSink,
    ) -> CapInvokeCommit<THREADS> {
        self.cap_invoke_routed(
            current_table,
            peer_table,
            external_objects,
            policy,
            identities,
            current_process,
            request,
            now,
            Some(receive_sink),
        )
    }

    /// Routed Start/Send/meta entry for a provider projection that may be same-Process. Receive
    /// remains closed unless the caller uses [`Self::cap_invoke_with_sink`].
    #[allow(clippy::too_many_arguments)]
    pub fn cap_invoke_with_peer<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CURRENT: usize,
        const PEER: usize,
    >(
        &mut self,
        current_table: &mut HandleTable<CURRENT>,
        peer_table: InvocationPeerTable<'_, PEER>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        current_process: ObjectRef,
        request: CapInvokeRequest,
        now: Deadline,
    ) -> CapInvokeCommit<THREADS> {
        self.cap_invoke_routed(
            current_table,
            peer_table,
            external_objects,
            policy,
            identities,
            current_process,
            request,
            now,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn cap_invoke_routed<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CURRENT: usize,
        const PEER: usize,
    >(
        &mut self,
        current_table: &mut HandleTable<CURRENT>,
        peer_table: InvocationPeerTable<'_, PEER>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        current_process: ObjectRef,
        request: CapInvokeRequest,
        now: Deadline,
        receive_sink: Option<&mut dyn ReceiveEnvelopeSink>,
    ) -> CapInvokeCommit<THREADS> {
        if request.control.operation().0 >= 0xffff_ff00 {
            let mut objects = IpcObjectRouter {
                endpoints: self.endpoints,
                invocations: self.invocations,
                replies: self.replies,
                waits: self.waits,
                external: external_objects,
            };
            return CapInvokeCommit {
                result: dispatch_cap_invoke(current_table, &mut objects, request, now),
                wakes: WakeBatch::new(),
            };
        }

        let parts = match request.target.decode() {
            Some(parts) => parts,
            None => return trap_status(KernelStatus::InvalidHandle),
        };
        if let Err(status) = current_table.resolve(request.target, parts.kind, Rights::NONE) {
            return trap_status(status);
        }

        match parts.kind {
            HandleType::Endpoint => self.dispatch_endpoint_cap_invoke(
                current_table,
                peer_table,
                external_objects,
                policy,
                identities,
                current_process,
                request,
                now,
                receive_sink,
            ),
            _ => trap_status(KernelStatus::UnsupportedOperation),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_endpoint_cap_invoke<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CURRENT: usize,
        const PEER: usize,
    >(
        &mut self,
        current_table: &mut HandleTable<CURRENT>,
        peer_table: InvocationPeerTable<'_, PEER>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        current_process: ObjectRef,
        request: CapInvokeRequest,
        now: Deadline,
        receive_sink: Option<&mut dyn ReceiveEnvelopeSink>,
    ) -> CapInvokeCommit<THREADS> {
        match request.control.mode() {
            InvokeMode::Blocking => trap_status(KernelStatus::UnsupportedOperation),
            InvokeMode::Receive => {
                if request.control.operation() != shared::kernel_abi::ENDPOINT_OPERATION_RECEIVE
                    || request.control.inline_count() != 2
                    || request.control.attachment_count() != 0
                    || request.descriptor != RawHandle::INVALID
                    || request.deadline.clock_epoch == 0
                    || request.inline_words[0] == 0
                    || request.inline_words[1]
                        < shared::kernel_abi::RECEIVED_INVOCATION_ENVELOPE_HEADER_BYTES as u64
                    || request.inline_words[1]
                        > shared::kernel_abi::RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64
                    || request.inline_words[0]
                        .checked_add(request.inline_words[1])
                        .is_none()
                {
                    return trap_status(KernelStatus::InvalidDescriptor);
                }
                let Some(receive_sink) = receive_sink else {
                    return trap_status(KernelStatus::UnsupportedOperation);
                };
                match self.receive_with_sink(
                    current_table,
                    external_objects,
                    request.target,
                    current_process,
                    now,
                    minted_revocation(now),
                    receive_sink,
                ) {
                    Ok(ReceiveResult::Delivered {
                        reply,
                        envelope_bytes,
                        wakes,
                        ..
                    }) => trap_receive(reply, envelope_bytes, wakes),
                    Ok(ReceiveResult::WouldBlock { wakes }) => {
                        trap_status_with_wakes(KernelStatus::WouldBlock, wakes)
                    }
                    Ok(ReceiveResult::Failed { status, wakes }) => {
                        trap_status_with_wakes(status, wakes)
                    }
                    Err(status) => trap_status(status),
                }
            }
            InvokeMode::Start | InvokeMode::Send => {
                let capability =
                    match current_table.resolve(request.target, HandleType::Endpoint, Rights::NONE)
                    {
                        Ok(capability) => *capability,
                        Err(status) => return trap_status(status),
                    };
                let revision = match EndpointAuthority::new(self.endpoints, self.waits)
                    .route(capability.object)
                {
                    Ok(route) => route.publication.interface_revision,
                    Err(status) => return trap_status(status),
                };
                let deadline = Deadline::new(request.deadline.ticks, request.deadline.clock_epoch);
                let dispatch = InvokeStartRequest {
                    caller: current_process,
                    endpoint: request.target,
                    request: invocation_request_from_cap(request, revision),
                    descriptor: request.descriptor,
                    deadline,
                    invocation_revocation: minted_revocation(now),
                };
                if request.control.mode() == InvokeMode::Start {
                    match self.invoke_start_routed(
                        current_table,
                        peer_table,
                        external_objects,
                        policy,
                        identities,
                        dispatch,
                        now,
                    ) {
                        Ok(started) => trap_handle(started.invocation, started.wakes),
                        Err(status) => trap_status(status),
                    }
                } else {
                    match self.send_routed(
                        current_table,
                        peer_table,
                        external_objects,
                        policy,
                        identities,
                        dispatch,
                        now,
                    ) {
                        Ok(sent) => trap_handle(RawHandle::INVALID, sent.wakes),
                        Err(status) => trap_status(status),
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn enqueue_caller_invocation<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        request: &InvokeStartRequest,
        now: Deadline,
        required_right: Rights,
        mode: InvokeMode,
        expects_reply: bool,
    ) -> Result<(ObjectRef, CallId, WakeBatch<THREADS>), KernelStatus> {
        let mut provider_table = provider_table;
        let prepared = self.prepare_caller_invocation(
            caller_table,
            &mut provider_table,
            external_objects,
            policy,
            identities,
            request,
            now,
            required_right,
            mode,
            expects_reply,
        )?;
        if let Err(status) = preflight_direct_generic_attachments(&prepared, external_objects) {
            self.abort_caller_invocation(
                caller_table,
                &mut provider_table,
                external_objects,
                prepared,
            );
            return Err(status);
        }
        Ok(self.commit_caller_invocation(caller_table, &mut provider_table, prepared))
    }

    /// 完成 Invoke/Send 的全部可失败 slow-path，并留下不可见的 Invocation、queue ref
    /// 与 attachment reservations。调用方可在 token 存续期间准备额外的 typed outer
    /// transaction；任一失败必须调用 [`Self::abort_caller_invocation`]。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_caller_invocation<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        request: &InvokeStartRequest,
        now: Deadline,
        required_right: Rights,
        mode: InvokeMode,
        expects_reply: bool,
    ) -> Result<PreparedCallerInvocation, KernelStatus> {
        let mut created = None;
        let mut output = core::mem::MaybeUninit::uninit();
        match unsafe {
            self.prepare_caller_invocation_live_into::<
                _,
                _,
                _,
                CALLER_HANDLES,
                PROVIDER_HANDLES,
                true,
            >(
                caller_table,
                provider_table,
                external_objects,
                policy,
                identities,
                request,
                now,
                required_right,
                mode,
                expects_reply,
                None,
                None,
                &mut created,
                &mut None,
                output.as_mut_ptr(),
            )
        } {
            Ok(()) => Ok(unsafe { output.assume_init() }),
            Err(status) => {
                if let Some(token) = created {
                    self.abort_created_caller_invocation(
                        caller_table,
                        provider_table,
                        external_objects,
                        token,
                    );
                }
                Err(status)
            }
        }
    }

    /// Live caller-invocation prepare. Does not abort a post-create failure.
    ///
    /// # Safety
    ///
    /// `output` must be aligned writable storage for an as-yet-unpublished
    /// [`PreparedCallerInvocation`]. It must not alias any authority or input referenced by this
    /// call. On success every field is initialized; on error the caller must not assume the
    /// output is initialized and must consume `created`, when present, through the matching
    /// abort path.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn prepare_caller_invocation_live_into<
        P: InterfacePolicyAccess,
        O: ObjectAccess,
        I: CallerIdentityAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
        const STAGE_ATTACHMENTS: bool,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        policy: &P,
        identities: &I,
        request: &InvokeStartRequest,
        now: Deadline,
        required_right: Rights,
        mode: InvokeMode,
        expects_reply: bool,
        required_bulk: Option<bool>,
        ordinary_start_permit: Option<&PreparedOrdinaryStartPermitMove>,
        created: &mut Option<CreatedCallerAbort>,
        audit_failure: &mut Option<AuditCapacityFailure>,
        output: *mut PreparedCallerInvocation,
    ) -> Result<(), KernelStatus> {
        *audit_failure = None;
        if !matches!(
            (required_right, mode, expects_reply),
            (right, InvokeMode::Start, true) if right == ENDPOINT_INVOKE
        ) && !matches!(
            (required_right, mode, expects_reply),
            (right, InvokeMode::Send, false) if right == ENDPOINT_SEND
        ) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if expects_reply && caller_table.available() == 0 {
            return Err(KernelStatus::HandleTableFull);
        }
        validate_process(request.caller)?;
        let caller_identity = identities.sealed_caller(request.caller)?;
        let source = self.caller_invoke_authority(caller_table, identities, request, required_right, now)?;
        let endpoint_capability = source.capability;
        let endpoint = source.endpoint;
        let endpoint_revocation = self
            .endpoints
            .current_revocation(endpoint)?;
        endpoint_capability
            .grant
            .permits(required_right, request.deadline, 1, endpoint_revocation)
            .map_err(map_grant_use_error)?;

        let route = {
            let endpoint_authority = EndpointAuthority::new(self.endpoints, self.waits);
            endpoint_authority.preflight_invoke(endpoint)?
        };
        let provider_identity = identities.sealed_caller(route.provider)?;
        if route.publication.interface_revision != request.request.expected_interface_revision {
            return Err(KernelStatus::AbiRevisionMismatch);
        }

        let parsed = if request.descriptor == RawHandle::INVALID {
            if request.request.attachment_count != 0 {
                return Err(KernelStatus::InvalidDescriptor);
            }
            None
        } else {
            let objects = IpcObjectRouter {
                endpoints: self.endpoints,
                invocations: self.invocations,
                replies: self.replies,
                waits: self.waits,
                external: external_objects,
            };
            let parsed = read_invocation_descriptor(
                caller_table,
                &objects,
                request.descriptor,
                request.request.attachment_count,
                now,
            )?;
            if parsed.words().is_empty()
                && parsed.attachments().is_empty()
                && parsed.delegation_parent().is_none()
                && parsed.own_guard().is_none()
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            Some(parsed)
        };
        let descriptor_words = parsed.as_ref().map_or(&[][..], |value| value.words());
        let attachments = parsed.as_ref().map_or(&[][..], |value| value.attachments());
        let delegation_parent = parsed.as_ref().and_then(|value| value.delegation_parent());
        let own_guard = parsed.as_ref().and_then(|value| value.own_guard());
        let context_handle = delegation_parent.or(own_guard);
        if matches!(&*provider_table, InvocationPeerTable::SameProcess)
            && caller_table.available() < attachments.len() + usize::from(expects_reply)
        {
            return Err(KernelStatus::HandleTableFull);
        }
        // Send becomes terminal at the exact Receive delivery point and has no provider-owned
        // Reply lifetime. A Borrow would therefore be revoked before the provider can execute its
        // first instruction with the delivered handle. Reject the impossible lifetime instead of
        // publishing a handle that is already stale on return.
        if !expects_reply
            && attachments
                .iter()
                .any(|attachment| attachment.mode == shared::kernel_abi::TransferMode::Borrow)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if context_handle.is_some_and(|parent| {
            attachments
                .iter()
                .any(|attachment| attachment.source == parent)
        }) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if context_handle.is_some() && (!expects_reply || mode != InvokeMode::Start) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let call_kind = if delegation_parent.is_some() {
            InvocationCallKind::Delegated
        } else {
            InvocationCallKind::Own
        };
        let mut immutable_request = request.request;
        immutable_request.set_descriptor_words(descriptor_words)?;
        let policy_authorization = policy.authorize(
            route.publication,
            immutable_request,
            attachments,
            mode,
            call_kind,
        )?;
        if policy_authorization.policy_set_digest != route.policy_set_digest {
            return Err(KernelStatus::StalePermit);
        }
        let policy_decision = policy_authorization.decision;
        if let Some(proof) = ordinary_start_permit {
            let namespace = proof.namespace_move().ok_or(KernelStatus::OperationDenied)?;
            if required_bulk != Some(false) || !STAGE_ATTACHMENTS || !expects_reply
                || mode != InvokeMode::Start || call_kind != InvocationCallKind::Own
                || context_handle.is_some() || request.caller != proof.assembler()
                || endpoint != proof.destination()
                || route.provider == request.caller
                || !matches!(&*provider_table, InvocationPeerTable::Distinct(_))
                || policy_decision.bulk_terminal_disposition != BulkTerminalDisposition::NoBulk
                || !ordinary_start_permit_request_schema(route.publication, immutable_request)
                || caller_table.snapshot_id() != proof.source_table_snapshot()
                || attachments.len() != 2 + namespace.plan().moved_extra_count()
                || attachments[0].mode != shared::kernel_abi::TransferMode::Move
                || attachments[0].source != proof.source_handle()
                || attachments[0].requested != GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0)
                || attachments[1].mode != shared::kernel_abi::TransferMode::Move
                || attachments[1].source != namespace.source_handle()
                || attachments[1].requested != namespace.grant().bounds
                || shared::namespace::CoreInitialPlan::from_words(descriptor_words).ok() != Some(namespace.plan())
                || request.deadline.clock_epoch != namespace.plan().deadline().clock_epoch || request.deadline.ticks > namespace.plan().deadline().ticks
            { return Err(KernelStatus::InvalidDescriptor); }
            let permit = caller_table.resolve(proof.source_handle(), HandleType::StartPermit, Rights::NONE)?;
            if permit.object != proof.permit() || permit.is_borrowed()
                || permit.grant != GrantCeiling::new(
                    GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0),
                    RevocationStamp::new(0, 0))
            { return Err(KernelStatus::StalePermit); }
        }
        if let Some(namespace) = source.namespace {
            if ordinary_start_permit.is_some() || required_bulk != Some(false) || !STAGE_ATTACHMENTS
                || mode != InvokeMode::Start || !expects_reply || call_kind != InvocationCallKind::Own
                || context_handle.is_some()
                || route.publication.interface_id != shared::namespace::INTERFACE_ID
                || route.publication.operation_set_id != shared::namespace::OPERATION_SET_ID
                || self.endpoints.namespace_binding(namespace)?.owner != route.provider
            { return Err(KernelStatus::InvalidDescriptor); }
            let end = request.deadline;
            let ns_index = if immutable_request.operation == shared::namespace::READ {
                if attachments.len() != 2 || descriptor_words.len() != 1
                    || attachments.iter().any(|attachment| attachment.mode != shared::kernel_abi::TransferMode::Borrow)
                { return Err(KernelStatus::InvalidDescriptor); }
                let path = *caller_table.resolve(attachments[0].source, HandleType::Buffer, crate::capability::BUFFER_READ)?;
                if attachments[0].requested != GrantBounds::new(crate::capability::BUFFER_READ, end, 0, 0)
                    || external_objects.buffer_len(path.object)? as u64 != descriptor_words[0]
                    || shared::namespace::ReadRequest::new(immutable_request.inline[0], immutable_request.inline[1],
                        attachments[0].source, attachments[1].source, descriptor_words[0],
                        shared::kernel_abi::AbsoluteDeadline::new(end.ticks, end.clock_epoch)).is_none()
                { return Err(KernelStatus::InvalidDescriptor); }
                1
            } else if shared::namespace::user_actions::is_operation(immutable_request.operation){
                if !shared::namespace::user_actions::request_shape(immutable_request.operation,immutable_request.inline_count,immutable_request.inline,
                    immutable_request.descriptor_word_count,immutable_request.attachment_count)||attachments.len()!=immutable_request.attachment_count as usize||!descriptor_words.is_empty(){return Err(KernelStatus::InvalidDescriptor);}
                for(i,a)in attachments.iter().enumerate(){
                    let kind=match i{0=>HandleType::Namespace,1=>HandleType::Buffer,2=>HandleType::ByteSource,3|4=>HandleType::ByteSink,_=>HandleType::ServiceReference};
                    let cap=caller_table.resolve(a.source,kind,Rights::from_bits(if i==0{0}else if i==1{1}else{3}))?;
                    if a.mode!=if i<2{TransferMode::Borrow}else{TransferMode::Move}||a.requested.rights!=Rights::from_bits(if i==0{0}else if i==1{1}else{3})
                        ||a.requested.operation_budget_ceiling!=if i==0{0}else{1}||a.requested.delegation_depth!=0
                        ||a.requested.deadline.clock_epoch!=end.clock_epoch||a.requested.deadline.ticks<end.ticks
                        ||(i<2&&a.requested.deadline!=end){return Err(KernelStatus::InvalidDescriptor);}
                    if i==1&&external_objects.buffer_len(cap.object)?as u64!=immutable_request.inline[0]{return Err(KernelStatus::InvalidDescriptor);}
                }0
            } else if matches!(immutable_request.operation,
                shared::namespace::REPORT_HANDOFF | shared::namespace::LAUNCH_NODE
                | shared::namespace::STOP_NODE | shared::namespace::REPORT_NODE_READY
                | shared::namespace::OBSERVE_NODE)
            {
                if attachments.len() != 1 || !descriptor_words.is_empty()
                    || attachments[0].mode != shared::kernel_abi::TransferMode::Borrow
                { return Err(KernelStatus::InvalidDescriptor); }
                0
            } else {
                return Err(KernelStatus::InvalidDescriptor);
            };
            let ns = *caller_table.resolve(attachments[ns_index].source, HandleType::Namespace, Rights::NONE)?;
            if ns.object != namespace
                || attachments[ns_index].requested != GrantBounds::new(Rights::NONE, end, 0, 0)
            { return Err(KernelStatus::InvalidDescriptor); }
        }
        if let Some(bulk) = required_bulk {
            let is_bulk = policy_decision.bulk_terminal_disposition != BulkTerminalDisposition::NoBulk;
            let ordinary_move = immutable_request.operation == shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN
                && immutable_request.descriptor_word_count == 3 && immutable_request.descriptor_words[0] == 6;
            if bulk != is_bulk || (!bulk && attachments.len() > 1 && !ordinary_move && source.namespace.is_none() && ordinary_start_permit.is_none()) {
                return Err(KernelStatus::UnsupportedOperation);
            }
            if ordinary_move && (bulk || attachments.len()!=2 || attachments[1].mode!=shared::kernel_abi::TransferMode::Move
                || attachments[1].requested!=GrantBounds::new(Rights::NONE,Deadline::new(0,0),0,0)
                || attachments[1].source.decode().is_none_or(|p|p.kind!=HandleType::Source)) {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let service_reference = attachments.len() == 1 && attachments[0].source.decode()
                .is_some_and(|parts| parts.kind == HandleType::ServiceReference);
            if !bulk && !attachments.is_empty() && !service_reference && ordinary_start_permit.is_none() && source.namespace.is_none() {
                let transfer = &attachments[0];
                if transfer.mode != shared::kernel_abi::TransferMode::Borrow
                    || transfer.requested.rights != crate::capability::BUFFER_READ
                    || transfer.requested.operation_budget_ceiling != 0
                    || transfer.requested.delegation_depth != 0
                {
                    return Err(KernelStatus::UnsupportedOperation);
                }
                let control = caller_table.resolve(transfer.source, HandleType::Buffer, crate::capability::BUFFER_READ)?;
                // Only a real immutable control Buffer belongs to NoBulk. MM-backed windows
                // reject buffer_len and retain their existing lifecycle custody path.
                external_objects.buffer_len(control.object)
                    .map_err(|_| KernelStatus::UnsupportedOperation)?;
            }
        }
        endpoint_capability
            .grant
            .permits(
                required_right,
                request.deadline,
                policy_decision.operation_units,
                endpoint_revocation,
            )
            .map_err(map_grant_use_error)?;
        let caller_table_snapshot = caller_table.snapshot_id();
        let delegation = if let Some(parent_handle) = delegation_parent {
            let capability =
                *caller_table.resolve(parent_handle, HandleType::Reply, REPLY_DELEGATE)?;
            for attachment in attachments {
                let parts = attachment
                    .source
                    .decode()
                    .ok_or(KernelStatus::InvalidHandle)?;
                let attached =
                    *caller_table.resolve(attachment.source, parts.kind, Rights::NONE)?;
                if attached.object == capability.object {
                    return Err(KernelStatus::InvalidDescriptor);
                }
            }
            let reply_revocation = self.replies.current_revocation(capability.object)?;
            capability
                .grant
                .permits(REPLY_DELEGATE, request.deadline, 1, reply_revocation)
                .map_err(map_grant_use_error)?;
            let (parent, parent_binding) = self
                .replies
                .binding_for_delegation(capability.object, request.caller)?;
            EndpointAuthority::new(self.endpoints, self.waits).validate_reply_authority(
                parent_binding.authority.endpoint,
                request.caller,
                parent_binding.authority.endpoint_epoch,
            )?;
            Some((parent, capability))
        } else {
            None
        };
        let guard = if let Some(handle) = own_guard {
            let capability = *caller_table.resolve(handle, HandleType::Reply, REPLY_USE)?;
            for attachment in attachments {
                let parts = attachment
                    .source
                    .decode()
                    .ok_or(KernelStatus::InvalidHandle)?;
                if caller_table
                    .resolve(attachment.source, parts.kind, Rights::NONE)?
                    .object
                    == capability.object
                {
                    return Err(KernelStatus::InvalidDescriptor);
                }
            }
            let parent = self.preflight_own_guard(capability, caller_identity, request.deadline)?;
            Some((handle, capability, parent))
        } else {
            None
        };
        // Fix the minted observation grant from the already-authorized source leases. This
        // does not extend the Invocation's execution deadline or refresh any grant at TakeResult.
        // Send has no observation handle and keeps the operation deadline as its canonical value.
        let mut observation_deadline = if expects_reply {
            endpoint_capability.grant.bounds.deadline
        } else {
            request.deadline
        };
        if let Some((_, parent)) = delegation {
            let parent_deadline = parent.grant.bounds.deadline;
            if observation_deadline.clock_epoch != parent_deadline.clock_epoch {
                return Err(KernelStatus::ClockEpochMismatch);
            }
            observation_deadline.ticks = observation_deadline.ticks.min(parent_deadline.ticks);
        }
        let invocation_grant = invocation_grant_digest(
            caller_table,
            endpoint_capability,
            route.endpoint_epoch,
            endpoint_revocation,
            required_right,
            request.descriptor,
            route.publication,
            immutable_request,
            attachments,
            mode,
            request.deadline,
            observation_deadline,
            request.invocation_revocation,
            policy_decision,
            policy_authorization.policy_set_digest,
            delegation
                .map(|(_, capability)| capability)
                .or(guard.map(|(_, capability, _)| capability)),
        )?;
        let mut attachment_facts = [None; MAX_HANDLE_ATTACHMENTS as usize];
        for (index, attachment) in attachments.iter().enumerate() {
            let parts = attachment
                .source
                .decode()
                .ok_or(KernelStatus::InvalidHandle)?;
            let capability = *caller_table.resolve(attachment.source, parts.kind, Rights::NONE)?;
            attachment_facts[index] = Some((
                capability.object,
                attachment.mode,
                attachment.requested.rights,
            ));
        }

        let invocation = {
            let mut invocation_authority = InvocationAuthority::new(self.invocations, self.waits);
            let binding = InvocationBinding {
                caller: crate::invocation::InvocationCallerIdentity::Local(caller_identity),
                caller_table: Some(caller_table_snapshot),
                peer_source: None,
                invocation_grant,
                provider: route.provider,
                endpoint: endpoint,
                endpoint_epoch: route.endpoint_epoch,
                deadline: request.deadline,
                revocation: request.invocation_revocation,
                request: immutable_request,
                charge_domain: InvocationChargeDomain {
                    provider_package_instance_id: route.publication.package_instance_id,
                    provider_workspace_id: route.publication.workspace_id,
                    invocation_policy_id: route.publication.invocation_policy_id,
                },
                policy: policy_decision,
                audit: InvocationAuditBinding {
                    provider_identity: InvocationProviderIdentity::Local(provider_identity),
                    provider_package_instance_id: route.publication.package_instance_id,
                    provider_workspace_id: route.publication.workspace_id,
                    interface_id: route.publication.interface_id,
                    interface_revision: route.publication.interface_revision,
                    operation_set_id: route.publication.operation_set_id,
                    invocation_policy_id: route.publication.invocation_policy_id,
                    policy_set_digest: policy_authorization.policy_set_digest,
                    mode,
                },
                expects_reply,
            };
            let invocation = invocation_authority.create_with_work_guard(
                binding,
                delegation.map(|(parent, _)| parent),
                guard.map(|(_, _, parent)| parent),
                now,
                audit_failure,
            )?;
            // queue 对 exact Invocation 持有独立 reference；不能借 continuation ref。
            invocation_authority
                .retain(invocation)
                .expect("fresh Invocation has capacity for its prepublication queue reference");
            invocation
        };
        *created = Some(CreatedCallerAbort {
            invocation,
            attachment_count: 0,
        });

        if STAGE_ATTACHMENTS && !attachments.is_empty() {
            if let Some(proof) = ordinary_start_permit {
                let InvocationPeerTable::Distinct(provider) = provider_table else {
                    return Err(KernelStatus::OperationDenied);
                };
                let mut objects = IpcObjectRouter { endpoints: self.endpoints, invocations: self.invocations,
                    replies: self.replies, waits: self.waits, external: external_objects };
                let count = crate::capability::prepare_ordinary_start_permit_request_attachments(
                    caller_table, *provider, attachments, invocation, endpoint,
                    proof, &mut objects, now)?;
                assert_eq!(count, 2 + proof.namespace_move().unwrap().plan().moved_extra_count(),
                    "typed ordinary request staging fixes the complete original tuple");
            } else {
                self.prepare_caller_stage_request_attachments(
                    caller_table, provider_table, external_objects, attachments, invocation, now,
                )?;
            }
            if let Some(token) = created.as_mut() {
                token.attachment_count = attachments.len();
            }
        } else if !attachments.is_empty() {
            return Err(KernelStatus::UnsupportedOperation);
        }

        let visibility_preflight = (|| {
            let attachment_count = if attachments.is_empty() {
                0
            } else {
                match provider_table {
                    InvocationPeerTable::SameProcess => {
                        preflight_publish_request_attachments_same(caller_table, invocation)?
                    }
                    InvocationPeerTable::Distinct(provider) => {
                        preflight_publish_request_attachments(caller_table, *provider, invocation)?
                    }
                }
            };
            if attachment_count != attachments.len() {
                return Err(KernelStatus::StalePermit);
            }
            EndpointAuthority::new(self.endpoints, self.waits)
                .preflight_enqueue_bound_invocation(endpoint, invocation)?;
            InvocationAuthority::new(self.invocations, self.waits)
                .preflight_publish_dispatched(invocation)?;
            Ok::<usize, KernelStatus>(attachment_count)
        })();
        let attachment_count = match visibility_preflight {
            Ok(count) => count,
            Err(error) => return Err(error),
        };
        let invocation_authority = InvocationAuthority::new(self.invocations, self.waits);
        let call = invocation_authority
            .call_id(invocation)
            .expect("prepared invocation must remain live under the IPC gate");
        let live_disposition = invocation_authority
            .bulk_terminal_disposition(invocation)
            .expect("prepared invocation must retain one exact bulk disposition");
        assert_eq!(live_disposition, policy_decision.bulk_terminal_disposition);
        unsafe {
            core::ptr::addr_of_mut!((*output).caller).write(request.caller);
            core::ptr::addr_of_mut!((*output).invocation).write(invocation);
            core::ptr::addr_of_mut!((*output).endpoint).write(endpoint);
            core::ptr::addr_of_mut!((*output).endpoint_epoch).write(route.endpoint_epoch);
            core::ptr::addr_of_mut!((*output).publication).write(route.publication);
            core::ptr::addr_of_mut!((*output).provider).write(route.provider);
            core::ptr::addr_of_mut!((*output).call).write(call);
            core::ptr::addr_of_mut!((*output).deadline).write(request.deadline);
            core::ptr::addr_of_mut!((*output).observation_deadline).write(observation_deadline);
            core::ptr::addr_of_mut!((*output).invocation_revocation)
                .write(request.invocation_revocation);
            core::ptr::addr_of_mut!((*output).bulk_terminal_disposition).write(live_disposition);
            core::ptr::addr_of_mut!((*output).mode).write(mode);
            core::ptr::addr_of_mut!((*output).now).write(now);
            core::ptr::addr_of_mut!((*output).own_guard)
                .write(guard.map(|(handle, capability, _)| (handle, capability.object)));
            core::ptr::addr_of_mut!((*output).attachment_count).write(attachment_count);
            core::ptr::addr_of_mut!((*output).attachments).write(attachment_facts);
        }
        Ok(())
    }

    fn preflight_own_guard(
        &mut self,
        capability: Capability,
        caller: SealedCaller,
        deadline: Deadline,
    ) -> Result<ObjectRef, KernelStatus> {
        let revocation = self.replies.current_revocation(capability.object)?;
        capability
            .grant
            .permits(REPLY_USE, deadline, 1, revocation)
            .map_err(map_grant_use_error)?;
        let (query, binding) = self
            .replies
            .binding_for_use(capability.object, caller.process)?;
        EndpointAuthority::new(self.endpoints, self.waits).validate_reply_authority(
            binding.authority.endpoint,
            caller.process,
            binding.authority.endpoint_epoch,
        )?;
        InvocationAuthority::new(self.invocations, self.waits)
            .preflight_own_guard(query, caller, deadline)?;
        Ok(query)
    }

    fn revalidate_caller_own_guard<const HANDLES: usize>(
        &mut self,
        table: &HandleTable<HANDLES>,
        prepared: &PreparedCallerInvocation,
    ) -> Result<(), KernelStatus> {
        self.revalidate_caller_own_guard_at(table, prepared, prepared.now)
    }

    fn revalidate_caller_own_guard_at<const HANDLES: usize>(
        &mut self,
        table: &HandleTable<HANDLES>,
        prepared: &PreparedCallerInvocation,
        admission_now: Deadline,
    ) -> Result<(), KernelStatus> {
        let Some((handle, object)) = prepared.own_guard else {
            return Ok(());
        };
        if admission_now.clock_epoch != prepared.deadline.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if admission_now.ticks >= prepared.deadline.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        let capability = *table.resolve(handle, HandleType::Reply, REPLY_USE)?;
        if capability.object != object {
            return Err(KernelStatus::StalePermit);
        }
        let context = InvocationAuthority::new(self.invocations, self.waits)
            .call_context(prepared.invocation)?;
        if context.delegation.depth != 0 || context.delegation.parent_call.is_some() {
            return Err(KernelStatus::StalePermit);
        }
        self.preflight_own_guard(
            capability,
            context.charge_owner.local().ok_or(KernelStatus::OperationDenied)?,
            prepared.deadline,
        )
            .map(|_| ())
    }

    /// Prepared Invoke/Send 的唯一 visibility tail。所有会失败的对象、table、FIFO、
    /// WaitCore 与 audit 检查已经由 token 固定；此处只做机械状态转换，不再返回
    /// recoverable error。production bulk gate 会在进入本函数前完成 PTE/resident/custody
    /// commit，并继续持有 execution lease 直到本函数返回。
    pub(crate) fn commit_caller_invocation<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        prepared: PreparedCallerInvocation,
    ) -> (ObjectRef, CallId, WakeBatch<THREADS>) {
        let endpoint_enqueue = self
            .preflight_caller_invocation_enqueue(&prepared)
            .expect("caller invocation endpoint readiness must remain committable");
        self.commit_caller_invocation_with_readiness(
            caller_table,
            provider_table,
            prepared,
            endpoint_enqueue,
        )
    }

    /// Obtain the exact endpoint readiness/FIFO preview after caller Invocation preparation and
    /// before any IPC visibility effect. The short token is consumed by the explicit commit seam.
    pub(crate) fn preflight_caller_invocation_enqueue(
        &mut self,
        prepared: &PreparedCallerInvocation,
    ) -> Result<PreparedEndpointEnqueue<THREADS>, KernelStatus> {
        EndpointAuthority::new(self.endpoints, self.waits)
            .preflight_enqueue_bound_invocation_with_readiness(
                prepared.endpoint,
                prepared.invocation,
            )
    }

    pub(crate) fn commit_caller_invocation_with_readiness<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        prepared: PreparedCallerInvocation,
        endpoint_enqueue: PreparedEndpointEnqueue<THREADS>,
    ) -> (ObjectRef, CallId, WakeBatch<THREADS>) {
        assert_eq!(endpoint_enqueue.endpoint(), prepared.endpoint);
        assert_eq!(endpoint_enqueue.invocation(), prepared.invocation);
        if prepared.attachment_count != 0 {
            let published = match provider_table {
                InvocationPeerTable::SameProcess => commit_publish_request_attachments_same(
                    caller_table,
                    prepared.invocation,
                    prepared.attachment_count,
                ),
                InvocationPeerTable::Distinct(provider) => commit_publish_request_attachments(
                    caller_table,
                    *provider,
                    prepared.invocation,
                    prepared.attachment_count,
                ),
            };
            assert_eq!(
                published, prepared.attachment_count,
                "IPC visibility tail must publish the complete attachment set"
            );
        }
        let enqueue = EndpointAuthority::new(self.endpoints, self.waits)
            .commit_enqueue_bound_invocation_with_readiness(endpoint_enqueue);
        InvocationAuthority::new(self.invocations, self.waits)
            .commit_publish_dispatched(prepared.invocation, prepared.now);
        (prepared.invocation, prepared.call, enqueue.wakes)
    }

    /// Admit one protected peer request into the original local Endpoint/Invocation owners.
    /// The transport caller has already authenticated the current channel and provider policy.
    /// Borrow custody must be committed in the same visibility transaction before this path
    /// can admit an attached request.
    pub(crate) fn enqueue_peer_invocation(
        &mut self,
        binding: InvocationBinding,
        now: Deadline,
    ) -> Result<(ObjectRef, CallId, WakeBatch<THREADS>), KernelStatus> {
        if binding.request.attachment_count != 0 { return Err(KernelStatus::UnsupportedOperation); }
        let prepared = self.prepare_peer_enqueue(binding, now)?;
        Ok(self.commit_peer_enqueue(prepared))
    }

    pub(crate) fn prepare_peer_enqueue(
        &mut self,
        binding: InvocationBinding,
        now: Deadline,
    ) -> Result<PreparedPeerEnqueue<THREADS>, KernelStatus> {
        if !matches!(binding.caller, crate::invocation::InvocationCallerIdentity::Peer(_))
            || !matches!(binding.audit.provider_identity, InvocationProviderIdentity::Local(_))
            || !binding.expects_reply
            || binding.request.attachment_count > 1
            || (binding.request.attachment_count == 0
                && binding.policy.bulk_terminal_disposition != BulkTerminalDisposition::NoBulk)
        {
            return Err(KernelStatus::UnsupportedOperation);
        }
        let route = EndpointAuthority::new(self.endpoints, self.waits).route(binding.endpoint)?;
        if route.provider != binding.provider
            || route.endpoint_epoch != binding.endpoint_epoch
            || route.publication.package_instance_id != binding.audit.provider_package_instance_id
            || route.publication.workspace_id != binding.audit.provider_workspace_id
            || route.publication.interface_id != binding.audit.interface_id
            || route.publication.interface_revision != binding.audit.interface_revision
            || route.publication.operation_set_id != binding.audit.operation_set_id
            || route.publication.invocation_policy_id != binding.audit.invocation_policy_id
            || route.policy_set_digest != binding.audit.policy_set_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        let invocation = InvocationAuthority::new(self.invocations, self.waits).create(binding, now)?;
        let prepared = (|| {
            let endpoint = EndpointAuthority::new(self.endpoints, self.waits)
                .preflight_enqueue_bound_invocation_with_readiness(binding.endpoint, invocation)?;
            InvocationAuthority::new(self.invocations, self.waits)
                .preflight_publish_dispatched(invocation)?;
            Ok::<_, KernelStatus>(endpoint)
        })();
        let endpoint = match prepared {
            Ok(endpoint) => endpoint,
            Err(error) => {
                InvocationAuthority::new(self.invocations, self.waits)
                    .abort_unpublished_create(invocation)
                    .expect("unpublished peer Invocation must roll back under IPC gate");
                return Err(error);
            }
        };
        let call = InvocationAuthority::new(self.invocations, self.waits)
            .call_id(invocation).expect("new peer Invocation has its call id");
        Ok(PreparedPeerEnqueue { invocation, call, endpoint, now })
    }

    pub(crate) fn abort_peer_enqueue(&mut self, prepared: PreparedPeerEnqueue<THREADS>) {
        InvocationAuthority::new(self.invocations, self.waits)
            .abort_unpublished_create(prepared.invocation)
            .expect("unpublished peer Invocation must roll back under IPC gate");
    }

    pub(crate) fn commit_peer_enqueue(
        &mut self,
        prepared: PreparedPeerEnqueue<THREADS>,
    ) -> (ObjectRef, CallId, WakeBatch<THREADS>) {
        InvocationAuthority::new(self.invocations, self.waits)
            .retain(prepared.invocation).expect("fresh peer Invocation can hold its queue reference");
        let enqueue = EndpointAuthority::new(self.endpoints, self.waits)
            .commit_enqueue_bound_invocation_with_readiness(prepared.endpoint);
        InvocationAuthority::new(self.invocations, self.waits)
            .commit_publish_dispatched(prepared.invocation, prepared.now);
        (prepared.invocation, prepared.call, enqueue.wakes)
    }

    /// Submit a source call while its original Invocation is still invisible.
    /// The caller supplies a binding assembled from its live import, current protected pair and
    /// local grant. A failed synchronous transport submission rolls the original create back;
    /// after acceptance, the same caller table receives the sole observation handle.
    pub(crate) fn submit_peer_source_invocation<const HANDLES: usize>(
        &mut self,
        caller_table: &mut HandleTable<HANDLES>,
        binding: InvocationBinding,
        wire_binding: shared::local_workspace_channel::RequestBinding,
        observation_deadline: Deadline,
        now: Deadline,
        submit: impl FnOnce(&[u8], usize) -> Result<(), KernelStatus>,
    ) -> Result<(RawHandle, ObjectRef, CallId), KernelStatus> {
        use shared::local_workspace_channel::{BorrowCopy, HEADER_BYTES, MAX_DESCRIPTOR_WORDS};
        if !matches!(binding.caller, crate::invocation::InvocationCallerIdentity::Local(_))
            || !matches!(binding.audit.provider_identity, InvocationProviderIdentity::Peer(_))
            || binding.provider != binding.endpoint
            || !binding.expects_reply
            || binding.request.attachment_count > 1
            || binding.policy.bulk_terminal_disposition != BulkTerminalDisposition::NoBulk
        {
            return Err(KernelStatus::UnsupportedOperation);
        }
        let origin = binding.caller.local().expect("checked local source").received_identity()?;
        let InvocationProviderIdentity::Peer(peer) = binding.audit.provider_identity else {
            unreachable!("checked peer provider")
        };
        if binding.caller_table != Some(caller_table.snapshot_id())
            || wire_binding.source.workspace_id != origin.workspace_id
            || wire_binding.source.workspace_generation != origin.workspace_generation
            || wire_binding.destination.workspace_id != peer.workspace_id
            || wire_binding.destination.workspace_generation != peer.workspace_generation
            || wire_binding.destination.kernel_generation != peer.issuer_revision
            || observation_deadline.clock_epoch != binding.deadline.clock_epoch
            || observation_deadline.ticks < binding.deadline.ticks
        {
            return Err(KernelStatus::StalePermit);
        }
        let expected_handle = caller_table.preflight_issue(HandleType::Invocation)?;
        let invocation = InvocationAuthority::new(self.invocations, self.waits).create(binding, now)?;
        let prepared = (|| {
            let authority = InvocationAuthority::new(self.invocations, self.waits);
            authority.preflight_publish_dispatched(invocation)?;
            let (request, source_offset) =
                authority.local_workspace_request_snapshot(invocation, wire_binding, &[])?;
            if request.copy == BorrowCopy::None && source_offset != 0 {
                return Err(KernelStatus::UnsupportedOperation);
            }
            let mut encoded = [0u8; HEADER_BYTES + 8 * (2 + MAX_DESCRIPTOR_WORDS)];
            if matches!(request.copy, BorrowCopy::Input { .. }) {
                let (prefix, total) = request.encode_prefix(&mut encoded)
                    .map_err(|_| KernelStatus::InvalidDescriptor)?;
                submit(&encoded[..prefix], total)?;
            } else {
                let len = request.encode(&mut encoded).map_err(|_| KernelStatus::InvalidDescriptor)?;
                submit(&encoded[..len], len)?;
            }
            Ok::<_, KernelStatus>(())
        })();
        if let Err(error) = prepared {
            InvocationAuthority::new(self.invocations, self.waits)
                .abort_unpublished_create(invocation)
                .expect("failed peer source submission retains its unpublished Invocation");
            return Err(error);
        }
        let grant = GrantCeiling::new(
            GrantBounds::new(
                Rights::from_bits(
                    INVOCATION_WAIT.bits() | INVOCATION_CANCEL.bits() | INVOCATION_TAKE_RESULT.bits(),
                ),
                observation_deadline,
                3,
                0,
            ),
            binding.revocation,
        );
        let handle = caller_table.issue(invocation, grant)
            .expect("preflighted peer source handle slot remains exact under the caller gate");
        assert_eq!(handle, expected_handle);
        let mut authority = InvocationAuthority::new(self.invocations, self.waits);
        // The protected transport retains the request through terminal ACK. The create's
        // continuation reference is consumed by commit_terminal, independently of ACK.
        authority.retain(invocation)
            .expect("accepted peer source retains its transport reference");
        let call = authority.call_id(invocation).expect("new source Invocation has its call id");
        authority.commit_publish_dispatched(invocation, now);
        Ok((handle, invocation, call))
    }

    /// Typed outer prepare 失败时的不可见回滚。Move source 恢复 exact raw generation，
    /// Borrow/Delegate retain、queue ref、Invocation charge/audit/wait source 全部归还；
    /// Endpoint FIFO 从未改变。
    pub(crate) fn abort_caller_invocation<
        O: ObjectAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        prepared: PreparedCallerInvocation,
    ) {
        self.abort_created_caller_invocation(
            caller_table,
            provider_table,
            external_objects,
            CreatedCallerAbort::from_prepared(&prepared),
        );
    }

    /// Descriptor parse plus invisible request reservation. Keep this off the
    /// live Start create/visibility frame: retain rollback may `release` →
    /// `destroy_source`.
    #[inline(never)]
    fn prepare_caller_stage_request_attachments<
        O: ObjectAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        attachments: &[TransferRequest],
        invocation: ObjectRef,
        now: Deadline,
    ) -> Result<(), KernelStatus> {
        let mut objects = IpcObjectRouter {
            endpoints: self.endpoints,
            invocations: self.invocations,
            replies: self.replies,
            waits: self.waits,
            external: external_objects,
        };
        match provider_table {
            InvocationPeerTable::SameProcess => prepare_request_attachments_same(
                caller_table,
                attachments,
                invocation,
                &mut objects,
                now,
            ),
            InvocationPeerTable::Distinct(provider) => prepare_request_attachments(
                caller_table,
                *provider,
                attachments,
                invocation,
                &mut objects,
                now,
            ),
        }
        .map(|_| ())
    }

    /// Unpublished request teardown. Sibling of live Start prepare so
    /// `release` → `destroy_source` is not nested under that frame.
    #[inline(never)]
    fn abort_created_request_attachments<
        O: ObjectAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        invocation: ObjectRef,
        attachment_count: usize,
    ) {
        let mut objects = IpcObjectRouter {
            endpoints: self.endpoints,
            invocations: self.invocations,
            replies: self.replies,
            waits: self.waits,
            external: external_objects,
        };
        let aborted = match provider_table {
            InvocationPeerTable::SameProcess => {
                abort_request_attachments_same(caller_table, invocation, &mut objects)
            }
            InvocationPeerTable::Distinct(provider) => {
                abort_request_attachments(caller_table, *provider, invocation, &mut objects)
            }
        }
        .expect("prepared invocation must retain its exact invisible attachment set");
        assert_eq!(
            aborted, attachment_count,
            "IPC abort must restore the complete attachment set"
        );
    }

    #[inline(never)]
    fn abort_created_caller_invocation<
        O: ObjectAccess,
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        provider_table: &mut InvocationPeerTable<'_, PROVIDER_HANDLES>,
        external_objects: &mut O,
        token: CreatedCallerAbort,
    ) {
        if token.attachment_count != 0 {
            self.abort_created_request_attachments(
                caller_table,
                provider_table,
                external_objects,
                token.invocation,
                token.attachment_count,
            );
        }
        let mut invocation_authority = InvocationAuthority::new(self.invocations, self.waits);
        invocation_authority.release(token.invocation);
        invocation_authority
            .abort_unpublished_create(token.invocation)
            .expect("prepared invocation must remain unpublished until commit");
    }

    /// provider Receive。terminal queue entries 会在同一 gate 中丢弃并释放 queue ref，
    /// 不把已经 cancel/timeout 的 operation 交给 provider。Invoke 的 queue ref 原子转归
    /// 新 Reply object；Send 在领取后 Success terminal 并释放 queue ref，不铸造 ReplyHandle。
    pub fn receive<O: ObjectAccess, const HANDLES: usize>(
        &mut self,
        provider_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        endpoint_handle: RawHandle,
        provider: ObjectRef,
        now: Deadline,
        reply_revocation: RevocationStamp,
    ) -> Result<ReceiveResult<THREADS>, KernelStatus> {
        let mut sink = NoopReceiveEnvelopeSink;
        self.receive_with_sink(
            provider_table,
            external_objects,
            endpoint_handle,
            provider,
            now,
            reply_revocation,
            &mut sink,
        )
    }

    /// Effect-free C3 Receive core. It snapshots one bounded FIFO, classifies a continuous
    /// terminal prefix plus at most one live direct Invoke, prepares its encoded envelope, and
    /// simulates every readiness publication as one ordered WaitCore batch.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_bounded_receive<
        O: ObjectAccess,
        const HANDLES: usize,
        const PREFIX: usize,
        const EVENTS: usize,
    >(
        &mut self,
        provider_table: &HandleTable<HANDLES>,
        external_objects: &O,
        endpoint_handle: RawHandle,
        provider: ObjectRef,
        now: Deadline,
        reply_revocation: RevocationStamp,
    ) -> Result<PreparedBoundedReceive<PREFIX, EVENTS, THREADS>, KernelStatus> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            self.prepare_bounded_receive_into(
                provider_table,
                external_objects,
                endpoint_handle,
                provider,
                now,
                reply_revocation,
                output.as_mut_ptr(),
            )?;
            Ok(output.assume_init())
        }
    }

    /// Direct-output C3 Receive preflight. Formal Receive keeps this complete proof in its
    /// operation-local scratch instead of returning a second aggregate through the trap frame.
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn prepare_bounded_receive_into<
        O: ObjectAccess,
        const HANDLES: usize,
        const PREFIX: usize,
        const EVENTS: usize,
    >(
        &mut self,
        provider_table: &HandleTable<HANDLES>,
        external_objects: &O,
        endpoint_handle: RawHandle,
        provider: ObjectRef,
        now: Deadline,
        reply_revocation: RevocationStamp,
        output: *mut PreparedBoundedReceive<PREFIX, EVENTS, THREADS>,
    ) -> Result<(), KernelStatus> {
        self.prepare_bounded_receive_mode_into(
            provider_table, external_objects, endpoint_handle, provider, now,
            reply_revocation, output, false,
        )
    }

    pub(crate) unsafe fn prepare_ordinary_start_permit_bounded_receive_into<
        O: ObjectAccess,
        const HANDLES: usize,
        const PREFIX: usize,
        const EVENTS: usize,
    >(
        &mut self,
        provider_table: &HandleTable<HANDLES>,
        external_objects: &O,
        endpoint_handle: RawHandle,
        provider: ObjectRef,
        now: Deadline,
        reply_revocation: RevocationStamp,
        output: *mut PreparedBoundedReceive<PREFIX, EVENTS, THREADS>,
    ) -> Result<(), KernelStatus> {
        self.prepare_bounded_receive_mode_into(
            provider_table, external_objects, endpoint_handle, provider, now,
            reply_revocation, output, true,
        )
    }

    unsafe fn prepare_bounded_receive_mode_into<
        O: ObjectAccess,
        const HANDLES: usize,
        const PREFIX: usize,
        const EVENTS: usize,
    >(
        &mut self,
        provider_table: &HandleTable<HANDLES>,
        external_objects: &O,
        endpoint_handle: RawHandle,
        provider: ObjectRef,
        now: Deadline,
        reply_revocation: RevocationStamp,
        output: *mut PreparedBoundedReceive<PREFIX, EVENTS, THREADS>,
        ordinary_start_permit: bool,
    ) -> Result<(), KernelStatus> {
        validate_process(provider)?;
        let endpoint_capability =
            *provider_table.resolve(endpoint_handle, HandleType::Endpoint, ENDPOINT_RECEIVE)?;
        let endpoint_revocation = self
            .endpoints
            .current_revocation(endpoint_capability.object)?;
        endpoint_capability
            .grant
            .permits(ENDPOINT_RECEIVE, now, 1, endpoint_revocation)
            .map_err(map_grant_use_error)?;
        let route =
            EndpointAuthority::new(self.endpoints, self.waits).route(endpoint_capability.object)?;
        if route.provider != provider {
            return Err(KernelStatus::OperationDenied);
        }

        if ordinary_start_permit && (route.publication.interface_id != shared::process_service::INTERFACE_ID
            || route.publication.interface_revision != shared::process_service::INTERFACE_REVISION
            || route.publication.operation_set_id != shared::process_service::OPERATION_SET_ID)
        { return Err(KernelStatus::UnsupportedOperation); }

        let endpoint = EndpointAuthority::new(self.endpoints, self.waits)
            .preflight_receive_prefix::<PREFIX>(
                endpoint_capability.object,
                provider,
                route.endpoint_epoch,
            )?;

        // SAFETY: `output` is exclusive caller-provided storage and remains unpublished until
        // this method returns Ok. Initialize every non-readiness field in its final slot.
        core::ptr::addr_of_mut!((*output).endpoint_handle).write(endpoint_handle);
        core::ptr::addr_of_mut!((*output).endpoint_capability).write(endpoint_capability);
        core::ptr::addr_of_mut!((*output).provider_table_snapshot)
            .write(provider_table.snapshot_id());
        core::ptr::addr_of_mut!((*output).now).write(now);
        core::ptr::addr_of_mut!((*output).reply_revocation).write(reply_revocation);
        core::ptr::addr_of_mut!((*output).endpoint).write(endpoint);
        for index in 0..PREFIX {
            core::ptr::addr_of_mut!((*output).terminals)
                .cast::<Option<PreparedInvocationTerminal>>()
                .add(index)
                .write(None);
            core::ptr::addr_of_mut!((*output).request_releases)
                .cast::<Option<PreparedRequestAttachmentRelease>>()
                .add(index)
                .write(None);
        }
        core::ptr::addr_of_mut!((*output).terminal_count).write(0);
        for index in 0..PREFIX {
            core::ptr::addr_of_mut!((*output).cleanup)
                .cast::<Option<ObjectRef>>()
                .add(index)
                .write(None);
        }
        core::ptr::addr_of_mut!((*output).cleanup_count).write(0);
        for index in 0..PREFIX {
            core::ptr::addr_of_mut!((*output).completed)
                .cast::<Option<ObjectRef>>()
                .add(index)
                .write(None);
        }
        core::ptr::addr_of_mut!((*output).completed_count).write(0);
        core::ptr::addr_of_mut!((*output).delivery).write(None);
        core::ptr::addr_of_mut!((*output).bulk_buffer).write(None);
        core::ptr::addr_of_mut!((*output).bulk_terminal).write(None);
        core::ptr::addr_of_mut!((*output).attachments)
            .write([RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize]);
        core::ptr::addr_of_mut!((*output).encoded)
            .cast::<u8>()
            .write_bytes(
                0,
                core::mem::size_of::<
                    [u8; shared::kernel_abi::RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES],
                >(),
            );
        core::ptr::addr_of_mut!((*output).envelope_bytes).write(0);

        let endpoint = &mut *core::ptr::addr_of_mut!((*output).endpoint);
        let terminals = &mut *core::ptr::addr_of_mut!((*output).terminals);
        let request_releases = &mut *core::ptr::addr_of_mut!((*output).request_releases);
        let terminal_count = &mut *core::ptr::addr_of_mut!((*output).terminal_count);
        let cleanup = &mut *core::ptr::addr_of_mut!((*output).cleanup);
        let cleanup_count = &mut *core::ptr::addr_of_mut!((*output).cleanup_count);
        let completed = &mut *core::ptr::addr_of_mut!((*output).completed);
        let completed_count = &mut *core::ptr::addr_of_mut!((*output).completed_count);
        let delivery = &mut *core::ptr::addr_of_mut!((*output).delivery);
        let bulk_buffer = &mut *core::ptr::addr_of_mut!((*output).bulk_buffer);
        let bulk_terminal = &mut *core::ptr::addr_of_mut!((*output).bulk_terminal);
        let attachments = &mut *core::ptr::addr_of_mut!((*output).attachments);
        let mut selected_count = endpoint.count();

        for (index, invocation) in endpoint.entries().iter().copied().enumerate() {
            let invocation = invocation.expect("Receive prefix entries are exact and occupied");
            let bulk = external_objects.ipc_bulk_buffer_for_invocation(invocation)?;
            let (pending, expects_reply, request, context, binding, bulk_disposition) = {
                let authority = InvocationAuthority::new(self.invocations, self.waits);
                (
                    authority.is_pending(invocation)?,
                    authority.expects_reply(invocation)?,
                    authority.request(invocation)?,
                    authority.call_context(invocation)?,
                    authority.reply_binding(invocation)?,
                    authority.bulk_terminal_disposition(invocation)?,
                )
            };
            if binding.authority.provider != provider
                || binding.authority.endpoint != endpoint.endpoint()
                || binding.authority.endpoint_epoch != endpoint.endpoint_epoch()
            {
                return Err(KernelStatus::OperationDenied);
            }
            if !pending {
                // Terminal publication must already have closed this exact Invocation's loan.
                // The same Buffer may now belong to another Invocation; its global phase is irrelevant.
                if bulk.is_some()
                    || !preflight_release_request_attachments(provider_table, invocation)?
                        .is_empty()
                {
                    return Err(KernelStatus::StalePermit);
                }
                cleanup[*cleanup_count] = Some(invocation);
                *cleanup_count += 1;
                completed[*completed_count] = Some(invocation);
                *completed_count += 1;
                continue;
            }

            if !expects_reply || context.delegation.depth != 0 {
                return Err(KernelStatus::UnsupportedOperation);
            }
            if ordinary_start_permit {
                validate_ordinary_start_permit_receive_context(route.publication, request, context,
                    InvocationAuthority::new(self.invocations, self.waits).audit_binding(invocation)?,
                    binding.caller.ok_or(KernelStatus::OperationDenied)?, provider, expects_reply, bulk_disposition)?;
            }
            let shape=bounded_request_attachments_for_receive(external_objects,provider_table,invocation,provider,context,request,route.publication,bulk,bulk_disposition,ordinary_start_permit)?;
            match InvocationAuthority::new(self.invocations, self.waits)
                .prepare_expire_if_due(invocation, now)
            {
                Ok(terminal) => {
                    if bulk.is_some() {
                        selected_count = if index == 0 {
                            *bulk_buffer = bulk;
                            *bulk_terminal =
                                Some((invocation, terminal.cause(), terminal.result().transport));
                            1
                        } else {
                            index
                        };
                        break;
                    }
                    request_releases[*terminal_count] = Some(
                        preflight_release_request_attachments(provider_table, invocation)?);
                    terminals[*terminal_count] = Some(terminal);
                    *terminal_count += 1;
                    cleanup[*cleanup_count] = Some(invocation);
                    *cleanup_count += 1;
                }
                Err(KernelStatus::WouldBlock) => {
                    if shape.count!=0 {
                        let preview = self.preflight_namespace_receive(provider_table, external_objects, provider, invocation, now)
                            .and_then(|_| preview_bounded_request_attachments_for_receive(provider_table,external_objects,self.endpoints,invocation,&shape,attachments,now,ordinary_start_permit));
                        match preview {
                            Ok(_)=>{*bulk_buffer=bulk;}
                            Err(status)=>{
                                if let Some(buffer)=bulk {
                                    selected_count=if index==0 {
                                        *bulk_buffer=Some(buffer);
                                        *bulk_terminal=Some((invocation,crate::invocation::InvocationTerminalCause::TransportFailure,status));1
                                    }else{index};break;
                                }
                                let terminal=InvocationAuthority::new(self.invocations,self.waits)
                                    .prepare_transport_failure(invocation,status,now)?;
                                request_releases[*terminal_count]=Some(preflight_release_request_attachments(provider_table,invocation)?);
                                terminals[*terminal_count]=Some(terminal);*terminal_count+=1;
                                cleanup[*cleanup_count]=Some(invocation);*cleanup_count+=1;
                                attachments.fill(RawHandle::INVALID);continue;
                            }
                        }
                    }
                    *delivery = Some(
                        InvocationAuthority::new(self.invocations, self.waits)
                            .preflight_receive_delivery(invocation)?,
                    );
                    selected_count = index + 1;
                    break;
                }
                Err(error) => return Err(error),
            }
        }

        endpoint.select_count_in_place(selected_count)?;
        let encoded = &mut *core::ptr::addr_of_mut!((*output).encoded);
        let envelope_bytes = match delivery.as_ref() {
            Some(delivery) => {
                if provider_table.available() == 0 {
                    return Err(KernelStatus::HandleTableFull);
                }
                if !self.replies.has_capacity() {
                    return Err(KernelStatus::ResourceExhausted);
                }
                let binding = delivery.binding()?;
                let request = delivery.request();
                let context = delivery.context();
                let envelope = prepare_received_invocation_envelope(
                    true,
                    binding.call,
                    binding.caller,
                    endpoint.endpoint(),
                    endpoint.endpoint_epoch(),
                    context,
                    request,
                    request.attachment_count,
                    *attachments,
                )?;
                envelope.encode(encoded)?
            }
            None => 0,
        };
        *core::ptr::addr_of_mut!((*output).envelope_bytes) = envelope_bytes;

        if bulk_terminal.is_some() {
            // A classification proof never publishes the endpoint's hypothetical dequeue event.
            self.waits.preflight_publish_readiness_batch_into(
                &[],
                core::ptr::addr_of_mut!((*output).readiness),
            )?;
            return Ok(());
        }
        // Every terminal was prepared against the same Audit level. Publish at most one
        // empty-to-readable edge for this whole prefix, before the final Endpoint event.
        let audit_event = terminals[..*terminal_count]
            .iter()
            .flatten()
            .next()
            .and_then(PreparedInvocationTerminal::audit_wait_event);
        let event_count = (*terminal_count)
            .checked_add(1 + usize::from(audit_event.is_some()))
            .ok_or(KernelStatus::ResourceExhausted)?;
        if event_count > EVENTS {
            return Err(KernelStatus::ResourceExhausted);
        }
        let mut events = [(endpoint.wait_source(), 0, false); EVENTS];
        for (event, terminal) in events
            .iter_mut()
            .zip(terminals[..*terminal_count].iter().flatten())
        {
            *event = terminal.wait_event();
        }
        if let Some(event) = audit_event {
            events[*terminal_count] = event;
        }
        events[event_count - 1] = endpoint.readiness_event(self.waits)?;
        unsafe {
            self.waits.preflight_publish_readiness_batch_into(
                &events[..event_count],
                core::ptr::addr_of_mut!((*output).readiness),
            )?;
        }
        Ok(())
    }

    /// Explicit no-op abort for callers that completed copyout preflight but cannot enter the
    /// commit gate. Dropping the token has the same effect.
    pub(crate) fn abort_bounded_receive<const PREFIX: usize, const EVENTS: usize>(
        &mut self,
        mut prepared: PreparedBoundedReceive<PREFIX, EVENTS, THREADS>,
    ) {
        unsafe { self.abort_bounded_receive_in_place(&mut prepared) };
    }

    /// In-place no-op abort for a prepared Receive held in caller-owned scratch.  The current
    /// Receive preflight publishes no state, so clearing the enclosing scratch marker is enough.
    pub(crate) unsafe fn abort_bounded_receive_in_place<
        const PREFIX: usize,
        const EVENTS: usize,
    >(
        &mut self,
        _prepared: *mut PreparedBoundedReceive<PREFIX, EVENTS, THREADS>,
    ) {
    }

    /// Effect-free fence for an exact bounded Receive. It rechecks the original token in place
    /// before the first joint publication; any changed prepared fact is a stale permit.
    pub(crate) fn revalidate_bounded_receive<
        O: ObjectAccess,
        const HANDLES: usize,
        const PREFIX: usize,
        const EVENTS: usize,
    >(
        &mut self,
        provider_table: &HandleTable<HANDLES>,
        external_objects: &O,
        prepared: &PreparedBoundedReceive<PREFIX, EVENTS, THREADS>,
    ) -> Result<(), KernelStatus> {
        self.revalidate_bounded_receive_mode(provider_table, external_objects, prepared, None)
    }

    pub(crate) fn revalidate_ordinary_start_permit_bounded_receive<
        O: ObjectAccess,
        const HANDLES: usize,
        const PREFIX: usize,
        const EVENTS: usize,
    >(
        &mut self,
        provider_table: &HandleTable<HANDLES>,
        external_objects: &O,
        prepared: &PreparedBoundedReceive<PREFIX, EVENTS, THREADS>,
        receipts: &[Option<OrdinaryStartPermitRequestTerminal>],
    ) -> Result<(), KernelStatus> {
        self.revalidate_bounded_receive_mode(provider_table, external_objects, prepared, Some(receipts))
    }

    fn revalidate_bounded_receive_mode<
        O: ObjectAccess,
        const HANDLES: usize,
        const PREFIX: usize,
        const EVENTS: usize,
    >(
        &mut self,
        provider_table: &HandleTable<HANDLES>,
        external_objects: &O,
        prepared: &PreparedBoundedReceive<PREFIX, EVENTS, THREADS>,
        receipts: Option<&[Option<OrdinaryStartPermitRequestTerminal>]>,
    ) -> Result<(), KernelStatus> {
        let ordinary_start_permit = receipts.is_some();
        let mut expected_snapshot = prepared.provider_table_snapshot;
        if let Some(receipts) = receipts {
            if receipts.len() != PREFIX || receipts[prepared.terminal_count..].iter().any(Option::is_some) {
                return Err(KernelStatus::StalePermit);
            }
            for (index, receipt) in receipts[..prepared.terminal_count].iter().enumerate() {
                let terminal = prepared.terminals[index].as_ref().ok_or(KernelStatus::StalePermit)?;
                match (prepared.request_releases[index].as_ref(), receipt.as_ref()) {
                    (Some(_), None) => {},
                    (None, Some(receipt)) if receipt.invocation() == terminal.object()
                        && receipt.status() == terminal.result().transport => {
                        if receipts[..index].iter().flatten().any(|prior| prior.invocation() == receipt.invocation()) {
                            return Err(KernelStatus::StalePermit);
                        }
                        expected_snapshot = receipt.provider_snapshot_after();
                    },
                    _ => return Err(KernelStatus::StalePermit),
                }
            }
        }
        if provider_table.snapshot_id() != expected_snapshot {
            return Err(KernelStatus::StalePermit);
        }
        let endpoint_capability = *provider_table
            .resolve(
                prepared.endpoint_handle,
                HandleType::Endpoint,
                ENDPOINT_RECEIVE,
            )
            .map_err(|_| KernelStatus::StalePermit)?;
        if endpoint_capability != prepared.endpoint_capability {
            return Err(KernelStatus::StalePermit);
        }
        let endpoint_revocation = self
            .endpoints
            .current_revocation(prepared.endpoint.endpoint())
            .map_err(|_| KernelStatus::StalePermit)?;
        prepared
            .endpoint_capability
            .grant
            .permits(ENDPOINT_RECEIVE, prepared.now, 1, endpoint_revocation)
            .map_err(|_| KernelStatus::StalePermit)?;
        let route = EndpointAuthority::new(self.endpoints, self.waits)
            .route(prepared.endpoint.endpoint())
            .map_err(|_| KernelStatus::StalePermit)?;
        if route.provider != prepared.endpoint.provider()
            || route.endpoint_epoch != prepared.endpoint.endpoint_epoch()
        {
            return Err(KernelStatus::StalePermit);
        }
        if ordinary_start_permit && (route.publication.interface_id != shared::process_service::INTERFACE_ID
            || route.publication.interface_revision != shared::process_service::INTERFACE_REVISION
            || route.publication.operation_set_id != shared::process_service::OPERATION_SET_ID)
        { return Err(KernelStatus::StalePermit); }
        EndpointAuthority::new(self.endpoints, self.waits)
            .revalidate_receive_prefix_snapshot(&prepared.endpoint)?;
        if ordinary_start_permit && (prepared.bulk_terminal.is_some() || prepared.bulk_buffer.is_some()) {
            return Err(KernelStatus::StalePermit);
        }
        if let Some((invocation, cause, status)) = prepared.bulk_terminal {
            if prepared.endpoint.entries() != [Some(invocation)]
                || prepared.delivery.is_some()
                || prepared.cleanup_count != 0
                || prepared.completed_count != 0
                || prepared.terminal_count != 0
            {
                return Err(KernelStatus::StalePermit);
            }
            let buffer = prepared.bulk_buffer.ok_or(KernelStatus::StalePermit)?;
            if external_objects.ipc_bulk_buffer_for_invocation(invocation)? != Some(buffer) {
                return Err(KernelStatus::StalePermit);
            }
            let authority = InvocationAuthority::new(self.invocations, self.waits);
            let request = authority.request(invocation)?;
            let context = authority.call_context(invocation)?;
            let binding = authority.reply_binding(invocation)?;
            if !authority.expects_reply(invocation)?
                || context.delegation.depth != 0
                || authority.bulk_terminal_disposition(invocation)?
                    == BulkTerminalDisposition::NoBulk
                || binding.authority.provider != prepared.endpoint.provider()
                || binding.authority.endpoint != prepared.endpoint.endpoint()
                || binding.authority.endpoint_epoch != prepared.endpoint.endpoint_epoch()
            {
                return Err(KernelStatus::StalePermit);
            }
            let shape=bounded_request_attachments(provider_table,invocation,request,route.publication,Some(buffer),authority.bulk_terminal_disposition(invocation)?)?;
            match (
                cause,
                authority.prepare_expire_if_due(invocation, prepared.now),
            ) {
                (crate::invocation::InvocationTerminalCause::Deadline, Ok(terminal))
                    if terminal.result().transport == status =>
                {
                    return Ok(())
                }
                (
                    crate::invocation::InvocationTerminalCause::TransportFailure,
                    Err(KernelStatus::WouldBlock),
                ) => {
                    let mut handles = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
                    return match preview_bounded_request_attachments(
                        provider_table,external_objects,self.endpoints,invocation,&shape,&mut handles,prepared.now,
                    ) {
                        Err(found) if found == status => Ok(()),
                        _ => Err(KernelStatus::StalePermit),
                    };
                }
                _ => return Err(KernelStatus::StalePermit),
            }
        }
        for invocation in prepared.endpoint.entries().iter().copied().flatten() {
            let expected_bulk = if prepared
                .delivery
                .as_ref()
                .is_some_and(|delivery| delivery.object() == invocation)
            {
                prepared.bulk_buffer
            } else {
                None
            };
            if external_objects.ipc_bulk_buffer_for_invocation(invocation)? != expected_bulk {
                return Err(KernelStatus::StalePermit);
            }
        }
        for invocation in prepared.completed[..prepared.completed_count]
            .iter()
            .copied()
            .flatten()
        {
            if !preflight_release_request_attachments(provider_table, invocation)?.is_empty()
                || InvocationAuthority::new(self.invocations, self.waits)
                    .is_pending(invocation)
                    .map_err(|_| KernelStatus::StalePermit)?
            {
                return Err(KernelStatus::StalePermit);
            }
        }
        for (index, terminal) in prepared.terminals[..prepared.terminal_count].iter().enumerate() {
            let terminal = terminal.as_ref().ok_or(KernelStatus::StalePermit)?;
            let authority = InvocationAuthority::new(self.invocations, self.waits);
            let receipt = receipts.and_then(|receipts| receipts[index].as_ref());
            if ordinary_start_permit {
                let binding = authority.reply_binding(terminal.object())?;
                if binding.authority.provider != prepared.endpoint.provider()
                    || binding.authority.endpoint != prepared.endpoint.endpoint()
                    || binding.authority.endpoint_epoch != prepared.endpoint.endpoint_epoch()
                { return Err(KernelStatus::StalePermit); }
                validate_ordinary_start_permit_receive_context(route.publication,
                    authority.request(terminal.object())?, authority.call_context(terminal.object())?,
                    authority.audit_binding(terminal.object())?, binding.caller.ok_or(KernelStatus::OperationDenied)?,
                    prepared.endpoint.provider(), authority.expects_reply(terminal.object())?,
                    authority.bulk_terminal_disposition(terminal.object())?)?;
            }
            match terminal.cause() {
                crate::invocation::InvocationTerminalCause::Deadline => {
                    authority.revalidate_receive_deadline_terminal_snapshot_before_joint(terminal, prepared.now)?;
                }
                crate::invocation::InvocationTerminalCause::TransportFailure => {
                    authority.revalidate_transport_failure_terminal_snapshot_before_joint(terminal, terminal.result().transport, prepared.now)?;
                    // A consumed typed reservation cannot be previewed again. Its opaque
                    // lifecycle terminal receipt binds that exact failure; all IPC snapshots
                    // are still revalidated above and below this reservation-only exception.
                    if receipt.is_none() {
                        let shape=bounded_request_attachments_for_receive(external_objects,provider_table,terminal.object(),prepared.endpoint.provider(),authority.call_context(terminal.object())?,authority.request(terminal.object())?,route.publication,None,authority.bulk_terminal_disposition(terminal.object())?,ordinary_start_permit)?;
                        let mut handles = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
                        let preview=self.preflight_namespace_receive(provider_table, external_objects, prepared.endpoint.provider(), terminal.object(), prepared.now)
                            .and_then(|_| preview_bounded_request_attachments_for_receive(provider_table,external_objects,self.endpoints,terminal.object(),&shape,&mut handles,prepared.now,ordinary_start_permit));
                        if preview != Err(terminal.result().transport) {
                            return Err(KernelStatus::StalePermit);
                        }
                    }
                }
                _ => return Err(KernelStatus::StalePermit),
            }
            if receipt.is_none() && prepared.request_releases[index].as_ref() != Some(
                &preflight_release_request_attachments(provider_table, terminal.object())?) {
                return Err(KernelStatus::StalePermit);
            }
        }
        if let Some(delivery) = prepared.delivery.as_ref() {
            if provider_table.available() == 0 || !self.replies.has_capacity() {
                return Err(KernelStatus::StalePermit);
            }
            InvocationAuthority::new(self.invocations, self.waits)
                .revalidate_receive_delivery_snapshot(delivery)?;
            let binding = delivery.binding()?;
            if delivery.object().kind != HandleType::Invocation
                || delivery.object().generation == 0
                || binding.caller != delivery.context().current_sender.local_process()
                || binding.authority.provider.kind != HandleType::Process
                || binding.authority.provider.generation == 0
                || binding.authority.endpoint.kind != HandleType::Endpoint
                || binding.authority.endpoint.generation == 0
                || binding.call.generation == 0
                || binding.authority.endpoint_epoch == 0
                || binding.authority.provider != prepared.endpoint.provider()
                || binding.authority.endpoint != prepared.endpoint.endpoint()
                || binding.authority.endpoint_epoch != prepared.endpoint.endpoint_epoch()
                || !delivery.expects_reply()
                || delivery.context().delegation.depth != 0
            {
                return Err(KernelStatus::StalePermit);
            }
            if ordinary_start_permit {
                validate_ordinary_start_permit_receive_context(route.publication, delivery.request(),
                    delivery.context(), InvocationAuthority::new(self.invocations,self.waits).audit_binding(delivery.object())?,
                    binding.caller.ok_or(KernelStatus::OperationDenied)?, prepared.endpoint.provider(), delivery.expects_reply(), delivery.bulk_terminal_disposition())?;
            }
            let shape=bounded_request_attachments_for_receive(external_objects,provider_table,delivery.object(),prepared.endpoint.provider(),delivery.context(),delivery.request(),route.publication,prepared.bulk_buffer,delivery.bulk_terminal_disposition(),ordinary_start_permit)?;
            if shape.count!=0 {
                let mut handles=[RawHandle::INVALID;MAX_HANDLE_ATTACHMENTS as usize];
                self.preflight_namespace_receive(provider_table, external_objects, prepared.endpoint.provider(), delivery.object(), prepared.now)?;
                preview_bounded_request_attachments_for_receive(provider_table,external_objects,self.endpoints,delivery.object(),&shape,&mut handles,prepared.now,ordinary_start_permit)?;
                if handles!=prepared.attachments{return Err(KernelStatus::StalePermit);}
            }
        }
        Ok(())
    }

    /// Infallible mechanical tail for an exact bounded Receive. All authority drift is asserted
    /// before the one joint WaitCore mutation; no recoverable error exists after that point.
    pub(crate) fn commit_bounded_receive<
        O: ObjectAccess,
        const HANDLES: usize,
        const PREFIX: usize,
        const EVENTS: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        mut prepared: PreparedBoundedReceive<PREFIX, EVENTS, THREADS>,
    ) -> ReceiveResult<THREADS> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            self.commit_bounded_receive_in_place(
                provider_table,
                external_objects,
                &mut prepared,
                output.as_mut_ptr(),
            );
            let outcome = output.assume_init();
            if outcome.delivered() {
                let delivery = prepared
                    .delivery
                    .as_ref()
                    .expect("delivered Receive keeps its delivery proof for host projection");
                let binding = delivery.binding().expect("preflighted local Receive binding");
                ReceiveResult::Delivered {
                    reply: outcome.reply(),
                    envelope_bytes: outcome.envelope_bytes(),
                    call: binding.call,
                    caller: binding.caller,
                    endpoint: prepared.endpoint_capability.object,
                    endpoint_epoch: binding.authority.endpoint_epoch,
                    context: delivery.context(),
                    request: delivery.request(),
                    attachment_count: delivery.request().attachment_count,
                    attachments: prepared.attachments,
                    wakes: *outcome.wakes(),
                }
            } else {
                ReceiveResult::WouldBlock {
                    wakes: *outcome.wakes(),
                }
            }
        }
    }

    /// In-place mechanical tail for an exact bounded Receive. The prepared proof and final
    /// ReceiveResult both stay in caller-provided storage; only compact field projections are
    /// copied through this layer.
    pub(crate) unsafe fn commit_bounded_receive_in_place<
        O: ObjectAccess,
        const HANDLES: usize,
        const PREFIX: usize,
        const EVENTS: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        prepared: *mut PreparedBoundedReceive<PREFIX, EVENTS, THREADS>,
        output: *mut BoundedReceiveCommitOutcome<THREADS>,
    ) {
        self.commit_bounded_receive_mode_in_place(provider_table, external_objects, prepared, output, None);
    }

    pub(crate) unsafe fn commit_ordinary_start_permit_bounded_receive_in_place<
        O: ObjectAccess,
        const HANDLES: usize,
        const PREFIX: usize,
        const EVENTS: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        receipts: &[Option<OrdinaryStartPermitRequestTerminal>],
        prepared: *mut PreparedBoundedReceive<PREFIX, EVENTS, THREADS>,
        output: *mut BoundedReceiveCommitOutcome<THREADS>,
    ) {
        self.commit_bounded_receive_mode_in_place(provider_table, external_objects, prepared, output, Some(receipts));
    }

    unsafe fn commit_bounded_receive_mode_in_place<
        O: ObjectAccess,
        const HANDLES: usize,
        const PREFIX: usize,
        const EVENTS: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        prepared: *mut PreparedBoundedReceive<PREFIX, EVENTS, THREADS>,
        output: *mut BoundedReceiveCommitOutcome<THREADS>,
        receipts: Option<&[Option<OrdinaryStartPermitRequestTerminal>]>,
    ) {
        let prepared = &mut *prepared;
        assert!(
            prepared.bulk_terminal.is_none(),
            "bulk terminal requires lifecycle mapping cleanup before IPC publication"
        );
        self.revalidate_bounded_receive_mode(provider_table, external_objects, prepared, receipts)
            .expect("prepared Receive must remain exact before publication");

        let expected_wakes = *prepared.readiness.wakes();
        self.waits
            .commit_publish_readiness_batch_in_place(&mut prepared.readiness);
        let wakes = expected_wakes;
        assert_eq!(wakes, expected_wakes);
        for (terminal, release) in prepared.terminals[..prepared.terminal_count]
            .iter_mut()
            .zip(prepared.request_releases[..prepared.terminal_count].iter_mut())
        {
            let terminal = terminal.as_mut().expect("prepared terminal prefix is occupied");
            if let Some(release) = release.take() {
                let mut objects = IpcObjectRouter { endpoints: self.endpoints, invocations: self.invocations,
                    replies: self.replies, waits: self.waits, external: external_objects };
                commit_release_request_attachments(provider_table, release, &mut objects);
            } else {
                // The pre-joint typed fence proved an exact same-index opaque receipt.
                assert!(receipts.is_some());
            }
            let destroy_slot = InvocationAuthority::new(self.invocations, self.waits)
                .commit_terminal_state_after_joint_readiness_in_place(terminal);
            if let Some(slot) = destroy_slot {
                InvocationAuthority::new(self.invocations, self.waits)
                    .destroy_zero_ref_expect_empty(slot);
            }
        }

        let delivered = prepared.delivery.is_some();
        if let Some(delivery) = prepared.delivery.as_mut() {
            let binding = delivery.binding().expect("preflighted local Receive binding");
            let context = delivery.context();
            let invocation = delivery.object();
            // The pre-joint fence rechecked both capacities, every ReplyArena type/nonzero input,
            // and the exact HandleTable snapshot. HandleTable<N>::new bounds N to RawHandle's slot
            // field and retired generations never become vacant, so its first fixed vacancy is
            // encodable. These commits therefore only consume their already-proved vacancies.
            let reply = self
                .replies
                .create(invocation, binding, prepared.reply_revocation)
                .expect("prepared Receive fixed one Reply arena slot");
            let reply_rights = if binding.caller.is_some()
                && context.delegation.depth < context.delegation_limit {
                Rights::from_bits(REPLY_USE.bits() | REPLY_DELEGATE.bits())
            } else {
                REPLY_USE
            };
            let reply_grant = GrantCeiling::new(
                GrantBounds::new(reply_rights, binding.deadline, 1, 0),
                prepared.reply_revocation,
            );
            let reply_handle = provider_table
                .issue(reply, reply_grant)
                .expect("prepared Receive fixed one provider handle slot");
            if delivery.request().attachment_count != 0 {
                if delivery.bulk_terminal_disposition() == BulkTerminalDisposition::ConsumeOnAnyTerminal {
                    crate::capability::confine_consumed_buffer_request(provider_table, invocation,
                        prepared.bulk_buffer.expect("consuming Receive has one real bulk Buffer"));
                }
                let mut handles = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
                let count =
                    commit_request_attachment_delivery(provider_table, invocation, &mut handles)
                        .expect("revalidated request reservation must publish without failure");
                assert_eq!(count, delivery.request().attachment_count as usize);
                assert_eq!(handles, prepared.attachments);
            }
            InvocationAuthority::new(self.invocations, self.waits)
                .commit_mark_received_in_place(delivery, prepared.now);

            core::ptr::write(
                output,
                BoundedReceiveCommitOutcome {
                    delivered: true,
                    reply: reply_handle,
                    envelope_bytes: prepared.envelope_bytes,
                    wakes,
                },
            );
        }

        EndpointAuthority::new(self.endpoints, self.waits)
            .commit_receive_prefix_after_readiness_in_place(&prepared.endpoint);
        for invocation in prepared.cleanup[..prepared.cleanup_count]
            .iter()
            .copied()
            .flatten()
        {
            InvocationAuthority::new(self.invocations, self.waits).release(invocation);
        }

        if !delivered {
            core::ptr::write(
                output,
                BoundedReceiveCommitOutcome {
                    delivered: false,
                    reply: RawHandle::INVALID,
                    envelope_bytes: 0,
                    wakes,
                },
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn receive_with_sink<O: ObjectAccess, const HANDLES: usize>(
        &mut self,
        provider_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        endpoint_handle: RawHandle,
        provider: ObjectRef,
        now: Deadline,
        reply_revocation: RevocationStamp,
        sink: &mut dyn ReceiveEnvelopeSink,
    ) -> Result<ReceiveResult<THREADS>, KernelStatus> {
        validate_process(provider)?;
        let endpoint_capability =
            *provider_table.resolve(endpoint_handle, HandleType::Endpoint, ENDPOINT_RECEIVE)?;
        let endpoint_revocation = self
            .endpoints
            .current_revocation(endpoint_capability.object)?;
        endpoint_capability
            .grant
            .permits(ENDPOINT_RECEIVE, now, 1, endpoint_revocation)
            .map_err(map_grant_use_error)?;
        let route =
            EndpointAuthority::new(self.endpoints, self.waits).route(endpoint_capability.object)?;
        if route.provider != provider {
            return Err(KernelStatus::OperationDenied);
        }

        let mut wakes = WakeBatch::new();
        let mut cleaned = false;
        loop {
            let invocation = match EndpointAuthority::new(self.endpoints, self.waits)
                .preflight_receive(endpoint_capability.object, provider, route.endpoint_epoch)
            {
                Ok(invocation) => invocation,
                Err(KernelStatus::WouldBlock) => return Ok(ReceiveResult::WouldBlock { wakes }),
                Err(error) if cleaned => {
                    return Ok(ReceiveResult::Failed {
                        status: error,
                        wakes,
                    })
                }
                Err(error) => return Err(error),
            };
            let bulk = external_objects.ipc_bulk_buffer_for_invocation(invocation)?;
            let terminal = if bulk.is_some() {
                match InvocationAuthority::new(self.invocations, self.waits)
                    .prepare_expire_if_due(invocation, now)
                {
                    Ok(_) => return Err(KernelStatus::UnsupportedOperation),
                    Err(KernelStatus::WouldBlock) => false,
                    Err(KernelStatus::AlreadyCompleted) => return Err(KernelStatus::WrongState),
                    Err(error) => return Err(error),
                }
            } else {
                match InvocationAuthority::new(self.invocations, self.waits)
                    .expire_if_due(invocation, now)
                {
                    Ok(expired_wakes) => {
                        wakes.extend(expired_wakes);
                        true
                    }
                    Err(KernelStatus::WouldBlock) => false,
                    Err(KernelStatus::AlreadyCompleted) => true,
                    Err(error) if cleaned => {
                        return Ok(ReceiveResult::Failed {
                            status: error,
                            wakes,
                        })
                    }
                    Err(error) => return Err(error),
                }
            };
            if terminal {
                let request =
                    InvocationAuthority::new(self.invocations, self.waits).request(invocation)?;
                let removed = EndpointAuthority::new(self.endpoints, self.waits).receive(
                    endpoint_capability.object,
                    provider,
                    route.endpoint_epoch,
                )?;
                debug_assert_eq!(removed.invocation, invocation);
                wakes.extend(removed.wakes);
                if request.attachment_count != 0 {
                    let mut objects = IpcObjectRouter {
                        endpoints: self.endpoints,
                        invocations: self.invocations,
                        replies: self.replies,
                        waits: self.waits,
                        external: external_objects,
                    };
                    release_request_attachments(provider_table, invocation, &mut objects)
                        .expect("terminal queued invocation must release request attachments");
                }
                InvocationAuthority::new(self.invocations, self.waits).release(invocation);
                cleaned = true;
                continue;
            }
            let expects_reply = match InvocationAuthority::new(self.invocations, self.waits)
                .expects_reply(invocation)
            {
                Ok(expects_reply) => expects_reply,
                Err(error) if cleaned => {
                    return Ok(ReceiveResult::Failed {
                        status: error,
                        wakes,
                    })
                }
                Err(error) => return Err(error),
            };
            if expects_reply {
                if provider_table.available() == 0 {
                    return if cleaned {
                        Ok(ReceiveResult::Failed {
                            status: KernelStatus::HandleTableFull,
                            wakes,
                        })
                    } else {
                        Err(KernelStatus::HandleTableFull)
                    };
                }
                if !self.replies.has_capacity() {
                    return if cleaned {
                        Ok(ReceiveResult::Failed {
                            status: KernelStatus::ResourceExhausted,
                            wakes,
                        })
                    } else {
                        Err(KernelStatus::ResourceExhausted)
                    };
                }
            }
            let (binding, request, context) = {
                let invocation_authority = InvocationAuthority::new(self.invocations, self.waits);
                (
                    invocation_authority.reply_binding(invocation)?,
                    invocation_authority.request(invocation)?,
                    invocation_authority.call_context(invocation)?,
                )
            };
            let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
            let mut attachment_count = 0;
            if request.attachment_count != 0 {
                let delivery_error = {
                    let objects = IpcObjectRouter {
                        endpoints: self.endpoints,
                        invocations: self.invocations,
                        replies: self.replies,
                        waits: self.waits,
                        external: external_objects,
                    };
                    match preview_request_attachment_delivery(
                        provider_table,
                        invocation,
                        &mut attachments,
                        &objects,
                        now,
                    ) {
                        Ok(count) => {
                            attachment_count = count as u8;
                            None
                        }
                        Err(error) => Some(error),
                    }
                };
                if let Some(error) = delivery_error {
                    if bulk.is_some() {
                        // The typed terminal gate must return mappings before it may publish this
                        // transport failure. Keep FIFO, Invocation and BorrowScope untouched.
                        return Err(KernelStatus::UnsupportedOperation);
                    }
                    wakes.extend(
                        InvocationAuthority::new(self.invocations, self.waits)
                            .fail_transport(invocation, error, now)
                            .expect("Pending delivery rejection must win one terminal"),
                    );
                    let removed = EndpointAuthority::new(self.endpoints, self.waits)
                        .receive(endpoint_capability.object, provider, route.endpoint_epoch)
                        .expect("preflighted queue head must remain removable under IPC gate");
                    debug_assert_eq!(removed.invocation, invocation);
                    wakes.extend(removed.wakes);
                    let mut objects = IpcObjectRouter {
                        endpoints: self.endpoints,
                        invocations: self.invocations,
                        replies: self.replies,
                        waits: self.waits,
                        external: external_objects,
                    };
                    release_request_attachments(provider_table, invocation, &mut objects)
                        .expect("rejected delivery must release all request attachments");
                    InvocationAuthority::new(self.invocations, self.waits).release(invocation);
                    cleaned = true;
                    continue;
                }
            }
            let envelope = match prepare_received_invocation_envelope(
                expects_reply,
                binding.call,
                binding.caller,
                endpoint_capability.object,
                route.endpoint_epoch,
                context,
                request,
                attachment_count,
                attachments,
            ) {
                Ok(envelope) => envelope,
                Err(error) if cleaned => {
                    return Ok(ReceiveResult::Failed {
                        status: error,
                        wakes,
                    })
                }
                Err(error) => return Err(error),
            };
            let mut encoded = [0u8; shared::kernel_abi::RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES];
            let envelope_bytes = match envelope.encode(&mut encoded) {
                Ok(bytes) => bytes,
                Err(error) if cleaned => {
                    return Ok(ReceiveResult::Failed {
                        status: error,
                        wakes,
                    })
                }
                Err(error) => return Err(error),
            };
            if let Err(error) = sink.prepare(&encoded[..envelope_bytes]) {
                return if cleaned {
                    Ok(ReceiveResult::Failed {
                        status: error,
                        wakes,
                    })
                } else {
                    Err(error)
                };
            }
            let reply = if expects_reply {
                Some(self.replies.create(invocation, binding, reply_revocation)?)
            } else {
                None
            };
            let received = match EndpointAuthority::new(self.endpoints, self.waits).receive(
                endpoint_capability.object,
                provider,
                route.endpoint_epoch,
            ) {
                Ok(received) => received,
                Err(error) => {
                    if let Some(reply) = reply {
                        let held = self
                            .replies
                            .release(reply)
                            .expect("new Reply object must rollback");
                        debug_assert_eq!(held, Some(invocation));
                    }
                    return Err(error);
                }
            };
            debug_assert_eq!(received.invocation, invocation);
            wakes.extend(received.wakes);
            if request.attachment_count != 0 {
                if InvocationAuthority::new(self.invocations, self.waits)
                    .bulk_terminal_disposition(invocation)? == BulkTerminalDisposition::ConsumeOnAnyTerminal {
                    crate::capability::confine_consumed_buffer_request(provider_table, invocation,
                        bulk.expect("consuming Receive has one real bulk Buffer"));
                }
                let preview = attachments;
                let committed = commit_request_attachment_delivery(
                    provider_table,
                    invocation,
                    &mut attachments,
                )
                .expect("preflighted attachment delivery must commit without failure")
                    as u8;
                debug_assert_eq!(committed, attachment_count);
                debug_assert_eq!(attachments, preview);
            }
            debug_assert_eq!(attachment_count, request.attachment_count);
            InvocationAuthority::new(self.invocations, self.waits)
                .mark_received(invocation, now)
                .expect("exact Receive must mark its dispatched audit capsule once");
            let reply_handle = if let Some(reply) = reply {
                let reply_rights = if binding.caller.is_some()
                    && context.delegation.depth < context.delegation_limit {
                    Rights::from_bits(REPLY_USE.bits() | REPLY_DELEGATE.bits())
                } else {
                    REPLY_USE
                };
                let reply_grant = GrantCeiling::new(
                    GrantBounds::new(reply_rights, binding.deadline, 1, 0),
                    reply_revocation,
                );
                provider_table
                    .issue(reply, reply_grant)
                    .expect("preflighted provider handle slot must publish")
            } else {
                wakes.extend(
                    InvocationAuthority::new(self.invocations, self.waits)
                        .complete_one_way(invocation, now)
                        .expect("Pending one-way delivery must win one terminal"),
                );
                if request.attachment_count != 0 {
                    let mut objects = IpcObjectRouter {
                        endpoints: self.endpoints,
                        invocations: self.invocations,
                        replies: self.replies,
                        waits: self.waits,
                        external: external_objects,
                    };
                    release_request_attachments(provider_table, invocation, &mut objects)
                        .expect("one-way delivery must release the request BorrowScope");
                }
                InvocationAuthority::new(self.invocations, self.waits).release(invocation);
                RawHandle::INVALID
            };
            sink.publish(shared::kernel_abi::RECEIVED_INVOCATION_ENVELOPE_REVISION.to_le_bytes());
            return Ok(ReceiveResult::Delivered {
                reply: reply_handle,
                envelope_bytes,
                call: binding.call,
                caller: binding.caller,
                endpoint: endpoint_capability.object,
                endpoint_epoch: route.endpoint_epoch,
                context,
                request,
                attachment_count,
                attachments,
                wakes,
            });
        }
    }

    /// object-level one-shot reply。exact authorized attempt 无论成为 terminal 还是观察
    /// AlreadyCompleted，都会消费当前 raw ReplyHandle；伪造 provider 在任何 effect 前
    /// 失败并保留 handle。
    pub fn reply<O: ObjectAccess, const PROVIDER_HANDLES: usize, const CALLER_HANDLES: usize>(
        &mut self,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        external_objects: &mut O,
        reply_handle: RawHandle,
        reply_request: ReplyRequest,
    ) -> Result<ReplyCommit<THREADS>, KernelStatus> {
        let mut prepared = self.prepare_reply_attempt(
            provider_table,
            caller_table,
            external_objects,
            reply_handle,
            reply_request,
        )?;
        match external_objects.ipc_bulk_buffer_for_invocation(prepared.invocation()) {
            Ok(None) => {}
            Ok(Some(_)) => {
                self.abort_reply_attempt(provider_table, caller_table, external_objects, prepared);
                return Err(KernelStatus::UnsupportedOperation);
            }
            Err(error) => {
                self.abort_reply_attempt(provider_table, caller_table, external_objects, prepared);
                return Err(error);
            }
        }
        self.commit_reply_preterminal(
            provider_table,
            caller_table,
            external_objects,
            &mut prepared,
        );
        Ok(self.commit_reply_terminal(provider_table, caller_table, external_objects, prepared))
    }

    /// Effect-free terminal preflight for one authenticated Reply attempt. Result attachment
    /// reservations are invisible and explicitly abortable; the Invocation and WaitCore remain
    /// untouched until the final commit half.
    pub(crate) fn prepare_reply_attempt<
        O: ObjectAccess,
        const PROVIDER_HANDLES: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        external_objects: &mut O,
        reply_handle: RawHandle,
        reply_request: ReplyRequest,
    ) -> Result<PreparedReplyAttempt<THREADS>, KernelStatus> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            self.prepare_reply_attempt_into(
                provider_table,
                caller_table,
                external_objects,
                reply_handle,
                reply_request,
                output.as_mut_ptr(),
            )?;
            Ok(output.assume_init())
        }
    }

    /// Descriptor parse plus invisible result reservation. Keep this off the
    /// terminal-preflight frame: retain rollback may `release` → `destroy_source`.
    #[inline(never)]
    fn prepare_reply_stage_result_attachments<
        O: ObjectAccess,
        const PROVIDER_HANDLES: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        external_objects: &mut O,
        reply_handle: RawHandle,
        reply_request: ReplyRequest,
        invocation: ObjectRef,
    ) -> Result<usize, KernelStatus> {
        let parsed = if reply_request.descriptor == RawHandle::INVALID {
            if reply_request.attachment_count != 0 {
                return Err(KernelStatus::InvalidDescriptor);
            }
            None
        } else {
            if reply_request.attachment_count == 0 {
                return Err(KernelStatus::InvalidDescriptor);
            }
            let objects = IpcObjectRouter {
                endpoints: self.endpoints,
                invocations: self.invocations,
                replies: self.replies,
                waits: self.waits,
                external: external_objects,
            };
            let parsed = read_invocation_descriptor(
                provider_table,
                &objects,
                reply_request.descriptor,
                reply_request.attachment_count,
                reply_request.now,
            )?;
            if !parsed.words().is_empty()
                || parsed.attachments().is_empty()
                || parsed.delegation_parent().is_some()
                || parsed.own_guard().is_some()
                || parsed
                    .attachments()
                    .iter()
                    .any(|attachment| attachment.source == reply_handle)
            {
                return Err(KernelStatus::InvalidDescriptor);
            }
            Some(parsed)
        };
        let result_attachments = parsed.as_ref().map_or(&[][..], |value| value.attachments());
        self.preflight_namespace_reply_result(provider_table, external_objects, invocation, reply_request, result_attachments)?;
        self.preflight_pm_completion_reply_result(provider_table, external_objects, invocation, reply_request, result_attachments)?;
        preflight_direct_generic_transfer_requests(
            provider_table,
            result_attachments,
            external_objects,
        )?;
        if result_attachments.is_empty() {
            return Ok(0);
        }
        let mut objects = IpcObjectRouter {
            endpoints: self.endpoints,
            invocations: self.invocations,
            replies: self.replies,
            waits: self.waits,
            external: external_objects,
        };
        prepare_result_attachments(
            provider_table,
            caller_table,
            result_attachments,
            invocation,
            &mut objects,
            reply_request.now,
        )?;
        Ok(result_attachments.len())
    }

    /// Unpublished result teardown. Sibling of live terminal preflight so
    /// `release` → `destroy_source` is not nested under that frame.
    #[inline(never)]
    fn abort_reply_unpublished_result_attachments<
        O: ObjectAccess,
        const PROVIDER_HANDLES: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        external_objects: &mut O,
        invocation: ObjectRef,
    ) {
        let mut objects = IpcObjectRouter {
            endpoints: self.endpoints,
            invocations: self.invocations,
            replies: self.replies,
            waits: self.waits,
            external: external_objects,
        };
        abort_result_attachments(provider_table, caller_table, invocation, &mut objects)
            .expect("failed Reply prepare must restore unpublished result staging");
    }

    /// Terminal/readiness/publish preflight only. Does not abort result staging.
    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    unsafe fn prepare_reply_terminal_into<
        const PROVIDER_HANDLES: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        reply_handle: RawHandle,
        capability: Capability,
        reply_revocation: RevocationStamp,
        invocation: ObjectRef,
        authority: ReplyAuthority,
        reply_request: ReplyRequest,
        request_attachment_count: u8,
        staged: usize,
        output: *mut PreparedReplyAttempt<THREADS>,
    ) -> Result<usize, KernelStatus> {
        let terminal = match InvocationAuthority::new(self.invocations, self.waits).prepare_reply(
            invocation,
            authority,
            reply_request.now,
            reply_request.provider_status,
            reply_request.inline,
            staged as u8,
        ) {
            Ok(terminal) => Some(terminal),
            Err(KernelStatus::AlreadyCompleted) => None,
            Err(error) => return Err(error),
        };
        let invocation_status = terminal
            .as_ref()
            .map_or(KernelStatus::AlreadyCompleted, |prepared| {
                prepared.result().transport
            });
        let terminal_readiness = match terminal.as_ref() {
            Some(terminal) => Some(
                InvocationAuthority::new(self.invocations, self.waits)
                    .preflight_terminal_readiness(terminal)?,
            ),
            None => None,
        };
        let result_publish_count = if invocation_status == KernelStatus::Success && staged != 0 {
            preflight_publish_result_attachments(provider_table, caller_table, invocation)?
        } else {
            0
        };
        let request_release = if terminal.is_some() && request_attachment_count != 0 {
            Some(preflight_release_request_attachments(
                provider_table,
                invocation,
            )?)
        } else {
            None
        };
        core::ptr::addr_of_mut!((*output).reply_handle).write(reply_handle);
        core::ptr::addr_of_mut!((*output).reply_capability).write(capability);
        core::ptr::addr_of_mut!((*output).reply_object).write(capability.object);
        core::ptr::addr_of_mut!((*output).reply_revocation).write(reply_revocation);
        core::ptr::addr_of_mut!((*output).provider).write(reply_request.provider);
        core::ptr::addr_of_mut!((*output).invocation).write(invocation);
        core::ptr::addr_of_mut!((*output).now).write(reply_request.now);
        core::ptr::addr_of_mut!((*output).invocation_status).write(invocation_status);
        core::ptr::addr_of_mut!((*output).terminal).write(terminal);
        core::ptr::addr_of_mut!((*output).terminal_readiness).write(terminal_readiness);
        core::ptr::addr_of_mut!((*output).request_release).write(request_release);
        core::ptr::addr_of_mut!((*output).result_publish_count).write(result_publish_count);
        core::ptr::addr_of_mut!((*output).preterminal_committed).write(false);
        Ok(result_publish_count)
    }

    pub(crate) unsafe fn prepare_reply_attempt_into<
        O: ObjectAccess,
        const PROVIDER_HANDLES: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        external_objects: &mut O,
        reply_handle: RawHandle,
        reply_request: ReplyRequest,
        output: *mut PreparedReplyAttempt<THREADS>,
    ) -> Result<(), KernelStatus> {
        validate_process(reply_request.provider)?;
        let capability = *provider_table.resolve(reply_handle, HandleType::Reply, REPLY_USE)?;
        let reply_revocation = self.replies.current_revocation(capability.object)?;
        capability
            .grant
            .permits(REPLY_USE, reply_request.now, 1, reply_revocation)
            .map_err(map_grant_use_error)?;
        let (invocation, binding) = self
            .replies
            .binding_for_use(capability.object, reply_request.provider)?;
        EndpointAuthority::new(self.endpoints, self.waits).validate_reply_authority(
            binding.authority.endpoint,
            reply_request.provider,
            binding.authority.endpoint_epoch,
        )?;
        let request_attachment_count = InvocationAuthority::new(self.invocations, self.waits)
            .request(invocation)?
            .attachment_count;

        let staged = self.prepare_reply_stage_result_attachments(
            provider_table,
            caller_table,
            external_objects,
            reply_handle,
            reply_request,
            invocation,
        )?;
        match self.prepare_reply_terminal_into(
            provider_table,
            caller_table,
            reply_handle,
            capability,
            reply_revocation,
            invocation,
            binding.authority,
            reply_request,
            request_attachment_count,
            staged,
            output,
        ) {
            Ok(result_publish_count) => {
                if staged != 0 && result_publish_count == 0 {
                    self.abort_reply_unpublished_result_attachments(
                        provider_table,
                        caller_table,
                        external_objects,
                        invocation,
                    );
                }
                core::ptr::addr_of_mut!((*output).provider_table_snapshot)
                    .write(provider_table.snapshot_id());
                core::ptr::addr_of_mut!((*output).caller_table_snapshot)
                    .write(caller_table.snapshot_id());
                Ok(())
            }
            Err(error) => {
                if staged != 0 {
                    self.abort_reply_unpublished_result_attachments(
                        provider_table,
                        caller_table,
                        external_objects,
                        invocation,
                    );
                }
                Err(error)
            }
        }
    }

    pub(crate) fn revalidate_reply_attempt<
        const PROVIDER_HANDLES: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        caller_table: &HandleTable<CALLER_HANDLES>,
        prepared: &PreparedReplyAttempt<THREADS>,
    ) -> Result<(), KernelStatus> {
        if provider_table.snapshot_id() != prepared.provider_table_snapshot
            || caller_table.snapshot_id() != prepared.caller_table_snapshot
        {
            return Err(KernelStatus::StalePermit);
        }

        let capability =
            *provider_table.resolve(prepared.reply_handle, HandleType::Reply, REPLY_USE)?;
        if capability != prepared.reply_capability || capability.object != prepared.reply_object {
            return Err(KernelStatus::StalePermit);
        }
        let current = self.replies.current_revocation(capability.object)?;
        if current != prepared.reply_revocation {
            return Err(KernelStatus::StalePermit);
        }
        capability
            .grant
            .permits(REPLY_USE, prepared.now, 1, current)
            .map_err(map_grant_use_error)?;

        let (invocation, binding) = self
            .replies
            .binding_for_use(capability.object, prepared.provider)?;
        if invocation != prepared.invocation {
            return Err(KernelStatus::StalePermit);
        }
        EndpointAuthority::new(self.endpoints, self.waits).validate_reply_authority(
            binding.authority.endpoint,
            prepared.provider,
            binding.authority.endpoint_epoch,
        )?;

        match (&prepared.terminal, &prepared.terminal_readiness) {
            (Some(terminal), Some(readiness)) => {
                let revalidated = InvocationAuthority::new(self.invocations, self.waits)
                    .preflight_terminal_readiness(terminal)?;
                if revalidated.invocation() != readiness.invocation()
                    || revalidated.wait_source() != readiness.wait_source()
                    || !readiness_preview_matches(
                        readiness.wait_preview(),
                        revalidated.wait_preview(),
                    )
                {
                    return Err(KernelStatus::StalePermit);
                }
            }
            (None, None) => {
                if prepared.invocation_status != KernelStatus::AlreadyCompleted
                    || InvocationAuthority::new(self.invocations, self.waits)
                        .is_pending(prepared.invocation)?
                {
                    return Err(KernelStatus::StalePermit);
                }
            }
            _ => return Err(KernelStatus::StalePermit),
        }

        if prepared.terminal.as_ref().is_some_and(|terminal| terminal.result().transport == KernelStatus::Success
            && terminal.result().provider_status == shared::namespace::NamespaceStatus::Ok as u32)
            && InvocationAuthority::new(self.invocations, self.waits).audit_binding(prepared.invocation)?.interface_id
                == shared::namespace::INTERFACE_ID
        {
            let (_, raw, rights) = crate::capability::borrowed_namespace_request_attachment(provider_table, prepared.invocation)?;
            if rights != Rights::NONE { return Err(KernelStatus::StalePermit); }
            let call = InvocationAuthority::new(self.invocations, self.waits).call_id(prepared.invocation)?;
            self.namespace_borrow_binding(provider_table, prepared.provider, raw, call, prepared.now)?;
        }

        if prepared.result_publish_count != 0
            && preflight_publish_result_attachments(
                provider_table,
                caller_table,
                prepared.invocation,
            )? != prepared.result_publish_count
        {
            return Err(KernelStatus::StalePermit);
        }

        Ok(())
    }

    pub(crate) fn abort_reply_attempt<
        O: ObjectAccess,
        const PROVIDER_HANDLES: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        external_objects: &mut O,
        prepared: PreparedReplyAttempt<THREADS>,
    ) {
        let mut prepared = prepared;
        unsafe {
            self.abort_reply_attempt_in_place(
                provider_table,
                caller_table,
                external_objects,
                core::ptr::addr_of_mut!(prepared),
            )
        };
    }

    pub(crate) unsafe fn abort_reply_attempt_in_place<
        O: ObjectAccess,
        const PROVIDER_HANDLES: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        external_objects: &mut O,
        prepared: *mut PreparedReplyAttempt<THREADS>,
    ) {
        let prepared = unsafe { &mut *prepared };
        assert!(!prepared.preterminal_committed);
        if prepared.result_publish_count != 0 {
            let mut objects = IpcObjectRouter {
                endpoints: self.endpoints,
                invocations: self.invocations,
                replies: self.replies,
                waits: self.waits,
                external: external_objects,
            };
            abort_result_attachments(
                provider_table,
                caller_table,
                prepared.invocation,
                &mut objects,
            )
            .expect("prepared Reply abort must restore invisible result staging");
        }
    }

    /// Commit capability effects that must precede terminal readiness. A bulk MM outer gate calls
    /// this only after provider unmap/owner restore, then closes the Buffer custody journal before
    /// invoking `commit_reply_terminal`.
    pub(crate) fn commit_reply_preterminal<
        O: ObjectAccess,
        const PROVIDER_HANDLES: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        external_objects: &mut O,
        prepared: &mut PreparedReplyAttempt<THREADS>,
    ) {
        assert!(!prepared.preterminal_committed);
        if prepared.result_publish_count != 0 {
            let published = commit_publish_result_attachments_receipt(
                provider_table, caller_table, prepared.invocation, prepared.result_publish_count,
            );
            external_objects.commit_result_attachment_publication(published);
        }
        if let Some(release) = prepared.request_release.take() {
            debug_assert_eq!(release.invocation(), prepared.invocation);
            let mut objects = IpcObjectRouter {
                endpoints: self.endpoints,
                invocations: self.invocations,
                replies: self.replies,
                waits: self.waits,
                external: external_objects,
            };
            commit_release_request_attachments(provider_table, release, &mut objects);
        }
        prepared.preterminal_committed = true;
    }

    pub(crate) fn commit_reply_terminal<
        O: ObjectAccess,
        const PROVIDER_HANDLES: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        external_objects: &mut O,
        prepared: PreparedReplyAttempt<THREADS>,
    ) -> ReplyCommit<THREADS> {
        let mut prepared = prepared;
        let mut output = MaybeUninit::uninit();
        unsafe {
            self.commit_reply_terminal_in_place(
                provider_table,
                caller_table,
                external_objects,
                core::ptr::addr_of_mut!(prepared),
                output.as_mut_ptr(),
            );
            output.assume_init()
        }
    }

    pub(crate) unsafe fn commit_reply_terminal_in_place<
        O: ObjectAccess,
        const PROVIDER_HANDLES: usize,
        const CALLER_HANDLES: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        caller_table: &mut HandleTable<CALLER_HANDLES>,
        external_objects: &mut O,
        prepared: *mut PreparedReplyAttempt<THREADS>,
        output: *mut ReplyCommit<THREADS>,
    ) {
        let prepared = unsafe { &mut *prepared };
        assert!(prepared.preterminal_committed);
        let reply_capability = *provider_table
            .resolve(prepared.reply_handle, HandleType::Reply, REPLY_USE)
            .expect("Reply handle must remain exact until terminal commit");
        assert_eq!(reply_capability.object, prepared.reply_object);
        let (bound_invocation, _) = self
            .replies
            .binding_for_use(prepared.reply_object, prepared.provider)
            .expect("Reply object must remain available until terminal commit");
        assert_eq!(bound_invocation, prepared.invocation);
        let result_published = prepared.result_publish_count != 0;
        let wakes = match (prepared.terminal.take(), prepared.terminal_readiness.take()) {
            (Some(terminal), Some(readiness)) => {
                let (wakes, destroy_slot) = InvocationAuthority::new(self.invocations, self.waits)
                    .commit_terminal_with_readiness_keep_source(terminal, readiness);
                if let Some(slot) = destroy_slot {
                    InvocationAuthority::new(self.invocations, self.waits)
                        .destroy_zero_ref_expect_empty(slot);
                }
                wakes
            }
            (None, None) => WakeBatch::new(),
            _ => unreachable!("Reply terminal and readiness proofs must be paired"),
        };
        if result_published && caller_table.object_handle_count(prepared.invocation) == 0 {
            let mut objects = IpcObjectRouter {
                endpoints: self.endpoints,
                invocations: self.invocations,
                replies: self.replies,
                waits: self.waits,
                external: external_objects,
            };
            let released =
                release_result_attachments(caller_table, prepared.invocation, &mut objects)
                    .expect("unobserved successful result must release its reservations");
            debug_assert_eq!(released, prepared.result_publish_count);
            InvocationAuthority::new(self.invocations, self.waits)
                .commit_result_taken(prepared.invocation)
                .expect("unobserved terminal result must be abandonable once");
        }

        let held = self
            .replies
            .commit_consumed(prepared.reply_object)
            .expect("Reply preflight fixed the available one-shot object");
        debug_assert_eq!(held, prepared.invocation);
        InvocationAuthority::new(self.invocations, self.waits).release(held);
        provider_table
            .close(prepared.reply_handle, self)
            .expect("resolved ReplyHandle must close after one-shot consumption");
        core::ptr::addr_of_mut!((*output).invocation_status).write(prepared.invocation_status);
        core::ptr::addr_of_mut!((*output).wakes).write(wakes);
    }

    /// Complete an attachment-free peer call without inventing a local caller HandleTable.
    /// The destination retains its Invocation for the protected terminal transport after the
    /// one-shot provider ReplyHandle is consumed.
    pub(crate) fn prepare_peer_reply_without_attachments<const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        reply_handle: RawHandle,
        reply_request: ReplyRequest,
    ) -> Result<PreparedPeerReply<THREADS>, KernelStatus> {
        self.prepare_peer_reply_inner(provider_table, reply_handle, reply_request, None)
    }

    /// Prepare the sole Package AcquireSource success Move through the existing peer terminal.
    /// The typed outer gate owns Source use/revocation and the actual Move commit; this IPC
    /// preview only binds the exact provider-table capability and terminal attachment count.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn prepare_peer_source_reply<const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        reply_handle: RawHandle,
        reply_request: ReplyRequest,
        source_handle: RawHandle,
        expected_capability: Capability,
    ) -> Result<PreparedPeerReply<THREADS>, KernelStatus> {
        self.prepare_peer_reply_inner(
            provider_table,
            reply_handle,
            reply_request,
            Some((source_handle, expected_capability)),
        )
    }

    fn prepare_peer_reply_inner<const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        reply_handle: RawHandle,
        reply_request: ReplyRequest,
        source_move: Option<(RawHandle, Capability)>,
    ) -> Result<PreparedPeerReply<THREADS>, KernelStatus> {
        validate_process(reply_request.provider)?;
        match source_move {
            None if reply_request.attachment_count != 0 || reply_request.descriptor != RawHandle::INVALID => {
                return Err(KernelStatus::UnsupportedOperation);
            }
            Some((source_handle, expected)) => {
                if reply_request.provider_status != 0
                    || reply_request.attachment_count != 1
                    || reply_request.descriptor.decode().is_none_or(|parts| parts.kind != HandleType::Buffer)
                    || source_handle.decode().is_none_or(|parts| parts.kind != HandleType::Source)
                    || expected.object.kind != HandleType::Source
                    || expected.is_borrowed()
                    || expected.is_coordinator_pinned()
                {
                    return Err(KernelStatus::InvalidDescriptor);
                }
                let actual = provider_table.resolve(source_handle, HandleType::Source, Rights::NONE)?;
                if *actual != expected {
                    return Err(KernelStatus::StalePermit);
                }
                actual.grant.permits(Rights::NONE, reply_request.now, 1, actual.grant.revocation)
                    .map_err(map_grant_use_error)?;
            }
            None => {}
        }
        let capability = *provider_table.resolve(reply_handle, HandleType::Reply, REPLY_USE)?;
        let revocation = self.replies.current_revocation(capability.object)?;
        capability.grant.permits(REPLY_USE, reply_request.now, 1, revocation)
            .map_err(map_grant_use_error)?;
        let (invocation, binding) = self.replies.binding_for_use(capability.object, reply_request.provider)?;
        if binding.caller.is_some() {
            return Err(KernelStatus::OperationDenied);
        }
        let request = InvocationAuthority::new(self.invocations, self.waits).request(invocation)?;
        if source_move.is_some() {
            let acquire = request.expected_interface_revision == shared::package_catalog_service::INTERFACE_REVISION
                && request.operation == shared::package_catalog_service::ACQUIRE_SOURCE
                && request.inline_count == 0
                && request.descriptor_word_count == 5
                && request.attachment_count == 0
                && request.is_well_formed();
            if !acquire { return Err(KernelStatus::InvalidDescriptor); }
        }
        if request.attachment_count > 1 { return Err(KernelStatus::UnsupportedOperation); }
        if source_move.is_some() && request.attachment_count != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let request_release = if request.attachment_count == 1 {
            Some(preflight_release_request_attachments(provider_table, invocation)?)
        } else { None };
        EndpointAuthority::new(self.endpoints, self.waits).validate_reply_authority(
            binding.authority.endpoint, reply_request.provider, binding.authority.endpoint_epoch,
        )?;
        let terminal = match InvocationAuthority::new(self.invocations, self.waits).prepare_reply(
            invocation, binding.authority, reply_request.now, reply_request.provider_status,
            reply_request.inline, u8::from(source_move.is_some()),
        ) {
            Ok(terminal) => Some(terminal),
            Err(KernelStatus::AlreadyCompleted) => None,
            Err(error) => return Err(error),
        };
        let readiness = terminal.as_ref().map(|terminal| {
            InvocationAuthority::new(self.invocations, self.waits)
                .preflight_terminal_readiness(terminal)
        }).transpose()?;
        let invocation_status = terminal.as_ref().map_or(KernelStatus::AlreadyCompleted, |terminal| {
            terminal.result().transport
        });
        #[cfg(feature = "c4-memory-import")]
        let source_move = source_move.and_then(|(handle, capability)| {
            terminal.as_ref().filter(|terminal| {
                terminal.cause() == crate::invocation::InvocationTerminalCause::ProviderReply
                    && terminal.result().transport == KernelStatus::Success
                    && terminal.result().attachment_count == 1
            }).map(|_| (handle, capability))
        });
        Ok(PreparedPeerReply {
            reply_handle,
            reply_object: capability.object,
            invocation,
            request: reply_request,
            authority: binding.authority,
            provider_table_snapshot: provider_table.snapshot_id(),
            invocation_status,
            terminal,
            readiness,
            request_release,
            #[cfg(feature = "c4-memory-import")]
            source_move,
        })
    }

    pub(crate) fn revalidate_peer_reply_without_attachments<const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        prepared: &PreparedPeerReply<THREADS>,
    ) -> Result<(), KernelStatus> {
        if provider_table.snapshot_id() != prepared.provider_table_snapshot
        {
            return Err(KernelStatus::StalePermit);
        }
        let capability = provider_table.resolve(prepared.reply_handle, HandleType::Reply, REPLY_USE)?;
        if capability.object != prepared.reply_object {
            return Err(KernelStatus::StalePermit);
        }
        let revocation = self.replies.current_revocation(prepared.reply_object)?;
        capability.grant.permits(REPLY_USE, prepared.request.now, 1, revocation)
            .map_err(map_grant_use_error)?;
        let (invocation, binding) = self.replies.binding_for_use(
            prepared.reply_object, prepared.request.provider,
        )?;
        if invocation != prepared.invocation || binding.authority != prepared.authority {
            return Err(KernelStatus::StalePermit);
        }
        #[cfg(feature = "c4-memory-import")]
        if let Some((source_handle, expected_capability)) = prepared.source_move {
            let actual = provider_table.resolve(source_handle, HandleType::Source, Rights::NONE)?;
            if *actual != expected_capability || actual.is_borrowed() || actual.is_coordinator_pinned() {
                return Err(KernelStatus::StalePermit);
            }
            actual.grant.permits(Rights::NONE, prepared.request.now, 1, actual.grant.revocation)
                .map_err(map_grant_use_error)?;
        }
        EndpointAuthority::new(self.endpoints, self.waits).validate_reply_authority(
            prepared.authority.endpoint,
            prepared.request.provider,
            prepared.authority.endpoint_epoch,
        )?;
        Ok(())
    }

    pub(crate) fn commit_peer_reply_without_attachments<O: ObjectAccess, const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        external_objects: &mut O,
        prepared: PreparedPeerReply<THREADS>,
    ) -> ReplyCommit<THREADS> {
        if let Some(release) = prepared.request_release {
            let mut objects = IpcObjectRouter {
                endpoints: self.endpoints,
                invocations: self.invocations,
                replies: self.replies,
                waits: self.waits,
                external: external_objects,
            };
            commit_release_request_attachments(provider_table, release, &mut objects);
        }
        let wakes = match (prepared.terminal, prepared.readiness) {
            (Some(terminal), Some(readiness)) => {
                let (wakes, destroy) = InvocationAuthority::new(self.invocations, self.waits)
                    .commit_terminal_with_readiness_keep_source(terminal, readiness);
                if let Some(slot) = destroy {
                    InvocationAuthority::new(self.invocations, self.waits)
                        .destroy_zero_ref_expect_empty(slot);
                }
                wakes
            }
            (None, None) => WakeBatch::new(),
            _ => unreachable!("peer Reply terminal and readiness are paired"),
        };
        let held = self.replies.commit_consumed(prepared.reply_object)
            .expect("preflighted peer Reply remains one-shot under IPC gate");
        debug_assert_eq!(held, prepared.invocation);
        InvocationAuthority::new(self.invocations, self.waits).release(held);
        provider_table.close(prepared.reply_handle, self)
            .expect("preflighted peer ReplyHandle closes after consumption");
        ReplyCommit { invocation_status: prepared.invocation_status, wakes }
    }

    pub fn cancel<O: ObjectAccess, const CALLER_HANDLES: usize, const PROVIDER_HANDLES: usize>(
        &mut self,
        caller_table: &HandleTable<CALLER_HANDLES>,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        external_objects: &mut O,
        invocation_handle: RawHandle,
        now: Deadline,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        let mut prepared =
            self.prepare_cancel_attempt(caller_table, provider_table, invocation_handle, now)?;
        if external_objects
            .ipc_bulk_buffer_for_invocation(prepared.invocation())?
            .is_some()
        {
            return Err(KernelStatus::UnsupportedOperation);
        }
        self.commit_cancel_preterminal(provider_table, external_objects, &mut prepared);
        Ok(self.commit_cancel_terminal(prepared))
    }

    pub(crate) fn prepare_cancel_attempt<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &HandleTable<CALLER_HANDLES>,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        invocation_handle: RawHandle,
        now: Deadline,
    ) -> Result<PreparedCancelAttempt<THREADS>, KernelStatus> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            self.prepare_cancel_attempt_into(
                caller_table,
                provider_table,
                invocation_handle,
                now,
                output.as_mut_ptr(),
            )?;
            Ok(output.assume_init())
        }
    }

    pub(crate) unsafe fn prepare_cancel_attempt_into<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &HandleTable<CALLER_HANDLES>,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        invocation_handle: RawHandle,
        now: Deadline,
        output: *mut PreparedCancelAttempt<THREADS>,
    ) -> Result<(), KernelStatus> {
        let capability =
            *caller_table.resolve(invocation_handle, HandleType::Invocation, INVOCATION_CANCEL)?;
        let revocation = self.invocations.current_revocation(capability.object)?;
        capability
            .grant
            .permits(INVOCATION_CANCEL, now, 1, revocation)
            .map_err(map_grant_use_error)?;
        let request =
            InvocationAuthority::new(self.invocations, self.waits).request(capability.object)?;
        let terminal = InvocationAuthority::new(self.invocations, self.waits)
            .prepare_cancel(capability.object, now)?;
        let request_release = if request.attachment_count != 0 {
            Some(preflight_release_request_attachments(
                provider_table,
                capability.object,
            )?)
        } else {
            None
        };
        core::ptr::addr_of_mut!((*output).invocation_handle).write(invocation_handle);
        core::ptr::addr_of_mut!((*output).invocation_capability).write(capability);
        core::ptr::addr_of_mut!((*output).invocation_revocation).write(revocation);
        core::ptr::addr_of_mut!((*output).caller_table_snapshot).write(caller_table.snapshot_id());
        core::ptr::addr_of_mut!((*output).provider_table_snapshot)
            .write(provider_table.snapshot_id());
        core::ptr::addr_of_mut!((*output).now).write(now);
        core::ptr::addr_of_mut!((*output).invocation).write(capability.object);
        core::ptr::addr_of_mut!((*output).terminal).write(terminal);
        InvocationAuthority::new(self.invocations, self.waits).preflight_terminal_readiness_into(
            &*core::ptr::addr_of!((*output).terminal),
            core::ptr::addr_of_mut!((*output).terminal_readiness),
        )?;
        core::ptr::addr_of_mut!((*output).request_release).write(request_release);
        core::ptr::addr_of_mut!((*output).preterminal_committed).write(false);
        Ok(())
    }

    pub(crate) unsafe fn abort_cancel_attempt_in_place(
        &mut self,
        prepared: *mut PreparedCancelAttempt<THREADS>,
    ) {
        assert!(!(*prepared).preterminal_committed);
    }

    pub(crate) fn revalidate_cancel_attempt<
        const CALLER_HANDLES: usize,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        caller_table: &HandleTable<CALLER_HANDLES>,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        prepared: &PreparedCancelAttempt<THREADS>,
    ) -> Result<(), KernelStatus> {
        if prepared.preterminal_committed
            || caller_table.snapshot_id() != prepared.caller_table_snapshot
            || provider_table.snapshot_id() != prepared.provider_table_snapshot
        {
            return Err(KernelStatus::StalePermit);
        }
        let capability = *caller_table.resolve(
            prepared.invocation_handle,
            HandleType::Invocation,
            INVOCATION_CANCEL,
        )?;
        if capability != prepared.invocation_capability || capability.object != prepared.invocation
        {
            return Err(KernelStatus::StalePermit);
        }
        let revocation = self.invocations.current_revocation(prepared.invocation)?;
        if revocation != prepared.invocation_revocation {
            return Err(KernelStatus::StalePermit);
        }
        capability
            .grant
            .permits(INVOCATION_CANCEL, prepared.now, 1, revocation)
            .map_err(map_grant_use_error)?;
        // An authorized Cancel at the operation deadline must publish the same Deadline
        // terminal as Reply/expiry. Both causes use this exact request-cleanup transaction.
        if !matches!(
            prepared.terminal.cause(),
            crate::invocation::InvocationTerminalCause::Cancel
                | crate::invocation::InvocationTerminalCause::Deadline
        ) {
            return Err(KernelStatus::StalePermit);
        }
        InvocationAuthority::new(self.invocations, self.waits)
            .revalidate_terminal_snapshot_before_joint(&prepared.terminal)
    }

    /// Join the exact lifecycle cleanup receipt to the original Cancel terminal.
    /// A missing request release alone never proves the reservation was closed.
    pub(crate) fn commit_ordinary_start_permit_cancel_preterminal<const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        prepared: &mut PreparedCancelAttempt<THREADS>,
        receipt: &OrdinaryStartPermitRequestTerminal,
    ) {
        assert!(!prepared.preterminal_committed);
        assert!(prepared.request_release.is_none());
        assert_eq!(receipt.invocation(), prepared.invocation);
        assert_eq!(receipt.status(), prepared.terminal.result().transport);
        assert_eq!(provider_table.snapshot_id(), receipt.provider_snapshot_after());
        assert!(matches!(prepared.terminal.cause(),
            crate::invocation::InvocationTerminalCause::Cancel
            | crate::invocation::InvocationTerminalCause::Deadline));
        InvocationAuthority::new(self.invocations, self.waits)
            .revalidate_terminal_snapshot_before_joint(&prepared.terminal)
            .expect("original Cancel remains exact after its typed lifecycle cleanup");
        prepared.preterminal_committed = true;
    }

    pub(crate) fn commit_cancel_preterminal<O: ObjectAccess, const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        external_objects: &mut O,
        prepared: &mut PreparedCancelAttempt<THREADS>,
    ) {
        assert!(!prepared.preterminal_committed);
        if let Some(release) = prepared.request_release.take() {
            debug_assert_eq!(release.invocation(), prepared.invocation);
            let mut objects = IpcObjectRouter {
                endpoints: self.endpoints,
                invocations: self.invocations,
                replies: self.replies,
                waits: self.waits,
                external: external_objects,
            };
            commit_release_request_attachments(provider_table, release, &mut objects);
        }
        prepared.preterminal_committed = true;
    }

    pub(crate) fn commit_cancel_terminal(
        &mut self,
        prepared: PreparedCancelAttempt<THREADS>,
    ) -> WakeBatch<THREADS> {
        let mut prepared = prepared;
        let mut output = MaybeUninit::uninit();
        unsafe {
            self.commit_cancel_terminal_in_place(&mut prepared, output.as_mut_ptr());
            output.assume_init()
        }
    }

    pub(crate) unsafe fn commit_cancel_terminal_in_place(
        &mut self,
        prepared: *mut PreparedCancelAttempt<THREADS>,
        output: *mut WakeBatch<THREADS>,
    ) {
        let prepared = &mut *prepared;
        assert!(prepared.preterminal_committed);
        debug_assert_eq!(prepared.terminal.object(), prepared.invocation);
        output.write(
            InvocationAuthority::new(self.invocations, self.waits).commit_terminal_with_readiness(
                core::ptr::addr_of!(prepared.terminal).read(),
                core::ptr::addr_of!(prepared.terminal_readiness).read(),
            ),
        );
    }

    pub fn invocation_result<const HANDLES: usize>(
        &mut self,
        caller_table: &HandleTable<HANDLES>,
        invocation_handle: RawHandle,
    ) -> Result<InvocationResult, KernelStatus> {
        let capability = *caller_table.resolve(
            invocation_handle,
            HandleType::Invocation,
            INVOCATION_TAKE_RESULT,
        )?;
        let current = self.invocations.current_revocation(capability.object)?;
        if current != capability.grant.revocation {
            return Err(KernelStatus::OperationDenied);
        }
        // 只读 terminal fact，不消费 result attachments。
        InvocationAuthority::new(self.invocations, self.waits).result(capability.object)
    }

    fn prepare_take_result_facts<const HANDLES: usize>(
        &mut self,
        caller_table: &HandleTable<HANDLES>,
        invocation_handle: RawHandle,
        now: Deadline,
    ) -> Result<(Capability, RevocationStamp, InvocationResult), KernelStatus> {
        let capability = *caller_table.resolve(
            invocation_handle,
            HandleType::Invocation,
            INVOCATION_TAKE_RESULT,
        )?;
        let current = self.invocations.current_revocation(capability.object)?;
        capability
            .grant
            .permits(INVOCATION_TAKE_RESULT, now, 1, current)
            .map_err(map_grant_use_error)?;
        let authority = InvocationAuthority::new(self.invocations, self.waits);
        if !authority.result_is_available(capability.object)? {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let result = authority.result(capability.object)?;
        Ok((capability, current, result))
    }

    fn encode_take_result_preview(
        result: InvocationResult,
        delivery_status: KernelStatus,
        attachments: [RawHandle; MAX_HANDLE_ATTACHMENTS as usize],
        delivered_attachment_count: u8,
    ) -> Result<([u8; INVOCATION_RESULT_ENVELOPE_MAX_BYTES], usize), KernelStatus> {
        let mut inline_words = [0; MAX_INLINE_WORDS as usize];
        inline_words[..result.inline.len()].copy_from_slice(&result.inline);
        let envelope = InvocationResultEnvelope {
            transport_status: result.transport,
            provider_status: result.provider_status,
            delivery_status,
            result_attachment_count: result.attachment_count,
            delivered_attachment_count,
            inline_words,
            attachments,
        };
        let mut encoded = [0; INVOCATION_RESULT_ENVELOPE_MAX_BYTES];
        let encoded_len = envelope.encode(&mut encoded)?;
        Ok((encoded, encoded_len))
    }

    fn validate_prepared_take_result<const HANDLES: usize>(
        &mut self,
        caller_table: &HandleTable<HANDLES>,
        prepared: &PreparedTakeResult,
    ) {
        assert_eq!(caller_table.snapshot_id(), prepared.caller_table_snapshot);
        assert_eq!(
            *caller_table
                .resolve(
                    prepared.invocation_handle,
                    HandleType::Invocation,
                    INVOCATION_TAKE_RESULT,
                )
                .expect("prepared TakeResult handle must remain exact"),
            prepared.capability
        );
        let current = self
            .invocations
            .current_revocation(prepared.capability.object)
            .expect("prepared TakeResult invocation must remain live");
        assert_eq!(current, prepared.invocation_revocation);
        prepared
            .capability
            .grant
            .permits(INVOCATION_TAKE_RESULT, prepared.now, 1, current)
            .expect("prepared TakeResult grant must remain usable");
        let authority = InvocationAuthority::new(self.invocations, self.waits);
        assert_eq!(
            authority.result_is_available(prepared.capability.object),
            Ok(true)
        );
        assert_eq!(
            authority.result(prepared.capability.object),
            Ok(prepared.result)
        );
    }

    fn finish_prepared_take_result<const HANDLES: usize>(
        caller_table: &HandleTable<HANDLES>,
        invocation_handle: RawHandle,
        capability: Capability,
        current: RevocationStamp,
        now: Deadline,
        result: InvocationResult,
        delivery_status: KernelStatus,
        attachments: [RawHandle; MAX_HANDLE_ATTACHMENTS as usize],
        delivered_attachment_count: u8,
    ) -> Result<PreparedTakeResult, KernelStatus> {
        let (encoded, encoded_len) = Self::encode_take_result_preview(
            result,
            delivery_status,
            attachments,
            delivered_attachment_count,
        )?;
        Ok(PreparedTakeResult {
            invocation_handle,
            capability,
            caller_table_snapshot: caller_table.snapshot_id(),
            invocation_revocation: current,
            now,
            result,
            delivery_status,
            attachments,
            encoded,
            encoded_len,
        })
    }

    /// Effect-free, zero-attachment TakeResult preparation for the formal copyout protocol.
    /// The caller may copy `encoded()` with revision zero and still abort without consuming the
    /// shared object-level result.
    pub(crate) fn prepare_take_result<const HANDLES: usize>(
        &mut self,
        caller_table: &HandleTable<HANDLES>,
        invocation_handle: RawHandle,
        now: Deadline,
    ) -> Result<PreparedTakeResult, KernelStatus> {
        let (capability, current, result) =
            self.prepare_take_result_facts(caller_table, invocation_handle, now)?;
        if result.attachment_count != 0 {
            return Err(KernelStatus::UnsupportedOperation);
        }
        Self::finish_prepared_take_result(
            caller_table,
            invocation_handle,
            capability,
            current,
            now,
            result,
            KernelStatus::Success,
            [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
            0,
        )
    }

    /// Effect-free TakeResult preparation that also previews result-attachment delivery. When the
    /// terminal result carries no attachments this exactly matches `prepare_take_result`.
    pub(crate) fn prepare_take_result_delivery<O: ObjectAccess, const HANDLES: usize>(
        &mut self,
        caller_table: &HandleTable<HANDLES>,
        external_objects: &mut O,
        invocation_handle: RawHandle,
        now: Deadline,
    ) -> Result<PreparedTakeResult, KernelStatus> {
        let (capability, current, result) =
            self.prepare_take_result_facts(caller_table, invocation_handle, now)?;
        if result.attachment_count == 0 {
            return Self::finish_prepared_take_result(
                caller_table,
                invocation_handle,
                capability,
                current,
                now,
                result,
                KernelStatus::Success,
                [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
                0,
            );
        }
        let objects = IpcObjectRouter {
            endpoints: self.endpoints,
            invocations: self.invocations,
            replies: self.replies,
            waits: self.waits,
            external: external_objects,
        };
        let count = match preflight_result_attachment_delivery(
            caller_table,
            capability.object,
            &objects,
            now,
        ) {
            Ok(count) => count,
            Err(status) => {
                return Self::finish_prepared_take_result(
                    caller_table,
                    invocation_handle,
                    capability,
                    current,
                    now,
                    result,
                    status,
                    [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
                    0,
                );
            }
        };
        if count != result.attachment_count as usize {
            return Err(KernelStatus::StalePermit);
        }
        let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
        let preview = preview_result_attachment_delivery(
            caller_table,
            capability.object,
            &mut attachments,
            &objects,
            now,
        )?;
        if preview != count {
            return Err(KernelStatus::StalePermit);
        }
        Self::finish_prepared_take_result(
            caller_table,
            invocation_handle,
            capability,
            current,
            now,
            result,
            KernelStatus::Success,
            attachments,
            preview as u8,
        )
    }

    pub(crate) fn abort_take_result(&mut self, _prepared: PreparedTakeResult) {}

    /// Consume the exact one-shot terminal result only after every capability and object snapshot
    /// remains equal. The returned bytes are the same authority-free envelope exposed at prepare.
    pub(crate) fn commit_take_result<const HANDLES: usize>(
        &mut self,
        caller_table: &HandleTable<HANDLES>,
        prepared: PreparedTakeResult,
    ) -> ([u8; INVOCATION_RESULT_ENVELOPE_MAX_BYTES], usize) {
        self.validate_prepared_take_result(caller_table, &prepared);
        assert_eq!(prepared.result.attachment_count, 0);
        assert_eq!(prepared.delivery_status, KernelStatus::Success);
        let committed = InvocationAuthority::new(self.invocations, self.waits)
            .commit_result_taken(prepared.capability.object)
            .expect("prepared TakeResult must consume its exact terminal result once");
        assert_eq!(committed, prepared.result);
        (prepared.encoded, prepared.encoded_len)
    }

    /// Attachment-aware TakeResult commit. All fallible revalidation happens before the first
    /// delivery effect; after that point the preflighted attachment publication and result
    /// consumption are fixed and the returned bytes remain exactly the prepared envelope.
    pub(crate) fn commit_take_result_delivery<O: ObjectAccess, const HANDLES: usize>(
        &mut self,
        caller_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        prepared: PreparedTakeResult,
    ) -> ([u8; INVOCATION_RESULT_ENVELOPE_MAX_BYTES], usize) {
        self.validate_prepared_take_result(caller_table, &prepared);
        let expected_count = prepared.result.attachment_count as usize;
        if expected_count != 0 && prepared.delivery_status == KernelStatus::Success {
            let objects = IpcObjectRouter {
                endpoints: self.endpoints,
                invocations: self.invocations,
                replies: self.replies,
                waits: self.waits,
                external: external_objects,
            };
            let count = preflight_result_attachment_delivery(
                caller_table,
                prepared.capability.object,
                &objects,
                prepared.now,
            )
            .expect("prepared TakeResult delivery must remain preflightable");
            assert_eq!(count, expected_count);
            let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
            let committed = commit_result_attachment_delivery(
                caller_table,
                prepared.capability.object,
                &mut attachments,
            )
            .expect("preflighted TakeResult delivery must commit without failure");
            assert_eq!(committed, expected_count);
            assert_eq!(
                &attachments[..committed],
                &prepared.attachments[..committed]
            );
        } else if expected_count != 0 {
            let mut objects = IpcObjectRouter {
                endpoints: self.endpoints,
                invocations: self.invocations,
                replies: self.replies,
                waits: self.waits,
                external: external_objects,
            };
            let status = preflight_result_attachment_delivery(
                caller_table,
                prepared.capability.object,
                &objects,
                prepared.now,
            )
            .expect_err("prepared failed TakeResult delivery must remain failing");
            assert_eq!(status, prepared.delivery_status);
            let released =
                release_result_attachments(caller_table, prepared.capability.object, &mut objects)
                    .expect("prepared failed TakeResult must release its result reservations");
            assert_eq!(released, expected_count);
        }
        let committed = InvocationAuthority::new(self.invocations, self.waits)
            .commit_result_taken(prepared.capability.object)
            .expect("prepared TakeResult must consume its exact terminal result once");
        assert_eq!(committed, prepared.result);
        (prepared.encoded, prepared.encoded_len)
    }

    /// Prepare an Invocation-only close. Close is observation release, not capability use, so an
    /// expired/revoked grant remains closeable. The active-formal outer policy must keep Invocation
    /// observations in this single table, so its last observer can atomically abandon an unclaimed
    /// terminal result and release the exact published result reservations.
    pub(crate) fn prepare_invocation_close<const HANDLES: usize>(
        &mut self,
        caller_table: &HandleTable<HANDLES>,
        invocation_handle: RawHandle,
    ) -> Result<PreparedInvocationClose, KernelStatus> {
        let capability =
            *caller_table.resolve(invocation_handle, HandleType::Invocation, Rights::NONE)?;
        let observer_count = caller_table.object_handle_count(capability.object);
        let authority = InvocationAuthority::new(self.invocations, self.waits);
        let pending = authority.is_pending(capability.object)?;
        let (terminal_result, result_available) = if pending {
            (None, false)
        } else {
            (
                Some(authority.result(capability.object)?),
                authority.result_is_available(capability.object)?,
            )
        };
        let abandoned_result_attachments = if observer_count == 1 && result_available {
            let attachments =
                preflight_release_result_attachments(caller_table, capability.object)?;
            if attachments.count()
                != terminal_result
                    .expect("available result must be terminal")
                    .attachment_count as usize
            {
                return Err(KernelStatus::StalePermit);
            }
            Some(attachments)
        } else {
            None
        };
        Ok(PreparedInvocationClose {
            invocation_handle,
            capability,
            caller_table_snapshot: caller_table.snapshot_id(),
            observer_count,
            pending,
            terminal_result,
            result_available,
            abandoned_result_attachments,
        })
    }

    pub(crate) fn abort_invocation_close(&mut self, _prepared: PreparedInvocationClose) {}

    /// Revalidate the exact read-only Close proof before any scheduler or table mutation.
    pub(crate) fn revalidate_invocation_close<const HANDLES: usize>(
        &mut self,
        caller_table: &HandleTable<HANDLES>,
        prepared: &PreparedInvocationClose,
    ) -> Result<(), KernelStatus> {
        if caller_table.snapshot_id() != prepared.caller_table_snapshot
            || *caller_table.resolve(
                prepared.invocation_handle,
                HandleType::Invocation,
                Rights::NONE,
            )? != prepared.capability
            || caller_table.object_handle_count(prepared.capability.object)
                != prepared.observer_count
        {
            return Err(KernelStatus::StalePermit);
        }
        let authority = InvocationAuthority::new(self.invocations, self.waits);
        if authority.is_pending(prepared.capability.object)? != prepared.pending {
            return Err(KernelStatus::StalePermit);
        }
        if prepared.pending {
            if prepared.terminal_result.is_some()
                || prepared.result_available
                || prepared.abandoned_result_attachments.is_some()
            {
                return Err(KernelStatus::StalePermit);
            }
        } else {
            let terminal_result = prepared.terminal_result.ok_or(KernelStatus::StalePermit)?;
            if authority.result(prepared.capability.object)? != terminal_result
                || authority.result_is_available(prepared.capability.object)?
                    != prepared.result_available
                || prepared.abandoned_result_attachments.is_some()
                    != (prepared.observer_count == 1 && prepared.result_available)
            {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(())
    }

    /// Mechanically remove the exact Invocation observation after a read-only full snapshot fence.
    pub(crate) fn commit_invocation_close<O: ObjectAccess, const HANDLES: usize>(
        &mut self,
        caller_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        prepared: PreparedInvocationClose,
    ) {
        self.revalidate_invocation_close(caller_table, &prepared)
            .expect("prepared Invocation close must remain exact at commit");
        if let Some(attachments) = prepared.abandoned_result_attachments {
            let mut objects = IpcObjectRouter {
                endpoints: self.endpoints,
                invocations: self.invocations,
                replies: self.replies,
                waits: self.waits,
                external: external_objects,
            };
            commit_release_result_attachments(caller_table, attachments, &mut objects);
            InvocationAuthority::new(self.invocations, self.waits)
                .commit_result_taken(prepared.capability.object)
                .expect("last observer must abandon its exact available terminal result");
        }
        let mut objects = IpcObjectRouter {
            endpoints: self.endpoints,
            invocations: self.invocations,
            replies: self.replies,
            waits: self.waits,
            external: external_objects,
        };
        caller_table
            .close(prepared.invocation_handle, &mut objects)
            .expect("prepared Invocation close must remain mechanically committable");
    }

    /// 所有 duplicate InvocationHandle 共享的 object-level one-shot TakeResult。
    /// delivery 失败不能改写已发布 terminal fact，但会释放整组返回
    /// reservation 并消费取回权，防止永久撤销的头部资源泄漏。
    pub fn take_result<O: ObjectAccess, const HANDLES: usize>(
        &mut self,
        caller_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        invocation_handle: RawHandle,
        now: Deadline,
    ) -> Result<TakeResultCommit, KernelStatus> {
        let capability = *caller_table.resolve(
            invocation_handle,
            HandleType::Invocation,
            INVOCATION_TAKE_RESULT,
        )?;
        let current = self.invocations.current_revocation(capability.object)?;
        if current != capability.grant.revocation {
            return Err(KernelStatus::OperationDenied);
        }
        if !InvocationAuthority::new(self.invocations, self.waits)
            .result_is_available(capability.object)?
        {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let result =
            InvocationAuthority::new(self.invocations, self.waits).result(capability.object)?;
        let mut attachments = [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize];
        if result.attachment_count == 0 {
            InvocationAuthority::new(self.invocations, self.waits)
                .commit_result_taken(capability.object)
                .expect("available terminal result must be consumable");
            return Ok(TakeResultCommit {
                result,
                delivery_status: KernelStatus::Success,
                attachment_count: 0,
                attachments,
            });
        }

        let delivery = {
            let objects = IpcObjectRouter {
                endpoints: self.endpoints,
                invocations: self.invocations,
                replies: self.replies,
                waits: self.waits,
                external: external_objects,
            };
            preflight_result_attachment_delivery(caller_table, capability.object, &objects, now)
        };
        let count = match delivery {
            Ok(count) => count,
            Err(status) => {
                let mut objects = IpcObjectRouter {
                    endpoints: self.endpoints,
                    invocations: self.invocations,
                    replies: self.replies,
                    waits: self.waits,
                    external: external_objects,
                };
                let released =
                    release_result_attachments(caller_table, capability.object, &mut objects)
                        .expect("failed TakeResult must release its result reservations");
                debug_assert_eq!(released, result.attachment_count as usize);
                InvocationAuthority::new(self.invocations, self.waits)
                    .commit_result_taken(capability.object)
                    .expect("failed attachment delivery still consumes TakeResult once");
                return Ok(TakeResultCommit {
                    result,
                    delivery_status: status,
                    attachment_count: 0,
                    attachments,
                });
            }
        };
        debug_assert_eq!(count, result.attachment_count as usize);
        let committed =
            commit_result_attachment_delivery(caller_table, capability.object, &mut attachments)
                .expect("preflighted TakeResult delivery must commit without failure");
        debug_assert_eq!(committed, count);
        InvocationAuthority::new(self.invocations, self.waits)
            .commit_result_taken(capability.object)
            .expect("delivered result must be consumed once");
        Ok(TakeResultCommit {
            result,
            delivery_status: KernelStatus::Success,
            attachment_count: committed as u8,
            attachments,
        })
    }

    /// Invocation.Close 的 composite 路径。最后一个 caller 观察 handle 在
    /// TakeResult 之前关闭时，先释放未领取结果，再释放 Invocation
    /// reference；Close 仍不等于 Cancel。
    pub fn close_invocation_handle<O: ObjectAccess, const HANDLES: usize>(
        &mut self,
        caller_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        invocation_handle: RawHandle,
    ) -> Result<(), KernelStatus> {
        let capability =
            *caller_table.resolve(invocation_handle, HandleType::Invocation, Rights::NONE)?;
        if caller_table.object_handle_count(capability.object) == 1
            && InvocationAuthority::new(self.invocations, self.waits)
                .result_is_available(capability.object)
                .unwrap_or(false)
        {
            let result =
                InvocationAuthority::new(self.invocations, self.waits).result(capability.object)?;
            if result.attachment_count != 0 {
                let mut objects = IpcObjectRouter {
                    endpoints: self.endpoints,
                    invocations: self.invocations,
                    replies: self.replies,
                    waits: self.waits,
                    external: external_objects,
                };
                let released =
                    release_result_attachments(caller_table, capability.object, &mut objects)?;
                debug_assert_eq!(released, result.attachment_count as usize);
            }
            InvocationAuthority::new(self.invocations, self.waits)
                .commit_result_taken(capability.object)
                .expect("last observer must abandon an available terminal result once");
        }
        let mut objects = IpcObjectRouter {
            endpoints: self.endpoints,
            invocations: self.invocations,
            replies: self.replies,
            waits: self.waits,
            external: external_objects,
        };
        caller_table.close(invocation_handle, &mut objects)
    }

    unsafe fn prepare_transport_terminal_attempt_into<const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        invocation: ObjectRef,
        now: Deadline,
        terminal: PreparedInvocationTerminal,
        output: *mut PreparedTransportTerminalAttempt<THREADS>,
    ) -> Result<(), KernelStatus> {
        if terminal.object() != invocation {
            return Err(KernelStatus::StalePermit);
        }
        let request = InvocationAuthority::new(self.invocations, self.waits).request(invocation)?;
        let request_release = if request.attachment_count != 0 {
            Some(preflight_release_request_attachments(
                provider_table,
                invocation,
            )?)
        } else {
            None
        };
        core::ptr::addr_of_mut!((*output).invocation).write(invocation);
        core::ptr::addr_of_mut!((*output).provider_table_snapshot)
            .write(provider_table.snapshot_id());
        core::ptr::addr_of_mut!((*output).now).write(now);
        core::ptr::addr_of_mut!((*output).terminal).write(terminal);
        InvocationAuthority::new(self.invocations, self.waits).preflight_terminal_readiness_into(
            &*core::ptr::addr_of!((*output).terminal),
            core::ptr::addr_of_mut!((*output).terminal_readiness),
        )?;
        core::ptr::addr_of_mut!((*output).request_release).write(request_release);
        core::ptr::addr_of_mut!((*output).preterminal_committed).write(false);
        Ok(())
    }

    pub(crate) fn prepare_expire_attempt<const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        invocation: ObjectRef,
        now: Deadline,
    ) -> Result<PreparedTransportTerminalAttempt<THREADS>, KernelStatus> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            self.prepare_expire_attempt_into(provider_table, invocation, now, output.as_mut_ptr())?;
            Ok(output.assume_init())
        }
    }

    pub(crate) unsafe fn prepare_expire_attempt_into<const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        invocation: ObjectRef,
        now: Deadline,
        output: *mut PreparedTransportTerminalAttempt<THREADS>,
    ) -> Result<(), KernelStatus> {
        let terminal = InvocationAuthority::new(self.invocations, self.waits)
            .prepare_expire_if_due(invocation, now)?;
        self.prepare_transport_terminal_attempt_into(
            provider_table,
            invocation,
            now,
            terminal,
            output,
        )
    }

    /// Prepare a transport failure unless the same clock sample proves the Invocation deadline;
    /// the deadline terminal wins exactly as it does in Reply and Receive.
    pub(crate) fn prepare_transport_failure_attempt<const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        invocation: ObjectRef,
        status: KernelStatus,
        now: Deadline,
    ) -> Result<PreparedTransportTerminalAttempt<THREADS>, KernelStatus> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            self.prepare_transport_failure_attempt_into(
                provider_table,
                invocation,
                status,
                now,
                output.as_mut_ptr(),
            )?;
            Ok(output.assume_init())
        }
    }

    pub(crate) unsafe fn prepare_transport_failure_attempt_into<const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        invocation: ObjectRef,
        status: KernelStatus,
        now: Deadline,
        output: *mut PreparedTransportTerminalAttempt<THREADS>,
    ) -> Result<(), KernelStatus> {
        let authority = InvocationAuthority::new(self.invocations, self.waits);
        let terminal = match authority.prepare_expire_if_due(invocation, now) {
            Ok(deadline) => deadline,
            Err(KernelStatus::WouldBlock) => {
                authority.prepare_transport_failure(invocation, status, now)?
            }
            Err(error) => return Err(error),
        };
        self.prepare_transport_terminal_attempt_into(
            provider_table,
            invocation,
            now,
            terminal,
            output,
        )
    }

    pub(crate) fn abort_transport_terminal_attempt(
        &mut self,
        _prepared: PreparedTransportTerminalAttempt<THREADS>,
    ) {
    }

    pub(crate) fn revalidate_transport_terminal_attempt<const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        prepared: &PreparedTransportTerminalAttempt<THREADS>,
    ) -> Result<(), KernelStatus> {
        if prepared.preterminal_committed
            || provider_table.snapshot_id() != prepared.provider_table_snapshot
        {
            return Err(KernelStatus::StalePermit);
        }
        let authority = InvocationAuthority::new(self.invocations, self.waits);
        match prepared.terminal.cause() {
            crate::invocation::InvocationTerminalCause::Deadline => authority
                .revalidate_receive_deadline_terminal_snapshot_before_joint(
                    &prepared.terminal,
                    prepared.now,
                ),
            crate::invocation::InvocationTerminalCause::TransportFailure => authority
                .revalidate_transport_failure_terminal_snapshot_before_joint(
                    &prepared.terminal,
                    prepared.terminal.result().transport,
                    prepared.now,
                ),
            _ => Err(KernelStatus::StalePermit),
        }
    }

    /// Only the original typed lifecycle terminal receipt can replace the already-consumed
    /// request release. The generic preterminal entrypoint retains its original snapshot fence.
    pub(crate) fn commit_ordinary_start_permit_transport_preterminal<const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        prepared: &mut PreparedTransportTerminalAttempt<THREADS>,
        receipt: &OrdinaryStartPermitRequestTerminal,
    ) {
        assert!(!prepared.preterminal_committed);
        assert!(prepared.request_release.is_none());
        assert_eq!(receipt.invocation(), prepared.invocation);
        assert_eq!(receipt.status(), prepared.terminal.result().transport);
        assert_eq!(provider_table.snapshot_id(), receipt.provider_snapshot_after());
        let authority = InvocationAuthority::new(self.invocations, self.waits);
        match prepared.terminal.cause() {
            crate::invocation::InvocationTerminalCause::Deadline => authority
                .revalidate_receive_deadline_terminal_snapshot_before_joint(
                    &prepared.terminal, prepared.now),
            crate::invocation::InvocationTerminalCause::TransportFailure => authority
                .revalidate_transport_failure_terminal_snapshot_before_joint(
                    &prepared.terminal, prepared.terminal.result().transport, prepared.now),
            _ => Err(KernelStatus::StalePermit),
        }.expect("typed transport terminal remains exact after its lifecycle request cleanup");
        prepared.preterminal_committed = true;
    }

    pub(crate) fn commit_transport_terminal_preterminal<
        O: ObjectAccess,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        external_objects: &mut O,
        prepared: &mut PreparedTransportTerminalAttempt<THREADS>,
    ) {
        assert!(!prepared.preterminal_committed);
        assert_eq!(
            provider_table.snapshot_id(),
            prepared.provider_table_snapshot
        );
        if let Some(release) = prepared.request_release.take() {
            debug_assert_eq!(release.invocation(), prepared.invocation);
            let mut objects = IpcObjectRouter {
                endpoints: self.endpoints,
                invocations: self.invocations,
                replies: self.replies,
                waits: self.waits,
                external: external_objects,
            };
            commit_release_request_attachments(provider_table, release, &mut objects);
        }
        prepared.preterminal_committed = true;
    }

    pub(crate) fn commit_transport_terminal(
        &mut self,
        prepared: PreparedTransportTerminalAttempt<THREADS>,
    ) -> WakeBatch<THREADS> {
        assert!(prepared.preterminal_committed);
        debug_assert_eq!(prepared.terminal.object(), prepared.invocation);
        InvocationAuthority::new(self.invocations, self.waits)
            .commit_terminal_with_readiness(prepared.terminal, prepared.terminal_readiness)
    }

    /// production deadline driver 按 exact provider table 调用；同一 provider 的所有
    /// due Invocation terminal 与 request attachment cleanup 位于一个 composite gate。
    pub fn expire_provider_due<O: ObjectAccess, const HANDLES: usize>(
        &mut self,
        provider: ObjectRef,
        provider_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        now: Deadline,
    ) -> Result<(usize, WakeBatch<THREADS>), KernelStatus> {
        validate_process(provider)?;
        let (invocations, count) = InvocationAuthority::new(self.invocations, self.waits)
            .provider_invocations(provider)?;
        for invocation in invocations[..count].iter().flatten() {
            if external_objects
                .ipc_bulk_buffer_for_invocation(*invocation)?
                .is_none()
            {
                continue;
            }
            match InvocationAuthority::new(self.invocations, self.waits)
                .prepare_expire_if_due(*invocation, now)
            {
                Ok(_) => return Err(KernelStatus::UnsupportedOperation),
                Err(KernelStatus::WouldBlock) => {}
                Err(KernelStatus::AlreadyCompleted) => return Err(KernelStatus::WrongState),
                Err(error) => return Err(error),
            }
        }
        let mut expired = 0;
        let mut wakes = WakeBatch::new();
        for invocation in invocations[..count].iter().flatten() {
            match self.prepare_expire_attempt(provider_table, *invocation, now) {
                Ok(mut prepared) => {
                    self.commit_transport_terminal_preterminal(
                        provider_table,
                        external_objects,
                        &mut prepared,
                    );
                    let found_wakes = self.commit_transport_terminal(prepared);
                    wakes.extend(found_wakes);
                    expired += 1;
                }
                Err(KernelStatus::WouldBlock | KernelStatus::AlreadyCompleted) => {}
                Err(error) => return Err(error),
            }
        }
        Ok((expired, wakes))
    }

    /// Monotonic first half of provider death. All still-open Endpoints are changed to Closing in
    /// one preflighted gate, so no new Invoke/Receive can race later per-Invocation cleanup. Their
    /// queue references remain retained until [`Self::finish_provider_death`].
    pub(crate) fn begin_provider_death(
        &mut self,
        provider: ObjectRef,
    ) -> Result<(usize, WakeBatch<THREADS>), KernelStatus> {
        validate_process(provider)?;
        let prepared = self.preflight_begin_provider_death(provider)?;
        let endpoint_count = prepared.newly_closing_count();
        let wait_preview = self
            .waits
            .preflight_wait_event_batch_iter::<ENDPOINTS, _>(prepared.destroy_events())?;
        self.commit_begin_provider_death_state_only(prepared);
        Ok((
            endpoint_count,
            self.waits.commit_wait_event_batch(wait_preview),
        ))
    }

    pub(crate) fn preflight_begin_provider_death(
        &mut self,
        provider: ObjectRef,
    ) -> Result<PreparedProviderClosingBatch<ENDPOINTS>, KernelStatus> {
        validate_process(provider)?;
        EndpointAuthority::new(self.endpoints, self.waits).preflight_begin_provider_death(provider)
    }

    pub(crate) fn commit_begin_provider_death_state_only(
        &mut self,
        prepared: PreparedProviderClosingBatch<ENDPOINTS>,
    ) {
        EndpointAuthority::new(self.endpoints, self.waits)
            .commit_begin_provider_death_state_only(prepared);
    }

    pub(crate) fn next_pending_provider_invocation(
        &mut self,
        provider: ObjectRef,
    ) -> Result<Option<ObjectRef>, KernelStatus> {
        InvocationAuthority::new(self.invocations, self.waits)
            .next_pending_provider_invocation(provider)
    }

    pub(crate) fn prepare_provider_dead_attempt<const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        provider: ObjectRef,
        invocation: ObjectRef,
        now: Deadline,
    ) -> Result<PreparedProviderDeadAttempt<THREADS>, KernelStatus> {
        let request = InvocationAuthority::new(self.invocations, self.waits).request(invocation)?;
        let terminal = InvocationAuthority::new(self.invocations, self.waits)
            .prepare_provider_dead(invocation, provider, now)?;
        let terminal_readiness = InvocationAuthority::new(self.invocations, self.waits)
            .preflight_terminal_readiness(&terminal)?;
        let request_release = if request.attachment_count != 0 {
            Some(preflight_release_request_attachments(
                provider_table,
                invocation,
            )?)
        } else {
            None
        };
        Ok(PreparedProviderDeadAttempt::<THREADS> {
            invocation,
            terminal,
            terminal_readiness,
            request_release,
            preterminal_committed: false,
        })
    }

    pub(crate) fn commit_ordinary_start_permit_provider_dead_preterminal<const PROVIDER_HANDLES: usize>(
        &mut self,
        provider_table: &HandleTable<PROVIDER_HANDLES>,
        prepared: &mut PreparedProviderDeadAttempt<THREADS>,
        receipt: &OrdinaryStartPermitRequestTerminal,
    ) {
        assert!(!prepared.preterminal_committed);
        assert!(prepared.request_release.is_none());
        assert_eq!(receipt.invocation(), prepared.invocation);
        assert_eq!(receipt.status(), KernelStatus::ProviderDead);
        assert_eq!(prepared.terminal.result().transport, KernelStatus::ProviderDead);
        assert_eq!(provider_table.snapshot_id(), receipt.provider_snapshot_after());
        InvocationAuthority::new(self.invocations, self.waits)
            .revalidate_terminal_snapshot_before_joint(&prepared.terminal)
            .expect("original ProviderDead remains exact after typed lifecycle cleanup");
        prepared.preterminal_committed = true;
    }

    pub(crate) fn commit_provider_dead_preterminal<
        O: ObjectAccess,
        const PROVIDER_HANDLES: usize,
    >(
        &mut self,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        external_objects: &mut O,
        prepared: &mut PreparedProviderDeadAttempt<THREADS>,
    ) {
        assert!(!prepared.preterminal_committed);
        if let Some(release) = prepared.request_release.take() {
            debug_assert_eq!(release.invocation(), prepared.invocation);
            let mut objects = IpcObjectRouter {
                endpoints: self.endpoints,
                invocations: self.invocations,
                replies: self.replies,
                waits: self.waits,
                external: external_objects,
            };
            commit_release_request_attachments(provider_table, release, &mut objects);
        }
        prepared.preterminal_committed = true;
    }

    pub(crate) fn commit_provider_dead_terminal(
        &mut self,
        prepared: PreparedProviderDeadAttempt<THREADS>,
    ) -> WakeBatch<THREADS> {
        assert!(prepared.preterminal_committed);
        debug_assert_eq!(prepared.terminal.object(), prepared.invocation);
        InvocationAuthority::new(self.invocations, self.waits)
            .commit_terminal_with_readiness(prepared.terminal, prepared.terminal_readiness)
    }

    /// Close every retained dead-Endpoint queue reference and mint the opaque D90 receipt. This
    /// final half refuses any Pending Invocation, residual request BorrowScope or live bulk
    /// projection before the first effect; therefore `IpcReclaimReceipt` still proves the whole
    /// Endpoint+Invocation+request-scope post-condition rather than merely Endpoint invalidation.
    pub(crate) fn finish_provider_death<O: ObjectAccess, const PROVIDER_HANDLES: usize>(
        &mut self,
        provider: ObjectRef,
        provider_table: &mut HandleTable<PROVIDER_HANDLES>,
        external_objects: &mut O,
    ) -> Result<IpcProviderDeath<THREADS>, KernelStatus> {
        validate_process(provider)?;
        if InvocationAuthority::new(self.invocations, self.waits)
            .next_pending_provider_invocation(provider)?
            .is_some()
        {
            return Err(KernelStatus::WouldBlock);
        }
        let (open, open_count) =
            EndpointAuthority::new(self.endpoints, self.waits).provider_endpoints(provider)?;
        debug_assert!(open[..open_count].iter().all(Option::is_some));
        if open_count != 0 {
            return Err(KernelStatus::WouldBlock);
        }
        let (invocations, invocation_count) =
            InvocationAuthority::new(self.invocations, self.waits)
                .provider_invocations(provider)?;
        let mut request_releases: [Option<PreparedRequestAttachmentRelease>; INVOCATIONS] =
            core::array::from_fn(|_| None);
        for (index, invocation) in invocations[..invocation_count].iter().flatten().enumerate() {
            if external_objects
                .ipc_bulk_buffer_for_invocation(*invocation)?
                .is_some()
            {
                return Err(KernelStatus::WouldBlock);
            }
            let release = preflight_release_request_attachments(provider_table, *invocation)?;
            if !release.is_empty() {
                return Err(KernelStatus::WrongState);
            }
            request_releases[index] = Some(release);
        }
        let (closing, closing_count) = EndpointAuthority::new(self.endpoints, self.waits)
            .provider_closing_endpoints(provider)?;
        for endpoint in closing[..closing_count].iter().flatten() {
            EndpointAuthority::new(self.endpoints, self.waits)
                .preflight_finish_provider_death(*endpoint, provider)?;
        }

        // No fallible mutation exists below this line.
        for (index, _invocation) in invocations[..invocation_count].iter().flatten().enumerate() {
            let release = request_releases[index]
                .take()
                .expect("provider-death preflight fixed every request scope");
            let mut objects = IpcObjectRouter {
                endpoints: self.endpoints,
                invocations: self.invocations,
                replies: self.replies,
                waits: self.waits,
                external: external_objects,
            };
            commit_release_request_attachments(provider_table, release, &mut objects);
        }
        let mut drained_total = 0;
        for endpoint in closing[..closing_count].iter().flatten() {
            let death = EndpointAuthority::new(self.endpoints, self.waits)
                .finish_provider_death(*endpoint, provider)
                .expect("provider-death final preflight fixed every Closing Endpoint");
            drained_total += death.count();
            for invocation in death.invocations().iter().flatten() {
                InvocationAuthority::new(self.invocations, self.waits).release(*invocation);
            }
        }
        Ok(IpcProviderDeath {
            invalidated_endpoints: 0,
            drained_invocations: drained_total,
            wakes: WakeBatch::new(),
            receipt: IpcReclaimReceipt { provider },
        })
    }

    pub fn provider_died<O: ObjectAccess, const HANDLES: usize>(
        &mut self,
        provider: ObjectRef,
        provider_table: &mut HandleTable<HANDLES>,
        external_objects: &mut O,
        now: Deadline,
    ) -> Result<IpcProviderDeath<THREADS>, KernelStatus> {
        validate_process(provider)?;
        let (provider_invocations, provider_invocation_count) =
            InvocationAuthority::new(self.invocations, self.waits)
                .provider_invocations(provider)?;
        for invocation in provider_invocations[..provider_invocation_count]
            .iter()
            .flatten()
        {
            if external_objects
                .ipc_bulk_buffer_for_invocation(*invocation)?
                .is_some()
            {
                return Err(KernelStatus::UnsupportedOperation);
            }
        }
        let mut request_releases: [Option<PreparedRequestAttachmentRelease>; INVOCATIONS] =
            core::array::from_fn(|_| None);
        for (index, invocation) in provider_invocations[..provider_invocation_count]
            .iter()
            .flatten()
            .enumerate()
        {
            let request =
                InvocationAuthority::new(self.invocations, self.waits).request(*invocation)?;
            if request.attachment_count != 0 {
                request_releases[index] = Some(preflight_release_request_attachments(
                    provider_table,
                    *invocation,
                )?);
            }
        }
        InvocationAuthority::new(self.invocations, self.waits).preflight_provider_died(provider)?;

        // Closing Endpoints retain queue references while request BorrowScopes disappear and each
        // Invocation becomes terminal. Generic non-bulk provider death still completes in this
        // one authority gate; D90 bulk cleanup uses the same phases across explicit retries.
        let (invalidated_endpoints, mut wakes) = self.begin_provider_death(provider)?;
        for (index, _invocation) in provider_invocations[..provider_invocation_count]
            .iter()
            .flatten()
            .enumerate()
        {
            if let Some(release) = request_releases[index].take() {
                let mut objects = IpcObjectRouter {
                    endpoints: self.endpoints,
                    invocations: self.invocations,
                    replies: self.replies,
                    waits: self.waits,
                    external: external_objects,
                };
                commit_release_request_attachments(provider_table, release, &mut objects);
            }
        }
        wakes.extend(
            InvocationAuthority::new(self.invocations, self.waits)
                .commit_provider_died(provider, now),
        );
        let mut death = self
            .finish_provider_death(provider, provider_table, external_objects)
            .expect("generic provider-death preflight fixed the final IPC post-condition");
        death.invalidated_endpoints = invalidated_endpoints;
        death.wakes = wakes;
        Ok(death)
    }
}

/// The convenience Invoke/Send paths have no lifecycle/MM authority and therefore may only carry
/// objects whose complete transfer semantics are already represented by the generic HandleTable
/// transaction. The real Buffer authority alone may admit immutable control snapshots and
/// DmaWindow objects already governed by the Device/DMA lifecycle; MM-backed bulk must be consumed
/// by the split typed outer gate. Run this only after the generic prepare so failure can use its
/// exact move-only abort token.
fn prepared_invocation_handle_grant(prepared: &PreparedCallerInvocation) -> GrantCeiling {
    GrantCeiling::new(
        GrantBounds::new(
            Rights::from_bits(
                INVOCATION_WAIT.bits() | INVOCATION_CANCEL.bits() | INVOCATION_TAKE_RESULT.bits(),
            ),
            prepared.observation_deadline,
            3,
            0,
        ),
        prepared.invocation_revocation,
    )
}

fn preflight_direct_generic_attachments<O: ObjectAccess>(
    prepared: &PreparedCallerInvocation,
    external_objects: &O,
) -> Result<(), KernelStatus> {
    for (object, _, _) in prepared.attachments() {
        preflight_direct_generic_object(object, external_objects)?;
    }
    Ok(())
}

fn preflight_direct_generic_transfer_requests<O: ObjectAccess, const HANDLES: usize>(
    source: &HandleTable<HANDLES>,
    requests: &[TransferRequest],
    external_objects: &O,
) -> Result<(), KernelStatus> {
    for request in requests {
        let parts = request.source.decode().ok_or(KernelStatus::InvalidHandle)?;
        if parts.kind != HandleType::Buffer {
            continue;
        }
        let object = source
            .resolve(request.source, HandleType::Buffer, Rights::NONE)?
            .object;
        preflight_direct_generic_object(object, external_objects)?;
    }
    Ok(())
}

fn preflight_direct_generic_object<O: ObjectAccess>(
    object: ObjectRef,
    external_objects: &O,
) -> Result<(), KernelStatus> {
    if object.kind != HandleType::Buffer {
        return Ok(());
    }
    external_objects.preflight_generic_ipc_transfer(object)
}

/// wait_many 解析用的只读 router：Endpoint/Invocation wait source 在 IPC arena，
/// spec Buffer 在外部 ObjectAccess。它不持有 WaitCore，以便与 prepare_wait 分借。
struct WaitResolveRouter<
    'a,
    O,
    const ENDPOINTS: usize,
    const QUEUE: usize,
    const INVOCATIONS: usize,
> {
    endpoints: &'a EndpointArena<ENDPOINTS, QUEUE>,
    invocations: &'a InvocationArena<INVOCATIONS>,
    external: &'a O,
}

impl<O: ObjectAccess, const ENDPOINTS: usize, const QUEUE: usize, const INVOCATIONS: usize>
    ObjectAccess for WaitResolveRouter<'_, O, ENDPOINTS, QUEUE, INVOCATIONS>
{
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        match object.kind {
            HandleType::Endpoint => self.endpoints.current_revocation(object),
            HandleType::Invocation => self.invocations.current_revocation(object),
            HandleType::AuditStream => self.invocations.current_revocation(object),
            _ => self.external.current_revocation(object),
        }
    }

    fn preflight_handle_duplicate(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        match object.kind {
            HandleType::Endpoint | HandleType::Invocation | HandleType::AuditStream => Ok(()),
            _ => self.external.preflight_handle_duplicate(object),
        }
    }

    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        if object.kind == HandleType::AuditStream {
            self.invocations.current_revocation(object)?;
            return Err(KernelStatus::WrongHandleType);
        }
        self.external.buffer_len(object)
    }

    fn read_buffer_exact(&self, object: ObjectRef, output: &mut [u8]) -> Result<(), KernelStatus> {
        if object.kind == HandleType::AuditStream {
            self.invocations.current_revocation(object)?;
            return Err(KernelStatus::WrongHandleType);
        }
        self.external.read_buffer_exact(object, output)
    }

    fn retain(&mut self, _object: ObjectRef) -> Result<(), KernelStatus> {
        Err(KernelStatus::UnsupportedOperation)
    }

    fn release(&mut self, object: ObjectRef) {
        let _ = object;
    }
}

impl<O: ObjectAccess, const ENDPOINTS: usize, const QUEUE: usize, const INVOCATIONS: usize>
    WaitObjectAccess for WaitResolveRouter<'_, O, ENDPOINTS, QUEUE, INVOCATIONS>
{
    fn resolve_wait_source(
        &self,
        object: ObjectRef,
        granted_rights: Rights,
        interests: u32,
    ) -> Result<crate::wait::WaitSourceId, KernelStatus> {
        match object.kind {
            HandleType::Endpoint => {
                self.endpoints
                    .resolve_wait_source(object, granted_rights, interests)
            }
            HandleType::Invocation => {
                self.invocations
                    .resolve_wait_source(object, granted_rights, interests)
            }
            HandleType::AuditStream => {
                self.invocations
                    .resolve_wait_source(object, granted_rights, interests)
            }
            _ => self.external.external_wait_source(object, granted_rights, interests),
        }
    }
}

/// IPC arenas 与其余 kernel object authority 的临时联合 facet。它只在
/// `IpcAuthority` gate 已独占时构造；未知 kind 交给 production composite router，
/// 不把 File/Buffer/device 等对象塞进 IPC arena。
pub(crate) struct IpcObjectRouter<
    'a,
    O,
    const ENDPOINTS: usize,
    const QUEUE: usize,
    const INVOCATIONS: usize,
    const REPLIES: usize,
    const THREADS: usize,
    const SOURCES: usize,
    const REGISTRATIONS: usize,
> {
    endpoints: &'a mut EndpointArena<ENDPOINTS, QUEUE>,
    invocations: &'a mut InvocationArena<INVOCATIONS>,
    replies: &'a mut ReplyArena<REPLIES>,
    waits: &'a mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    external: &'a mut O,
}

impl<O, const E: usize, const Q: usize, const I: usize, const R: usize,
    const T: usize, const S: usize, const W: usize> IpcObjectRouter<'_, O, E, Q, I, R, T, S, W> {
    pub(crate) fn waits_mut(&mut self) -> &mut WaitCore<T, S, W> { self.waits }
    /// Original permit rollback closes only an unpublished, never-deliverable Endpoint.
    pub(crate) fn abort_unpublished_provider(&mut self, endpoint: ObjectRef, provider: ObjectRef)
        -> Result<(), KernelStatus> {
        let mut owner = EndpointAuthority::new(self.endpoints, self.waits);
        if owner.publication(endpoint) != Err(KernelStatus::OperationDenied) {
            return Err(KernelStatus::StalePermit);
        }
        let death = owner.provider_died(endpoint, provider)?;
        assert_eq!(death.count(), 0);
        assert!(death.wakes.as_slice().is_empty());
        Ok(())
    }

}

impl<
        O: ObjectAccess,
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const INVOCATIONS: usize,
        const REPLIES: usize,
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    > ObjectAccess
    for IpcObjectRouter<
        '_,
        O,
        ENDPOINTS,
        QUEUE,
        INVOCATIONS,
        REPLIES,
        THREADS,
        SOURCES,
        REGISTRATIONS,
    >
{
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        match object.kind {
            HandleType::Endpoint | HandleType::Namespace | HandleType::ServiceReference => self.endpoints.current_revocation(object),
            HandleType::Invocation => self.invocations.current_revocation(object),
            HandleType::AuditStream => self.invocations.current_revocation(object),
            HandleType::Reply => self.replies.current_revocation(object),
            _ => self.external.current_revocation(object),
        }
    }

    fn preflight_handle_duplicate(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        match object.kind {
            HandleType::Endpoint | HandleType::Namespace | HandleType::Invocation
            | HandleType::AuditStream | HandleType::Reply => Ok(()),
            _ => self.external.preflight_handle_duplicate(object),
        }
    }

    fn preflight_final_reference_release(&self, object: ObjectRef, count: u32) -> Result<(), KernelStatus> {
        if object.kind == HandleType::ServiceReference {
            self.endpoints.preflight_service_reference_release(object, count)
        } else if object.kind == HandleType::Namespace {
            self.endpoints.preflight_namespace_release(object, count)
        } else { self.external.preflight_release_with_wait_core(object, count, self.waits) }
    }

    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        self.external.buffer_len(object)
    }

    fn read_buffer_exact(&self, object: ObjectRef, output: &mut [u8]) -> Result<(), KernelStatus> {
        self.external.read_buffer_exact(object, output)
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        match object.kind {
            HandleType::Endpoint | HandleType::Namespace | HandleType::ServiceReference => {
                EndpointAuthority::new(self.endpoints, self.waits).retain(object)
            }
            HandleType::Invocation => {
                InvocationAuthority::new(self.invocations, self.waits).retain(object)
            }
            HandleType::AuditStream => {
                InvocationAuthority::new(self.invocations, self.waits).retain(object)
            }
            HandleType::Reply => self.replies.retain(object),
            _ => self.external.retain(object),
        }
    }

    fn release(&mut self, object: ObjectRef) {
        match object.kind {
            HandleType::Endpoint | HandleType::Namespace | HandleType::ServiceReference => {
                EndpointAuthority::new(self.endpoints, self.waits).release(object)
            }
            HandleType::Invocation => {
                InvocationAuthority::new(self.invocations, self.waits).release(object)
            }
            HandleType::AuditStream => {
                InvocationAuthority::new(self.invocations, self.waits).release(object)
            }
            HandleType::Reply => match self.replies.release(object) {
                Ok(Some(invocation)) => {
                    InvocationAuthority::new(self.invocations, self.waits).release(invocation)
                }
                Ok(None) => {}
                Err(_) => debug_assert!(false, "Reply release requires exact live object"),
            },
            _ => {
                // Byte terminal results remain in the original WaitCore until the original
                // scheduler gate publishes them. No shadow wake queue is introduced.
                let _ = self.external.release_with_wait_core(object, self.waits);
            },
        }
    }
}

impl<
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const INVOCATIONS: usize,
        const REPLIES: usize,
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    > ObjectAccess
    for IpcAuthority<'_, ENDPOINTS, QUEUE, INVOCATIONS, REPLIES, THREADS, SOURCES, REGISTRATIONS>
{
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        match object.kind {
            HandleType::Endpoint | HandleType::Namespace | HandleType::ServiceReference => self.endpoints.current_revocation(object),
            HandleType::Invocation => self.invocations.current_revocation(object),
            HandleType::AuditStream => self.invocations.current_revocation(object),
            HandleType::Reply => self.replies.current_revocation(object),
            _ => Err(KernelStatus::WrongHandleType),
        }
    }

    fn preflight_final_reference_release(&self, object: ObjectRef, count: u32) -> Result<(), KernelStatus> {
        if object.kind == HandleType::ServiceReference { self.endpoints.preflight_service_reference_release(object, count) }
        else { Err(KernelStatus::UnsupportedOperation) }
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
        match object.kind {
            HandleType::Endpoint | HandleType::Namespace | HandleType::ServiceReference => {
                EndpointAuthority::new(self.endpoints, self.waits).retain(object)
            }
            HandleType::Invocation => {
                InvocationAuthority::new(self.invocations, self.waits).retain(object)
            }
            HandleType::AuditStream => {
                InvocationAuthority::new(self.invocations, self.waits).retain(object)
            }
            HandleType::Reply => self.replies.retain(object),
            _ => Err(KernelStatus::WrongHandleType),
        }
    }

    fn release(&mut self, object: ObjectRef) {
        match object.kind {
            HandleType::Endpoint | HandleType::Namespace | HandleType::ServiceReference => {
                EndpointAuthority::new(self.endpoints, self.waits).release(object)
            }
            HandleType::Invocation => {
                InvocationAuthority::new(self.invocations, self.waits).release(object)
            }
            HandleType::AuditStream => {
                InvocationAuthority::new(self.invocations, self.waits).release(object)
            }
            HandleType::Reply => match self.replies.release(object) {
                Ok(Some(invocation)) => {
                    InvocationAuthority::new(self.invocations, self.waits).release(invocation)
                }
                Ok(None) => {}
                Err(_) => debug_assert!(false, "Reply release requires exact live object"),
            },
            _ => debug_assert!(false, "unsupported object kind in IPC release"),
        }
    }
}

fn validate_process(process: ObjectRef) -> Result<(), KernelStatus> {
    if process.generation == 0 {
        return Err(KernelStatus::InvalidHandle);
    }
    if process.kind != HandleType::Process {
        return Err(KernelStatus::WrongHandleType);
    }
    Ok(())
}

/// The IPC bulk seam admits only the one attachment shape that the lifecycle bulk gate can
/// consume. Object classification, custody, and mapping remain outside this mechanism boundary.
fn validate_bulk_start_prepared(prepared:&PreparedCallerInvocation)->Result<(),KernelStatus>{
    if prepared.bulk_terminal_disposition()==BulkTerminalDisposition::NoBulk || !(1..=2).contains(&prepared.attachment_count){return Err(KernelStatus::UnsupportedOperation);}
    if prepared.bulk_terminal_disposition() == BulkTerminalDisposition::ConsumeOnAnyTerminal {
        if prepared.attachment_count != 1 || !matches!(prepared.attachments().next(),
            Some((object, shared::kernel_abi::TransferMode::Move, rights))
                if object.kind == HandleType::Buffer && rights == crate::capability::BUFFER_READ_WRITE)
        { return Err(KernelStatus::UnsupportedOperation); }
    } else if prepared.attachments().any(|(o,m,r)|o.kind!=HandleType::Buffer||m!=shared::kernel_abi::TransferMode::Borrow||!r.contains(crate::capability::BUFFER_READ)){return Err(KernelStatus::UnsupportedOperation);}
    Ok(())
}
fn ordinary_start_permit_request_schema(publication: EndpointPublication, request: InvocationRequest) -> bool {
    publication.interface_id == shared::process_service::INTERFACE_ID
        && publication.interface_revision == shared::process_service::INTERFACE_REVISION
        && publication.operation_set_id == shared::process_service::OPERATION_SET_ID
        && request.expected_interface_revision == shared::process_service::INTERFACE_REVISION
        && request.operation == shared::process_service::START_ORDINARY
        && request.inline_count == 1 && request.inline[1] == 0
        && request.descriptor_word_count as usize == shared::namespace::CORE_INITIAL_PLAN_WORDS
        && shared::namespace::CoreInitialPlan::from_words(&request.descriptor_words[..shared::namespace::CORE_INITIAL_PLAN_WORDS])
            .is_ok_and(|plan| request.attachment_count as usize == 2 + plan.moved_extra_count())
}

fn ordinary_pm_request_schema(publication: EndpointPublication, request: InvocationRequest) -> bool {
    if request.operation == shared::process_service::START_ORDINARY {
        return ordinary_start_permit_request_schema(publication, request);
    }
    if publication.interface_id != shared::process_service::INTERFACE_ID
        || publication.interface_revision != shared::process_service::INTERFACE_REVISION
        || publication.operation_set_id != shared::process_service::OPERATION_SET_ID
        || request.expected_interface_revision != shared::process_service::INTERFACE_REVISION
        || request.inline_count != 2 || request.attachment_count != 0
    { return false; }
    match request.operation {
        shared::process_service::FETCH_COMPLETION => request.descriptor_word_count == 0
            && request.descriptor_words.iter().all(|word| *word == 0)
            && shared::process_service::FetchCompletionRequest::new(request.inline[0], request.inline[1]).is_some(),
        shared::process_service::CONFIRM_COMPLETION => request.descriptor_word_count == 4
            && request.descriptor_words[4..].iter().all(|word| *word == 0)
            && shared::process_service::ConfirmCompletionRequest::new(request.inline[0], request.inline[1],
                request.descriptor_words[..4].try_into().expect("four digest words")).is_some(),
        shared::process_service::STOP_ORDINARY => request.descriptor_word_count == 0
            && request.descriptor_words.iter().all(|word| *word == 0)
            && shared::process_service::StopOrdinaryRequest::new(request.inline[0], request.inline[1]).is_some(),
        _ => false,
    }
}

fn validate_ordinary_start_permit_prepared(
    prepared: &PreparedCallerInvocation,
    proof: &PreparedOrdinaryStartPermitMove,
) -> Result<(), KernelStatus> {
    if prepared.bulk_terminal_disposition() != BulkTerminalDisposition::NoBulk
        || prepared.mode() != InvokeMode::Start || prepared.has_own_guard()
        || prepared.caller() != proof.assembler() || prepared.endpoint() != proof.destination()
        || prepared.provider() == prepared.caller() || prepared.attachment_count as usize != proof.namespace_move().map_or(0, |ns| 2 + ns.plan().moved_extra_count())
        || proof.namespace_move().is_none()
        || prepared.attachments().next() != Some((proof.permit(), shared::kernel_abi::TransferMode::Move, Rights::NONE))
        || prepared.attachments().nth(1) != proof.namespace_move().map(|ns|
            (ns.object(), shared::kernel_abi::TransferMode::Move, Rights::from_bits(ns.plan().namespace_rights())))
    { return Err(KernelStatus::UnsupportedOperation); }
    for (index, initial) in proof.initial_moves().enumerate() {
        if prepared.attachments().nth(2 + index) != Some((initial.object,
            shared::kernel_abi::TransferMode::Move, initial.grant.bounds.rights)) {
            return Err(KernelStatus::InvalidDescriptor);
        }
    }
    Ok(())
}

fn validate_namespace_start_prepared(prepared: &PreparedCallerInvocation, namespace: ObjectRef, request:InvocationRequest) -> Result<(), KernelStatus> {
    if namespace.kind != HandleType::Namespace || prepared.bulk_terminal_disposition() != BulkTerminalDisposition::NoBulk
        || prepared.mode() != InvokeMode::Start || prepared.has_own_guard()
        || !matches!(prepared.attachment_count, 1 | 2 | 6)
        || prepared.publication().interface_id != shared::namespace::INTERFACE_ID
        || prepared.publication().interface_revision != shared::namespace::INTERFACE_REVISION
        || prepared.publication().operation_set_id != shared::namespace::OPERATION_SET_ID
    { return Err(KernelStatus::UnsupportedOperation); }
    let mut attachments = prepared.attachments();
    if shared::namespace::user_actions::is_operation(request.operation){
        if !shared::namespace::user_actions::request_shape(request.operation,request.inline_count,request.inline,request.descriptor_word_count,request.attachment_count){return Err(KernelStatus::InvalidDescriptor);}
        for(i,(object,mode,rights))in attachments.enumerate(){
            let kind=match i{0=>HandleType::Namespace,1=>HandleType::Buffer,2=>HandleType::ByteSource,3|4=>HandleType::ByteSink,_=>HandleType::ServiceReference};
            if object.kind!=kind||(i==0&&object!=namespace)||mode!=if i<2{TransferMode::Borrow}else{TransferMode::Move}
                ||rights!=Rights::from_bits(if i==0{0}else if i==1{1}else{3}){return Err(KernelStatus::InvalidDescriptor);}
        }return Ok(());
    }
    if prepared.attachment_count == 1 {
        return if attachments.next() == Some((namespace, shared::kernel_abi::TransferMode::Borrow, Rights::NONE))
            && attachments.next().is_none() {
            Ok(())
        } else {
            Err(KernelStatus::InvalidDescriptor)
        };
    }
    if !matches!(attachments.next(), Some((object, shared::kernel_abi::TransferMode::Borrow, rights))
        if object.kind == HandleType::Buffer && rights == crate::capability::BUFFER_READ)
        || attachments.next() != Some((namespace, shared::kernel_abi::TransferMode::Borrow, Rights::NONE))
        || attachments.next().is_some()
    { return Err(KernelStatus::InvalidDescriptor); }
    Ok(())
}

fn validate_control_start_prepared(prepared:&PreparedCallerInvocation)->Result<(),KernelStatus>{
    if prepared.bulk_terminal_disposition()!=BulkTerminalDisposition::NoBulk||prepared.attachment_count>2{return Err(KernelStatus::UnsupportedOperation);}
    let mut a=prepared.attachments();
    if prepared.attachment_count == 1 && prepared.attachments().next().is_some_and(|(o,_,_)| o.kind == HandleType::ServiceReference) { return Ok(()); }
    if let Some((o,m,r))=a.next(){if o.kind!=HandleType::Buffer||m!=shared::kernel_abi::TransferMode::Borrow||r!=crate::capability::BUFFER_READ{return Err(KernelStatus::UnsupportedOperation);}}
    if let Some((o,m,r))=a.next(){if o.kind!=HandleType::Source||m!=shared::kernel_abi::TransferMode::Move||r!=Rights::NONE{return Err(KernelStatus::UnsupportedOperation);}}
    Ok(())
}

pub(crate) fn invocation_request_from_cap(
    request: CapInvokeRequest,
    expected_interface_revision: u32,
) -> InvocationRequest {
    let mut inline = [0; MAX_INLINE_WORDS as usize];
    inline[..request.inline_words.len()].copy_from_slice(&request.inline_words);
    InvocationRequest {
        expected_interface_revision,
        operation: request.control.operation(),
        inline_count: request.control.inline_count(),
        inline,
        descriptor_word_count: 0,
        descriptor_words: [0; MAX_DESCRIPTOR_WORDS as usize],
        attachment_count: request.control.attachment_count(),
    }
}

pub(crate) fn minted_revocation(now: Deadline) -> RevocationStamp {
    RevocationStamp::new(1, u64::from(now.clock_epoch))
}

fn trap_handle<const THREADS: usize>(
    handle: RawHandle,
    wakes: WakeBatch<THREADS>,
) -> CapInvokeCommit<THREADS> {
    CapInvokeCommit {
        result: TrapResultWords {
            words: [KernelStatus::Success as u64, handle.raw(), 0, 0],
        },
        wakes,
    }
}

fn trap_receive<const THREADS: usize>(
    reply: RawHandle,
    envelope_bytes: usize,
    wakes: WakeBatch<THREADS>,
) -> CapInvokeCommit<THREADS> {
    CapInvokeCommit {
        result: TrapResultWords {
            words: [
                KernelStatus::Success as u64,
                reply.raw(),
                envelope_bytes as u64,
                0,
            ],
        },
        wakes,
    }
}

fn trap_status<const THREADS: usize>(status: KernelStatus) -> CapInvokeCommit<THREADS> {
    trap_status_with_wakes(status, WakeBatch::new())
}

fn trap_status_with_wakes<const THREADS: usize>(
    status: KernelStatus,
    wakes: WakeBatch<THREADS>,
) -> CapInvokeCommit<THREADS> {
    CapInvokeCommit {
        result: TrapResultWords {
            words: [status as u64, 0, 0, 0],
        },
        wakes,
    }
}

fn map_grant_use_error(error: GrantUseError) -> KernelStatus {
    match error {
        GrantUseError::ClockEpochMismatch => KernelStatus::ClockEpochMismatch,
        GrantUseError::DeadlineExceeded => KernelStatus::DeadlineExceeded,
        GrantUseError::RightsDenied | GrantUseError::BudgetExceeded | GrantUseError::Revoked => {
            KernelStatus::OperationDenied
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::endpoint::{EndpointAuthority, ENDPOINT_WAIT_RECEIVE};
    use crate::lifecycle::{ExitOperationId, TerminationActor, TerminationCause};
    use crate::objects::ObjectAuthority;
    use crate::wait::WaitEvent;
    use core::cell::Cell;
    use shared::kernel_abi::{
        decode_request, AbsoluteDeadline, CapInvokeControl, DecodedKernelRequest, HandleAttachment,
        InvocationDescriptorHeader, OperationId, TransferMode, TrapRequestWords, WaitArguments,
        WaitControlWord, WaitOperation, WaitSpec as WireWaitSpec, KERNEL_ABI_REVISION,
        MAX_INVOCATION_DESCRIPTOR_BYTES, META_OPERATION_CLOSE,
    };

    type Endpoints = EndpointArena<2, 2>;
    type Invocations = InvocationArena<6>;
    type Replies = ReplyArena<4>;
    type Core = WaitCore<2, 10, 8>;
    type Table = HandleTable<8>;
    type BoundedEndpoints = EndpointArena<1, 4>;
    type BoundedInvocations = InvocationArena<8>;
    type BoundedReplies = ReplyArena<4>;
    type BoundedCore = WaitCore<4, 16, 16>;
    type Life = crate::lifecycle::StartCommitAuthority<
        2,
        2,
        2,
        4,
        2,
        2,
        crate::lifecycle::NoopPublication,
        // host 测试小页池（2 AS × 17 页推导），不得继承 production 默认容量。
        34,
    >;

    fn policy_decision() -> InvocationPolicyDecision {
        InvocationPolicyDecision {
            operation_units: 2,
            maximum_call_ticks: 1_000,
            reservation: InvocationBudgetSet::new(10, 1, 64, 1),
            per_origin_outstanding_limit: 8,
            per_origin_budget_limit: InvocationBudgetSet::new(80, 8, 512, 8),
            maximum_delegation_depth: 4,
            bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
        }
    }

    fn policy_authorization() -> InvocationPolicyAuthorization {
        InvocationPolicyAuthorization {
            decision: policy_decision(),
            policy_set_digest: PolicySetDigest::from_authority([0xA5; 32]),
        }
    }

    struct Policy;

    impl InterfacePolicyAccess for Policy {
        fn authorize(
            &self,
            publication: EndpointPublication,
            request: InvocationRequest,
            attachments: &[TransferRequest],
            mode: InvokeMode,
            _call_kind: InvocationCallKind,
        ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
            if publication.operation_set_id == 7
                && request.operation == OperationId(42)
                && request.inline_count == 1
                && attachments.is_empty()
                && matches!(mode, InvokeMode::Start | InvokeMode::Send)
            {
                Ok(policy_authorization())
            } else {
                Err(KernelStatus::UnsupportedOperation)
            }
        }
    }

    struct SnapshotIdentities([crate::lifecycle::SealedCaller; 2]);

    impl CallerIdentityAccess for SnapshotIdentities {
        fn sealed_caller(
            &self,
            process: ObjectRef,
        ) -> Result<crate::lifecycle::SealedCaller, KernelStatus> {
            self.0
                .iter()
                .copied()
                .find(|identity| process == identity.process)
                .ok_or(KernelStatus::InvalidHandle)
        }
    }

    struct NoExternalObjects;

    impl ObjectAccess for NoExternalObjects {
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
            Err(KernelStatus::WrongHandleType)
        }

        fn release(&mut self, _object: ObjectRef) {
            debug_assert!(
                false,
                "zero-attachment test must not release external objects"
            );
        }
    }

    fn start_live(life: &mut Life, package: u64) -> ObjectRef {
        use crate::lifecycle::{testutil, AssemblyRevision, LaunchOperationId};
        use shared::kernel_abi::HandleType;
        let launch = LaunchOperationId::new(package).unwrap();
        let assembly = AssemblyRevision::new(60).unwrap();
        let authority = life
            .mint_launch_authority(testutil::fixture_scope(package))
            .unwrap();
        let space = life
            .mint_sealed_address_space(testutil::fixture_layout(launch, assembly))
            .unwrap();
        let words = testutil::fixture_words(launch, assembly, package);
        let mut source: HandleTable<4> = HandleTable::new();
        let prepared =
            testutil::prepare_launch(life, &mut source, authority, space, &words).unwrap();
        let permit =
            testutil::resolve_ref(&source, prepared.permit, HandleType::StartPermit).unwrap();
        let plan = life
            .start_commit_preflight(
                &mut source,
                permit,
                &mut NoExternalObjects,
                Deadline::new(50, 3),
            )
            .unwrap();
        life.commit_start(&mut source, plan);
        testutil::resolve_ref(&source, prepared.process, HandleType::Process).unwrap()
    }

    struct AttachmentObjects {
        revocation: RevocationStamp,
        buffer: ObjectRef,
        bytes: [u8; MAX_INVOCATION_DESCRIPTOR_BYTES as usize],
        len: usize,
        retains: usize,
        releases: usize,
        reads: Cell<usize>,
        bulk_invocation: Option<ObjectRef>,
    }

    impl AttachmentObjects {
        fn new(buffer: ObjectRef, words: &[u64], attachments: &[HandleAttachment]) -> Self {
            Self::new_inner(buffer, words, attachments, None)
        }

        fn new_delegated(buffer: ObjectRef, parent: RawHandle) -> Self {
            Self::new_inner(buffer, &[], &[], Some(parent))
        }

        fn new_guarded(buffer: ObjectRef, reply: RawHandle) -> Self {
            let mut object = Self::new_delegated(buffer, reply);
            object.bytes[6..8].copy_from_slice(
                &shared::kernel_abi::INVOCATION_DESCRIPTOR_OWN_GUARD.to_le_bytes(),
            );
            object
        }

        fn new_inner(
            buffer: ObjectRef,
            words: &[u64],
            attachments: &[HandleAttachment],
            parent: Option<RawHandle>,
        ) -> Self {
            let mut bytes = [0; MAX_INVOCATION_DESCRIPTOR_BYTES as usize];
            let words_offset = if words.is_empty() {
                0
            } else {
                InvocationDescriptorHeader::BYTE_LEN
            };
            let after_words = InvocationDescriptorHeader::BYTE_LEN + words.len() * 8;
            let attachments_offset = if attachments.is_empty() {
                0
            } else {
                after_words
            };
            let len = after_words + attachments.len() * HandleAttachment::BYTE_LEN;
            let header = InvocationDescriptorHeader {
                abi_revision: KERNEL_ABI_REVISION,
                header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
                flags: if parent.is_some() {
                    shared::kernel_abi::INVOCATION_DESCRIPTOR_DELEGATED
                } else {
                    0
                },
                word_count: words.len() as u16,
                attachment_count: attachments.len() as u16,
                words_offset: words_offset as u32,
                attachments_offset: attachments_offset as u32,
                total_bytes: len as u32,
                context_handle_low: parent.map_or(0, |handle| handle.raw() as u32),
                context_handle_high: parent.map_or(0, |handle| (handle.raw() >> 32) as u32),
            };
            bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
            for (index, word) in words.iter().enumerate() {
                let offset = words_offset + index * 8;
                bytes[offset..offset + 8].copy_from_slice(&word.to_le_bytes());
            }
            for (index, attachment) in attachments.iter().enumerate() {
                let offset = attachments_offset + index * HandleAttachment::BYTE_LEN;
                bytes[offset..offset + HandleAttachment::BYTE_LEN]
                    .copy_from_slice(&attachment.to_le_bytes());
            }
            Self {
                revocation: RevocationStamp::new(50, 1),
                buffer,
                bytes,
                len,
                retains: 0,
                releases: 0,
                reads: Cell::new(0),
                bulk_invocation: None,
            }
        }
    }

    impl ObjectAccess for AttachmentObjects {
        fn current_revocation(&self, _object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
            Ok(self.revocation)
        }

        fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
            if object == self.buffer {
                Ok(self.len)
            } else {
                Err(KernelStatus::WrongHandleType)
            }
        }

        fn read_buffer_exact(
            &self,
            object: ObjectRef,
            output: &mut [u8],
        ) -> Result<(), KernelStatus> {
            if object != self.buffer || output.len() != self.len {
                return Err(KernelStatus::InvalidDescriptor);
            }
            output.copy_from_slice(&self.bytes[..self.len]);
            self.reads.set(self.reads.get() + 1);
            Ok(())
        }

        fn ipc_bulk_buffer_for_invocation(
            &self,
            invocation: ObjectRef,
        ) -> Result<Option<ObjectRef>, KernelStatus> {
            Ok(
                (self.bulk_invocation == Some(invocation))
                    .then_some(object(HandleType::Buffer, 99)),
            )
        }

        fn retain(&mut self, _object: ObjectRef) -> Result<(), KernelStatus> {
            self.retains += 1;
            Ok(())
        }

        fn release(&mut self, _object: ObjectRef) {
            self.releases += 1;
        }
    }

    struct RecordingReceiveSink {
        fail_prepare: bool,
        prepared: bool,
        published: bool,
        encoded: [u8; shared::kernel_abi::RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES],
        encoded_len: usize,
    }

    impl RecordingReceiveSink {
        fn new(fail_prepare: bool) -> Self {
            Self {
                fail_prepare,
                prepared: false,
                published: false,
                encoded: [0; shared::kernel_abi::RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES],
                encoded_len: 0,
            }
        }
    }

    impl ReceiveEnvelopeSink for RecordingReceiveSink {
        fn prepare(&mut self, encoded: &[u8]) -> Result<(), KernelStatus> {
            assert!(!self.prepared && !self.published);
            self.prepared = true;
            self.encoded[..encoded.len()].copy_from_slice(encoded);
            self.encoded_len = encoded.len();
            if self.fail_prepare {
                Err(KernelStatus::InvalidUserBuffer)
            } else {
                Ok(())
            }
        }

        fn publish(&mut self, revision: [u8; 4]) {
            assert!(self.prepared && !self.published);
            assert_eq!(revision, self.encoded[..4]);
            self.published = true;
        }
    }

    struct AttachmentPolicy;

    impl InterfacePolicyAccess for AttachmentPolicy {
        fn authorize(
            &self,
            publication: EndpointPublication,
            request: InvocationRequest,
            attachments: &[TransferRequest],
            _mode: InvokeMode,
            _call_kind: InvocationCallKind,
        ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
            if publication.operation_set_id == 7
                && request.operation == OperationId(42)
                && request.descriptor_word_count == 1
                && request.descriptor_words[0] == 0xBEEF
                && request.attachment_count as usize == attachments.len()
                && !attachments.is_empty()
            {
                Ok(policy_authorization())
            } else {
                Err(KernelStatus::UnsupportedOperation)
            }
        }
    }

    struct DescriptorOnlyPolicy {
        word_count: u8,
        words: [u64; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
        requires_bulk: bool,
    }

    impl DescriptorOnlyPolicy {
        fn new(words: &[u64], requires_bulk: bool) -> Self {
            let mut expected = [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize];
            expected[..words.len()].copy_from_slice(words);
            Self {
                word_count: words.len() as u8,
                words: expected,
                requires_bulk,
            }
        }
    }

    impl InterfacePolicyAccess for DescriptorOnlyPolicy {
        fn authorize(
            &self,
            publication: EndpointPublication,
            request: InvocationRequest,
            attachments: &[TransferRequest],
            mode: InvokeMode,
            _call_kind: InvocationCallKind,
        ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
            if publication.operation_set_id != 7
                || request.operation != OperationId(42)
                || request.inline_count != 1
                || request.descriptor_word_count != self.word_count
                || request.descriptor_words[..self.word_count as usize]
                    != self.words[..self.word_count as usize]
                || request.attachment_count != 0
                || !attachments.is_empty()
                || !matches!(mode, InvokeMode::Start | InvokeMode::Send)
            {
                return Err(KernelStatus::UnsupportedOperation);
            }
            let mut authorization = policy_authorization();
            if self.requires_bulk {
                authorization.decision.bulk_terminal_disposition =
                    BulkTerminalDisposition::ReturnOnAnyTerminal;
            }
            Ok(authorization)
        }
    }

    #[cfg(feature = "c4-memory-import")]
    struct OrdinaryAttachmentPolicy;
    #[cfg(feature = "c4-memory-import")]
    impl InterfacePolicyAccess for OrdinaryAttachmentPolicy {
        fn authorize(
            &self,
            publication: EndpointPublication,
            request: InvocationRequest,
            attachments: &[TransferRequest],
            mode: InvokeMode,
            kind: InvocationCallKind,
        ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
            if publication.interface_revision
                != shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION
                || request.operation
                    != shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_ORDINARY_BEGIN
                || request.descriptor_word_count != 3
                || request.attachment_count != 2
                || attachments.len() != 2
                || mode != InvokeMode::Start
                || kind != InvocationCallKind::Own
            {
                return Err(KernelStatus::UnsupportedOperation);
            }
            let phase = shared::memory_service::MmOrdinaryPhase::from_raw(request.descriptor_words[0])
                .ok_or(KernelStatus::UnsupportedOperation)?;
            if !phase.is_chunk()
                && phase != shared::memory_service::MmOrdinaryPhase::SourceMove
                && phase != shared::memory_service::MmOrdinaryPhase::EnvironmentView
            {
                return Err(KernelStatus::UnsupportedOperation);
            }
            let mut authorization = policy_authorization();
            if phase.is_chunk() {
                authorization.decision.bulk_terminal_disposition =
                    BulkTerminalDisposition::ReturnOnAnyTerminal;
            }
            Ok(authorization)
        }
    }

    struct BulkAttachmentPolicy;

    impl InterfacePolicyAccess for BulkAttachmentPolicy {
        fn authorize(
            &self,
            publication: EndpointPublication,
            request: InvocationRequest,
            attachments: &[TransferRequest],
            mode: InvokeMode,
            call_kind: InvocationCallKind,
        ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
            let mut authorization =
                AttachmentPolicy.authorize(publication, request, attachments, mode, call_kind)?;
            authorization.decision.bulk_terminal_disposition =
                BulkTerminalDisposition::ReturnOnAnyTerminal;
            Ok(authorization)
        }
    }

    fn object(kind: HandleType, slot: u32) -> ObjectRef {
        ObjectRef::new(kind, slot, 1).unwrap()
    }

    fn publication_for(package: u64) -> crate::endpoint::EndpointPublication {
        crate::endpoint::EndpointPublication {
            package_instance_id: [package, 0],
            workspace_id: [20, 0],
            interface_id: [5, 6],
            interface_revision: 3,
            operation_set_id: 7,
            invocation_policy_id: 8,
        }
    }

    fn grant(rights: Rights, deadline: Deadline, revocation: RevocationStamp) -> GrantCeiling {
        GrantCeiling::new(GrantBounds::new(rights, deadline, 16, 1), revocation)
    }

    fn request() -> InvocationRequest {
        InvocationRequest {
            expected_interface_revision: 3,
            operation: OperationId(42),
            inline_count: 1,
            inline: [0xCAFE, 0],
            descriptor_word_count: 0,
            descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],
            attachment_count: 0,
        }
    }

    fn invoke_request(caller: ObjectRef, endpoint: RawHandle, epoch: u64) -> InvokeStartRequest {
        InvokeStartRequest {
            caller,
            endpoint,
            request: request(),
            descriptor: RawHandle::INVALID,
            deadline: Deadline::new(100, 1),
            invocation_revocation: RevocationStamp::new(30, epoch),
        }
    }

    fn attachment(handle: RawHandle, mode: TransferMode) -> HandleAttachment {
        HandleAttachment {
            handle,
            rights: Rights::from_bits(1).bits(),
            deadline_ticks: 100,
            operation_budget_ceiling: 16,
            deadline_epoch: 1,
            transfer_mode: mode as u8,
            delegation_depth: 1,
            reserved: 0,
        }
    }

    fn attached_invoke_request(
        caller: ObjectRef,
        endpoint: RawHandle,
        epoch: u64,
        descriptor: RawHandle,
        attachment_count: u8,
    ) -> InvokeStartRequest {
        let mut request = invoke_request(caller, endpoint, epoch);
        request.descriptor = descriptor;
        request.request.attachment_count = attachment_count;
        request
    }

    #[test]
    fn invocation_grant_digest_binds_authority_but_not_secret_payload_words() {
        let mut table = Table::new();
        let endpoint_object = object(HandleType::Endpoint, 40);
        let endpoint_revocation = RevocationStamp::new(20, 1);
        let endpoint_handle = table
            .issue(
                endpoint_object,
                grant(
                    Rights::from_bits(ENDPOINT_INVOKE.bits() | ENDPOINT_SEND.bits()),
                    Deadline::new(200, 1),
                    endpoint_revocation,
                ),
            )
            .unwrap();
        let descriptor = table
            .issue(
                object(HandleType::Buffer, 41),
                grant(
                    Rights::from_bits(1),
                    Deadline::new(200, 1),
                    RevocationStamp::new(21, 1),
                ),
            )
            .unwrap();
        let source = table
            .issue(
                object(HandleType::File, 42),
                grant(
                    Rights::from_bits(1),
                    Deadline::new(200, 1),
                    RevocationStamp::new(22, 1),
                ),
            )
            .unwrap();
        let endpoint = *table
            .resolve(endpoint_handle, HandleType::Endpoint, ENDPOINT_INVOKE)
            .unwrap();
        let mut invocation_request = request();
        invocation_request.descriptor_word_count = 1;
        invocation_request.descriptor_words[0] = 0xDEAD_BEEF;
        invocation_request.attachment_count = 1;
        let transfer = TransferRequest {
            source,
            mode: TransferMode::Delegate,
            requested: GrantBounds::new(Rights::from_bits(1), Deadline::new(100, 1), 8, 0),
        };
        let digest = |endpoint_epoch, required_right, request, transfer, policy, policy_digest| {
            invocation_grant_digest(
                &table,
                endpoint,
                endpoint_epoch,
                endpoint_revocation,
                required_right,
                descriptor,
                publication_for(30),
                request,
                &[transfer],
                InvokeMode::Start,
                Deadline::new(100, 1),
                Deadline::new(200, 1),
                RevocationStamp::new(30, 1),
                policy,
                policy_digest,
                None,
            )
            .unwrap()
        };
        let baseline = digest(
            7,
            ENDPOINT_INVOKE,
            invocation_request,
            transfer,
            policy_decision(),
            PolicySetDigest::from_authority([0xA5; 32]),
        );
        for changed in [Deadline::new(199, 1), Deadline::new(200, 2)] {
            assert_ne!(
                invocation_grant_digest(
                    &table,
                    endpoint,
                    7,
                    endpoint_revocation,
                    ENDPOINT_INVOKE,
                    descriptor,
                    publication_for(30),
                    invocation_request,
                    &[transfer],
                    InvokeMode::Start,
                    Deadline::new(100, 1),
                    changed,
                    RevocationStamp::new(30, 1),
                    policy_decision(),
                    PolicySetDigest::from_authority([0xA5; 32]),
                    None,
                )
                .unwrap(),
                baseline
            );
        }

        let mut different_payload = invocation_request;
        different_payload.inline[0] ^= u64::MAX;
        different_payload.descriptor_words[0] ^= u64::MAX;
        assert_eq!(
            digest(
                7,
                ENDPOINT_INVOKE,
                different_payload,
                transfer,
                policy_decision(),
                PolicySetDigest::from_authority([0xA5; 32]),
            ),
            baseline
        );
        assert_ne!(
            digest(
                8,
                ENDPOINT_INVOKE,
                invocation_request,
                transfer,
                policy_decision(),
                PolicySetDigest::from_authority([0xA5; 32]),
            ),
            baseline
        );
        assert_ne!(
            digest(
                7,
                ENDPOINT_SEND,
                invocation_request,
                transfer,
                policy_decision(),
                PolicySetDigest::from_authority([0xA5; 32]),
            ),
            baseline
        );
        let mut different_operation = invocation_request;
        different_operation.operation = OperationId(43);
        assert_ne!(
            digest(
                7,
                ENDPOINT_INVOKE,
                different_operation,
                transfer,
                policy_decision(),
                PolicySetDigest::from_authority([0xA5; 32]),
            ),
            baseline
        );
        let mut narrower_transfer = transfer;
        narrower_transfer.requested.operation_budget_ceiling = 7;
        assert_ne!(
            digest(
                7,
                ENDPOINT_INVOKE,
                invocation_request,
                narrower_transfer,
                policy_decision(),
                PolicySetDigest::from_authority([0xA5; 32]),
            ),
            baseline
        );
        let mut narrower_budget = policy_decision();
        narrower_budget.reservation.cpu_ticks -= 1;
        assert_ne!(
            digest(
                7,
                ENDPOINT_INVOKE,
                invocation_request,
                transfer,
                narrower_budget,
                PolicySetDigest::from_authority([0xA5; 32]),
            ),
            baseline
        );
        let mut different_disposition = policy_decision();
        different_disposition.bulk_terminal_disposition =
            BulkTerminalDisposition::ReturnOnAnyTerminal;
        assert_ne!(
            digest(
                7,
                ENDPOINT_INVOKE,
                invocation_request,
                transfer,
                different_disposition,
                PolicySetDigest::from_authority([0xA5; 32]),
            ),
            baseline
        );
        assert_ne!(
            digest(
                7,
                ENDPOINT_INVOKE,
                invocation_request,
                transfer,
                policy_decision(),
                PolicySetDigest::from_authority([0xA6; 32]),
            ),
            baseline
        );
    }

    fn setup_endpoint(
        endpoints: &mut Endpoints,
        waits: &mut Core,
        caller_table: &mut Table,
        provider_table: &mut Table,
        provider: ObjectRef,
        life: &Life,
    ) -> (ObjectRef, RawHandle, RawHandle) {
        let mut authority = EndpointAuthority::new(endpoints, waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        let endpoint_revocation = authority.current_revocation(endpoint).unwrap();
        let identity = life.sealed_caller(provider).unwrap();
        authority
            .publish_fixture(
                endpoint,
                provider,
                publication_for(identity.package_instance.raw()),
            )
            .unwrap();
        let provider_rights =
            Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits());
        let provider_handle = provider_table
            .issue(
                endpoint,
                grant(provider_rights, Deadline::new(200, 1), endpoint_revocation),
            )
            .unwrap();
        authority.retain(endpoint).unwrap();
        let caller_handle = caller_table
            .issue(
                endpoint,
                grant(ENDPOINT_INVOKE, Deadline::new(200, 1), endpoint_revocation),
            )
            .unwrap();
        (endpoint, caller_handle, provider_handle)
    }

    fn setup_bounded_endpoint(
        endpoints: &mut BoundedEndpoints,
        waits: &mut BoundedCore,
        caller_table: &mut Table,
        provider_table: &mut Table,
        provider: ObjectRef,
        life: &Life,
    ) -> (ObjectRef, RawHandle, RawHandle) {
        let mut authority = EndpointAuthority::new(endpoints, waits);
        let endpoint = authority.create_unpublished(provider, 4).unwrap();
        let endpoint_revocation = authority.current_revocation(endpoint).unwrap();
        let identity = life.sealed_caller(provider).unwrap();
        authority
            .publish_fixture(
                endpoint,
                provider,
                publication_for(identity.package_instance.raw()),
            )
            .unwrap();
        let provider_rights =
            Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits());
        let provider_handle = provider_table
            .issue(
                endpoint,
                grant(provider_rights, Deadline::new(200, 1), endpoint_revocation),
            )
            .unwrap();
        authority.retain(endpoint).unwrap();
        let caller_handle = caller_table
            .issue(
                endpoint,
                grant(ENDPOINT_INVOKE, Deadline::new(200, 1), endpoint_revocation),
            )
            .unwrap();
        (endpoint, caller_handle, provider_handle)
    }

    fn bounded_invoke(
        ipc: &mut IpcAuthority<'_, 1, 4, 8, 4, 4, 16, 16>,
        caller_table: &mut Table,
        provider_table: &mut Table,
        life: &Life,
        caller: ObjectRef,
        endpoint: RawHandle,
        deadline_ticks: u64,
        revocation_epoch: u64,
    ) -> InvokeStartResult<4> {
        let mut request = invoke_request(caller, endpoint, revocation_epoch);
        request.deadline = Deadline::new(deadline_ticks, 1);
        ipc.invoke_start(
            caller_table,
            provider_table,
            &mut NoExternalObjects,
            &Policy,
            life,
            request,
            Deadline::new(1, 1),
        )
        .unwrap()
    }

    fn bounded_bulk_invoke(
        ipc: &mut IpcAuthority<'_, 1, 4, 8, 4, 4, 16, 16>,
        caller_table: &mut Table,
        provider_table: &mut Table,
        objects: &mut AttachmentObjects,
        life: &Life,
        caller: ObjectRef,
        endpoint: RawHandle,
        descriptor: RawHandle,
        deadline_ticks: u64,
        revocation_epoch: u64,
    ) -> InvokeStartResult<4> {
        let mut request =
            attached_invoke_request(caller, endpoint, revocation_epoch, descriptor, 1);
        request.deadline = Deadline::new(deadline_ticks, 1);
        let mut prepared = MaybeUninit::uninit();
        unsafe {
            ipc.prepare_invoke_start_bulk_into(
                caller_table,
                &mut InvocationPeerTable::Distinct(provider_table),
                objects,
                &BulkAttachmentPolicy,
                life,
                request,
                Deadline::new(1, 1),
                &mut None,
                prepared.as_mut_ptr(),
            )
            .unwrap();
        }
        let mut prepared = unsafe { prepared.assume_init() };
        let mut output = MaybeUninit::uninit();
        unsafe {
            ipc.commit_prepared_bulk_invoke_start_in_place(
                caller_table,
                &mut InvocationPeerTable::Distinct(provider_table),
                &mut prepared,
                output.as_mut_ptr(),
            );
            output.assume_init()
        }
    }

    fn terminalize_for_core_seam(
        ipc: &mut IpcAuthority<'_, 2, 2, 6, 4, 2, 10, 8>,
        caller_table: &Table,
        invocation_handle: RawHandle,
        attachment_count: u8,
    ) -> ObjectRef {
        let invocation = caller_table
            .resolve(
                invocation_handle,
                HandleType::Invocation,
                INVOCATION_TAKE_RESULT,
            )
            .unwrap()
            .object;
        let mut authority = InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits);
        let binding = authority.reply_binding(invocation).unwrap();
        authority
            .reply(
                invocation,
                binding.authority,
                Deadline::new(3, 1),
                9,
                [10, 11],
                attachment_count,
            )
            .unwrap();
        invocation
    }

    #[test]
    fn prepared_core_tokens_are_bounded_and_do_not_embed_authority_arenas() {
        assert!(core::mem::size_of::<PreparedInvokeStart<2>>() < 16 * 1024);
        assert!(core::mem::size_of::<PreparedTakeResult>() < 16 * 1024);
        assert!(core::mem::size_of::<PreparedInvocationClose>() < 16 * 1024);
    }

    #[test]
    fn reply_attempt_wrappers_delegate_to_in_place_seams() {
        let source = include_str!("ipc_core.rs");

        let prepare_start = source
            .find("    pub(crate) fn prepare_reply_attempt<")
            .expect("prepare_reply_attempt wrapper must exist");
        let prepare_into_start = source
            .find("    pub(crate) unsafe fn prepare_reply_attempt_into<")
            .expect("prepare_reply_attempt_into seam must exist");
        let prepare = &source[prepare_start..prepare_into_start];
        assert!(prepare.contains("let mut output = MaybeUninit::uninit();"));
        assert!(prepare.contains("self.prepare_reply_attempt_into("));
        assert!(prepare.contains("Ok(output.assume_init())"));

        let abort_start = source
            .find("    pub(crate) fn abort_reply_attempt<")
            .expect("abort_reply_attempt wrapper must exist");
        let abort_in_place_start = source
            .find("    pub(crate) unsafe fn abort_reply_attempt_in_place<")
            .expect("abort_reply_attempt_in_place seam must exist");
        let abort = &source[abort_start..abort_in_place_start];
        assert!(abort.contains("let mut prepared = prepared;"));
        assert!(abort.contains("self.abort_reply_attempt_in_place("));

        let commit_start = source
            .find("    pub(crate) fn commit_reply_terminal<")
            .expect("commit_reply_terminal wrapper must exist");
        let commit_in_place_start = source
            .find("    pub(crate) unsafe fn commit_reply_terminal_in_place<")
            .expect("commit_reply_terminal_in_place seam must exist");
        let commit = &source[commit_start..commit_in_place_start];
        assert!(commit.contains("let mut prepared = prepared;"));
        assert!(commit.contains("let mut output = MaybeUninit::uninit();"));
        assert!(commit.contains("self.commit_reply_terminal_in_place("));
        assert!(commit.contains("output.assume_init()"));
    }

    #[test]
    fn invoke_start_prepare_keeps_abort_and_generic_destroy_off_the_live_frame() {
        let source = include_str!("ipc_core.rs");
        let into_start = source
            .find("    pub(crate) unsafe fn prepare_invoke_start_into<")
            .expect("prepare_invoke_start_into coordinator must exist");
        let live_start = source
            .find("    unsafe fn prepare_invoke_start_live_into<")
            .expect("live Start prepare sibling must exist");
        let abort_start = source
            .find("    pub(crate) fn abort_invoke_start<")
            .expect("abort_invoke_start wrapper must exist");
        let coordinator = &source[into_start..live_start];
        assert!(coordinator.contains("prepare_invoke_start_live_into::<"));
        assert!(coordinator.contains("self.abort_created_caller_invocation("));
        assert!(coordinator.contains("#[inline(never)]"));
        assert!(!coordinator.contains("abort_unpublished_create("));
        assert!(!coordinator.contains("destroy_source("));
        let live = &source[live_start..abort_start];
        assert!(live.contains("prepare_caller_invocation_live_into::<"));
        assert!(live.contains("Some(BULK)"));
        assert!(live.contains("core::ptr::addr_of_mut!((*output).caller)"));
        assert!(!live.contains("Ok(PreparedCallerInvocation {"));
        assert!(!live.contains("abort_created_caller_invocation("));
        assert!(!live.contains("abort_unpublished_create("));
        assert!(!live.contains("destroy_source("));
        assert!(source.contains("fn prepare_caller_stage_request_attachments<"));
        assert!(source.contains("fn abort_created_request_attachments<"));
        assert!(source.contains("fn abort_created_caller_invocation<"));
    }

    #[test]
    fn prepared_start_capacity_fact_survives_only_the_actual_create_failure() {
        for bulk in [false, true] {
            let mut endpoints = Endpoints::new();
            let mut waits = Core::new();
            let mut invocations = Invocations::with_audit_capacity_for_test(1, &mut waits);
            let mut replies = Replies::new();
            let mut caller_table = Table::new();
            let mut provider_table = Table::new();
            let mut life = Life::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live(&mut life, 30);
            let provider = start_live(&mut life, 31);
            let (endpoint, caller_endpoint, _) = setup_endpoint(
                &mut endpoints,
                &mut waits,
                &mut caller_table,
                &mut provider_table,
                provider,
                &life,
            );
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            // An actual unpublished create consumes the sole cumulative admission even after abort.
            let first = ipc
                .prepare_invoke_start(
                    &mut caller_table,
                    &mut InvocationPeerTable::Distinct(&mut provider_table),
                    &mut NoExternalObjects,
                    &Policy,
                    &life,
                    invoke_request(caller, caller_endpoint, 1),
                    Deadline::new(1, 1),
                )
                .unwrap();
            ipc.abort_invoke_start(
                &mut caller_table,
                &mut InvocationPeerTable::Distinct(&mut provider_table),
                &mut NoExternalObjects,
                first,
            );
            let caller_before = caller_table.snapshot_id();
            let provider_before = provider_table.snapshot_id();
            let mut failure = None;
            for operation in [42, 43, 42] {
                let mut request = invoke_request(caller, caller_endpoint, 1);
                request.request.operation = OperationId(operation);
                let mut output = MaybeUninit::uninit();
                let result = unsafe {
                    if bulk {
                        ipc.prepare_invoke_start_bulk_into(
                            &mut caller_table,
                            &mut InvocationPeerTable::Distinct(&mut provider_table),
                            &mut NoExternalObjects,
                            &Policy,
                            &life,
                            request,
                            Deadline::new(2, 1),
                            &mut failure,
                            output.as_mut_ptr(),
                        )
                    } else {
                        ipc.prepare_invoke_start_into(
                            &mut caller_table,
                            &mut InvocationPeerTable::Distinct(&mut provider_table),
                            &mut NoExternalObjects,
                            &Policy,
                            &life,
                            request,
                            Deadline::new(2, 1),
                            &mut failure,
                            output.as_mut_ptr(),
                        )
                    }
                };
                if operation == 42 && !bulk {
                    assert_eq!(result, Err(KernelStatus::AuditUnavailable));
                    let fact = failure.unwrap();
                    assert_eq!(fact.capacity(), 1);
                    assert_eq!(fact.attempted_sequence(), 2);
                    assert_eq!(
                        InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
                            .revalidate_audit_capacity_failure(&fact),
                        Ok(())
                    );
                } else {
                    // The bulk entry cannot turn this NoBulk/no-attachment policy into an
                    // actual Invocation create, even when cumulative audit capacity is full.
                    assert_eq!(result, Err(KernelStatus::UnsupportedOperation));
                    assert_eq!(failure, None);
                }
                assert_eq!(caller_table.snapshot_id(), caller_before);
                assert_eq!(provider_table.snapshot_id(), provider_before);
                assert_eq!(
                    EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits)
                        .queue_len(endpoint),
                    Ok(0)
                );
                assert_eq!(
                    InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
                        .audit_occupancy(),
                    0
                );
            }
        }
    }

    #[test]
    fn prepared_invoke_start_future_failure_abort_and_commit_are_atomic() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let thread = ThreadKey::new(0, 1).unwrap();
        waits.bind_thread(thread).unwrap();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, _) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let source = EndpointAuthority::new(&mut endpoints, &mut waits)
            .resolve_wait_source(
                endpoint,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                ENDPOINT_REQUEST_AVAILABLE,
            )
            .unwrap();
        let source_before = waits.source_snapshot(source).unwrap();
        let caller_before = caller_table.snapshot_id();
        let provider_before = provider_table.snapshot_id();
        let WaitStart::Prepared(registering) = waits
            .prepare_wait(
                thread,
                &[WaitSpec {
                    source,
                    interests: ENDPOINT_REQUEST_AVAILABLE,
                    observed_sequence: source_before.0,
                    user_key: 0x51,
                }],
                Deadline::new(100, 1),
                Deadline::new(1, 1),
            )
            .unwrap()
        else {
            panic!("empty endpoint must admit a registering waiter")
        };
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let future_failure = {
            let mut peer = InvocationPeerTable::Distinct(&mut provider_table);
            ipc.prepare_invoke_start(
                &mut caller_table,
                &mut peer,
                &mut NoExternalObjects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 1),
                Deadline::new(1, 1),
            )
        };
        assert!(matches!(future_failure, Err(KernelStatus::OperationDenied)));
        assert_eq!(caller_table.snapshot_id(), caller_before);
        assert_eq!(provider_table.snapshot_id(), provider_before);
        assert_eq!(ipc.wait_core().source_snapshot(source), Ok(source_before));
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(0)
        );
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).audit_occupancy(),
            0
        );
        assert_eq!(
            ipc.wait_core_mut()
                .cancel_wait(registering, CancelCause::Cancelled),
            Ok(false)
        );

        let prepared = {
            let mut peer = InvocationPeerTable::Distinct(&mut provider_table);
            ipc.prepare_invoke_start(
                &mut caller_table,
                &mut peer,
                &mut NoExternalObjects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 2),
                Deadline::new(1, 1),
            )
            .unwrap()
        };
        assert!(prepared.wait_preview().wakes().as_slice().is_empty());
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(0)
        );
        {
            let mut peer = InvocationPeerTable::Distinct(&mut provider_table);
            ipc.abort_invoke_start(
                &mut caller_table,
                &mut peer,
                &mut NoExternalObjects,
                prepared,
            );
        }
        assert_eq!(caller_table.snapshot_id(), caller_before);
        assert_eq!(provider_table.snapshot_id(), provider_before);
        assert_eq!(ipc.wait_core().source_snapshot(source), Ok(source_before));
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).audit_occupancy(),
            0
        );

        let prepared = {
            let mut peer = InvocationPeerTable::Distinct(&mut provider_table);
            ipc.prepare_invoke_start(
                &mut caller_table,
                &mut peer,
                &mut NoExternalObjects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 3),
                Deadline::new(1, 1),
            )
            .unwrap()
        };
        let expected_wakes = *prepared.wait_preview().wakes();
        let started = {
            let mut peer = InvocationPeerTable::Distinct(&mut provider_table);
            ipc.commit_prepared_invoke_start(&mut caller_table, &mut peer, prepared)
        };
        assert_eq!(started.wakes, expected_wakes);
        assert!(caller_table
            .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .is_ok());
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(1)
        );
        assert_eq!(
            ipc.wait_core().source_snapshot(source).unwrap().0,
            source_before.0 + 1
        );
    }

    #[test]
    fn direct_control_borrow_keeps_original_custody_through_abort_reply_and_receive_failure() {
        for terminal in 0..4 {
            let mut endpoints = Endpoints::new();
            let mut waits = Core::new();
            let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
            let mut replies = Replies::new();
            let mut caller_table = Table::new();
            let mut provider_table = Table::new();
            let mut life = Life::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live(&mut life, 30);
            let provider = start_live(&mut life, 31);
            let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
                &mut endpoints, &mut waits, &mut caller_table, &mut provider_table, provider, &life);
            let mut objects = crate::buffer::BufferArena::<4, 256>::new();
            let control_object = objects.create(&[0x52; 192]).unwrap();
            let control = caller_table.issue(control_object, grant(
                crate::capability::BUFFER_READ, Deadline::new(200, 1),
                objects.current_revocation(control_object).unwrap())).unwrap();
            let mut record = attachment(control, TransferMode::Borrow);
            record.operation_budget_ceiling = 0;
            record.delegation_depth = 0;
            let wire = AttachmentObjects::new(object(HandleType::Buffer, 70), &[0xBEEF], &[record]);
            let descriptor_object = objects.create(&wire.bytes[..wire.len]).unwrap();
            let descriptor = caller_table.issue(descriptor_object, grant(
                crate::capability::BUFFER_READ, Deadline::new(200, 1),
                objects.current_revocation(descriptor_object).unwrap())).unwrap();
            let request = attached_invoke_request(caller, caller_endpoint, 1, descriptor, 1);
            let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let prepared = ipc.prepare_invoke_start(
                &mut caller_table, &mut InvocationPeerTable::Distinct(&mut provider_table),
                &mut objects, &AttachmentPolicy, &life, request, Deadline::new(1, 1)).unwrap();
            let invocation = prepared.caller_ref().invocation();
            assert_eq!(objects.reference_count(control_object), Ok(2));
            ipc.revalidate_prepared_invoke_start(&caller_table,
                &InvocationPeerTable::Distinct(&mut provider_table), &prepared).unwrap();
            if terminal == 0 {
                ipc.abort_invoke_start(&mut caller_table,
                    &mut InvocationPeerTable::Distinct(&mut provider_table), &mut objects, prepared);
                assert_eq!(objects.reference_count(control_object), Ok(1));
                assert!(borrowed_request_attachment(&provider_table, invocation).is_err());
                continue;
            }
            ipc.commit_prepared_invoke_start(&mut caller_table,
                &mut InvocationPeerTable::Distinct(&mut provider_table), prepared);
            if terminal == 3 { objects.revoke(control_object).unwrap(); }
            let now = Deadline::new(if terminal == 2 { 100 } else { 2 }, 1);
            let received = ipc.prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table, &objects, provider_endpoint, provider, now,
                RevocationStamp::new(91, 1)).unwrap();
            ipc.revalidate_bounded_receive(&provider_table, &objects, &received).unwrap();
            let result = ipc.commit_bounded_receive(&mut provider_table, &mut objects, received);
            if terminal == 1 {
                let ReceiveResult::Delivered { reply, attachment_count, .. } = result else {
                    panic!("control Borrow must be delivered by the original bounded Receive");
                };
                assert_eq!(attachment_count, 1);
                let (_, delivered, rights) = borrowed_request_attachment(&provider_table, invocation).unwrap();
                assert_eq!(rights, crate::capability::BUFFER_READ);
                assert_eq!(provider_table.resolve(delivered, HandleType::Buffer, rights).unwrap().object, control_object);
                let mut copied = [0; 192]; objects.read_buffer_exact(control_object, &mut copied).unwrap();
                assert_eq!(copied, [0x52; 192]);
                ipc.reply(&mut provider_table, &mut caller_table, &mut objects, reply,
                    ReplyRequest { provider, now: Deadline::new(3, 1),
                        provider_status: 0, inline: [0, 0], descriptor: RawHandle::INVALID,
                        attachment_count: 0 }).unwrap();
                assert!(provider_table.resolve(delivered, HandleType::Buffer, rights).is_err());
            } else {
                assert!(matches!(result, ReceiveResult::WouldBlock { .. }));
                let expected = if terminal == 2 { KernelStatus::DeadlineExceeded } else { KernelStatus::OperationDenied };
                assert_eq!(InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
                    .result(invocation).unwrap().transport, expected);
            }
            assert_eq!(objects.reference_count(control_object), Ok(1));
            assert!(borrowed_request_attachment(&provider_table, invocation).is_err());
        }
    }

    #[test]
    fn real_snapshot_zero_budget_borrow_aborts_and_returns_custody_after_reply() {
        struct SnapshotSource(ObjectRef);
        impl crate::buffer::ControlBufferSnapshotSource for SnapshotSource {
            fn copy_control_snapshot(
                &mut self,
                fact: crate::lifecycle::StartFact,
                local_va: u64,
                output: &mut [u8],
            ) -> Result<(), KernelStatus> {
                assert_eq!(fact.process, self.0);
                assert_eq!(local_va, 0x4000);
                assert_eq!(output.len(), 192);
                output.fill(0x52);
                Ok(())
            }
        }

        for abort in [true, false] {
            let mut endpoints = Endpoints::new();
            let mut waits = Core::new();
            let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
            let mut replies = Replies::new();
            let mut caller_table = Table::new();
            let mut provider_table = Table::new();
            let mut life = Life::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live(&mut life, 30);
            let provider = start_live(&mut life, 31);
            let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
                &mut endpoints, &mut waits, &mut caller_table, &mut provider_table, provider, &life);
            let self_handle = caller_table.issue(caller, GrantCeiling::new(
                GrantBounds::new(
                    Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER),
                    Deadline::new(300, 1), 1, 0),
                life.live_process_revocation(caller).unwrap())).unwrap();
            let mut objects = ObjectAuthority::<4, 256>::new();
            let words = crate::buffer::snapshot_control_buffer(
                &life, caller, &mut caller_table, &mut objects, &mut SnapshotSource(caller),
                CapInvokeRequest {
                    target: self_handle,
                    control: CapInvokeControl::new(
                        shared::kernel_abi::PROCESS_OPERATION_SNAPSHOT_CONTROL_BUFFER,
                        InvokeMode::Blocking, 2, 0).unwrap(),
                    deadline: AbsoluteDeadline::new(200, 1),
                    inline_words: [0x4000, 192],
                    descriptor: RawHandle::INVALID,
                }, Deadline::new(1, 1)).unwrap();
            let control = RawHandle::from_raw_unchecked(words[0]);
            let capability = *caller_table.resolve(control, HandleType::Buffer,
                crate::capability::BUFFER_READ).unwrap();
            let control_object = capability.object;
            assert_eq!(capability.grant.bounds, GrantBounds::new(
                crate::capability::BUFFER_READ, Deadline::new(200, 1), 0, 0));
            let mut record = attachment(control, TransferMode::Borrow);
            record.operation_budget_ceiling = 0;
            record.delegation_depth = 0;
            let mut invalid = record;
            invalid.operation_budget_ceiling = 1;
            let wire = AttachmentObjects::new(object(HandleType::Buffer, 70), &[0xBEEF], &[invalid]);
            let descriptor_object = objects.mint_buffer(&wire.bytes[..wire.len]).unwrap();
            let bad_descriptor = caller_table.issue(descriptor_object, grant(
                crate::capability::BUFFER_READ, Deadline::new(200, 1),
                objects.current_revocation(descriptor_object).unwrap())).unwrap();
            let wire = AttachmentObjects::new(object(HandleType::Buffer, 70), &[0xBEEF], &[record]);
            let descriptor_object = objects.mint_buffer(&wire.bytes[..wire.len]).unwrap();
            let descriptor = caller_table.issue(descriptor_object, grant(
                crate::capability::BUFFER_READ, Deadline::new(200, 1),
                objects.current_revocation(descriptor_object).unwrap())).unwrap();
            let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let caller_before = caller_table.snapshot_id();
            let provider_before = provider_table.snapshot_id();
            assert!(matches!(ipc.prepare_invoke_start(
                &mut caller_table, &mut InvocationPeerTable::Distinct(&mut provider_table),
                &mut objects, &AttachmentPolicy, &life,
                attached_invoke_request(caller, caller_endpoint, 1, bad_descriptor, 1),
                Deadline::new(1, 1)), Err(KernelStatus::UnsupportedOperation)));
            let request = attached_invoke_request(caller, caller_endpoint, 1, descriptor, 1);
            let mut rejected = MaybeUninit::uninit();
            let rejected_result = unsafe { ipc.prepare_invoke_start_bulk_into(
                &mut caller_table, &mut InvocationPeerTable::Distinct(&mut provider_table),
                &mut objects, &AttachmentPolicy, &life, request, Deadline::new(1, 1),
                &mut None, rejected.as_mut_ptr()) };
            assert!(matches!(rejected_result, Err(KernelStatus::UnsupportedOperation)));
            assert_eq!(caller_table.snapshot_id(), caller_before);
            assert_eq!(provider_table.snapshot_id(), provider_before);
            assert_eq!(objects.buffer_references(control_object), Ok(1));
            let prepared = ipc.prepare_invoke_start(
                &mut caller_table, &mut InvocationPeerTable::Distinct(&mut provider_table),
                &mut objects, &AttachmentPolicy, &life, request, Deadline::new(1, 1)).unwrap();
            let invocation = prepared.caller_ref().invocation();
            assert_eq!(objects.buffer_references(control_object), Ok(2));
            ipc.revalidate_prepared_invoke_start(&caller_table,
                &InvocationPeerTable::Distinct(&mut provider_table), &prepared).unwrap();
            if abort {
                ipc.abort_invoke_start(&mut caller_table,
                    &mut InvocationPeerTable::Distinct(&mut provider_table), &mut objects, prepared);
            } else {
                let caller_start = life.start_fact(caller).unwrap();
                let committed = ipc.commit_prepared_invoke_start(&mut caller_table,
                    &mut InvocationPeerTable::Distinct(&mut provider_table), prepared);
                assert_eq!(caller_table.resolve(committed.invocation, HandleType::Invocation,
                    Rights::NONE).unwrap().object, invocation);
                assert_ne!(caller_table.snapshot_id(), caller_before);
                assert_eq!(life.start_fact(caller).unwrap(), caller_start);
                let received = ipc.prepare_bounded_receive::<_, 8, 4, 6>(
                    &provider_table, &objects, provider_endpoint, provider, Deadline::new(2, 1),
                    RevocationStamp::new(91, 1)).unwrap();
                ipc.revalidate_bounded_receive(&provider_table, &objects, &received).unwrap();
                let ReceiveResult::Delivered { reply, attachment_count, .. } =
                    ipc.commit_bounded_receive(&mut provider_table, &mut objects, received)
                else { panic!("actual Snapshot control Borrow must be delivered"); };
                assert_eq!(attachment_count, 1);
                let (_, delivered, rights) = borrowed_request_attachment(&provider_table, invocation).unwrap();
                let delivered_cap = provider_table.resolve(delivered, HandleType::Buffer, rights).unwrap();
                assert_eq!(delivered_cap.object, control_object);
                assert_eq!(delivered_cap.grant.bounds.operation_budget_ceiling, 0);
                let mut copied = [0; 192]; objects.read_buffer_exact(control_object, &mut copied).unwrap();
                assert_eq!(copied, [0x52; 192]);
                ipc.reply(&mut provider_table, &mut caller_table, &mut objects, reply,
                    ReplyRequest { provider, now: Deadline::new(3, 1), provider_status: 0,
                        inline: [0, 0], descriptor: RawHandle::INVALID, attachment_count: 0 }).unwrap();
                assert!(provider_table.resolve(delivered, HandleType::Buffer, rights).is_err());
            }
            assert_eq!(objects.buffer_references(control_object), Ok(1));
            assert!(borrowed_request_attachment(&provider_table, invocation).is_err());
        }
    }

    #[test]
    fn prepared_bulk_invoke_start_uses_specialized_commit_and_aborts_future_failure() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let descriptor_object = object(HandleType::Buffer, 70);
        let bulk_object = object(HandleType::Buffer, 71);
        let descriptor = caller_table
            .issue(
                descriptor_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let bulk = caller_table
            .issue(
                bulk_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let records = [attachment(bulk, TransferMode::Borrow)];
        let mut objects = AttachmentObjects::new(descriptor_object, &[0xBEEF], &records);
        let request = attached_invoke_request(caller, caller_endpoint, 1, descriptor, 1);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);

        // The original direct Start entry remains a NoBulk mechanism and rejects before touching
        // the attachment source or either table.
        let caller_before = caller_table.snapshot_id();
        let provider_before = provider_table.snapshot_id();
        assert!(matches!(
            ipc.prepare_invoke_start(
                &mut caller_table,
                &mut InvocationPeerTable::Distinct(&mut provider_table),
                &mut objects,
                &AttachmentPolicy,
                &life,
                request,
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::UnsupportedOperation)
        ));
        assert_eq!(caller_table.snapshot_id(), caller_before);
        assert_eq!(provider_table.snapshot_id(), provider_before);
        assert_eq!(objects.retains, 0);

        let source = EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits)
            .resolve_wait_source(
                endpoint,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                ENDPOINT_REQUEST_AVAILABLE,
            )
            .unwrap();
        let source_before = ipc.wait_core().source_snapshot(source).unwrap();
        let thread = ThreadKey::new(0, 1).unwrap();
        ipc.wait_core_mut().bind_thread(thread).unwrap();
        let WaitStart::Prepared(registering) = ipc
            .wait_core_mut()
            .prepare_wait(
                thread,
                &[WaitSpec {
                    source,
                    interests: ENDPOINT_REQUEST_AVAILABLE,
                    observed_sequence: source_before.0,
                    user_key: 0x51,
                }],
                Deadline::new(100, 1),
                Deadline::new(1, 1),
            )
            .unwrap()
        else {
            panic!("empty endpoint must admit a registering waiter")
        };
        let failed_caller = caller_table.snapshot_id();
        let failed_provider = provider_table.snapshot_id();
        let mut failed = MaybeUninit::uninit();
        let failed_result = unsafe {
            ipc.prepare_invoke_start_bulk_into(
                &mut caller_table,
                &mut InvocationPeerTable::Distinct(&mut provider_table),
                &mut objects,
                &BulkAttachmentPolicy,
                &life,
                request,
                Deadline::new(1, 1),
                &mut None,
                failed.as_mut_ptr(),
            )
        };
        assert!(matches!(failed_result, Err(KernelStatus::OperationDenied)));
        assert_eq!(caller_table.snapshot_id(), failed_caller);
        assert_eq!(provider_table.snapshot_id(), failed_provider);
        assert_eq!(objects.retains, objects.releases);
        assert_eq!(ipc.wait_core().source_snapshot(source), Ok(source_before));
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(0)
        );
        assert_eq!(
            ipc.wait_core_mut()
                .cancel_wait(registering, CancelCause::Cancelled),
            Ok(false)
        );

        let mut output = MaybeUninit::uninit();
        unsafe {
            ipc.prepare_invoke_start_bulk_into(
                &mut caller_table,
                &mut InvocationPeerTable::Distinct(&mut provider_table),
                &mut objects,
                &BulkAttachmentPolicy,
                &life,
                request,
                Deadline::new(2, 1),
                &mut None,
                output.as_mut_ptr(),
            )
            .unwrap();
        }
        let mut prepared = unsafe { output.assume_init() };
        assert_eq!(prepared.caller_ref().attachments().count(), 1);
        assert_eq!(
            prepared.caller_ref().attachments().next(),
            Some((bulk_object, TransferMode::Borrow, Rights::from_bits(1)))
        );

        prepared.caller.bulk_terminal_disposition =
            BulkTerminalDisposition::RestoreOnProviderReplyElseRevoke;
        assert_eq!(
            ipc.revalidate_prepared_bulk_invoke_start(
                &caller_table,
                &InvocationPeerTable::Distinct(&mut provider_table),
                &prepared,
            ),
            Err(KernelStatus::StalePermit)
        );
        prepared.caller.bulk_terminal_disposition = BulkTerminalDisposition::ReturnOnAnyTerminal;

        // The NoBulk commit entry cannot consume the bulk token; the dedicated entry performs the
        // same visibility tail only after the lifecycle outer gate has completed its work.
        let generic_panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut output = MaybeUninit::uninit();
            unsafe {
                ipc.commit_prepared_invoke_start_in_place(
                    &mut caller_table,
                    &mut InvocationPeerTable::Distinct(&mut provider_table),
                    &mut prepared,
                    output.as_mut_ptr(),
                );
            }
        }));
        assert!(generic_panic.is_err());

        let mut output = MaybeUninit::uninit();
        unsafe {
            ipc.commit_prepared_bulk_invoke_start_in_place(
                &mut caller_table,
                &mut InvocationPeerTable::Distinct(&mut provider_table),
                &mut prepared,
                output.as_mut_ptr(),
            );
        }
        let started = unsafe { output.assume_init() };
        assert!(caller_table
            .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .is_ok());
        let ReceiveResult::Delivered {
            attachment_count,
            attachments,
            ..
        } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(3, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap()
        else {
            panic!("committed bulk Start must remain deliverable through the generic FIFO tail")
        };
        assert_eq!(attachment_count, 1);
        assert_eq!(
            provider_table
                .resolve(attachments[0], HandleType::Buffer, Rights::from_bits(1))
                .unwrap()
                .object,
            bulk_object
        );
    }

    #[test]
    fn prepared_invoke_start_binds_distinct_snapshot_and_same_process_exact_identity() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, _) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let source = EndpointAuthority::new(&mut endpoints, &mut waits)
            .resolve_wait_source(
                endpoint,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                ENDPOINT_REQUEST_AVAILABLE,
            )
            .unwrap();
        let source_before = waits.source_snapshot(source).unwrap();
        let caller_occupied = caller_table.occupied();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let prepared = {
            let mut peer = InvocationPeerTable::Distinct(&mut provider_table);
            ipc.prepare_invoke_start(
                &mut caller_table,
                &mut peer,
                &mut NoExternalObjects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 1),
                Deadline::new(1, 1),
            )
            .unwrap()
        };
        provider_table
            .issue(
                object(HandleType::Directory, 90),
                grant(
                    Rights::from_bits(1),
                    Deadline::new(200, 1),
                    RevocationStamp::new(90, 1),
                ),
            )
            .unwrap();
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut peer = InvocationPeerTable::Distinct(&mut provider_table);
            let _ = ipc.commit_prepared_invoke_start(&mut caller_table, &mut peer, prepared);
        }));
        assert!(failed.is_err());
        assert_eq!(caller_table.occupied(), caller_occupied);
        assert_eq!(ipc.wait_core().source_snapshot(source), Ok(source_before));
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(0)
        );

        let mut same_endpoints = Endpoints::new();
        let mut same_waits = Core::new();
        let mut same_invocations = Invocations::with_audit_capacity_for_test(64, &mut same_waits);
        let mut same_replies = Replies::new();
        let mut same_table = Table::new();
        let mut same_life = Life::new(crate::lifecycle::NoopPublication::new());
        let process = start_live(&mut same_life, 40);
        let mut endpoint_authority = EndpointAuthority::new(&mut same_endpoints, &mut same_waits);
        let same_endpoint = endpoint_authority.create_unpublished(process, 2).unwrap();
        let same_revocation = endpoint_authority
            .current_revocation(same_endpoint)
            .unwrap();
        endpoint_authority
            .publish_fixture(same_endpoint, process, publication_for(40))
            .unwrap();
        endpoint_authority.retain(same_endpoint).unwrap();
        let same_handle = same_table
            .issue(
                same_endpoint,
                grant(ENDPOINT_INVOKE, Deadline::new(200, 1), same_revocation),
            )
            .unwrap();
        let mut same_ipc = IpcAuthority::new(
            &mut same_endpoints,
            &mut same_invocations,
            &mut same_replies,
            &mut same_waits,
        );
        let mut same_peer = InvocationPeerTable::<8>::SameProcess;
        let same_prepared = same_ipc
            .prepare_invoke_start(
                &mut same_table,
                &mut same_peer,
                &mut NoExternalObjects,
                &Policy,
                &same_life,
                invoke_request(process, same_handle, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        assert_eq!(same_prepared.distinct_peer_table_snapshot, None);
        same_ipc.abort_invoke_start(
            &mut same_table,
            &mut same_peer,
            &mut NoExternalObjects,
            same_prepared,
        );

        let mut forged_endpoints = Endpoints::new();
        let mut forged_waits = Core::new();
        let mut forged_invocations =
            Invocations::with_audit_capacity_for_test(64, &mut forged_waits);
        let mut forged_replies = Replies::new();
        let mut forged_caller_table = Table::new();
        let mut forged_provider_table = Table::new();
        let forged_provider =
            ObjectRef::new(HandleType::Process, process.slot, process.generation + 1).unwrap();
        let mut forged_authority = EndpointAuthority::new(&mut forged_endpoints, &mut forged_waits);
        let forged_endpoint = forged_authority
            .create_unpublished(forged_provider, 2)
            .unwrap();
        let forged_revocation = forged_authority
            .current_revocation(forged_endpoint)
            .unwrap();
        forged_authority
            .publish_fixture(forged_endpoint, forged_provider, publication_for(40))
            .unwrap();
        forged_authority.retain(forged_endpoint).unwrap();
        let forged_handle = forged_caller_table
            .issue(
                forged_endpoint,
                grant(ENDPOINT_INVOKE, Deadline::new(200, 1), forged_revocation),
            )
            .unwrap();
        let forged_before = forged_caller_table.snapshot_id();
        let mut forged_ipc = IpcAuthority::new(
            &mut forged_endpoints,
            &mut forged_invocations,
            &mut forged_replies,
            &mut forged_waits,
        );
        let mut forged_peer = InvocationPeerTable::Distinct(&mut forged_provider_table);
        assert!(matches!(
            forged_ipc.prepare_invoke_start(
                &mut forged_caller_table,
                &mut forged_peer,
                &mut NoExternalObjects,
                &Policy,
                &same_life,
                invoke_request(process, forged_handle, 2),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(forged_caller_table.snapshot_id(), forged_before);
        assert_eq!(
            InvocationAuthority::new(&mut *forged_ipc.invocations, &mut *forged_ipc.waits,)
                .audit_occupancy(),
            0
        );
    }

    #[test]
    fn invocation_observation_uses_the_original_endpoint_lease_after_operation_timeout() {
        for lease_ticks in [100, 200] {
            let mut endpoints = Endpoints::new();
            let mut waits = Core::new();
            let thread = bind_thread(&mut waits);
            let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
            let mut replies = Replies::new();
            let mut caller_table = Table::new();
            let mut provider_table = Table::new();
            let mut life = Life::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live(&mut life, 30);
            let provider = start_live(&mut life, 31);
            let (_, caller_endpoint, _) = setup_endpoint(
                &mut endpoints,
                &mut waits,
                &mut caller_table,
                &mut provider_table,
                provider,
                &life,
            );
            let mut bounds = caller_table
                .resolve(caller_endpoint, HandleType::Endpoint, ENDPOINT_INVOKE)
                .unwrap()
                .grant
                .bounds;
            bounds.deadline = Deadline::new(lease_ticks, 1);
            caller_table.restrict(caller_endpoint, bounds).unwrap();
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let started = ipc
                .invoke_start(
                    &mut caller_table,
                    &mut provider_table,
                    &mut NoExternalObjects,
                    &Policy,
                    &life,
                    invoke_request(caller, caller_endpoint, 1),
                    Deadline::new(1, 1),
                )
                .unwrap();
            let minted = *caller_table
                .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
                .unwrap();
            assert_eq!(minted.grant.bounds.deadline, Deadline::new(lease_ticks, 1));
            assert_eq!(minted.grant.bounds.operation_budget_ceiling, 3);
            assert_eq!(minted.grant.bounds.delegation_depth, 0);

            // Source handle mutation does not retroactively narrow or revoke the minted grant.
            bounds.deadline = Deadline::new(50, 1);
            caller_table.restrict(caller_endpoint, bounds).unwrap();
            caller_table.close(caller_endpoint, &mut ipc).unwrap();
            let cancel_ticks = if lease_ticks == 100 { 100 } else { 120 };
            ipc.cancel(
                &caller_table,
                &mut provider_table,
                &mut NoExternalObjects,
                started.invocation,
                Deadline::new(cancel_ticks, 1),
            )
            .unwrap();
            assert_eq!(
                ipc.invocation_result(&caller_table, started.invocation)
                    .unwrap()
                    .transport,
                KernelStatus::DeadlineExceeded
            );

            if lease_ticks == 200 {
                let wait = ipc
                    .prepare_wait_control(
                        &caller_table,
                        &NoExternalObjects,
                        thread,
                        WaitControlRequest {
                            control: WaitControlWord::new(WaitOperation::WaitOne, 0).unwrap(),
                            deadline: AbsoluteDeadline::new(180, 1),
                            arguments: WaitArguments::One {
                                target: started.invocation,
                                interests: INVOCATION_TERMINAL,
                                expected: 0,
                            },
                        },
                        Deadline::new(150, 1),
                    )
                    .unwrap();
                let WaitStart::Immediate(result) = wait else {
                    panic!("terminal observation must be immediate")
                };
                assert_eq!(result.status, KernelStatus::Success);
                assert_eq!(result.readiness, INVOCATION_TERMINAL);
                let preview = ipc
                    .prepare_take_result(&caller_table, started.invocation, Deadline::new(150, 1))
                    .unwrap();
                ipc.abort_take_result(preview);
            }
            // The existing grant cutoff is inclusive; it is independent of operation expiry.
            let take = ipc
                .prepare_take_result(
                    &caller_table,
                    started.invocation,
                    Deadline::new(lease_ticks, 1),
                )
                .unwrap();
            let envelope = InvocationResultEnvelope::decode(take.encoded()).unwrap();
            assert_eq!(envelope.transport_status, KernelStatus::DeadlineExceeded);
            ipc.commit_take_result(&caller_table, take);
            assert!(matches!(
                ipc.prepare_take_result(
                    &caller_table,
                    started.invocation,
                    Deadline::new(lease_ticks, 1)
                ),
                Err(KernelStatus::AlreadyCompleted)
            ));
            assert!(matches!(
                ipc.prepare_take_result(
                    &caller_table,
                    started.invocation,
                    Deadline::new(lease_ticks + 1, 1)
                ),
                Err(KernelStatus::DeadlineExceeded)
            ));
            assert!(matches!(
                ipc.prepare_cancel_attempt(
                    &caller_table,
                    &provider_table,
                    started.invocation,
                    Deadline::new(lease_ticks + 1, 1)
                ),
                Err(KernelStatus::DeadlineExceeded)
            ));
            let close = ipc
                .prepare_invocation_close(&caller_table, started.invocation)
                .unwrap();
            ipc.commit_invocation_close(&mut caller_table, &mut NoExternalObjects, close);
        }
    }

    #[test]
    fn prepared_take_result_abort_commit_replay_and_close_are_exact() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, _) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut NoExternalObjects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        terminalize_for_core_seam(&mut ipc, &caller_table, started.invocation, 0);
        let close = ipc
            .prepare_invocation_close(&caller_table, started.invocation)
            .unwrap();
        ipc.abort_invocation_close(close);

        let close = ipc
            .prepare_invocation_close(&caller_table, started.invocation)
            .unwrap();
        caller_table
            .issue(
                object(HandleType::Directory, 90),
                grant(
                    Rights::NONE,
                    Deadline::new(100, 1),
                    RevocationStamp::new(90, 1),
                ),
            )
            .unwrap();
        assert_eq!(
            ipc.revalidate_invocation_close(&caller_table, &close),
            Err(KernelStatus::StalePermit)
        );
        ipc.abort_invocation_close(close);

        let prepared = ipc
            .prepare_take_result(&caller_table, started.invocation, Deadline::new(4, 1))
            .unwrap();
        let expected = prepared.encoded().to_vec();
        let decoded = InvocationResultEnvelope::decode(prepared.encoded()).unwrap();
        assert_eq!(decoded.transport_status, KernelStatus::Success);
        assert_eq!(decoded.provider_status, 9);
        assert_eq!(&decoded.inline_words[..2], &[10, 11]);
        ipc.abort_take_result(prepared);
        assert!(ipc
            .prepare_take_result(&caller_table, started.invocation, Deadline::new(4, 1))
            .is_ok());

        let prepared = ipc
            .prepare_take_result(&caller_table, started.invocation, Deadline::new(4, 1))
            .unwrap();
        let (encoded, encoded_len) = ipc.commit_take_result(&caller_table, prepared);
        assert_eq!(&encoded[..encoded_len], expected.as_slice());
        assert!(matches!(
            ipc.prepare_take_result(&caller_table, started.invocation, Deadline::new(5, 1)),
            Err(KernelStatus::AlreadyCompleted)
        ));
        let close = ipc
            .prepare_invocation_close(&caller_table, started.invocation)
            .unwrap();
        ipc.abort_invocation_close(close);
        assert!(caller_table
            .resolve(started.invocation, HandleType::Invocation, Rights::NONE)
            .is_ok());
        let close = ipc
            .prepare_invocation_close(&caller_table, started.invocation)
            .unwrap();
        ipc.commit_invocation_close(&mut caller_table, &mut NoExternalObjects, close);
        assert!(caller_table
            .resolve(started.invocation, HandleType::Invocation, Rights::NONE)
            .is_err());
    }

    #[test]
    fn prepared_take_result_rejects_revocation_and_snapshot_drift_before_consumption() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, _) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut NoExternalObjects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        let invocation = terminalize_for_core_seam(&mut ipc, &caller_table, started.invocation, 0);
        let prepared = ipc
            .prepare_take_result(&caller_table, started.invocation, Deadline::new(4, 1))
            .unwrap();
        caller_table
            .issue(
                object(HandleType::Directory, 91),
                grant(
                    Rights::from_bits(1),
                    Deadline::new(200, 1),
                    RevocationStamp::new(91, 1),
                ),
            )
            .unwrap();
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = ipc.commit_take_result(&caller_table, prepared);
        }));
        assert!(failed.is_err());
        let still_available = ipc
            .prepare_take_result(&caller_table, started.invocation, Deadline::new(4, 1))
            .unwrap();
        ipc.abort_take_result(still_available);

        InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
            .retain(invocation)
            .unwrap();
        let forged = caller_table
            .issue(
                invocation,
                grant(
                    INVOCATION_TAKE_RESULT,
                    Deadline::new(200, 1),
                    RevocationStamp::new(999, 1),
                ),
            )
            .unwrap();
        assert!(matches!(
            ipc.prepare_take_result(&caller_table, forged, Deadline::new(4, 1)),
            Err(KernelStatus::OperationDenied)
        ));
        let close = ipc.prepare_invocation_close(&caller_table, forged).unwrap();
        ipc.commit_invocation_close(&mut caller_table, &mut NoExternalObjects, close);
        assert!(ipc
            .prepare_take_result(&caller_table, started.invocation, Deadline::new(4, 1))
            .is_ok());

        let current = ipc.invocations.current_revocation(invocation).unwrap();
        InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
            .retain(invocation)
            .unwrap();
        let expired = caller_table
            .issue(
                invocation,
                grant(INVOCATION_TAKE_RESULT, Deadline::new(3, 1), current),
            )
            .unwrap();
        assert!(matches!(
            ipc.prepare_take_result(&caller_table, expired, Deadline::new(4, 1)),
            Err(KernelStatus::DeadlineExceeded)
        ));
        let close = ipc
            .prepare_invocation_close(&caller_table, expired)
            .unwrap();
        ipc.commit_invocation_close(&mut caller_table, &mut NoExternalObjects, close);
    }

    #[test]
    fn prepared_take_result_delivery_abort_commit_replay_and_handles_are_exact() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let buffer_object = object(HandleType::Buffer, 80);
        let descriptor = provider_table
            .issue(
                buffer_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let moved = provider_table
            .issue(
                object(HandleType::File, 81),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let delegated = provider_table
            .issue(
                object(HandleType::Directory, 82),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let mut delegated_attachment = attachment(delegated, TransferMode::DelegateExact);
        delegated_attachment.rights = 0;
        delegated_attachment.deadline_ticks = 0;
        delegated_attachment.operation_budget_ceiling = 0;
        delegated_attachment.deadline_epoch = 0;
        delegated_attachment.delegation_depth = 0;
        let records = [attachment(moved, TransferMode::Move), delegated_attachment];
        let mut objects = AttachmentObjects::new(buffer_object, &[], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 51),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 51),
            )
            .unwrap()
        else {
            panic!("inline request must be delivered")
        };
        ipc.reply(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            reply,
            ReplyRequest {
                provider,
                now: Deadline::new(3, 1),
                provider_status: 9,
                inline: [10, 11],
                descriptor,
                attachment_count: 2,
            },
        )
        .unwrap();
        assert_eq!(caller_table.pending(), 2);

        let prepared = ipc
            .prepare_take_result_delivery(
                &caller_table,
                &mut objects,
                started.invocation,
                Deadline::new(4, 1),
            )
            .unwrap();
        let expected = prepared.encoded().to_vec();
        let preview = InvocationResultEnvelope::decode(prepared.encoded()).unwrap();
        assert_eq!(preview.transport_status, KernelStatus::Success);
        assert_eq!(preview.provider_status, 9);
        assert_eq!(preview.delivery_status, KernelStatus::Success);
        assert_eq!(preview.result_attachment_count, 2);
        assert_eq!(preview.delivered_attachment_count, 2);
        assert_eq!(caller_table.pending(), 2);
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Ok(InvocationResult::provider(9, [10, 11], 2))
        );
        assert!(caller_table
            .resolve(
                preview.attachments[0],
                HandleType::File,
                Rights::from_bits(1)
            )
            .is_err());
        assert!(caller_table
            .resolve(
                preview.attachments[1],
                HandleType::Directory,
                Rights::from_bits(1),
            )
            .is_err());
        ipc.abort_take_result(prepared);

        let replay = ipc
            .prepare_take_result_delivery(
                &caller_table,
                &mut objects,
                started.invocation,
                Deadline::new(4, 1),
            )
            .unwrap();
        assert_eq!(replay.encoded(), expected.as_slice());
        let (encoded, encoded_len) =
            ipc.commit_take_result_delivery(&mut caller_table, &mut objects, replay);
        assert_eq!(&encoded[..encoded_len], expected.as_slice());
        let committed = InvocationResultEnvelope::decode(&encoded[..encoded_len]).unwrap();
        assert_eq!(
            &committed.attachments[..committed.delivered_attachment_count as usize],
            &preview.attachments[..preview.delivered_attachment_count as usize]
        );
        assert_eq!(caller_table.pending(), 0);
        assert!(caller_table
            .resolve(
                committed.attachments[0],
                HandleType::File,
                Rights::from_bits(1)
            )
            .is_ok());
        assert!(caller_table
            .resolve(
                committed.attachments[1],
                HandleType::Directory,
                Rights::from_bits(1),
            )
            .is_ok());
        assert_eq!(
            ipc.take_result(
                &mut caller_table,
                &mut objects,
                started.invocation,
                Deadline::new(5, 1),
            ),
            Err(KernelStatus::AlreadyCompleted)
        );
    }

    #[test]
    fn prepared_take_result_delivery_preserves_prepare_time_failure_status() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let buffer_object = object(HandleType::Buffer, 89);
        let descriptor = provider_table
            .issue(
                buffer_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let moved = provider_table
            .issue(
                object(HandleType::File, 90),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let records = [attachment(moved, TransferMode::Move)];
        let mut objects = AttachmentObjects::new(buffer_object, &[], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 55),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 55),
            )
            .unwrap()
        else {
            panic!("inline request must be delivered")
        };
        ipc.reply(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            reply,
            ReplyRequest {
                provider,
                now: Deadline::new(3, 1),
                provider_status: 9,
                inline: [10, 11],
                descriptor,
                attachment_count: 1,
            },
        )
        .unwrap();
        objects.revocation = RevocationStamp::new(51, 1);

        let prepared = ipc
            .prepare_take_result_delivery(
                &caller_table,
                &mut objects,
                started.invocation,
                Deadline::new(4, 1),
            )
            .unwrap();
        let expected = prepared.encoded().to_vec();
        let decoded = InvocationResultEnvelope::decode(prepared.encoded()).unwrap();
        assert_eq!(decoded.transport_status, KernelStatus::Success);
        assert_eq!(decoded.provider_status, 9);
        assert_eq!(decoded.delivery_status, KernelStatus::OperationDenied);
        assert_eq!(decoded.result_attachment_count, 1);
        assert_eq!(decoded.delivered_attachment_count, 0);
        assert_eq!(decoded.attachments[0], RawHandle::INVALID);
        assert_eq!(caller_table.pending(), 1);
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Ok(InvocationResult::provider(9, [10, 11], 1))
        );
        ipc.abort_take_result(prepared);

        let replay = ipc
            .prepare_take_result_delivery(
                &caller_table,
                &mut objects,
                started.invocation,
                Deadline::new(4, 1),
            )
            .unwrap();
        assert_eq!(replay.encoded(), expected.as_slice());
        let (encoded, encoded_len) =
            ipc.commit_take_result_delivery(&mut caller_table, &mut objects, replay);
        assert_eq!(&encoded[..encoded_len], expected.as_slice());
        assert_eq!(caller_table.pending(), 0);
        assert_eq!(
            ipc.take_result(
                &mut caller_table,
                &mut objects,
                started.invocation,
                Deadline::new(5, 1),
            ),
            Err(KernelStatus::AlreadyCompleted)
        );
    }

    #[test]
    fn prepared_take_result_delivery_rejects_drift_before_first_effect() {
        {
            let mut endpoints = Endpoints::new();
            let mut waits = Core::new();
            let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
            let mut replies = Replies::new();
            let mut caller_table = Table::new();
            let mut provider_table = Table::new();
            let mut life = Life::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live(&mut life, 30);
            let provider = start_live(&mut life, 31);
            let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
                &mut endpoints,
                &mut waits,
                &mut caller_table,
                &mut provider_table,
                provider,
                &life,
            );
            let revocation = RevocationStamp::new(50, 1);
            let buffer_object = object(HandleType::Buffer, 83);
            let descriptor = provider_table
                .issue(
                    buffer_object,
                    grant(
                        crate::capability::BUFFER_READ,
                        Deadline::new(200, 1),
                        revocation,
                    ),
                )
                .unwrap();
            let moved = provider_table
                .issue(
                    object(HandleType::File, 84),
                    grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
                )
                .unwrap();
            let records = [attachment(moved, TransferMode::Move)];
            let mut objects = AttachmentObjects::new(buffer_object, &[], &records);
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let started = ipc
                .invoke_start(
                    &mut caller_table,
                    &mut provider_table,
                    &mut objects,
                    &Policy,
                    &life,
                    invoke_request(caller, caller_endpoint, 52),
                    Deadline::new(1, 1),
                )
                .unwrap();
            let ReceiveResult::Delivered { reply, .. } = ipc
                .receive(
                    &mut provider_table,
                    &mut objects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(40, 52),
                )
                .unwrap()
            else {
                panic!("inline request must be delivered")
            };
            ipc.reply(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(3, 1),
                    provider_status: 9,
                    inline: [10, 11],
                    descriptor,
                    attachment_count: 1,
                },
            )
            .unwrap();
            let prepared = ipc
                .prepare_take_result_delivery(
                    &caller_table,
                    &mut objects,
                    started.invocation,
                    Deadline::new(4, 1),
                )
                .unwrap();
            let preview = InvocationResultEnvelope::decode(prepared.encoded()).unwrap();
            caller_table
                .issue(
                    object(HandleType::Directory, 91),
                    grant(
                        Rights::from_bits(1),
                        Deadline::new(200, 1),
                        RevocationStamp::new(91, 1),
                    ),
                )
                .unwrap();
            let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = ipc.commit_take_result_delivery(&mut caller_table, &mut objects, prepared);
            }));
            assert!(failed.is_err());
            assert_eq!(caller_table.pending(), 1);
            assert!(caller_table
                .resolve(
                    preview.attachments[0],
                    HandleType::File,
                    Rights::from_bits(1)
                )
                .is_err());
            let replay = ipc
                .prepare_take_result_delivery(
                    &caller_table,
                    &mut objects,
                    started.invocation,
                    Deadline::new(4, 1),
                )
                .unwrap();
            ipc.abort_take_result(replay);
        }

        {
            let mut endpoints = Endpoints::new();
            let mut waits = Core::new();
            let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
            let mut replies = Replies::new();
            let mut caller_table = Table::new();
            let mut provider_table = Table::new();
            let mut life = Life::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live(&mut life, 30);
            let provider = start_live(&mut life, 31);
            let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
                &mut endpoints,
                &mut waits,
                &mut caller_table,
                &mut provider_table,
                provider,
                &life,
            );
            let revocation = RevocationStamp::new(50, 1);
            let buffer_object = object(HandleType::Buffer, 85);
            let descriptor = provider_table
                .issue(
                    buffer_object,
                    grant(
                        crate::capability::BUFFER_READ,
                        Deadline::new(200, 1),
                        revocation,
                    ),
                )
                .unwrap();
            let moved = provider_table
                .issue(
                    object(HandleType::File, 86),
                    grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
                )
                .unwrap();
            let records = [attachment(moved, TransferMode::Move)];
            let mut objects = AttachmentObjects::new(buffer_object, &[], &records);
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let started = ipc
                .invoke_start(
                    &mut caller_table,
                    &mut provider_table,
                    &mut objects,
                    &Policy,
                    &life,
                    invoke_request(caller, caller_endpoint, 53),
                    Deadline::new(1, 1),
                )
                .unwrap();
            let ReceiveResult::Delivered { reply, .. } = ipc
                .receive(
                    &mut provider_table,
                    &mut objects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(40, 53),
                )
                .unwrap()
            else {
                panic!("inline request must be delivered")
            };
            ipc.reply(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(3, 1),
                    provider_status: 9,
                    inline: [10, 11],
                    descriptor,
                    attachment_count: 1,
                },
            )
            .unwrap();
            let prepared = ipc
                .prepare_take_result_delivery(
                    &caller_table,
                    &mut objects,
                    started.invocation,
                    Deadline::new(4, 1),
                )
                .unwrap();
            let preview = InvocationResultEnvelope::decode(prepared.encoded()).unwrap();
            objects.revocation = RevocationStamp::new(51, 1);
            let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = ipc.commit_take_result_delivery(&mut caller_table, &mut objects, prepared);
            }));
            assert!(failed.is_err());
            assert_eq!(caller_table.pending(), 1);
            assert!(caller_table
                .resolve(
                    preview.attachments[0],
                    HandleType::File,
                    Rights::from_bits(1)
                )
                .is_err());
            let taken = ipc
                .take_result(
                    &mut caller_table,
                    &mut objects,
                    started.invocation,
                    Deadline::new(5, 1),
                )
                .unwrap();
            assert_eq!(taken.result, InvocationResult::provider(9, [10, 11], 1));
            assert_eq!(taken.delivery_status, KernelStatus::OperationDenied);
            assert_eq!(taken.attachment_count, 0);
            assert_eq!(
                ipc.take_result(
                    &mut caller_table,
                    &mut objects,
                    started.invocation,
                    Deadline::new(6, 1),
                ),
                Err(KernelStatus::AlreadyCompleted)
            );
        }

        {
            let mut endpoints = Endpoints::new();
            let mut waits = Core::new();
            let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
            let mut replies = Replies::new();
            let mut caller_table = Table::new();
            let mut provider_table = Table::new();
            let mut life = Life::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live(&mut life, 30);
            let provider = start_live(&mut life, 31);
            let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
                &mut endpoints,
                &mut waits,
                &mut caller_table,
                &mut provider_table,
                provider,
                &life,
            );
            let revocation = RevocationStamp::new(50, 1);
            let buffer_object = object(HandleType::Buffer, 87);
            let descriptor = provider_table
                .issue(
                    buffer_object,
                    grant(
                        crate::capability::BUFFER_READ,
                        Deadline::new(200, 1),
                        revocation,
                    ),
                )
                .unwrap();
            let moved = provider_table
                .issue(
                    object(HandleType::File, 88),
                    grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
                )
                .unwrap();
            let records = [attachment(moved, TransferMode::Move)];
            let mut objects = AttachmentObjects::new(buffer_object, &[], &records);
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let started = ipc
                .invoke_start(
                    &mut caller_table,
                    &mut provider_table,
                    &mut objects,
                    &Policy,
                    &life,
                    invoke_request(caller, caller_endpoint, 54),
                    Deadline::new(1, 1),
                )
                .unwrap();
            let ReceiveResult::Delivered { reply, .. } = ipc
                .receive(
                    &mut provider_table,
                    &mut objects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(40, 54),
                )
                .unwrap()
            else {
                panic!("inline request must be delivered")
            };
            ipc.reply(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(3, 1),
                    provider_status: 9,
                    inline: [10, 11],
                    descriptor,
                    attachment_count: 1,
                },
            )
            .unwrap();
            let prepared = ipc
                .prepare_take_result_delivery(
                    &caller_table,
                    &mut objects,
                    started.invocation,
                    Deadline::new(4, 1),
                )
                .unwrap();
            let preview = InvocationResultEnvelope::decode(prepared.encoded()).unwrap();
            let taken = ipc
                .take_result(
                    &mut caller_table,
                    &mut objects,
                    started.invocation,
                    Deadline::new(5, 1),
                )
                .unwrap();
            assert_eq!(taken.delivery_status, KernelStatus::Success);
            assert_eq!(taken.attachment_count, 1);
            assert_eq!(taken.attachments[0], preview.attachments[0]);
            let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _ = ipc.commit_take_result_delivery(&mut caller_table, &mut objects, prepared);
            }));
            assert!(failed.is_err());
            assert_eq!(
                ipc.take_result(
                    &mut caller_table,
                    &mut objects,
                    started.invocation,
                    Deadline::new(6, 1),
                ),
                Err(KernelStatus::AlreadyCompleted)
            );
        }
    }

    #[test]
    fn prepared_invocation_close_abandons_only_the_last_observers_result() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut NoExternalObjects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        let duplicate = caller_table
            .duplicate(
                started.invocation,
                GrantBounds::new(
                    Rights::from_bits(INVOCATION_TAKE_RESULT.bits() | INVOCATION_WAIT.bits()),
                    Deadline::new(100, 1),
                    3,
                    0,
                ),
                &mut ipc,
            )
            .unwrap();
        terminalize_for_core_seam(&mut ipc, &caller_table, started.invocation, 0);
        let close = ipc
            .prepare_invocation_close(&caller_table, started.invocation)
            .unwrap();
        ipc.commit_invocation_close(&mut caller_table, &mut NoExternalObjects, close);
        let take = ipc
            .prepare_take_result(&caller_table, duplicate, Deadline::new(4, 1))
            .unwrap();
        ipc.abort_take_result(take);
        let close = ipc
            .prepare_invocation_close(&caller_table, duplicate)
            .unwrap();
        ipc.commit_invocation_close(&mut caller_table, &mut NoExternalObjects, close);

        let attached = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut NoExternalObjects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 2),
                Deadline::new(1, 1),
            )
            .unwrap();
        let attached_object =
            terminalize_for_core_seam(&mut ipc, &caller_table, attached.invocation, 1);
        let table_before = caller_table.snapshot_id();
        assert!(matches!(
            ipc.prepare_invocation_close(&caller_table, attached.invocation),
            Err(KernelStatus::StalePermit)
        ));
        assert_eq!(caller_table.snapshot_id(), table_before);
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
                .result_is_available(attached_object),
            Ok(true)
        );
        let cleanup = ipc
            .prepare_bounded_receive::<_, 8, 2, 4>(
                &provider_table,
                &NoExternalObjects,
                provider_endpoint,
                provider,
                Deadline::new(4, 1),
                RevocationStamp::new(40, 4),
            )
            .unwrap();
        assert!(matches!(
            ipc.commit_bounded_receive(&mut provider_table, &mut NoExternalObjects, cleanup),
            ReceiveResult::WouldBlock { .. }
        ));

        let pending = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut NoExternalObjects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 3),
                Deadline::new(1, 1),
            )
            .unwrap();
        let pending_object = caller_table
            .resolve(pending.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let close = ipc
            .prepare_invocation_close(&caller_table, pending.invocation)
            .unwrap();
        ipc.commit_invocation_close(&mut caller_table, &mut NoExternalObjects, close);
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
                .is_pending(pending_object),
            Ok(true)
        );
    }

    fn issue_send_handle(
        endpoints: &mut Endpoints,
        waits: &mut Core,
        caller_table: &mut Table,
        endpoint: ObjectRef,
    ) -> RawHandle {
        let mut authority = EndpointAuthority::new(endpoints, waits);
        authority.retain(endpoint).unwrap();
        let revocation = authority.current_revocation(endpoint).unwrap();
        caller_table
            .issue(
                endpoint,
                grant(ENDPOINT_SEND, Deadline::new(200, 1), revocation),
            )
            .unwrap()
    }

    #[test]
    fn same_process_move_attachment_uses_one_table_and_publishes_only_at_receive() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let process = start_live(&mut life, 30);

        let mut endpoint_authority = EndpointAuthority::new(&mut endpoints, &mut waits);
        let endpoint = endpoint_authority.create_unpublished(process, 2).unwrap();
        let endpoint_revocation = endpoint_authority.current_revocation(endpoint).unwrap();
        endpoint_authority
            .publish_fixture(endpoint, process, publication_for(30))
            .unwrap();
        let receive_endpoint = table
            .issue(
                endpoint,
                grant(
                    Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                    Deadline::new(200, 1),
                    endpoint_revocation,
                ),
            )
            .unwrap();
        endpoint_authority.retain(endpoint).unwrap();
        let invoke_endpoint = table
            .issue(
                endpoint,
                grant(ENDPOINT_INVOKE, Deadline::new(200, 1), endpoint_revocation),
            )
            .unwrap();

        let descriptor_object = object(HandleType::Buffer, 50);
        let moved_object = object(HandleType::File, 51);
        let object_revocation = RevocationStamp::new(50, 1);
        let descriptor = table
            .issue(
                descriptor_object,
                grant(
                    Rights::from_bits(1),
                    Deadline::new(200, 1),
                    object_revocation,
                ),
            )
            .unwrap();
        let moved = table
            .issue(
                moved_object,
                grant(
                    Rights::from_bits(1),
                    Deadline::new(200, 1),
                    object_revocation,
                ),
            )
            .unwrap();
        let records = [attachment(moved, TransferMode::Move)];
        let mut objects = AttachmentObjects::new(descriptor_object, &[0xBEEF], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start_routed(
                &mut table,
                InvocationPeerTable::<8>::SameProcess,
                &mut objects,
                &AttachmentPolicy,
                &life,
                attached_invoke_request(process, invoke_endpoint, 1, descriptor, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        assert_eq!(
            table.resolve(moved, HandleType::File, Rights::NONE),
            Err(KernelStatus::StaleHandle)
        );

        let ReceiveResult::Delivered {
            attachment_count,
            attachments,
            reply,
            ..
        } = ipc
            .receive(
                &mut table,
                &mut objects,
                receive_endpoint,
                process,
                Deadline::new(2, 1),
                RevocationStamp::new(60, 1),
            )
            .unwrap()
        else {
            panic!("same-Process request must deliver through the single table")
        };
        assert_eq!(attachment_count, 1);
        assert_eq!(
            table
                .resolve(attachments[0], HandleType::File, Rights::from_bits(1))
                .unwrap()
                .object,
            moved_object
        );
        assert_ne!(reply, RawHandle::INVALID);
        assert!(table
            .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .is_ok());
    }

    #[test]
    fn prepared_invoke_is_invisible_and_abort_restores_exact_move_generation() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let process = start_live(&mut life, 30);

        let mut endpoint_authority = EndpointAuthority::new(&mut endpoints, &mut waits);
        let endpoint = endpoint_authority.create_unpublished(process, 2).unwrap();
        let endpoint_revocation = endpoint_authority.current_revocation(endpoint).unwrap();
        endpoint_authority
            .publish_fixture(endpoint, process, publication_for(30))
            .unwrap();
        let receive_endpoint = table
            .issue(
                endpoint,
                grant(
                    Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                    Deadline::new(200, 1),
                    endpoint_revocation,
                ),
            )
            .unwrap();
        endpoint_authority.retain(endpoint).unwrap();
        let invoke_endpoint = table
            .issue(
                endpoint,
                grant(ENDPOINT_INVOKE, Deadline::new(200, 1), endpoint_revocation),
            )
            .unwrap();

        let descriptor_object = object(HandleType::Buffer, 50);
        let moved_object = object(HandleType::File, 51);
        let object_revocation = RevocationStamp::new(50, 1);
        let descriptor = table
            .issue(
                descriptor_object,
                grant(
                    Rights::from_bits(1),
                    Deadline::new(200, 1),
                    object_revocation,
                ),
            )
            .unwrap();
        let moved = table
            .issue(
                moved_object,
                grant(
                    Rights::from_bits(1),
                    Deadline::new(200, 1),
                    object_revocation,
                ),
            )
            .unwrap();
        let before = table.snapshot_id();
        let records = [attachment(moved, TransferMode::Move)];
        let mut objects = AttachmentObjects::new(descriptor_object, &[0xBEEF], &records);
        let request =
            attached_invoke_request(process, invoke_endpoint, 1, descriptor, records.len() as u8);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let mut peer = InvocationPeerTable::<8>::SameProcess;
        let prepared = ipc
            .prepare_caller_invocation(
                &mut table,
                &mut peer,
                &mut objects,
                &AttachmentPolicy,
                &life,
                &request,
                Deadline::new(1, 1),
                ENDPOINT_INVOKE,
                InvokeMode::Start,
                true,
            )
            .unwrap();

        assert_eq!(prepared.endpoint(), endpoint);
        let mut attachment_facts = prepared.attachments();
        assert_eq!(
            attachment_facts.next(),
            Some((moved_object, TransferMode::Move, Rights::from_bits(1)))
        );
        assert_eq!(attachment_facts.next(), None);
        drop(attachment_facts);
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(0)
        );
        assert_eq!(
            table.resolve(moved, HandleType::File, Rights::NONE),
            Err(KernelStatus::OperationDenied)
        );
        assert!(matches!(
            ipc.receive(
                &mut table,
                &mut objects,
                receive_endpoint,
                process,
                Deadline::new(2, 1),
                RevocationStamp::new(60, 1),
            ),
            Ok(ReceiveResult::WouldBlock { .. })
        ));

        ipc.abort_caller_invocation(&mut table, &mut peer, &mut objects, prepared);
        assert_eq!(table.snapshot_id(), before);
        assert_eq!(
            table
                .resolve(moved, HandleType::File, Rights::from_bits(1))
                .unwrap()
                .object,
            moved_object
        );
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(0)
        );
    }

    #[test]
    fn same_process_start_reserves_attachment_and_invocation_slots_before_enqueue() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut table = HandleTable::<5>::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let process = start_live(&mut life, 30);

        let mut endpoint_authority = EndpointAuthority::new(&mut endpoints, &mut waits);
        let endpoint = endpoint_authority.create_unpublished(process, 2).unwrap();
        let endpoint_revocation = endpoint_authority.current_revocation(endpoint).unwrap();
        endpoint_authority
            .publish_fixture(endpoint, process, publication_for(30))
            .unwrap();
        table
            .issue(
                endpoint,
                grant(ENDPOINT_RECEIVE, Deadline::new(200, 1), endpoint_revocation),
            )
            .unwrap();
        endpoint_authority.retain(endpoint).unwrap();
        let invoke_endpoint = table
            .issue(
                endpoint,
                grant(ENDPOINT_INVOKE, Deadline::new(200, 1), endpoint_revocation),
            )
            .unwrap();

        let descriptor_object = object(HandleType::Buffer, 50);
        let moved_object = object(HandleType::File, 51);
        let object_revocation = RevocationStamp::new(50, 1);
        let descriptor = table
            .issue(
                descriptor_object,
                grant(
                    Rights::from_bits(1),
                    Deadline::new(200, 1),
                    object_revocation,
                ),
            )
            .unwrap();
        let moved = table
            .issue(
                moved_object,
                grant(
                    Rights::from_bits(1),
                    Deadline::new(200, 1),
                    object_revocation,
                ),
            )
            .unwrap();
        assert_eq!(table.available(), 1);
        let before = table.snapshot_id();
        let records = [attachment(moved, TransferMode::Move)];
        let mut objects = AttachmentObjects::new(descriptor_object, &[0xBEEF], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);

        assert_eq!(
            ipc.invoke_start_routed(
                &mut table,
                InvocationPeerTable::<5>::SameProcess,
                &mut objects,
                &AttachmentPolicy,
                &life,
                attached_invoke_request(process, invoke_endpoint, 1, descriptor, 1),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::HandleTableFull)
        );
        assert_eq!(table.snapshot_id(), before);
        assert!(table
            .resolve(moved, HandleType::File, Rights::from_bits(1))
            .is_ok());
        assert_eq!(
            EndpointAuthority::new(&mut endpoints, &mut waits)
                .queue_len(endpoint)
                .unwrap(),
            0
        );
        assert_eq!(objects.retains, 0);
        assert_eq!(objects.releases, 0);
    }

    #[test]
    fn receive_sink_failure_preserves_pending_head_and_revision_publish_is_last() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        ipc.invoke_start(
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &Policy,
            &life,
            invoke_request(caller, caller_endpoint, 1),
            Deadline::new(1, 1),
        )
        .unwrap();
        let provider_occupied = provider_table.occupied();
        let mut failing = RecordingReceiveSink::new(true);
        assert_eq!(
            ipc.receive_with_sink(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(60, 1),
                &mut failing,
            ),
            Err(KernelStatus::InvalidUserBuffer)
        );
        assert!(failing.prepared && !failing.published);
        assert_eq!(provider_table.occupied(), provider_occupied);
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(1)
        );

        let mut success = RecordingReceiveSink::new(false);
        let ReceiveResult::Delivered { envelope_bytes, .. } = ipc
            .receive_with_sink(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(3, 1),
                RevocationStamp::new(60, 2),
                &mut success,
            )
            .unwrap()
        else {
            panic!("unchanged queue head must remain deliverable")
        };
        assert!(success.prepared && success.published);
        assert_eq!(envelope_bytes, success.encoded_len);
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(0)
        );
        assert!(shared::kernel_abi::ReceivedInvocationEnvelope::decode(
            &success.encoded[..success.encoded_len]
        )
        .is_ok());
    }

    #[test]
    #[cfg(feature = "c4-memory-import")]
    fn peer_receive_buffer_uses_bounded_receive_without_local_bulk_loan() {
        use crate::invocation::InvocationCallerIdentity;
        use shared::kernel_abi::{ReceivedIssuerKind, ReceivedSubjectKind};
        for invalid in 0..5 {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let provider = start_live(&mut life, 31);
        let (endpoint, _, provider_endpoint) = setup_endpoint(&mut endpoints, &mut waits,
            &mut caller_table, &mut provider_table, provider, &life);
        let route = EndpointAuthority::new(&mut endpoints, &mut waits).route(endpoint).unwrap();
        let provider_identity = life.sealed_caller(provider).unwrap();
        let mut peer = provider_identity.received_identity().unwrap();
        peer.subject_kind = ReceivedSubjectKind::BootRoot;
        peer.issuer_kind = ReceivedIssuerKind::BootServiceSet;
        peer.subject_primary = 45;
        peer.subject_role = 11;
        peer.issuer_revision = 45;
        peer.workspace_id = 99;
        let mut binding = InvocationBinding {
            caller: InvocationCallerIdentity::Peer(peer),
            caller_table: None,
            peer_source: None,
            invocation_grant: InvocationGrantDigest::from_authority([0x81; 32]),
            provider,
            endpoint,
            endpoint_epoch: route.endpoint_epoch,
            deadline: Deadline::new(100, 1),
            revocation: RevocationStamp::new(40, 1),
            request: request(),
            charge_domain: InvocationChargeDomain {
                provider_package_instance_id: route.publication.package_instance_id,
                provider_workspace_id: route.publication.workspace_id,
                invocation_policy_id: route.publication.invocation_policy_id,
            },
            policy: policy_decision(),
            audit: InvocationAuditBinding {
                provider_identity: InvocationProviderIdentity::Local(provider_identity),
                provider_package_instance_id: route.publication.package_instance_id,
                provider_workspace_id: route.publication.workspace_id,
                interface_id: route.publication.interface_id,
                interface_revision: route.publication.interface_revision,
                operation_set_id: route.publication.operation_set_id,
                invocation_policy_id: route.publication.invocation_policy_id,
                policy_set_digest: policy_authorization().policy_set_digest,
                mode: InvokeMode::Start,
            },
            expects_reply: true,
        };
        binding.request.attachment_count = 1;
        binding.policy.bulk_terminal_disposition = BulkTerminalDisposition::ReturnOnAnyTerminal;
        let mut objects = ObjectAuthority::<2, 256>::new();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let enqueue = ipc.prepare_peer_enqueue(binding, Deadline::new(1, 1)).unwrap();
        let invocation = enqueue.invocation();
        let space = life.start_fact(provider).unwrap().address_space;
        let receiver_binding = crate::buffer::PeerReceiveBufferBinding::new(
            if invalid == 1 { ObjectRef { generation: invocation.generation + 1, ..invocation } } else { invocation },
            if invalid == 2 { ObjectRef { generation: provider.generation + 1, ..provider } } else { provider },
            if invalid == 3 { crate::lifecycle::AddressSpaceId { generation: space.generation + 1, ..space } } else { space },
            shared::local_workspace_channel::MAX_COPY_BYTES as u64).unwrap();
        let receiver = objects.create_peer_receive_buffer(receiver_binding).unwrap();
        let rights = if invalid == 4 { BUFFER_READ } else { crate::capability::BUFFER_READ_WRITE };
        let grant = GrantCeiling::new(GrantBounds::new(rights,
            Deadline::new(100, 1), 1, 0), objects.current_revocation(receiver).unwrap());
        crate::capability::reserve_peer_request_borrow(&mut provider_table, invocation,
            receiver, grant, &objects, Deadline::new(1, 1)).unwrap();
        ipc.commit_peer_enqueue(enqueue);
        let handle = crate::capability::publish_peer_request_borrow(&mut provider_table, invocation).unwrap();
        assert_eq!(objects.ipc_bulk_buffer_for_invocation(invocation), Ok(None));
        if invalid == 0 {
            let context = InvocationAuthority::new(ipc.invocations, ipc.waits).call_context(invocation).unwrap();
            assert_eq!(preflight_peer_receive_borrow(&objects, &provider_table, invocation,
                provider, context, 0, BulkTerminalDisposition::NoBulk), Err(KernelStatus::StalePermit));
        }
        let mut prepared = MaybeUninit::<PreparedBoundedReceive<4, 6, 2>>::uninit();
        let result = unsafe { ipc.prepare_bounded_receive_into(&provider_table, &objects,
            provider_endpoint, provider, Deadline::new(2, 1), RevocationStamp::new(40, 2),
            prepared.as_mut_ptr()) };
        assert_eq!(EndpointAuthority::new(ipc.endpoints, ipc.waits).queue_len(endpoint), Ok(1));
        assert!(provider_table.resolve(handle, HandleType::Buffer, rights).is_err());
        if matches!(invalid, 1 | 2 | 4) {
            assert_eq!(result, Err(KernelStatus::StalePermit));
            continue;
        }
        result.unwrap();
        let prepared = unsafe { prepared.assume_init() };
        assert_eq!(prepared.bulk_buffer, None);
        assert_eq!(prepared.bulk_terminal, None);
        let envelope = shared::kernel_abi::ReceivedInvocationEnvelope::decode(prepared.encoded_envelope().unwrap()).unwrap();
        assert_eq!(envelope.attachment_count, 1);
        assert_eq!(envelope.attachments[0], handle);
        if invalid == 3 {
            assert_eq!(receiver_binding.validate_target(invocation, provider, space), Err(KernelStatus::StalePermit));
            ipc.abort_bounded_receive(prepared);
            continue;
        }
        receiver_binding.validate_target(invocation, provider, space).unwrap();
        ipc.revalidate_bounded_receive(&provider_table, &objects, &prepared).unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc.commit_bounded_receive(
            &mut provider_table, &mut objects, prepared) else { panic!("peer Borrow must deliver"); };
        assert_eq!(provider_table.resolve(handle, HandleType::Buffer, rights).unwrap().object, receiver);
        let terminal = ipc.prepare_peer_reply_without_attachments(&provider_table, reply,
            ReplyRequest { provider, now: Deadline::new(3, 1), provider_status: 0, inline: [7, 0],
                descriptor: RawHandle::INVALID, attachment_count: 0 }).unwrap();
        ipc.revalidate_peer_reply_without_attachments(&provider_table, &terminal).unwrap();
        let committed = ipc.commit_peer_reply_without_attachments(&mut provider_table, &mut objects, terminal);
        assert_eq!(committed.invocation_status, KernelStatus::Success);
        assert_eq!(provider_table.resolve(handle, HandleType::Buffer, rights), Err(KernelStatus::StaleHandle));
        assert_eq!(objects.current_revocation(receiver), Err(KernelStatus::StaleHandle));
        }
    }

    #[test]
    fn peer_caller_delivers_through_the_original_endpoint_and_reply_owner() {
        use crate::invocation::InvocationCallerIdentity;
        use shared::kernel_abi::{ReceivedIssuerKind, ReceivedSubjectKind};

        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let provider = start_live(&mut life, 31);
        let (endpoint, _, provider_endpoint) = setup_endpoint(
            &mut endpoints, &mut waits, &mut caller_table, &mut provider_table, provider, &life,
        );
        let route = EndpointAuthority::new(&mut endpoints, &mut waits).route(endpoint).unwrap();
        let provider_identity = life.sealed_caller(provider).unwrap();
        let mut peer = provider_identity.received_identity().unwrap();
        peer.subject_kind = ReceivedSubjectKind::BootRoot;
        peer.issuer_kind = ReceivedIssuerKind::BootServiceSet;
        peer.subject_primary = 45;
        peer.subject_role = 11;
        peer.issuer_revision = 45;
        peer.workspace_id = 99;
        let binding = InvocationBinding {
            caller: InvocationCallerIdentity::Peer(peer),
            caller_table: None,
            peer_source: None,
            invocation_grant: InvocationGrantDigest::from_authority([0x81; 32]),
            provider,
            endpoint,
            endpoint_epoch: route.endpoint_epoch,
            deadline: Deadline::new(100, 1),
            revocation: RevocationStamp::new(40, 1),
            request: request(),
            charge_domain: InvocationChargeDomain {
                provider_package_instance_id: route.publication.package_instance_id,
                provider_workspace_id: route.publication.workspace_id,
                invocation_policy_id: route.publication.invocation_policy_id,
            },
            policy: policy_decision(),
            audit: InvocationAuditBinding {
                provider_identity: InvocationProviderIdentity::Local(provider_identity),
                provider_package_instance_id: route.publication.package_instance_id,
                provider_workspace_id: route.publication.workspace_id,
                interface_id: route.publication.interface_id,
                interface_revision: route.publication.interface_revision,
                operation_set_id: route.publication.operation_set_id,
                invocation_policy_id: route.publication.invocation_policy_id,
                policy_set_digest: policy_authorization().policy_set_digest,
                mode: InvokeMode::Start,
            },
            expects_reply: true,
        };
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let (invocation, _, _) = ipc.enqueue_peer_invocation(binding, Deadline::new(1, 1)).unwrap();
        assert_eq!(
            InvocationAuthority::new(ipc.invocations, ipc.waits).reference_count(invocation),
            Ok(3),
        );
        let (queued, _, _) = ipc.enqueue_peer_invocation(binding, Deadline::new(1, 1)).unwrap();
        let audit_before = InvocationAuthority::new(ipc.invocations, ipc.waits).audit_occupancy();
        assert_eq!(
            ipc.enqueue_peer_invocation(binding, Deadline::new(1, 1)),
            Err(KernelStatus::ResourceExhausted),
        );
        assert_eq!(InvocationAuthority::new(ipc.invocations, ipc.waits).audit_occupancy(), audit_before);
        assert_eq!(EndpointAuthority::new(ipc.endpoints, ipc.waits).queue_len(endpoint), Ok(2));
        let mut sink = RecordingReceiveSink::new(false);
        let result = ipc.receive_with_sink(
            &mut provider_table, &mut NoExternalObjects, provider_endpoint, provider,
            Deadline::new(2, 1), RevocationStamp::new(40, 2), &mut sink,
        ).unwrap();
        let ReceiveResult::Delivered { caller, reply, context, .. } = result else {
            panic!("peer Invocation must deliver")
        };
        assert_eq!(caller, None);
        assert_eq!(context.current_sender, InvocationCallerIdentity::Peer(peer));
        assert_eq!(
            shared::kernel_abi::ReceivedInvocationEnvelope::decode(&sink.encoded[..sink.encoded_len])
                .unwrap().current_sender,
            peer,
        );
        let capability = provider_table.resolve(reply, HandleType::Reply, REPLY_USE).unwrap();
        assert!(!capability.grant.bounds.rights.contains(REPLY_DELEGATE));
        assert_eq!(ipc.replies.binding_for_use(capability.object, provider).unwrap().1.caller, None);
        let prepared = ipc.prepare_peer_reply_without_attachments(
            &provider_table,
            reply,
            ReplyRequest {
                provider,
                now: Deadline::new(3, 1),
                provider_status: 0,
                inline: [7, 0],
                descriptor: RawHandle::INVALID,
                attachment_count: 0,
            },
        ).unwrap();
        assert!(prepared.terminal_won());
        assert!(prepared.terminal_wait_preview().is_some());
        assert!(InvocationAuthority::new(ipc.invocations, ipc.waits).is_pending(invocation).unwrap());
        ipc.revalidate_peer_reply_without_attachments(&provider_table, &prepared).unwrap();
        let terminal = ipc.commit_peer_reply_without_attachments(&mut provider_table, &mut NoExternalObjects, prepared);
        assert_eq!(terminal.invocation_status, KernelStatus::Success);
        assert_eq!(
            InvocationAuthority::new(ipc.invocations, ipc.waits).result(invocation).unwrap().inline,
            [7, 0],
        );
        assert!(provider_table.resolve(reply, HandleType::Reply, REPLY_USE).is_err());
        let mut authority = InvocationAuthority::new(ipc.invocations, ipc.waits);
        // Terminal commit consumed the continuation and Reply consumed the FIFO reference.
        // The protected transport retains only the original observation until its ACK.
        assert_eq!(authority.reference_count(invocation), Ok(1));
        authority.release(invocation);
        assert_eq!(authority.reference_count(invocation), Err(KernelStatus::StaleHandle));

        // A timeout may reach the peer before Receive. Its ACK releases only transport
        // custody; the FIFO must keep its own reference until Receive removes the entry.
        authority.expire_if_due(queued, Deadline::new(100, 1)).unwrap();
        assert_eq!(authority.reference_count(queued), Ok(2));
        authority.release(queued);
        assert_eq!(authority.reference_count(queued), Ok(1));
        let result = ipc.receive_with_sink(
            &mut provider_table, &mut NoExternalObjects, provider_endpoint, provider,
            Deadline::new(101, 1), RevocationStamp::new(40, 2), &mut sink,
        ).unwrap();
        assert!(matches!(result, ReceiveResult::WouldBlock { .. }));
        assert_eq!(EndpointAuthority::new(ipc.endpoints, ipc.waits).queue_len(endpoint), Ok(0));
        assert_eq!(InvocationAuthority::new(ipc.invocations, ipc.waits).reference_count(queued),
            Err(KernelStatus::StaleHandle));
    }

    #[test]
    #[cfg(feature = "c4-memory-import")]
    fn peer_source_reply_preview_keeps_original_source_and_deadline_has_no_move_proof() {
        use crate::invocation::InvocationCallerIdentity;
        use shared::kernel_abi::{ReceivedIssuerKind, ReceivedSubjectKind};
        use shared::package_catalog_service as package;

        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let provider = start_live(&mut life, 31);
        let local = life.sealed_caller(provider).unwrap();
        let mut peer = local.received_identity().unwrap();
        peer.subject_kind = ReceivedSubjectKind::BootRoot;
        peer.issuer_kind = ReceivedIssuerKind::BootServiceSet;
        peer.subject_primary = 45;
        peer.subject_role = 11;
        peer.issuer_revision = 45;
        peer.workspace_id += 1;

        let mut endpoints_authority = EndpointAuthority::new(&mut endpoints, &mut waits);
        let endpoint = endpoints_authority.create_unpublished(provider, 2).unwrap();
        let endpoint_revocation = endpoints_authority.current_revocation(endpoint).unwrap();
        let publication = crate::endpoint::EndpointPublication {
            package_instance_id: [local.package_instance.raw(), 0],
            workspace_id: [20, 0],
            interface_id: package::INTERFACE_ID,
            interface_revision: package::INTERFACE_REVISION,
            operation_set_id: package::OPERATION_SET_ID,
            invocation_policy_id: 8,
        };
        endpoints_authority.publish_fixture(endpoint, provider, publication).unwrap();
        let provider_endpoint = provider_table.issue(endpoint,
            grant(Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                Deadline::new(200, 1), endpoint_revocation)).unwrap();
        endpoints_authority.retain(endpoint).unwrap();
        drop(endpoints_authority);

        let revision = [0x5a; 32];
        let mut descriptor_words = [0; MAX_DESCRIPTOR_WORDS as usize];
        for chunk in 0..4 {
            descriptor_words[chunk] = u64::from_le_bytes(revision[chunk * 8..chunk * 8 + 8].try_into().unwrap());
        }
        descriptor_words[4] = 0;
        let request = InvocationRequest {
            expected_interface_revision: package::INTERFACE_REVISION,
            operation: package::ACQUIRE_SOURCE,
            inline_count: 0,
            inline: [0; MAX_INLINE_WORDS as usize],
            descriptor_word_count: 5,
            descriptor_words,
            attachment_count: 0,
        };
        let binding = InvocationBinding {
            caller: InvocationCallerIdentity::Peer(peer),
            caller_table: None,
            peer_source: None,
            invocation_grant: InvocationGrantDigest::from_authority([0x81; 32]),
            provider,
            endpoint,
            endpoint_epoch: 1,
            deadline: Deadline::new(4, 1),
            revocation: RevocationStamp::new(40, 1),
            request,
            charge_domain: InvocationChargeDomain {
                provider_package_instance_id: publication.package_instance_id,
                provider_workspace_id: publication.workspace_id,
                invocation_policy_id: publication.invocation_policy_id,
            },
            policy: policy_decision(),
            audit: InvocationAuditBinding {
                provider_identity: InvocationProviderIdentity::Local(local),
                provider_package_instance_id: publication.package_instance_id,
                provider_workspace_id: publication.workspace_id,
                interface_id: package::INTERFACE_ID,
                interface_revision: package::INTERFACE_REVISION,
                operation_set_id: package::OPERATION_SET_ID,
                invocation_policy_id: publication.invocation_policy_id,
                policy_set_digest: policy_authorization().policy_set_digest,
                mode: InvokeMode::Start,
            },
            expects_reply: true,
        };
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        ipc.enqueue_peer_invocation(binding, Deadline::new(1, 1)).unwrap();
        let mut sink = RecordingReceiveSink::new(false);
        let ReceiveResult::Delivered { reply, .. } = ipc.receive_with_sink(
            &mut provider_table, &mut NoExternalObjects, provider_endpoint, provider,
            Deadline::new(2, 1), RevocationStamp::new(40, 2), &mut sink,
        ).unwrap() else { panic!("peer Package AcquireSource must deliver"); };

        let mut objects = crate::objects::ObjectAuthority::<2, 480>::new();
        let (_source_id, source_handle) = crate::objects::sealed_source_reply_fixture(&mut objects, &mut provider_table);
        let expected = *provider_table.resolve(source_handle, HandleType::Source, Rights::NONE).unwrap();
        let descriptor_bytes = shared::kernel_abi::encode_source_move_descriptor(source_handle).unwrap();
        let descriptor_object = objects.mint_buffer(&descriptor_bytes).unwrap();
        let descriptor = provider_table.issue(descriptor_object,
            grant(crate::capability::BUFFER_READ, Deadline::new(100, 1),
                objects.current_revocation(descriptor_object).unwrap())).unwrap();
        let source_reply = |now| ReplyRequest {
            provider, now, provider_status: 0, inline: [0; 2],
            descriptor, attachment_count: 1,
        };

        let prepared = ipc.prepare_peer_source_reply(
            &provider_table, reply, source_reply(Deadline::new(3, 1)), source_handle, expected,
        ).unwrap();
        assert_eq!(prepared.source_move(), Some((source_handle, expected)));
        assert_eq!(prepared.terminal.as_ref().unwrap().result().attachment_count, 1);
        // Dropping the effect-free preview is the abort path; IPC prepare never consumes Source.
        drop(prepared);
        assert_eq!(*provider_table.resolve(source_handle, HandleType::Source, Rights::NONE).unwrap(), expected);

        let expired = ipc.prepare_peer_source_reply(
            &provider_table, reply, source_reply(Deadline::new(4, 1)), source_handle, expected,
        ).unwrap();
        assert_eq!(expired.invocation_status, KernelStatus::DeadlineExceeded);
        assert_eq!(expired.source_move(), None);
        assert_eq!(expired.terminal.as_ref().unwrap().result().attachment_count, 0);
        drop(expired);
        assert_eq!(*provider_table.resolve(source_handle, HandleType::Source, Rights::NONE).unwrap(), expected);
    }

    #[test]
    fn peer_source_submit_rolls_back_before_acceptance_and_publishes_one_original_handle() {
        use crate::invocation::InvocationCallerIdentity;
        use shared::kernel_abi::{ReceivedIssuerKind, ReceivedSubjectKind};
        use shared::local_workspace_channel::{KernelInstance, Request, RequestBinding};
        use shared::raw_store_service as raw;

        for transport in [KernelStatus::Success, KernelStatus::OperationDenied] {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        // The protected local-workspace wire admits only the original SYSTEM or BootRoot
        // source identity. Construct this test caller as a real assembler-issued SYSTEM
        // process rather than re-labeling the User identity returned by `start_live`.
        let caller = {
            use crate::lifecycle::{
                testutil, AssemblyRevision, ExecutionSubject, LaunchOperationId,
                PackageInstanceId,
            };
            use shared::kernel_abi::HandleType;
            let assembly = AssemblyRevision::new(60).unwrap();
            let package_instance = PackageInstanceId::new(30).unwrap();
            let launch = LaunchOperationId::new(30).unwrap();
            let mut scope = testutil::fixture_scope(30);
            scope.subject = ExecutionSubject::System { assembly, package_instance };
            let authority = life.mint_launch_authority(scope).unwrap();
            let layout = testutil::mutate_layout(
                &testutil::fixture_layout(launch, assembly),
                |mappings| {
                    for record in mappings.iter_mut().flatten() {
                        record.charge_owner.subject = scope.subject;
                        record.charge_owner.package_instance = package_instance;
                    }
                },
            );
            let space = life.mint_sealed_address_space(layout).unwrap();
            let words = testutil::fixture_words(launch, assembly, 30);
            let mut source: HandleTable<4> = HandleTable::new();
            let prepared = testutil::prepare_launch(
                &mut life, &mut source, authority, space, &words,
            ).unwrap();
            let permit = testutil::resolve_ref(&source, prepared.permit, HandleType::StartPermit).unwrap();
            let plan = life.start_commit_preflight(
                &mut source, permit, &mut NoExternalObjects, Deadline::new(50, 3),
            ).unwrap();
            life.commit_start(&mut source, plan);
            testutil::resolve_ref(&source, prepared.process, HandleType::Process).unwrap()
        };
        let local = life.sealed_caller(caller).unwrap();
        let origin = local.received_identity().unwrap();
        let mut peer = origin;
        peer.subject_kind = ReceivedSubjectKind::BootRoot;
        peer.issuer_kind = ReceivedIssuerKind::BootServiceSet;
        peer.subject_primary = 45;
        peer.subject_role = 11;
        peer.issuer_revision = 45;
        peer.workspace_id = origin.workspace_id + 1;
        let import = ObjectRef::new(HandleType::Endpoint, 1, 1).unwrap();
        let binding = InvocationBinding {
            caller: InvocationCallerIdentity::Local(local),
            caller_table: Some(table.snapshot_id()),
            peer_source: Some(shared::caller_source::CallerSource::new([0x60; 32], 30).unwrap()),
            invocation_grant: InvocationGrantDigest::from_authority([0x81; 32]),
            provider: import,
            endpoint: import,
            endpoint_epoch: 1,
            deadline: Deadline::new(100, 3),
            revocation: RevocationStamp::new(40, 1),
            request: InvocationRequest {
                expected_interface_revision: raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
                operation: raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY,
                inline_count: 0,
                inline: [0; 2],
                descriptor_word_count: 0,
                descriptor_words: [0; MAX_DESCRIPTOR_WORDS as usize],
                attachment_count: 0,
            },
            charge_domain: InvocationChargeDomain {
                provider_package_instance_id: [peer.package_instance_id, 0],
                provider_workspace_id: [peer.workspace_id, 0],
                invocation_policy_id: 8,
            },
            policy: policy_decision(),
            audit: InvocationAuditBinding {
                provider_identity: InvocationProviderIdentity::Peer(peer),
                provider_package_instance_id: [peer.package_instance_id, 0],
                provider_workspace_id: [peer.workspace_id, 0],
                interface_id: raw::RAW_STORE_SERVICE_INTERFACE_ID,
                interface_revision: raw::RAW_STORE_SERVICE_INTERFACE_REVISION,
                operation_set_id: raw::RAW_STORE_SERVICE_OPERATION_SET_ID,
                invocation_policy_id: 8,
                policy_set_digest: policy_authorization().policy_set_digest,
                mode: InvokeMode::Start,
            },
            expects_reply: true,
        };
        let wire = RequestBinding {
            machine_epoch: 7,
            channel_generation: 8,
            sequence: 9,
            export_id: 2,
            export_generation: (1u64 << 32) | 1,
            source: KernelInstance {
                workspace_id: origin.workspace_id,
                workspace_generation: origin.workspace_generation,
                kernel_generation: 12,
                kernel_revision: [13; 32],
            },
            destination: KernelInstance {
                workspace_id: peer.workspace_id,
                workspace_generation: peer.workspace_generation,
                kernel_generation: 45,
                kernel_revision: [16; 32],
            },
        };
        let before = table.snapshot_id();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let mut wrong_peer = wire;
        wrong_peer.destination.kernel_generation += 1;
        assert_eq!(ipc.submit_peer_source_invocation(
            &mut table, binding, wrong_peer, binding.deadline, Deadline::new(1, 3),
            |_, _| panic!("wrong peer incarnation must fail before transport"),
        ), Err(KernelStatus::StalePermit));
        assert_eq!(table.snapshot_id(), before);
        assert_eq!(ipc.submit_peer_source_invocation(
            &mut table, binding, wire, binding.deadline, Deadline::new(1, 3),
            |_, _| Err(KernelStatus::WouldBlock),
        ), Err(KernelStatus::WouldBlock));
        assert_eq!(table.snapshot_id(), before);
        assert_eq!(InvocationAuthority::new(ipc.invocations, ipc.waits).audit_occupancy(), 0);

        let (handle, object, call) = ipc.submit_peer_source_invocation(
            &mut table, binding, wire, binding.deadline, Deadline::new(1, 3),
            |bytes, total| {
                assert_eq!(bytes.len(), total);
                let request = Request::decode(bytes).unwrap();
                assert_eq!(request.binding, wire);
                assert_eq!(request.origin, origin);
                assert_eq!(request.operation, raw::RAW_STORE_OPERATION_DESCRIBE_CAPACITY);
                Ok(())
            },
        ).unwrap();
        assert_eq!(table.resolve(handle, HandleType::Invocation, INVOCATION_WAIT).unwrap().object, object);
        let mut authority = InvocationAuthority::new(ipc.invocations, ipc.waits);
        assert_eq!(authority.call_id(object), Ok(call));
        assert_eq!(authority.reference_count(object), Ok(3));
        assert_eq!(authority.audit_occupancy(), 1);
        let original = authority.local_workspace_request_snapshot(object, wire, &[]).unwrap().0;
        let expected_inline = if transport == KernelStatus::Success { [42, 0] } else { [0, 0] };
        let terminal = shared::local_workspace_channel::terminal::Terminal {
            result: InvocationResultEnvelope {
                transport_status: transport,
                provider_status: 0,
                delivery_status: KernelStatus::Success,
                result_attachment_count: 0,
                delivered_attachment_count: 0,
                inline_words: expected_inline,
                attachments: [RawHandle::INVALID; MAX_HANDLE_ATTACHMENTS as usize],
            },
            output: &[],
        };
        let mut bytes = [0; shared::local_workspace_channel::terminal::HEADER_BYTES];
        let size = terminal.encode(&original, &mut bytes).unwrap();
        let returned = shared::local_workspace_channel::terminal::Terminal::decode(
            &bytes[..size], &original,
        ).unwrap();
        let prepared = if transport == KernelStatus::Success {
            authority.prepare_reply(
                object, authority.peer_reply_authority(object).unwrap(), Deadline::new(2, 3),
                returned.result.provider_status, returned.result.inline_words, 0,
            ).unwrap()
        } else {
            authority.prepare_transport_failure(object, returned.result.transport_status,
                Deadline::new(2, 3)).unwrap()
        };
        authority.commit_terminal(prepared);
        assert_eq!(authority.reference_count(object), Ok(2));
        // Protected terminal ACK releases transport custody before the caller takes its result.
        authority.release(object);
        assert_eq!(authority.reference_count(object), Ok(1));
        assert_eq!(authority.result(object).unwrap().inline, expected_inline);
        let prepared = ipc.prepare_take_result(&table, handle, Deadline::new(3, 3)).unwrap();
        let (encoded, size) = ipc.commit_take_result(&table, prepared);
        let result = InvocationResultEnvelope::decode(&encoded[..size]).unwrap();
        assert_eq!(result.transport_status, transport);
        assert_eq!(result.inline_words, expected_inline);
        ipc.close_invocation_handle(&mut table, &mut NoExternalObjects, handle).unwrap();
        assert_eq!(
            InvocationAuthority::new(ipc.invocations, ipc.waits).reference_count(object),
            Err(KernelStatus::StaleHandle),
        );
        }
    }

    #[test]
    fn invoke_receive_and_one_shot_reply_form_one_capability_roundtrip() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_endpoint, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let caller_snapshot = caller_table.snapshot_id();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);

        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        let received = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        let mut envelope_bytes = [0u8; shared::kernel_abi::RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES];
        let envelope_len =
            encode_received_invocation_envelope(&received, &mut envelope_bytes).unwrap();
        let envelope =
            shared::kernel_abi::ReceivedInvocationEnvelope::decode(&envelope_bytes[..envelope_len])
                .unwrap();
        assert!(envelope.expects_reply);
        assert_eq!(envelope.operation, OperationId(42));
        assert_eq!(envelope.inline_words[0], 0xCAFE);
        assert_eq!(envelope.origin.process_slot, caller.slot);
        assert_eq!(envelope.origin.process_generation, caller.generation);
        assert_ne!(envelope.origin.workspace_generation, 0);
        assert_eq!(
            envelope.endpoint_slot,
            provider_endpoint.decode().unwrap().slot
        );
        assert_ne!(envelope.endpoint_generation, 0);
        assert_ne!(envelope.endpoint_epoch, 0);
        assert_eq!(envelope.current_sender, envelope.origin);
        let ReceiveResult::Delivered {
            reply,
            call,
            caller: observed_caller,
            context,
            request: observed_request,
            ..
        } = received
        else {
            panic!("queued invocation must be delivered")
        };
        assert_eq!(call, started.call);
        assert_eq!(observed_caller, Some(caller));
        assert_eq!(context.origin.local_process(), Some(caller));
        assert_eq!(context.current_sender.local_process(), Some(caller));
        assert_eq!(context.charge_owner, context.origin);
        assert_eq!(context.caller_table, Some(caller_snapshot));
        assert_ne!(context.caller_table, Some(caller_table.snapshot_id()));
        assert_ne!(context.invocation_grant.bytes(), [0; 32]);
        assert_eq!(context.delegation.depth, 0);
        assert_eq!(context.delegation.parent_call, None);
        assert_eq!(context.audit_trace.sequence, 1);
        assert_eq!(
            context.origin.local().unwrap().package_instance,
            crate::lifecycle::PackageInstanceId::new(30).unwrap()
        );
        assert_eq!(observed_request, request());

        assert_eq!(
            ipc.reply(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider: object(HandleType::Process, 9),
                    now: Deadline::new(3, 1),
                    provider_status: 7,
                    inline: [11, 12],
                    descriptor: RawHandle::INVALID,
                    attachment_count: 0,
                },
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert!(provider_table
            .resolve(reply, HandleType::Reply, REPLY_USE)
            .is_ok());
        let committed = ipc
            .reply(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(3, 1),
                    provider_status: 7,
                    inline: [11, 12],
                    descriptor: RawHandle::INVALID,
                    attachment_count: 0,
                },
            )
            .unwrap();
        assert_eq!(committed.invocation_status, KernelStatus::Success);
        assert_eq!(
            provider_table.resolve(reply, HandleType::Reply, REPLY_USE),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Ok(InvocationResult::provider(7, [11, 12], 0))
        );
        caller_table.close(started.invocation, &mut ipc).unwrap();
        drop(ipc);
        let audit = InvocationAuthority::new(&mut invocations, &mut waits)
            .take_terminal_audit()
            .unwrap();
        assert_eq!(audit.context.call, started.call);
        let audit_provider = audit.provider.local().unwrap();
        assert_eq!(audit_provider.process, provider);
        assert_eq!(
            audit_provider.subject,
            crate::lifecycle::ExecutionSubject::User(crate::lifecycle::UserId::new(10).unwrap())
        );
        assert_eq!(audit_provider.workspace.workspace.raw(), 20);
        assert_eq!(audit_provider.package_instance.raw(), 31);
        assert_eq!(audit.provider_package_instance_id, [31, 0]);
        assert_eq!(audit.provider_workspace_id, [20, 0]);
        assert_eq!(audit.interface_id, [5, 6]);
        assert_eq!(audit.operation_set_id, 7);
        assert_eq!(audit.invocation_policy_id, 8);
        assert_eq!(audit.policy_set_digest.bytes(), [0xA5; 32]);
        assert_eq!(audit.operation, OperationId(42));
        assert_eq!(audit.operation_units, 2);
        assert_eq!(audit.context.budget, policy_decision().reservation);
        assert_eq!(audit.mode, InvokeMode::Start);
        assert_eq!(audit.dispatched_at, Deadline::new(1, 1));
        assert_eq!(audit.received_at, Some(Deadline::new(2, 1)));
        assert_eq!(audit.terminal_at, Deadline::new(3, 1));
        assert_eq!(audit.outcome.transport, KernelStatus::Success);
        assert_eq!(audit.outcome.provider_status, 7);
    }

    #[test]
    fn reply_handle_seals_a_delegated_call_chain_across_two_providers() {
        delegated_observation_lease_case(200);
        delegated_observation_lease_case(95);
    }

    fn own_guard_case(boundary: u8) {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut origin_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let origin = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, query_endpoint, query_receive) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut origin_table,
            &mut provider_table,
            provider,
            &life,
        );
        let (mm_endpoint, mm_call, mm_receive) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut provider_table,
            &mut origin_table,
            origin,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let query = ipc
            .invoke_start(
                &mut origin_table,
                &mut provider_table,
                &mut NoExternalObjects,
                &Policy,
                &life,
                invoke_request(origin, query_endpoint, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered {
            reply: query_reply,
            context: query_context,
            ..
        } = ipc
            .receive(
                &mut provider_table,
                &mut NoExternalObjects,
                query_receive,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap()
        else {
            panic!("query must be received")
        };
        let guard = provider_table
            .duplicate(
                query_reply,
                GrantBounds::new(REPLY_USE, Deadline::new(100, 1), 1, 0),
                &mut ipc,
            )
            .unwrap();
        assert_eq!(
            provider_table.resolve(guard, HandleType::Reply, REPLY_DELEGATE),
            Err(KernelStatus::OperationDenied)
        );
        let descriptor_object = object(HandleType::Buffer, 70);
        let mut objects = AttachmentObjects::new_guarded(descriptor_object, guard);
        assert_eq!(objects.len, InvocationDescriptorHeader::BYTE_LEN);
        let descriptor = provider_table
            .issue(
                descriptor_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    objects.revocation,
                ),
            )
            .unwrap();
        let mut call = invoke_request(provider, mm_call, 2);
        call.descriptor = descriptor;
        call.deadline = Deadline::new(if boundary >= 14 { 100 } else { 90 }, 1);
        let provider_before = provider_table.snapshot_id();
        let origin_before = origin_table.snapshot_id();
        let queue_before = EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits)
            .queue_len(mm_endpoint)
            .unwrap();
        let audit_before =
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).audit_occupancy();
        if (5..=13).contains(&boundary) || boundary == 16 {
            let provider_identity = life.sealed_caller(provider).unwrap();
            let mut changed_identity = provider_identity;
            changed_identity.package_instance =
                life.sealed_caller(origin).unwrap().package_instance;
            let changed =
                SnapshotIdentities([life.sealed_caller(origin).unwrap(), changed_identity]);
            let expected = match boundary {
                5 => {
                    ipc.reply(
                        &mut provider_table,
                        &mut origin_table,
                        &mut objects,
                        query_reply,
                        ReplyRequest {
                            provider,
                            now: Deadline::new(3, 1),
                            provider_status: 0,
                            inline: [0; 2],
                            descriptor: RawHandle::INVALID,
                            attachment_count: 0,
                        },
                    )
                    .unwrap();
                    KernelStatus::AlreadyCompleted
                }
                6 => {
                    let parts = guard.decode().unwrap();
                    let stale = RawHandle::new(parts.slot, parts.generation + 1, HandleType::Reply)
                        .unwrap();
                    objects = AttachmentObjects::new_guarded(descriptor_object, stale);
                    KernelStatus::StaleHandle
                }
                7 | 13 => KernelStatus::OperationDenied,
                8 => {
                    call.deadline = Deadline::new(90, 2);
                    KernelStatus::ClockEpochMismatch
                }
                9 => {
                    call.deadline = Deadline::new(101, 1);
                    KernelStatus::DeadlineExceeded
                }
                16 => {
                    // A canonical but unused empty header is not an Own guard.
                    objects.bytes[6..8].fill(0);
                    objects.bytes[24..32].fill(0);
                    KernelStatus::InvalidDescriptor
                }
                10 => {
                    objects.bytes[6..8].copy_from_slice(
                        &(shared::kernel_abi::INVOCATION_DESCRIPTOR_OWN_GUARD
                            | shared::kernel_abi::INVOCATION_DESCRIPTOR_DELEGATED)
                            .to_le_bytes(),
                    );
                    KernelStatus::InvalidDescriptor
                }
                11 => {
                    call.endpoint = issue_send_handle(
                        &mut *ipc.endpoints,
                        &mut *ipc.waits,
                        &mut provider_table,
                        mm_endpoint,
                    );
                    KernelStatus::InvalidDescriptor
                }
                12 => {
                    // An alias of the same Reply object has a different local raw handle.
                    objects = AttachmentObjects::new_inner(
                        descriptor_object,
                        &[0xBEEF],
                        &[attachment(query_reply, TransferMode::Delegate)],
                        Some(guard),
                    );
                    objects.bytes[6..8].copy_from_slice(
                        &shared::kernel_abi::INVOCATION_DESCRIPTOR_OWN_GUARD.to_le_bytes(),
                    );
                    call = attached_invoke_request(provider, mm_call, 2, descriptor, 1);
                    KernelStatus::InvalidDescriptor
                }
                _ => unreachable!(),
            };
            // Bind the baseline after the deliberate boundary setup, before Start.
            let provider_before = provider_table.snapshot_id();
            let origin_before = origin_table.snapshot_id();
            let queue_before = EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits)
                .queue_len(mm_endpoint)
                .unwrap();
            let audit_before =
                InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).audit_occupancy();
            let result = match boundary {
                11 => ipc
                    .send(
                        &mut provider_table,
                        &mut origin_table,
                        &mut objects,
                        &OwnOnlyPolicy,
                        &life,
                        call,
                        Deadline::new(4, 1),
                    )
                    .map(|_| ()),
                12 => ipc
                    .invoke_start(
                        &mut provider_table,
                        &mut origin_table,
                        &mut objects,
                        &AttachmentPolicy,
                        &life,
                        call,
                        Deadline::new(4, 1),
                    )
                    .map(|_| ()),
                13 => ipc.preflight_own_guard(
                    *provider_table
                        .resolve(guard, HandleType::Reply, REPLY_USE)
                        .unwrap(),
                    life.sealed_caller(origin).unwrap(),
                    call.deadline,
                ).map(|_| ()),
                _ => {
                    if boundary == 7 {
                        ipc.prepare_invoke_start(
                            &mut provider_table,
                            &mut InvocationPeerTable::Distinct(&mut origin_table),
                            &mut objects,
                            &OwnOnlyPolicy,
                            &changed,
                            call,
                            Deadline::new(4, 1),
                        )
                        .map(|_| ())
                    } else {
                        ipc.prepare_invoke_start(
                            &mut provider_table,
                            &mut InvocationPeerTable::Distinct(&mut origin_table),
                            &mut objects,
                            &OwnOnlyPolicy,
                            &life,
                            call,
                            Deadline::new(4, 1),
                        )
                        .map(|_| ())
                    }
                }
            };
            assert_eq!(result, Err(expected), "boundary {boundary}");
            assert_eq!(provider_table.snapshot_id(), provider_before);
            assert_eq!(origin_table.snapshot_id(), origin_before);
            assert_eq!(
                EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(mm_endpoint),
                Ok(queue_before)
            );
            assert_eq!(
                InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).audit_occupancy(),
                audit_before
            );
            return;
        }
        if boundary == 0 {
            ipc.cancel(
                &origin_table,
                &mut provider_table,
                &mut objects,
                query.invocation,
                Deadline::new(3, 1),
            )
            .unwrap();
            assert!(matches!(
                ipc.prepare_invoke_start(
                    &mut provider_table,
                    &mut InvocationPeerTable::Distinct(&mut origin_table),
                    &mut objects,
                    &OwnOnlyPolicy,
                    &life,
                    call,
                    Deadline::new(4, 1),
                ),
                Err(KernelStatus::AlreadyCompleted)
            ));
            assert_eq!(provider_table.snapshot_id(), provider_before);
            assert_eq!(origin_table.snapshot_id(), origin_before);
            assert_eq!(
                InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).audit_occupancy(),
                audit_before
            );
            return;
        }
        let mut prepared = ipc
            .prepare_invoke_start(
                &mut provider_table,
                &mut InvocationPeerTable::Distinct(&mut origin_table),
                &mut objects,
                &OwnOnlyPolicy,
                &life,
                call,
                Deadline::new(3, 1),
            )
            .unwrap();
        let child = prepared.invocation();
        let context = prepared.context;
        let provider_identity = life.sealed_caller(provider).unwrap();
        assert_eq!(context.origin.local(), Some(provider_identity));
        assert_eq!(context.current_sender.local(), Some(provider_identity));
        assert_eq!(context.charge_owner.local(), Some(provider_identity));
        assert_ne!(context.charge_owner, query_context.charge_owner);
        assert_eq!(context.budget, policy_decision().reservation);
        assert_eq!(context.delegation.depth, 0);
        assert_eq!(context.delegation.parent_call, None);
        assert_ne!(context.audit_trace, query_context.audit_trace);
        assert_eq!(
            ipc.replies
                .binding_for_use(
                    provider_table
                        .resolve(guard, HandleType::Reply, REPLY_USE)
                        .unwrap()
                        .object,
                    provider
                )
                .unwrap()
                .1
                .call,
            query.call
        );
        let (expected, final_now) = match boundary {
            1 => {
                ipc.cancel(
                    &origin_table,
                    &mut provider_table,
                    &mut objects,
                    query.invocation,
                    Deadline::new(4, 1),
                )
                .unwrap();
                assert_eq!(provider_table.snapshot_id(), provider_before);
                (KernelStatus::AlreadyCompleted, None)
            }
            2 | 15 => {
                assert!(
                    InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
                        .is_pending(
                            ipc.replies
                                .binding_for_use(
                                    provider_table
                                        .resolve(guard, HandleType::Reply, REPLY_USE)
                                        .unwrap()
                                        .object,
                                    provider
                                )
                                .unwrap()
                                .0
                        )
                        .unwrap()
                );
                (KernelStatus::DeadlineExceeded, Some(Deadline::new(100, 1)))
            }
            3 => (KernelStatus::ClockEpochMismatch, Some(Deadline::new(4, 2))),
            4 | 14 => {
                let final_tick = if boundary == 14 { 99 } else { 4 };
                ipc.revalidate_prepared_query_admission_at(
                    &provider_table,
                    &InvocationPeerTable::Distinct(&mut origin_table),
                    &mut prepared,
                    Deadline::new(final_tick, 1),
                )
                .unwrap();
                let started = ipc.commit_prepared_invoke_start(
                    &mut provider_table,
                    &mut InvocationPeerTable::Distinct(&mut origin_table),
                    prepared,
                );
                ipc.cancel(
                    &origin_table,
                    &mut provider_table,
                    &mut objects,
                    query.invocation,
                    Deadline::new(final_tick, 1),
                )
                .unwrap();
                assert!(
                    InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
                        .is_pending(child)
                        .unwrap()
                );
                let ReceiveResult::Delivered {
                    context: delivered, ..
                } = ipc
                    .receive(
                        &mut origin_table,
                        &mut objects,
                        mm_receive,
                        origin,
                        Deadline::new(final_tick, 1),
                        RevocationStamp::new(41, 1),
                    )
                    .unwrap()
                else {
                    panic!("already committed Own work remains deliverable")
                };
                assert_eq!(delivered, context);
                assert!(provider_table
                    .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
                    .is_ok());
                return;
            }
            _ => unreachable!(),
        };
        let sample_before = prepared.caller.now;
        let final_check = if let Some(now) = final_now {
            ipc.revalidate_prepared_query_admission_at(
                &provider_table,
                &InvocationPeerTable::Distinct(&mut origin_table),
                &mut prepared,
                now,
            )
        } else {
            ipc.revalidate_prepared_invoke_start(
                &provider_table,
                &InvocationPeerTable::Distinct(&mut origin_table),
                &prepared,
            )
        };
        assert_eq!(final_check, Err(expected));
        assert_eq!(prepared.caller.now, sample_before);
        ipc.abort_invoke_start(
            &mut provider_table,
            &mut InvocationPeerTable::Distinct(&mut origin_table),
            &mut objects,
            prepared,
        );
        assert_eq!(provider_table.snapshot_id(), provider_before);
        assert_eq!(origin_table.snapshot_id(), origin_before);
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(mm_endpoint),
            Ok(queue_before)
        );
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).audit_occupancy(),
            audit_before
        );
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).is_pending(child),
            Err(KernelStatus::StaleHandle)
        );
        if boundary == 2 || boundary == 3 || boundary == 15 {
            // The exact one-call Own charge ceiling admits a subsequent request after abort.
            let retry = ipc
                .prepare_invoke_start(
                    &mut provider_table,
                    &mut InvocationPeerTable::Distinct(&mut origin_table),
                    &mut objects,
                    &OwnOnlyPolicy,
                    &life,
                    call,
                    Deadline::new(5, 1),
                )
                .unwrap();
            ipc.abort_invoke_start(
                &mut provider_table,
                &mut InvocationPeerTable::Distinct(&mut origin_table),
                &mut objects,
                retry,
            );
        }
    }

    struct OwnOnlyPolicy;
    impl InterfacePolicyAccess for OwnOnlyPolicy {
        fn authorize(
            &self,
            publication: EndpointPublication,
            request: InvocationRequest,
            attachments: &[TransferRequest],
            mode: InvokeMode,
            kind: InvocationCallKind,
        ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
            if kind != InvocationCallKind::Own {
                return Err(KernelStatus::OperationDenied);
            }
            let mut authorization =
                Policy.authorize(publication, request, attachments, mode, kind)?;
            authorization.decision.maximum_delegation_depth = 0;
            authorization.decision.per_origin_outstanding_limit = 1;
            authorization.decision.per_origin_budget_limit = authorization.decision.reservation;
            Ok(authorization)
        }
    }

    #[test]
    fn own_guard_cancel_before_prepare_has_no_new_invocation() {
        own_guard_case(0);
    }

    #[test]
    fn own_guard_cancel_between_prepare_and_commit_aborts_without_table_drift() {
        own_guard_case(1);
    }

    #[test]
    fn own_guard_final_time_rejects_pending_query_expiry_and_epoch_change() {
        own_guard_case(2);
        own_guard_case(3);
        own_guard_case(15);
    }

    #[test]
    fn own_guard_preserves_own_charge_and_already_committed_work_after_cancel() {
        own_guard_case(4);
        own_guard_case(14);
    }

    #[test]
    fn own_guard_descriptor_without_context_publishes_no_work() {
        own_guard_case(16);
    }

    #[test]
    fn own_guard_rejects_consumed_stale_identity_deadline_flags_send_and_reply_alias() {
        for boundary in 5..=13 {
            own_guard_case(boundary);
        }
    }

    fn delegated_observation_lease_case(endpoint_lease_ticks: u64) {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut origin_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let origin_and_provider_b = start_live(&mut life, 30);
        let provider_a = start_live(&mut life, 31);
        let (_, root_endpoint, provider_a_receive) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut origin_table,
            &mut provider_table,
            provider_a,
            &life,
        );
        let (endpoint_b, provider_a_to_b, provider_b_receive) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut provider_table,
            &mut origin_table,
            origin_and_provider_b,
            &life,
        );
        let provider_a_send_to_b =
            issue_send_handle(&mut endpoints, &mut waits, &mut provider_table, endpoint_b);
        let mut no_objects = NoExternalObjects;
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);

        let root = ipc
            .invoke_start(
                &mut origin_table,
                &mut provider_table,
                &mut no_objects,
                &Policy,
                &life,
                invoke_request(origin_and_provider_b, root_endpoint, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered {
            reply: root_reply,
            context: root_context,
            ..
        } = ipc
            .receive(
                &mut provider_table,
                &mut no_objects,
                provider_a_receive,
                provider_a,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap()
        else {
            panic!("root invocation must reach provider A")
        };
        assert!(provider_table
            .resolve(root_reply, HandleType::Reply, REPLY_DELEGATE)
            .is_ok());

        let restricted_reply = provider_table
            .duplicate(
                root_reply,
                GrantBounds::new(REPLY_USE, Deadline::new(100, 1), 1, 0),
                &mut ipc,
            )
            .unwrap();
        let restricted_descriptor_object = object(HandleType::Buffer, 69);
        let mut restricted_objects =
            AttachmentObjects::new_delegated(restricted_descriptor_object, restricted_reply);
        let restricted_descriptor = provider_table
            .issue(
                restricted_descriptor_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    restricted_objects.revocation,
                ),
            )
            .unwrap();
        let mut rejected = invoke_request(provider_a, provider_a_to_b, 2);
        rejected.descriptor = restricted_descriptor;
        rejected.deadline = Deadline::new(90, 1);
        assert_eq!(
            ipc.invoke_start(
                &mut provider_table,
                &mut origin_table,
                &mut restricted_objects,
                &Policy,
                &life,
                rejected,
                Deadline::new(3, 1),
            ),
            Err(KernelStatus::OperationDenied)
        );
        provider_table
            .close(restricted_descriptor, &mut restricted_objects)
            .unwrap();

        let alias_descriptor_object = object(HandleType::Buffer, 68);
        let alias_attachment = attachment(restricted_reply, TransferMode::Delegate);
        let mut alias_objects = AttachmentObjects::new_inner(
            alias_descriptor_object,
            &[0xBEEF],
            &[alias_attachment],
            Some(root_reply),
        );
        let alias_descriptor = provider_table
            .issue(
                alias_descriptor_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    alias_objects.revocation,
                ),
            )
            .unwrap();
        let alias_request =
            attached_invoke_request(provider_a, provider_a_to_b, 2, alias_descriptor, 1);
        assert_eq!(
            ipc.invoke_start(
                &mut provider_table,
                &mut origin_table,
                &mut alias_objects,
                &AttachmentPolicy,
                &life,
                alias_request,
                Deadline::new(3, 1),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        provider_table
            .close(alias_descriptor, &mut alias_objects)
            .unwrap();
        provider_table.close(restricted_reply, &mut ipc).unwrap();

        let descriptor_object = object(HandleType::Buffer, 70);
        let mut objects = AttachmentObjects::new_delegated(descriptor_object, root_reply);
        let descriptor = provider_table
            .issue(
                descriptor_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    objects.revocation,
                ),
            )
            .unwrap();
        let mut delegated_request = invoke_request(provider_a, provider_a_to_b, 2);
        delegated_request.descriptor = descriptor;
        delegated_request.deadline = Deadline::new(90, 1);
        let mut endpoint_bounds = provider_table
            .resolve(provider_a_to_b, HandleType::Endpoint, ENDPOINT_INVOKE)
            .unwrap()
            .grant
            .bounds;
        endpoint_bounds.deadline = Deadline::new(endpoint_lease_ticks, 1);
        provider_table
            .restrict(provider_a_to_b, endpoint_bounds)
            .unwrap();
        let mut delegated_send = delegated_request;
        delegated_send.endpoint = provider_a_send_to_b;
        assert_eq!(
            ipc.send(
                &mut provider_table,
                &mut origin_table,
                &mut objects,
                &Policy,
                &life,
                delegated_send,
                Deadline::new(3, 1),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        let child = ipc
            .invoke_start(
                &mut provider_table,
                &mut origin_table,
                &mut objects,
                &Policy,
                &life,
                delegated_request,
                Deadline::new(3, 1),
            )
            .unwrap();
        assert_eq!(
            provider_table
                .resolve(child.invocation, HandleType::Invocation, INVOCATION_WAIT)
                .unwrap()
                .grant
                .bounds
                .deadline,
            Deadline::new(endpoint_lease_ticks.min(100), 1)
        );
        let ReceiveResult::Delivered {
            reply: child_reply,
            context: child_context,
            ..
        } = ipc
            .receive(
                &mut origin_table,
                &mut objects,
                provider_b_receive,
                origin_and_provider_b,
                Deadline::new(4, 1),
                RevocationStamp::new(41, 1),
            )
            .unwrap()
        else {
            panic!("delegated invocation must reach provider B")
        };
        assert_eq!(child_context.origin, root_context.origin);
        assert_eq!(child_context.charge_owner, root_context.charge_owner);
        assert_eq!(child_context.current_sender.local_process(), Some(provider_a));
        assert_eq!(child_context.audit_trace, root_context.audit_trace);
        assert_eq!(child_context.delegation.depth, 1);
        assert_eq!(child_context.delegation.parent_call, Some(root.call));
        assert_ne!(
            child_context.delegation.digest,
            root_context.delegation.digest
        );

        // Parent completion does not roll back an already published child.
        ipc.reply(
            &mut provider_table,
            &mut origin_table,
            &mut objects,
            root_reply,
            ReplyRequest {
                provider: provider_a,
                now: Deadline::new(5, 1),
                provider_status: 10,
                inline: [1, 0],
                descriptor: RawHandle::INVALID,
                attachment_count: 0,
            },
        )
        .unwrap();
        ipc.reply(
            &mut origin_table,
            &mut provider_table,
            &mut objects,
            child_reply,
            ReplyRequest {
                provider: origin_and_provider_b,
                now: Deadline::new(6, 1),
                provider_status: 11,
                inline: [2, 0],
                descriptor: RawHandle::INVALID,
                attachment_count: 0,
            },
        )
        .unwrap();
        assert_eq!(
            ipc.invocation_result(&origin_table, root.invocation),
            Ok(InvocationResult::provider(10, [1, 0], 0))
        );
        assert_eq!(
            ipc.invocation_result(&provider_table, child.invocation),
            Ok(InvocationResult::provider(11, [2, 0], 0))
        );
        // Parent Reply has been consumed; its frozen lease still bounds late child observation.
        let take = ipc
            .prepare_take_result(&provider_table, child.invocation, Deadline::new(91, 1))
            .unwrap();
        assert_eq!(
            InvocationResultEnvelope::decode(take.encoded())
                .unwrap()
                .provider_status,
            11
        );
        ipc.commit_take_result(&provider_table, take);
        origin_table.close(root.invocation, &mut ipc).unwrap();
        provider_table.close(child.invocation, &mut ipc).unwrap();
        drop(ipc);

        let mut audit = InvocationAuthority::new(&mut invocations, &mut waits);
        let root_audit = audit.take_terminal_audit().unwrap();
        let child_audit = audit.take_terminal_audit().unwrap();
        assert_eq!(root_audit.event.sequence, 1);
        assert_eq!(child_audit.event.sequence, 2);
        assert_eq!(
            root_audit.context.audit_trace,
            child_audit.context.audit_trace
        );
        assert_eq!(child_audit.context.delegation.parent_call, Some(root.call));
    }

    #[test]
    fn invoke_start_rejects_a_process_ref_that_was_not_startcommitted() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, _) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let guessed = object(HandleType::Process, 9);
        assert_eq!(
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(guessed, caller_endpoint, 1),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::InvalidHandle)
        );
    }

    #[test]
    fn duplicate_reply_handles_share_one_object_level_consumption() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 2),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 2),
            )
            .unwrap()
        else {
            panic!("queued invocation must be delivered")
        };
        let duplicate = provider_table
            .duplicate(
                reply,
                GrantBounds::new(REPLY_USE, Deadline::new(100, 1), 1, 0),
                &mut ipc,
            )
            .unwrap();
        ipc.reply(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            reply,
            ReplyRequest {
                provider,
                now: Deadline::new(3, 1),
                provider_status: 0,
                inline: [0; 2],
                descriptor: RawHandle::INVALID,
                attachment_count: 0,
            },
        )
        .unwrap();
        assert_eq!(
            ipc.reply(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                duplicate,
                ReplyRequest {
                    provider,
                    now: Deadline::new(4, 1),
                    provider_status: 0,
                    inline: [0; 2],
                    descriptor: RawHandle::INVALID,
                    attachment_count: 0,
                },
            ),
            Err(KernelStatus::AlreadyCompleted)
        );
        provider_table.close(duplicate, &mut ipc).unwrap();
        caller_table.close(started.invocation, &mut ipc).unwrap();
    }

    #[test]
    fn receive_discards_cancelled_queue_entry_and_releases_its_reference() {
        cancelled_queue_cleanup_case(2, KernelStatus::Cancelled);
        cancelled_queue_cleanup_case(100, KernelStatus::DeadlineExceeded);
    }

    fn cancelled_queue_cleanup_case(cancel_ticks: u64, expected: KernelStatus) {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 3),
                Deadline::new(1, 1),
            )
            .unwrap();
        let mut aborted = MaybeUninit::uninit();
        unsafe {
            ipc.prepare_cancel_attempt_into(
                &caller_table,
                &provider_table,
                started.invocation,
                Deadline::new(cancel_ticks, 1),
                aborted.as_mut_ptr(),
            )
            .unwrap();
            caller_table
                .issue(
                    object(HandleType::Directory, 122),
                    grant(
                        Rights::from_bits(1),
                        Deadline::new(200, 1),
                        RevocationStamp::new(122, 1),
                    ),
                )
                .unwrap();
            assert_eq!(
                ipc.revalidate_cancel_attempt(
                    &caller_table,
                    &provider_table,
                    aborted.assume_init_ref(),
                ),
                Err(KernelStatus::StalePermit)
            );
            ipc.abort_cancel_attempt_in_place(aborted.as_mut_ptr());
        }
        let mut cancel = ipc
            .prepare_cancel_attempt(
                &caller_table,
                &provider_table,
                started.invocation,
                Deadline::new(cancel_ticks, 1),
            )
            .unwrap();
        ipc.revalidate_cancel_attempt(&caller_table, &provider_table, &cancel)
            .unwrap();
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Err(KernelStatus::WouldBlock)
        );
        ipc.commit_cancel_preterminal(&mut provider_table, &mut objects, &mut cancel);
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Err(KernelStatus::WouldBlock)
        );
        let mut wakes = MaybeUninit::uninit();
        unsafe { ipc.commit_cancel_terminal_in_place(&mut cancel, wakes.as_mut_ptr()) };
        assert!(unsafe { wakes.assume_init() }.as_slice().is_empty());
        assert!(matches!(
            ipc.receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(cancel_ticks + 1, 1),
                RevocationStamp::new(40, 3),
            ),
            Ok(ReceiveResult::WouldBlock { .. })
        ));
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation)
                .unwrap()
                .transport,
            expected
        );
        caller_table.close(started.invocation, &mut ipc).unwrap();
    }

    #[test]
    fn receive_preserves_cleanup_result_when_next_delivery_has_no_handle_slot() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_endpoint, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let cancelled = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 31),
                Deadline::new(1, 1),
            )
            .unwrap();
        let pending = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 32),
                Deadline::new(1, 1),
            )
            .unwrap();
        ipc.cancel(
            &caller_table,
            &mut provider_table,
            &mut objects,
            cancelled.invocation,
            Deadline::new(2, 1),
        )
        .unwrap();
        let mut dummy_slot = 20;
        while provider_table.available() != 0 {
            provider_table
                .issue(
                    object(HandleType::Buffer, dummy_slot),
                    grant(
                        Rights::NONE,
                        Deadline::new(200, 1),
                        RevocationStamp::new(99, 1),
                    ),
                )
                .unwrap();
            dummy_slot += 1;
        }
        assert!(matches!(
            ipc.receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(3, 1),
                RevocationStamp::new(40, 31),
            ),
            Ok(ReceiveResult::Failed {
                status: KernelStatus::HandleTableFull,
                ..
            })
        ));
        assert_eq!(
            ipc.invocation_result(&caller_table, cancelled.invocation)
                .unwrap()
                .transport,
            KernelStatus::Cancelled
        );
        assert_eq!(
            ipc.provider_died(
                provider,
                &mut provider_table,
                &mut objects,
                Deadline::new(4, 1),
            )
            .unwrap()
            .drained_invocations,
            1
        );
        caller_table.close(cancelled.invocation, &mut ipc).unwrap();
        caller_table.close(pending.invocation, &mut ipc).unwrap();
    }

    #[test]
    fn provider_death_drains_queue_and_terminals_every_invocation() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_first_endpoint, first_caller_endpoint, _first_provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let (_second_endpoint, second_caller_endpoint, _second_provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let first = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, first_caller_endpoint, 4),
                Deadline::new(1, 1),
            )
            .unwrap();
        let second = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, second_caller_endpoint, 5),
                Deadline::new(1, 1),
            )
            .unwrap();
        let death = ipc
            .provider_died(
                provider,
                &mut provider_table,
                &mut objects,
                Deadline::new(3, 1),
            )
            .unwrap();
        assert_eq!(death.invalidated_endpoints, 2);
        assert_eq!(death.drained_invocations, 2);
        assert_eq!(death.provider(), provider);
        let retry = ipc
            .provider_died(
                provider,
                &mut provider_table,
                &mut objects,
                Deadline::new(3, 1),
            )
            .unwrap();
        assert_eq!(retry.invalidated_endpoints, 0);
        assert_eq!(retry.drained_invocations, 0);
        assert_eq!(retry.provider(), provider);
        for invocation in [first.invocation, second.invocation] {
            assert_eq!(
                ipc.invocation_result(&caller_table, invocation)
                    .unwrap()
                    .transport,
                KernelStatus::ProviderDead
            );
            caller_table.close(invocation, &mut ipc).unwrap();
        }
    }

    #[test]
    fn direct_invoke_aborts_non_control_buffer_before_visibility() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, _) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let descriptor_object = object(HandleType::Buffer, 70);
        let data_plane_object = object(HandleType::Buffer, 71);
        let descriptor = caller_table
            .issue(
                descriptor_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let data_plane = caller_table
            .issue(
                data_plane_object,
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let records = [attachment(data_plane, TransferMode::Borrow)];
        // The synthetic object authority deliberately inherits ObjectAccess's fail-closed Buffer
        // classifier. The second Buffer therefore models an object that has not been positively
        // classified by the real Buffer authority as control or DmaWindow.
        let mut objects = AttachmentObjects::new(descriptor_object, &[0xBEEF], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        assert_eq!(
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &AttachmentPolicy,
                &life,
                attached_invoke_request(caller, caller_endpoint, 41, descriptor, 1),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            caller_table
                .resolve(data_plane, HandleType::Buffer, Rights::NONE)
                .unwrap()
                .object,
            data_plane_object
        );
        assert_eq!(provider_table.pending(), 0);
        assert_eq!(objects.retains, objects.releases);
    }

    #[test]
    fn direct_reply_preflight_rejects_non_control_buffer_before_terminal_prepare() {
        let mut provider_table = Table::new();
        let revocation = RevocationStamp::new(50, 1);
        let descriptor_object = object(HandleType::Buffer, 70);
        let data_plane_object = object(HandleType::Buffer, 71);
        let data_plane = provider_table
            .issue(
                data_plane_object,
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let request =
            TransferRequest::from_wire(attachment(data_plane, TransferMode::Move)).unwrap();
        let objects = AttachmentObjects::new(descriptor_object, &[], &[]);
        assert_eq!(
            preflight_direct_generic_transfer_requests(&provider_table, &[request], &objects,),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            provider_table
                .resolve(data_plane, HandleType::Buffer, Rights::NONE)
                .unwrap()
                .object,
            data_plane_object
        );
    }

    #[test]
    fn descriptor_attachments_publish_on_receive_and_borrow_ends_on_reply() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let buffer_object = object(HandleType::Buffer, 70);
        let descriptor = caller_table
            .issue(
                buffer_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let moved = caller_table
            .issue(
                object(HandleType::File, 71),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let borrowed = caller_table
            .issue(
                object(HandleType::Directory, 72),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let records = [
            attachment(moved, TransferMode::Move),
            attachment(borrowed, TransferMode::Borrow),
        ];
        let mut objects = AttachmentObjects::new(buffer_object, &[0xBEEF], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);

        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &AttachmentPolicy,
                &life,
                attached_invoke_request(caller, caller_endpoint, 41, descriptor, 2),
                Deadline::new(1, 1),
            )
            .unwrap();
        assert_eq!(objects.reads.get(), 1);
        assert_eq!(objects.retains, 1);
        assert_eq!(
            caller_table.resolve(moved, HandleType::File, Rights::from_bits(1)),
            Err(KernelStatus::StaleHandle)
        );
        assert!(caller_table
            .resolve(borrowed, HandleType::Directory, Rights::from_bits(1))
            .is_ok());
        assert_eq!(provider_table.pending(), 2);

        let ReceiveResult::Delivered {
            reply,
            request,
            attachment_count,
            attachments,
            ..
        } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 41),
            )
            .unwrap()
        else {
            panic!("published request must deliver its reserved attachments")
        };
        assert_eq!(attachment_count, 2);
        assert_eq!(request.descriptor_word_count, 1);
        assert_eq!(request.descriptor_words[0], 0xBEEF);
        assert!(provider_table
            .resolve(attachments[0], HandleType::File, Rights::from_bits(1))
            .is_ok());
        assert!(provider_table
            .resolve(attachments[1], HandleType::Directory, Rights::from_bits(1),)
            .is_ok());

        let invocation_object = caller_table
            .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        objects.bulk_invocation = Some(invocation_object);
        let reply_request = ReplyRequest {
            provider,
            now: Deadline::new(3, 1),
            provider_status: 0,
            inline: [0; 2],
            descriptor: RawHandle::INVALID,
            attachment_count: 0,
        };
        assert_eq!(
            ipc.reply(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                reply_request,
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert!(provider_table
            .resolve(attachments[1], HandleType::Directory, Rights::from_bits(1),)
            .is_ok());
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Err(KernelStatus::WouldBlock)
        );
        objects.bulk_invocation = None;
        ipc.reply(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            reply,
            reply_request,
        )
        .unwrap();
        assert!(provider_table
            .resolve(attachments[0], HandleType::File, Rights::from_bits(1))
            .is_ok());
        assert_eq!(
            provider_table.resolve(attachments[1], HandleType::Directory, Rights::from_bits(1),),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(objects.releases, 1);
        provider_table.close(attachments[0], &mut objects).unwrap();
        caller_table.close(started.invocation, &mut ipc).unwrap();
    }

    #[test]
    fn no_bulk_descriptor_snapshot_prepare_abort_commit_receive_reply_for_2_4_13_words() {
        for (case, word_count) in [2usize, 4, 13].into_iter().enumerate() {
            let mut endpoints = Endpoints::new();
            let mut waits = Core::new();
            let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
            let mut replies = Replies::new();
            let mut caller_table = Table::new();
            let mut provider_table = Table::new();
            let mut life = Life::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live(&mut life, 30 + case as u64 * 2);
            let provider = start_live(&mut life, 31 + case as u64 * 2);
            let (endpoint, caller_endpoint, provider_endpoint) = setup_endpoint(
                &mut endpoints,
                &mut waits,
                &mut caller_table,
                &mut provider_table,
                provider,
                &life,
            );
            let descriptor_object = object(HandleType::Buffer, 70);
            let descriptor = caller_table
                .issue(
                    descriptor_object,
                    grant(
                        crate::capability::BUFFER_READ,
                        Deadline::new(200, 1),
                        RevocationStamp::new(50, 1),
                    ),
                )
                .unwrap();
            let mut words = [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize];
            for (index, word) in words[..word_count].iter_mut().enumerate() {
                *word = 0xD500_0000_0000_0000 | index as u64;
            }
            let mut objects = AttachmentObjects::new(descriptor_object, &words[..word_count], &[]);
            let policy = DescriptorOnlyPolicy::new(&words[..word_count], false);
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);

            let mut request = invoke_request(caller, caller_endpoint, 41);
            request.descriptor = descriptor;
            let prepared = {
                let mut peer = InvocationPeerTable::Distinct(&mut provider_table);
                ipc.prepare_invoke_start(
                    &mut caller_table,
                    &mut peer,
                    &mut objects,
                    &policy,
                    &life,
                    request,
                    Deadline::new(1, 1),
                )
                .unwrap()
            };
            assert_eq!(
                EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
                Ok(0)
            );
            {
                let mut peer = InvocationPeerTable::Distinct(&mut provider_table);
                ipc.abort_invoke_start(&mut caller_table, &mut peer, &mut objects, prepared);
            }
            assert_eq!(
                EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
                Ok(0)
            );

            let mut request = invoke_request(caller, caller_endpoint, 42);
            request.descriptor = descriptor;
            let prepared = {
                let mut peer = InvocationPeerTable::Distinct(&mut provider_table);
                ipc.prepare_invoke_start(
                    &mut caller_table,
                    &mut peer,
                    &mut objects,
                    &policy,
                    &life,
                    request,
                    Deadline::new(1, 1),
                )
                .unwrap()
            };
            let started = {
                let mut peer = InvocationPeerTable::Distinct(&mut provider_table);
                ipc.commit_prepared_invoke_start(&mut caller_table, &mut peer, prepared)
            };
            caller_table.close(descriptor, &mut objects).unwrap();
            for byte in &mut objects.bytes[..objects.len] {
                *byte ^= 0xFF;
            }

            let ReceiveResult::Delivered {
                reply,
                request,
                attachment_count,
                ..
            } = ipc
                .receive(
                    &mut provider_table,
                    &mut objects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(40, 41),
                )
                .unwrap()
            else {
                panic!("committed descriptor-only invocation must deliver")
            };
            assert_eq!(attachment_count, 0);
            assert_eq!(request.descriptor_word_count, word_count as u8);
            assert_eq!(request.descriptor_words[..word_count], words[..word_count]);

            ipc.reply(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(3, 1),
                    provider_status: 0,
                    inline: [0; 2],
                    descriptor: RawHandle::INVALID,
                    attachment_count: 0,
                },
            )
            .unwrap();
            caller_table.close(started.invocation, &mut ipc).unwrap();
        }
    }

    #[test]
    fn no_bulk_descriptor_rejects_hidden_attachment_count_mismatch_and_bulk_policy() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, _) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let descriptor_object = object(HandleType::Buffer, 70);
        let descriptor = caller_table
            .issue(
                descriptor_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    RevocationStamp::new(50, 1),
                ),
            )
            .unwrap();
        let mut objects = AttachmentObjects::new(
            descriptor_object,
            &[0xBEEF],
            &[attachment(RawHandle::INVALID, TransferMode::Move)],
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let mut request = invoke_request(caller, caller_endpoint, 41);
        request.descriptor = descriptor;
        assert!(matches!(
            ipc.prepare_invoke_start(
                &mut caller_table,
                &mut InvocationPeerTable::Distinct(&mut provider_table),
                &mut objects,
                &Policy,
                &life,
                request,
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::InvalidDescriptor)
        ));
        assert_eq!(objects.reads.get(), 1);
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(0)
        );

        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 40);
        let provider = start_live(&mut life, 41);
        let (endpoint, caller_endpoint, _) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let descriptor_object = object(HandleType::Buffer, 70);
        let descriptor = caller_table
            .issue(
                descriptor_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    RevocationStamp::new(50, 1),
                ),
            )
            .unwrap();
        let mut objects = AttachmentObjects::new(descriptor_object, &[0xBEEF], &[]);
        let policy = DescriptorOnlyPolicy::new(&[0xBEEF], true);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let mut request = invoke_request(caller, caller_endpoint, 41);
        request.descriptor = descriptor;
        assert!(matches!(
            ipc.prepare_invoke_start(
                &mut caller_table,
                &mut InvocationPeerTable::Distinct(&mut provider_table),
                &mut objects,
                &policy,
                &life,
                request,
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::UnsupportedOperation)
        ));
        assert_eq!(objects.reads.get(), 1);
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(0)
        );
    }

    #[test]
    fn no_bulk_reply_composite_abort_and_commit_preserve_ipc_visibility() {
        struct RejectPublishedViews;

        impl crate::lifecycle::PublishedViewProvider for RejectPublishedViews {
            fn view_for_published(
                &self,
                _address_space: crate::lifecycle::AddressSpaceId,
                _record: crate::lifecycle::MappingRecord,
            ) -> Result<crate::fault::KernelMappingView, KernelStatus> {
                Err(KernelStatus::OperationDenied)
            }
        }

        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut objects = ObjectAuthority::<1, 128, 1, 1>::new();
        let mut resident_pages = crate::fault::ResidentPageAuthority::<1, 1>::new(
            crate::fault::ResidentCapabilityKey::for_test(),
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 61),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 61),
            )
            .unwrap()
        else {
            panic!("inline request must be delivered")
        };
        let request = ReplyRequest {
            provider,
            now: Deadline::new(3, 1),
            provider_status: 9,
            inline: [10, 11],
            descriptor: RawHandle::INVALID,
            attachment_count: 0,
        };

        let prepared = life
            .prepare_reply_with_bulk_terminal(
                &mut ipc,
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                &RejectPublishedViews,
                &mut resident_pages,
                reply,
                request,
            )
            .unwrap();
        assert!(prepared.reply_attempt().terminal_wait_preview().is_some());
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Err(KernelStatus::WouldBlock)
        );
        assert!(provider_table
            .resolve(reply, HandleType::Reply, REPLY_USE)
            .is_ok());
        life.abort_reply_with_bulk_terminal(
            &mut ipc,
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            &mut resident_pages,
            prepared,
        );
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Err(KernelStatus::WouldBlock)
        );
        assert!(provider_table
            .resolve(reply, HandleType::Reply, REPLY_USE)
            .is_ok());

        let prepared = life
            .prepare_reply_with_bulk_terminal(
                &mut ipc,
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                &RejectPublishedViews,
                &mut resident_pages,
                reply,
                request,
            )
            .unwrap();
        life.revalidate_reply_with_bulk_terminal(
            &mut ipc,
            &provider_table,
            &caller_table,
            &objects,
            &prepared,
        )
        .unwrap();
        let committed = life.commit_reply_with_bulk_terminal(
            &mut ipc,
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            &mut resident_pages,
            prepared,
        );
        assert_eq!(committed.invocation_status, KernelStatus::Success);
        assert_eq!(
            provider_table.resolve(reply, HandleType::Reply, REPLY_USE),
            Err(KernelStatus::StaleHandle)
        );
        let taken = ipc
            .take_result(
                &mut caller_table,
                &mut objects,
                started.invocation,
                Deadline::new(4, 1),
            )
            .unwrap();
        assert_eq!(taken.result, InvocationResult::provider(9, [10, 11], 0));
        ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation)
            .unwrap();

        // Reuse the same lifecycle authorities for a failed queued request. Neither producer
        // may consult a mapping view when there is no bulk attachment.
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 62),
                Deadline::new(5, 1),
            )
            .unwrap();
        let invocation = caller_table
            .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let prepared = life
            .prepare_transport_failure_with_bulk_terminal_current_provider(
                &mut ipc,
                &provider_table,
                &mut objects,
                &RejectPublishedViews,
                &mut resident_pages,
                invocation,
                KernelStatus::StaleHandle,
                Deadline::new(6, 1),
            )
            .unwrap();
        assert_eq!(
            prepared.transport_attempt().terminal_cause(),
            crate::invocation::InvocationTerminalCause::TransportFailure
        );
        life.revalidate_transport_with_bulk_terminal(
            &mut ipc,
            &provider_table,
            &objects,
            &prepared,
        )
        .unwrap();
        life.abort_transport_with_bulk_terminal(
            &mut ipc,
            &mut objects,
            &mut resident_pages,
            prepared,
        );
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Err(KernelStatus::WouldBlock)
        );

        let prepared = life
            .prepare_expire_with_bulk_terminal_quiescent(
                &mut ipc,
                &provider_table,
                &mut objects,
                &RejectPublishedViews,
                &mut resident_pages,
                invocation,
                Deadline::new(100, 1),
            )
            .unwrap();
        assert_eq!(
            prepared.transport_attempt().terminal_cause(),
            crate::invocation::InvocationTerminalCause::Deadline
        );
        life.revalidate_transport_with_bulk_terminal(
            &mut ipc,
            &provider_table,
            &objects,
            &prepared,
        )
        .unwrap();
        let _ = life.commit_transport_with_bulk_terminal(
            &mut ipc,
            &mut provider_table,
            &mut objects,
            &mut resident_pages,
            prepared,
        );
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation)
                .unwrap()
                .transport,
            KernelStatus::DeadlineExceeded
        );
    }

    #[test]
    fn deadline_before_receive_releases_move_without_reviving_sender() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let buffer_object = object(HandleType::Buffer, 70);
        let descriptor = caller_table
            .issue(
                buffer_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let moved = caller_table
            .issue(
                object(HandleType::File, 71),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let records = [attachment(moved, TransferMode::Move)];
        let mut objects = AttachmentObjects::new(buffer_object, &[0xBEEF], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &AttachmentPolicy,
                &life,
                attached_invoke_request(caller, caller_endpoint, 42, descriptor, 1),
                Deadline::new(1, 1),
            )
            .unwrap();

        let invocation = caller_table
            .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let mut expired = ipc
            .prepare_expire_attempt(&provider_table, invocation, Deadline::new(100, 1))
            .unwrap();
        assert_eq!(expired.invocation(), invocation);
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Err(KernelStatus::WouldBlock)
        );
        ipc.commit_transport_terminal_preterminal(&mut provider_table, &mut objects, &mut expired);
        assert_eq!(provider_table.pending(), 0);
        assert_eq!(objects.releases, 1);
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Err(KernelStatus::WouldBlock)
        );
        ipc.commit_transport_terminal(expired);
        assert_eq!(
            caller_table.resolve(moved, HandleType::File, Rights::from_bits(1)),
            Err(KernelStatus::StaleHandle)
        );
        assert!(matches!(
            ipc.receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(101, 1),
                RevocationStamp::new(40, 42),
            ),
            Ok(ReceiveResult::WouldBlock { .. })
        ));
        caller_table.close(started.invocation, &mut ipc).unwrap();
    }

    #[test]
    fn transport_terminal_prepare_abort_preserves_borrow_and_exact_failure_cause() {
        for (now, cause, status) in [
            (
                Deadline::new(2, 1),
                crate::invocation::InvocationTerminalCause::TransportFailure,
                KernelStatus::StaleHandle,
            ),
            (
                Deadline::new(100, 1),
                crate::invocation::InvocationTerminalCause::Deadline,
                KernelStatus::DeadlineExceeded,
            ),
        ] {
            let mut endpoints = Endpoints::new();
            let mut waits = Core::new();
            let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
            let mut replies = Replies::new();
            let mut caller_table = Table::new();
            let mut provider_table = Table::new();
            let mut life = Life::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live(&mut life, 30);
            let provider = start_live(&mut life, 31);
            let (_, caller_endpoint, _) = setup_endpoint(
                &mut endpoints,
                &mut waits,
                &mut caller_table,
                &mut provider_table,
                provider,
                &life,
            );
            let revocation = RevocationStamp::new(50, 1);
            let buffer_object = object(HandleType::Buffer, 70);
            let descriptor = caller_table
                .issue(
                    buffer_object,
                    grant(
                        crate::capability::BUFFER_READ,
                        Deadline::new(200, 1),
                        revocation,
                    ),
                )
                .unwrap();
            let borrowed = caller_table
                .issue(
                    object(HandleType::File, 71),
                    grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
                )
                .unwrap();
            let records = [attachment(borrowed, TransferMode::Borrow)];
            let mut objects = AttachmentObjects::new(buffer_object, &[0xBEEF], &records);
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let started = ipc
                .invoke_start(
                    &mut caller_table,
                    &mut provider_table,
                    &mut objects,
                    &AttachmentPolicy,
                    &life,
                    attached_invoke_request(caller, caller_endpoint, 42, descriptor, 1),
                    Deadline::new(1, 1),
                )
                .unwrap();
            let invocation = caller_table
                .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
                .unwrap()
                .object;
            let prepared = ipc
                .prepare_transport_failure_attempt(
                    &provider_table,
                    invocation,
                    KernelStatus::StaleHandle,
                    now,
                )
                .unwrap();
            assert_eq!(prepared.terminal_cause(), cause);
            assert_eq!(
                prepared.result(),
                InvocationResult {
                    transport: status,
                    provider_status: 0,
                    inline: [0; 2],
                    attachment_count: 0
                }
            );
            ipc.revalidate_transport_terminal_attempt(&provider_table, &prepared)
                .unwrap();
            ipc.abort_transport_terminal_attempt(prepared);
            assert_eq!(objects.releases, 0);
            assert_eq!(provider_table.pending(), 1);
            assert_eq!(
                ipc.invocation_result(&caller_table, started.invocation),
                Err(KernelStatus::WouldBlock)
            );

            let mut prepared = ipc
                .prepare_transport_failure_attempt(
                    &provider_table,
                    invocation,
                    KernelStatus::StaleHandle,
                    now,
                )
                .unwrap();
            ipc.revalidate_transport_terminal_attempt(&provider_table, &prepared)
                .unwrap();
            ipc.commit_transport_terminal_preterminal(
                &mut provider_table,
                &mut objects,
                &mut prepared,
            );
            assert_eq!(provider_table.pending(), 0);
            assert_eq!(objects.releases, 1);
            assert!(caller_table
                .resolve(borrowed, HandleType::File, Rights::from_bits(1))
                .is_ok());
            assert_eq!(
                ipc.invocation_result(&caller_table, started.invocation),
                Err(KernelStatus::WouldBlock)
            );
            ipc.commit_transport_terminal(prepared);
            assert_eq!(
                ipc.invocation_result(&caller_table, started.invocation),
                Ok(InvocationResult {
                    transport: status,
                    provider_status: 0,
                    inline: [0; 2],
                    attachment_count: 0
                })
            );
        }
    }

    #[test]
    fn revoked_attachment_rejects_queue_head_and_wakes_caller() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let buffer_object = object(HandleType::Buffer, 70);
        let descriptor = caller_table
            .issue(
                buffer_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let moved = caller_table
            .issue(
                object(HandleType::File, 71),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let records = [attachment(moved, TransferMode::Move)];
        let mut objects = AttachmentObjects::new(buffer_object, &[0xBEEF], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &AttachmentPolicy,
                &life,
                attached_invoke_request(caller, caller_endpoint, 44, descriptor, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        objects.revocation = RevocationStamp::new(51, 1);

        assert!(matches!(
            ipc.receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 44),
            ),
            Ok(ReceiveResult::WouldBlock { .. })
        ));
        assert_eq!(provider_table.pending(), 0);
        assert_eq!(objects.releases, 1);
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation)
                .unwrap()
                .transport,
            KernelStatus::OperationDenied
        );
        assert_eq!(
            caller_table.resolve(moved, HandleType::File, Rights::from_bits(1)),
            Err(KernelStatus::StaleHandle)
        );
        caller_table.close(started.invocation, &mut ipc).unwrap();
    }

    #[test]
    fn provider_death_releases_undelivered_borrow_once() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, _) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let buffer_object = object(HandleType::Buffer, 70);
        let descriptor = caller_table
            .issue(
                buffer_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let borrowed = caller_table
            .issue(
                object(HandleType::Directory, 72),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let records = [attachment(borrowed, TransferMode::Borrow)];
        let mut objects = AttachmentObjects::new(buffer_object, &[0xBEEF], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &AttachmentPolicy,
                &life,
                attached_invoke_request(caller, caller_endpoint, 43, descriptor, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        assert_eq!(objects.retains, 1);

        let death = ipc
            .provider_died(
                provider,
                &mut provider_table,
                &mut objects,
                Deadline::new(3, 1),
            )
            .unwrap();
        assert_eq!(death.drained_invocations, 1);
        assert_eq!(provider_table.pending(), 0);
        assert_eq!(objects.releases, 1);
        assert!(caller_table
            .resolve(borrowed, HandleType::Directory, Rights::from_bits(1))
            .is_ok());
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation)
                .unwrap()
                .transport,
            KernelStatus::ProviderDead
        );
        caller_table.close(started.invocation, &mut ipc).unwrap();
    }

    #[test]
    fn result_move_and_exact_delegate_are_delivered_by_one_object_level_take() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let buffer_object = object(HandleType::Buffer, 80);
        let descriptor = provider_table
            .issue(
                buffer_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let moved = provider_table
            .issue(
                object(HandleType::File, 81),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let delegated = provider_table
            .issue(
                object(HandleType::Directory, 82),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let mut delegated_attachment = attachment(delegated, TransferMode::DelegateExact);
        delegated_attachment.rights = 0;
        delegated_attachment.deadline_ticks = 0;
        delegated_attachment.operation_budget_ceiling = 0;
        delegated_attachment.deadline_epoch = 0;
        delegated_attachment.delegation_depth = 0;
        let records = [attachment(moved, TransferMode::Move), delegated_attachment];
        let mut objects = AttachmentObjects::new(buffer_object, &[], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 51),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 51),
            )
            .unwrap()
        else {
            panic!("inline request must be delivered")
        };
        let duplicate = caller_table
            .duplicate(
                started.invocation,
                GrantBounds::new(
                    Rights::from_bits(INVOCATION_TAKE_RESULT.bits() | INVOCATION_WAIT.bits()),
                    Deadline::new(100, 1),
                    3,
                    0,
                ),
                &mut ipc,
            )
            .unwrap();

        let committed = ipc
            .reply(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(3, 1),
                    provider_status: 9,
                    inline: [10, 11],
                    descriptor,
                    attachment_count: 2,
                },
            )
            .unwrap();
        assert_eq!(committed.invocation_status, KernelStatus::Success);
        assert_eq!(objects.reads.get(), 1);
        assert_eq!(objects.retains, 1);
        assert_eq!(caller_table.pending(), 2);
        assert_eq!(
            provider_table.resolve(moved, HandleType::File, Rights::from_bits(1)),
            Err(KernelStatus::StaleHandle)
        );
        assert!(provider_table
            .resolve(delegated, HandleType::Directory, Rights::from_bits(1))
            .is_ok());

        let taken = ipc
            .take_result(
                &mut caller_table,
                &mut objects,
                started.invocation,
                Deadline::new(4, 1),
            )
            .unwrap();
        assert_eq!(taken.delivery_status, KernelStatus::Success);
        assert_eq!(taken.result, InvocationResult::provider(9, [10, 11], 2));
        assert_eq!(taken.attachment_count, 2);
        assert_eq!(caller_table.pending(), 0);
        assert!(caller_table
            .resolve(taken.attachments[0], HandleType::File, Rights::from_bits(1))
            .is_ok());
        assert!(caller_table
            .resolve(
                taken.attachments[1],
                HandleType::Directory,
                Rights::from_bits(1),
            )
            .is_ok());
        assert_eq!(
            caller_table
                .resolve(
                    taken.attachments[1],
                    HandleType::Directory,
                    Rights::from_bits(1),
                )
                .unwrap()
                .grant
                .bounds,
            GrantBounds::new(Rights::from_bits(1), Deadline::new(200, 1), 16, 0)
        );
        assert_eq!(
            ipc.take_result(
                &mut caller_table,
                &mut objects,
                duplicate,
                Deadline::new(5, 1),
            ),
            Err(KernelStatus::AlreadyCompleted)
        );

        caller_table
            .close(taken.attachments[0], &mut objects)
            .unwrap();
        caller_table
            .close(taken.attachments[1], &mut objects)
            .unwrap();
        ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation)
            .unwrap();
        ipc.close_invocation_handle(&mut caller_table, &mut objects, duplicate)
            .unwrap();
    }

    #[test]
    fn revoked_result_delivery_is_released_and_consumed_once() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let buffer_object = object(HandleType::Buffer, 83);
        let descriptor = provider_table
            .issue(
                buffer_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let moved = provider_table
            .issue(
                object(HandleType::File, 84),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let records = [attachment(moved, TransferMode::Move)];
        let mut objects = AttachmentObjects::new(buffer_object, &[], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 52),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 52),
            )
            .unwrap()
        else {
            panic!("inline request must be delivered")
        };
        ipc.reply(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            reply,
            ReplyRequest {
                provider,
                now: Deadline::new(3, 1),
                provider_status: 0,
                inline: [0; 2],
                descriptor,
                attachment_count: 1,
            },
        )
        .unwrap();
        assert_eq!(caller_table.pending(), 1);
        objects.revocation = RevocationStamp::new(51, 1);

        let taken = ipc
            .take_result(
                &mut caller_table,
                &mut objects,
                started.invocation,
                Deadline::new(4, 1),
            )
            .unwrap();
        assert_eq!(taken.result.attachment_count, 1);
        assert_eq!(taken.delivery_status, KernelStatus::OperationDenied);
        assert_eq!(taken.attachment_count, 0);
        assert_eq!(caller_table.pending(), 0);
        assert_eq!(objects.releases, 1);
        assert_eq!(
            ipc.take_result(
                &mut caller_table,
                &mut objects,
                started.invocation,
                Deadline::new(5, 1),
            ),
            Err(KernelStatus::AlreadyCompleted)
        );
        ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation)
            .unwrap();
    }

    #[test]
    fn successful_result_is_abandoned_when_caller_closed_its_last_observer() {
        successful_result_abandonment_case(true);
        successful_result_abandonment_case(false);
    }

    fn successful_result_abandonment_case(close_before_reply: bool) {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let buffer_object = object(HandleType::Buffer, 85);
        let descriptor = provider_table
            .issue(
                buffer_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let moved = provider_table
            .issue(
                object(HandleType::File, 86),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let records = [attachment(moved, TransferMode::Move)];
        let mut objects = AttachmentObjects::new(buffer_object, &[], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 53),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 53),
            )
            .unwrap()
        else {
            panic!("inline request must be delivered")
        };
        if close_before_reply {
            ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation)
                .unwrap();
        }
        ipc.reply(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            reply,
            ReplyRequest {
                provider,
                now: Deadline::new(3, 1),
                provider_status: 0,
                inline: [0; 2],
                descriptor,
                attachment_count: 1,
            },
        )
        .unwrap();
        if !close_before_reply {
            assert_eq!(caller_table.pending(), 1);
            let releases_before_close = objects.releases;
            let close = ipc
                .prepare_invocation_close(&caller_table, started.invocation)
                .unwrap();
            ipc.commit_invocation_close(&mut caller_table, &mut objects, close);
            assert_eq!(objects.releases, releases_before_close + 1);
        }
        assert_eq!(caller_table.pending(), 0);
        assert_eq!(objects.releases, 1);
        assert_eq!(
            provider_table.resolve(moved, HandleType::File, Rights::from_bits(1)),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn deadline_winning_reply_restores_unpublished_result_move() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let buffer_object = object(HandleType::Buffer, 87);
        let descriptor = provider_table
            .issue(
                buffer_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let moved = provider_table
            .issue(
                object(HandleType::File, 88),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let records = [attachment(moved, TransferMode::Move)];
        let mut objects = AttachmentObjects::new(buffer_object, &[], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 54),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 54),
            )
            .unwrap()
        else {
            panic!("inline request must be delivered")
        };
        assert_eq!(
            provider_table.resolve(reply, HandleType::Reply, REPLY_USE)
                .unwrap().grant.bounds.deadline,
            Deadline::new(100, 1)
        );
        let mut prepared = ipc
            .prepare_reply_attempt(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(100, 1),
                    provider_status: 0,
                    inline: [0; 2],
                    descriptor,
                    attachment_count: 1,
                },
            )
            .unwrap();
        let provider_snapshot = provider_table.snapshot_id();
        let caller_snapshot = caller_table.snapshot_id();
        assert_eq!(prepared.provider_table_snapshot, provider_snapshot);
        assert_eq!(prepared.caller_table_snapshot, caller_snapshot);
        assert_eq!(prepared.invocation_status, KernelStatus::DeadlineExceeded);
        assert_eq!(prepared.result_publish_count, 0);
        assert_eq!(
            ipc.revalidate_reply_attempt(&provider_table, &caller_table, &prepared),
            Ok(())
        );
        ipc.commit_reply_preterminal(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            &mut prepared,
        );
        let committed = ipc.commit_reply_terminal(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            prepared,
        );
        assert_eq!(committed.invocation_status, KernelStatus::DeadlineExceeded);
        assert_eq!(
            committed.native_reply_status(),
            KernelStatus::AlreadyCompleted
        );
        assert_eq!(
            provider_table.resolve(reply, HandleType::Reply, REPLY_USE),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(caller_table.pending(), 0);
        assert!(provider_table
            .resolve(moved, HandleType::File, Rights::from_bits(1))
            .is_ok());
        assert_eq!(objects.releases, 0);
        let taken = ipc
            .take_result(
                &mut caller_table,
                &mut objects,
                started.invocation,
                Deadline::new(101, 1),
            )
            .unwrap();
        assert_eq!(taken.result.transport, KernelStatus::DeadlineExceeded);
        assert_eq!(taken.result.attachment_count, 0);
        ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation)
            .unwrap();
    }

    #[test]
    fn reply_after_grant_deadline_is_denied_without_consuming_observation() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 55),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 55),
            )
            .unwrap()
        else {
            panic!("original invocation must deliver its real Reply");
        };
        let capability = *provider_table
            .resolve(reply, HandleType::Reply, REPLY_USE)
            .unwrap();
        assert_eq!(capability.grant.bounds.deadline, Deadline::new(100, 1));
        let binding = ipc
            .replies
            .binding_for_use(capability.object, provider)
            .unwrap();
        let held_before = InvocationAuthority::new(ipc.invocations, ipc.waits)
            .reference_count(binding.0)
            .unwrap();
        assert_eq!(
            held_before, 3,
            "caller observer, Pending continuation, and queue custody transferred to Reply"
        );
        let source = ipc
            .invocations
            .resolve_wait_source(binding.0, INVOCATION_WAIT, INVOCATION_TERMINAL)
            .unwrap();
        let readiness = ipc.waits.source_snapshot(source).unwrap();
        let snapshots = (provider_table.snapshot_id(), caller_table.snapshot_id());
        assert_eq!(
            ipc.reply(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(101, 1),
                    provider_status: 0,
                    inline: [0; 2],
                    descriptor: RawHandle::INVALID,
                    attachment_count: 0
                },
            ),
            Err(KernelStatus::DeadlineExceeded)
        );
        assert_eq!(
            (provider_table.snapshot_id(), caller_table.snapshot_id()),
            snapshots
        );
        assert_eq!(
            *provider_table
                .resolve(reply, HandleType::Reply, REPLY_USE)
                .unwrap(),
            capability
        );
        assert_eq!(
            ipc.replies
                .binding_for_use(capability.object, provider)
                .unwrap(),
            binding
        );
        assert_eq!(ipc.waits.source_snapshot(source).unwrap(), readiness);
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(
            InvocationAuthority::new(ipc.invocations, ipc.waits).reference_count(binding.0),
            Ok(held_before)
        );
        // Mechanical Close releases the original queue reference now held by Reply:
        // 3 -> 2 leaves the caller observer and Pending continuation. Audit capsules
        // do not hold an Invocation reference. Close does not select a terminal winner.
        provider_table.close(reply, &mut ipc).unwrap();
        assert_eq!(
            provider_table.resolve(reply, HandleType::Reply, REPLY_USE),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            ipc.replies.binding_for_use(capability.object, provider),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            InvocationAuthority::new(ipc.invocations, ipc.waits).reference_count(binding.0),
            Ok(held_before - 1)
        );
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Err(KernelStatus::WouldBlock)
        );
        ipc.cancel(
            &caller_table,
            &mut provider_table,
            &mut objects,
            started.invocation,
            Deadline::new(101, 1),
        )
        .unwrap();
        // The actual deadline terminal releases the Pending continuation: 2 -> 1.
        assert_eq!(
            InvocationAuthority::new(ipc.invocations, ipc.waits).reference_count(binding.0),
            Ok(1)
        );
        let taken = ipc
            .take_result(
                &mut caller_table,
                &mut objects,
                started.invocation,
                Deadline::new(102, 1),
            )
            .unwrap();
        assert_eq!(taken.result.transport, KernelStatus::DeadlineExceeded);
        assert_eq!(taken.result.attachment_count, 0);
        assert_eq!(
            InvocationAuthority::new(ipc.invocations, ipc.waits).reference_count(binding.0),
            Ok(1),
            "TakeResult consumes the result, not the caller observation"
        );
        ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation)
            .unwrap();
        assert_eq!(
            InvocationAuthority::new(ipc.invocations, ipc.waits).reference_count(binding.0),
            Err(KernelStatus::StaleHandle),
            "the final caller Close drains the last ref and recycles the original Invocation"
        );
        assert_eq!(ipc.waits.preflight_observe_source_destroyed(source), Ok(()));
    }

    #[test]
    fn denied_policy_does_not_allocate_invocation_or_touch_queue() {
        struct Deny;
        struct OverBudget;
        struct WrongPolicySet;
        impl InterfacePolicyAccess for Deny {
            fn authorize(
                &self,
                _publication: EndpointPublication,
                _request: InvocationRequest,
                _attachments: &[TransferRequest],
                _mode: InvokeMode,
                _call_kind: InvocationCallKind,
            ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
                Err(KernelStatus::UnsupportedOperation)
            }
        }

        impl InterfacePolicyAccess for OverBudget {
            fn authorize(
                &self,
                _publication: EndpointPublication,
                _request: InvocationRequest,
                _attachments: &[TransferRequest],
                _mode: InvokeMode,
                _call_kind: InvocationCallKind,
            ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
                let mut authorization = policy_authorization();
                authorization.decision.operation_units = 17;
                Ok(authorization)
            }
        }

        impl InterfacePolicyAccess for WrongPolicySet {
            fn authorize(
                &self,
                _publication: EndpointPublication,
                _request: InvocationRequest,
                _attachments: &[TransferRequest],
                _mode: InvokeMode,
                _call_kind: InvocationCallKind,
            ) -> Result<InvocationPolicyAuthorization, KernelStatus> {
                Ok(InvocationPolicyAuthorization {
                    decision: policy_decision(),
                    policy_set_digest: PolicySetDigest::from_authority([0xA6; 32]),
                })
            }
        }

        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, _) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let occupied = caller_table.occupied();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        assert_eq!(
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Deny,
                &life,
                invoke_request(caller, caller_endpoint, 6),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::UnsupportedOperation)
        );
        assert_eq!(
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &OverBudget,
                &life,
                invoke_request(caller, caller_endpoint, 7),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &WrongPolicySet,
                &life,
                invoke_request(caller, caller_endpoint, 8),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(caller_table.occupied(), occupied);
        drop(ipc);
        assert_eq!(
            EndpointAuthority::new(&mut endpoints, &mut waits).queue_len(endpoint),
            Ok(0)
        );
    }

    #[test]
    fn send_enqueues_without_caller_handle_and_receive_has_no_reply() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let send_handle =
            issue_send_handle(&mut endpoints, &mut waits, &mut caller_table, endpoint);
        let occupied = caller_table.occupied();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);

        assert_eq!(
            ipc.send(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 1),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, send_handle, 1),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::OperationDenied)
        );

        let sent = ipc
            .send(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, send_handle, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        assert_eq!(caller_table.occupied(), occupied);
        drop(ipc);
        assert_eq!(
            EndpointAuthority::new(&mut endpoints, &mut waits).queue_len(endpoint),
            Ok(1)
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let received = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered {
            reply,
            call,
            caller: observed_caller,
            context,
            request: observed_request,
            ..
        } = received
        else {
            panic!("queued send must be delivered")
        };
        assert_eq!(reply, RawHandle::INVALID);
        assert_eq!(call, sent.call);
        assert_eq!(observed_caller, Some(caller));
        assert_eq!(context.origin.local_process(), Some(caller));
        assert_eq!(context.current_sender.local_process(), Some(caller));
        assert_eq!(context.charge_owner, context.origin);
        assert_eq!(observed_request, request());
        assert!(matches!(
            ipc.receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(3, 1),
                RevocationStamp::new(40, 2),
            ),
            Ok(ReceiveResult::WouldBlock { .. })
        ));
        drop(ipc);
        assert_eq!(
            EndpointAuthority::new(&mut endpoints, &mut waits).queue_len(endpoint),
            Ok(0)
        );
    }

    #[test]
    fn send_rejects_borrow_before_any_attachment_reservation() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, _, _) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let send_handle =
            issue_send_handle(&mut endpoints, &mut waits, &mut caller_table, endpoint);
        let revocation = RevocationStamp::new(50, 1);
        let descriptor_object = object(HandleType::Buffer, 70);
        let descriptor = caller_table
            .issue(
                descriptor_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let borrowed = caller_table
            .issue(
                object(HandleType::Directory, 72),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let records = [attachment(
            borrowed,
            shared::kernel_abi::TransferMode::Borrow,
        )];
        let mut objects = AttachmentObjects::new(descriptor_object, &[0xBEEF], &records);
        let caller_occupied = caller_table.occupied();
        let provider_pending = provider_table.pending();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);

        assert_eq!(
            ipc.send(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &AttachmentPolicy,
                &life,
                attached_invoke_request(caller, send_handle, 42, descriptor, 1),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(caller_table.occupied(), caller_occupied);
        assert_eq!(provider_table.pending(), provider_pending);
        assert_eq!(objects.retains, 0);
        assert!(caller_table
            .resolve(borrowed, HandleType::Directory, Rights::from_bits(1))
            .is_ok());
        drop(ipc);
        assert_eq!(
            EndpointAuthority::new(&mut endpoints, &mut waits).queue_len(endpoint),
            Ok(0)
        );
    }

    #[test]
    fn send_queue_full_is_backpressure_and_does_not_drop() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, _, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let send_handle =
            issue_send_handle(&mut endpoints, &mut waits, &mut caller_table, endpoint);
        let occupied = caller_table.occupied();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        ipc.send(
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &Policy,
            &life,
            invoke_request(caller, send_handle, 1),
            Deadline::new(1, 1),
        )
        .unwrap();
        ipc.send(
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &Policy,
            &life,
            invoke_request(caller, send_handle, 2),
            Deadline::new(1, 1),
        )
        .unwrap();
        assert_eq!(
            ipc.send(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, send_handle, 3),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(caller_table.occupied(), occupied);
        drop(ipc);
        assert_eq!(
            EndpointAuthority::new(&mut endpoints, &mut waits).queue_len(endpoint),
            Ok(2)
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        assert!(matches!(
            ipc.receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 1),
            ),
            Ok(ReceiveResult::Delivered {
                reply: RawHandle::INVALID,
                ..
            })
        ));
        assert!(matches!(
            ipc.receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(3, 1),
                RevocationStamp::new(40, 2),
            ),
            Ok(ReceiveResult::Delivered {
                reply: RawHandle::INVALID,
                ..
            })
        ));
        ipc.send(
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &Policy,
            &life,
            invoke_request(caller, send_handle, 4),
            Deadline::new(1, 1),
        )
        .unwrap();
        drop(ipc);
        assert_eq!(
            EndpointAuthority::new(&mut endpoints, &mut waits).queue_len(endpoint),
            Ok(1)
        );
    }

    #[test]
    fn send_does_not_require_caller_or_provider_handle_slots() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let send_handle =
            issue_send_handle(&mut endpoints, &mut waits, &mut caller_table, endpoint);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        while caller_table.available() != 0 {
            caller_table
                .duplicate(
                    send_handle,
                    GrantBounds::new(ENDPOINT_SEND, Deadline::new(200, 1), 16, 1),
                    &mut ipc,
                )
                .unwrap();
        }
        assert_eq!(
            ipc.invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 1),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::HandleTableFull)
        );
        ipc.send(
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &Policy,
            &life,
            invoke_request(caller, send_handle, 1),
            Deadline::new(1, 1),
        )
        .unwrap();

        let mut dummy_slot = 20;
        while provider_table.available() != 0 {
            provider_table
                .issue(
                    object(HandleType::Buffer, dummy_slot),
                    grant(
                        Rights::NONE,
                        Deadline::new(200, 1),
                        RevocationStamp::new(99, 1),
                    ),
                )
                .unwrap();
            dummy_slot += 1;
        }
        assert!(matches!(
            ipc.receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 1),
            ),
            Ok(ReceiveResult::Delivered {
                reply: RawHandle::INVALID,
                ..
            })
        ));
    }

    #[test]
    fn audit_pressure_rejects_send_before_queue_or_handle_effects() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, _, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let send_handle =
            issue_send_handle(&mut endpoints, &mut waits, &mut caller_table, endpoint);
        let occupied = caller_table.occupied();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);

        for sequence in 1..=6 {
            ipc.send(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, send_handle, sequence),
                Deadline::new(sequence, 1),
            )
            .unwrap();
            assert!(matches!(
                ipc.receive(
                    &mut provider_table,
                    &mut objects,
                    provider_endpoint,
                    provider,
                    Deadline::new(sequence + 10, 1),
                    RevocationStamp::new(40, sequence),
                ),
                Ok(ReceiveResult::Delivered {
                    reply: RawHandle::INVALID,
                    ..
                })
            ));
        }
        assert_eq!(caller_table.occupied(), occupied);
        assert_eq!(
            ipc.send(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, send_handle, 7),
                Deadline::new(20, 1),
            ),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(caller_table.occupied(), occupied);
        drop(ipc);
        assert_eq!(
            EndpointAuthority::new(&mut endpoints, &mut waits).queue_len(endpoint),
            Ok(0)
        );
        let mut audit = InvocationAuthority::new(&mut invocations, &mut waits);
        for sequence in 1..=6 {
            assert_eq!(
                audit
                    .take_terminal_audit()
                    .unwrap()
                    .context
                    .audit_trace
                    .sequence,
                sequence
            );
        }
        assert_eq!(audit.take_terminal_audit(), Err(KernelStatus::WouldBlock));
        drop(audit);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        ipc.send(
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &Policy,
            &life,
            invoke_request(caller, send_handle, 7),
            Deadline::new(20, 1),
        )
        .unwrap();
        assert!(matches!(
            ipc.receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(30, 1),
                RevocationStamp::new(40, 7),
            ),
            Ok(ReceiveResult::Delivered {
                reply: RawHandle::INVALID,
                ..
            })
        ));
        assert_eq!(caller_table.occupied(), occupied);
        drop(ipc);
        assert_eq!(
            InvocationAuthority::new(&mut invocations, &mut waits)
                .take_terminal_audit()
                .unwrap()
                .context
                .audit_trace
                .sequence,
            7
        );
    }

    #[test]
    fn receive_delivers_send_then_invoke_from_the_same_queue() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let send_handle =
            issue_send_handle(&mut endpoints, &mut waits, &mut caller_table, endpoint);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let sent = ipc
            .send(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, send_handle, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 2),
                Deadline::new(1, 1),
            )
            .unwrap();
        let first = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered {
            reply: send_reply,
            call: send_call,
            ..
        } = first
        else {
            panic!("queued send must be delivered first")
        };
        assert_eq!(send_reply, RawHandle::INVALID);
        assert_eq!(send_call, sent.call);
        let second = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(3, 1),
                RevocationStamp::new(40, 2),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, call, .. } = second else {
            panic!("queued invoke must follow the send")
        };
        assert_ne!(reply, RawHandle::INVALID);
        assert_eq!(call, started.call);
        ipc.reply(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            reply,
            ReplyRequest {
                provider,
                now: Deadline::new(4, 1),
                provider_status: 0,
                inline: [0; 2],
                descriptor: RawHandle::INVALID,
                attachment_count: 0,
            },
        )
        .unwrap();
        caller_table.close(started.invocation, &mut ipc).unwrap();
    }

    #[test]
    fn receive_atomically_expires_zero_attachment_queue_head() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let provider = start_live(&mut life, 31);
        let (endpoint, _, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let send_handle =
            issue_send_handle(&mut endpoints, &mut waits, &mut caller_table, endpoint);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let guessed = object(HandleType::Process, 9);
        assert_eq!(
            ipc.send(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(guessed, send_handle, 1),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::InvalidHandle)
        );

        let caller = start_live(&mut life, 30);
        ipc.send(
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &Policy,
            &life,
            invoke_request(caller, send_handle, 2),
            Deadline::new(1, 1),
        )
        .unwrap();
        assert!(matches!(
            ipc.receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(100, 1),
                RevocationStamp::new(40, 2),
            ),
            Ok(ReceiveResult::WouldBlock { .. })
        ));
        drop(ipc);
        assert_eq!(
            EndpointAuthority::new(&mut endpoints, &mut waits).queue_len(endpoint),
            Ok(0)
        );
        let audit = InvocationAuthority::new(&mut invocations, &mut waits)
            .take_terminal_audit()
            .unwrap();
        assert_eq!(audit.received_at, None);
        assert_eq!(audit.terminal_at, Deadline::new(100, 1));
        assert_eq!(audit.outcome.transport, KernelStatus::DeadlineExceeded);
    }

    #[cfg(feature = "c4-memory-import")]
    fn ordinary_source_move_direct_output_case(case: u8) {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        // Only the separate final-sample case needs the original Own Reply guard fixture.
        // The actual assembler SourceMove seam and its abort cases have no guard.
        let query_endpoints = if case == 2 {
            let (_, invoke, receive) = setup_endpoint(&mut endpoints, &mut waits,
                &mut provider_table, &mut caller_table, caller, &life);
            Some((invoke, receive))
        } else { None };
        let mut authority = EndpointAuthority::new(&mut endpoints, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        let rev = authority.current_revocation(endpoint).unwrap();
        let mut publication = publication_for(life.sealed_caller(provider).unwrap().package_instance.raw());
        publication.interface_revision = shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION;
        publication.interface_id = shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_ID;
        authority.publish_fixture(endpoint, provider, publication).unwrap();
        let provider_endpoint = provider_table.issue(endpoint,
            grant(ENDPOINT_RECEIVE, Deadline::new(200, 1), rev)).unwrap();
        authority.retain(endpoint).unwrap();
        let caller_endpoint = caller_table.issue(endpoint,
            grant(ENDPOINT_INVOKE, Deadline::new(200, 1), rev)).unwrap();
        let readiness = authority.resolve_wait_source(endpoint,
            Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
            ENDPOINT_REQUEST_AVAILABLE).unwrap();
        drop(authority);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let guard = if let Some((invoke, receive)) = query_endpoints {
            // This generic invocation creates only the real enclosing query/Reply. The tested
            // SourceMove below always enters the NoBulk direct-output prepare API itself.
            ipc.invoke_start(&mut provider_table, &mut caller_table, &mut NoExternalObjects,
                &Policy, &life, invoke_request(provider, invoke, 1), Deadline::new(1, 1)).unwrap();
            let ReceiveResult::Delivered { reply, .. } = ipc.receive(&mut caller_table,
                &mut NoExternalObjects, receive, caller, Deadline::new(2, 1),
                RevocationStamp::new(40, 1)).unwrap() else { panic!("real Own query Reply") };
            Some(reply)
        } else { None };
        // Same finite Source birth/content/HS seam as the original bounded Receive test.
        // Source, immutable Buffers, table reservations, rollback, FIFO and Receive are real.
        let mut objects = crate::objects::ObjectAuthority::<2, 480>::new();
        let (source_id, source) = crate::objects::sealed_source_reply_fixture(&mut objects, &mut caller_table);
        let observed = objects.source_observation(source_id).unwrap();
        let expected = *caller_table.resolve(source, HandleType::Source, Rights::NONE).unwrap();
        let control_object = objects.mint_buffer(&[0x52; shared::memory_service::MM_ORDINARY_HEADER_BYTES]).unwrap();
        let control = caller_table.issue(control_object, GrantCeiling::new(
            GrantBounds::new(crate::capability::BUFFER_READ, Deadline::new(100, 1), 0, 0),
            objects.current_revocation(control_object).unwrap())).unwrap();
        let ordinary = shared::memory_service::MmOrdinaryRequest::Begin {
            request: shared::memory_service::MmSystemMemoryRequestId::new(71).unwrap(), launch: 81,
            phase: shared::memory_service::MmOrdinaryPhase::SourceMove, offset: 0, length: 0,
            control, input: None, source: Some(source),
        };
        let (wire, len) = ordinary.encode_descriptor(AbsoluteDeadline::new(90, 1), guard).unwrap();
        let mut wire = wire[..len].to_vec();
        let first = InvocationDescriptorHeader::BYTE_LEN + 3 * 8;
        let second = first + HandleAttachment::BYTE_LEN;
        let mut count = 2;
        let expected_error = match case {
            0..=2 => None,
            3 => { // A chunk cannot use this NoBulk SourceMove seam.
                wire[InvocationDescriptorHeader::BYTE_LEN..InvocationDescriptorHeader::BYTE_LEN + 8]
                    .copy_from_slice(&(shared::memory_service::MmOrdinaryPhase::RecordChunk as u64).to_le_bytes());
                Some(KernelStatus::UnsupportedOperation)
            }
            4 => {
                let header_borrow = wire[first..second].to_vec();
                let source_move = wire[second..].to_vec();
                wire[first..second].copy_from_slice(&source_move);
                wire[second..].copy_from_slice(&header_borrow);
                Some(KernelStatus::InvalidDescriptor)
            }
            5 | 6 => {
                let mut moved = HandleAttachment::from_le_bytes(wire[second..].try_into().unwrap());
                if case == 5 { moved.handle = control; } else { moved.operation_budget_ceiling = 1; }
                wire[second..].copy_from_slice(&moved.to_le_bytes());
                Some(KernelStatus::InvalidDescriptor)
            }
            7 => { count = 1; Some(KernelStatus::InvalidDescriptor) }
            8 => {
                let mut header = InvocationDescriptorHeader::from_le_bytes(wire[..InvocationDescriptorHeader::BYTE_LEN].try_into().unwrap());
                header.attachment_count = 1;
                header.total_bytes = second as u32;
                wire.truncate(second);
                wire[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
                count = 1;
                Some(KernelStatus::UnsupportedOperation)
            }
            9 => {
                // Distinct raw handles keep this a count-policy rejection rather than
                // an earlier duplicate-handle descriptor rejection; no extra Buffer slot.
                objects.retain(control_object).unwrap();
                let extra_control = caller_table.issue(control_object, GrantCeiling::new(
                    GrantBounds::new(crate::capability::BUFFER_READ, Deadline::new(100, 1), 0, 0),
                    objects.current_revocation(control_object).unwrap())).unwrap();
                let mut extra = HandleAttachment::from_le_bytes(wire[first..second].try_into().unwrap());
                extra.handle = extra_control;
                wire.extend_from_slice(&extra.to_le_bytes());
                let mut header = InvocationDescriptorHeader::from_le_bytes(wire[..InvocationDescriptorHeader::BYTE_LEN].try_into().unwrap());
                header.attachment_count = 3;
                header.total_bytes = wire.len() as u32;
                wire[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
                count = 3;
                Some(KernelStatus::UnsupportedOperation)
            }
            _ => unreachable!(),
        };
        let descriptor_object = objects.mint_buffer(&wire).unwrap();
        let descriptor = caller_table.issue(descriptor_object, grant(crate::capability::BUFFER_READ,
            Deadline::new(100, 1), objects.current_revocation(descriptor_object).unwrap())).unwrap();
        let mut live = request();
        live.expected_interface_revision = shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION;
        live.operation = ordinary.operation();
        live.inline_count = 2;
        live.inline = ordinary.inline_words();
        live.attachment_count = count;
        let input = InvokeStartRequest { caller, endpoint: caller_endpoint, request: live, descriptor,
            deadline: Deadline::new(90, 1), invocation_revocation: RevocationStamp::new(41, 1) };
        let caller_before = caller_table.snapshot_id();
        let provider_before = provider_table.snapshot_id();
        let pending_before = (caller_table.pending(), provider_table.pending());
        let ready_before = ipc.wait_core().source_snapshot(readiness).unwrap();
        let audit_before = InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).audit_occupancy();
        let mut output = MaybeUninit::uninit();
        let mut audit_failure = None;
        let result = unsafe { ipc.prepare_invoke_start_into(&mut caller_table,
            &mut InvocationPeerTable::Distinct(&mut provider_table), &mut objects,
            &OrdinaryAttachmentPolicy, &life, input, Deadline::new(4, 1),
            &mut audit_failure, output.as_mut_ptr()) };
        assert_eq!(audit_failure, None);
        if let Some(error) = expected_error {
            assert_eq!(result, Err(error), "direct NoBulk malformed case {case}");
        } else {
            result.unwrap();
            let mut prepared = unsafe { output.assume_init() };
            let invocation = prepared.invocation();
            assert_eq!(prepared.caller_ref().bulk_terminal_disposition(), BulkTerminalDisposition::NoBulk);
            assert_eq!(prepared.caller_ref().has_own_guard(), case == 2);
            assert_eq!(objects.source_observation(source_id).unwrap(), observed);
            assert_eq!(caller_table.resolve(source, HandleType::Source, Rights::NONE), Err(KernelStatus::OperationDenied));
            assert_eq!(EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint), Ok(0));
            assert_eq!(ipc.wait_core().source_snapshot(readiness), Ok(ready_before));
            ipc.revalidate_prepared_invoke_start(&caller_table,
                &InvocationPeerTable::Distinct(&mut provider_table), &prepared).unwrap();
            if case == 2 {
                ipc.revalidate_prepared_query_admission_at(&caller_table,
                    &InvocationPeerTable::Distinct(&mut provider_table), &mut prepared,
                    Deadline::new(5, 1)).unwrap();
                let sampled = prepared.caller.now;
                assert_eq!(ipc.revalidate_prepared_query_admission_at(&caller_table,
                    &InvocationPeerTable::Distinct(&mut provider_table), &mut prepared,
                    Deadline::new(90, 1)), Err(KernelStatus::DeadlineExceeded));
                assert_eq!(prepared.caller.now, sampled, "failed fresh sample cannot advance the token");
            }
            if case == 0 {
                // No guard: this is exactly the current ordinary assembler caller seam.
                let mut started = MaybeUninit::uninit();
                unsafe { ipc.commit_prepared_invoke_start_in_place(&mut caller_table,
                    &mut InvocationPeerTable::Distinct(&mut provider_table), &mut prepared,
                    started.as_mut_ptr()) };
                let started = unsafe { started.assume_init() };
                assert_eq!(EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint), Ok(1));
                assert!(caller_table.resolve(source, HandleType::Source, Rights::NONE).is_err());
                let receive = ipc.prepare_bounded_receive::<_, 8, 4, 6>(&provider_table, &objects,
                    provider_endpoint, provider, Deadline::new(6, 1), RevocationStamp::new(42, 1)).unwrap();
                ipc.revalidate_bounded_receive(&provider_table, &objects, &receive).unwrap();
                let envelope = shared::kernel_abi::ReceivedInvocationEnvelope::decode(receive.encoded_envelope().unwrap()).unwrap();
                assert_eq!(envelope.descriptor_words[..3], [6, 0, 0]);
                assert_eq!(envelope.inline_words, [71, 81]);
                let ReceiveResult::Delivered { reply, call, attachment_count, attachments, .. } =
                    ipc.commit_bounded_receive(&mut provider_table, &mut objects, receive)
                    else { panic!("direct-output SourceMove must deliver") };
                assert_eq!(call, started.call);
                assert_eq!(attachment_count, 2);
                assert!(provider_table.resolve(attachments[0], HandleType::Buffer, crate::capability::BUFFER_READ).unwrap().is_borrowed());
                assert_eq!(*provider_table.resolve(attachments[1], HandleType::Source, Rights::NONE).unwrap(), expected);
                ipc.reply(&mut provider_table, &mut caller_table, &mut objects, reply, ReplyRequest {
                    provider, now: Deadline::new(7, 1), provider_status: 0, inline: [0; 2],
                    descriptor: RawHandle::INVALID, attachment_count: 0 }).unwrap();
                assert!(provider_table.resolve(attachments[0], HandleType::Buffer, Rights::NONE).is_err());
                assert_eq!(*provider_table.resolve(attachments[1], HandleType::Source, Rights::NONE).unwrap(), expected);
                assert_eq!(objects.source_observation(source_id).unwrap(), observed);
                ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation).unwrap();
                provider_table.close(attachments[1], &mut objects).unwrap();
                assert_eq!(objects.next_source_closure(), None);
                let keeper = objects.source_creation(source_id).unwrap().keeper;
                objects.close_source_keeper(keeper);
                assert_eq!(objects.next_source_closure(), Some(source_id));
                return;
            }
            unsafe { ipc.abort_invoke_start_in_place(&mut caller_table,
                &mut InvocationPeerTable::Distinct(&mut provider_table), &mut objects, &mut prepared) };
            assert_eq!(InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).is_pending(invocation), Err(KernelStatus::StaleHandle));
        }
        // A refused or aborted Start leaves the original exact raw Source/generation intact,
        // no reserved handles, no FIFO/readiness publication and no extra live audit entry.
        assert_eq!(*caller_table.resolve(source, HandleType::Source, Rights::NONE).unwrap(), expected);
        assert_eq!(caller_table.snapshot_id(), caller_before);
        assert_eq!(provider_table.snapshot_id(), provider_before);
        assert_eq!((caller_table.pending(), provider_table.pending()), pending_before);
        assert_eq!(objects.source_observation(source_id).unwrap(), observed);
        assert_eq!(EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint), Ok(0));
        assert_eq!(ipc.wait_core().source_snapshot(readiness), Ok(ready_before));
        assert_eq!(InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).audit_occupancy(), audit_before);
        assert_eq!(objects.next_source_closure(), None);
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn ordinary_source_move_direct_output_commits_no_guard_start_and_bounded_receive() {
        ordinary_source_move_direct_output_case(0);
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn ordinary_source_move_direct_output_abort_and_fresh_deadline_restore_exact_source() {
        ordinary_source_move_direct_output_case(1);
        ordinary_source_move_direct_output_case(2);
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn ordinary_source_move_direct_output_rejects_wrong_phase_order_kind_grant_and_counts() {
        for case in 3..=9 { ordinary_source_move_direct_output_case(case); }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn ordinary_source_move_bounded_receive_preserves_real_source_custody_and_control_borrow() {
        for case in 0..3 {
            let mut endpoints = BoundedEndpoints::new();
            let mut waits = BoundedCore::new();
            let mut invocations = BoundedInvocations::with_audit_capacity_for_test(64, &mut waits);
            let mut replies = BoundedReplies::new();
            let mut caller_table = Table::new();
            let mut provider_table = Table::new();
            let mut life = Life::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live(&mut life, 30);
            let provider = start_live(&mut life, 31);
            let mut authority = EndpointAuthority::new(&mut endpoints, &mut waits);
            let endpoint = authority.create_unpublished(provider, 4).unwrap();
            let rev = authority.current_revocation(endpoint).unwrap();
            let mut publication =
                publication_for(life.sealed_caller(provider).unwrap().package_instance.raw());
            publication.interface_revision =
                shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION;
            publication.interface_id = shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_ID;
            authority
                .publish_fixture(endpoint, provider, publication)
                .unwrap();
            let provider_endpoint = provider_table
                .issue(
                    endpoint,
                    grant(ENDPOINT_RECEIVE, Deadline::new(200, 1), rev),
                )
                .unwrap();
            authority.retain(endpoint).unwrap();
            let caller_endpoint = caller_table
                .issue(endpoint, grant(ENDPOINT_INVOKE, Deadline::new(200, 1), rev))
                .unwrap();
            drop(authority);
            // Source birth/content/HS transport are original finite fixtures. The actual Source
            // owner, exact Move, immutable Buffer arena and complete IPC Receive are real owners.
            let mut objects = crate::objects::ObjectAuthority::<2, 480>::new();
            let (source_id, source) =
                crate::objects::sealed_source_reply_fixture(&mut objects, &mut caller_table);
            let observed = objects.source_observation(source_id).unwrap();
            let expected = *caller_table
                .resolve(source, HandleType::Source, Rights::NONE)
                .unwrap();
            let control_object = objects
                .mint_buffer(
                    &[0x52; shared::memory_service::MM_ORDINARY_HEADER_BYTES][..if case == 2 {
                        shared::memory_service::MM_ORDINARY_HEADER_BYTES - 1
                    } else {
                        shared::memory_service::MM_ORDINARY_HEADER_BYTES
                    }],
                )
                .unwrap();
            let control = caller_table
                .issue(
                    control_object,
                    GrantCeiling::new(
                        GrantBounds::new(crate::capability::BUFFER_READ, Deadline::new(100, 1), 0, 0),
                        objects.current_revocation(control_object).unwrap(),
                    ),
                )
                .unwrap();
            let ordinary = shared::memory_service::MmOrdinaryRequest::Begin {
                request: shared::memory_service::MmSystemMemoryRequestId::new(71).unwrap(),
                launch: 81,
                phase: shared::memory_service::MmOrdinaryPhase::SourceMove,
                offset: 0,
                length: 0,
                control,
                input: None,
                source: Some(source),
            };
            let (wire, len) = ordinary
                .encode_descriptor(shared::kernel_abi::AbsoluteDeadline::new(100, 1), None)
                .unwrap();
            let descriptor_object = objects.mint_buffer(&wire[..len]).unwrap();
            let descriptor = caller_table
                .issue(
                    descriptor_object,
                    grant(
                        crate::capability::BUFFER_READ,
                        Deadline::new(100, 1),
                        objects.current_revocation(descriptor_object).unwrap(),
                    ),
                )
                .unwrap();
            let mut live = request();
            live.expected_interface_revision =
                shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION;
            live.operation = ordinary.operation();
            live.inline_count = 2;
            live.inline = ordinary.inline_words();
            live.attachment_count = 2;
            let input = InvokeStartRequest {
                caller,
                endpoint: caller_endpoint,
                request: live,
                descriptor,
                deadline: Deadline::new(100, 1),
                invocation_revocation: RevocationStamp::new(40, 1),
            };
            let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let started = ipc
                .invoke_start(
                    &mut caller_table,
                    &mut provider_table,
                    &mut objects,
                    &OrdinaryAttachmentPolicy,
                    &life,
                    input,
                    Deadline::new(1, 1),
                )
                .unwrap();
            assert!(caller_table
                .resolve(source, HandleType::Source, Rights::NONE)
                .is_err());
            if case != 0 {
                let now = Deadline::new(if case == 1 { 100 } else { 2 }, 1);
                let before = provider_table.snapshot_id();
                let prepared = ipc
                    .prepare_bounded_receive::<_, 8, 4, 6>(
                        &provider_table,
                        &objects,
                        provider_endpoint,
                        provider,
                        now,
                        RevocationStamp::new(41, 1),
                    )
                    .unwrap();
                ipc.revalidate_bounded_receive(&provider_table, &objects, &prepared)
                    .unwrap();
                assert_eq!(provider_table.snapshot_id(), before);
                assert!(matches!(
                    ipc.commit_bounded_receive(&mut provider_table, &mut objects, prepared),
                    ReceiveResult::WouldBlock { .. }
                ));
                assert_eq!(provider_table.pending(), 0);
                let transport = if case == 1 {
                    KernelStatus::DeadlineExceeded
                } else {
                    KernelStatus::InvalidDescriptor
                };
                assert_eq!(
                    ipc.invocation_result(&caller_table, started.invocation)
                        .unwrap()
                        .transport,
                    transport
                );
                assert_eq!(objects.source_observation(source_id).unwrap(), observed);
                let keeper = objects.source_creation(source_id).unwrap().keeper;
                objects.close_source_keeper(keeper);
                assert_eq!(objects.next_source_closure(), Some(source_id));
                ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation)
                    .unwrap();
                continue;
            }
            let before = provider_table.snapshot_id();
            let prepared = ipc
                .prepare_bounded_receive::<_, 8, 4, 6>(
                    &provider_table,
                    &objects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(41, 1),
                )
                .unwrap();
            ipc.revalidate_bounded_receive(&provider_table, &objects, &prepared)
                .unwrap();
            assert_eq!(provider_table.snapshot_id(), before);
            assert_eq!(objects.source_observation(source_id).unwrap(), observed);
            ipc.abort_bounded_receive(prepared);
            let prepared = ipc
                .prepare_bounded_receive::<_, 8, 4, 6>(
                    &provider_table,
                    &objects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(41, 1),
                )
                .unwrap();
            let ReceiveResult::Delivered {
                reply,
                attachment_count,
                attachments,
                ..
            } = ipc.commit_bounded_receive(&mut provider_table, &mut objects, prepared)
            else {
                panic!("actual SourceMove Receive");
            };
            assert_eq!(attachment_count, 2);
            assert!(provider_table
                .resolve(
                    attachments[0],
                    HandleType::Buffer,
                    crate::capability::BUFFER_READ
                )
                .unwrap()
                .is_borrowed());
            assert_eq!(
                *provider_table
                    .resolve(attachments[1], HandleType::Source, Rights::NONE)
                    .unwrap(),
                expected
            );
            ipc.reply(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(3, 1),
                    provider_status: 0,
                    inline: [0, 0],
                    descriptor: RawHandle::INVALID,
                    attachment_count: 0,
                },
            )
            .unwrap();
            assert!(provider_table
                .resolve(attachments[0], HandleType::Buffer, Rights::NONE)
                .is_err());
            assert_eq!(
                *provider_table
                    .resolve(attachments[1], HandleType::Source, Rights::NONE)
                    .unwrap(),
                expected
            );
            assert_eq!(objects.source_observation(source_id).unwrap(), observed);
            ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation)
                .unwrap();
            provider_table.close(attachments[1], &mut objects).unwrap();
            assert_eq!(objects.next_source_closure(), None);
            let keeper = objects.source_creation(source_id).unwrap().keeper;
            objects.close_source_keeper(keeper);
            assert_eq!(objects.next_source_closure(), Some(source_id));
        }
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn ordinary_environment_view_bounded_receive_preserves_two_original_borrows_in_order() {
        use shared::environment_service::{VIEW_INTERFACE, VIEW_READ};
        use shared::kernel_abi::AbsoluteDeadline;
        use shared::memory_service::{MmOrdinaryPhase, MmOrdinaryRequest, MM_ORDINARY_HEADER_BYTES};

        let mut endpoints = EndpointArena::<2, 4>::new();
        let mut waits = BoundedCore::new();
        let mut invocations = BoundedInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = BoundedReplies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let mut authority = EndpointAuthority::new(&mut endpoints, &mut waits);
        let endpoint = authority.create_unpublished(provider, 4).unwrap();
        let endpoint_revocation = authority.current_revocation(endpoint).unwrap();
        let mut publication =
            publication_for(life.sealed_caller(provider).unwrap().package_instance.raw());
        publication.interface_revision =
            shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION;
        publication.interface_id = shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_ID;
        authority.publish_fixture(endpoint, provider, publication).unwrap();
        let environment_view = authority
            .mint_service_reference(endpoint, provider, 12, VIEW_INTERFACE, [17; 10])
            .unwrap();
        let environment_handle = caller_table
            .issue(
                environment_view,
                GrantCeiling::new(
                    GrantBounds::new(
                        Rights::from_bits(VIEW_READ),
                        Deadline::new(100, 1),
                        1,
                        0,
                    ),
                    authority.current_revocation(environment_view).unwrap(),
                ),
            )
            .unwrap();
        let provider_endpoint = provider_table
            .issue(
                endpoint,
                grant(ENDPOINT_RECEIVE, Deadline::new(200, 1), endpoint_revocation),
            )
            .unwrap();
        authority.retain(endpoint).unwrap();
        let caller_endpoint = caller_table
            .issue(
                endpoint,
                grant(ENDPOINT_INVOKE, Deadline::new(200, 1), endpoint_revocation),
            )
            .unwrap();
        drop(authority);

        let mut objects = crate::objects::ObjectAuthority::<2, 480>::new();
        let control_object = objects.mint_buffer(&[0x52; MM_ORDINARY_HEADER_BYTES]).unwrap();
        let control = caller_table
            .issue(
                control_object,
                GrantCeiling::new(
                    GrantBounds::new(
                        crate::capability::BUFFER_READ,
                        Deadline::new(100, 1),
                        0,
                        0,
                    ),
                    objects.current_revocation(control_object).unwrap(),
                ),
            )
            .unwrap();
        let ordinary = MmOrdinaryRequest::Begin {
            request: shared::memory_service::MmSystemMemoryRequestId::new(71).unwrap(),
            launch: 81,
            phase: MmOrdinaryPhase::EnvironmentView,
            offset: 0,
            length: 0,
            control,
            input: Some(environment_handle),
            source: None,
        };
        let (wire, len) = ordinary
            .encode_descriptor(AbsoluteDeadline::new(100, 1), None)
            .unwrap();
        let descriptor_object = objects.mint_buffer(&wire[..len]).unwrap();
        let descriptor = caller_table
            .issue(
                descriptor_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(100, 1),
                    objects.current_revocation(descriptor_object).unwrap(),
                ),
            )
            .unwrap();
        let mut live = request();
        live.expected_interface_revision =
            shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION;
        live.operation = ordinary.operation();
        live.inline_count = 2;
        live.inline = ordinary.inline_words();
        live.attachment_count = 2;
        let input = InvokeStartRequest {
            caller,
            endpoint: caller_endpoint,
            request: live,
            descriptor,
            deadline: Deadline::new(100, 1),
            invocation_revocation: RevocationStamp::new(40, 1),
        };
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &OrdinaryAttachmentPolicy,
                &life,
                input,
                Deadline::new(1, 1),
            )
            .unwrap();
        caller_table.close(descriptor, &mut objects).unwrap();
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(1),
            "InvokeStart must publish before the bounded Receive probe"
        );

        let prepared = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(41, 1),
            )
            .unwrap_or_else(|status| {
                panic!("published EnvironmentView was rejected during bounded Receive preflight: {status:?}")
            });
        ipc.revalidate_bounded_receive(&provider_table, &objects, &prepared)
            .unwrap();
        let envelope = shared::kernel_abi::ReceivedInvocationEnvelope::decode(
            prepared.encoded_envelope().unwrap(),
        )
        .unwrap();
        assert_eq!(envelope.inline_words, [71, 81]);
        assert_eq!(envelope.descriptor_words[..3], [9, 0, 0]);
        assert_eq!(envelope.attachment_count, 2);
        let ReceiveResult::Delivered {
            reply,
            attachment_count,
            attachments,
            ..
        } = ipc.commit_bounded_receive(&mut provider_table, &mut objects, prepared)
        else {
            let transport = ipc
                .invocation_result(&caller_table, started.invocation)
                .unwrap()
                .transport;
            panic!("published EnvironmentView was refused by Receive: {transport:?}");
        };
        assert_eq!(attachment_count, 2);
        let control_borrow = provider_table
            .resolve(
                attachments[0],
                HandleType::Buffer,
                crate::capability::BUFFER_READ,
            )
            .unwrap();
        assert!(control_borrow.is_borrowed());
        assert_eq!(control_borrow.object, control_object);
        let environment_borrow = provider_table
            .resolve(
                attachments[1],
                HandleType::ServiceReference,
                Rights::from_bits(VIEW_READ),
            )
            .unwrap();
        assert!(environment_borrow.is_borrowed());
        assert_eq!(environment_borrow.object, environment_view);

        ipc.reply(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            reply,
            ReplyRequest {
                provider,
                now: Deadline::new(3, 1),
                provider_status: 0,
                inline: [0, 0],
                descriptor: RawHandle::INVALID,
                attachment_count: 0,
            },
        )
        .unwrap();
        assert!(provider_table
            .resolve(attachments[0], HandleType::Buffer, Rights::NONE)
            .is_err());
        assert!(provider_table
            .resolve(attachments[1], HandleType::ServiceReference, Rights::NONE)
            .is_err());
        ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation)
            .unwrap();

        // A second original request holds the same two Borrows in a prepared Receive. Revoking
        // its ServiceReference between prepare and revalidate must reject delivery without
        // publishing either Borrow into the provider table.
        let revoked_ordinary = MmOrdinaryRequest::Begin {
            request: shared::memory_service::MmSystemMemoryRequestId::new(72).unwrap(),
            launch: 82,
            phase: MmOrdinaryPhase::EnvironmentView,
            offset: 0,
            length: 0,
            control,
            input: Some(environment_handle),
            source: None,
        };
        let (revoked_wire, revoked_len) = revoked_ordinary
            .encode_descriptor(AbsoluteDeadline::new(100, 1), None)
            .unwrap();
        let revoked_descriptor_object = objects.mint_buffer(&revoked_wire[..revoked_len]).unwrap();
        let revoked_descriptor = caller_table
            .issue(
                revoked_descriptor_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(100, 1),
                    objects.current_revocation(revoked_descriptor_object).unwrap(),
                ),
            )
            .unwrap();
        let mut revoked_live = request();
        revoked_live.expected_interface_revision =
            shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION;
        revoked_live.operation = revoked_ordinary.operation();
        revoked_live.inline_count = 2;
        revoked_live.inline = revoked_ordinary.inline_words();
        revoked_live.attachment_count = 2;
        let revoked_started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &OrdinaryAttachmentPolicy,
                &life,
                InvokeStartRequest {
                    caller,
                    endpoint: caller_endpoint,
                    request: revoked_live,
                    descriptor: revoked_descriptor,
                    deadline: Deadline::new(100, 1),
                    invocation_revocation: RevocationStamp::new(42, 1),
                },
                Deadline::new(4, 1),
            )
            .unwrap();
        caller_table.close(revoked_descriptor, &mut objects).unwrap();
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(1),
            "the revoked-reference case must also reach Receive after Start publication"
        );
        let revoked_prepared = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(5, 1),
                RevocationStamp::new(43, 1),
            )
            .unwrap();
        let provider_snapshot = provider_table.snapshot_id();
        EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits)
            .revoke_service_reference(environment_view, provider)
            .unwrap();
        assert_eq!(provider_table.snapshot_id(), provider_snapshot);
        assert!(ipc
            .revalidate_bounded_receive(&provider_table, &objects, &revoked_prepared)
            .is_err());
        assert_eq!(provider_table.snapshot_id(), provider_snapshot);
        assert!(provider_table
            .unique_occupied_handle_for_object(control_object)
            .unwrap()
            .is_none());
        assert!(provider_table
            .unique_occupied_handle_for_object(environment_view)
            .unwrap()
            .is_none());
        ipc.abort_bounded_receive(revoked_prepared);
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(1),
            "failed revalidation must leave the original queued Invocation untouched"
        );
        ipc.cancel(&caller_table, &mut provider_table, &mut objects,
            revoked_started.invocation, Deadline::new(6, 1)).unwrap();
        assert_eq!(provider_table.pending(), 0);
        ipc.close_invocation_handle(
            &mut caller_table,
            &mut objects,
            revoked_started.invocation,
        )
        .unwrap();
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn ordinary_chunk_dual_borrow_bounded_receive_uses_real_buffer_journal_and_exact_order() {
        use crate::buffer::{BulkBufferBinding, BulkBufferMappingPublicationReceipt};
        use crate::lifecycle::{BootGenerationId, MappingPopulation, PageShareMode};
        use shared::kernel_abi::{BulkBufferProfileKey, VirtualLayoutReservationId};
        for case in 2..=7 {
            let phase = if case >= 6 { 2 } else { case };
            let mut endpoints = BoundedEndpoints::new();
            let mut waits = BoundedCore::new();
            let mut invocations = BoundedInvocations::with_audit_capacity_for_test(64, &mut waits);
            let mut replies = BoundedReplies::new();
            let mut caller_table = Table::new();
            let mut provider_table = Table::new();
            let mut life = Life::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live(&mut life, 30);
            let provider = start_live(&mut life, 31);
            let caller_start = life.start_fact(caller).unwrap();
            let provider_start = life.start_fact(provider).unwrap();
            let mut authority = EndpointAuthority::new(&mut endpoints, &mut waits);
            let endpoint = authority.create_unpublished(provider, 4).unwrap();
            let rev = authority.current_revocation(endpoint).unwrap();
            let mut publication =
                publication_for(life.sealed_caller(provider).unwrap().package_instance.raw());
            publication.interface_revision =
                shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION;
            publication.interface_id = shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_ID;
            if case == 7 {
                publication.interface_id = [0x4252524f, 1];
            }
            authority
                .publish_fixture(endpoint, provider, publication)
                .unwrap();
            let route = authority.route(endpoint).unwrap();
            let provider_endpoint = provider_table
                .issue(
                    endpoint,
                    grant(ENDPOINT_RECEIVE, Deadline::new(200, 1), rev),
                )
                .unwrap();
            authority.retain(endpoint).unwrap();
            let caller_endpoint = caller_table
                .issue(endpoint, grant(ENDPOINT_INVOKE, Deadline::new(200, 1), rev))
                .unwrap();
            drop(authority);
            let mut objects = crate::objects::ObjectAuthority::<3, 480>::new();
            let control_object = objects
                .mint_buffer(
                    &[0x52; shared::memory_service::MM_ORDINARY_HEADER_BYTES][..if case == 6 {
                        shared::memory_service::MM_ORDINARY_HEADER_BYTES - 1
                    } else {
                        shared::memory_service::MM_ORDINARY_HEADER_BYTES
                    }],
                )
                .unwrap();
            let control = caller_table
                .issue(
                    control_object,
                    GrantCeiling::new(
                        GrantBounds::new(crate::capability::BUFFER_READ, Deadline::new(100, 1), 0, 0),
                        objects.current_revocation(control_object).unwrap(),
                    ),
                )
                .unwrap();
            // Mapping/resident transport is a finite Host seam. The bulk arena journal and
            // original transfer/Receive owners below are actual, not a fake bulk lookup flag.
            let mapping = crate::lifecycle::testutil::fixture_layout(
                crate::lifecycle::LaunchOperationId::new(70).unwrap(),
                crate::lifecycle::AssemblyRevision::new(80).unwrap(),
            )
            .mappings[2]
                .unwrap();
            let mut provider_mapping = mapping;
            provider_mapping.id = crate::lifecycle::MappingId::new(0x900).unwrap();
            provider_mapping.generation = 3;
            provider_mapping.base = 0x5000_0000;
            provider_mapping.write = false;
            provider_mapping.alignment = crate::vm::PAGE_SIZE;
            provider_mapping.guard_low_size = 0;
            provider_mapping.guard_high_size = 0;
            provider_mapping.population = MappingPopulation::CustodyLatent;
            let reservation = VirtualLayoutReservationId::new(0, 1).unwrap();
            let binding = BulkBufferBinding::from_mm_authority(
                BootGenerationId::new(1).unwrap(),
                19,
                BulkBufferProfileKey::new(3).unwrap(),
                Deadline::new(100, 1),
                caller,
                caller_start.address_space,
                mapping,
                0,
                mapping.size,
                endpoint,
                route.endpoint_epoch,
                publication,
                provider,
                provider_start.address_space,
                reservation,
                provider_mapping,
                PageShareMode::ReadBorrowed,
            )
            .unwrap();
            let prepared = objects.reserve_bulk_buffer(reservation).unwrap();
            let bulk_object = objects.commit_bulk_buffer(prepared, binding);
            let bulk = caller_table
                .issue(
                    bulk_object,
                    GrantCeiling::new(
                        GrantBounds::new(crate::capability::BUFFER_READ, Deadline::new(100, 1), 1, 0),
                        objects.current_revocation(bulk_object).unwrap(),
                    ),
                )
                .unwrap();
            let ordinary = shared::memory_service::MmOrdinaryRequest::Begin {
                request: shared::memory_service::MmSystemMemoryRequestId::new(71).unwrap(),
                launch: 81,
                phase: shared::memory_service::MmOrdinaryPhase::from_raw(phase).unwrap(),
                offset: 3,
                length: 4,
                control,
                input: Some(bulk),
                source: None,
            };
            let (wire, len) = ordinary
                .encode_descriptor(shared::kernel_abi::AbsoluteDeadline::new(100, 1), None)
                .unwrap();
            let descriptor_object = objects.mint_buffer(&wire[..len]).unwrap();
            let descriptor = caller_table
                .issue(
                    descriptor_object,
                    grant(
                        crate::capability::BUFFER_READ,
                        Deadline::new(100, 1),
                        objects.current_revocation(descriptor_object).unwrap(),
                    ),
                )
                .unwrap();
            let mut live = request();
            live.expected_interface_revision =
                shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION;
            live.operation = ordinary.operation();
            live.inline_count = 2;
            live.inline = ordinary.inline_words();
            live.attachment_count = 2;
            let input = InvokeStartRequest {
                caller,
                endpoint: caller_endpoint,
                request: live,
                descriptor,
                deadline: Deadline::new(100, 1),
                invocation_revocation: RevocationStamp::new(40, 1),
            };
            let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let mut prepared = MaybeUninit::uninit();
            unsafe {
                ipc.prepare_invoke_start_bulk_into(
                    &mut caller_table,
                    &mut InvocationPeerTable::Distinct(&mut provider_table),
                    &mut objects,
                    &OrdinaryAttachmentPolicy,
                    &life,
                    input,
                    Deadline::new(1, 1),
                    &mut None,
                    prepared.as_mut_ptr(),
                )
                .unwrap();
            }
            let mut prepared = unsafe { prepared.assume_init() };
            let invocation = prepared.caller_ref().invocation();
            let custody = objects
                .prepare_bulk_buffer_custody(
                    bulk_object,
                    caller,
                    caller_start.address_space,
                    invocation,
                    endpoint,
                    route.endpoint_epoch,
                    publication,
                    provider,
                    provider_start.address_space,
                    BulkTerminalDisposition::ReturnOnAnyTerminal,
                    Deadline::new(100, 1),
                    Deadline::new(1, 1),
                )
                .unwrap();
            objects
                .preflight_bulk_buffer_publication(&custody, Deadline::new(1, 1))
                .unwrap();
            let receipt = BulkBufferMappingPublicationReceipt::from_lifecycle_mapping_closure(
                &custody, 1, [0x6b; 32],
            );
            objects.commit_bulk_buffer_publication(custody, receipt);
            let mut output = MaybeUninit::uninit();
            unsafe {
                ipc.commit_prepared_bulk_invoke_start_in_place(
                    &mut caller_table,
                    &mut InvocationPeerTable::Distinct(&mut provider_table),
                    &mut prepared,
                    output.as_mut_ptr(),
                );
            }
            let started = unsafe { output.assume_init() };
            assert_eq!(
                objects.bulk_buffer_for_invocation(invocation),
                Ok(Some(bulk_object))
            );
            if case == 7 {
                let before = provider_table.snapshot_id();
                assert!(matches!(
                    ipc.prepare_bounded_receive::<_, 8, 4, 6>(
                        &provider_table,
                        &objects,
                        provider_endpoint,
                        provider,
                        Deadline::new(2, 1),
                        RevocationStamp::new(41, 1)
                    ),
                    Err(KernelStatus::UnsupportedOperation)
                ));
                assert_eq!(provider_table.snapshot_id(), before);
                assert_eq!(
                    EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
                    Ok(1)
                );
                assert_eq!(
                    objects.bulk_buffer_for_invocation(invocation),
                    Ok(Some(bulk_object))
                );
                continue;
            }
            if case == 6 {
                let before = provider_table.snapshot_id();
                let prepared = ipc
                    .prepare_bounded_receive::<_, 8, 4, 6>(
                        &provider_table,
                        &objects,
                        provider_endpoint,
                        provider,
                        Deadline::new(2, 1),
                        RevocationStamp::new(41, 1),
                    )
                    .unwrap();
                assert!(matches!(
                    prepared.outcome(),
                    PreparedBoundedReceiveOutcome::NeedsBulkTerminal {
                        status: KernelStatus::InvalidDescriptor,
                        ..
                    }
                ));
                ipc.revalidate_bounded_receive(&provider_table, &objects, &prepared)
                    .unwrap();
                ipc.abort_bounded_receive(prepared);
                assert_eq!(provider_table.snapshot_id(), before);
                assert_eq!(
                    objects.bulk_buffer_for_invocation(invocation),
                    Ok(Some(bulk_object))
                );
                assert_eq!(
                    EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
                    Ok(1)
                );
                continue;
            }
            let before = provider_table.snapshot_id();
            let prepared = ipc
                .prepare_bounded_receive::<_, 8, 4, 6>(
                    &provider_table,
                    &objects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(41, 1),
                )
                .unwrap();
            ipc.revalidate_bounded_receive(&provider_table, &objects, &prepared)
                .unwrap();
            assert_eq!(provider_table.snapshot_id(), before);
            ipc.abort_bounded_receive(prepared);
            let prepared = ipc
                .prepare_bounded_receive::<_, 8, 4, 6>(
                    &provider_table,
                    &objects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(41, 1),
                )
                .unwrap();
            let envelope = shared::kernel_abi::ReceivedInvocationEnvelope::decode(
                prepared.encoded_envelope().unwrap(),
            )
            .unwrap();
            assert!(shared::memory_service::MmOrdinaryRequest::decode(envelope).is_ok());
            let ReceiveResult::Delivered {
                attachment_count,
                attachments,
                ..
            } = ipc.commit_bounded_receive(&mut provider_table, &mut objects, prepared)
            else {
                panic!("actual dual Borrow Receive");
            };
            assert_eq!(attachment_count, 2);
            assert_eq!(attachments[..2], envelope.attachments[..2]);
            let header = *provider_table
                .resolve(
                    attachments[0],
                    HandleType::Buffer,
                    crate::capability::BUFFER_READ,
                )
                .unwrap();
            let bulk = *provider_table
                .resolve(
                    attachments[1],
                    HandleType::Buffer,
                    crate::capability::BUFFER_READ,
                )
                .unwrap();
            assert_eq!(header.object, control_object);
            assert_eq!(bulk.object, bulk_object);
            assert!(header.is_borrowed() && bulk.is_borrowed());
            assert_eq!(header.grant.bounds.operation_budget_ceiling, 0);
            assert_eq!(bulk.grant.bounds.operation_budget_ceiling, 1);
            assert!(
                crate::capability::borrowed_request_attachment(&provider_table, invocation).is_err()
            );
            assert_eq!(
                crate::capability::exact_borrowed_request_attachment(
                    &provider_table,
                    invocation,
                    bulk_object
                )
                .unwrap()
                .0,
                attachments[1]
            );
            assert!(caller_table
                .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
                .is_ok());
        }
    }

    #[test]
    fn bounded_receive_token_is_a_small_preview_not_a_wait_core_copy() {
        assert!(
            core::mem::size_of::<PreparedBoundedReceive<4, 6, 4>>() < 16 * 1024,
            "bounded Receive token must not embed a copied WaitCore"
        );
    }

    #[test]
    fn bounded_receive_bulk_delivery_prepare_and_abort_are_invisible_then_commit_attachment() {
        let mut endpoints = BoundedEndpoints::new();
        let mut waits = BoundedCore::new();
        let mut invocations = BoundedInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = BoundedReplies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, provider_endpoint) = setup_bounded_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let descriptor_object = object(HandleType::Buffer, 70);
        let bulk_object = object(HandleType::Buffer, 99);
        let descriptor = caller_table
            .issue(
                descriptor_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let bulk = caller_table
            .issue(
                bulk_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let records = [attachment(bulk, TransferMode::Borrow)];
        let mut objects = AttachmentObjects::new(descriptor_object, &[0xBEEF], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = bounded_bulk_invoke(
            &mut ipc,
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &life,
            caller,
            caller_endpoint,
            descriptor,
            100,
            1,
        );
        let invocation = caller_table
            .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        objects.bulk_invocation = Some(invocation);
        let mut fillers = std::vec::Vec::new();
        while let Ok(handle) = provider_table.issue(
            object(HandleType::Directory, 110 + fillers.len() as u32),
            grant(
                Rights::from_bits(1),
                Deadline::new(200, 1),
                RevocationStamp::new(60, 1),
            ),
        ) {
            fillers.push(handle);
        }
        let full_table = provider_table.snapshot_id();
        assert!(matches!(
            ipc.prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 1),
            ),
            Err(KernelStatus::HandleTableFull)
        ));
        assert_eq!(provider_table.snapshot_id(), full_table);
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(1)
        );
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).is_pending(invocation),
            Ok(true)
        );
        for handle in fillers {
            provider_table.close(handle, &mut objects).unwrap();
        }
        let table_before = provider_table.snapshot_id();

        let prepared = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        assert!(matches!(
            prepared.outcome(),
            PreparedBoundedReceiveOutcome::Delivered { invocation: found, .. } if found == invocation
        ));
        assert!(shared::kernel_abi::ReceivedInvocationEnvelope::decode(
            prepared.encoded_envelope().unwrap()
        )
        .is_ok());
        assert_eq!(provider_table.snapshot_id(), table_before);
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(1)
        );
        ipc.abort_bounded_receive(prepared);
        assert_eq!(provider_table.snapshot_id(), table_before);
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(1)
        );

        let prepared = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered {
            reply,
            attachment_count,
            attachments,
            ..
        } = ipc.commit_bounded_receive(&mut provider_table, &mut objects, prepared)
        else {
            panic!("bounded bulk Receive must deliver the reserved Buffer")
        };
        assert_eq!(attachment_count, 1);
        assert_eq!(
            provider_table
                .resolve(attachments[0], HandleType::Buffer, Rights::from_bits(1))
                .unwrap()
                .object,
            bulk_object
        );
        assert_ne!(reply, RawHandle::INVALID);
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(0)
        );
    }

    #[test]
    fn bounded_receive_bulk_terminal_classification_never_commits_the_fifo() {
        let mut endpoints = BoundedEndpoints::new();
        let mut waits = BoundedCore::new();
        let mut invocations = BoundedInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = BoundedReplies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, provider_endpoint) = setup_bounded_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let original_revocation = RevocationStamp::new(50, 1);
        let descriptor_object = object(HandleType::Buffer, 70);
        let bulk_object = object(HandleType::Buffer, 99);
        let descriptor = caller_table
            .issue(
                descriptor_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    original_revocation,
                ),
            )
            .unwrap();
        let bulk = caller_table
            .issue(
                bulk_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    original_revocation,
                ),
            )
            .unwrap();
        let records = [attachment(bulk, TransferMode::Borrow)];
        let mut objects = AttachmentObjects::new(descriptor_object, &[0xBEEF], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = bounded_bulk_invoke(
            &mut ipc,
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &life,
            caller,
            caller_endpoint,
            descriptor,
            100,
            1,
        );
        let invocation = caller_table
            .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        objects.bulk_invocation = Some(invocation);

        objects.revocation = RevocationStamp::new(50, 2);
        let transport = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        assert!(matches!(
            transport.outcome(),
            PreparedBoundedReceiveOutcome::NeedsBulkTerminal {
                invocation: found,
                cause: crate::invocation::InvocationTerminalCause::TransportFailure,
                ..
            } if found == invocation
        ));
        let direct_commit = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = ipc.commit_bounded_receive(&mut provider_table, &mut objects, transport);
        }));
        assert!(direct_commit.is_err());
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(1)
        );
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).is_pending(invocation),
            Ok(true)
        );

        objects.revocation = original_revocation;
        let deadline = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(101, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        assert!(matches!(
            deadline.outcome(),
            PreparedBoundedReceiveOutcome::NeedsBulkTerminal {
                invocation: found,
                cause: crate::invocation::InvocationTerminalCause::Deadline,
                status: KernelStatus::DeadlineExceeded,
            } if found == invocation
        ));
        ipc.abort_bounded_receive(deadline);
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(1)
        );
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).is_pending(invocation),
            Ok(true)
        );
    }

    #[test]
    fn bounded_receive_stops_before_bulk_terminal_then_cleans_completed_head_and_continues() {
        let mut endpoints = BoundedEndpoints::new();
        let mut waits = BoundedCore::new();
        let mut invocations = BoundedInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = BoundedReplies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, provider_endpoint) = setup_bounded_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let first = bounded_invoke(
            &mut ipc,
            &mut caller_table,
            &mut provider_table,
            &life,
            caller,
            caller_endpoint,
            4,
            1,
        );
        let descriptor_object = object(HandleType::Buffer, 70);
        let bulk_object = object(HandleType::Buffer, 99);
        let revocation = RevocationStamp::new(50, 1);
        let descriptor = caller_table
            .issue(
                descriptor_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let bulk = caller_table
            .issue(
                bulk_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let records = [attachment(bulk, TransferMode::Borrow)];
        let mut objects = AttachmentObjects::new(descriptor_object, &[0xBEEF], &records);
        let second = bounded_bulk_invoke(
            &mut ipc,
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &life,
            caller,
            caller_endpoint,
            descriptor,
            5,
            2,
        );
        let third = bounded_invoke(
            &mut ipc,
            &mut caller_table,
            &mut provider_table,
            &life,
            caller,
            caller_endpoint,
            100,
            3,
        );
        let first_object = caller_table
            .resolve(first.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let second_object = caller_table
            .resolve(second.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        objects.bulk_invocation = Some(second_object);

        let prefix = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(10, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        assert_eq!(prefix.outcome(), PreparedBoundedReceiveOutcome::WouldBlock);
        assert!(matches!(
            ipc.commit_bounded_receive(&mut provider_table, &mut objects, prefix),
            ReceiveResult::WouldBlock { .. }
        ));
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
                .result(first_object)
                .unwrap()
                .transport,
            KernelStatus::DeadlineExceeded
        );
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(2)
        );

        let terminal = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(10, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        assert!(matches!(
            terminal.outcome(),
            PreparedBoundedReceiveOutcome::NeedsBulkTerminal { invocation, .. }
                if invocation == second_object
        ));
        ipc.abort_bounded_receive(terminal);
        release_request_attachments(&mut provider_table, second_object, &mut objects).unwrap();
        objects.bulk_invocation = None;
        InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
            .expire_if_due(second_object, Deadline::new(10, 1))
            .unwrap();

        let prepared = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(10, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { call, .. } =
            ipc.commit_bounded_receive(&mut provider_table, &mut objects, prepared)
        else {
            panic!("completed bulk head must be removed before the next live FIFO entry")
        };
        assert_eq!(call, third.call);
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(0)
        );
    }

    #[test]
    fn bounded_receive_abort_then_commits_expired_completed_and_live_prefix_atomically() {
        let mut endpoints = BoundedEndpoints::new();
        let mut waits = BoundedCore::new();
        let mut invocations = BoundedInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = BoundedReplies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, provider_endpoint) = setup_bounded_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let endpoint_source = EndpointAuthority::new(&mut endpoints, &mut waits)
            .resolve_wait_source(
                endpoint,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                ENDPOINT_REQUEST_AVAILABLE,
            )
            .unwrap();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let first = bounded_invoke(
            &mut ipc,
            &mut caller_table,
            &mut provider_table,
            &life,
            caller,
            caller_endpoint,
            4,
            1,
        );
        let second = bounded_invoke(
            &mut ipc,
            &mut caller_table,
            &mut provider_table,
            &life,
            caller,
            caller_endpoint,
            5,
            2,
        );
        let third = bounded_invoke(
            &mut ipc,
            &mut caller_table,
            &mut provider_table,
            &life,
            caller,
            caller_endpoint,
            100,
            3,
        );
        let first_object = caller_table
            .resolve(first.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let second_object = caller_table
            .resolve(second.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let third_object = caller_table
            .resolve(third.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
            .expire_if_due(second_object, Deadline::new(10, 1))
            .unwrap();
        // A second producer shares this Endpoint source. FIFO prefix cleanup must retain it.
        ipc.waits
            .publish_readiness(endpoint_source, ENDPOINT_REQUEST_AVAILABLE | 2)
            .unwrap();
        let endpoint_before = ipc.wait_core().source_snapshot(endpoint_source).unwrap();
        let table_before = provider_table.snapshot_id();

        let prepared = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(10, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        assert_eq!(
            prepared.outcome(),
            PreparedBoundedReceiveOutcome::Delivered {
                invocation: third_object,
                envelope_bytes: prepared.encoded_envelope().unwrap().len(),
            }
        );
        assert!(shared::kernel_abi::ReceivedInvocationEnvelope::decode(
            prepared.encoded_envelope().unwrap()
        )
        .is_ok());
        assert!(prepared.wait_preview().wakes().as_slice().is_empty());
        assert_eq!(provider_table.snapshot_id(), table_before);
        assert_eq!(
            ipc.wait_core().source_snapshot(endpoint_source),
            Ok(endpoint_before)
        );
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).result(first_object),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
                .result(second_object)
                .unwrap()
                .transport,
            KernelStatus::DeadlineExceeded
        );
        ipc.abort_bounded_receive(prepared);
        assert_eq!(
            ipc.wait_core().source_snapshot(endpoint_source),
            Ok(endpoint_before)
        );
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(3)
        );

        let prepared = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(10, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, call, .. } =
            ipc.commit_bounded_receive(&mut provider_table, &mut objects, prepared)
        else {
            panic!("bounded Receive must deliver its first live Pending head")
        };
        assert_eq!(call, third.call);
        assert_ne!(reply, RawHandle::INVALID);
        assert_eq!(reply.decode().unwrap().kind, HandleType::Reply);
        assert_eq!(
            ipc.wait_core().source_snapshot(endpoint_source),
            Ok((endpoint_before.0 + 1, 2))
        );
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(0)
        );
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
                .result(first_object)
                .unwrap()
                .transport,
            KernelStatus::DeadlineExceeded
        );
        ipc.reply(
            &mut provider_table,
            &mut caller_table,
            &mut NoExternalObjects,
            reply,
            ReplyRequest {
                provider,
                now: Deadline::new(11, 1),
                provider_status: 0,
                inline: [0; 2],
                descriptor: RawHandle::INVALID,
                attachment_count: 0,
            },
        )
        .unwrap();
        let mut received_at = None;
        for _ in 0..3 {
            let audit = InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
                .take_terminal_audit()
                .unwrap();
            if audit.context.call == third.call {
                received_at = audit.received_at;
            }
        }
        assert_eq!(received_at, Some(Deadline::new(10, 1)));
    }

    #[test]
    fn bounded_receive_joint_batch_rejects_registering_then_wakes_wait_many_once_in_fifo_order() {
        let mut endpoints = BoundedEndpoints::new();
        let mut waits = BoundedCore::new();
        let mut invocations = BoundedInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = BoundedReplies::new();
        let waiting_thread = ThreadKey::new(0, 1).unwrap();
        let registering_thread = ThreadKey::new(1, 1).unwrap();
        let audit_thread = ThreadKey::new(2, 1).unwrap();
        waits.bind_thread(waiting_thread).unwrap();
        waits.bind_thread(registering_thread).unwrap();
        waits.bind_thread(audit_thread).unwrap();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, provider_endpoint) = setup_bounded_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let endpoint_source = EndpointAuthority::new(&mut endpoints, &mut waits)
            .resolve_wait_source(
                endpoint,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                ENDPOINT_REQUEST_AVAILABLE,
            )
            .unwrap();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let first = bounded_invoke(
            &mut ipc,
            &mut caller_table,
            &mut provider_table,
            &life,
            caller,
            caller_endpoint,
            4,
            1,
        );
        let second = bounded_invoke(
            &mut ipc,
            &mut caller_table,
            &mut provider_table,
            &life,
            caller,
            caller_endpoint,
            5,
            2,
        );
        let first_object = caller_table
            .resolve(first.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let second_object = caller_table
            .resolve(second.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let first_source = InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
            .resolve_wait_source(first_object, INVOCATION_WAIT, INVOCATION_TERMINAL)
            .unwrap();
        let second_source = InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
            .resolve_wait_source(second_object, INVOCATION_WAIT, INVOCATION_TERMINAL)
            .unwrap();
        let audit_probe = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(10, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        assert_eq!(audit_probe.terminal_count, 2);
        let audit_source = audit_probe.terminals[0]
            .as_ref()
            .unwrap()
            .audit_wait_event()
            .unwrap()
            .0;
        ipc.abort_bounded_receive(audit_probe);
        let endpoint_before = ipc.wait_core().source_snapshot(endpoint_source).unwrap();
        let first_before = ipc.wait_core().source_snapshot(first_source).unwrap();
        let audit_before = ipc.wait_core().source_snapshot(audit_source).unwrap();
        let WaitStart::Prepared(registering) = ipc
            .wait_core_mut()
            .prepare_wait(
                registering_thread,
                &[WaitSpec {
                    source: first_source,
                    interests: INVOCATION_TERMINAL,
                    observed_sequence: first_before.0,
                    user_key: 0xA1,
                }],
                Deadline::new(100, 1),
                Deadline::new(2, 1),
            )
            .unwrap()
        else {
            panic!("pending invocation must admit a registering waiter")
        };
        assert!(matches!(
            ipc.prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(10, 1),
                RevocationStamp::new(40, 1),
            ),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(
            ipc.wait_core().source_snapshot(first_source),
            Ok(first_before)
        );
        assert_eq!(
            ipc.wait_core().source_snapshot(endpoint_source),
            Ok(endpoint_before)
        );
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(2)
        );
        assert_eq!(
            ipc.wait_core_mut()
                .cancel_wait(registering, CancelCause::Cancelled),
            Ok(false)
        );

        let WaitStart::Prepared(audit_wait) = ipc
            .wait_core_mut()
            .prepare_wait(
                audit_thread,
                &[WaitSpec {
                    source: audit_source,
                    interests: crate::invocation::AUDIT_RECORD_READABLE,
                    observed_sequence: audit_before.0,
                    user_key: 0xAD,
                }],
                Deadline::new(100, 1),
                Deadline::new(2, 1),
            )
            .unwrap()
        else {
            panic!("empty generation audit source must admit a waiter")
        };
        assert_eq!(
            ipc.wait_core_mut()
                .commit_wait(audit_wait, Deadline::new(3, 1)),
            Ok(WaitCommit::Waiting)
        );

        let WaitStart::Prepared(wait) = ipc
            .wait_core_mut()
            .prepare_wait(
                waiting_thread,
                &[
                    WaitSpec {
                        source: endpoint_source,
                        interests: 1 << 1,
                        observed_sequence: endpoint_before.0,
                        user_key: 0xE0,
                    },
                    WaitSpec {
                        source: second_source,
                        interests: INVOCATION_TERMINAL,
                        observed_sequence: 0,
                        user_key: 0xA2,
                    },
                    WaitSpec {
                        source: first_source,
                        interests: INVOCATION_TERMINAL,
                        observed_sequence: 0,
                        user_key: 0xA1,
                    },
                ],
                Deadline::new(100, 1),
                Deadline::new(2, 1),
            )
            .unwrap()
        else {
            panic!("exact source observations must register")
        };
        assert_eq!(
            ipc.wait_core_mut().commit_wait(wait, Deadline::new(3, 1)),
            Ok(WaitCommit::Waiting)
        );

        let prepared = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(10, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        assert_eq!(
            prepared.outcome(),
            PreparedBoundedReceiveOutcome::WouldBlock
        );
        assert_eq!(prepared.terminal_count, 2);
        assert_eq!(
            prepared.wait_preview().wakes().as_slice(),
            &[wait, audit_wait]
        );
        let preview = prepared.wait_preview().entries().next().unwrap();
        assert_eq!(preview.result().spec_index, 2);
        assert_eq!(preview.result().user_key, 0xA1);
        let ReceiveResult::WouldBlock { wakes } =
            ipc.commit_bounded_receive(&mut provider_table, &mut objects, prepared)
        else {
            panic!("an all-terminal FIFO must clean up then return WouldBlock")
        };
        assert_eq!(wakes.as_slice(), &[wait, audit_wait]);
        let result = ipc.wait_core_mut().take_result(wait).unwrap();
        assert_eq!(result.spec_index, 2);
        assert_eq!(result.user_key, 0xA1);
        let audit_result = ipc.wait_core_mut().take_result(audit_wait).unwrap();
        assert_eq!(audit_result.spec_index, 0);
        assert_eq!(audit_result.user_key, 0xAD);
        let audit_readable = ipc.wait_core().source_snapshot(audit_source).unwrap();
        assert_eq!(
            audit_readable,
            (audit_before.0 + 1, crate::invocation::AUDIT_RECORD_READABLE)
        );
        InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
            .take_terminal_audit()
            .unwrap();
        assert_eq!(
            ipc.wait_core().source_snapshot(audit_source),
            Ok(audit_readable)
        );
        InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
            .take_terminal_audit()
            .unwrap();
        assert_eq!(
            ipc.wait_core().source_snapshot(audit_source),
            Ok((audit_readable.0, 0))
        );
        assert_eq!(
            ipc.wait_core().source_snapshot(endpoint_source).unwrap().0,
            endpoint_before.0 + 1
        );
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(0)
        );
    }

    #[test]
    fn bounded_receive_terminal_drift_fails_stop_before_joint_endpoint_publication() {
        let mut endpoints = BoundedEndpoints::new();
        let mut waits = BoundedCore::new();
        let mut invocations = BoundedInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = BoundedReplies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, provider_endpoint) = setup_bounded_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let endpoint_source = EndpointAuthority::new(&mut endpoints, &mut waits)
            .resolve_wait_source(
                endpoint,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                ENDPOINT_REQUEST_AVAILABLE,
            )
            .unwrap();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = bounded_invoke(
            &mut ipc,
            &mut caller_table,
            &mut provider_table,
            &life,
            caller,
            caller_endpoint,
            4,
            1,
        );
        let invocation = caller_table
            .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let invocation_source = InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
            .resolve_wait_source(invocation, INVOCATION_WAIT, INVOCATION_TERMINAL)
            .unwrap();
        let endpoint_before = ipc.wait_core().source_snapshot(endpoint_source).unwrap();
        let prepared = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(10, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        ipc.wait_core_mut()
            .publish_readiness(invocation_source, 0)
            .unwrap();
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = ipc.commit_bounded_receive(&mut provider_table, &mut objects, prepared);
        }));
        assert!(failed.is_err());
        assert_eq!(
            ipc.wait_core().source_snapshot(endpoint_source),
            Ok(endpoint_before)
        );
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(1)
        );
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).is_pending(invocation),
            Ok(true)
        );
    }

    #[test]
    fn bounded_receive_revalidation_rejects_audit_drain_without_fifo_effects() {
        let mut endpoints = BoundedEndpoints::new();
        let mut waits = BoundedCore::new();
        let mut invocations = BoundedInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = BoundedReplies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, provider_endpoint) = setup_bounded_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let first = bounded_invoke(
            &mut ipc,
            &mut caller_table,
            &mut provider_table,
            &life,
            caller,
            caller_endpoint,
            4,
            1,
        );
        let second = bounded_invoke(
            &mut ipc,
            &mut caller_table,
            &mut provider_table,
            &life,
            caller,
            caller_endpoint,
            5,
            2,
        );
        let first_object = caller_table
            .resolve(first.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let second_object = caller_table
            .resolve(second.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
            .expire_if_due(first_object, Deadline::new(10, 1))
            .unwrap();
        let prepared = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(10, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        assert_eq!(prepared.terminal_count, 1);
        InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
            .take_terminal_audit()
            .unwrap();
        assert_eq!(
            ipc.revalidate_bounded_receive(&provider_table, &objects, &prepared),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(2)
        );
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
                .result(first_object)
                .unwrap()
                .transport,
            KernelStatus::DeadlineExceeded
        );
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
                .is_pending(second_object),
            Ok(true)
        );
        ipc.abort_bounded_receive(prepared);
    }

    #[test]
    fn bounded_receive_handle_table_drift_fails_stop_before_joint_publication() {
        let mut endpoints = BoundedEndpoints::new();
        let mut waits = BoundedCore::new();
        let mut invocations = BoundedInvocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = BoundedReplies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, provider_endpoint) = setup_bounded_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let endpoint_source = EndpointAuthority::new(&mut endpoints, &mut waits)
            .resolve_wait_source(
                endpoint,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                ENDPOINT_REQUEST_AVAILABLE,
            )
            .unwrap();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = bounded_invoke(
            &mut ipc,
            &mut caller_table,
            &mut provider_table,
            &life,
            caller,
            caller_endpoint,
            100,
            1,
        );
        let invocation = caller_table
            .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let invocation_source = InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
            .resolve_wait_source(invocation, INVOCATION_WAIT, INVOCATION_TERMINAL)
            .unwrap();
        let endpoint_before = ipc.wait_core().source_snapshot(endpoint_source).unwrap();
        let invocation_before = ipc.wait_core().source_snapshot(invocation_source).unwrap();
        let table_before = provider_table.snapshot_id();
        let prepared = ipc
            .prepare_bounded_receive::<_, 8, 4, 6>(
                &provider_table,
                &objects,
                provider_endpoint,
                provider,
                Deadline::new(10, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        provider_table
            .issue(
                object(HandleType::Directory, 77),
                grant(
                    Rights::from_bits(1),
                    Deadline::new(200, 1),
                    RevocationStamp::new(77, 1),
                ),
            )
            .unwrap();
        assert_ne!(provider_table.snapshot_id(), table_before);

        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = ipc.commit_bounded_receive(&mut provider_table, &mut objects, prepared);
        }));
        assert!(failed.is_err());
        assert_eq!(
            ipc.wait_core().source_snapshot(endpoint_source),
            Ok(endpoint_before)
        );
        assert_eq!(
            ipc.wait_core().source_snapshot(invocation_source),
            Ok(invocation_before)
        );
        assert_eq!(
            EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits).queue_len(endpoint),
            Ok(1)
        );
        assert_eq!(
            InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits).is_pending(invocation),
            Ok(true)
        );
    }

    fn cap_request(target: RawHandle, mode: InvokeMode, inline0: u64) -> CapInvokeRequest {
        CapInvokeRequest {
            target,
            control: CapInvokeControl::new(OperationId(42), mode, 1, 0).unwrap(),
            deadline: AbsoluteDeadline::new(100, 1),
            inline_words: [inline0, 0],
            descriptor: RawHandle::INVALID,
        }
    }

    fn cap_receive_request(target: RawHandle) -> CapInvokeRequest {
        CapInvokeRequest {
            target,
            control: CapInvokeControl::new(
                shared::kernel_abi::ENDPOINT_OPERATION_RECEIVE,
                InvokeMode::Receive,
                2,
                0,
            )
            .unwrap(),
            deadline: AbsoluteDeadline::new(100, 1),
            inline_words: [
                0x4000,
                shared::kernel_abi::RECEIVED_INVOCATION_ENVELOPE_MAX_BYTES as u64,
            ],
            descriptor: RawHandle::INVALID,
        }
    }

    #[test]
    fn cap_invoke_start_and_send_are_typed_while_receive_copyout_stays_closed() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let thread = bind_thread(&mut waits);
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let send_handle =
            issue_send_handle(&mut endpoints, &mut waits, &mut caller_table, endpoint);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);

        let blocking = ipc.cap_invoke(
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &Policy,
            &life,
            caller,
            cap_request(caller_endpoint, InvokeMode::Blocking, 0xCAFE),
            Deadline::new(1, 1),
        );
        assert_eq!(
            blocking.result.words[0],
            KernelStatus::UnsupportedOperation as u64
        );

        let consumer_receive = ipc.cap_invoke(
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &Policy,
            &life,
            caller,
            cap_request(caller_endpoint, InvokeMode::Receive, 0xCAFE),
            Deadline::new(1, 1),
        );
        assert_eq!(
            consumer_receive.result.words[0],
            KernelStatus::InvalidDescriptor as u64
        );

        let words = TrapRequestWords {
            words: [
                caller_endpoint.raw(),
                CapInvokeControl::new(OperationId(42), InvokeMode::Start, 1, 0)
                    .unwrap()
                    .raw(),
                100,
                1,
                0xCAFE,
                0,
                0,
            ],
        };
        let DecodedKernelRequest::CapInvoke(decoded) = decode_request(0, words).unwrap() else {
            panic!("cap_invoke decode must accept Endpoint Start")
        };
        let started = ipc.cap_invoke(
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &Policy,
            &life,
            caller,
            decoded,
            Deadline::new(1, 1),
        );
        assert_eq!(started.result.words[0], KernelStatus::Success as u64);
        let invocation = RawHandle::from_raw_unchecked(started.result.words[1]);
        assert!(caller_table
            .resolve(invocation, HandleType::Invocation, INVOCATION_WAIT)
            .is_ok());

        let received = ipc.cap_invoke(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            &Policy,
            &life,
            provider,
            cap_receive_request(provider_endpoint),
            Deadline::new(2, 1),
        );
        assert_eq!(
            received.result.words[0],
            KernelStatus::UnsupportedOperation as u64
        );
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 41),
            )
            .unwrap()
        else {
            panic!("split host Receive must still expose the internal delivery mechanism")
        };
        assert_ne!(reply, RawHandle::INVALID);
        let invocation_object = caller_table
            .resolve(invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let source = InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
            .resolve_wait_source(invocation_object, INVOCATION_WAIT, INVOCATION_TERMINAL)
            .unwrap();
        let WaitStart::Prepared(wait) = ipc
            .wait_core_mut()
            .prepare_wait(
                thread,
                &[WaitSpec {
                    source,
                    interests: INVOCATION_TERMINAL,
                    observed_sequence: 0,
                    user_key: 0x55,
                }],
                Deadline::new(90, 1),
                Deadline::new(2, 1),
            )
            .unwrap()
        else {
            panic!("pending invocation must register")
        };
        let source_before = ipc.wait_core().source_snapshot(source).unwrap();
        assert!(matches!(
            ipc.prepare_reply_attempt(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(3, 1),
                    provider_status: 1,
                    inline: [0; 2],
                    descriptor: RawHandle::INVALID,
                    attachment_count: 0,
                },
            ),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(
            ipc.invocation_result(&caller_table, invocation),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(ipc.wait_core().source_snapshot(source), Ok(source_before));
        assert_eq!(
            ipc.wait_core_mut().commit_wait(wait, Deadline::new(2, 1)),
            Ok(WaitCommit::Waiting)
        );
        let reply_request = ReplyRequest {
            provider,
            now: Deadline::new(3, 1),
            provider_status: 1,
            inline: [0; 2],
            descriptor: RawHandle::INVALID,
            attachment_count: 0,
        };
        let prepared = ipc
            .prepare_reply_attempt(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                reply_request,
            )
            .unwrap();
        let provider_snapshot = provider_table.snapshot_id();
        let caller_snapshot = caller_table.snapshot_id();
        assert_eq!(prepared.invocation(), invocation_object);
        assert!(prepared.terminal_won());
        assert_eq!(prepared.provider_table_snapshot, provider_snapshot);
        assert_eq!(prepared.caller_table_snapshot, caller_snapshot);
        assert_eq!(
            prepared
                .terminal_wait_preview()
                .expect("terminal preview must be exposed to the outer gate")
                .wakes()
                .as_slice(),
            &[wait]
        );
        assert_eq!(
            ipc.revalidate_reply_attempt(&provider_table, &caller_table, &prepared),
            Ok(())
        );
        assert_eq!(provider_table.snapshot_id(), provider_snapshot);
        assert_eq!(caller_table.snapshot_id(), caller_snapshot);
        assert_eq!(ipc.wait_core().source_snapshot(source), Ok(source_before));
        ipc.abort_reply_attempt(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            prepared,
        );
        assert_eq!(
            ipc.invocation_result(&caller_table, invocation),
            Err(KernelStatus::WouldBlock)
        );
        let mut prepared = ipc
            .prepare_reply_attempt(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                reply_request,
            )
            .unwrap();
        ipc.commit_reply_preterminal(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            &mut prepared,
        );
        assert_eq!(
            ipc.invocation_result(&caller_table, invocation),
            Err(KernelStatus::WouldBlock)
        );
        let committed = ipc.commit_reply_terminal(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            prepared,
        );
        assert_eq!(committed.invocation_status, KernelStatus::Success);
        assert_eq!(committed.wakes.as_slice(), &[wait]);
        caller_table.close(invocation, &mut ipc).unwrap();

        let sent = ipc.cap_invoke(
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &Policy,
            &life,
            caller,
            cap_request(send_handle, InvokeMode::Send, 0xCAFE),
            Deadline::new(1, 1),
        );
        assert_eq!(sent.result.words[0], KernelStatus::Success as u64);
        assert_eq!(sent.result.words[1], 0);
        let send_received = ipc.cap_invoke(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            &Policy,
            &life,
            provider,
            cap_receive_request(provider_endpoint),
            Deadline::new(4, 1),
        );
        assert_eq!(
            send_received.result.words[0],
            KernelStatus::UnsupportedOperation as u64
        );
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(4, 1),
                RevocationStamp::new(40, 42),
            )
            .unwrap()
        else {
            panic!("split host Receive must deliver the queued Send")
        };
        assert_eq!(reply, RawHandle::INVALID);

        let closed = ipc.cap_invoke(
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &Policy,
            &life,
            caller,
            CapInvokeRequest {
                target: caller_endpoint,
                control: CapInvokeControl::new(META_OPERATION_CLOSE, InvokeMode::Blocking, 0, 0)
                    .unwrap(),
                deadline: AbsoluteDeadline::new(0, 0),
                inline_words: [0, 0],
                descriptor: RawHandle::INVALID,
            },
            Deadline::new(5, 1),
        );
        assert_eq!(closed.result.words[0], KernelStatus::Success as u64);
        assert_eq!(
            caller_table.resolve(caller_endpoint, HandleType::Endpoint, ENDPOINT_INVOKE),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn revalidate_reply_attempt_attachment_success_is_effect_free() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let buffer_object = object(HandleType::Buffer, 120);
        let descriptor = provider_table
            .issue(
                buffer_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let moved = provider_table
            .issue(
                object(HandleType::File, 121),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let records = [attachment(moved, TransferMode::Move)];
        let mut objects = AttachmentObjects::new(buffer_object, &[], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 60),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 60),
            )
            .unwrap()
        else {
            panic!("inline request must be delivered")
        };
        let prepared = ipc
            .prepare_reply_attempt(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(3, 1),
                    provider_status: 1,
                    inline: [7, 8],
                    descriptor,
                    attachment_count: 1,
                },
            )
            .unwrap();
        let retains_before = objects.retains;
        let provider_snapshot = provider_table.snapshot_id();
        let caller_snapshot = caller_table.snapshot_id();
        assert_eq!(prepared.provider_table_snapshot, provider_snapshot);
        assert_eq!(prepared.caller_table_snapshot, caller_snapshot);
        assert_eq!(prepared.result_publish_count, 1);
        assert_eq!(caller_table.pending(), 1);
        assert_eq!(
            ipc.revalidate_reply_attempt(&provider_table, &caller_table, &prepared),
            Ok(())
        );
        assert_eq!(objects.retains, retains_before);
        assert_eq!(provider_table.snapshot_id(), provider_snapshot);
        assert_eq!(caller_table.snapshot_id(), caller_snapshot);
        assert_eq!(caller_table.pending(), 1);
        ipc.abort_reply_attempt(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            prepared,
        );
        assert_eq!(caller_table.pending(), 0);
        assert!(provider_table
            .resolve(moved, HandleType::File, Rights::from_bits(1))
            .is_ok());
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Err(KernelStatus::WouldBlock)
        );
    }

    #[test]
    fn revalidate_reply_attempt_rejects_provider_and_caller_snapshot_drift() {
        {
            let mut endpoints = Endpoints::new();
            let mut waits = Core::new();
            let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
            let mut replies = Replies::new();
            let mut caller_table = Table::new();
            let mut provider_table = Table::new();
            let mut objects = NoExternalObjects;
            let mut life = Life::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live(&mut life, 30);
            let provider = start_live(&mut life, 31);
            let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
                &mut endpoints,
                &mut waits,
                &mut caller_table,
                &mut provider_table,
                provider,
                &life,
            );
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let _started = ipc
                .invoke_start(
                    &mut caller_table,
                    &mut provider_table,
                    &mut objects,
                    &Policy,
                    &life,
                    invoke_request(caller, caller_endpoint, 61),
                    Deadline::new(1, 1),
                )
                .unwrap();
            let ReceiveResult::Delivered { reply, .. } = ipc
                .receive(
                    &mut provider_table,
                    &mut objects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(40, 61),
                )
                .unwrap()
            else {
                panic!("queued request must be delivered")
            };
            let prepared = ipc
                .prepare_reply_attempt(
                    &mut provider_table,
                    &mut caller_table,
                    &mut objects,
                    reply,
                    ReplyRequest {
                        provider,
                        now: Deadline::new(3, 1),
                        provider_status: 0,
                        inline: [0; 2],
                        descriptor: RawHandle::INVALID,
                        attachment_count: 0,
                    },
                )
                .unwrap();
            provider_table
                .issue(
                    object(HandleType::Directory, 122),
                    grant(
                        Rights::from_bits(1),
                        Deadline::new(200, 1),
                        RevocationStamp::new(122, 1),
                    ),
                )
                .unwrap();
            assert_eq!(
                ipc.revalidate_reply_attempt(&provider_table, &caller_table, &prepared),
                Err(KernelStatus::StalePermit)
            );
            ipc.abort_reply_attempt(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                prepared,
            );
        }

        {
            let mut endpoints = Endpoints::new();
            let mut waits = Core::new();
            let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
            let mut replies = Replies::new();
            let mut caller_table = Table::new();
            let mut provider_table = Table::new();
            let mut objects = NoExternalObjects;
            let mut life = Life::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live(&mut life, 30);
            let provider = start_live(&mut life, 31);
            let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
                &mut endpoints,
                &mut waits,
                &mut caller_table,
                &mut provider_table,
                provider,
                &life,
            );
            let mut ipc =
                IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let _started = ipc
                .invoke_start(
                    &mut caller_table,
                    &mut provider_table,
                    &mut objects,
                    &Policy,
                    &life,
                    invoke_request(caller, caller_endpoint, 62),
                    Deadline::new(1, 1),
                )
                .unwrap();
            let ReceiveResult::Delivered { reply, .. } = ipc
                .receive(
                    &mut provider_table,
                    &mut objects,
                    provider_endpoint,
                    provider,
                    Deadline::new(2, 1),
                    RevocationStamp::new(40, 62),
                )
                .unwrap()
            else {
                panic!("queued request must be delivered")
            };
            let prepared = ipc
                .prepare_reply_attempt(
                    &mut provider_table,
                    &mut caller_table,
                    &mut objects,
                    reply,
                    ReplyRequest {
                        provider,
                        now: Deadline::new(3, 1),
                        provider_status: 0,
                        inline: [0; 2],
                        descriptor: RawHandle::INVALID,
                        attachment_count: 0,
                    },
                )
                .unwrap();
            caller_table
                .issue(
                    object(HandleType::Directory, 123),
                    grant(
                        Rights::from_bits(1),
                        Deadline::new(200, 1),
                        RevocationStamp::new(123, 1),
                    ),
                )
                .unwrap();
            assert_eq!(
                ipc.revalidate_reply_attempt(&provider_table, &caller_table, &prepared),
                Err(KernelStatus::StalePermit)
            );
            ipc.abort_reply_attempt(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                prepared,
            );
        }
    }

    #[test]
    fn revalidate_reply_attempt_snapshot_blocks_same_publish_count_drift() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let buffer_object = object(HandleType::Buffer, 124);
        let descriptor = provider_table
            .issue(
                buffer_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let moved = provider_table
            .issue(
                object(HandleType::File, 125),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let records = [attachment(moved, TransferMode::Move)];
        let mut objects = AttachmentObjects::new(buffer_object, &[], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 63),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 63),
            )
            .unwrap()
        else {
            panic!("inline request must be delivered")
        };
        let prepared = ipc
            .prepare_reply_attempt(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(3, 1),
                    provider_status: 0,
                    inline: [0; 2],
                    descriptor,
                    attachment_count: 1,
                },
            )
            .unwrap();
        assert_eq!(prepared.result_publish_count, 1);
        assert_eq!(
            preflight_publish_result_attachments(
                &provider_table,
                &caller_table,
                prepared.invocation,
            ),
            Ok(1)
        );
        caller_table
            .issue(
                object(HandleType::Directory, 126),
                grant(
                    Rights::from_bits(1),
                    Deadline::new(200, 1),
                    RevocationStamp::new(126, 1),
                ),
            )
            .unwrap();
        assert_eq!(
            preflight_publish_result_attachments(
                &provider_table,
                &caller_table,
                prepared.invocation,
            ),
            Ok(1)
        );
        assert_eq!(
            ipc.revalidate_reply_attempt(&provider_table, &caller_table, &prepared),
            Err(KernelStatus::StalePermit)
        );
        ipc.abort_reply_attempt(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            prepared,
        );
        assert_eq!(caller_table.pending(), 0);
        assert!(provider_table
            .resolve(moved, HandleType::File, Rights::from_bits(1))
            .is_ok());
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Err(KernelStatus::WouldBlock)
        );
    }

    #[test]
    fn revalidate_reply_attempt_rejects_readiness_drift_and_abort_restores() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let thread = bind_thread(&mut waits);
        let second_thread = ThreadKey::new(1, 1).unwrap();
        waits.bind_thread(second_thread).unwrap();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let buffer_object = object(HandleType::Buffer, 127);
        let descriptor = provider_table
            .issue(
                buffer_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let moved = provider_table
            .issue(
                object(HandleType::File, 128),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let records = [attachment(moved, TransferMode::Move)];
        let mut objects = AttachmentObjects::new(buffer_object, &[], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 64),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 64),
            )
            .unwrap()
        else {
            panic!("inline request must be delivered")
        };
        let invocation = caller_table
            .resolve(started.invocation, HandleType::Invocation, INVOCATION_WAIT)
            .unwrap()
            .object;
        let source = InvocationAuthority::new(&mut *ipc.invocations, &mut *ipc.waits)
            .resolve_wait_source(invocation, INVOCATION_WAIT, INVOCATION_TERMINAL)
            .unwrap();
        let WaitStart::Prepared(first_wait) = ipc
            .wait_core_mut()
            .prepare_wait(
                thread,
                &[WaitSpec {
                    source,
                    interests: INVOCATION_TERMINAL,
                    observed_sequence: 0,
                    user_key: 0x61,
                }],
                Deadline::new(100, 1),
                Deadline::new(2, 1),
            )
            .unwrap()
        else {
            panic!("pending invocation must admit a waiter")
        };
        assert_eq!(
            ipc.wait_core_mut()
                .commit_wait(first_wait, Deadline::new(2, 1)),
            Ok(WaitCommit::Waiting)
        );
        let prepared = ipc
            .prepare_reply_attempt(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(3, 1),
                    provider_status: 0,
                    inline: [0; 2],
                    descriptor,
                    attachment_count: 1,
                },
            )
            .unwrap();
        assert_eq!(
            prepared
                .terminal_wait_preview()
                .expect("reply terminal must capture the first readiness preview")
                .wakes()
                .as_slice(),
            &[first_wait]
        );
        let WaitStart::Prepared(second_wait) = ipc
            .wait_core_mut()
            .prepare_wait(
                second_thread,
                &[WaitSpec {
                    source,
                    interests: INVOCATION_TERMINAL,
                    observed_sequence: 0,
                    user_key: 0x62,
                }],
                Deadline::new(100, 1),
                Deadline::new(4, 1),
            )
            .unwrap()
        else {
            panic!("pending invocation must admit a second waiter")
        };
        assert_eq!(
            ipc.wait_core_mut()
                .commit_wait(second_wait, Deadline::new(4, 1)),
            Ok(WaitCommit::Waiting)
        );
        assert_eq!(caller_table.pending(), 1);
        assert_eq!(
            ipc.revalidate_reply_attempt(&provider_table, &caller_table, &prepared),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(caller_table.pending(), 1);
        ipc.abort_reply_attempt(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            prepared,
        );
        assert_eq!(caller_table.pending(), 0);
        assert!(provider_table
            .resolve(moved, HandleType::File, Rights::from_bits(1))
            .is_ok());
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Err(KernelStatus::WouldBlock)
        );
    }

    #[test]
    fn revalidate_reply_attempt_already_completed_is_effect_free() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let buffer_object = object(HandleType::Buffer, 129);
        let descriptor = provider_table
            .issue(
                buffer_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let moved = provider_table
            .issue(
                object(HandleType::File, 130),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let records = [attachment(moved, TransferMode::Move)];
        let mut objects = AttachmentObjects::new(buffer_object, &[], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 65),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 65),
            )
            .unwrap()
        else {
            panic!("queued invocation must be delivered")
        };
        ipc.cancel(
            &caller_table,
            &mut provider_table,
            &mut objects,
            started.invocation,
            Deadline::new(3, 1),
        )
        .unwrap();
        let prepared = ipc
            .prepare_reply_attempt(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(4, 1),
                    provider_status: 0,
                    inline: [0; 2],
                    descriptor,
                    attachment_count: 1,
                },
            )
            .unwrap();
        assert!(!prepared.terminal_won());
        assert_eq!(prepared.invocation_status, KernelStatus::AlreadyCompleted);
        assert_eq!(prepared.result_publish_count, 0);
        assert_eq!(caller_table.pending(), 0);
        assert!(provider_table
            .resolve(moved, HandleType::File, Rights::from_bits(1))
            .is_ok());
        let provider_snapshot = provider_table.snapshot_id();
        let caller_snapshot = caller_table.snapshot_id();
        assert_eq!(prepared.provider_table_snapshot, provider_snapshot);
        assert_eq!(prepared.caller_table_snapshot, caller_snapshot);
        assert_eq!(
            ipc.revalidate_reply_attempt(&provider_table, &caller_table, &prepared),
            Ok(())
        );
        assert_eq!(provider_table.snapshot_id(), provider_snapshot);
        assert_eq!(caller_table.snapshot_id(), caller_snapshot);
        ipc.abort_reply_attempt(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            prepared,
        );
        assert!(provider_table
            .resolve(reply, HandleType::Reply, REPLY_USE)
            .is_ok());
        let replay = ipc
            .prepare_reply_attempt(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(4, 1),
                    provider_status: 0,
                    inline: [0; 2],
                    descriptor: RawHandle::INVALID,
                    attachment_count: 0,
                },
            )
            .unwrap();
        assert_eq!(replay.invocation_status, KernelStatus::AlreadyCompleted);
        ipc.abort_reply_attempt(&mut provider_table, &mut caller_table, &mut objects, replay);
        provider_table.close(reply, &mut ipc).unwrap();
        caller_table.close(started.invocation, &mut ipc).unwrap();
    }

    #[test]
    fn user_launch_original_six_attachment_receive_preserves_move_lease_after_rpc() {
        use crate::capability::{prepare_request_attachments,publish_request_attachments,
            commit_request_attachment_delivery,release_request_attachments};
        let mut endpoints=EndpointArena::<8,2>::new();let mut waits=Core::new();
        let provider=object(HandleType::Process,31);let caller=object(HandleType::Process,30);
        let mut authority=EndpointAuthority::new(&mut endpoints,&mut waits);
        let endpoint=authority.create_unpublished(provider,1).unwrap();
        let mut publication=publication_for(30);publication.interface_id=shared::namespace::INTERFACE_ID;
        publication.interface_revision=shared::namespace::INTERFACE_REVISION;publication.operation_set_id=shared::namespace::OPERATION_SET_ID;
        authority.publish_fixture(endpoint,provider,publication).unwrap();
        let birth=authority.preflight_namespace_birth(endpoint,crate::endpoint::NamespaceBinding{
            owner:provider,boot_generation:crate::lifecycle::BootGenerationId::new(1).unwrap(),target:caller,
            assembly_revision:7,package_instance:9,owner_selector:11}).unwrap();
        let namespace=authority.commit_namespace_birth(birth);
        let cwd=authority.mint_service_reference(endpoint,provider,12,[70,1],[17;10]).unwrap();
        let buffer=object(HandleType::Buffer,88);let mut external=AttachmentObjects::new(buffer,&[],&[]);
        let mut sender=HandleTable::<16>::new();let mut receiver=HandleTable::<16>::new();
        let object_list=[namespace,buffer,object(HandleType::ByteSource,80),object(HandleType::ByteSink,81),object(HandleType::ByteSink,82),cwd];
        let mut sources=[RawHandle::INVALID;6];
        for(i,object)in object_list.into_iter().enumerate(){
            let revocation=if matches!(object.kind,HandleType::Namespace|HandleType::ServiceReference){authority.current_revocation(object).unwrap()}else{external.revocation};
            sources[i]=sender.issue(object,GrantCeiling::new(GrantBounds::new(Rights::from_bits(if i==0{shared::namespace::RIGHT_READ|shared::namespace::RIGHT_REPORT_NODE_READY|shared::namespace::RIGHT_USER_ACTION}else if i==1{1}else{3}),Deadline::new(900,1),1,0),revocation)).unwrap();
        }
        let invocation=object(HandleType::Invocation,90);
        let transfers:std::vec::Vec<_>=sources.iter().enumerate().map(|(i,source)|TransferRequest{source:*source,
            mode:if i<2{TransferMode::Borrow}else{TransferMode::Move},requested:GrantBounds::new(Rights::from_bits(if i==0{0}else if i==1{1}else{3}),Deadline::new(if i<2{100}else{900},1),if i==0{0}else{1},0)}).collect();
        {let mut objects=authority.namespace_objects(&mut external);
            prepare_request_attachments(&mut sender,&mut receiver,&transfers,invocation,&mut objects,Deadline::new(10,1)).unwrap();
        }
        publish_request_attachments(&mut sender,&mut receiver,invocation).unwrap();
        for raw in &sources[2..]{assert!(sender.resolve(*raw,raw.decode().unwrap().kind,Rights::NONE).is_err());}
        drop(authority);
        let request=InvocationRequest{expected_interface_revision:shared::namespace::INTERFACE_REVISION,operation:shared::namespace::USER_LAUNCH,
            inline_count:2,inline:[shared::namespace::user_actions::BODY_HEADER as u64+9,77],descriptor_word_count:0,
            descriptor_words:[0;shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize],attachment_count:6};
        let shape=namespace_bounded_request_attachments(&receiver,invocation,request,publication,None,BulkTerminalDisposition::NoBulk).unwrap().unwrap();
        let mut output=[RawHandle::INVALID;shared::kernel_abi::MAX_HANDLE_ATTACHMENTS as usize];
        assert_eq!(preview_bounded_request_attachments(&receiver,&external,&endpoints,invocation,&shape,&mut output,Deadline::new(20,1)),Ok(6));
        assert_eq!(commit_request_attachment_delivery(&mut receiver,invocation,&mut output),Ok(6));
        assert!(preview_bounded_request_attachments(&receiver,&external,&endpoints,invocation,&shape,&mut output,Deadline::new(21,1)).is_err());
        let mut authority=EndpointAuthority::new(&mut endpoints,&mut waits);
        // Reply/terminal releases only the two actual Borrows. The four delivered Move refs
        // remain held by the existing launch continuation, at their actual non-RPC lease.
        {let mut objects=authority.namespace_objects(&mut external);assert_eq!(release_request_attachments(&mut receiver,invocation,&mut objects),Ok(2));}
        for raw in &output[2..6]{let cap=receiver.resolve(*raw,raw.decode().unwrap().kind,Rights::NONE).unwrap();
            assert_eq!(cap.grant.bounds.deadline,Deadline::new(900,1));}
        for raw in &output[2..6]{let mut objects=authority.namespace_objects(&mut external);receiver.close(*raw,&mut objects).unwrap();}
    }

    #[test]
    fn service_reference_real_ipc_reply_result_is_not_external_payload_authority() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new(); let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30); let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints, &mut waits, &mut caller_table, &mut provider_table, provider, &life);
        let mut authority = EndpointAuthority::new(&mut endpoints, &mut waits);
        let reference = authority.mint_service_reference(endpoint, provider, 0x100000001, [70, 1], [17; 10]).unwrap();
        let minted = provider_table.issue(reference, GrantCeiling::new(GrantBounds::new(Rights::from_bits(1),
            Deadline::new(100, 1), 16, 2), authority.current_revocation(reference).unwrap())).unwrap();
        drop(authority);
        let buffer = object(HandleType::Buffer, 88);
        let mut objects = AttachmentObjects::new(buffer, &[], &[attachment(minted, TransferMode::Delegate)]);
        let descriptor = provider_table.issue(buffer, grant(BUFFER_READ, Deadline::new(200, 1), objects.revocation)).unwrap();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc.invoke_start(&mut caller_table, &mut provider_table, &mut objects,
            &Policy, &life, invoke_request(caller, caller_endpoint, 70), Deadline::new(1, 1)).unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc.receive(&mut provider_table, &mut objects,
            provider_endpoint, provider, Deadline::new(2, 1), RevocationStamp::new(40, 70)).unwrap()
            else { panic!("original Invocation must deliver original Reply"); };
        ipc.reply(&mut provider_table, &mut caller_table, &mut objects, reply, ReplyRequest {
            provider, now: Deadline::new(3, 1), provider_status: 0, inline: [0; 2], descriptor, attachment_count: 1 }).unwrap();
        assert!(provider_table.resolve(minted, HandleType::ServiceReference, Rights::NONE).is_ok());
        assert!(caller_table.unique_occupied_handle_for_object(reference).unwrap().is_none());
        let taken = ipc.take_result(&mut caller_table, &mut objects, started.invocation, Deadline::new(4, 1)).unwrap();
        assert_eq!(taken.delivery_status, KernelStatus::Success); assert_eq!(taken.attachment_count, 1);
        let actual = caller_table.resolve(taken.attachments[0], HandleType::ServiceReference, Rights::from_bits(1)).unwrap().object;
        assert_eq!(actual, reference);
        assert_eq!(ipc.take_result(&mut caller_table, &mut objects, started.invocation, Deadline::new(4, 1)).err(), Some(KernelStatus::AlreadyCompleted));
        // A second result claim cannot materialize a second handle or mint from copied key bytes.
        assert_eq!(caller_table.object_handle_count(reference), 1);
        ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation).unwrap();
        drop(ipc);
        let mut authority = EndpointAuthority::new(&mut endpoints, &mut waits);
        assert_eq!(authority.resolve_service_reference(actual, [70, 1]), Ok((provider, 0x100000001, [17; 10])));
        let stamp = authority.current_revocation(reference).unwrap();
        assert_eq!(authority.revoke_service_reference(reference, caller), Err(KernelStatus::OperationDenied));
        assert_eq!(authority.current_revocation(reference), Ok(stamp));
        authority.revoke_service_reference(reference, provider).unwrap();
        authority.revoke_service_reference(reference, provider).unwrap(); // Retry is idempotent, never reactivates.
        let revoked = authority.current_revocation(reference).unwrap();
        assert_ne!(revoked, stamp);
        assert_eq!(authority.resolve_service_reference(reference, [70, 1]), Err(KernelStatus::OperationDenied));
        assert_eq!(authority.retain(reference), Err(KernelStatus::OperationDenied));
        assert_eq!(provider_table.resolve(minted, HandleType::ServiceReference, Rights::NONE).unwrap()
            .grant.permits(Rights::NONE, Deadline::new(5, 1), 0, revoked), Err(GrantUseError::Revoked));
        drop(authority);
        // A real request made after issuer Revoke fails before queue publication or Borrow retention.
        let mut objects = AttachmentObjects::new(object(HandleType::Buffer, 89), &[0xBEEF],
            &[attachment(taken.attachments[0], TransferMode::Borrow)]);
        let descriptor = caller_table.issue(objects.buffer, grant(BUFFER_READ, Deadline::new(200, 1), objects.revocation)).unwrap();
        let caller_before = caller_table.snapshot_id(); let provider_before = provider_table.snapshot_id();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        assert_eq!(ipc.invoke_start(&mut caller_table, &mut provider_table, &mut objects, &AttachmentPolicy,
            &life, attached_invoke_request(caller, caller_endpoint, 71, descriptor, 1), Deadline::new(5, 1)).err(),
            Some(KernelStatus::OperationDenied));
        assert_eq!(caller_table.snapshot_id(), caller_before); assert_eq!(provider_table.snapshot_id(), provider_before);
        drop(ipc);
        let mut authority = EndpointAuthority::new(&mut endpoints, &mut waits);
        assert_eq!(authority.queue_len(endpoint), Ok(0));
        caller_table.close(taken.attachments[0], &mut authority).unwrap();
        provider_table.close(minted, &mut authority).unwrap();
        assert_eq!(authority.current_revocation(reference), Err(KernelStatus::StaleHandle));
        authority.provider_died(endpoint, provider).unwrap();
        assert_eq!(authority.resolve_service_reference(actual, [70, 1]), Err(KernelStatus::StaleHandle));
    }

    #[test]
    fn cap_invoke_unknown_endpoint_op_is_effect_free() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (endpoint, caller_endpoint, _) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let occupied = caller_table.occupied();
        let denied = ipc.cap_invoke(
            &mut caller_table,
            &mut provider_table,
            &mut objects,
            &Policy,
            &life,
            caller,
            CapInvokeRequest {
                target: caller_endpoint,
                control: CapInvokeControl::new(OperationId(7), InvokeMode::Start, 1, 0).unwrap(),
                deadline: AbsoluteDeadline::new(100, 1),
                inline_words: [0xCAFE, 0],
                descriptor: RawHandle::INVALID,
            },
            Deadline::new(1, 1),
        );
        assert_eq!(
            denied.result.words[0],
            KernelStatus::UnsupportedOperation as u64
        );
        assert_eq!(caller_table.occupied(), occupied);
        drop(ipc);
        assert_eq!(
            EndpointAuthority::new(&mut endpoints, &mut waits).queue_len(endpoint),
            Ok(0)
        );
        let _ = caller;
    }

    #[test]
    #[cfg(feature = "c4-memory-import")]
    fn source_move_reply_revalidates_real_escrow_aborts_then_commits_unique_reference() {
        use crate::capability::preflight_exact_result_move;
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints, &mut waits, &mut caller_table, &mut provider_table, provider, &life);
        let mut objects = crate::objects::ObjectAuthority::<2, 480>::new();
        let (id, moved) = crate::objects::sealed_source_reply_fixture(&mut objects, &mut provider_table);
        let expected = *provider_table.resolve(moved, HandleType::Source, Rights::NONE).unwrap();
        let observation = objects.source_observation(id).unwrap();
        let descriptor_bytes = shared::kernel_abi::encode_source_move_descriptor(moved).unwrap();
        let descriptor_object = objects.mint_buffer(&descriptor_bytes).unwrap();
        let descriptor = provider_table.issue(descriptor_object,
            grant(crate::capability::BUFFER_READ, Deadline::new(200, 1),
                objects.current_revocation(descriptor_object).unwrap())).unwrap();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc.invoke_start(&mut caller_table, &mut provider_table, &mut objects,
            &Policy, &life, invoke_request(caller, caller_endpoint, 70), Deadline::new(1, 1)).unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc.receive(&mut provider_table, &mut objects,
            provider_endpoint, provider, Deadline::new(2, 1), RevocationStamp::new(40, 70)).unwrap()
            else { panic!("real invocation must be delivered"); };
        let caller_before = caller_table.snapshot_id();
        // Each field independently violates Source's exact zero-bounds Move contract.
        for field in 0..5 {
            let mut bad_bytes = descriptor_bytes;
            let offset = shared::kernel_abi::InvocationDescriptorHeader::BYTE_LEN;
            let mut attachment = shared::kernel_abi::HandleAttachment::from_le_bytes(
                bad_bytes[offset..].try_into().unwrap());
            match field {
                0 => attachment.rights = 1,
                1 => attachment.deadline_ticks = 1,
                2 => attachment.deadline_epoch = 1,
                3 => attachment.operation_budget_ceiling = 1,
                4 => attachment.delegation_depth = 1,
                _ => unreachable!(),
            }
            bad_bytes[offset..].copy_from_slice(&attachment.to_le_bytes());
            let bad_object = objects.mint_buffer(&bad_bytes).unwrap();
            let bad_descriptor = provider_table.issue(bad_object,
                grant(crate::capability::BUFFER_READ, Deadline::new(200, 1),
                    objects.current_revocation(bad_object).unwrap())).unwrap();
            let provider_before = provider_table.snapshot_id();
            assert_eq!(ipc.prepare_reply_attempt(&mut provider_table, &mut caller_table, &mut objects,
                reply, ReplyRequest { provider, now: Deadline::new(3, 1), provider_status: 0,
                    inline: [101, shared::memory_service::MmSourceFactoryState::Sealed as u64],
                    descriptor: bad_descriptor, attachment_count: 1 }).err(), Some(KernelStatus::InvalidDescriptor));
            assert_eq!(provider_table.snapshot_id(), provider_before);
            assert_eq!(caller_table.snapshot_id(), caller_before);
            assert_eq!(objects.source_observation(id).unwrap(), observation);
            assert_eq!(ipc.invocation_result(&caller_table, started.invocation), Err(KernelStatus::WouldBlock));
            provider_table.close(bad_descriptor, &mut objects).unwrap();
        }
        let other = ipc.invoke_start(&mut caller_table, &mut provider_table, &mut objects,
            &Policy, &life, invoke_request(caller, caller_endpoint, 71), Deadline::new(2, 1)).unwrap();
        let ReceiveResult::Delivered { reply: other_reply, .. } = ipc.receive(&mut provider_table,
            &mut objects, provider_endpoint, provider, Deadline::new(2, 1),
            RevocationStamp::new(40, 71)).unwrap() else { panic!("second real Reply"); };
        let other_invocation = caller_table.resolve(other.invocation, HandleType::Invocation,
            Rights::NONE).unwrap().object;
        let caller_before = caller_table.snapshot_id();
        let provider_before = provider_table.snapshot_id();
        for abort in [true, false] {
            let mut prepared = ipc.prepare_reply_attempt(&mut provider_table, &mut caller_table,
                &mut objects, reply, ReplyRequest { provider, now: Deadline::new(3, 1),
                    provider_status: 0, inline: [101, shared::memory_service::MmSourceFactoryState::Sealed as u64],
                    descriptor, attachment_count: 1 }).unwrap();
            assert_eq!(prepared.result_publish_count, 1);
            assert!(provider_table.unique_occupied_handle_for_object(id.object()).unwrap().is_none());
            assert!(caller_table.unique_occupied_handle_for_object(id.object()).unwrap().is_none());
            assert_eq!(objects.source_observation(id).unwrap(), observation);
            preflight_exact_result_move(&provider_table, &caller_table, prepared.invocation, moved, expected).unwrap();
            ipc.revalidate_reply_attempt(&provider_table, &caller_table, &prepared).unwrap();
            let provider_prepared = provider_table.snapshot_id();
            let caller_prepared = caller_table.snapshot_id();
            assert_ne!(other_invocation, prepared.invocation);
            assert_eq!(preflight_exact_result_move(&provider_table, &caller_table,
                other_invocation, moved, expected), Err(KernelStatus::StalePermit));
            assert_eq!(provider_table.snapshot_id(), provider_prepared);
            assert_eq!(caller_table.snapshot_id(), caller_prepared);
            let parts = moved.decode().unwrap();
            let stale = RawHandle::new(parts.slot, parts.generation + 1, parts.kind).unwrap();
            assert_eq!(preflight_exact_result_move(&provider_table, &caller_table, prepared.invocation,
                stale, expected), Err(KernelStatus::StalePermit));
            let mut wrong_grant = expected;
            wrong_grant.grant.bounds.operation_budget_ceiling += 1;
            assert_eq!(preflight_exact_result_move(&provider_table, &caller_table, prepared.invocation,
                moved, wrong_grant), Err(KernelStatus::StalePermit));
            assert_eq!(preflight_exact_result_move(&provider_table, &caller_table,
                ObjectRef { generation: prepared.invocation.generation + 1, ..prepared.invocation },
                moved, expected), Err(KernelStatus::StalePermit));
            if abort {
                ipc.abort_reply_attempt(&mut provider_table, &mut caller_table, &mut objects, prepared);
                assert_eq!(provider_table.snapshot_id(), provider_before);
                assert_eq!(caller_table.snapshot_id(), caller_before);
                assert_eq!(*provider_table.resolve(moved, HandleType::Source, Rights::NONE).unwrap(), expected);
            } else {
                ipc.commit_reply_preterminal(&mut provider_table, &mut caller_table, &mut objects, &mut prepared);
                let committed = ipc.commit_reply_terminal(&mut provider_table, &mut caller_table, &mut objects, prepared);
                assert_eq!(committed.invocation_status, KernelStatus::Success);
                assert_eq!(provider_table.resolve(moved, HandleType::Source, Rights::NONE), Err(KernelStatus::StaleHandle));
                assert!(caller_table.unique_occupied_handle_for_object(id.object()).unwrap().is_none());
                let taken = ipc.take_result(&mut caller_table, &mut objects, started.invocation, Deadline::new(5, 1)).unwrap();
                assert_eq!(taken.delivery_status, KernelStatus::Success);
                assert_eq!(taken.attachment_count, 1);
                let (_, actual) = caller_table.unique_occupied_handle_for_object(id.object()).unwrap().unwrap();
                assert_eq!(actual, expected);
                assert_eq!(objects.source_observation(id).unwrap(), observation);
                ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation).unwrap();
            }
        }
        ipc.reply(&mut provider_table, &mut caller_table, &mut objects, other_reply,
            ReplyRequest { provider, now: Deadline::new(6, 1), provider_status: 0,
                inline: [0, 0], descriptor: RawHandle::INVALID, attachment_count: 0 }).unwrap();
        ipc.take_result(&mut caller_table, &mut objects, other.invocation, Deadline::new(7, 1)).unwrap();
        ipc.close_invocation_handle(&mut caller_table, &mut objects, other.invocation).unwrap();
    }

    // Real Source owner and original IPC owners; content and HS wire remain fixtures.
    #[test]
    #[cfg(feature = "c4-memory-import")]
    fn source_move_lost_result_and_reply_cancel_races_preserve_single_custody() {
        for case in 0..4 {
            let mut endpoints = Endpoints::new();
            let mut waits = Core::new();
            let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
            let mut replies = Replies::new();
            let mut caller_table = Table::new();
            let mut provider_table = Table::new();
            let mut life = Life::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live(&mut life, 30);
            let provider = start_live(&mut life, 31);
            let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
                &mut endpoints, &mut waits, &mut caller_table, &mut provider_table, provider, &life);
            let mut objects = crate::objects::ObjectAuthority::<2, 480>::new();
            let (id, moved) = crate::objects::sealed_source_reply_fixture(&mut objects, &mut provider_table);
            let expected = *provider_table.resolve(moved, HandleType::Source, Rights::NONE).unwrap();
            let observation = objects.source_observation(id).unwrap();
            let bytes = shared::kernel_abi::encode_source_move_descriptor(moved).unwrap();
            let buffer = objects.mint_buffer(&bytes).unwrap();
            let descriptor = provider_table.issue(buffer,
                grant(crate::capability::BUFFER_READ, Deadline::new(200, 1),
                    objects.current_revocation(buffer).unwrap())).unwrap();
            let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            let started = ipc.invoke_start(&mut caller_table, &mut provider_table, &mut objects,
                &Policy, &life, invoke_request(caller, caller_endpoint, 70), Deadline::new(1, 1)).unwrap();
            let ReceiveResult::Delivered { reply, .. } = ipc.receive(&mut provider_table, &mut objects,
                provider_endpoint, provider, Deadline::new(2, 1), RevocationStamp::new(40, 70)).unwrap()
                else { panic!("real Source result request"); };
            let response = ReplyRequest { provider, now: Deadline::new(4, 1), provider_status: 0,
                inline: [101, shared::memory_service::MmSourceFactoryState::Sealed as u64],
                descriptor, attachment_count: 1 };
            if case == 2 {
                ipc.cancel(&caller_table, &mut provider_table, &mut objects,
                    started.invocation, Deadline::new(3, 1)).unwrap();
            }
            let mut prepared = ipc.prepare_reply_attempt(&mut provider_table, &mut caller_table,
                &mut objects, reply, response).unwrap();
            if case == 3 {
                assert_eq!(prepared.result_publish_count, 1);
                ipc.cancel(&caller_table, &mut provider_table, &mut objects,
                    started.invocation, Deadline::new(5, 1)).unwrap();
                let snapshots = (provider_table.snapshot_id(), caller_table.snapshot_id());
                assert_eq!(ipc.revalidate_reply_attempt(&provider_table, &caller_table, &prepared),
                    Err(KernelStatus::AlreadyCompleted));
                assert_eq!((provider_table.snapshot_id(), caller_table.snapshot_id()), snapshots);
                assert_eq!(objects.source_observation(id).unwrap(), observation);
                ipc.abort_reply_attempt(&mut provider_table, &mut caller_table, &mut objects, prepared);
                assert_eq!(*provider_table.resolve(moved, HandleType::Source, Rights::NONE).unwrap(), expected);
                assert_eq!(caller_table.pending(), 0);
                prepared = ipc.prepare_reply_attempt(&mut provider_table, &mut caller_table,
                    &mut objects, reply, ReplyRequest { now: Deadline::new(6, 1), ..response }).unwrap();
            }
            assert_eq!(prepared.result_publish_count, usize::from(case < 2));
            ipc.revalidate_reply_attempt(&provider_table, &caller_table, &prepared).unwrap();
            ipc.commit_reply_preterminal(&mut provider_table, &mut caller_table, &mut objects, &mut prepared);
            let result = ipc.commit_reply_terminal(&mut provider_table, &mut caller_table, &mut objects, prepared);
            if case < 2 {
                assert_eq!(result.invocation_status, KernelStatus::Success);
                assert_eq!(provider_table.resolve(moved, HandleType::Source, Rights::NONE), Err(KernelStatus::StaleHandle));
                assert!(caller_table.unique_occupied_handle_for_object(id.object()).unwrap().is_none());
                // Lost reply is resolved from this original terminal; querying doesn't mint a handle.
                assert_eq!(ipc.invocation_result(&caller_table, started.invocation).unwrap().attachment_count, 1);
                if case == 0 {
                    assert!(matches!(
                        ipc.prepare_take_result(&caller_table, started.invocation, Deadline::new(7, 1)),
                        Err(KernelStatus::UnsupportedOperation)
                    ));
                    let prepared = ipc.prepare_take_result_delivery(
                        &caller_table, &mut objects, started.invocation, Deadline::new(7, 1),
                    ).unwrap();
                    let preview = InvocationResultEnvelope::decode(prepared.encoded()).unwrap();
                    let expected_encoded = prepared.encoded().to_vec();
                    assert_eq!(preview.transport_status, KernelStatus::Success);
                    assert_eq!(preview.result_attachment_count, 1);
                    assert_eq!(preview.delivered_attachment_count, 1);
                    assert!(caller_table.resolve(preview.attachments[0], HandleType::Source, Rights::NONE).is_err());
                    assert_eq!(objects.source_observation(id).unwrap(), observation);
                    ipc.abort_take_result(prepared);
                    assert!(caller_table.resolve(preview.attachments[0], HandleType::Source, Rights::NONE).is_err());

                    let replay = ipc.prepare_take_result_delivery(
                        &caller_table, &mut objects, started.invocation, Deadline::new(7, 1),
                    ).unwrap();
                    assert_eq!(replay.encoded(), expected_encoded.as_slice());
                    let (encoded, encoded_len) = ipc.commit_take_result_delivery(
                        &mut caller_table, &mut objects, replay,
                    );
                    let committed = InvocationResultEnvelope::decode(&encoded[..encoded_len]).unwrap();
                    assert_eq!(committed.delivery_status, KernelStatus::Success);
                    assert_eq!(committed.result_attachment_count, 1);
                    assert_eq!(committed.delivered_attachment_count, 1);
                    let delivered = committed.attachments[0];
                    assert_eq!(*caller_table.resolve(delivered, HandleType::Source, Rights::NONE).unwrap(), expected);
                    assert_eq!(caller_table.unique_occupied_handle_for_object(id.object()).unwrap(), Some((delivered, expected)));
                    let snapshots = (provider_table.snapshot_id(), caller_table.snapshot_id());
                    assert!(matches!(
                        ipc.prepare_take_result_delivery(&caller_table, &mut objects,
                            started.invocation, Deadline::new(8, 1)),
                        Err(KernelStatus::AlreadyCompleted)
                    ));
                    assert_eq!((provider_table.snapshot_id(), caller_table.snapshot_id()), snapshots);
                    assert_eq!(objects.source_observation(id).unwrap(), observation);
                    caller_table.close(delivered, &mut objects).unwrap();
                }
                // Case 1 abandons the undelivered successful Move through original Invocation.Close.
                ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation).unwrap();
            } else {
                assert_eq!(result.invocation_status, KernelStatus::AlreadyCompleted);
                assert_eq!(*provider_table.resolve(moved, HandleType::Source, Rights::NONE).unwrap(), expected);
                assert_eq!(objects.source_observation(id).unwrap(), observation);
                assert_eq!(caller_table.pending(), 0);
                let taken = ipc.take_result(&mut caller_table, &mut objects,
                    started.invocation, Deadline::new(7, 1)).unwrap();
                assert_eq!(taken.result.transport, KernelStatus::Cancelled);
                assert_eq!(taken.attachment_count, 0);
                ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation).unwrap();
                provider_table.close(moved, &mut objects).unwrap();
            }
            assert_eq!(caller_table.pending(), 0);
            assert_eq!(provider_table.pending(), 0);
            // The original cache keeper still owns its reference after the local Move lease drains.
            assert_eq!(objects.source_observation(id).unwrap(), observation);
            assert_eq!(objects.next_source_closure(), None);
            let keeper = objects.source_creation(id).unwrap().keeper;
            // Release only the fixture keeper to expose any leaked Move reference; no death/ACK claim.
            assert!(objects.close_source_keeper(keeper));
            assert_eq!(objects.source_observation(id), Err(KernelStatus::WrongState));
            assert_eq!(objects.next_source_closure(), Some(id));
            assert!(caller_table.unique_occupied_handle_for_object(id.object()).unwrap().is_none());
            assert!(provider_table.unique_occupied_handle_for_object(id.object()).unwrap().is_none());
        }
    }

    #[test]
    fn reply_result_attachments_fail_before_terminal_when_caller_table_is_full() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let revocation = RevocationStamp::new(50, 1);
        let buffer_object = object(HandleType::Buffer, 80);
        let descriptor = provider_table
            .issue(
                buffer_object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap();
        let moved = provider_table
            .issue(
                object(HandleType::File, 81),
                grant(Rights::from_bits(1), Deadline::new(200, 1), revocation),
            )
            .unwrap();
        let records = [attachment(moved, TransferMode::Move)];
        let mut objects = AttachmentObjects::new(buffer_object, &[], &records);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 51),
                Deadline::new(1, 1),
            )
            .unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 51),
            )
            .unwrap()
        else {
            panic!("queued invocation must be delivered")
        };
        let mut spare = RawHandle::INVALID;
        while caller_table.available() != 0 {
            spare = caller_table
                .duplicate(
                    started.invocation,
                    GrantBounds::new(INVOCATION_TAKE_RESULT, Deadline::new(100, 1), 3, 0),
                    &mut ipc,
                )
                .unwrap();
        }
        assert_eq!(
            ipc.reply(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(3, 1),
                    provider_status: 9,
                    inline: [10, 11],
                    descriptor,
                    attachment_count: 1,
                },
            ),
            Err(KernelStatus::HandleTableFull)
        );
        assert!(provider_table
            .resolve(moved, HandleType::File, Rights::from_bits(1))
            .is_ok());
        assert!(provider_table
            .resolve(reply, HandleType::Reply, REPLY_USE)
            .is_ok());
        assert_eq!(
            ipc.invocation_result(&caller_table, started.invocation),
            Err(KernelStatus::WouldBlock)
        );
        caller_table.close(spare, &mut ipc).unwrap();
        let committed = ipc
            .reply(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(4, 1),
                    provider_status: 9,
                    inline: [10, 11],
                    descriptor,
                    attachment_count: 1,
                },
            )
            .unwrap();
        assert_eq!(committed.invocation_status, KernelStatus::Success);
        assert_eq!(
            provider_table.resolve(moved, HandleType::File, Rights::from_bits(1)),
            Err(KernelStatus::StaleHandle)
        );
        let taken = ipc
            .take_result(
                &mut caller_table,
                &mut objects,
                started.invocation,
                Deadline::new(5, 1),
            )
            .unwrap();
        assert_eq!(taken.delivery_status, KernelStatus::Success);
        assert_eq!(taken.attachment_count, 1);
        ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation)
            .unwrap();
    }

    fn bind_thread(waits: &mut Core) -> ThreadKey {
        let thread = ThreadKey::new(0, 1).unwrap();
        waits.bind_thread(thread).unwrap();
        thread
    }

    #[test]
    fn invoke_blocking_waits_then_matches_split_take_result() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let thread = bind_thread(&mut waits);
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let blocked = ipc
            .invoke_blocking(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                thread,
                invoke_request(caller, caller_endpoint, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        let InvokeBlockingCommit::Waiting {
            invocation,
            call,
            wait,
            ..
        } = blocked
        else {
            panic!("slow-path blocking must park until reply")
        };
        assert!(caller_table
            .resolve(invocation, HandleType::Invocation, INVOCATION_WAIT)
            .is_ok());
        let ReceiveResult::Delivered {
            reply,
            call: received_call,
            ..
        } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap()
        else {
            panic!("queued blocking invoke must be delivered")
        };
        assert_eq!(received_call, call);
        let committed = ipc
            .reply(
                &mut provider_table,
                &mut caller_table,
                &mut objects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(3, 1),
                    provider_status: 12,
                    inline: [0xAA, 0xBB],
                    descriptor: RawHandle::INVALID,
                    attachment_count: 0,
                },
            )
            .unwrap();
        assert_eq!(committed.wakes.as_slice(), &[wait]);
        let taken = ipc
            .complete_blocking(
                &mut caller_table,
                &mut objects,
                invocation,
                wait,
                Deadline::new(4, 1),
            )
            .unwrap();
        assert_eq!(taken.delivery_status, KernelStatus::Success);
        assert_eq!(
            taken.result,
            InvocationResult::provider(12, [0xAA, 0xBB], 0)
        );
        assert_eq!(
            caller_table.resolve(invocation, HandleType::Invocation, INVOCATION_WAIT),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn invoke_blocking_deadline_terminals_wait_and_invocation_together() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let thread = bind_thread(&mut waits);
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, _) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let blocked = ipc
            .invoke_blocking(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                thread,
                invoke_request(caller, caller_endpoint, 2),
                Deadline::new(1, 1),
            )
            .unwrap();
        let InvokeBlockingCommit::Waiting {
            invocation, wait, ..
        } = blocked
        else {
            panic!("blocking invoke must wait for a provider that never replies")
        };
        let taken = ipc
            .complete_blocking(
                &mut caller_table,
                &mut objects,
                invocation,
                wait,
                Deadline::new(100, 1),
            )
            .unwrap();
        assert_eq!(taken.result.transport, KernelStatus::DeadlineExceeded);
        assert_eq!(
            caller_table.resolve(invocation, HandleType::Invocation, INVOCATION_WAIT),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn invoke_blocking_provider_death_completes_with_provider_dead() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let thread = bind_thread(&mut waits);
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, _) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let blocked = ipc
            .invoke_blocking(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                thread,
                invoke_request(caller, caller_endpoint, 3),
                Deadline::new(1, 1),
            )
            .unwrap();
        let InvokeBlockingCommit::Waiting {
            invocation, wait, ..
        } = blocked
        else {
            panic!("blocking invoke must wait until provider death")
        };
        let death = ipc
            .provider_died(
                provider,
                &mut provider_table,
                &mut objects,
                Deadline::new(3, 1),
            )
            .unwrap();
        assert!(death.wakes.as_slice().contains(&wait));
        let taken = ipc
            .complete_blocking(
                &mut caller_table,
                &mut objects,
                invocation,
                wait,
                Deadline::new(2, 1),
            )
            .unwrap();
        assert_eq!(taken.result.transport, KernelStatus::ProviderDead);
        assert_eq!(
            caller_table.resolve(invocation, HandleType::Invocation, INVOCATION_WAIT),
            Err(KernelStatus::StaleHandle)
        );
    }

    fn wait_many_request(
        spec_buffer: RawHandle,
        spec_count: u8,
        deadline: Deadline,
    ) -> WaitControlRequest {
        WaitControlRequest {
            control: WaitControlWord::new(WaitOperation::WaitMany, spec_count).unwrap(),
            deadline: AbsoluteDeadline::new(deadline.ticks, deadline.clock_epoch),
            arguments: WaitArguments::Many {
                spec_count,
                spec_buffer,
            },
        }
    }

    fn mint_wait_spec(
        buffers: &mut ObjectAuthority<2, 64>,
        table: &mut Table,
        target: RawHandle,
        interests: u32,
    ) -> RawHandle {
        mint_wait_specs(
            buffers,
            table,
            &[WireWaitSpec {
                target,
                interests,
                flags: 0,
                expected: 0,
                user_key: 7,
            }],
        )
    }

    fn mint_wait_specs(
        buffers: &mut ObjectAuthority<2, 64>,
        table: &mut Table,
        specs: &[WireWaitSpec],
    ) -> RawHandle {
        let mut bytes = [0u8; 64];
        let len = specs.len() * WireWaitSpec::BYTE_LEN;
        for (index, spec) in specs.iter().enumerate() {
            let offset = index * WireWaitSpec::BYTE_LEN;
            bytes[offset..offset + WireWaitSpec::BYTE_LEN].copy_from_slice(&spec.to_le_bytes());
        }
        let object = buffers.mint_buffer(&bytes[..len]).unwrap();
        let revocation = buffers.current_revocation(object).unwrap();
        table
            .issue(
                object,
                grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    revocation,
                ),
            )
            .unwrap()
    }

    #[test]
    fn wait_many_on_endpoint_wakes_when_invoke_is_enqueued() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let thread = bind_thread(&mut waits);
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut buffers = ObjectAuthority::<2, 64>::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let spec_buffer = mint_wait_spec(
            &mut buffers,
            &mut provider_table,
            provider_endpoint,
            ENDPOINT_REQUEST_AVAILABLE,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let WaitStart::Prepared(wait) = ipc
            .prepare_wait_control(
                &provider_table,
                &buffers,
                thread,
                wait_many_request(spec_buffer, 1, Deadline::new(100, 1)),
                Deadline::new(1, 1),
            )
            .unwrap()
        else {
            panic!("empty endpoint must register a wait")
        };
        assert_eq!(
            ipc.commit_wait(wait, Deadline::new(1, 1)),
            Ok(WaitCommit::Waiting)
        );
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut NoExternalObjects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        assert_eq!(started.wakes.as_slice(), &[wait]);
        assert_eq!(ipc.take_wait_result(wait).unwrap().user_key, 7);
        let received = ipc
            .receive(
                &mut provider_table,
                &mut NoExternalObjects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        assert!(matches!(received, ReceiveResult::Delivered { .. }));
        caller_table.close(started.invocation, &mut ipc).unwrap();
    }

    #[test]
    fn empty_receive_then_endpoint_wait_one_does_not_lose_an_arriving_request() {
        for arrives_before_wait in [true, false] {
            let mut endpoints = Endpoints::new();
            let mut waits = Core::new();
            let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
            let mut replies = Replies::new();
            let thread = bind_thread(&mut waits);
            let mut caller_table = Table::new();
            let mut provider_table = Table::new();
            let mut life = Life::new(crate::lifecycle::NoopPublication::new());
            let caller = start_live(&mut life, 30);
            let provider = start_live(&mut life, 31);
            let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
                &mut endpoints,
                &mut waits,
                &mut caller_table,
                &mut provider_table,
                provider,
                &life,
            );
            let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
            assert!(matches!(
                ipc.receive(
                    &mut provider_table,
                    &mut NoExternalObjects,
                    provider_endpoint,
                    provider,
                    Deadline::new(1, 1),
                    RevocationStamp::new(40, 1)
                ),
                Ok(ReceiveResult::WouldBlock { wakes }) if wakes.as_slice().is_empty()
            ));
            let mut started = if arrives_before_wait {
                Some(
                    ipc.invoke_start(
                        &mut caller_table,
                        &mut provider_table,
                        &mut NoExternalObjects,
                        &Policy,
                        &life,
                        invoke_request(caller, caller_endpoint, 1),
                        Deadline::new(2, 1),
                    )
                    .unwrap(),
                )
            } else {
                None
            };
            let request = WaitControlRequest {
                control: WaitControlWord::new(WaitOperation::WaitOne, 0).unwrap(),
                deadline: AbsoluteDeadline::new(100, 1),
                arguments: WaitArguments::One {
                    target: provider_endpoint,
                    interests: ENDPOINT_REQUEST_AVAILABLE,
                    expected: 0,
                },
            };
            let result = match ipc
                .prepare_wait_control(
                    &provider_table,
                    &NoExternalObjects,
                    thread,
                    request,
                    Deadline::new(2, 1),
                )
                .unwrap()
            {
                WaitStart::Immediate(result) => {
                    assert!(arrives_before_wait);
                    assert!(started.as_ref().unwrap().wakes.as_slice().is_empty());
                    result
                }
                WaitStart::Prepared(wait) => {
                    assert!(!arrives_before_wait);
                    assert_eq!(
                        ipc.commit_wait(wait, Deadline::new(2, 1)),
                        Ok(WaitCommit::Waiting)
                    );
                    let arrived = ipc
                        .invoke_start(
                            &mut caller_table,
                            &mut provider_table,
                            &mut NoExternalObjects,
                            &Policy,
                            &life,
                            invoke_request(caller, caller_endpoint, 1),
                            Deadline::new(3, 1),
                        )
                        .unwrap();
                    assert_eq!(arrived.wakes.as_slice(), &[wait]);
                    started = Some(arrived);
                    ipc.take_wait_result(wait).unwrap()
                }
            };
            assert_eq!(result.status, KernelStatus::Success);
            assert_ne!(result.readiness_sequence, 0);
            assert_eq!(result.readiness, ENDPOINT_REQUEST_AVAILABLE);
            let started = started.unwrap();
            let ReceiveResult::Delivered { call, reply, .. } = ipc
                .receive(
                    &mut provider_table,
                    &mut NoExternalObjects,
                    provider_endpoint,
                    provider,
                    Deadline::new(4, 1),
                    RevocationStamp::new(40, 1),
                )
                .unwrap()
            else {
                panic!("the same arriving request must still be deliverable")
            };
            assert_eq!(call, started.call);
            ipc.reply(
                &mut provider_table,
                &mut caller_table,
                &mut NoExternalObjects,
                reply,
                ReplyRequest {
                    provider,
                    now: Deadline::new(5, 1),
                    provider_status: 0,
                    inline: [0; 2],
                    descriptor: RawHandle::INVALID,
                    attachment_count: 0,
                },
            )
            .unwrap();
            caller_table.close(started.invocation, &mut ipc).unwrap();
        }
    }

    #[test]
    fn begin_provider_death_uses_canonical_destroy_source_order_for_wait_many() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let thread = bind_thread(&mut waits);
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut buffers = ObjectAuthority::<2, 64>::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let provider = start_live(&mut life, 31);
        let (first_endpoint, _first_caller, first_provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let (second_endpoint, _second_caller, second_provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let provider_rights =
            Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits());
        let endpoint_authority = EndpointAuthority::new(&mut endpoints, &mut waits);
        let first_source = endpoint_authority
            .resolve_wait_source(first_endpoint, provider_rights, ENDPOINT_REQUEST_AVAILABLE)
            .unwrap();
        let second_source = endpoint_authority
            .resolve_wait_source(second_endpoint, provider_rights, ENDPOINT_REQUEST_AVAILABLE)
            .unwrap();
        drop(endpoint_authority);
        let spec_buffer = mint_wait_specs(
            &mut buffers,
            &mut provider_table,
            &[
                WireWaitSpec {
                    target: second_provider_endpoint,
                    interests: ENDPOINT_REQUEST_AVAILABLE,
                    flags: 0,
                    expected: 0,
                    user_key: 22,
                },
                WireWaitSpec {
                    target: first_provider_endpoint,
                    interests: ENDPOINT_REQUEST_AVAILABLE,
                    flags: 0,
                    expected: 0,
                    user_key: 11,
                },
            ],
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let WaitStart::Prepared(wait) = ipc
            .prepare_wait_control(
                &provider_table,
                &buffers,
                thread,
                wait_many_request(spec_buffer, 2, Deadline::new(100, 1)),
                Deadline::new(1, 1),
            )
            .unwrap()
        else {
            panic!("two live endpoints must register a wait-many")
        };
        assert_eq!(
            ipc.commit_wait(wait, Deadline::new(1, 1)),
            Ok(WaitCommit::Waiting)
        );

        let prepared = ipc.preflight_begin_provider_death(provider).unwrap();
        assert_eq!(prepared.provider(), provider);
        assert_eq!(
            prepared.disposition(),
            crate::endpoint::ProviderClosingBatchDisposition::Fresh
        );
        assert_eq!(prepared.matched_endpoint_count(), 2);
        assert_eq!(prepared.newly_closing_count(), 2);
        let mut destroy_events = prepared.destroy_events();
        assert_eq!(
            destroy_events.next(),
            Some(WaitEvent::DestroySource {
                source: first_source,
            })
        );
        assert_eq!(
            destroy_events.next(),
            Some(WaitEvent::DestroySource {
                source: second_source,
            })
        );
        assert_eq!(destroy_events.next(), None);

        let (invalidated, wakes) = ipc.begin_provider_death(provider).unwrap();
        assert_eq!(invalidated, 2);
        assert_eq!(wakes.as_slice(), &[wait]);
        let result = ipc.take_wait_result(wait).unwrap();
        assert_eq!(result.status, KernelStatus::ProviderDead);
        assert_eq!(result.spec_index, 0);
        assert_eq!(result.user_key, 0);
        assert_eq!(
            ipc.wait_core().source_snapshot(first_source),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            ipc.wait_core().source_snapshot(second_source),
            Err(KernelStatus::StaleHandle)
        );
        {
            let mut authority = EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits);
            assert_eq!(authority.endpoint_epoch(first_endpoint), Ok(2));
            assert_eq!(authority.endpoint_epoch(second_endpoint), Ok(2));
            assert_eq!(authority.queue_len(first_endpoint), Ok(0));
            assert_eq!(authority.queue_len(second_endpoint), Ok(0));
            assert_eq!(
                authority.receive(first_endpoint, provider, 1),
                Err(KernelStatus::ProviderDead)
            );
            assert_eq!(
                authority.receive(second_endpoint, provider, 1),
                Err(KernelStatus::ProviderDead)
            );
        }
    }

    #[test]
    fn begin_provider_death_rejects_registering_source_without_mutation() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let _waiting_thread = bind_thread(&mut waits);
        let registering_thread = ThreadKey::new(1, 1).unwrap();
        waits.bind_thread(registering_thread).unwrap();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let provider = start_live(&mut life, 31);
        let (first_endpoint, _first_caller, _first_provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let (second_endpoint, _second_caller, _second_provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let provider_rights =
            Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits());
        let mut endpoint_authority = EndpointAuthority::new(&mut endpoints, &mut waits);
        let first_source = endpoint_authority
            .resolve_wait_source(first_endpoint, provider_rights, ENDPOINT_REQUEST_AVAILABLE)
            .unwrap();
        let second_source = endpoint_authority
            .resolve_wait_source(second_endpoint, provider_rights, ENDPOINT_REQUEST_AVAILABLE)
            .unwrap();
        let first_before = endpoint_authority
            .wait_core_mut()
            .source_snapshot(first_source)
            .unwrap();
        let second_before = endpoint_authority
            .wait_core_mut()
            .source_snapshot(second_source)
            .unwrap();
        let WaitStart::Prepared(_registering_wait) = endpoint_authority
            .wait_core_mut()
            .prepare_wait(
                registering_thread,
                &[WaitSpec {
                    source: second_source,
                    interests: ENDPOINT_REQUEST_AVAILABLE,
                    observed_sequence: second_before.0,
                    user_key: 91,
                }],
                Deadline::new(100, 1),
                Deadline::new(1, 1),
            )
            .unwrap()
        else {
            panic!("empty live endpoint must leave a registering wait")
        };
        drop(endpoint_authority);

        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        assert_eq!(
            ipc.begin_provider_death(provider),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            ipc.wait_core().source_snapshot(first_source),
            Ok(first_before)
        );
        assert_eq!(
            ipc.wait_core().source_snapshot(second_source),
            Ok(second_before)
        );
        {
            let authority = EndpointAuthority::new(&mut *ipc.endpoints, &mut *ipc.waits);
            assert_eq!(authority.endpoint_epoch(first_endpoint), Ok(1));
            assert_eq!(authority.endpoint_epoch(second_endpoint), Ok(1));
            assert!(authority.route(first_endpoint).is_ok());
            assert!(authority.route(second_endpoint).is_ok());
            assert_eq!(authority.queue_len(first_endpoint), Ok(0));
            assert_eq!(authority.queue_len(second_endpoint), Ok(0));
        }
    }

    #[test]
    fn receive_blocking_waits_then_delivers_the_queued_request() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let thread = bind_thread(&mut waits);
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let blocked = ipc
            .receive_blocking(
                &mut provider_table,
                &mut objects,
                thread,
                provider_endpoint,
                provider,
                Deadline::new(1, 1),
                Deadline::new(100, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        let ReceiveBlockingCommit::Waiting { wait, .. } = blocked else {
            panic!("empty endpoint receive must park")
        };
        let started = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 2),
                Deadline::new(1, 1),
            )
            .unwrap();
        assert_eq!(started.wakes.as_slice(), &[wait]);
        let received = ipc
            .complete_receive_blocking(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                wait,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 2),
            )
            .unwrap();
        let ReceiveResult::Delivered { call, reply, .. } = received else {
            panic!("blocking receive must deliver after enqueue")
        };
        assert_eq!(call, started.call);
        assert_ne!(reply, RawHandle::INVALID);
        ipc.reply(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            reply,
            ReplyRequest {
                provider,
                now: Deadline::new(3, 1),
                provider_status: 0,
                inline: [0; 2],
                descriptor: RawHandle::INVALID,
                attachment_count: 0,
            },
        )
        .unwrap();
        caller_table.close(started.invocation, &mut ipc).unwrap();
    }

    #[test]
    fn wait_many_rejects_invoke_only_endpoint_before_registration() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let thread = bind_thread(&mut waits);
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut buffers = ObjectAuthority::<2, 64>::new();
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, _) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let spec_buffer = mint_wait_spec(
            &mut buffers,
            &mut caller_table,
            caller_endpoint,
            ENDPOINT_REQUEST_AVAILABLE,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        assert_eq!(
            ipc.prepare_wait_control(
                &caller_table,
                &buffers,
                thread,
                wait_many_request(spec_buffer, 1, Deadline::new(100, 1)),
                Deadline::new(1, 1),
            ),
            Err(KernelStatus::OperationDenied)
        );
    }

    #[test]
    fn d90_freeze_stops_blocking_caller_without_cancelling_the_invocation() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let caller_thread = life.start_fact(caller).unwrap().thread;
        let thread = ThreadKey::new(caller_thread.slot, caller_thread.generation).unwrap();
        waits.bind_thread(thread).unwrap();
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let blocked = ipc
            .invoke_blocking(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                thread,
                invoke_request(caller, caller_endpoint, 4),
                Deadline::new(1, 1),
            )
            .unwrap();
        let InvokeBlockingCommit::Waiting {
            invocation, wait, ..
        } = blocked
        else {
            panic!("blocking caller must park")
        };
        drop(ipc);
        let exit = ExitOperationId::new(91).unwrap();
        life.declare_exit_with_waits(
            caller,
            exit,
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
            &mut objects,
            &mut waits,
        )
        .unwrap();
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        assert_eq!(
            ipc.complete_blocking(
                &mut caller_table,
                &mut objects,
                invocation,
                wait,
                Deadline::new(2, 1),
            ),
            Err(KernelStatus::ProcessExiting)
        );
        assert!(caller_table
            .resolve(invocation, HandleType::Invocation, INVOCATION_WAIT)
            .is_ok());
        let received = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(3, 1),
                RevocationStamp::new(40, 4),
            )
            .unwrap();
        assert!(matches!(received, ReceiveResult::Delivered { .. }));
    }

    #[test]
    fn wait_many_two_invocations_reports_the_first_ready_spec() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let thread = bind_thread(&mut waits);
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut buffers = ObjectAuthority::<2, 64>::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let first = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        let second = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 2),
                Deadline::new(1, 1),
            )
            .unwrap();
        drop(ipc);
        let spec_buffer = mint_wait_specs(
            &mut buffers,
            &mut caller_table,
            &[
                WireWaitSpec {
                    target: first.invocation,
                    interests: INVOCATION_TERMINAL,
                    flags: 0,
                    expected: 0,
                    user_key: 11,
                },
                WireWaitSpec {
                    target: second.invocation,
                    interests: INVOCATION_TERMINAL,
                    flags: 0,
                    expected: 0,
                    user_key: 22,
                },
            ],
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let WaitStart::Prepared(wait) = ipc
            .prepare_wait_control(
                &caller_table,
                &buffers,
                thread,
                wait_many_request(spec_buffer, 2, Deadline::new(100, 1)),
                Deadline::new(1, 1),
            )
            .unwrap()
        else {
            panic!("two pending invocations must register")
        };
        assert_eq!(
            ipc.commit_wait(wait, Deadline::new(1, 1)),
            Ok(WaitCommit::Waiting)
        );
        let ReceiveResult::Delivered { reply, .. } = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap()
        else {
            panic!("first queued invoke must be delivered")
        };
        ipc.reply(
            &mut provider_table,
            &mut caller_table,
            &mut objects,
            reply,
            ReplyRequest {
                provider,
                now: Deadline::new(3, 1),
                provider_status: 0,
                inline: [0; 2],
                descriptor: RawHandle::INVALID,
                attachment_count: 0,
            },
        )
        .unwrap();
        let woken = ipc.take_wait_result(wait).unwrap();
        assert_eq!(woken.status, KernelStatus::Success);
        assert_eq!(woken.spec_index, 0);
        assert_eq!(woken.user_key, 11);
        assert_eq!(
            ipc.invocation_result(&caller_table, second.invocation),
            Err(KernelStatus::WouldBlock)
        );
        caller_table.close(first.invocation, &mut ipc).unwrap();
        caller_table.close(second.invocation, &mut ipc).unwrap();
    }

    #[test]
    fn wait_cancel_and_timeout_do_not_cancel_pending_invocations() {
        let mut endpoints = Endpoints::new();
        let mut waits = Core::new();
        let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
        let mut replies = Replies::new();
        let thread = bind_thread(&mut waits);
        let mut caller_table = Table::new();
        let mut provider_table = Table::new();
        let mut buffers = ObjectAuthority::<2, 64>::new();
        let mut objects = NoExternalObjects;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let caller = start_live(&mut life, 30);
        let provider = start_live(&mut life, 31);
        let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
            &mut endpoints,
            &mut waits,
            &mut caller_table,
            &mut provider_table,
            provider,
            &life,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let first = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 1),
                Deadline::new(1, 1),
            )
            .unwrap();
        let second = ipc
            .invoke_start(
                &mut caller_table,
                &mut provider_table,
                &mut objects,
                &Policy,
                &life,
                invoke_request(caller, caller_endpoint, 2),
                Deadline::new(1, 1),
            )
            .unwrap();
        drop(ipc);
        let spec_buffer = mint_wait_specs(
            &mut buffers,
            &mut caller_table,
            &[
                WireWaitSpec {
                    target: first.invocation,
                    interests: INVOCATION_TERMINAL,
                    flags: 0,
                    expected: 0,
                    user_key: 1,
                },
                WireWaitSpec {
                    target: second.invocation,
                    interests: INVOCATION_TERMINAL,
                    flags: 0,
                    expected: 0,
                    user_key: 2,
                },
            ],
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let WaitStart::Prepared(cancelled) = ipc
            .prepare_wait_control(
                &caller_table,
                &buffers,
                thread,
                wait_many_request(spec_buffer, 2, Deadline::new(100, 1)),
                Deadline::new(1, 1),
            )
            .unwrap()
        else {
            panic!("pending invocations must register")
        };
        ipc.commit_wait(cancelled, Deadline::new(1, 1)).unwrap();
        assert_eq!(ipc.cancel_wait(cancelled, CancelCause::Cancelled), Ok(true));
        assert_eq!(
            ipc.take_wait_result(cancelled).unwrap().status,
            KernelStatus::Cancelled
        );
        assert_eq!(
            ipc.invocation_result(&caller_table, first.invocation),
            Err(KernelStatus::WouldBlock)
        );
        assert_eq!(
            ipc.invocation_result(&caller_table, second.invocation),
            Err(KernelStatus::WouldBlock)
        );

        let WaitStart::Prepared(timed) = ipc
            .prepare_wait_control(
                &caller_table,
                &buffers,
                thread,
                wait_many_request(spec_buffer, 2, Deadline::new(50, 1)),
                Deadline::new(1, 1),
            )
            .unwrap()
        else {
            panic!("second wait must register after cancel")
        };
        ipc.commit_wait(timed, Deadline::new(1, 1)).unwrap();
        assert_eq!(ipc.expire_waits(Deadline::new(50, 1)).as_slice(), &[timed]);
        assert_eq!(
            ipc.take_wait_result(timed).unwrap().status,
            KernelStatus::DeadlineExceeded
        );
        let first_recv = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(2, 1),
                RevocationStamp::new(40, 1),
            )
            .unwrap();
        let second_recv = ipc
            .receive(
                &mut provider_table,
                &mut objects,
                provider_endpoint,
                provider,
                Deadline::new(3, 1),
                RevocationStamp::new(40, 2),
            )
            .unwrap();
        assert!(matches!(first_recv, ReceiveResult::Delivered { .. }));
        assert!(matches!(second_recv, ReceiveResult::Delivered { .. }));
        caller_table.close(first.invocation, &mut ipc).unwrap();
        caller_table.close(second.invocation, &mut ipc).unwrap();
    }

    #[cfg(feature = "c4-memory-import")]
    mod ordinary_prepared_pair_move_tests {
        use super::*;
        use std::vec::Vec;
        use crate::capability::PublishedResultAttachments;
        use shared::kernel_abi::{
            ExecutionClass, HandleAttachment, InvocationDescriptorHeader,
            MemoryControlAddressSpaceIdentity, TransferMode, KERNEL_ABI_REVISION,
        };
        use shared::memory_service::{MmOrdinaryPreparedMetadata, MmOrdinaryState};

        struct OrdinaryPairObjects {
            buffers: crate::objects::ObjectAuthority<2, 256>,
            address_space: ObjectRef,
            address_space_revocation: RevocationStamp,
            published: Option<(ObjectRef, usize)>,
            address_space_released: bool,
        }

        impl OrdinaryPairObjects {
            fn new(address_space: ObjectRef) -> Self {
                Self {
                    buffers: crate::objects::ObjectAuthority::new(),
                    address_space,
                    address_space_revocation: RevocationStamp::new(71, 3),
                    published: None,
                    address_space_released: false,
                }
            }

            fn metadata(&self, key: u64) -> MmOrdinaryPreparedMetadata {
                MmOrdinaryPreparedMetadata {
                    creator_key: key,
                    address_space: MemoryControlAddressSpaceIdentity::new(
                        self.address_space.slot,
                        self.address_space.generation,
                    ).unwrap(),
                    seal_generation: 9,
                    layout_generation: 11,
                    start_words: [
                        17,
                        19,
                        23,
                        u64::from(KERNEL_ABI_REVISION)
                            | ((ExecutionClass::NativeRv64Integer as u64) << 32),
                        29,
                        0,
                        31,
                        4096,
                        0,
                        0,
                        0,
                    ],
                }
            }

            fn descriptor_bytes(
                source_as: RawHandle,
                source_metadata: RawHandle,
                metadata_capability: Capability,
            ) -> Vec<u8> {
                let metadata_bounds = metadata_capability.grant.bounds;
                let records = [
                    HandleAttachment {
                        handle: source_as,
                        rights: Rights::NONE.bits(),
                        deadline_ticks: 0,
                        operation_budget_ceiling: 0,
                        deadline_epoch: 0,
                        transfer_mode: TransferMode::Move as u8,
                        delegation_depth: 0,
                        reserved: 0,
                    },
                    HandleAttachment {
                        handle: source_metadata,
                        rights: metadata_bounds.rights.bits(),
                        deadline_ticks: metadata_bounds.deadline.ticks,
                        operation_budget_ceiling: metadata_bounds.operation_budget_ceiling,
                        deadline_epoch: metadata_bounds.deadline.clock_epoch,
                        transfer_mode: TransferMode::Move as u8,
                        delegation_depth: metadata_bounds.delegation_depth,
                        reserved: 0,
                    },
                ];
                let len = InvocationDescriptorHeader::BYTE_LEN
                    + records.len() * HandleAttachment::BYTE_LEN;
                let header = InvocationDescriptorHeader {
                    abi_revision: KERNEL_ABI_REVISION,
                    header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16,
                    flags: 0,
                    word_count: 0,
                    attachment_count: records.len() as u16,
                    words_offset: 0,
                    attachments_offset: InvocationDescriptorHeader::BYTE_LEN as u32,
                    total_bytes: len as u32,
                    context_handle_low: 0,
                    context_handle_high: 0,
                };
                let mut bytes = vec![0; len];
                bytes[..InvocationDescriptorHeader::BYTE_LEN]
                    .copy_from_slice(&header.to_le_bytes());
                for (index, record) in records.into_iter().enumerate() {
                    let start = InvocationDescriptorHeader::BYTE_LEN
                        + index * HandleAttachment::BYTE_LEN;
                    bytes[start..start + HandleAttachment::BYTE_LEN]
                        .copy_from_slice(&record.to_le_bytes());
                }
                bytes
            }
        }

        impl ObjectAccess for OrdinaryPairObjects {
            fn current_revocation(
                &self,
                object: ObjectRef,
            ) -> Result<RevocationStamp, KernelStatus> {
                if object == self.address_space {
                    Ok(self.address_space_revocation)
                } else {
                    self.buffers.current_revocation(object)
                }
            }

            fn preflight_final_reference_release(
                &self,
                object: ObjectRef,
                count: u32,
            ) -> Result<(), KernelStatus> {
                if object == self.address_space {
                    (count == 1 && self.published.is_some() && !self.address_space_released)
                        .then_some(())
                        .ok_or(KernelStatus::StalePermit)
                } else {
                    self.buffers.preflight_final_reference_release(object, count)
                }
            }

            fn preflight_generic_ipc_transfer(
                &self,
                object: ObjectRef,
            ) -> Result<(), KernelStatus> {
                if object == self.address_space {
                    Ok(())
                } else {
                    self.buffers.preflight_generic_ipc_transfer(object)
                }
            }

            fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
                self.buffers.buffer_len(object)
            }

            fn read_buffer_exact(
                &self,
                object: ObjectRef,
                output: &mut [u8],
            ) -> Result<(), KernelStatus> {
                self.buffers.read_buffer_exact(object, output)
            }

            fn commit_result_attachment_publication(
                &mut self,
                published: PublishedResultAttachments,
            ) {
                assert_eq!(published.count(), 2);
                assert!(self.published.is_none());
                self.published = Some((published.invocation(), published.count()));
            }

            fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
                if object == self.address_space {
                    Err(KernelStatus::UnsupportedOperation)
                } else {
                    self.buffers.retain(object)
                }
            }

            fn release(&mut self, object: ObjectRef) {
                if object == self.address_space {
                    assert!(self.published.is_some(), "AS release follows actual pair publication");
                    assert!(!self.address_space_released, "AS Move reference releases once");
                    self.address_space_released = true;
                } else {
                    self.buffers.release(object);
                }
            }
        }

        #[test]
        fn prepared_address_space_and_metadata_publish_together_before_take_or_abandon() {
            for abandon_mode in 0..3 {
                let mut endpoints = Endpoints::new();
                let mut waits = Core::new();
                let mut invocations = Invocations::with_audit_capacity_for_test(64, &mut waits);
                let mut replies = Replies::new();
                let mut caller_table = Table::new();
                let mut provider_table = Table::new();
                let mut life = Life::new(crate::lifecycle::NoopPublication::new());
                let caller = start_live(&mut life, 30);
                let provider = start_live(&mut life, 31);
                let (_, caller_endpoint, provider_endpoint) = setup_endpoint(
                    &mut endpoints, &mut waits, &mut caller_table, &mut provider_table, provider, &life);
                let address_space = ObjectRef::new(HandleType::AddressSpace, 3, 5).unwrap();
                let mut objects = OrdinaryPairObjects::new(address_space);
                let key = 0xC0DE;
                let metadata_bytes = objects.metadata(key).encode().unwrap();
                let metadata_object = objects.buffers.mint_buffer(&metadata_bytes).unwrap();
                let address_space_grant = grant(
                    Rights::NONE,
                    Deadline::new(200, 1),
                    objects.address_space_revocation,
                );
                let metadata_grant = grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    objects.buffers.current_revocation(metadata_object).unwrap(),
                );
                let source_as = provider_table.issue(address_space, address_space_grant).unwrap();
                let source_metadata = provider_table.issue(metadata_object, metadata_grant).unwrap();
                let expected_as = *provider_table.resolve(source_as, HandleType::AddressSpace, Rights::NONE).unwrap();
                let expected_metadata = *provider_table.resolve(
                    source_metadata, HandleType::Buffer, crate::capability::BUFFER_READ,
                ).unwrap();
                let descriptor_bytes = OrdinaryPairObjects::descriptor_bytes(
                    source_as, source_metadata, expected_metadata,
                );
                let descriptor_object = objects.buffers.mint_buffer(&descriptor_bytes).unwrap();
                let descriptor_grant = grant(
                    crate::capability::BUFFER_READ,
                    Deadline::new(200, 1),
                    objects.buffers.current_revocation(descriptor_object).unwrap(),
                );
                let descriptor = provider_table.issue(descriptor_object, descriptor_grant).unwrap();
                let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
                let started = ipc.invoke_start(
                    &mut caller_table, &mut provider_table, &mut objects, &Policy, &life,
                    invoke_request(caller, caller_endpoint, 70), Deadline::new(1, 1),
                ).unwrap();
                let invocation_object = caller_table.resolve(
                    started.invocation, HandleType::Invocation, Rights::NONE,
                ).unwrap().object;
                if abandon_mode == 2 {
                    // Drop the final caller observer before Reply result staging starts. The
                    // original Reply reference keeps this exact invocation alive to terminal.
                    ipc.close_invocation_handle(
                        &mut caller_table, &mut objects, started.invocation,
                    ).unwrap();
                    assert!(objects.published.is_none());
                    assert!(!objects.address_space_released);
                }
                let ReceiveResult::Delivered { reply, .. } = ipc.receive(
                    &mut provider_table, &mut objects, provider_endpoint, provider,
                    Deadline::new(2, 1), RevocationStamp::new(40, 70),
                ).unwrap() else { panic!("Prepared reply must arrive at its original Reply"); };
                let mut prepared = ipc.prepare_reply_attempt(
                    &mut provider_table, &mut caller_table, &mut objects, reply,
                    ReplyRequest {
                        provider,
                        now: Deadline::new(3, 1),
                        provider_status: 0,
                        inline: [key, MmOrdinaryState::Prepared as u64],
                        descriptor,
                        attachment_count: 2,
                    },
                ).unwrap();
                assert_eq!(prepared.result_publish_count, 2);
                assert!(provider_table.unique_occupied_handle_for_object(address_space).unwrap().is_none());
                assert!(caller_table.unique_occupied_handle_for_object(address_space).unwrap().is_none());
                crate::capability::preflight_exact_result_move_pair(
                    &provider_table, &caller_table, prepared.invocation,
                    [(source_as, expected_as), (source_metadata, expected_metadata)],
                ).unwrap();
                let mut wrong_as = expected_as;
                wrong_as.object = ObjectRef::new(HandleType::AddressSpace, 4, 5).unwrap();
                assert_eq!(crate::capability::preflight_exact_result_move_pair(
                    &provider_table, &caller_table, prepared.invocation,
                    [(source_as, wrong_as), (source_metadata, expected_metadata)],
                ), Err(KernelStatus::StalePermit));
                let parts = source_as.decode().unwrap();
                let stale_as = RawHandle::new(parts.slot, parts.generation + 1, HandleType::AddressSpace).unwrap();
                assert_eq!(crate::capability::preflight_exact_result_move_pair(
                    &provider_table, &caller_table, prepared.invocation,
                    [(stale_as, expected_as), (source_metadata, expected_metadata)],
                ), Err(KernelStatus::StalePermit));
                ipc.revalidate_reply_attempt(&provider_table, &caller_table, &prepared).unwrap();
                ipc.commit_reply_preterminal(&mut provider_table, &mut caller_table, &mut objects, &mut prepared);
                assert_eq!(objects.published, Some((prepared.invocation, 2)));
                let terminal = ipc.commit_reply_terminal(
                    &mut provider_table, &mut caller_table, &mut objects, prepared,
                );
                assert_eq!(terminal.invocation_status, KernelStatus::Success);
                assert_eq!(provider_table.resolve(source_as, HandleType::AddressSpace, Rights::NONE),
                    Err(KernelStatus::StaleHandle));
                if abandon_mode == 2 {
                    assert_eq!(objects.published, Some((invocation_object, 2)));
                    assert!(objects.address_space_released,
                        "unobserved result is synchronously released after publication at terminal commit");
                } else if abandon_mode == 1 {
                    ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation).unwrap();
                    assert!(objects.address_space_released);
                } else {
                    let taken = ipc.take_result(
                        &mut caller_table, &mut objects, started.invocation, Deadline::new(4, 1),
                    ).unwrap();
                    assert_eq!(taken.delivery_status, KernelStatus::Success);
                    assert_eq!(taken.attachment_count, 2);
                    assert_eq!(caller_table.resolve(taken.attachments[0], HandleType::AddressSpace, Rights::NONE)
                        .unwrap().object, address_space);
                    assert_eq!(caller_table.resolve(taken.attachments[1], HandleType::Buffer, crate::capability::BUFFER_READ)
                        .unwrap().object, metadata_object);
                    caller_table.close(taken.attachments[0], &mut objects).unwrap();
                    caller_table.close(taken.attachments[1], &mut objects).unwrap();
                    assert!(objects.address_space_released);
                    ipc.close_invocation_handle(&mut caller_table, &mut objects, started.invocation).unwrap();
                }
                provider_table.close(descriptor, &mut objects).unwrap();
                assert!(objects.published.is_some());
            }
        }

        #[test]
        fn exact_pair_revalidation_rejects_an_extra_result_attachment() {
            let mut source = Table::new();
            let mut target = Table::new();
            let mut objects = OrdinaryPairObjects::new(ObjectRef::new(HandleType::AddressSpace, 3, 5).unwrap());
            let revocation = RevocationStamp::new(71, 3);
            let as_object = objects.address_space;
            let as_cap = grant(Rights::NONE, Deadline::new(200, 1), revocation);
            let as_handle = source.issue(as_object, as_cap).unwrap();
            let metadata_bytes = objects.metadata(7).encode().unwrap();
            let metadata = objects.buffers.mint_buffer(&metadata_bytes).unwrap();
            let buffer_cap = grant(crate::capability::BUFFER_READ, Deadline::new(200, 1),
                objects.buffers.current_revocation(metadata).unwrap());
            let buffer_handle = source.issue(metadata, buffer_cap).unwrap();
            let extra_object = objects.buffers.mint_buffer(&[0xAA]).unwrap();
            let extra_cap = grant(
                crate::capability::BUFFER_READ,
                Deadline::new(200, 1),
                objects.buffers.current_revocation(extra_object).unwrap(),
            );
            let extra_handle = source.issue(extra_object, extra_cap).unwrap();
            let invocation = object(HandleType::Invocation, 91);
            let requests = [
                TransferRequest {
                    source: as_handle,
                    mode: TransferMode::Move,
                    requested: security::GrantBounds::new(
                        Rights::NONE, Deadline::new(0, 0), 0, 0,
                    ),
                },
                TransferRequest { source: buffer_handle, mode: TransferMode::Move, requested: buffer_cap.bounds },
                TransferRequest { source: extra_handle, mode: TransferMode::Move, requested: extra_cap.bounds },
            ];
            let expected_as = *source.resolve(as_handle, HandleType::AddressSpace, Rights::NONE).unwrap();
            let expected_buffer = *source.resolve(buffer_handle, HandleType::Buffer, crate::capability::BUFFER_READ).unwrap();
            crate::capability::prepare_result_attachments(
                &mut source, &mut target, &requests, invocation, &mut objects, Deadline::new(1, 1),
            ).unwrap();
            assert_eq!(crate::capability::preflight_exact_result_move_pair(
                &source, &target, invocation,
                [(as_handle, expected_as), (buffer_handle, expected_buffer)],
            ), Err(KernelStatus::StalePermit));
            crate::capability::abort_result_attachments(&mut source, &mut target, invocation, &mut objects).unwrap();
            assert_eq!(source.resolve(as_handle, HandleType::AddressSpace, Rights::NONE).unwrap().object, as_object);
        }
    }

}
