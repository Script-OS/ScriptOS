//! InvocationHandle 的 typed、generational、可等待内核对象。
//!
//! 这里实现 IPC-1 的最小权威纵切片：调用身份、caller/provider/Endpoint 绑定、
//! deadline、唯一 terminal transition、引用生命周期，以及和唯一 wait core 的连接。
//! Endpoint 队列、ReplyHandle 与 attachment transfer 由 `ipc_core` 在本状态机之上
//! 组合；本模块不重复持有 HandleTable，也不实现 production trap dispatcher。

use crate::capability::{HandleTableSnapshotId, ObjectAccess, ObjectRef};
use crate::lifecycle::{PermitIssuer, SealedCaller};
use crate::wait::{WaitCore, WaitObjectAccess, WaitSourceId, WakeBatch};
use security::{Deadline, RevocationStamp, Rights};
use shared::kernel_abi::{
    HandleType, KernelStatus, OperationId, MAX_DESCRIPTOR_WORDS, MAX_HANDLE_ATTACHMENTS,
    MAX_INLINE_WORDS,
};

/// Invocation interface revision 1 的 rights。位义只属于该 interface。
pub const INVOCATION_WAIT: Rights = Rights::from_bits(1 << 0);
pub const INVOCATION_CANCEL: Rights = Rights::from_bits(1 << 1);
pub const INVOCATION_TAKE_RESULT: Rights = Rights::from_bits(1 << 2);

/// Invocation wait facet 唯一的 readiness bit。
pub const INVOCATION_TERMINAL: u32 = 1 << 0;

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

/// Kernel-minted root audit identity. CallId is arena-local and generational;
/// this sequence is independent and never reused by slot recycling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuditTraceId {
    pub clock_epoch: u32,
    pub sequence: u64,
}

/// Fixed-size delegation provenance. Full hop records belong in the bounded
/// audit stream; an Invocation never carries an unbounded principal array.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DelegationChain {
    pub depth: u8,
    pub parent_call: Option<CallId>,
    pub digest: [u8; 32],
}

/// Immutable context delivered with a request. Every field is minted from
/// kernel authority state before the request becomes visible to the provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallContext {
    pub call: CallId,
    pub origin: SealedCaller,
    pub current_sender: SealedCaller,
    pub caller_table: HandleTableSnapshotId,
    pub invocation_grant: InvocationGrantDigest,
    pub delegation: DelegationChain,
    pub charge_owner: SealedCaller,
    pub audit_trace: AuditTraceId,
    pub deadline: Deadline,
    pub revocation: RevocationStamp,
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
    fn is_well_formed(self) -> bool {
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
    pub caller: SealedCaller,
    pub caller_table: HandleTableSnapshotId,
    pub invocation_grant: InvocationGrantDigest,
    pub provider: ObjectRef,
    pub endpoint: ObjectRef,
    pub endpoint_epoch: u64,
    pub deadline: Deadline,
    pub revocation: RevocationStamp,
    pub request: InvocationRequest,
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
    hasher.update(b"ScriptOS DelegationChain root v1\0");
    hasher.update(&call.slot.to_le_bytes());
    hasher.update(&call.generation.to_le_bytes());
    hasher.update(&audit_trace.clock_epoch.to_le_bytes());
    hasher.update(&audit_trace.sequence.to_le_bytes());
    hash_sealed_caller(&mut hasher, binding.caller);
    hasher.update(&binding.caller_table.bytes());
    hasher.update(&binding.invocation_grant.bytes());
    let digest = *hasher.finalize().as_bytes();
    CallContext {
        call,
        origin: binding.caller,
        current_sender: binding.caller,
        caller_table: binding.caller_table,
        invocation_grant: binding.invocation_grant,
        delegation: DelegationChain {
            depth: 0,
            parent_call: None,
            digest,
        },
        charge_owner: binding.caller,
        audit_trace,
        deadline: binding.deadline,
        revocation: binding.revocation,
    }
}

