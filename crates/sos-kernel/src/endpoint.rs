//! EndpointHandle 的 unpublished/published/epoch 与 bounded receive queue 机制。
//!
//! Endpoint 队列只保存 exact generational Invocation ObjectRef，不保存 payload 自报
//! sender/PID。组合层 publish 必须消费 assembler/BootServiceSet 密封的
//! [`PublicationPermitId`]；生产路径不存在省略 exact policy seal 的直接发布入口。

use crate::capability::{ObjectAccess, ObjectRef};
use crate::invocation::PolicySetDigest;
use crate::invocation_policy::{InvocationPolicyRegistry, PolicySetSeal};
use crate::lifecycle::{
    BootRootLaunchDraft, BoundExecutionContext, CallerIdentityAccess, ExecutionSubject,
    PermitIssuer, SealedCaller,
};
use crate::wait::{WaitCore, WaitObjectAccess, WaitSourceId, WakeBatch};
use security::{RevocationStamp, Rights};
pub use shared::kernel_abi::ENDPOINT_REQUEST_AVAILABLE;
use shared::kernel_abi::{
    HandleType, KernelStatus, RawHandle, ENDPOINT_RIGHT_INVOKE, ENDPOINT_RIGHT_RECEIVE,
    ENDPOINT_RIGHT_SEND, ENDPOINT_RIGHT_WAIT_RECEIVE,
};

/// Endpoint interface revision 1 rights。位义不跨 interface 复用。
pub const ENDPOINT_INVOKE: Rights = Rights::from_bits(ENDPOINT_RIGHT_INVOKE);
pub const ENDPOINT_SEND: Rights = Rights::from_bits(ENDPOINT_RIGHT_SEND);
pub const ENDPOINT_RECEIVE: Rights = Rights::from_bits(ENDPOINT_RIGHT_RECEIVE);
pub const ENDPOINT_WAIT_RECEIVE: Rights = Rights::from_bits(ENDPOINT_RIGHT_WAIT_RECEIVE);

/// IPC manager 在验证 AssemblyRevision 后交给内核的不可变 publication fact。
///
/// 该结构只能由 [`PublicationPermitArena`] 密封后交给可信内核组合
/// 路径消费；它不是 ABI descriptor。`operation_set_id` 和 `invocation_policy_id`
/// 指向同一 boot generation 内已验证、不可变的控制面事实，零值拒绝。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndpointPublication {
    pub package_instance_id: [u64; 2],
    pub workspace_id: [u64; 2],
    pub interface_id: [u64; 2],
    pub interface_revision: u32,
    pub operation_set_id: u64,
    pub invocation_policy_id: u64,
}

impl EndpointPublication {
    pub(crate) fn is_well_formed(self) -> bool {
        self.package_instance_id != [0; 2]
            && self.workspace_id != [0; 2]
            && self.interface_id != [0; 2]
            && self.interface_revision != 0
            && self.operation_set_id != 0
            && self.invocation_policy_id != 0
    }

    fn matches_caller(self, caller: SealedCaller) -> bool {
        wide_id_matches(self.workspace_id, caller.workspace.workspace.raw())
            && wide_id_matches(self.package_instance_id, caller.package_instance.raw())
    }

    fn matches_boot_context(self, context: BoundExecutionContext) -> bool {
        context.process.kind == HandleType::Process
            && wide_id_matches(self.workspace_id, context.workspace.workspace.raw())
            && wide_id_matches(self.package_instance_id, context.package_instance.raw())
    }
}

fn wide_id_matches(wide: [u64; 2], id: u64) -> bool {
    wide[0] == id && wide[1] == 0
}

/// 发布入口 trampoline 的不透明事实编号。零值拒绝；不是用户 VA。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrampolineId(u64);

impl TrampolineId {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 {
            None
        } else {
            Some(Self(raw))
        }
    }
}

#[derive(Clone, Copy)]
#[allow(dead_code)]
enum PublicationPermitSlot {
    Vacant {
        next_generation: u32,
    },
    Prepared {
        generation: u32,
        issuer: PermitIssuer,
        provider: ObjectRef,
        endpoint: ObjectRef,
        publication: EndpointPublication,
        policy_set: PolicySetSeal,
        #[allow(dead_code)]
        trampoline: TrampolineId,
    },
    Consumed {
        generation: u32,
        endpoint_epoch: u64,
    },
    Retired,
}

impl PublicationPermitSlot {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

/// 一次性 endpoint publication permit 的身份。issuer 只能是 Assembler 或
/// BootServiceSet。
///
/// 私有 generational id，不是公共 handle：不进入 HandleTable、不占用
/// `shared` 的 HandleType 空间，与 StartPermit 无法错型调用。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PublicationPermitId {
    slot: u32,
    generation: u32,
}

impl PublicationPermitId {
    const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { slot, generation })
        }
    }
}

pub struct PublicationPermitArena<const N: usize> {
    slots: [PublicationPermitSlot; N],
}

/// Boot provider publication 的 effect-free plan。它固定一次性 permit generation 与
/// unpublished Endpoint epoch；commit 只增加 internal publication reference、切换状态并
/// 消费 permit，不再查询 lifecycle identity 或执行任何可失败检查。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "boot endpoint publication must commit inside provider StartCommit"]
pub(crate) struct PreparedBootEndpointPublication {
    permit: PublicationPermitId,
    permit_generation: u32,
    endpoint: ObjectRef,
    provider: ObjectRef,
    publication: EndpointPublication,
    policy_set_digest: PolicySetDigest,
    endpoint_epoch: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BootPublicationPermitRecord {
    pub(crate) permit: PublicationPermitId,
    pub(crate) endpoint: ObjectRef,
    pub(crate) generation: u32,
}

impl<const N: usize> PublicationPermitArena<N> {
    pub const fn new() -> Self {
        Self {
            slots: [PublicationPermitSlot::fresh(); N],
        }
    }

    pub fn seal<I: CallerIdentityAccess, const POLICY_SETS: usize, const POLICY_RULES: usize>(
        &mut self,
        identities: &I,
        policies: &InvocationPolicyRegistry<POLICY_SETS, POLICY_RULES>,
        issuer: PermitIssuer,
        provider: ObjectRef,
        endpoint: ObjectRef,
        publication: EndpointPublication,
        policy_set: PolicySetSeal,
        trampoline: TrampolineId,
    ) -> Result<PublicationPermitId, KernelStatus> {
        if !publication.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        if endpoint.kind != HandleType::Endpoint {
            return Err(KernelStatus::WrongHandleType);
        }
        let caller = identities.sealed_caller(provider)?;
        if caller.process != provider || !publication.matches_caller(caller) {
            return Err(KernelStatus::OperationDenied);
        }
        if caller.issuer != issuer {
            return Err(KernelStatus::StalePermit);
        }
        policies
            .validate_seal(policy_set, issuer, publication)
            .map_err(|_| KernelStatus::StalePermit)?;
        self.insert_prepared(
            issuer,
            provider,
            endpoint,
            publication,
            policy_set,
            trampoline,
        )
    }

    /// Seal one boot provider publication while its exact lifecycle draft is still unpublished.
    /// The move-only draft, rather than a caller-supplied context or a synthetic Live identity,
    /// supplies Process/package/workspace and BootGeneration issuer facts.
    pub(crate) fn seal_boot<const POLICY_SETS: usize, const POLICY_RULES: usize>(
        &mut self,
        draft: &BootRootLaunchDraft,
        policies: &InvocationPolicyRegistry<POLICY_SETS, POLICY_RULES>,
        endpoint: ObjectRef,
        publication: EndpointPublication,
        policy_set: PolicySetSeal,
        trampoline: TrampolineId,
    ) -> Result<PublicationPermitId, KernelStatus> {
        if !publication.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        validate_ref(endpoint, HandleType::Endpoint)?;
        let context = draft.context();
        if context.process != draft.process() || !publication.matches_boot_context(context) {
            return Err(KernelStatus::OperationDenied);
        }
        let issuer = PermitIssuer::BootServiceSet {
            generation: draft.boot_generation(),
        };
        policies
            .validate_seal(policy_set, issuer, publication)
            .map_err(|_| KernelStatus::StalePermit)?;
        self.insert_prepared(
            issuer,
            draft.process(),
            endpoint,
            publication,
            policy_set,
            trampoline,
        )
    }

    fn insert_prepared(
        &mut self,
        issuer: PermitIssuer,
        provider: ObjectRef,
        endpoint: ObjectRef,
        publication: EndpointPublication,
        policy_set: PolicySetSeal,
        trampoline: TrampolineId,
    ) -> Result<PublicationPermitId, KernelStatus> {
        let slot = self
            .slots
            .iter()
            .position(|item| matches!(item, PublicationPermitSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.slots[slot] {
            PublicationPermitSlot::Vacant { next_generation } => next_generation,
            _ => unreachable!("selected publication permit slot must be vacant"),
        };
        self.slots[slot] = PublicationPermitSlot::Prepared {
            generation,
            issuer,
            provider,
            endpoint,
            publication,
            policy_set,
            trampoline,
        };
        PublicationPermitId::new(slot as u32, generation).ok_or(KernelStatus::ResourceExhausted)
    }

    /// Return an unpublished boot permit to the arena. The exact provider/Endpoint binding is
    /// rechecked before the permit generation advances, so rollback cannot cancel a sibling
    /// provider's publication authority.
    pub(crate) fn abort_prepared(
        &mut self,
        permit: PublicationPermitId,
        endpoint: ObjectRef,
        provider: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let generation = self.preflight_abort_prepared(permit, endpoint, provider)?;
        self.commit_abort_prepared(permit, generation);
        Ok(())
    }

    pub(crate) fn preflight_abort_prepared(
        &self,
        permit: PublicationPermitId,
        endpoint: ObjectRef,
        provider: ObjectRef,
    ) -> Result<u32, KernelStatus> {
        self.prepared(permit, endpoint, provider)
            .map(|(_, _, _, generation)| generation)
    }

    pub(crate) fn commit_abort_prepared(&mut self, permit: PublicationPermitId, generation: u32) {
        let slot = permit.slot as usize;
        assert!(matches!(
            self.slots[slot],
            PublicationPermitSlot::Prepared {
                generation: found,
                ..
            } if found == generation && generation == permit.generation
        ));
        self.slots[slot] = match generation.checked_add(1) {
            Some(next_generation) => PublicationPermitSlot::Vacant { next_generation },
            None => PublicationPermitSlot::Retired,
        };
    }

    fn prepared(
        &self,
        permit: PublicationPermitId,
        endpoint: ObjectRef,
        provider: ObjectRef,
    ) -> Result<(EndpointPublication, PermitIssuer, PolicySetSeal, u32), KernelStatus> {
        let slot = permit.slot as usize;
        if slot >= N {
            return Err(KernelStatus::InvalidHandle);
        }
        match self.slots[slot] {
            PublicationPermitSlot::Vacant { next_generation: 1 } => {
                Err(KernelStatus::InvalidHandle)
            }
            PublicationPermitSlot::Vacant { .. } | PublicationPermitSlot::Retired => {
                Err(KernelStatus::StaleHandle)
            }
            PublicationPermitSlot::Consumed {
                generation,
                endpoint_epoch,
            } if generation == permit.generation => {
                let _ = endpoint_epoch;
                Err(KernelStatus::AlreadyCompleted)
            }
            PublicationPermitSlot::Prepared {
                generation,
                issuer,
                provider: sealed_provider,
                endpoint: sealed_endpoint,
                publication,
                policy_set,
                ..
            } if generation == permit.generation => {
                if sealed_provider != provider || sealed_endpoint != endpoint {
                    Err(KernelStatus::StalePermit)
                } else {
                    Ok((publication, issuer, policy_set, generation))
                }
            }
            _ => Err(KernelStatus::StaleHandle),
        }
    }

    fn prepared_boot(
        &self,
        permit: PublicationPermitId,
        endpoint: ObjectRef,
        provider: ObjectRef,
        context: BoundExecutionContext,
    ) -> Result<(EndpointPublication, PolicySetDigest, u32), KernelStatus> {
        let (publication, issuer, policy_set, generation) =
            self.prepared(permit, endpoint, provider)?;
        let ExecutionSubject::BootRoot {
            generation: boot_generation,
            ..
        } = context.subject
        else {
            return Err(KernelStatus::OperationDenied);
        };
        if context.process != provider
            || issuer
                != (PermitIssuer::BootServiceSet {
                    generation: boot_generation,
                })
            || !publication.matches_boot_context(context)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok((publication, policy_set.digest(), generation))
    }

    /// Snapshot every still-prepared publication permit owned by one exact boot provider. The
    /// composite must compare this authority-owned set with the Endpoint objects in the
    /// lifecycle-preflighted BootStaged table before either publication or terminal cleanup.
    pub(crate) fn prepared_boot_provider_records(
        &self,
        provider: ObjectRef,
        context: BoundExecutionContext,
    ) -> Result<([Option<BootPublicationPermitRecord>; N], usize), KernelStatus> {
        let ExecutionSubject::BootRoot {
            generation: boot_generation,
            ..
        } = context.subject
        else {
            return Err(KernelStatus::OperationDenied);
        };
        if context.process != provider {
            return Err(KernelStatus::OperationDenied);
        }
        let mut records = [None; N];
        let mut count = 0usize;
        for (slot, state) in self.slots.iter().copied().enumerate() {
            let PublicationPermitSlot::Prepared {
                generation,
                issuer,
                provider: found_provider,
                endpoint,
                publication,
                ..
            } = state
            else {
                continue;
            };
            if found_provider != provider {
                continue;
            }
            if issuer
                != (PermitIssuer::BootServiceSet {
                    generation: boot_generation,
                })
                || !publication.matches_boot_context(context)
            {
                return Err(KernelStatus::StalePermit);
            }
            let permit = PublicationPermitId::new(slot as u32, generation)
                .ok_or(KernelStatus::StalePermit)?;
            records[count] = Some(BootPublicationPermitRecord {
                permit,
                endpoint,
                generation,
            });
            count += 1;
        }
        Ok((records, count))
    }

    fn consumed_epoch(&self, permit: PublicationPermitId) -> Result<u64, KernelStatus> {
        let slot = permit.slot as usize;
        match self.slots.get(slot) {
            Some(PublicationPermitSlot::Consumed {
                generation,
                endpoint_epoch,
            }) if *generation == permit.generation => Ok(*endpoint_epoch),
            _ => Err(KernelStatus::StaleHandle),
        }
    }

    fn mark_consumed(&mut self, permit: PublicationPermitId, generation: u32, endpoint_epoch: u64) {
        self.slots[permit.slot as usize] = PublicationPermitSlot::Consumed {
            generation,
            endpoint_epoch,
        };
    }
}

impl<const N: usize> Default for PublicationPermitArena<N> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EndpointState {
    Unpublished,
    Published {
        publication: EndpointPublication,
        policy_set_digest: PolicySetDigest,
    },
    /// Provider death has won publication and receive, but queued Invocation references are
    /// retained until their terminal/resource cleanup has completed. This is a durable retry
    /// point for D90; it is externally indistinguishable from `Dead`.
    Closing,
    Dead,
}

#[derive(Clone, Copy)]
struct LiveEndpoint<const QUEUE: usize> {
    generation: u32,
    provider: ObjectRef,
    endpoint_epoch: u64,
    revocation: RevocationStamp,
    wait_source: WaitSourceId,
    source_live: bool,
    references: u32,
    queue_capacity: usize,
    state: EndpointState,
    queue: [Option<ObjectRef>; QUEUE],
    queue_head: usize,
    queue_len: usize,
}

#[derive(Clone, Copy)]
enum EndpointSlot<const QUEUE: usize> {
    Vacant { next_generation: u32 },
    Live(LiveEndpoint<QUEUE>),
    Retired,
}

impl<const QUEUE: usize> EndpointSlot<QUEUE> {
    const fn fresh() -> Self {
        Self::Vacant { next_generation: 1 }
    }
}

pub struct EndpointArena<const N: usize, const QUEUE: usize> {
    slots: [EndpointSlot<QUEUE>; N],
}

impl<const N: usize, const QUEUE: usize> EndpointArena<N, QUEUE> {
    pub const fn new() -> Self {
        assert!(QUEUE > 0);
        Self {
            slots: [EndpointSlot::fresh(); N],
        }
    }

    pub(crate) fn current_revocation(
        &self,
        endpoint: ObjectRef,
    ) -> Result<RevocationStamp, KernelStatus> {
        validate_ref(endpoint, HandleType::Endpoint)?;
        match self.slots.get(endpoint.slot as usize) {
            Some(EndpointSlot::Live(live)) if live.generation == endpoint.generation => {
                Ok(live.revocation)
            }
            Some(EndpointSlot::Live(_))
            | Some(EndpointSlot::Vacant { .. })
            | Some(EndpointSlot::Retired) => Err(KernelStatus::StaleHandle),
            None => Err(KernelStatus::InvalidHandle),
        }
    }

    pub(crate) fn resolve_wait_source(
        &self,
        endpoint: ObjectRef,
        granted_rights: Rights,
        interests: u32,
    ) -> Result<WaitSourceId, KernelStatus> {
        validate_ref(endpoint, HandleType::Endpoint)?;
        let live = match self.slots.get(endpoint.slot as usize) {
            Some(EndpointSlot::Live(live)) if live.generation == endpoint.generation => live,
            Some(EndpointSlot::Live(_))
            | Some(EndpointSlot::Vacant { .. })
            | Some(EndpointSlot::Retired) => return Err(KernelStatus::StaleHandle),
            None => return Err(KernelStatus::InvalidHandle),
        };
        match live.state {
            EndpointState::Published { .. } => {}
            EndpointState::Unpublished => return Err(KernelStatus::OperationDenied),
            EndpointState::Closing | EndpointState::Dead => return Err(KernelStatus::ProviderDead),
        }
        if !granted_rights.contains(ENDPOINT_RECEIVE)
            || !granted_rights.contains(ENDPOINT_WAIT_RECEIVE)
        {
            return Err(KernelStatus::OperationDenied);
        }
        if interests == 0 || interests & !ENDPOINT_REQUEST_AVAILABLE != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(live.wait_source)
    }
}

impl<const N: usize, const QUEUE: usize> Default for EndpointArena<N, QUEUE> {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct EndpointEnqueue<const THREADS: usize> {
    pub wakes: WakeBatch<THREADS>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct EndpointReceive<const THREADS: usize> {
    pub invocation: ObjectRef,
    pub wakes: WakeBatch<THREADS>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EndpointRoute {
    pub provider: ObjectRef,
    pub endpoint_epoch: u64,
    pub publication: EndpointPublication,
    pub(crate) policy_set_digest: PolicySetDigest,
}

/// `provider_died` 的结果必须在同一个外层 IPC/lifecycle gate 中消费：每个 drained
/// invocation 都要进入其唯一 ProviderDead terminal transition，之后才能释放 gate。
#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub struct EndpointDeath<const QUEUE: usize, const THREADS: usize> {
    invocations: [Option<ObjectRef>; QUEUE],
    count: usize,
    pub wakes: WakeBatch<THREADS>,
}

impl<const QUEUE: usize, const THREADS: usize> EndpointDeath<QUEUE, THREADS> {
    pub fn invocations(&self) -> &[Option<ObjectRef>] {
        &self.invocations[..self.count]
    }

    pub fn count(&self) -> usize {
        self.count
    }
}

/// Endpoint arena 与唯一 WaitCore 的联合 authority gate。
pub struct EndpointAuthority<
    'a,
    const ENDPOINTS: usize,
    const QUEUE: usize,
    const THREADS: usize,
    const SOURCES: usize,
    const REGISTRATIONS: usize,
> {
    arena: &'a mut EndpointArena<ENDPOINTS, QUEUE>,
    waits: &'a mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
}

impl<
        'a,
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    > EndpointAuthority<'a, ENDPOINTS, QUEUE, THREADS, SOURCES, REGISTRATIONS>
{
    pub fn new(
        arena: &'a mut EndpointArena<ENDPOINTS, QUEUE>,
        waits: &'a mut WaitCore<THREADS, SOURCES, REGISTRATIONS>,
    ) -> Self {
        Self { arena, waits }
    }

    /// Borrow the unique wait mechanism while the outer boot/IPC composite already owns this
    /// Endpoint authority. This does not expose a second authority: it only lets another typed
    /// arena preflight and commit readiness in the same exclusive gate.
    pub(crate) fn wait_core_mut(&mut self) -> &mut WaitCore<THREADS, SOURCES, REGISTRATIONS> {
        self.waits
    }

    /// provider 创建 unpublished endpoint。唯一初始引用属于 provider-side root
    /// handle；publication 成功后内核再持有一个独立引用。
    pub fn create_unpublished(
        &mut self,
        provider: ObjectRef,
        queue_capacity: u32,
    ) -> Result<ObjectRef, KernelStatus> {
        validate_ref(provider, HandleType::Process)?;
        let queue_capacity = usize::try_from(queue_capacity)
            .ok()
            .filter(|capacity| (1..=QUEUE).contains(capacity))
            .ok_or(KernelStatus::InvalidDescriptor)?;
        let slot = self
            .arena
            .slots
            .iter()
            .position(|slot| matches!(slot, EndpointSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let generation = match self.arena.slots[slot] {
            EndpointSlot::Vacant { next_generation } => next_generation,
            EndpointSlot::Live(_) | EndpointSlot::Retired => unreachable!(),
        };
        let endpoint = ObjectRef::new(HandleType::Endpoint, slot as u32, generation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let revocation_authority =
            RawHandle::new(endpoint.slot, endpoint.generation, endpoint.kind)
                .map(RawHandle::raw)
                .ok_or(KernelStatus::ResourceExhausted)?;
        let wait_source = self.waits.create_source()?;
        self.arena.slots[slot] = EndpointSlot::Live(LiveEndpoint {
            generation,
            provider,
            endpoint_epoch: 1,
            revocation: RevocationStamp::new(revocation_authority, 1),
            wait_source,
            source_live: true,
            references: 1,
            queue_capacity,
            state: EndpointState::Unpublished,
            queue: [None; QUEUE],
            queue_head: 0,
            queue_len: 0,
        });
        Ok(endpoint)
    }

    fn publish_bound(
        &mut self,
        endpoint: ObjectRef,
        provider: ObjectRef,
        publication: EndpointPublication,
        policy_set_digest: PolicySetDigest,
    ) -> Result<u64, KernelStatus> {
        let live = *self.locate(endpoint)?;
        if live.provider != provider {
            return Err(KernelStatus::OperationDenied);
        }
        if live.state != EndpointState::Unpublished {
            return Err(KernelStatus::AlreadyCompleted);
        }
        if !publication.is_well_formed() {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let mut published = live;
        published.references = published
            .references
            .checked_add(1)
            .ok_or(KernelStatus::ResourceExhausted)?;
        published.state = EndpointState::Published {
            publication,
            policy_set_digest,
        };
        self.arena.slots[endpoint.slot as usize] = EndpointSlot::Live(published);
        Ok(published.endpoint_epoch)
    }

    /// Mechanism-only fixture. Production has no publication path that can omit a
    /// registry-issued `PolicySetSeal`.
    #[cfg(test)]
    pub(crate) fn publish_fixture(
        &mut self,
        endpoint: ObjectRef,
        provider: ObjectRef,
        publication: EndpointPublication,
    ) -> Result<u64, KernelStatus> {
        self.publish_bound(
            endpoint,
            provider,
            publication,
            PolicySetDigest::from_authority([0xA5; 32]),
        )
    }

    /// 消费一次性 publication permit 并发布 endpoint。重复消费返回原 epoch。
    pub fn publish_with_permit<I: CallerIdentityAccess, const PERMITS: usize>(
        &mut self,
        permits: &mut PublicationPermitArena<PERMITS>,
        identities: &I,
        permit: PublicationPermitId,
        endpoint: ObjectRef,
        provider: ObjectRef,
    ) -> Result<u64, KernelStatus> {
        if let Ok(epoch) = permits.consumed_epoch(permit) {
            return Ok(epoch);
        }
        let (publication, issuer, policy_set, generation) =
            permits.prepared(permit, endpoint, provider)?;
        let caller = identities.sealed_caller(provider)?;
        if caller.issuer != issuer || !publication.matches_caller(caller) {
            return Err(KernelStatus::OperationDenied);
        }
        let epoch = self.publish_bound(endpoint, provider, publication, policy_set.digest())?;
        permits.mark_consumed(permit, generation, epoch);
        Ok(epoch)
    }

    /// Provider boot StartCommit 的 effect-free endpoint half。permit 在 source lease 仍受
    /// 保护时已经由 exact [`BootRootLaunchDraft`] 密封；这里用同一 draft context 再核对
    /// provider/BootGeneration，并固定 Endpoint 当前 unpublished epoch 与 reference capacity。
    pub(crate) fn preflight_boot_publication<const PERMITS: usize>(
        &self,
        permits: &PublicationPermitArena<PERMITS>,
        permit: PublicationPermitId,
        endpoint: ObjectRef,
        provider: ObjectRef,
        context: BoundExecutionContext,
    ) -> Result<PreparedBootEndpointPublication, KernelStatus> {
        let (publication, policy_set_digest, permit_generation) =
            permits.prepared_boot(permit, endpoint, provider, context)?;
        let live = self.locate(endpoint)?;
        if live.provider != provider {
            return Err(KernelStatus::OperationDenied);
        }
        if live.state != EndpointState::Unpublished {
            return Err(KernelStatus::AlreadyCompleted);
        }
        if !publication.is_well_formed() || live.references == u32::MAX {
            return Err(KernelStatus::ResourceExhausted);
        }
        Ok(PreparedBootEndpointPublication {
            permit,
            permit_generation,
            endpoint,
            provider,
            publication,
            policy_set_digest,
            endpoint_epoch: live.endpoint_epoch,
        })
    }

    pub(crate) fn is_boot_provider(
        &self,
        endpoint: ObjectRef,
        provider: ObjectRef,
    ) -> Result<bool, KernelStatus> {
        Ok(self.locate(endpoint)?.provider == provider)
    }

    /// [`Self::preflight_boot_publication`] 后的不可失败 half。调用方必须持有与 provider
    /// lifecycle/ledger 相同的 mutation gate；Endpoint 在 Process 可调度以前变为 Published。
    pub(crate) fn commit_boot_publication<const PERMITS: usize>(
        &mut self,
        permits: &mut PublicationPermitArena<PERMITS>,
        plan: PreparedBootEndpointPublication,
    ) {
        let live = *self
            .locate(plan.endpoint)
            .expect("boot endpoint preflight fixed exact Endpoint generation");
        assert_eq!(live.provider, plan.provider);
        assert_eq!(live.state, EndpointState::Unpublished);
        assert_eq!(live.endpoint_epoch, plan.endpoint_epoch);
        let mut published = live;
        published.references = published
            .references
            .checked_add(1)
            .expect("boot endpoint preflight fixed reference capacity");
        published.state = EndpointState::Published {
            publication: plan.publication,
            policy_set_digest: plan.policy_set_digest,
        };
        self.arena.slots[plan.endpoint.slot as usize] = EndpointSlot::Live(published);
        permits.mark_consumed(plan.permit, plan.permit_generation, plan.endpoint_epoch);
    }

    pub fn publication(&self, endpoint: ObjectRef) -> Result<EndpointPublication, KernelStatus> {
        match self.locate(endpoint)?.state {
            EndpointState::Published { publication, .. } => Ok(publication),
            EndpointState::Unpublished => Err(KernelStatus::OperationDenied),
            EndpointState::Closing | EndpointState::Dead => Err(KernelStatus::ProviderDead),
        }
    }

    pub fn endpoint_epoch(&self, endpoint: ObjectRef) -> Result<u64, KernelStatus> {
        Ok(self.locate(endpoint)?.endpoint_epoch)
    }

    pub fn provider_endpoints(
        &self,
        provider: ObjectRef,
    ) -> Result<([Option<ObjectRef>; ENDPOINTS], usize), KernelStatus> {
        validate_ref(provider, HandleType::Process)?;
        let mut endpoints = [None; ENDPOINTS];
        let mut count = 0;
        for (slot, state) in self.arena.slots.iter().enumerate() {
            let EndpointSlot::Live(live) = state else {
                continue;
            };
            if live.provider != provider
                || matches!(live.state, EndpointState::Closing | EndpointState::Dead)
            {
                continue;
            }
            endpoints[count] = ObjectRef::new(HandleType::Endpoint, slot as u32, live.generation);
            count += 1;
        }
        Ok((endpoints, count))
    }

    pub fn queue_len(&self, endpoint: ObjectRef) -> Result<usize, KernelStatus> {
        Ok(self.locate(endpoint)?.queue_len)
    }

    pub fn route(&self, endpoint: ObjectRef) -> Result<EndpointRoute, KernelStatus> {
        let live = self.locate_published(endpoint)?;
        let EndpointState::Published {
            publication,
            policy_set_digest,
        } = live.state
        else {
            unreachable!()
        };
        Ok(EndpointRoute {
            provider: live.provider,
            endpoint_epoch: live.endpoint_epoch,
            publication,
            policy_set_digest,
        })
    }

    pub fn preflight_invoke(&self, endpoint: ObjectRef) -> Result<EndpointRoute, KernelStatus> {
        let live = self.locate_published(endpoint)?;
        if live.queue_len == live.queue_capacity {
            return Err(KernelStatus::ResourceExhausted);
        }
        self.waits.preflight_publish_readiness(live.wait_source)?;
        self.route(endpoint)
    }

    pub fn preflight_receive(
        &self,
        endpoint: ObjectRef,
        provider: ObjectRef,
        endpoint_epoch: u64,
    ) -> Result<ObjectRef, KernelStatus> {
        let live = self.locate_published(endpoint)?;
        if live.provider != provider || live.endpoint_epoch != endpoint_epoch {
            return Err(KernelStatus::OperationDenied);
        }
        if live.queue_len == 0 {
            return Err(KernelStatus::WouldBlock);
        }
        self.waits.preflight_publish_readiness(live.wait_source)?;
        Ok(live.queue[live.queue_head].expect("nonempty queue must have a head"))
    }

    pub fn validate_reply_authority(
        &self,
        endpoint: ObjectRef,
        provider: ObjectRef,
        endpoint_epoch: u64,
    ) -> Result<(), KernelStatus> {
        let live = self.locate_published(endpoint)?;
        if live.provider != provider || live.endpoint_epoch != endpoint_epoch {
            return Err(KernelStatus::OperationDenied);
        }
        Ok(())
    }

    /// 只允许外层 IPC gate 在证明 InvocationBinding 的 provider/endpoint/epoch 与本
    /// endpoint 完全一致后调用。queue full 在 readiness/object mutation 前失败。
    pub fn enqueue_bound_invocation(
        &mut self,
        endpoint: ObjectRef,
        invocation: ObjectRef,
    ) -> Result<EndpointEnqueue<THREADS>, KernelStatus> {
        self.preflight_enqueue_bound_invocation(endpoint, invocation)?;
        Ok(self.commit_enqueue_bound_invocation(endpoint, invocation))
    }

    /// IPC outer transaction 在任何 visibility effect 前固定 FIFO/readiness 条件。
    /// 成功后必须保持 Endpoint+WaitCore gate，不得让其它 enqueue/receive 穿插。
    pub(crate) fn preflight_enqueue_bound_invocation(
        &self,
        endpoint: ObjectRef,
        invocation: ObjectRef,
    ) -> Result<(), KernelStatus> {
        validate_ref(invocation, HandleType::Invocation)?;
        self.preflight_invoke(endpoint)?;
        Ok(())
    }

    /// [`Self::preflight_enqueue_bound_invocation`] 后的不可失败 FIFO/readiness 发布。
    pub(crate) fn commit_enqueue_bound_invocation(
        &mut self,
        endpoint: ObjectRef,
        invocation: ObjectRef,
    ) -> EndpointEnqueue<THREADS> {
        let live = *self
            .locate_published(endpoint)
            .expect("enqueue preflight fixed the published endpoint identity");
        assert!(
            live.queue_len < live.queue_capacity,
            "enqueue preflight fixed one exact FIFO slot"
        );
        let wakes = self
            .waits
            .publish_readiness(live.wait_source, ENDPOINT_REQUEST_AVAILABLE)
            .expect("enqueue preflight fixed endpoint readiness capacity");
        let mut enqueued = live;
        let tail = (enqueued.queue_head + enqueued.queue_len) % QUEUE;
        enqueued.queue[tail] = Some(invocation);
        enqueued.queue_len += 1;
        self.arena.slots[endpoint.slot as usize] = EndpointSlot::Live(enqueued);
        EndpointEnqueue { wakes }
    }

    /// Receive 的 provider/epoch 参数必须来自当前可信 execution/handle context，不能
    /// 从 payload 读取。返回的是内部 Invocation 引用；正式 ABI 将原子铸造 ReplyHandle。
    pub fn receive(
        &mut self,
        endpoint: ObjectRef,
        provider: ObjectRef,
        endpoint_epoch: u64,
    ) -> Result<EndpointReceive<THREADS>, KernelStatus> {
        let expected = self.preflight_receive(endpoint, provider, endpoint_epoch)?;
        let live = *self.locate_published(endpoint)?;
        let next_len = live.queue_len - 1;
        let readiness = if next_len == 0 {
            0
        } else {
            ENDPOINT_REQUEST_AVAILABLE
        };
        let wakes = self.waits.publish_readiness(live.wait_source, readiness)?;
        let mut received = live;
        let invocation = received.queue[received.queue_head]
            .take()
            .expect("nonempty endpoint queue head must contain invocation");
        debug_assert_eq!(invocation, expected);
        received.queue_head = (received.queue_head + 1) % QUEUE;
        received.queue_len = next_len;
        self.arena.slots[endpoint.slot as usize] = EndpointSlot::Live(received);
        Ok(EndpointReceive { invocation, wakes })
    }

    /// 推进 endpoint epoch、终结 receive source 并原样交出所有 queued invocation。
    /// publication internal reference 在这里释放；endpoint 不可 republish。
    pub(crate) fn preflight_provider_died(
        &self,
        endpoint: ObjectRef,
        provider: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let live = *self.locate(endpoint)?;
        if live.provider != provider {
            return Err(KernelStatus::OperationDenied);
        }
        if matches!(live.state, EndpointState::Closing | EndpointState::Dead) {
            return Err(KernelStatus::AlreadyCompleted);
        }
        if live.state == EndpointState::Unpublished && live.references == u32::MAX {
            return Err(KernelStatus::ResourceExhausted);
        }
        self.waits.preflight_destroy_source(live.wait_source)
    }

    /// First monotonic provider-death half. It closes route/receive publication and destroys the
    /// WaitSource, but deliberately retains the exact queue references. The D90 coordinator may
    /// then terminalize bulk Invocations one at a time without losing the only reference that
    /// identifies an undelivered one-way call.
    pub(crate) fn begin_provider_death(
        &mut self,
        endpoint: ObjectRef,
        provider: ObjectRef,
    ) -> Result<WakeBatch<THREADS>, KernelStatus> {
        self.preflight_provider_died(endpoint, provider)?;
        let live = *self.locate(endpoint)?;
        let wakes = self.waits.destroy_source(live.wait_source)?;
        let mut closing = live;
        closing.source_live = false;
        closing.endpoint_epoch = closing.endpoint_epoch.saturating_add(1);
        let was_published = matches!(closing.state, EndpointState::Published { .. });
        closing.state = EndpointState::Closing;
        if !was_published {
            // Published endpoints convert their existing publication reference into this
            // death-journal reference without changing the count. An unpublished endpoint must
            // acquire the same internal lifetime explicitly. Either way Closing cannot vanish
            // while queued Invocation references still need deterministic release.
            closing.references = closing
                .references
                .checked_add(1)
                .expect("provider-death preflight fixed closing-reference capacity");
        }
        self.arena.slots[endpoint.slot as usize] = EndpointSlot::Live(closing);
        Ok(wakes)
    }

    pub(crate) fn provider_closing_endpoints(
        &self,
        provider: ObjectRef,
    ) -> Result<([Option<ObjectRef>; ENDPOINTS], usize), KernelStatus> {
        validate_ref(provider, HandleType::Process)?;
        let mut endpoints = [None; ENDPOINTS];
        let mut count = 0;
        for (slot, state) in self.arena.slots.iter().enumerate() {
            let EndpointSlot::Live(live) = state else {
                continue;
            };
            if live.provider != provider || live.state != EndpointState::Closing {
                continue;
            }
            endpoints[count] = ObjectRef::new(HandleType::Endpoint, slot as u32, live.generation);
            count += 1;
        }
        Ok((endpoints, count))
    }

    pub(crate) fn preflight_finish_provider_death(
        &self,
        endpoint: ObjectRef,
        provider: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let live = *self.locate(endpoint)?;
        if live.provider != provider {
            return Err(KernelStatus::OperationDenied);
        }
        if live.state != EndpointState::Closing || live.source_live {
            return Err(KernelStatus::WrongState);
        }
        Ok(())
    }

    /// Final provider-death half after every provider Invocation is terminal and request scopes
    /// are closed. Only here are retained queue references handed back for local release and the
    /// Endpoint allowed to reach its final `Dead` state.
    pub(crate) fn finish_provider_death(
        &mut self,
        endpoint: ObjectRef,
        provider: ObjectRef,
    ) -> Result<EndpointDeath<QUEUE, THREADS>, KernelStatus> {
        self.preflight_finish_provider_death(endpoint, provider)?;
        let live = *self.locate(endpoint)?;
        let mut dead = live;
        dead.state = EndpointState::Dead;
        let mut invocations = [None; QUEUE];
        let count = dead.queue_len;
        for target in invocations.iter_mut().take(count) {
            *target = dead.queue[dead.queue_head].take();
            dead.queue_head = (dead.queue_head + 1) % QUEUE;
        }
        dead.queue_len = 0;
        dead.references = dead
            .references
            .checked_sub(1)
            .expect("Closing Endpoint owns one death-journal reference");
        let slot = endpoint.slot as usize;
        self.arena.slots[slot] = EndpointSlot::Live(dead);
        if dead.references == 0 {
            self.destroy_zero_ref(slot)
                .expect("closed zero-ref endpoint must be locally destroyable");
        }
        Ok(EndpointDeath {
            invocations,
            count,
            wakes: WakeBatch::new(),
        })
    }

    pub fn provider_died(
        &mut self,
        endpoint: ObjectRef,
        provider: ObjectRef,
    ) -> Result<EndpointDeath<QUEUE, THREADS>, KernelStatus> {
        let wakes = self.begin_provider_death(endpoint, provider)?;
        let mut death = self.finish_provider_death(endpoint, provider)?;
        death.wakes = wakes;
        Ok(death)
    }

    fn locate(&self, endpoint: ObjectRef) -> Result<&LiveEndpoint<QUEUE>, KernelStatus> {
        validate_ref(endpoint, HandleType::Endpoint)?;
        let slot = endpoint.slot as usize;
        match self.arena.slots.get(slot) {
            Some(EndpointSlot::Live(live)) if live.generation == endpoint.generation => Ok(live),
            Some(EndpointSlot::Live(_))
            | Some(EndpointSlot::Vacant { .. })
            | Some(EndpointSlot::Retired) => Err(KernelStatus::StaleHandle),
            None => Err(KernelStatus::InvalidHandle),
        }
    }

    fn locate_published(&self, endpoint: ObjectRef) -> Result<&LiveEndpoint<QUEUE>, KernelStatus> {
        let live = self.locate(endpoint)?;
        match live.state {
            EndpointState::Published { .. } => Ok(live),
            EndpointState::Unpublished => Err(KernelStatus::OperationDenied),
            EndpointState::Closing | EndpointState::Dead => Err(KernelStatus::ProviderDead),
        }
    }

    fn destroy_zero_ref(&mut self, slot: usize) -> Result<(), KernelStatus> {
        let live = match self.arena.slots[slot] {
            EndpointSlot::Live(live) => live,
            EndpointSlot::Vacant { .. } | EndpointSlot::Retired => {
                return Err(KernelStatus::StaleHandle)
            }
        };
        if live.references != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        if live.source_live {
            let wakes = self.waits.destroy_source(live.wait_source)?;
            debug_assert!(wakes.as_slice().is_empty());
        }
        self.arena.slots[slot] = if live.generation == u32::MAX {
            EndpointSlot::Retired
        } else {
            EndpointSlot::Vacant {
                next_generation: live.generation + 1,
            }
        };
        Ok(())
    }
}

impl<
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    > ObjectAccess for EndpointAuthority<'_, ENDPOINTS, QUEUE, THREADS, SOURCES, REGISTRATIONS>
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
        let mut retained = live;
        retained.references = retained
            .references
            .checked_add(1)
            .ok_or(KernelStatus::ResourceExhausted)?;
        self.arena.slots[object.slot as usize] = EndpointSlot::Live(retained);
        Ok(())
    }

    fn release(&mut self, object: ObjectRef) {
        let live = match self.locate(object) {
            Ok(live) => *live,
            Err(_) => {
                debug_assert!(false, "release requires exact live endpoint reference");
                return;
            }
        };
        let mut released = live;
        released.references = released
            .references
            .checked_sub(1)
            .expect("live endpoint reference count cannot underflow");
        let slot = object.slot as usize;
        self.arena.slots[slot] = EndpointSlot::Live(released);
        if released.references == 0 {
            self.destroy_zero_ref(slot)
                .expect("zero-ref endpoint must own a destroyable source");
        }
    }
}

impl<
        const ENDPOINTS: usize,
        const QUEUE: usize,
        const THREADS: usize,
        const SOURCES: usize,
        const REGISTRATIONS: usize,
    > WaitObjectAccess
    for EndpointAuthority<'_, ENDPOINTS, QUEUE, THREADS, SOURCES, REGISTRATIONS>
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

fn validate_ref(object: ObjectRef, expected: HandleType) -> Result<(), KernelStatus> {
    if object.generation == 0 {
        return Err(KernelStatus::InvalidHandle);
    }
    if object.kind != expected {
        return Err(KernelStatus::WrongHandleType);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wait::{ThreadKey, WaitCommit, WaitSpec, WaitStart};
    use crate::{
        invocation::{InvocationBudgetSet, InvocationPolicyDecision},
        invocation_policy::{InvocationPolicyRule, InvocationPolicySetKey},
        ipc_core::InvocationCallKind,
        lifecycle::BootGenerationId,
    };
    use shared::kernel_abi::{InvokeMode, OperationId};

    type Arena = EndpointArena<3, 2>;
    type Core = WaitCore<3, 5, 5>;

    fn object(kind: HandleType, slot: u32) -> ObjectRef {
        ObjectRef::new(kind, slot, 1).unwrap()
    }

    fn publication() -> EndpointPublication {
        EndpointPublication {
            package_instance_id: [1, 2],
            workspace_id: [3, 4],
            interface_id: [5, 6],
            interface_revision: 1,
            operation_set_id: 7,
            invocation_policy_id: 8,
        }
    }

    type Policies = InvocationPolicyRegistry<2, 2>;

    fn policy_for(
        generation: BootGenerationId,
        issuer: PermitIssuer,
        publication: EndpointPublication,
        operation: u32,
    ) -> (Policies, PolicySetSeal) {
        let mut policies = Policies::new(generation);
        let rule = InvocationPolicyRule::new(
            OperationId(operation),
            InvokeMode::Start,
            InvocationCallKind::Own,
            0,
            0,
            0,
            0,
            0,
            InvocationPolicyRule::empty_attachments(),
            InvocationPolicyDecision {
                operation_units: 1,
                maximum_call_ticks: 10,
                reservation: InvocationBudgetSet::new(1, 0, 0, 0),
                per_origin_outstanding_limit: 1,
                per_origin_budget_limit: InvocationBudgetSet::new(1, 0, 0, 0),
                maximum_delegation_depth: 0,
            },
        );
        let seal = policies
            .install_set(
                issuer,
                InvocationPolicySetKey::from_publication(publication),
                &[rule],
            )
            .unwrap();
        (policies, seal)
    }

    #[test]
    fn publish_enqueue_wait_and_receive_share_one_readiness_source() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let thread = ThreadKey::new(0, 1).unwrap();
        waits.bind_thread(thread).unwrap();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        assert_eq!(
            authority.resolve_wait_source(
                endpoint,
                ENDPOINT_RECEIVE.intersect(ENDPOINT_WAIT_RECEIVE),
                ENDPOINT_REQUEST_AVAILABLE,
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.publish_fixture(endpoint, provider, publication()),
            Ok(1)
        );

        let rights = Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits());
        let source = authority
            .resolve_wait_source(endpoint, rights, ENDPOINT_REQUEST_AVAILABLE)
            .unwrap();
        let WaitStart::Prepared(wait) = authority
            .waits
            .prepare_wait(
                thread,
                &[WaitSpec {
                    source,
                    interests: ENDPOINT_REQUEST_AVAILABLE,
                    observed_sequence: 0,
                    user_key: 77,
                }],
                security::Deadline::new(100, 1),
                security::Deadline::new(1, 1),
            )
            .unwrap()
        else {
            panic!("empty endpoint must register")
        };
        assert_eq!(
            authority
                .waits
                .commit_wait(wait, security::Deadline::new(2, 1)),
            Ok(WaitCommit::Waiting)
        );

        let invocation = object(HandleType::Invocation, 9);
        assert_eq!(
            authority
                .enqueue_bound_invocation(endpoint, invocation)
                .unwrap()
                .wakes
                .as_slice(),
            &[wait]
        );
        assert_eq!(authority.queue_len(endpoint), Ok(1));
        let received = authority.receive(endpoint, provider, 1).unwrap();
        assert_eq!(received.invocation, invocation);
        assert_eq!(authority.queue_len(endpoint), Ok(0));
        assert_eq!(authority.waits.take_result(wait).unwrap().user_key, 77);
    }

    #[test]
    fn forged_provider_or_epoch_cannot_receive_or_publish() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let attacker = object(HandleType::Process, 2);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        assert_eq!(
            authority.publish_fixture(endpoint, attacker, publication()),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.publish_fixture(endpoint, provider, publication()),
            Ok(1)
        );
        let invocation = object(HandleType::Invocation, 3);
        authority
            .enqueue_bound_invocation(endpoint, invocation)
            .unwrap();
        assert_eq!(
            authority.receive(endpoint, attacker, 1),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.receive(endpoint, provider, 2),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(authority.queue_len(endpoint), Ok(1));
        assert_eq!(
            authority.receive(endpoint, provider, 1).unwrap().invocation,
            invocation
        );
    }

    #[test]
    fn queue_exhaustion_is_effect_free() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        authority
            .publish_fixture(endpoint, provider, publication())
            .unwrap();
        let first = object(HandleType::Invocation, 1);
        let second = object(HandleType::Invocation, 2);
        authority.enqueue_bound_invocation(endpoint, first).unwrap();
        authority
            .enqueue_bound_invocation(endpoint, second)
            .unwrap();
        assert_eq!(
            authority.enqueue_bound_invocation(endpoint, object(HandleType::Invocation, 3)),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(authority.queue_len(endpoint), Ok(2));
        assert_eq!(
            authority.receive(endpoint, provider, 1).unwrap().invocation,
            first
        );
        assert_eq!(
            authority.receive(endpoint, provider, 1).unwrap().invocation,
            second
        );
    }

    #[test]
    fn endpoint_capacity_and_revocation_are_authority_minted_per_object() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        assert_eq!(
            authority.create_unpublished(provider, 0),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            authority.create_unpublished(provider, 3),
            Err(KernelStatus::InvalidDescriptor)
        );
        let endpoint = authority.create_unpublished(provider, 1).unwrap();
        assert_eq!(
            authority.current_revocation(endpoint),
            Ok(RevocationStamp::new(
                RawHandle::new(endpoint.slot, endpoint.generation, HandleType::Endpoint)
                    .unwrap()
                    .raw(),
                1,
            ))
        );
        authority
            .publish_fixture(endpoint, provider, publication())
            .unwrap();
        authority
            .enqueue_bound_invocation(endpoint, object(HandleType::Invocation, 1))
            .unwrap();
        assert_eq!(
            authority.enqueue_bound_invocation(endpoint, object(HandleType::Invocation, 2)),
            Err(KernelStatus::ResourceExhausted)
        );
        assert_eq!(authority.queue_len(endpoint), Ok(1));
    }

    #[test]
    fn provider_death_invalidates_epoch_drains_and_wakes_receive_waiter() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let thread = ThreadKey::new(0, 1).unwrap();
        waits.bind_thread(thread).unwrap();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        authority
            .publish_fixture(endpoint, provider, publication())
            .unwrap();
        let source = authority
            .resolve_wait_source(
                endpoint,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                ENDPOINT_REQUEST_AVAILABLE,
            )
            .unwrap();
        let WaitStart::Prepared(wait) = authority
            .waits
            .prepare_wait(
                thread,
                &[WaitSpec {
                    source,
                    interests: ENDPOINT_REQUEST_AVAILABLE,
                    observed_sequence: 0,
                    user_key: 1,
                }],
                security::Deadline::new(100, 1),
                security::Deadline::new(1, 1),
            )
            .unwrap()
        else {
            panic!("empty endpoint must register")
        };
        authority
            .waits
            .commit_wait(wait, security::Deadline::new(2, 1))
            .unwrap();
        let a = object(HandleType::Invocation, 1);
        let b = object(HandleType::Invocation, 2);
        // 先 enqueue 会让上面的 waiter terminal；重新取得结果并等待当前 sequence
        // 属于后续 test 范围。death 仍须 drain exact FIFO。
        authority.enqueue_bound_invocation(endpoint, a).unwrap();
        authority.enqueue_bound_invocation(endpoint, b).unwrap();
        authority.waits.take_result(wait).unwrap();

        let death = authority.provider_died(endpoint, provider).unwrap();
        assert_eq!(death.count(), 2);
        assert_eq!(death.invocations(), &[Some(a), Some(b)]);
        assert_eq!(authority.endpoint_epoch(endpoint), Ok(2));
        assert_eq!(
            authority.receive(endpoint, provider, 1),
            Err(KernelStatus::ProviderDead)
        );
        assert_eq!(
            authority.provider_died(endpoint, provider),
            Err(KernelStatus::AlreadyCompleted)
        );

        let waiting_endpoint = authority.create_unpublished(provider, 2).unwrap();
        authority
            .publish_fixture(waiting_endpoint, provider, publication())
            .unwrap();
        let waiting_source = authority
            .resolve_wait_source(
                waiting_endpoint,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                ENDPOINT_REQUEST_AVAILABLE,
            )
            .unwrap();
        let WaitStart::Prepared(death_wait) = authority
            .waits
            .prepare_wait(
                thread,
                &[WaitSpec {
                    source: waiting_source,
                    interests: ENDPOINT_REQUEST_AVAILABLE,
                    observed_sequence: 0,
                    user_key: 2,
                }],
                security::Deadline::new(100, 1),
                security::Deadline::new(3, 1),
            )
            .unwrap()
        else {
            panic!("empty live endpoint must register")
        };
        assert_eq!(
            authority
                .waits
                .commit_wait(death_wait, security::Deadline::new(4, 1)),
            Ok(WaitCommit::Waiting)
        );
        assert_eq!(
            authority
                .provider_died(waiting_endpoint, provider)
                .unwrap()
                .wakes
                .as_slice(),
            &[death_wait]
        );
        assert_eq!(
            authority.waits.take_result(death_wait).unwrap().status,
            KernelStatus::ProviderDead
        );
    }

    #[test]
    fn provider_death_closing_reference_preserves_fifo_after_last_handle_close() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let invocation = object(HandleType::Invocation, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 1).unwrap();
        authority
            .publish_fixture(endpoint, provider, publication())
            .unwrap();
        authority
            .enqueue_bound_invocation(endpoint, invocation)
            .unwrap();

        authority.begin_provider_death(endpoint, provider).unwrap();
        // Drop the provider's ordinary root handle. The converted publication/death-journal
        // reference must keep the Closing Endpoint and its queue reference alive.
        authority.release(endpoint);
        assert_eq!(authority.queue_len(endpoint), Ok(1));
        assert_eq!(
            authority.receive(endpoint, provider, 1),
            Err(KernelStatus::ProviderDead)
        );

        let death = authority.finish_provider_death(endpoint, provider).unwrap();
        assert_eq!(death.invocations(), &[Some(invocation)]);
        assert_eq!(
            authority.current_revocation(endpoint),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn published_internal_reference_outlives_provider_root_handle() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        authority
            .publish_fixture(endpoint, provider, publication())
            .unwrap();
        authority.release(endpoint);
        assert_eq!(authority.publication(endpoint), Ok(publication()));
        let death = authority.provider_died(endpoint, provider).unwrap();
        assert_eq!(death.count(), 0);
        assert_eq!(
            authority.publication(endpoint),
            Err(KernelStatus::StaleHandle)
        );
    }

    #[test]
    fn wait_requires_both_receive_and_wait_rights() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        authority
            .publish_fixture(endpoint, provider, publication())
            .unwrap();
        assert_eq!(
            authority.resolve_wait_source(endpoint, ENDPOINT_RECEIVE, ENDPOINT_REQUEST_AVAILABLE,),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.resolve_wait_source(
                endpoint,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                2,
            ),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    type Life = crate::lifecycle::StartCommitAuthority<
        2,
        2,
        2,
        4,
        2,
        2,
        crate::lifecycle::NoopPublication,
        // host 测试按槽位取小页池（2 AS × 17 页推导），不得继承 production
        // 默认容量——大池内嵌会溢出测试线程栈（C1-B boot 栈同类纪律）。
        34,
    >;
    type Permits = PublicationPermitArena<2>;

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
        let mut source: crate::capability::HandleTable<4> = crate::capability::HandleTable::new();
        let prepared =
            testutil::prepare_launch(life, &mut source, authority, space, &words).unwrap();
        let permit =
            testutil::resolve_ref(&source, prepared.permit, HandleType::StartPermit).unwrap();
        let plan = life
            .start_commit_preflight(
                &mut source,
                permit,
                &mut NullObjects,
                security::Deadline::new(50, 3),
            )
            .unwrap();
        life.commit_start(&mut source, plan);
        testutil::resolve_ref(&source, prepared.process, HandleType::Process).unwrap()
    }

    struct NullObjects;

    impl ObjectAccess for NullObjects {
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
        fn release(&mut self, _object: ObjectRef) {}
    }

    fn bound_publication(package: u64) -> EndpointPublication {
        EndpointPublication {
            package_instance_id: [package, 0],
            workspace_id: [20, 0],
            interface_id: [5, 6],
            interface_revision: 1,
            operation_set_id: 7,
            invocation_policy_id: 8,
        }
    }

    fn boot_draft(life: &mut Life) -> BootRootLaunchDraft {
        use crate::lifecycle::{
            testutil, BootGenerationId, BootRootLaunchSpec, BoundExecutionContext,
            ExecutionSubject, InitialPagerMode, MappingId, PackageInstanceId, RootRoleId,
            WorkspaceId,
        };
        use shared::kernel_abi::{AbsoluteDeadline, ExecutionClass, KERNEL_ABI_REVISION};

        let generation = BootGenerationId::new(91).unwrap();
        let role = RootRoleId::new(41).unwrap();
        let launch = crate::lifecycle::LaunchOperationId::new(501).unwrap();
        let assembly = crate::lifecycle::AssemblyRevision::new(60).unwrap();
        let mut layout = testutil::fixture_boot_layout(launch, assembly);
        layout.seal.pager = InitialPagerMode::BootWired { generation, role };
        let space = life.address_space_begin().unwrap();
        let capacity = life
            .reserve_boot_root_launch_capacity(space, generation, role, 1)
            .unwrap();
        for record in layout.mappings.iter().flatten().copied() {
            life.address_space_map(space, record).unwrap();
        }
        life.address_space_seal(space, layout.seal).unwrap();
        let plan = life
            .prepare_boot_root_launch_draft(
                &capacity,
                BootRootLaunchSpec {
                    context: BoundExecutionContext {
                        subject: ExecutionSubject::BootRoot { generation, role },
                        workspace: crate::lifecycle::WorkspaceGeneration {
                            workspace: WorkspaceId::new(20).unwrap(),
                            generation: 1,
                        },
                        package_instance: PackageInstanceId::new(41).unwrap(),
                        process: capacity.process(),
                    },
                    launch,
                    assembly,
                    abi_revision: KERNEL_ABI_REVISION,
                    execution_class: ExecutionClass::NativeRv64Integer,
                    deadline: AbsoluteDeadline::new(150, 3),
                    entry: MappingId::new(testutil::FIXTURE_ENTRY).unwrap(),
                    entry_offset: testutil::FIXTURE_ENTRY_OFFSET,
                    stack: MappingId::new(testutil::FIXTURE_STACK).unwrap(),
                    initial_sp_offset: testutil::FIXTURE_SP_OFFSET,
                    tls: Some(MappingId::new(testutil::FIXTURE_TLS).unwrap()),
                    tls_offset: 0,
                    initial_handle_count: 1,
                },
            )
            .unwrap();
        life.commit_boot_root_launch_draft(capacity, plan)
    }

    #[test]
    fn boot_publication_permit_is_sealed_from_exact_unpublished_draft_and_abortable() {
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let draft = boot_draft(&mut life);
        let provider = draft.process();
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        let mut permits = Permits::new();
        let issuer = PermitIssuer::BootServiceSet {
            generation: draft.boot_generation(),
        };
        let (policies, policy_set) =
            policy_for(draft.boot_generation(), issuer, bound_publication(41), 1);
        let (_, wrong_policy_set) =
            policy_for(draft.boot_generation(), issuer, bound_publication(41), 2);
        assert_eq!(
            permits.seal_boot(
                &draft,
                &policies,
                endpoint,
                bound_publication(99),
                policy_set,
                TrampolineId::new(1).unwrap(),
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            permits.seal_boot(
                &draft,
                &policies,
                endpoint,
                bound_publication(41),
                wrong_policy_set,
                TrampolineId::new(1).unwrap(),
            ),
            Err(KernelStatus::StalePermit)
        );
        let permit = permits
            .seal_boot(
                &draft,
                &policies,
                endpoint,
                bound_publication(41),
                policy_set,
                TrampolineId::new(1).unwrap(),
            )
            .unwrap();
        assert_eq!(
            permits.abort_prepared(permit, endpoint, object(HandleType::Process, 9)),
            Err(KernelStatus::StalePermit)
        );
        permits.abort_prepared(permit, endpoint, provider).unwrap();
        assert_eq!(
            permits.abort_prepared(permit, endpoint, provider),
            Err(KernelStatus::StaleHandle)
        );
        let replacement = permits
            .seal_boot(
                &draft,
                &policies,
                endpoint,
                bound_publication(41),
                policy_set,
                TrampolineId::new(1).unwrap(),
            )
            .unwrap();
        assert_ne!(replacement, permit);
    }

    #[test]
    fn publication_permit_binds_startcommit_identity_and_is_one_shot() {
        use crate::lifecycle::PermitIssuer;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let provider = start_live(&mut life, 31);
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let mut permits = Permits::new();
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        let publication = bound_publication(31);
        let issuer = PermitIssuer::Assembler {
            assembly: crate::lifecycle::AssemblyRevision::new(60).unwrap(),
        };
        let (policies, policy_set) =
            policy_for(BootGenerationId::new(91).unwrap(), issuer, publication, 1);
        let permit = permits
            .seal(
                &life,
                &policies,
                issuer,
                provider,
                endpoint,
                publication,
                policy_set,
                TrampolineId::new(1).unwrap(),
            )
            .unwrap();
        assert_eq!(
            permits.seal(
                &life,
                &policies,
                issuer,
                provider,
                endpoint,
                bound_publication(99),
                policy_set,
                TrampolineId::new(1).unwrap(),
            ),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.publish_with_permit(&mut permits, &life, permit, endpoint, provider),
            Ok(1)
        );
        assert_eq!(
            authority.publish_with_permit(&mut permits, &life, permit, endpoint, provider),
            Ok(1)
        );
        assert_eq!(
            permits.seal(
                &life,
                &policies,
                issuer,
                object(HandleType::Process, 9),
                endpoint,
                publication,
                policy_set,
                TrampolineId::new(1).unwrap(),
            ),
            Err(KernelStatus::InvalidHandle)
        );
    }
}