fn hash_sealed_caller(hasher: &mut blake3::Hasher, caller: SealedCaller) {
    hasher.update(&(caller.process.kind as u16).to_le_bytes());
    hasher.update(&caller.process.slot.to_le_bytes());
    hasher.update(&caller.process.generation.to_le_bytes());
    hasher.update(&caller.user.raw().to_le_bytes());
    hasher.update(&caller.workspace.raw().to_le_bytes());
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
    pub caller: ObjectRef,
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

#[derive(Clone, Copy)]
struct LiveInvocation {
    generation: u32,
    call: CallId,
    context: CallContext,
    provider: ObjectRef,
    endpoint: ObjectRef,
    endpoint_epoch: u64,
    deadline: Deadline,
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
#[derive(Clone, Copy)]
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

pub struct InvocationArena<const N: usize> {
    slots: [InvocationSlot; N],
    next_audit_trace_sequence: u64,
}

impl<const N: usize> InvocationArena<N> {
    pub const fn new() -> Self {
        Self {
            slots: [InvocationSlot::fresh(); N],
            next_audit_trace_sequence: 1,
        }
    }

    pub(crate) fn current_revocation(
        &self,
        object: ObjectRef,
    ) -> Result<RevocationStamp, KernelStatus> {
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
}

impl<const N: usize> Default for InvocationArena<N> {
    fn default() -> Self {
        Self::new()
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

    /// 创建时同时分配 wait source。Invoke 的两个初始引用属于将要发布给 caller 的
    /// InvocationHandle 与 Pending continuation；Send 只有 continuation，因为 caller
    /// 不会得到 InvocationHandle。source pool 耗尽时 arena 不变。
    pub fn create(
        &mut self,
        binding: InvocationBinding,
        now: Deadline,
    ) -> Result<ObjectRef, KernelStatus> {
        validate_typed_ref(binding.caller.process, HandleType::Process)?;
        validate_typed_ref(binding.provider, HandleType::Process)?;
        validate_typed_ref(binding.endpoint, HandleType::Endpoint)?;
        if binding.endpoint_epoch == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if !binding.request.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if binding.deadline.clock_epoch != now.clock_epoch {
            return Err(KernelStatus::ClockEpochMismatch);
        }
        if now.ticks >= binding.deadline.ticks {
            return Err(KernelStatus::DeadlineExceeded);
        }
        if self.arena.next_audit_trace_sequence == 0 {
            return Err(KernelStatus::ResourceExhausted);
        }
        let slot = self
            .arena
            .slots
            .iter()
            .position(|slot| matches!(slot, InvocationSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.arena.slots[slot] {
            InvocationSlot::Vacant { next_generation } => next_generation,
            InvocationSlot::Live(_) | InvocationSlot::Retired => unreachable!(),
        };
        let wait_source = self.waits.create_source()?;
        let call = CallId {
            slot: slot as u32,
            generation,
        };
        let audit_trace = AuditTraceId {
            clock_epoch: now.clock_epoch,
            sequence: self.arena.next_audit_trace_sequence,
        };
        self.arena.next_audit_trace_sequence = self
            .arena
            .next_audit_trace_sequence
            .checked_add(1)
            .unwrap_or(0);
        let context = first_hop_context(call, audit_trace, binding);
        self.arena.slots[slot] = InvocationSlot::Live(LiveInvocation {
            generation,
            call,
            context,
            provider: binding.provider,
            endpoint: binding.endpoint,
            endpoint_epoch: binding.endpoint_epoch,
            deadline: binding.deadline,
            request: binding.request,
            wait_source,
            revocation: binding.revocation,
            references: if binding.expects_reply { 2 } else { 1 },
            expects_reply: binding.expects_reply,
            state: InvocationState::Pending,
            result_taken: false,
        });
        ObjectRef::new(HandleType::Invocation, slot as u32, generation)
            .ok_or(KernelStatus::ResourceExhausted)
    }

    pub fn call_id(&self, object: ObjectRef) -> Result<CallId, KernelStatus> {
        Ok(self.locate(object)?.call)
    }

    pub fn call_context(&self, object: ObjectRef) -> Result<CallContext, KernelStatus> {
        Ok(self.locate(object)?.context)
    }

    pub fn request(&self, object: ObjectRef) -> Result<InvocationRequest, KernelStatus> {
        Ok(self.locate(object)?.request)
    }

    pub fn reply_binding(&self, object: ObjectRef) -> Result<InvocationReplyBinding, KernelStatus> {
        let live = self.locate(object)?;
        Ok(InvocationReplyBinding {
            call: live.call,
            caller: live.context.current_sender.process,
            authority: ReplyAuthority {
                provider: live.provider,
                endpoint: live.endpoint,
                endpoint_epoch: live.endpoint_epoch,
            },
            deadline: live.deadline,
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
        let live = *self.locate(object)?;
        if !live.expects_reply
            || live.provider != authority.provider
            || live.endpoint != authority.endpoint
            || live.endpoint_epoch != authority.endpoint_epoch
        {
            return Err(KernelStatus::OperationDenied);
        }
        let result = deadline_result(live.deadline, now).unwrap_or_else(|| {
            InvocationResult::provider(provider_status, inline, attachment_count)
        });
        self.terminal(object, result)
    }

    /// 权限检查在 HandleTable dispatcher 完成；这里提交 exact Invocation generation
    /// 的唯一 Cancelled terminal transition。
    pub(crate) fn cancel(&mut self, object: ObjectRef) -> Result<WakeBatch<THREADS>, KernelStatus> {
        self.terminal(object, InvocationResult::transport(KernelStatus::Cancelled))
    }

    /// Send 被 exact provider Receive 领取后，入队对象在同一 gate 内进入 Success
    /// terminal。这不是 provider 业务回复，也不接受 payload；Invoke 对象拒绝这条路径。
    pub(crate) fn complete_one_way(
        &mut self,
        object: ObjectRef,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        let live = *self.locate(object)?;
        if live.expects_reply {
            return Err(KernelStatus::OperationDenied);
        }
        self.terminal(object, InvocationResult::transport(KernelStatus::Success))
    }

    /// Composite Receive 在 request attachment 已撤销/死亡、因此永远不能交付时使用。
    /// status 是 kernel-observed transport failure，不接受 provider payload。
    pub(crate) fn fail_transport(
        &mut self,
        object: ObjectRef,
        status: KernelStatus,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        if matches!(
            status,
            KernelStatus::Success | KernelStatus::WouldBlock | KernelStatus::AlreadyCompleted
        ) {
            return Err(KernelStatus::InvalidDescriptor);
        }
        self.terminal(object, InvocationResult::transport(status))
    }

    /// provider Process 死亡事实由 D90/lifecycle authority 送入。所有匹配的 Pending
    /// invocation 在同一 gate 内各终结一次；重复死亡通知不改写既有结果。
    pub(crate) fn provider_died(
        &mut self,
        provider: ObjectRef,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        validate_typed_ref(provider, HandleType::Process)?;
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
            wakes.extend(self.terminal(
                object,
                InvocationResult::transport(KernelStatus::ProviderDead),
            )?);
        }
        Ok(wakes)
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
        let live = *self.locate(object)?;
        if live.state != InvocationState::Pending {
            return Err(KernelStatus::AlreadyCompleted);
        }
        let result = deadline_result(live.deadline, now).ok_or(KernelStatus::WouldBlock)?;
        self.terminal(object, result)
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
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        let live = *self.locate(object)?;
        if live.state != InvocationState::Pending {
            return Err(KernelStatus::AlreadyCompleted);
        }

        // 首次 terminal publish 把 source sequence 从 0 推到 1；所有可失败验证均已
        // 在此前完成。联合 gate 使 waiter 不会观察到“ready 但对象仍 Pending”。
        let mut wakes = self
            .waits
            .publish_readiness(live.wait_source, INVOCATION_TERMINAL)?;
        let slot = object.slot as usize;
        let mut terminal = live;
        terminal.state = InvocationState::Terminal(result);
        terminal.references = terminal
            .references
            .checked_sub(1)
            .expect("Pending invocation owns continuation reference");
        self.arena.slots[slot] = InvocationSlot::Live(terminal);

        if terminal.references == 0 {
            wakes.extend(self.destroy_zero_ref(slot)?);
        }
        Ok(wakes)
    }

    /// InvokeStart/Send 的 Endpoint queue 尚未发布时使用。只允许回滚刚创建、仍
    /// Pending、且从未暴露 WaitSource 的对象。Invoke 此时 references=2，Send 为 1。
    pub(crate) fn abort_unpublished_create(
        &mut self,
        object: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let live = *self.locate(object)?;
        let unpublished_refs = if live.expects_reply { 2 } else { 1 };
        if live.state != InvocationState::Pending || live.references != unpublished_refs {
            return Err(KernelStatus::OperationDenied);
        }
        let slot = object.slot as usize;
        let wakes = self.waits.destroy_source(live.wait_source)?;
        debug_assert!(wakes.as_slice().is_empty());
        self.arena.slots[slot] = if live.generation == u32::MAX {
            InvocationSlot::Retired
        } else {
            InvocationSlot::Vacant {
                next_generation: live.generation + 1,
            }
        };
        Ok(())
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
        Ok(self.locate(object)?.revocation)
    }

    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        self.locate(object)?;
        Err(KernelStatus::WrongHandleType)
    }

    fn read_buffer_exact(&self, object: ObjectRef, _output: &mut [u8]) -> Result<(), KernelStatus> {
        self.locate(object)?;
        Err(KernelStatus::WrongHandleType)
    }

    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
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
            let wakes = self
                .destroy_zero_ref(slot)
                .expect("exact zero-ref invocation must own a live wait source");
            debug_assert!(wakes.as_slice().is_empty());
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
    use crate::wait::{ThreadKey, WaitCommit, WaitSpec, WaitStart};

    type Arena = InvocationArena<4>;
    type Core = WaitCore<4, 8, 8>;

    fn object(kind: HandleType, slot: u32) -> ObjectRef {
        ObjectRef::new(kind, slot, 1).unwrap()
    }

    fn revocation() -> RevocationStamp {
        RevocationStamp::new(9, 1)
    }

    fn sealed(process: ObjectRef) -> SealedCaller {
        use crate::lifecycle::{
            AssemblyRevision, PackageInstanceId, PermitIssuer, UserId, WorkspaceId,
        };
        SealedCaller {
            process,
            user: UserId::new(1).unwrap(),
            workspace: WorkspaceId::new(2).unwrap(),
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
            caller: sealed(caller),
            caller_table: crate::capability::HandleTable::<1>::new().snapshot_id(),
            invocation_grant: InvocationGrantDigest::from_authority([0xA5; 32]),
            provider,
            endpoint,
            endpoint_epoch,
            deadline,
            revocation: revocation(),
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

    #[test]
    fn exact_reply_wakes_once_and_inline_result_survives_duplicate_handles() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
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
        let invocation = authority
            .create(
                binding(caller, provider, endpoint, 7, Deadline::new(100, 4)),
                Deadline::new(1, 4),
            )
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
        assert_eq!(
            authority.waits.commit_wait(wait, Deadline::new(2, 4)),
            Ok(WaitCommit::Waiting)
        );

        assert_eq!(
            authority
                .reply(
                    invocation,
                    reply_authority(provider, endpoint, 7),
                    Deadline::new(10, 4),
                    12,
                    [0xAA, 0xBB],
                    0,
                )
                .unwrap()
                .as_slice(),
            &[wait]
        );
        let expected = InvocationResult::provider(12, [0xAA, 0xBB], 0);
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
    fn root_call_context_is_immutable_and_trace_survives_slot_reuse() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let expected = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);

        let first = authority.create(expected, Deadline::new(1, 6)).unwrap();
        let first_context = authority.call_context(first).unwrap();
        assert_eq!(first_context.call, authority.call_id(first).unwrap());
        assert_eq!(first_context.origin, expected.caller);
        assert_eq!(first_context.current_sender, expected.caller);
        assert_eq!(first_context.charge_owner, expected.caller);
        assert_eq!(first_context.caller_table, expected.caller_table);
        assert_eq!(first_context.invocation_grant, expected.invocation_grant);
        assert_eq!(first_context.delegation.depth, 0);
        assert_eq!(first_context.delegation.parent_call, None);
        assert_ne!(first_context.delegation.digest, [0; 32]);
        assert_eq!(first_context.audit_trace.clock_epoch, 6);
        assert_eq!(first_context.audit_trace.sequence, 1);

        authority.cancel(first).unwrap();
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
    fn audit_trace_sequence_exhaustion_fails_closed_without_wrap() {
        let mut arena = Arena::new();
        arena.next_audit_trace_sequence = u64::MAX;
        let mut waits = Core::new();
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let expected = binding(caller, provider, endpoint, 9, Deadline::new(100, 6));
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);

        let last = authority.create(expected, Deadline::new(1, 6)).unwrap();
        assert_eq!(
            authority.call_context(last).unwrap().audit_trace.sequence,
            u64::MAX
        );
        assert_eq!(
            authority.create(expected, Deadline::new(2, 6)),
            Err(KernelStatus::ResourceExhausted)
        );
    }

    #[test]
    fn closing_last_user_handle_does_not_cancel_pending_work() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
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
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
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

        authority.cancel(cancelled).unwrap();
        assert_eq!(
            authority.result(cancelled).unwrap().transport,
            KernelStatus::Cancelled
        );
        assert_eq!(
            authority.cancel(cancelled),
            Err(KernelStatus::AlreadyCompleted)
        );
        authority
            .expire_if_due(expired, Deadline::new(20, 5))
            .unwrap();
        assert_eq!(
            authority.result(expired).unwrap().transport,
            KernelStatus::DeadlineExceeded
        );
        authority.provider_died(provider).unwrap();
        assert_eq!(
            authority.result(dead).unwrap().transport,
            KernelStatus::ProviderDead
        );
        assert_eq!(
            authority.result(cancelled).unwrap().transport,
            KernelStatus::Cancelled
        );

        authority.release(cancelled);
        authority.release(expired);
        authority.release(dead);
    }

    #[test]
    fn forged_reply_context_and_missing_wait_right_are_effect_free() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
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
        authority.provider_died(provider).unwrap();
        assert_eq!(authority.result(invocation), Err(KernelStatus::StaleHandle));
    }

    #[test]
    fn one_way_create_holds_only_continuation_and_cannot_be_replied() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let caller = object(HandleType::Process, 1);
        let provider = object(HandleType::Process, 2);
        let endpoint = object(HandleType::Endpoint, 3);
        let mut authority = InvocationAuthority::new(&mut arena, &mut waits);
        let mut send = binding(caller, provider, endpoint, 3, Deadline::new(50, 2));
        send.expects_reply = false;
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
        assert_eq!(
            authority.reference_count(invocation),
            Err(KernelStatus::StaleHandle)
        );

        let mut live = binding(caller, provider, endpoint, 4, Deadline::new(50, 2));
        live.expects_reply = false;
        let queued = authority.create(live, Deadline::new(1, 2)).unwrap();
        authority.retain(queued).unwrap();
        assert!(authority
            .complete_one_way(queued)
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
}
