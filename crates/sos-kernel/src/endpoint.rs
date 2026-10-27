//! EndpointHandle 的 unpublished/published/epoch 与 bounded receive queue 机制。
//!
//! Endpoint 队列只保存 exact generational Invocation ObjectRef，不保存 payload 自报
//! sender/PID。组合层 publish 必须消费 assembler/BootServiceSet 密封的
//! [`PublicationPermitId`]；生产路径不存在省略 exact policy seal 的直接发布入口。

use core::mem::MaybeUninit;

use crate::capability::{ObjectAccess, ObjectRef};
use crate::invocation::PolicySetDigest;
use crate::invocation_policy::{InvocationPolicyRegistry, PolicySetSeal};
use crate::lifecycle::{
    BootRootLaunchDraft, BoundExecutionContext, CallerIdentityAccess, ExecutionSubject,
    PermitIssuer, SealedCaller, OrdinaryPreparedPublication,
};
use crate::wait::{
    PreparedReadinessBatch, WaitCore, WaitEvent, WaitObjectAccess, WaitSourceId, WakeBatch,
};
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
        ordinary: Option<OrdinaryEndpointRecord>,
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

/// Weak source receipts belong to the publication permit keyed by the original StartPermit.
/// Handle tables and their existing Move/staging entries own all Endpoint references.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryEndpointRecord {
    pub(crate) start_permit: ObjectRef,
    pub(crate) target_slot: u32,
    pub(crate) source_owner: ObjectRef,
    pub(crate) provider_handle: RawHandle,
    pub(crate) client_handle: RawHandle,
    pub(crate) queue_capacity: u32,
    pub(crate) client_rights: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct OrdinaryEndpointPublication {
    pub(crate) record: OrdinaryEndpointRecord,
    pub(crate) permit: PublicationPermitId,
    pub(crate) endpoint: ObjectRef,
    pub(crate) provider: ObjectRef,
    pub(crate) publication: EndpointPublication,
    pub(crate) policy_set: PolicySetSeal,
}

pub struct PublicationPermitArena<const N: usize> {
    slots: [PublicationPermitSlot; N],
}

/// Borrowed actual-object facet for lifecycle staging/rollback. It owns no object.
/// Namespace release includes the original inner Endpoint ref and needs no second
/// WaitCore borrow while lifecycle commits its existing joint Wait transaction.
pub(crate) struct NamespaceObjectRouter<'a, O, const N: usize, const Q: usize> {
    arena: &'a mut EndpointArena<N, Q>, external: &'a mut O,
}
impl<'a, O, const N: usize, const Q: usize> NamespaceObjectRouter<'a, O, N, Q> {
    pub(crate) fn new(arena: &'a mut EndpointArena<N, Q>, external: &'a mut O) -> Self { Self { arena, external } }
}
impl<O: ObjectAccess, const N: usize, const Q: usize> ObjectAccess for NamespaceObjectRouter<'_, O, N, Q> {
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        if matches!(object.kind, HandleType::Namespace | HandleType::ServiceReference) { self.arena.current_revocation(object) } else { self.external.current_revocation(object) }
    }
    fn preflight_handle_duplicate(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind == HandleType::Namespace { Ok(()) } else { self.external.preflight_handle_duplicate(object) }
    }
    fn preflight_final_reference_release(&self, object: ObjectRef, count: u32) -> Result<(), KernelStatus> {
        if object.kind == HandleType::ServiceReference { self.arena.preflight_service_reference_release(object, count) } else if object.kind == HandleType::Namespace { self.arena.preflight_namespace_release(object, count) } else { self.external.preflight_final_reference_release(object, count) }
    }
    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> { self.external.buffer_len(object) }
    fn read_buffer_exact(&self, object: ObjectRef, output: &mut [u8]) -> Result<(), KernelStatus> { self.external.read_buffer_exact(object, output) }
    fn preflight_generic_ipc_transfer(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        if matches!(object.kind, HandleType::Namespace | HandleType::ServiceReference) { self.arena.current_revocation(object).map(|_| ()) } else { self.external.preflight_generic_ipc_transfer(object) }
    }
    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind == HandleType::ServiceReference { self.arena.retain_service_reference(object) } else if object.kind == HandleType::Namespace { self.arena.retain_namespace(object) } else { self.external.retain(object) }
    }
    fn release(&mut self, object: ObjectRef) {
        if object.kind == HandleType::ServiceReference { self.arena.release_service_reference(object); } else if object.kind == HandleType::Namespace { self.arena.release_namespace(object); } else { self.external.release(object); }
    }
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

    pub(crate) fn init_in_place(out: &mut MaybeUninit<Self>) {
        let this = out.as_mut_ptr();
        // SAFETY: each slot is initialized exactly once before publication.
        unsafe {
            let slots = core::ptr::addr_of_mut!((*this).slots).cast::<PublicationPermitSlot>();
            for index in 0..N {
                slots.add(index).write(PublicationPermitSlot::fresh());
            }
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

    pub(crate) fn available(&self) -> usize {
        self.slots.iter().filter(|slot| matches!(slot, PublicationPermitSlot::Vacant { .. })).count()
    }

    pub(crate) fn seal_ordinary<const SETS: usize, const RULES: usize>(
        &mut self, prepared: OrdinaryPreparedPublication,
        policies: &InvocationPolicyRegistry<SETS, RULES>, endpoint: ObjectRef,
        publication: EndpointPublication, policy_set: PolicySetSeal,
        trampoline: TrampolineId, record: OrdinaryEndpointRecord,
    ) -> Result<PublicationPermitId, KernelStatus> {
        validate_ref(endpoint, HandleType::Endpoint)?;
        let context = prepared.context();
        if !publication.is_well_formed() || !publication.matches_boot_context(context)
            || !matches!(prepared.issuer(), PermitIssuer::Assembler { .. })
            || !matches!(context.subject, ExecutionSubject::System { .. })
            || record.start_permit != prepared.permit() {
            return Err(KernelStatus::OperationDenied);
        }
        policies.validate_seal(policy_set, prepared.issuer(), publication)
            .map_err(|_| KernelStatus::StalePermit)?;
        let permit = self.insert_prepared(prepared.issuer(), context.process, endpoint,
            publication, policy_set, trampoline)?;
        let PublicationPermitSlot::Prepared { ordinary, .. } = &mut self.slots[permit.slot as usize] else { unreachable!() };
        *ordinary = Some(record);
        Ok(permit)
    }

    pub(crate) fn ordinary_records(&self, start: ObjectRef)
        -> impl Iterator<Item = OrdinaryEndpointPublication> + '_ {
        self.slots.iter().enumerate().filter_map(move |(slot, state)| {
            let PublicationPermitSlot::Prepared { generation, provider, endpoint, publication,
                policy_set, ordinary: Some(record), .. } = *state else { return None; };
            (record.start_permit == start).then(|| OrdinaryEndpointPublication {
                record, permit: PublicationPermitId::new(slot as u32, generation).unwrap(),
                endpoint, provider, publication, policy_set })
        })
    }

    pub(crate) fn bind_ordinary_sources(&mut self, permit: PublicationPermitId,
        provider: RawHandle, client: RawHandle) {
        let PublicationPermitSlot::Prepared { generation, ordinary: Some(record), .. } =
            &mut self.slots[permit.slot as usize] else { unreachable!() };
        assert_eq!(*generation, permit.generation);
        assert_eq!(record.provider_handle, RawHandle::INVALID);
        record.provider_handle = provider; record.client_handle = client;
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
            ordinary: None,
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

/// Immutable association minted only by the canonical SYSTEM Assembler's original
/// Prepared permit. Numeric selectors locate retained business data; they grant no authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NamespaceBinding {
    pub(crate) owner: ObjectRef,
    pub(crate) boot_generation: crate::lifecycle::BootGenerationId,
    pub(crate) target: ObjectRef,
    pub(crate) assembly_revision: u64,
    pub(crate) package_instance: u64,
    pub(crate) owner_selector: u64,
}

#[derive(Clone, Copy)]
struct NamespaceView {
    generation: u32,
    references: u32,
    endpoint: ObjectRef,
    binding: NamespaceBinding,
}

/// Kernel custody only: business state and one-shot consumption stay in the provider.
#[derive(Clone, Copy)]
struct ServiceReferenceView {
    generation: u32,
    references: u32,
    endpoint: ObjectRef,
    endpoint_epoch: u64,
    local_key: u64,
    interface_id: [u64; 2],
    revocation: RevocationStamp,
    facts: [u64; shared::kernel_abi::SERVICE_REFERENCE_FACT_WORDS],
}

/// A cap-free, effect-free slot choice. The original Kernel gate publishes the
/// first reference together with the caller entry and the permit's weak birth memo.
#[must_use = "namespace birth must commit with its original permit and source entry"]
pub(crate) struct PreparedNamespaceBirth {
    object: ObjectRef,
    view: NamespaceView,
    endpoint_references: u32,
    revocation: RevocationStamp,
}

impl PreparedNamespaceBirth {
    pub(crate) const fn object(&self) -> ObjectRef { self.object }
    pub(crate) const fn revocation(&self) -> RevocationStamp { self.revocation }
}

#[derive(Clone, Copy)]
enum EndpointSlot<const QUEUE: usize> {
    Vacant { next_generation: u32 },
    Live(LiveEndpoint<QUEUE>),
    M1SystemImport(BootPeerEndpoint),
    Namespace(NamespaceView),
    ServiceReference(ServiceReferenceView),
    Retired,
}

/// Receiver-local Endpoint identity prepared from the original borrowed boot approval. The
/// original generation ledger owns source/VM identity; this record keeps only its local binding
/// and the approved contract. It has no local provider, FIFO, WaitSource or publication permit.
#[derive(Clone, Copy)]
struct BootPeerEndpoint {
    generation: u32,
    revocation: RevocationStamp,
    references: u32,
    boot_generation: crate::lifecycle::BootGenerationId,
    root_index: u32,
    handle_index: u32,
    owner: ObjectRef,
    initial_handle_plan_digest: [u8; 32],
    intent: shared::boot_root::InitialHandleIntent,
    operation_mask: u16,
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

    pub(crate) fn init_in_place(out: &mut MaybeUninit<Self>) {
        assert!(QUEUE > 0);
        let this = out.as_mut_ptr();
        // SAFETY: each slot is initialized exactly once before publication.
        unsafe {
            let slots = core::ptr::addr_of_mut!((*this).slots).cast::<EndpointSlot<QUEUE>>();
            for index in 0..N {
                slots.add(index).write(EndpointSlot::fresh());
            }
        }
    }

    fn service_reference(&self, object: ObjectRef) -> Result<&ServiceReferenceView, KernelStatus> {
        validate_ref(object, HandleType::ServiceReference)?;
        match self.slots.get(object.slot as usize) {
            Some(EndpointSlot::ServiceReference(view)) if view.generation == object.generation => Ok(view),
            Some(_) => Err(KernelStatus::StaleHandle), None => Err(KernelStatus::InvalidHandle),
        }
    }
    pub(crate) fn preflight_service_reference_release(&self, object: ObjectRef, count: u32) -> Result<(), KernelStatus> {
        let view = self.service_reference(object)?;
        if count == 0 || count > view.references { return Err(KernelStatus::StalePermit); }
        Ok(())
    }
    fn retain_service_reference(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        self.current_revocation(object)?;
        let mut view = *self.service_reference(object)?;
        if view.revocation.epoch != 1 { return Err(KernelStatus::OperationDenied); }
        view.references = view.references.checked_add(1).ok_or(KernelStatus::ResourceExhausted)?;
        self.slots[object.slot as usize] = EndpointSlot::ServiceReference(view); Ok(())
    }
    fn release_service_reference(&mut self, object: ObjectRef) {
        self.preflight_service_reference_release(object, 1).expect("exact reference release");
        let mut view = *self.service_reference(object).unwrap(); view.references -= 1;
        self.slots[object.slot as usize] = if view.references != 0 { EndpointSlot::ServiceReference(view) }
            else if view.generation == RawHandle::GENERATION_MASK as u32 { EndpointSlot::Retired }
            else { EndpointSlot::Vacant { next_generation: view.generation + 1 } };
        if view.references == 0 {
            let EndpointSlot::Live(mut inner) = self.slots[view.endpoint.slot as usize] else { unreachable!() };
            assert_eq!(inner.generation, view.endpoint.generation);
            inner.references -= 1;
            self.slots[view.endpoint.slot as usize] = if inner.references != 0 { EndpointSlot::Live(inner) }
                else {
                    assert!(!inner.source_live, "original publication owns WaitSource destruction");
                    if inner.generation == RawHandle::GENERATION_MASK as u32 { EndpointSlot::Retired }
                    else { EndpointSlot::Vacant { next_generation: inner.generation + 1 } }
                };
        }
    }

    fn namespace_view(&self, object: ObjectRef) -> Result<&NamespaceView, KernelStatus> {
        validate_ref(object, HandleType::Namespace)?;
        match self.slots.get(object.slot as usize) {
            Some(EndpointSlot::Namespace(view)) if view.generation == object.generation => Ok(view),
            Some(_) => Err(KernelStatus::StaleHandle),
            None => Err(KernelStatus::InvalidHandle),
        }
    }

    pub(crate) fn namespace_binding(&self, object: ObjectRef) -> Result<NamespaceBinding, KernelStatus> {
        Ok(self.namespace_view(object)?.binding)
    }

    /// A Namespace has no route of its own. Validate its distinct kind/variant/gen
    /// before exposing the single original provider endpoint to a typed IPC proof.
    pub(crate) fn namespace_endpoint(&self, object: ObjectRef) -> Result<ObjectRef, KernelStatus> {
        let view = self.namespace_view(object)?;
        self.current_revocation(view.endpoint)?;
        Ok(view.endpoint)
    }

    #[cfg(test)]
    pub(crate) fn endpoint_reference_count_for_test(
        &self,
        object: ObjectRef,
    ) -> Result<u32, KernelStatus> {
        validate_ref(object, HandleType::Endpoint)?;
        match self.slots.get(object.slot as usize) {
            Some(EndpointSlot::Live(live)) if live.generation == object.generation => {
                Ok(live.references)
            }
            Some(_) => Err(KernelStatus::StaleHandle),
            None => Err(KernelStatus::InvalidHandle),
        }
    }

    pub(crate) fn preflight_namespace_release(&self, object: ObjectRef, count: u32) -> Result<(), KernelStatus> {
        let view = self.namespace_view(object)?;
        if count == 0 || view.references < count { return Err(KernelStatus::StalePermit); }
        let Some(EndpointSlot::Live(inner)) = self.slots.get(view.endpoint.slot as usize) else {
            return Err(KernelStatus::StalePermit);
        };
        if inner.generation != view.endpoint.generation || inner.references == 0
            || (view.references == count && inner.references == 1 && inner.source_live)
        { return Err(KernelStatus::StalePermit); }
        Ok(())
    }

    fn retain_namespace(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        self.current_revocation(object)?;
        let mut view = *self.namespace_view(object)?;
        view.references = view.references.checked_add(1).ok_or(KernelStatus::ResourceExhausted)?;
        self.slots[object.slot as usize] = EndpointSlot::Namespace(view);
        Ok(())
    }

    /// A Published Endpoint retains its publication reference. Closing destroys its
    /// WaitSource before releasing that reference. Thus the last Namespace reference
    /// either leaves its inner Endpoint alive or retires an already dead source.
    fn release_namespace(&mut self, object: ObjectRef) {
        self.preflight_namespace_release(object, 1).expect("exact Namespace release was preflighted");
        let mut view = *self.namespace_view(object).expect("exact Namespace generation");
        view.references -= 1;
        self.slots[object.slot as usize] = if view.references != 0 {
            EndpointSlot::Namespace(view)
        } else if view.generation == RawHandle::GENERATION_MASK as u32 {
            EndpointSlot::Retired
        } else { EndpointSlot::Vacant { next_generation: view.generation + 1 } };
        if view.references == 0 {
            let EndpointSlot::Live(mut inner) = self.slots[view.endpoint.slot as usize] else { unreachable!() };
            assert_eq!(inner.generation, view.endpoint.generation);
            inner.references -= 1;
            self.slots[view.endpoint.slot as usize] = if inner.references != 0 {
                EndpointSlot::Live(inner)
            } else {
                assert!(!inner.source_live, "publication/closing owns the original Wait transition");
                if inner.generation == RawHandle::GENERATION_MASK as u32 { EndpointSlot::Retired }
                else { EndpointSlot::Vacant { next_generation: inner.generation + 1 } }
            };
        }
    }

    pub(crate) fn current_revocation(
        &self,
        object: ObjectRef,
    ) -> Result<RevocationStamp, KernelStatus> {
        if object.kind == HandleType::Namespace {
            return self.current_revocation(self.namespace_view(object)?.endpoint);
        }
        if object.kind == HandleType::ServiceReference {
            let view = self.service_reference(object)?;
            let Some(EndpointSlot::Live(inner)) = self.slots.get(view.endpoint.slot as usize) else { return Err(KernelStatus::StaleHandle) };
            if inner.generation != view.endpoint.generation || inner.endpoint_epoch != view.endpoint_epoch
                || !matches!(inner.state, EndpointState::Published { .. }) { return Err(KernelStatus::ProviderDead); }
            return Ok(view.revocation);
        }
        validate_ref(object, HandleType::Endpoint)?;
        match self.slots.get(object.slot as usize) {
            Some(EndpointSlot::Live(live)) if live.generation == object.generation => Ok(live.revocation),
            Some(EndpointSlot::M1SystemImport(peer)) if peer.generation == object.generation => Ok(peer.revocation),
            Some(_) => Err(KernelStatus::StaleHandle),
            None => Err(KernelStatus::InvalidHandle),
        }
    }

    #[cfg(feature="c4-memory-import")]
    pub(crate) fn is_boot_peer_import(&self,endpoint:ObjectRef)->Result<bool,KernelStatus> {
        self.current_revocation(endpoint)?;
        Ok(matches!(self.slots[endpoint.slot as usize],EndpointSlot::M1SystemImport(_)))
    }

    /// Rejoin the original import preparation to a current source root. This returns signed
    /// intent data only; the ledger must obtain `start` from its jointly borrowed live owner.
    /// Local Endpoints remain on their original route. No peer publication/Wait state is minted.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn boot_peer_source_intent(
        &self,
        endpoint: ObjectRef,
        start: crate::lifecycle::StartFact,
        root_index: u32,
        initial_handle_plan_digest: [u8; 32],
        operation: shared::kernel_abi::OperationId,
    ) -> Result<Option<shared::boot_root::InitialHandleIntent>, KernelStatus> {
        self.current_revocation(endpoint)?;
        let EndpointSlot::M1SystemImport(peer) = self.slots[endpoint.slot as usize] else {
            return Ok(None);
        };
        let ExecutionSubject::BootRoot { generation, .. } = start.context.subject else {
            return Err(KernelStatus::OperationDenied);
        };
        if peer.owner != start.process
            || peer.boot_generation != generation
            || peer.root_index != root_index
            || peer.initial_handle_plan_digest != initial_handle_plan_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        let mask = shared::boot_policy::m1_system_endpoint_import_operations(
            false,
            root_index as usize,
            peer.intent,
            peer.operation_mask,
        )
        .ok_or(KernelStatus::OperationDenied)?;
        let bit = operation
            .0
            .checked_sub(1)
            .and_then(|shift| 1u16.checked_shl(shift))
            .ok_or(KernelStatus::UnsupportedOperation)?;
        if mask & bit == 0 {
            return Err(KernelStatus::UnsupportedOperation);
        }
        Ok(Some(peer.intent))
    }

    /// Classify an exact initial peer Endpoint before MM publishes a source-only Buffer. The
    /// later invocation gate still checks the requested operation against the signed intent.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn boot_peer_owner_binding(
        &self,
        endpoint: ObjectRef,
        start: crate::lifecycle::StartFact,
        root_index: u32,
        initial_handle_plan_digest: [u8; 32],
    ) -> Result<bool, KernelStatus> {
        self.current_revocation(endpoint)?;
        let EndpointSlot::M1SystemImport(peer) = self.slots[endpoint.slot as usize] else {
            return Ok(false);
        };
        let ExecutionSubject::BootRoot { generation, .. } = start.context.subject else {
            return Err(KernelStatus::OperationDenied);
        };
        if peer.owner != start.process
            || peer.boot_generation != generation
            || peer.root_index != root_index
            || peer.initial_handle_plan_digest != initial_handle_plan_digest
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(true)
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
            Some(EndpointSlot::M1SystemImport(peer)) if peer.generation == endpoint.generation => {
                return Err(KernelStatus::OperationDenied);
            }
            Some(EndpointSlot::ServiceReference(_))
            | Some(EndpointSlot::Namespace(_))
            | Some(EndpointSlot::M1SystemImport(_))
            | Some(EndpointSlot::Live(_))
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
        let fault_mask = match live.state {
            EndpointState::Published { publication, .. }
                if publication.interface_id
                    == shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_ID
                    && publication.interface_revision
                        == shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION
                    && publication.operation_set_id
                        == shared::memory_service::MM_SYSTEM_MEMORY_OPERATION_SET_ID =>
            {
                shared::kernel_abi::ENDPOINT_FAULT_AVAILABLE
            }
            _ => 0,
        };
        if interests == 0 || interests & !(ENDPOINT_REQUEST_AVAILABLE | fault_mask) != 0 {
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

/// Short-lived endpoint/FIFO and readiness proof. The wait preview is the only cross-arena
/// evidence retained here; endpoint state itself remains untouched until the commit half.
#[must_use = "an endpoint enqueue preview must be committed or discarded before IPC abort"]
pub(crate) struct PreparedEndpointEnqueue<const THREADS: usize> {
    endpoint: ObjectRef,
    invocation: ObjectRef,
    wait_source: WaitSourceId,
    endpoint_epoch: u64,
    queue_head: usize,
    queue_len: usize,
    queue_capacity: usize,
    readiness: PreparedReadinessBatch<THREADS, 1>,
}

impl<const THREADS: usize> PreparedEndpointEnqueue<THREADS> {
    pub(crate) const fn endpoint(&self) -> ObjectRef {
        self.endpoint
    }

    pub(crate) const fn invocation(&self) -> ObjectRef {
        self.invocation
    }

    pub(crate) const fn wakes(&self) -> &WakeBatch<THREADS> {
        self.readiness.wakes()
    }

    pub(crate) const fn wait_preview(&self) -> &PreparedReadinessBatch<THREADS, 1> {
        &self.readiness
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct EndpointReceive<const THREADS: usize> {
    pub invocation: ObjectRef,
    pub wakes: WakeBatch<THREADS>,
}

/// Short-lived exact FIFO prefix proof for the split Receive path.  It contains only the
/// contiguous entries selected by the caller; the endpoint queue and its WaitSource remain
/// untouched until the joint IPC commit.
#[must_use = "a Receive prefix preview must be committed or dropped before retry"]
pub(crate) struct PreparedEndpointReceive<const PREFIX: usize> {
    endpoint: ObjectRef,
    provider: ObjectRef,
    endpoint_epoch: u64,
    wait_source: WaitSourceId,
    queue_head: usize,
    queue_len: usize,
    queue_capacity: usize,
    entries: [Option<ObjectRef>; PREFIX],
    count: usize,
    final_readiness: u32,
}

impl<const PREFIX: usize> PreparedEndpointReceive<PREFIX> {
    pub(crate) const fn endpoint(&self) -> ObjectRef {
        self.endpoint
    }

    pub(crate) const fn provider(&self) -> ObjectRef {
        self.provider
    }

    pub(crate) const fn endpoint_epoch(&self) -> u64 {
        self.endpoint_epoch
    }

    pub(crate) const fn wait_source(&self) -> WaitSourceId {
        self.wait_source
    }

    pub(crate) const fn queue_len(&self) -> usize {
        self.queue_len
    }

    pub(crate) const fn count(&self) -> usize {
        self.count
    }

    /// Project the FIFO-owned bit into the current source level immediately before the outer
    /// WaitCore preview. A prefix may have been narrowed since its original queue snapshot;
    /// neither that narrowing nor dequeue may consume another producer's readiness.
    pub(crate) fn readiness_event<const T: usize, const S: usize, const R: usize>(
        &self,
        waits: &WaitCore<T, S, R>,
    ) -> Result<(WaitSourceId, u32, bool), KernelStatus> {
        Ok((
            self.wait_source,
            waits.readiness_after_update(
                self.wait_source,
                ENDPOINT_REQUEST_AVAILABLE,
                self.final_readiness,
            )?,
            false,
        ))
    }

    pub(crate) fn entries(&self) -> &[Option<ObjectRef>] {
        &self.entries[..self.count]
    }

    /// Retain the exact snapshot while narrowing the transaction to the classified FIFO prefix.
    /// No endpoint state is reread or mutated here.
    pub(crate) fn select_count(mut self, count: usize) -> Result<Self, KernelStatus> {
        self.select_count_in_place(count)?;
        Ok(self)
    }

    /// Narrow an already initialized prefix proof without moving the proof aggregate.  Formal
    /// Receive uses this while the enclosing transaction lives in operation-local scratch.
    pub(crate) fn select_count_in_place(&mut self, count: usize) -> Result<(), KernelStatus> {
        if count == 0 || count > self.count {
            return Err(KernelStatus::InvalidDescriptor);
        }
        self.count = count;
        self.final_readiness = if self.queue_len == count {
            0
        } else {
            ENDPOINT_REQUEST_AVAILABLE
        };
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreparedProviderClosing {
    endpoint: ObjectRef,
    provider: ObjectRef,
    state_before: EndpointState,
    wait_source: WaitSourceId,
    endpoint_epoch_before: u64,
    endpoint_epoch_after: u64,
    source_live_before: bool,
    references_before: u32,
    references_after: u32,
}

impl PreparedProviderClosing {
    const fn destroy_event(&self) -> WaitEvent {
        WaitEvent::DestroySource {
            source: self.wait_source,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProviderClosingBatchDisposition {
    NoEndpoints,
    Fresh,
    AlreadyClosing,
}

#[must_use = "a provider-closing batch must commit inside one Endpoint/Wait gate"]
pub(crate) struct PreparedProviderClosingBatch<const ENDPOINTS: usize> {
    provider: ObjectRef,
    disposition: ProviderClosingBatchDisposition,
    matched_endpoint_count: usize,
    items: [Option<PreparedProviderClosing>; ENDPOINTS],
    newly_closing_count: usize,
}

impl<const ENDPOINTS: usize> PreparedProviderClosingBatch<ENDPOINTS> {
    pub(crate) const fn provider(&self) -> ObjectRef {
        self.provider
    }

    pub(crate) const fn disposition(&self) -> ProviderClosingBatchDisposition {
        self.disposition
    }

    pub(crate) const fn matched_endpoint_count(&self) -> usize {
        self.matched_endpoint_count
    }

    pub(crate) const fn newly_closing_count(&self) -> usize {
        self.newly_closing_count
    }

    /// Fresh items occupy `0..newly_closing_count`. AlreadyClosing observations occupy
    /// `0..matched_endpoint_count` and retain the WaitSourceId from first observation.
    fn stored_item_count(&self) -> Result<usize, KernelStatus> {
        if self.newly_closing_count > ENDPOINTS
            || self.matched_endpoint_count > ENDPOINTS
            || self.matched_endpoint_count < self.newly_closing_count
        {
            return Err(KernelStatus::StalePermit);
        }
        let stored = match self.disposition {
            ProviderClosingBatchDisposition::NoEndpoints => {
                if self.newly_closing_count != 0 || self.matched_endpoint_count != 0 {
                    return Err(KernelStatus::StalePermit);
                }
                0
            }
            ProviderClosingBatchDisposition::Fresh => {
                if self.newly_closing_count != self.matched_endpoint_count {
                    return Err(KernelStatus::StalePermit);
                }
                self.newly_closing_count
            }
            ProviderClosingBatchDisposition::AlreadyClosing => {
                if self.newly_closing_count != 0 || self.matched_endpoint_count == 0 {
                    return Err(KernelStatus::StalePermit);
                }
                self.matched_endpoint_count
            }
        };
        if !self.items[..stored].iter().all(Option::is_some)
            || !self.items[stored..].iter().all(Option::is_none)
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(stored)
    }

    #[cfg(test)]
    fn retained_wait_source(&self, index: usize) -> Option<WaitSourceId> {
        let stored = self.stored_item_count().ok()?;
        (index < stored)
            .then(|| self.items[index].map(|item| item.wait_source))
            .flatten()
    }

    /// Canonical slot order is inherited from `items`; the event is a pure projection of each
    /// prepared endpoint's exact WaitSource and is therefore not stored a second time.
    pub(crate) fn destroy_events(&self) -> impl ExactSizeIterator<Item = WaitEvent> + '_ {
        self.items().map(PreparedProviderClosing::destroy_event)
    }

    fn items(&self) -> impl ExactSizeIterator<Item = &PreparedProviderClosing> {
        self.items[..self.newly_closing_count]
            .iter()
            .map(|item| item.as_ref().expect("prepared prefix must be dense"))
    }

    fn into_items(self) -> impl Iterator<Item = PreparedProviderClosing> {
        self.items
            .into_iter()
            .take(self.newly_closing_count)
            .flatten()
    }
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

    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn boot_peer_owner_binding(
        &self,
        endpoint: ObjectRef,
        start: crate::lifecycle::StartFact,
        root_index: u32,
        initial_handle_plan_digest: [u8; 32],
    ) -> Result<bool, KernelStatus> {
        self.arena.boot_peer_owner_binding(
            endpoint, start, root_index, initial_handle_plan_digest,
        )
    }

    /// Borrow the unique wait mechanism while the outer boot/IPC composite already owns this
    /// Endpoint authority. This does not expose a second authority: it only lets another typed
    /// arena preflight and commit readiness in the same exclusive gate.
    pub(crate) fn wait_core_mut(&mut self) -> &mut WaitCore<THREADS, SOURCES, REGISTRATIONS> {
        self.waits
    }

    /// Read-only projection of the same joint authority. Prepare/revalidate paths use this so
    /// their signatures cannot accidentally mutate WaitCore before the composite commit gate.
    pub(crate) fn wait_core(&self) -> &WaitCore<THREADS, SOURCES, REGISTRATIONS> {
        self.waits
    }

    /// Borrow only the real Namespace/Endpoint ref facet, leaving the one WaitCore
    /// owner in this authority for the enclosing joint lifecycle transaction.
    pub(crate) fn namespace_objects<'b, O: ObjectAccess>(
        &'b mut self, external: &'b mut O,
    ) -> NamespaceObjectRouter<'b, O, ENDPOINTS, QUEUE> {
        NamespaceObjectRouter::new(self.arena, external)
    }

    /// provider 创建 unpublished endpoint。唯一初始引用属于 provider-side root
    /// handle；publication 成功后内核再持有一个独立引用。
    pub(crate) fn preflight_namespace_birth(
        &self,
        endpoint: ObjectRef,
        binding: NamespaceBinding,
    ) -> Result<PreparedNamespaceBirth, KernelStatus> {
        let live = self.locate_published(endpoint)?;
        let EndpointState::Published { publication, .. } = live.state else { unreachable!() };
        if publication.interface_id != shared::namespace::INTERFACE_ID
            || publication.interface_revision != shared::namespace::INTERFACE_REVISION
            || publication.operation_set_id != shared::namespace::OPERATION_SET_ID
            || live.provider != binding.owner
            || binding.owner.kind != HandleType::Process
            || binding.target.kind != HandleType::Process
            || binding.target.generation == 0 || binding.owner.generation == 0
            || binding.assembly_revision == 0 || binding.package_instance == 0 || binding.owner_selector == 0
        { return Err(KernelStatus::OperationDenied); }
        live.references.checked_add(1).ok_or(KernelStatus::ResourceExhausted)?;
        let (slot, generation) = self.arena.slots.iter().enumerate().find_map(|(slot, state)| {
            if let EndpointSlot::Vacant { next_generation } = state { Some((slot, *next_generation)) } else { None }
        }).ok_or(KernelStatus::ResourceExhausted)?;
        let object = ObjectRef::new(HandleType::Namespace, slot as u32, generation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        Ok(PreparedNamespaceBirth {
            object,
            view: NamespaceView { generation, references: 1, endpoint, binding },
            endpoint_references: live.references,
            revocation: live.revocation,
        })
    }

    pub(crate) fn commit_namespace_birth(&mut self, prepared: PreparedNamespaceBirth) -> ObjectRef {
        let live = self.locate_published(prepared.view.endpoint)
            .expect("namespace birth keeps the same original authority gate");
        assert_eq!(live.references, prepared.endpoint_references);
        assert_eq!(live.revocation, prepared.revocation);
        assert!(matches!(self.arena.slots[prepared.object.slot as usize],
            EndpointSlot::Vacant { next_generation } if next_generation == prepared.object.generation));
        let mut retained = *live;
        retained.references += 1;
        self.arena.slots[prepared.view.endpoint.slot as usize] = EndpointSlot::Live(retained);
        self.arena.slots[prepared.object.slot as usize] = EndpointSlot::Namespace(prepared.view);
        prepared.object
    }

    /// The caller is the actual current StartFact process, never a supplied provider ID.
    pub(crate) fn mint_service_reference(&mut self, endpoint: ObjectRef, provider: ObjectRef,
        local_key: u64, interface_id: [u64; 2], facts: [u64; shared::kernel_abi::SERVICE_REFERENCE_FACT_WORDS],
    ) -> Result<ObjectRef, KernelStatus> {
        let live = *self.locate_published(endpoint)?;
        if live.provider != provider || local_key == 0 || interface_id == [0; 2] {
            return Err(KernelStatus::OperationDenied);
        }
        let references = live.references.checked_add(1).ok_or(KernelStatus::ResourceExhausted)?;
        let (slot, generation) = self.arena.slots.iter().enumerate().find_map(|(slot, state)| {
            if let EndpointSlot::Vacant { next_generation } = state { Some((slot, *next_generation)) } else { None }
        }).ok_or(KernelStatus::ResourceExhausted)?;
        let object = ObjectRef::new(HandleType::ServiceReference, slot as u32, generation).unwrap();
        self.arena.slots[endpoint.slot as usize] = EndpointSlot::Live(LiveEndpoint { references, ..live });
        self.arena.slots[slot] = EndpointSlot::ServiceReference(ServiceReferenceView { generation,
            references: 1, endpoint, endpoint_epoch: live.endpoint_epoch, local_key, interface_id,
            revocation: RevocationStamp::new(RawHandle::new(slot as u32, generation,
                HandleType::ServiceReference).unwrap().raw(), 1), facts });
        Ok(object)
    }

    /// Revalidate the actual source object immediately before child publication in this same
    /// original arena gate. The caller separately validates its live source grant and deadline.
    /// No business facts are interpreted and no parent/dependency registry is created.
    pub(crate) fn mint_service_reference_if_live(&mut self,endpoint:ObjectRef,provider:ObjectRef,
        source:ObjectRef,local_key:u64,interface_id:[u64;2],facts:[u64;shared::kernel_abi::SERVICE_REFERENCE_FACT_WORDS],
    )->Result<ObjectRef,KernelStatus> {
        let interface=self.arena.service_reference(source)?.interface_id;
        self.resolve_service_reference(source,interface)?;
        self.mint_service_reference(endpoint,provider,local_key,interface_id,facts)
    }

    /// Return the actual provider for the outer lifecycle gate to derive checked deployment provenance.
    pub(crate) fn resolve_service_reference(&self, object: ObjectRef, expected_interface: [u64; 2])
        -> Result<(ObjectRef, u64, [u64; shared::kernel_abi::SERVICE_REFERENCE_FACT_WORDS]), KernelStatus> {
        self.arena.current_revocation(object)?;
        let view = self.arena.service_reference(object)?;
        if view.interface_id != expected_interface || view.revocation.epoch != 1 {
            return Err(KernelStatus::OperationDenied);
        }
        let live = self.locate_published(view.endpoint)?;
        Ok((live.provider, view.local_key, view.facts))
    }

    /// Issuer-owned invalidation is independent of the old grant's use-time revocation/deadline.
    /// The real provider keeps its original ref and delegates narrowed client observations.
    pub(crate) fn revoke_service_reference(&mut self, object: ObjectRef, issuer: ObjectRef)
        -> Result<(), KernelStatus> {
        let mut view = *self.arena.service_reference(object)?;
        if self.locate_published(view.endpoint)?.provider != issuer { return Err(KernelStatus::OperationDenied); }
        view.revocation.epoch = 2;
        self.arena.slots[object.slot as usize] = EndpointSlot::ServiceReference(view);
        Ok(())
    }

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
            EndpointSlot::Live(_) | EndpointSlot::M1SystemImport(_) | EndpointSlot::Namespace(_) | EndpointSlot::ServiceReference(_) | EndpointSlot::Retired => {
                unreachable!()
            }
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

    /// Allocate the original arena's receiver-local identity before either root is Live/Ready.
    /// This is a boot import preparation gate, not a live export or an RPC route. The materializer
    /// supplies its actual draft and source-owning transaction; payload observations cannot mint.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn prepare_boot_system_peer_import(
        &mut self,
        transaction: &crate::boot_generation_ledger::BootGenerationMaterialization<'_, '_>,
        draft: &BootRootLaunchDraft,
        root_index: usize,
        handle_index: usize,
    ) -> Result<ObjectRef, KernelStatus> {
        let blueprint = transaction.blueprint_ref();
        let root = blueprint
            .root(root_index)
            .ok_or(KernelStatus::StalePermit)?;
        let approval = transaction
            .initial_handle_approval(root_index, handle_index)
            .map_err(|_| KernelStatus::StalePermit)?;
        let lease = transaction
            .source_lease()
            .map_err(|_| KernelStatus::StalePermit)?;
        let local = lease
            .m1_local_source()
            .ok_or(KernelStatus::OperationDenied)?;
        let source = transaction
            .root(root_index)
            .map_err(|_| KernelStatus::StalePermit)?;
        let context = draft.context();
        if local.is_system()
            || local.workspace_id() != context.workspace.workspace.raw()
            || source.execution_context.system_workspace_id != context.workspace.workspace.raw()
            || source.execution_context.workspace_generation != context.workspace.generation
            || draft.boot_generation() != transaction.generation()
            || draft.role() != root.role
            || context.process != draft.process()
            || context.subject
                != (ExecutionSubject::BootRoot {
                    generation: transaction.generation(),
                    role: root.role,
                })
            || approval.bundle_digest() != blueprint.bundle_digest
            || approval.trust_policy_epoch() != blueprint.trust_policy_epoch
            || approval.root_index() != root.root_index
            || approval.root_role() != root.role
            || approval.initial_handle_plan_digest() != root.initial_handle_plan_digest
            || approval.handle_index() != handle_index as u32
            || approval.boot_attempt() != lease.boot_attempt()
            || approval.physical_slot_generation() != lease.physical_slot_generation()
            || approval.source_lease_epoch() != lease.source_lease_epoch()
        {
            return Err(KernelStatus::StalePermit);
        }
        let intent = approval.intent();
        let operation_mask = approval
            .peer_endpoint_operation_mask()
            .filter(|mask| {
                shared::boot_policy::m1_system_endpoint_import_operations(
                    false, root_index, intent, *mask,
                )
                .is_some()
            })
            .ok_or(KernelStatus::OperationDenied)?;
        let slot = self
            .arena
            .slots
            .iter()
            .position(|slot| matches!(slot, EndpointSlot::Vacant { .. }))
            .ok_or(KernelStatus::ResourceExhausted)?;
        let EndpointSlot::Vacant {
            next_generation: generation,
        } = self.arena.slots[slot]
        else {
            unreachable!()
        };
        let endpoint = ObjectRef::new(HandleType::Endpoint, slot as u32, generation)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let raw = RawHandle::new(endpoint.slot, endpoint.generation, endpoint.kind)
            .ok_or(KernelStatus::ResourceExhausted)?;
        // All fallible checks precede the sole arena write. No Wait resource is reserved.
        self.arena.slots[slot] = EndpointSlot::M1SystemImport(BootPeerEndpoint {
            generation,
            revocation: RevocationStamp::new(raw.raw(), 1),
            references: 1,
            boot_generation: transaction.generation(),
            root_index: root.root_index,
            handle_index: handle_index as u32,
            owner: draft.process(),
            initial_handle_plan_digest: root.initial_handle_plan_digest,
            intent,
            operation_mask,
        });
        Ok(endpoint)
    }

    /// Exact handback half shared by unstaged/staged abort and PM-start-failed normalization.
    /// The caller counts references from its original immutable initial-handle journal before
    /// the first table/permit mutation. Local providers use their existing publication journal.
    pub(crate) fn preflight_boot_peer_import_reference_set(
        &self,
        endpoint: ObjectRef,
        draft: &BootRootLaunchDraft,
        root_index: u32,
        handle_index: u32,
        initial_handle_plan_digest: [u8; 32],
        expected_references: u32,
    ) -> Result<(), KernelStatus> {
        self.arena.current_revocation(endpoint)?;
        let EndpointSlot::M1SystemImport(peer) = self.arena.slots[endpoint.slot as usize] else {
            return Err(KernelStatus::OperationDenied);
        };
        if expected_references == 0
            || peer.references != expected_references
            || peer.boot_generation != draft.boot_generation()
            || peer.owner != draft.process()
            || peer.root_index != root_index
            || peer.handle_index != handle_index
            || peer.initial_handle_plan_digest != initial_handle_plan_digest
            || shared::boot_policy::m1_system_endpoint_import_operations(
                false,
                root_index as usize,
                peer.intent,
                peer.operation_mask,
            )
            .is_none()
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    /// Effect-free proof that a prepublication rollback owns every reference to one exact
    /// unpublished Endpoint and can therefore destroy its WaitSource when the typed handle
    /// handback releases the final reference.  The caller derives `expected_references` from the
    /// sealed Boot handle journal; it is never accepted from userspace.
    pub(crate) fn preflight_unpublished_reference_set(
        &self,
        endpoint: ObjectRef,
        provider: ObjectRef,
        expected_references: u32,
    ) -> Result<(), KernelStatus> {
        let live = self.locate(endpoint)?;
        if expected_references == 0
            || live.provider != provider
            || live.state != EndpointState::Unpublished
            || !live.source_live
            || live.references != expected_references
            || live.queue_len != 0
        {
            return Err(KernelStatus::StalePermit);
        }
        self.waits
            .preflight_destroy_unregistered_source(live.wait_source)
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

    pub(crate) fn preflight_ordinary_publication<const PERMITS: usize>(
        &self, permits: &PublicationPermitArena<PERMITS>,
        prepared: OrdinaryPreparedPublication, record: OrdinaryEndpointPublication,
    ) -> Result<PreparedBootEndpointPublication, KernelStatus> {
        let (publication, issuer, seal, generation) =
            permits.prepared(record.permit, record.endpoint, prepared.context().process)?;
        if record.record.start_permit != prepared.permit() || issuer != prepared.issuer()
            || !publication.matches_boot_context(prepared.context()) {
            return Err(KernelStatus::StalePermit);
        }
        let live = self.locate(record.endpoint)?;
        if live.provider != prepared.context().process || live.state != EndpointState::Unpublished {
            return Err(KernelStatus::StalePermit);
        }
        if live.references == u32::MAX { return Err(KernelStatus::ResourceExhausted); }
        Ok(PreparedBootEndpointPublication { permit: record.permit, permit_generation: generation,
            endpoint: record.endpoint, provider: live.provider, publication,
            policy_set_digest: seal.digest(), endpoint_epoch: live.endpoint_epoch })
    }

    pub(crate) fn is_boot_provider(
        &self,
        endpoint: ObjectRef,
        provider: ObjectRef,
    ) -> Result<bool, KernelStatus> {
        // Provider classification also runs during Start/abandon/PM-loss cleanup. An exact
        // receiver-local import has no local provider; it still cannot enter a local route.
        self.arena.current_revocation(endpoint)?;
        match self.arena.slots[endpoint.slot as usize] {
            EndpointSlot::Live(live) => Ok(live.provider == provider),
            EndpointSlot::M1SystemImport(_) => Ok(false),
            EndpointSlot::Namespace(_) | EndpointSlot::ServiceReference(_) => Err(KernelStatus::WrongHandleType),
            EndpointSlot::Vacant { .. } | EndpointSlot::Retired => unreachable!(),
        }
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

    /// Read the original published Endpoint and live local provider identity. The caller must
    /// first join the same provider StartFact/Ready/source in the generation ledger. This
    /// observation never grants an importer access and never retains a queue/object reference.
    #[cfg(feature = "c4-memory-import")]
    pub(crate) fn local_workspace_advertisement<I: CallerIdentityAccess>(
        &self,
        identities: &I,
        endpoint: ObjectRef,
        instance: shared::local_workspace_channel::KernelInstance,
        index: usize,
    ) -> Result<shared::local_workspace_channel::binding::EndpointAdvertisement, KernelStatus> {
        let route = self.route(endpoint)?;
        let provider = identities.sealed_caller(route.provider)?;
        if !route.publication.matches_caller(provider) {
            return Err(KernelStatus::StalePermit);
        }
        let observation = shared::local_workspace_channel::binding::EndpointAdvertisement {
            export_id: index as u64 + 1,
            export_generation: ((endpoint.generation as u64) << 32) | endpoint.slot as u64,
            endpoint_epoch: route.endpoint_epoch,
            interface_id: route.publication.interface_id,
            interface_revision: route.publication.interface_revision,
            operation_set_id: route.publication.operation_set_id,
            invocation_policy_id: route.publication.invocation_policy_id,
            policy_set_digest: route.policy_set_digest.bytes(),
            provider: provider.received_identity()?,
            operation_mask: match index {
                0 => shared::local_workspace_channel::PACKAGE_PEER_OPERATION_MASK,
                1 => shared::local_workspace_channel::RAW_STORE_PEER_OPERATION_MASK,
                3 => 63,
                _ => return Err(KernelStatus::OperationDenied),
            },
        };
        observation
            .validate(instance, index)
            .map_err(|_| KernelStatus::StalePermit)?;
        Ok(observation)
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

    /// Effect-free bounded Receive prefix snapshot.  C3 formal Receive is admitted only when
    /// the endpoint's configured queue fits in the caller's fixed transaction capacity.
    pub(crate) fn preflight_receive_prefix<const PREFIX: usize>(
        &self,
        endpoint: ObjectRef,
        provider: ObjectRef,
        endpoint_epoch: u64,
    ) -> Result<PreparedEndpointReceive<PREFIX>, KernelStatus> {
        let live = *self.locate_published(endpoint)?;
        if live.provider != provider || live.endpoint_epoch != endpoint_epoch {
            return Err(KernelStatus::OperationDenied);
        }
        if live.queue_capacity > PREFIX {
            return Err(KernelStatus::ResourceExhausted);
        }
        if live.queue_len == 0 {
            return Err(KernelStatus::WouldBlock);
        }
        self.preflight_receive_prefix_count(endpoint, provider, endpoint_epoch, live.queue_len)
    }

    /// Same snapshot with a caller-selected prefix length, used after the read-only invocation
    /// classification has found the first live Pending head.
    pub(crate) fn preflight_receive_prefix_count<const PREFIX: usize>(
        &self,
        endpoint: ObjectRef,
        provider: ObjectRef,
        endpoint_epoch: u64,
        count: usize,
    ) -> Result<PreparedEndpointReceive<PREFIX>, KernelStatus> {
        let live = *self.locate_published(endpoint)?;
        if live.provider != provider || live.endpoint_epoch != endpoint_epoch {
            return Err(KernelStatus::OperationDenied);
        }
        if live.queue_capacity > PREFIX || count == 0 || count > PREFIX || count > live.queue_len {
            return Err(if live.queue_capacity > PREFIX {
                KernelStatus::ResourceExhausted
            } else {
                KernelStatus::InvalidDescriptor
            });
        }
        let mut entries = [None; PREFIX];
        for (index, entry) in entries.iter_mut().enumerate().take(count) {
            let slot = (live.queue_head + index) % QUEUE;
            *entry = Some(live.queue[slot].expect("bounded live queue entry must be occupied"));
        }
        let final_len = live.queue_len - count;
        Ok(PreparedEndpointReceive {
            endpoint,
            provider,
            endpoint_epoch,
            wait_source: live.wait_source,
            queue_head: live.queue_head,
            queue_len: live.queue_len,
            queue_capacity: live.queue_capacity,
            entries,
            count,
            final_readiness: if final_len == 0 {
                0
            } else {
                ENDPOINT_REQUEST_AVAILABLE
            },
        })
    }

    /// Infallible queue-only tail after the one joint WaitCore publication.  No readiness is
    /// published here; the exact final level is carried by the consumed prefix proof.
    pub(crate) fn commit_receive_prefix_after_readiness<const PREFIX: usize>(
        &mut self,
        prepared: PreparedEndpointReceive<PREFIX>,
    ) {
        self.commit_receive_prefix_after_readiness_in_place(&prepared);
    }

    /// In-place queue-only tail for callers whose outer transaction keeps the complete Receive
    /// proof in operation-local scratch.  The proof remains in its final slot and is only
    /// borrowed while the queue mutation is applied.
    pub(crate) fn commit_receive_prefix_after_readiness_in_place<const PREFIX: usize>(
        &mut self,
        prepared: &PreparedEndpointReceive<PREFIX>,
    ) {
        self.assert_receive_prefix_snapshot(prepared);
        let live = *self
            .locate_published(prepared.endpoint)
            .expect("Receive prefix endpoint must remain published");
        let mut received = live;
        for index in 0..prepared.count {
            let slot = (received.queue_head + index) % QUEUE;
            received.queue[slot] = None;
        }
        received.queue_head = (received.queue_head + prepared.count) % QUEUE;
        received.queue_len -= prepared.count;
        assert_eq!(
            if received.queue_len == 0 {
                0
            } else {
                ENDPOINT_REQUEST_AVAILABLE
            },
            prepared.final_readiness
        );
        self.arena.slots[prepared.endpoint.slot as usize] = EndpointSlot::Live(received);
    }

    /// Fail-stop fence used immediately before a joint Receive publication. Every identity and
    /// FIFO observation carried by the move-only prefix token must still be exact.
    pub(crate) fn revalidate_receive_prefix_snapshot<const PREFIX: usize>(
        &self,
        prepared: &PreparedEndpointReceive<PREFIX>,
    ) -> Result<(), KernelStatus> {
        let live = self
            .locate_published(prepared.endpoint)
            .map_err(|_| KernelStatus::StalePermit)?;
        if live.provider != prepared.provider
            || live.endpoint_epoch != prepared.endpoint_epoch
            || live.wait_source != prepared.wait_source
            || live.queue_head != prepared.queue_head
            || live.queue_len != prepared.queue_len
            || live.queue_capacity != prepared.queue_capacity
            || prepared.count > live.queue_len
        {
            return Err(KernelStatus::StalePermit);
        }
        for (index, expected) in prepared.entries().iter().copied().enumerate() {
            let slot = (live.queue_head + index) % QUEUE;
            if live.queue[slot] != expected {
                return Err(KernelStatus::StalePermit);
            }
        }
        Ok(())
    }

    pub(crate) fn assert_receive_prefix_snapshot<const PREFIX: usize>(
        &self,
        prepared: &PreparedEndpointReceive<PREFIX>,
    ) {
        self.revalidate_receive_prefix_snapshot(prepared)
            .expect("Receive prefix snapshot must remain exact");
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
        let prepared =
            self.preflight_enqueue_bound_invocation_with_readiness(endpoint, invocation)?;
        Ok(self.commit_enqueue_bound_invocation_with_readiness(prepared))
    }

    /// IPC outer transaction 在任何 visibility effect 前固定 FIFO/readiness 条件。
    /// 成功后必须保持 Endpoint+WaitCore gate，不得让其它 enqueue/receive 穿插。
    pub(crate) fn preflight_enqueue_bound_invocation(
        &self,
        endpoint: ObjectRef,
        invocation: ObjectRef,
    ) -> Result<(), KernelStatus> {
        let _ = self.preflight_enqueue_bound_invocation_with_readiness(endpoint, invocation)?;
        Ok(())
    }

    /// Effect-free enqueue proof including the exact future endpoint readiness publication.
    /// Callers may use this token to preflight a formal publication outer gate before either the
    /// FIFO or WaitCore becomes visible.
    pub(crate) fn preflight_enqueue_bound_invocation_with_readiness(
        &self,
        endpoint: ObjectRef,
        invocation: ObjectRef,
    ) -> Result<PreparedEndpointEnqueue<THREADS>, KernelStatus> {
        let mut output = MaybeUninit::uninit();
        unsafe {
            self.preflight_enqueue_bound_invocation_with_readiness_into(
                endpoint,
                invocation,
                output.as_mut_ptr(),
            )?;
            Ok(output.assume_init())
        }
    }

    /// Prepare the endpoint and WaitCore proof in its final transaction slot.
    ///
    /// # Safety
    /// `output` must be aligned writable unpublished storage, disjoint from the authorities.
    /// Only success initializes the full token; an error must not read or drop the output.
    pub(crate) unsafe fn preflight_enqueue_bound_invocation_with_readiness_into(
        &self,
        endpoint: ObjectRef,
        invocation: ObjectRef,
        output: *mut PreparedEndpointEnqueue<THREADS>,
    ) -> Result<(), KernelStatus> {
        validate_ref(invocation, HandleType::Invocation)?;
        let live = *self.locate_published(endpoint)?;
        if live.queue_len == live.queue_capacity {
            return Err(KernelStatus::ResourceExhausted);
        }
        let readiness = self.waits.readiness_after_update(
            live.wait_source,
            ENDPOINT_REQUEST_AVAILABLE,
            ENDPOINT_REQUEST_AVAILABLE,
        )?;
        unsafe {
            self.waits.preflight_publish_readiness_batch_into::<1>(
                &[(live.wait_source, readiness, false)],
                core::ptr::addr_of_mut!((*output).readiness),
            )?;
            core::ptr::addr_of_mut!((*output).endpoint).write(endpoint);
            core::ptr::addr_of_mut!((*output).invocation).write(invocation);
            core::ptr::addr_of_mut!((*output).wait_source).write(live.wait_source);
            core::ptr::addr_of_mut!((*output).endpoint_epoch).write(live.endpoint_epoch);
            core::ptr::addr_of_mut!((*output).queue_head).write(live.queue_head);
            core::ptr::addr_of_mut!((*output).queue_len).write(live.queue_len);
            core::ptr::addr_of_mut!((*output).queue_capacity).write(live.queue_capacity);
        }
        Ok(())
    }

    /// [`Self::preflight_enqueue_bound_invocation`] 后的不可失败 FIFO/readiness 发布。
    pub(crate) fn commit_enqueue_bound_invocation(
        &mut self,
        endpoint: ObjectRef,
        invocation: ObjectRef,
    ) -> EndpointEnqueue<THREADS> {
        let prepared = self
            .preflight_enqueue_bound_invocation_with_readiness(endpoint, invocation)
            .expect("enqueue preflight must precede convenience commit");
        self.commit_enqueue_bound_invocation_with_readiness(prepared)
    }

    /// Infallible FIFO/readiness commit for an exact endpoint enqueue preview.
    pub(crate) fn commit_enqueue_bound_invocation_with_readiness(
        &mut self,
        prepared: PreparedEndpointEnqueue<THREADS>,
    ) -> EndpointEnqueue<THREADS> {
        let live = *self
            .locate_published(prepared.endpoint)
            .expect("enqueue preview fixed the published endpoint identity");
        assert_eq!(live.wait_source, prepared.wait_source);
        assert_eq!(live.endpoint_epoch, prepared.endpoint_epoch);
        assert_eq!(live.queue_head, prepared.queue_head);
        assert_eq!(live.queue_len, prepared.queue_len);
        assert_eq!(live.queue_capacity, prepared.queue_capacity);
        assert!(
            live.queue_len < live.queue_capacity,
            "enqueue preview fixed one exact FIFO slot"
        );
        let expected_wakes = *prepared.readiness.wakes();
        let wakes = self
            .waits
            .commit_publish_readiness_batch(prepared.readiness);
        assert_eq!(wakes, expected_wakes);
        let mut enqueued = live;
        let tail = (enqueued.queue_head + enqueued.queue_len) % QUEUE;
        enqueued.queue[tail] = Some(prepared.invocation);
        enqueued.queue_len += 1;
        self.arena.slots[prepared.endpoint.slot as usize] = EndpointSlot::Live(enqueued);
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
        let readiness = self.waits.readiness_after_update(
            live.wait_source,
            ENDPOINT_REQUEST_AVAILABLE,
            if next_len == 0 {
                0
            } else {
                ENDPOINT_REQUEST_AVAILABLE
            },
        )?;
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
        self.prepare_provider_closing(endpoint, provider)
            .map(|_| ())
    }

    pub(crate) fn preflight_begin_provider_death(
        &self,
        provider: ObjectRef,
    ) -> Result<PreparedProviderClosingBatch<ENDPOINTS>, KernelStatus> {
        let mut output =
            core::mem::MaybeUninit::<PreparedProviderClosingBatch<ENDPOINTS>>::uninit();
        unsafe {
            self.preflight_begin_provider_death_into(provider, output.as_mut_ptr())?;
            Ok(output.assume_init())
        }
    }

    /// Direct-output provider-set preflight for the formal D90 scratch.  The endpoint array is
    /// initialized in its destination and filled one canonical slot at a time.
    pub(crate) unsafe fn preflight_begin_provider_death_into(
        &self,
        provider: ObjectRef,
        output: *mut PreparedProviderClosingBatch<ENDPOINTS>,
    ) -> Result<(), KernelStatus> {
        validate_ref(provider, HandleType::Process)?;
        core::ptr::addr_of_mut!((*output).items).write([None; ENDPOINTS]);
        let mut newly_closing_count = 0;
        let mut already_closing_count = 0;
        let mut matched_endpoint_count = 0;
        let mut saw_open = false;
        let mut saw_terminal = false;

        for (slot, state) in self.arena.slots.iter().enumerate() {
            let EndpointSlot::Live(live) = state else {
                continue;
            };
            if live.provider != provider {
                continue;
            }
            matched_endpoint_count += 1;
            match live.state {
                EndpointState::Closing | EndpointState::Dead => {
                    if live.source_live {
                        return Err(KernelStatus::WrongState);
                    }
                    let endpoint =
                        ObjectRef::new(HandleType::Endpoint, slot as u32, live.generation)
                            .expect("live endpoint slot must reconstruct its exact ObjectRef");
                    let prepared = self.prepare_already_closing_observation(endpoint, provider)?;
                    if already_closing_count >= ENDPOINTS {
                        return Err(KernelStatus::ResourceExhausted);
                    }
                    core::ptr::addr_of_mut!((*output).items[already_closing_count])
                        .write(Some(prepared));
                    already_closing_count += 1;
                    saw_terminal = true;
                }
                EndpointState::Unpublished | EndpointState::Published { .. } => {
                    if !live.source_live {
                        return Err(KernelStatus::WrongState);
                    }
                    saw_open = true;
                    let endpoint =
                        ObjectRef::new(HandleType::Endpoint, slot as u32, live.generation)
                            .expect("live endpoint slot must reconstruct its exact ObjectRef");
                    let prepared = self.prepare_provider_closing(endpoint, provider)?;
                    if newly_closing_count >= ENDPOINTS {
                        return Err(KernelStatus::ResourceExhausted);
                    }
                    core::ptr::addr_of_mut!((*output).items[newly_closing_count])
                        .write(Some(prepared));
                    newly_closing_count += 1;
                }
            }
        }

        if saw_open && saw_terminal {
            return Err(KernelStatus::WrongState);
        }

        let disposition = if matched_endpoint_count == 0 {
            ProviderClosingBatchDisposition::NoEndpoints
        } else if saw_open {
            ProviderClosingBatchDisposition::Fresh
        } else {
            ProviderClosingBatchDisposition::AlreadyClosing
        };

        core::ptr::addr_of_mut!((*output).provider).write(provider);
        core::ptr::addr_of_mut!((*output).disposition).write(disposition);
        core::ptr::addr_of_mut!((*output).matched_endpoint_count).write(matched_endpoint_count);
        core::ptr::addr_of_mut!((*output).newly_closing_count).write(newly_closing_count);
        Ok(())
    }

    /// Re-run the complete provider-set observation immediately before an outer D90 composite
    /// performs its first mutation.  This is intentionally narrower than a second commit API:
    /// it proves that every Fresh item still names the same endpoint epoch/reference shape, or
    /// that every AlreadyClosing item still retains an exactly destroyed WaitSource.  A changed
    /// provider set is rejected rather than being silently omitted from the prepared batch.
    pub(crate) fn revalidate_begin_provider_death(
        &self,
        prepared: &PreparedProviderClosingBatch<ENDPOINTS>,
    ) -> Result<(), KernelStatus> {
        validate_ref(prepared.provider, HandleType::Process)?;
        let stored = prepared.stored_item_count()?;
        let mut matched_endpoint_count = 0;
        let mut newly_closing_count = 0;
        let mut already_closing_count = 0;
        let mut saw_open = false;
        let mut saw_terminal = false;
        for (slot, state) in self.arena.slots.iter().enumerate() {
            let EndpointSlot::Live(live) = state else {
                continue;
            };
            if live.provider != prepared.provider {
                continue;
            }
            matched_endpoint_count += 1;
            match live.state {
                EndpointState::Closing | EndpointState::Dead => {
                    if live.source_live {
                        return Err(KernelStatus::StalePermit);
                    }
                    let endpoint =
                        ObjectRef::new(HandleType::Endpoint, slot as u32, live.generation)
                            .ok_or(KernelStatus::StalePermit)?;
                    if already_closing_count >= stored {
                        return Err(KernelStatus::StalePermit);
                    }
                    let saved =
                        prepared.items[already_closing_count].ok_or(KernelStatus::StalePermit)?;
                    if saved.endpoint != endpoint
                        || saved.provider != prepared.provider
                        || saved.state_before != live.state
                        || saved.endpoint_epoch_before != live.endpoint_epoch
                        || saved.endpoint_epoch_after != live.endpoint_epoch
                        || saved.source_live_before
                        || saved.references_before != live.references
                        || saved.references_after != live.references
                        || saved.wait_source != live.wait_source
                    {
                        return Err(KernelStatus::StalePermit);
                    }
                    self.waits
                        .preflight_observe_source_destroyed(saved.wait_source)?;
                    already_closing_count += 1;
                    saw_terminal = true;
                }
                EndpointState::Unpublished | EndpointState::Published { .. } => {
                    if !live.source_live {
                        return Err(KernelStatus::StalePermit);
                    }
                    saw_open = true;
                    let endpoint =
                        ObjectRef::new(HandleType::Endpoint, slot as u32, live.generation)
                            .ok_or(KernelStatus::StalePermit)?;
                    let current = self.prepare_provider_closing(endpoint, prepared.provider)?;
                    if newly_closing_count >= prepared.newly_closing_count
                        || prepared.items[newly_closing_count] != Some(current)
                    {
                        return Err(KernelStatus::StalePermit);
                    }
                    newly_closing_count += 1;
                }
            }
        }
        if matched_endpoint_count != prepared.matched_endpoint_count
            || newly_closing_count != prepared.newly_closing_count
            || already_closing_count
                != if prepared.disposition == ProviderClosingBatchDisposition::AlreadyClosing {
                    stored
                } else {
                    0
                }
            || (if matched_endpoint_count == 0 {
                prepared.disposition != ProviderClosingBatchDisposition::NoEndpoints
            } else if saw_open {
                saw_terminal || prepared.disposition != ProviderClosingBatchDisposition::Fresh
            } else {
                prepared.disposition != ProviderClosingBatchDisposition::AlreadyClosing
            })
        {
            return Err(KernelStatus::StalePermit);
        }
        Ok(())
    }

    pub(crate) fn commit_begin_provider_death_state_only(
        &mut self,
        prepared: PreparedProviderClosingBatch<ENDPOINTS>,
    ) {
        for item in prepared.items() {
            self.assert_provider_closing_matches(item);
        }
        for item in prepared.into_items() {
            self.commit_provider_closing_state_only_unchecked(item);
        }
    }

    /// In-place provider-closing commit used by the formal terminal continuation. Each endpoint
    /// proof is consumed from its `Option` slot individually; the batch aggregate never crosses
    /// the post-switch call boundary by value.
    pub(crate) fn commit_begin_provider_death_state_only_in_place(
        &mut self,
        prepared: &mut PreparedProviderClosingBatch<ENDPOINTS>,
    ) {
        for item in prepared.items() {
            self.assert_provider_closing_matches(item);
        }
        for item in prepared.items[..prepared.newly_closing_count]
            .iter_mut()
            .map(|item| item.take().expect("prepared provider prefix must be dense"))
        {
            self.commit_provider_closing_state_only_unchecked(item);
        }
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
        let prepared = self.prepare_provider_closing(endpoint, provider)?;
        let wait_preview = self
            .waits
            .preflight_wait_event_batch::<1>(&[prepared.destroy_event()])?;
        self.assert_provider_closing_matches(&prepared);
        self.commit_provider_closing_state_only_unchecked(prepared);
        Ok(self.waits.commit_wait_event_batch(wait_preview))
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
            Some(EndpointSlot::M1SystemImport(peer)) if peer.generation == endpoint.generation => {
                Err(KernelStatus::OperationDenied)
            }
            Some(EndpointSlot::ServiceReference(_))
            | Some(EndpointSlot::Namespace(_))
            | Some(EndpointSlot::M1SystemImport(_))
            | Some(EndpointSlot::Live(_))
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

    fn prepare_provider_closing(
        &self,
        endpoint: ObjectRef,
        provider: ObjectRef,
    ) -> Result<PreparedProviderClosing, KernelStatus> {
        let live = self.locate(endpoint)?;
        if live.provider != provider {
            return Err(KernelStatus::OperationDenied);
        }
        if matches!(live.state, EndpointState::Closing | EndpointState::Dead) {
            return Err(KernelStatus::AlreadyCompleted);
        }
        if !live.source_live {
            return Err(KernelStatus::WrongState);
        }
        let endpoint_epoch_after = live
            .endpoint_epoch
            .checked_add(1)
            .ok_or(KernelStatus::ResourceExhausted)?;
        let references_after = match live.state {
            EndpointState::Published { .. } => live.references,
            EndpointState::Unpublished => live
                .references
                .checked_add(1)
                .ok_or(KernelStatus::ResourceExhausted)?,
            EndpointState::Closing | EndpointState::Dead => unreachable!(),
        };
        self.waits.preflight_destroy_source(live.wait_source)?;
        Ok(PreparedProviderClosing {
            endpoint,
            provider,
            state_before: live.state,
            wait_source: live.wait_source,
            endpoint_epoch_before: live.endpoint_epoch,
            endpoint_epoch_after,
            source_live_before: live.source_live,
            references_before: live.references,
            references_after,
        })
    }

    fn prepare_already_closing_observation(
        &self,
        endpoint: ObjectRef,
        provider: ObjectRef,
    ) -> Result<PreparedProviderClosing, KernelStatus> {
        let live = self.locate(endpoint)?;
        if live.provider != provider {
            return Err(KernelStatus::OperationDenied);
        }
        if !matches!(live.state, EndpointState::Closing | EndpointState::Dead) {
            return Err(KernelStatus::WrongState);
        }
        if live.source_live {
            return Err(KernelStatus::WrongState);
        }
        self.waits
            .preflight_observe_source_destroyed(live.wait_source)?;
        Ok(PreparedProviderClosing {
            endpoint,
            provider,
            state_before: live.state,
            wait_source: live.wait_source,
            endpoint_epoch_before: live.endpoint_epoch,
            endpoint_epoch_after: live.endpoint_epoch,
            source_live_before: false,
            references_before: live.references,
            references_after: live.references,
        })
    }

    fn assert_provider_closing_matches(&self, prepared: &PreparedProviderClosing) {
        assert_eq!(prepared.endpoint.kind, HandleType::Endpoint);
        let slot = prepared.endpoint.slot as usize;
        assert!(slot < ENDPOINTS);
        let EndpointSlot::Live(live) = self.arena.slots[slot] else {
            panic!("provider-closing preflight fixed one live Endpoint slot")
        };
        assert_eq!(live.generation, prepared.endpoint.generation);
        assert_eq!(live.provider, prepared.provider);
        assert_eq!(live.state, prepared.state_before);
        assert_eq!(live.wait_source, prepared.wait_source);
        assert_eq!(live.endpoint_epoch, prepared.endpoint_epoch_before);
        assert_eq!(live.source_live, prepared.source_live_before);
        assert_eq!(live.references, prepared.references_before);
    }

    fn commit_provider_closing_state_only_unchecked(&mut self, prepared: PreparedProviderClosing) {
        let slot = prepared.endpoint.slot as usize;
        let EndpointSlot::Live(live) = self.arena.slots[slot] else {
            unreachable!("the complete provider-closing batch was asserted before its first write")
        };
        let mut closing = live;
        closing.state = EndpointState::Closing;
        closing.endpoint_epoch = prepared.endpoint_epoch_after;
        closing.source_live = false;
        closing.references = prepared.references_after;
        self.arena.slots[slot] = EndpointSlot::Live(closing);
    }

    fn destroy_zero_ref(&mut self, slot: usize) -> Result<(), KernelStatus> {
        let live = match self.arena.slots[slot] {
            EndpointSlot::Live(live) => live,
            EndpointSlot::Vacant { .. }
            | EndpointSlot::M1SystemImport(_)
            | EndpointSlot::Namespace(_)
            | EndpointSlot::ServiceReference(_)
            | EndpointSlot::Retired => return Err(KernelStatus::StaleHandle),
        };
        if live.references != 0 {
            return Err(KernelStatus::OperationDenied);
        }
        if live.source_live {
            let wakes = self.waits.destroy_source(live.wait_source)?;
            debug_assert!(wakes.as_slice().is_empty());
        }
        self.arena.slots[slot] = if live.generation == RawHandle::GENERATION_MASK as u32 {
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
        self.arena.current_revocation(object)
    }

    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        self.locate(object)?;
        Err(KernelStatus::WrongHandleType)
    }

    fn read_buffer_exact(&self, object: ObjectRef, _output: &mut [u8]) -> Result<(), KernelStatus> {
        self.locate(object)?;
        Err(KernelStatus::WrongHandleType)
    }

    fn preflight_final_reference_release(&self, object: ObjectRef, count: u32) -> Result<(), KernelStatus> {
        if object.kind == HandleType::ServiceReference { self.arena.preflight_service_reference_release(object, count) }
        else if object.kind == HandleType::Namespace { self.arena.preflight_namespace_release(object, count) }
        else { Err(KernelStatus::UnsupportedOperation) }
    }
    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object.kind == HandleType::ServiceReference { return self.arena.retain_service_reference(object); }
        self.arena.current_revocation(object)?;
        if object.kind == HandleType::Namespace { return self.arena.retain_namespace(object); }
        if let EndpointSlot::M1SystemImport(mut peer) = self.arena.slots[object.slot as usize] {
            peer.references = peer
                .references
                .checked_add(1)
                .ok_or(KernelStatus::ResourceExhausted)?;
            self.arena.slots[object.slot as usize] = EndpointSlot::M1SystemImport(peer);
            return Ok(());
        }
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
        if object.kind == HandleType::ServiceReference { self.arena.release_service_reference(object); return; }
        if self.arena.current_revocation(object).is_err() {
            debug_assert!(false, "release requires exact live endpoint reference");
            return;
        }
        if object.kind == HandleType::Namespace { self.arena.release_namespace(object); return; }
        if let EndpointSlot::M1SystemImport(mut peer) = self.arena.slots[object.slot as usize] {
            peer.references = peer
                .references
                .checked_sub(1)
                .expect("peer endpoint reference count cannot underflow");
            self.arena.slots[object.slot as usize] = if peer.references != 0 {
                EndpointSlot::M1SystemImport(peer)
            } else if peer.generation == RawHandle::GENERATION_MASK as u32 {
                EndpointSlot::Retired
            } else {
                EndpointSlot::Vacant {
                    next_generation: peer.generation + 1,
                }
            };
            return;
        }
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
    #[cfg(feature = "c4-memory-import")]
    extern crate std;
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

    fn namespace_publication() -> EndpointPublication {
        EndpointPublication { interface_id: shared::namespace::INTERFACE_ID,
            interface_revision: shared::namespace::INTERFACE_REVISION,
            operation_set_id: shared::namespace::OPERATION_SET_ID, ..publication() }
    }

    fn namespace_binding(provider: ObjectRef) -> NamespaceBinding {
        NamespaceBinding { owner: provider, boot_generation: BootGenerationId::new(19).unwrap(),
            target: object(HandleType::Process, 2), assembly_revision: 23,
            package_instance: 29, owner_selector: 31 }
    }

    #[test]
    fn service_reference_conditional_mint_linearizes_against_source_revoke() {
        use runtime_native::trap::TrapCall;
        use shared::kernel_abi::{AbsoluteDeadline,decode_request};
        let endpoint_handle=RawHandle::new(1,1,HandleType::Endpoint).unwrap();
        let descriptor=RawHandle::new(2,1,HandleType::Buffer).unwrap();
        let source_handle=RawHandle::new(3,1,HandleType::ServiceReference).unwrap();
        let call=TrapCall::endpoint_mint_service_reference_if_live(endpoint_handle,descriptor,
            source_handle,1,AbsoluteDeadline::new(100,1)).unwrap();
        assert!(decode_request(call.call() as u64,call.words()).is_ok());
        let mut arena=EndpointArena::<5,2>::new();let mut waits=Core::new();
        let source_provider=object(HandleType::Process,1);let child_provider=object(HandleType::Process,2);
        let mut authority=EndpointAuthority::new(&mut arena,&mut waits);
        let source_endpoint=authority.create_unpublished(source_provider,1).unwrap();
        authority.publish_fixture(source_endpoint,source_provider,publication()).unwrap();
        let child_endpoint=authority.create_unpublished(child_provider,1).unwrap();
        authority.publish_fixture(child_endpoint,child_provider,publication()).unwrap();
        let source=authority.mint_service_reference(source_endpoint,source_provider,1,[70,1],[11;10]).unwrap();
        assert!(authority.resolve_service_reference(source,[70,1]).is_ok());
        let child=authority.mint_service_reference_if_live(child_endpoint,child_provider,source,1,[71,1],[12;10]).unwrap();
        authority.revoke_service_reference(source,source_provider).unwrap();
        // Admission that committed first survives; there is deliberately no ongoing dependency.
        assert_eq!(authority.resolve_service_reference(child,[71,1]),Ok((child_provider,1,[12;10])));
        authority.release(child);
        let before=authority.arena.endpoint_reference_count_for_test(child_endpoint).unwrap();
        assert_eq!(authority.mint_service_reference_if_live(child_endpoint,child_provider,source,2,[71,1],[12;10]),
            Err(KernelStatus::OperationDenied));
        assert_eq!(authority.arena.endpoint_reference_count_for_test(child_endpoint).unwrap(),before);
    }

    #[test]
    fn service_reference_real_reply_borrow_delegate_move_and_provider_death() {
        use crate::capability::{HandleTable, TransferRequest, prepare_result_attachments,
            abort_result_attachments, preflight_publish_result_attachments, commit_publish_result_attachments,
            preflight_result_attachment_delivery, commit_result_attachment_delivery, prepare_request_attachments,
            preflight_publish_request_attachments, commit_publish_request_attachments,
            preflight_request_attachment_delivery, commit_request_attachment_delivery, release_request_attachments};
        use security::{Deadline, GrantBounds, GrantCeiling};
        use shared::kernel_abi::TransferMode;
        use runtime_native::trap::{TrapCall, KernelCallSuccess, service_reference_from_call_success,
            service_reference_local_key_from_call_success};
        use shared::kernel_abi::{ServiceReferenceMint, ServiceReferenceResolve, AbsoluteDeadline};
        let mint = ServiceReferenceMint { local_key: 9, interface_id: [70, 1], rights: 7,
            operation_budget_ceiling: 1, delegation_depth: 2, facts: [11; 10] };
        let mut bytes = mint.encode().unwrap(); assert_eq!(ServiceReferenceMint::decode(&bytes), Some(mint));
        bytes[41] = 1; assert_eq!(ServiceReferenceMint::decode(&bytes), None);
        let endpoint_handle = RawHandle::new(0, 1, HandleType::Endpoint).unwrap();
        let reference_handle = RawHandle::new(1, 1, HandleType::ServiceReference).unwrap();
        TrapCall::endpoint_mint_service_reference(endpoint_handle,
            RawHandle::new(2, 1, HandleType::Buffer).unwrap(), AbsoluteDeadline::new(100, 1)).unwrap();
        let resolve = ServiceReferenceResolve { issuer: shared::caller_source::CallerSource::new([8; 32], 1).unwrap(),
            interface_id: [70, 1] };
        let mut bytes = resolve.encode().unwrap(); assert_eq!(ServiceReferenceResolve::decode(&bytes), Some(resolve));
        bytes[14] = 1; assert_eq!(ServiceReferenceResolve::decode(&bytes), None);
        TrapCall::service_reference_resolve(reference_handle, 1,
            RawHandle::new(2, 1, HandleType::Buffer).unwrap(), 0x1000, AbsoluteDeadline::new(100, 1)).unwrap();
        TrapCall::revoke_service_reference(reference_handle).unwrap();
        TrapCall::close_service_reference(reference_handle).unwrap();
        assert_eq!(service_reference_from_call_success(KernelCallSuccess { words: [reference_handle.raw(), 0, 0] }), Ok(reference_handle));
        assert!(service_reference_from_call_success(KernelCallSuccess { words: [endpoint_handle.raw(), 0, 0] }).is_err());
        assert_eq!(service_reference_local_key_from_call_success(KernelCallSuccess { words: [9, 80, 0] }), Ok(9));
        assert!(service_reference_local_key_from_call_success(KernelCallSuccess { words: [9, 70, 1] }).is_err());
        let mut arena = EndpointArena::<4, 2>::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 1).unwrap();
        authority.publish_fixture(endpoint, provider, publication()).unwrap();
        let before = authority.arena.endpoint_reference_count_for_test(endpoint).unwrap();
        assert_eq!(authority.mint_service_reference(endpoint, object(HandleType::Process, 2), 9, [70, 1], [11; 10]),
            Err(KernelStatus::OperationDenied));
        assert_eq!(authority.arena.endpoint_reference_count_for_test(endpoint).unwrap(), before);
        let reference = authority.mint_service_reference(endpoint, provider, 9, [70, 1], [11; 10]).unwrap();
        assert_eq!(authority.arena.endpoint_reference_count_for_test(endpoint).unwrap(), before + 1);
        let bounds = GrantBounds::new(Rights::from_bits(7), Deadline::new(100, 1), 1, 2);
        let mut issuer = HandleTable::<8>::new();
        let mut client = HandleTable::<8>::new();
        let mut consumer = HandleTable::<8>::new();
        let handle = issuer.issue(reference, GrantCeiling::new(bounds, authority.current_revocation(reference).unwrap())).unwrap();
        assert_eq!(issuer.duplicate(handle, bounds, &mut authority), Err(KernelStatus::OperationDenied));
        let invocation = object(HandleType::Invocation, 10);
        let transfer = TransferRequest { source: handle, mode: TransferMode::Move, requested: bounds };
        prepare_result_attachments(&mut issuer, &mut client, &[transfer], invocation, &mut authority, Deadline::new(1, 1)).unwrap();
        abort_result_attachments(&mut issuer, &mut client, invocation, &mut authority).unwrap();
        assert!(issuer.resolve(handle, HandleType::ServiceReference, Rights::from_bits(7)).is_ok());
        prepare_result_attachments(&mut issuer, &mut client, &[transfer], invocation, &mut authority, Deadline::new(1, 1)).unwrap();
        let count = preflight_publish_result_attachments(&issuer, &client, invocation).unwrap();
        commit_publish_result_attachments(&mut issuer, &mut client, invocation, count);
        assert_eq!(issuer.resolve(handle, HandleType::ServiceReference, Rights::NONE), Err(KernelStatus::StaleHandle));
        assert_eq!(preflight_result_attachment_delivery(&client, invocation, &authority, Deadline::new(2, 1)), Ok(1));
        let mut delivered = [RawHandle::INVALID; 1];
        commit_result_attachment_delivery(&mut client, invocation, &mut delivered).unwrap();
        let owned = delivered[0];
        assert_eq!(preflight_result_attachment_delivery(&client, invocation, &authority, Deadline::new(2, 1)), Err(KernelStatus::StalePermit));
        let actual = client.resolve(owned, HandleType::ServiceReference, Rights::from_bits(7)).unwrap().object;
        assert_eq!(authority.resolve_service_reference(actual, [70, 1]), Ok((provider, 9, [11; 10])));
        assert_eq!(authority.resolve_service_reference(actual, [71, 1]),
            Err(KernelStatus::OperationDenied));
        let narrower = GrantBounds::new(Rights::from_bits(1), Deadline::new(80, 1), 1, 1);
        for mode in [TransferMode::Borrow, TransferMode::Delegate, TransferMode::Move] {
            let operation = object(HandleType::Invocation, 11 + mode as u32);
            prepare_request_attachments(&mut client, &mut consumer,
                &[TransferRequest { source: owned, mode, requested: narrower }], operation,
                &mut authority, Deadline::new(3, 1)).unwrap();
            let count = preflight_publish_request_attachments(&client, &consumer, operation).unwrap();
            commit_publish_request_attachments(&mut client, &mut consumer, operation, count);
            preflight_request_attachment_delivery(&consumer, operation, &authority, Deadline::new(4, 1)).unwrap();
            commit_request_attachment_delivery(&mut consumer, operation, &mut delivered).unwrap();
            let received = delivered[0];
            assert!(consumer.resolve(received, HandleType::ServiceReference, Rights::from_bits(1)).is_ok());
            assert_eq!(consumer.resolve(received, HandleType::ServiceReference, Rights::from_bits(2)), Err(KernelStatus::OperationDenied));
            release_request_attachments(&mut consumer, operation, &mut authority).unwrap();
            if mode == TransferMode::Borrow {
                assert_eq!(consumer.resolve(received, HandleType::ServiceReference, Rights::NONE), Err(KernelStatus::StaleHandle));
                assert!(client.resolve(owned, HandleType::ServiceReference, Rights::NONE).is_ok());
            } else if mode == TransferMode::Delegate {
                consumer.close(received, &mut authority).unwrap();
                assert!(client.resolve(owned, HandleType::ServiceReference, Rights::NONE).is_ok());
            } else {
                assert_eq!(client.resolve(owned, HandleType::ServiceReference, Rights::NONE), Err(KernelStatus::StaleHandle));
                authority.provider_died(endpoint, provider).unwrap();
                assert_eq!(authority.current_revocation(reference), Err(KernelStatus::ProviderDead));
                assert_eq!(authority.resolve_service_reference(reference, [70, 1]), Err(KernelStatus::ProviderDead));
                assert_eq!(authority.retain(reference), Err(KernelStatus::ProviderDead));
                // Actual D90/final Close drains revoked objects without consulting use-time liveness.
                assert_eq!(consumer.close_all(&mut authority), Ok(1));
            }
        }
        assert_eq!(authority.current_revocation(reference), Err(KernelStatus::StaleHandle));
        authority.release(endpoint);
        let next = authority.create_unpublished(provider, 1).unwrap();
        authority.publish_fixture(next, provider, publication()).unwrap();
        let replacement = authority.mint_service_reference(next, provider, 9, [70, 1], [11; 10]).unwrap();
        assert_eq!(replacement.slot, reference.slot); assert_ne!(replacement.generation, reference.generation);
        assert_eq!(authority.resolve_service_reference(reference, [70, 1]), Err(KernelStatus::StaleHandle));
        authority.release(replacement); authority.provider_died(next, provider).unwrap(); authority.release(next);
    }

    #[test]
    fn namespace_uses_real_variant_and_one_inner_reference_without_wait_capacity() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 1).unwrap();
        authority.publish_fixture(endpoint, provider, namespace_publication()).unwrap();
        // Exhaust the original WaitCore after the shared provider's one source.
        let spare = core::array::from_fn::<_, 4, _>(|_| authority.wait_core_mut().create_source().unwrap());
        assert_eq!(authority.wait_core_mut().create_source(), Err(KernelStatus::ResourceExhausted));
        let expected = namespace_binding(provider);
        let prepared = authority.preflight_namespace_birth(endpoint, expected).unwrap();
        let namespace = prepared.object();
        assert!(matches!(authority.arena.slots[namespace.slot as usize], EndpointSlot::Vacant { .. }));
        let before = match authority.arena.slots[endpoint.slot as usize] {
            EndpointSlot::Live(live) => live.references, _ => unreachable!(),
        };
        assert_eq!(authority.commit_namespace_birth(prepared), namespace);
        assert_eq!(authority.arena.namespace_binding(namespace), Ok(expected));
        assert_eq!(authority.current_revocation(namespace), authority.current_revocation(endpoint));
        assert_eq!(authority.arena.namespace_endpoint(namespace), Ok(endpoint));
        assert_eq!(match authority.arena.slots[endpoint.slot as usize] {
            EndpointSlot::Live(live) => live.references, _ => unreachable!(),
        }, before + 1);
        authority.retain(namespace).unwrap();
        authority.release(namespace);
        assert_eq!(authority.arena.namespace_binding(namespace), Ok(expected));
        authority.release(namespace);
        assert_eq!(authority.current_revocation(namespace), Err(KernelStatus::StaleHandle));
        assert_eq!(match authority.arena.slots[endpoint.slot as usize] {
            EndpointSlot::Live(live) => live.references, _ => unreachable!(),
        }, before);
        for source in spare { authority.wait_core_mut().destroy_source(source).unwrap(); }
    }

    #[test]
    fn namespace_retag_stale_generation_and_repeated_birth_cannot_alias_an_endpoint() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 1).unwrap();
        authority.publish_fixture(endpoint, provider, namespace_publication()).unwrap();
        let mut previous: Option<ObjectRef> = None;
        for _ in 0..16 {
            let prepared = authority.preflight_namespace_birth(endpoint, namespace_binding(provider)).unwrap();
            let namespace = authority.commit_namespace_birth(prepared);
            if let Some(old) = previous {
                assert_eq!(namespace.slot, old.slot);
                assert_eq!(namespace.generation, old.generation + 1);
                assert_eq!(authority.current_revocation(old), Err(KernelStatus::StaleHandle));
            }
            let forged_endpoint = ObjectRef::new(HandleType::Endpoint, namespace.slot, namespace.generation).unwrap();
            assert!(authority.route(forged_endpoint).is_err());
            let forged_namespace = ObjectRef::new(HandleType::Namespace, endpoint.slot, endpoint.generation).unwrap();
            assert!(authority.current_revocation(forged_namespace).is_err());
            authority.release(namespace);
            previous = Some(namespace);
        }
        assert!(authority.route(endpoint).is_ok());
    }

    #[test]
    fn namespace_final_release_after_provider_death_retires_the_real_inner_endpoint() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 1).unwrap();
        authority.publish_fixture(endpoint, provider, namespace_publication()).unwrap();
        let prepared = authority.preflight_namespace_birth(endpoint, namespace_binding(provider)).unwrap();
        let namespace = authority.commit_namespace_birth(prepared);
        let original = authority.current_revocation(namespace).unwrap();
        authority.release(endpoint);
        authority.provider_died(endpoint, provider).unwrap();
        // Provider death advances the routing epoch but retains the same object identity until
        // the last Namespace reference retires this Endpoint generation.
        assert_eq!(authority.endpoint_epoch(endpoint), Ok(2));
        assert_eq!(authority.current_revocation(namespace), Ok(original));
        assert_eq!(authority.route(endpoint), Err(KernelStatus::ProviderDead));
        authority.arena.preflight_namespace_release(namespace, 1).unwrap();
        authority.release(namespace);
        assert_eq!(authority.current_revocation(endpoint), Err(KernelStatus::StaleHandle));
        assert_eq!(authority.current_revocation(namespace), Err(KernelStatus::StaleHandle));
        // Both slots and the actual provider WaitSource are reusable.
        let next = authority.create_unpublished(provider, 1).unwrap();
        assert_eq!(next.slot, endpoint.slot);
        assert_eq!(next.generation, endpoint.generation + 1);
        assert_ne!(authority.current_revocation(next).unwrap(), original);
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
                bulk_terminal_disposition: crate::invocation::BulkTerminalDisposition::NoBulk,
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
        let source_before = authority.waits.source_snapshot(source).unwrap();
        let prepared = authority
            .preflight_enqueue_bound_invocation_with_readiness(endpoint, invocation)
            .unwrap();
        assert_eq!(prepared.wakes().as_slice(), &[wait]);
        assert_eq!(authority.queue_len(endpoint), Ok(0));
        assert_eq!(authority.waits.source_snapshot(source), Ok(source_before));
        let enqueued = authority.commit_enqueue_bound_invocation_with_readiness(prepared);
        assert_eq!(enqueued.wakes.as_slice(), &[wait]);
        assert_eq!(authority.queue_len(endpoint), Ok(1));
        let received = authority.receive(endpoint, provider, 1).unwrap();
        assert_eq!(received.invocation, invocation);
        assert_eq!(authority.queue_len(endpoint), Ok(0));
        assert_eq!(authority.waits.take_result(wait).unwrap().user_key, 77);
    }

    #[test]
    fn fifo_changes_preserve_other_source_readiness_through_narrowed_receive() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        authority
            .publish_fixture(endpoint, provider, publication())
            .unwrap();
        let source = authority.locate_published(endpoint).unwrap().wait_source;
        // A second internal producer owns this bit. No public fault operation is admitted yet.
        authority.waits.publish_readiness(source, 2).unwrap();
        let first = object(HandleType::Invocation, 8);
        let second = object(HandleType::Invocation, 9);
        authority.enqueue_bound_invocation(endpoint, first).unwrap();
        authority
            .enqueue_bound_invocation(endpoint, second)
            .unwrap();
        assert_eq!(authority.waits.source_snapshot(source), Ok((3, 3)));
        let mut prefix = authority
            .preflight_receive_prefix::<2>(endpoint, provider, 1)
            .unwrap();
        prefix.select_count_in_place(1).unwrap();
        let event = prefix.readiness_event(authority.waits).unwrap();
        assert_eq!(event, (source, 3, false));
        let preview = authority
            .waits
            .preflight_publish_readiness_batch::<1>(&[event])
            .unwrap();
        authority.waits.commit_publish_readiness_batch(preview);
        authority.commit_receive_prefix_after_readiness(prefix);
        assert_eq!(authority.queue_len(endpoint), Ok(1));
        assert_eq!(authority.waits.source_snapshot(source), Ok((4, 3)));
        assert_eq!(
            authority.receive(endpoint, provider, 1).unwrap().invocation,
            second
        );
        assert_eq!(authority.waits.source_snapshot(source), Ok((5, 2)));
        authority.enqueue_bound_invocation(endpoint, first).unwrap();
        let prefix = authority
            .preflight_receive_prefix::<2>(endpoint, provider, 1)
            .unwrap();
        // Derive the full level at wait preflight, not at the earlier queue snapshot.
        authority.waits.publish_readiness(source, 1).unwrap();
        let event = prefix.readiness_event(authority.waits).unwrap();
        assert_eq!(event, (source, 0, false));
        let preview = authority
            .waits
            .preflight_publish_readiness_batch::<1>(&[event])
            .unwrap();
        authority.waits.commit_publish_readiness_batch(preview);
        authority.commit_receive_prefix_after_readiness(prefix);
        assert_eq!(authority.waits.source_snapshot(source), Ok((8, 0)));
    }

    #[test]
    fn enqueue_readiness_preview_rejects_registering_without_mutation() {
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
        let source = authority.locate(endpoint).unwrap().wait_source;
        let WaitStart::Prepared(wait) = authority
            .waits
            .prepare_wait(
                thread,
                &[WaitSpec {
                    source,
                    interests: ENDPOINT_REQUEST_AVAILABLE,
                    observed_sequence: 0,
                    user_key: 9,
                }],
                security::Deadline::new(100, 1),
                security::Deadline::new(1, 1),
            )
            .unwrap()
        else {
            panic!("empty endpoint must register")
        };
        let source_before = authority.waits.source_snapshot(source).unwrap();
        assert!(matches!(
            authority.preflight_enqueue_bound_invocation_with_readiness(
                endpoint,
                object(HandleType::Invocation, 9),
            ),
            Err(KernelStatus::OperationDenied)
        ));
        assert_eq!(authority.queue_len(endpoint), Ok(0));
        assert_eq!(authority.waits.source_snapshot(source), Ok(source_before));
        assert_eq!(authority.waits.registration_count(), 1);
        assert_eq!(
            authority
                .waits
                .cancel_wait(wait, crate::wait::CancelCause::Cancelled),
            Ok(false)
        );
    }

    #[test]
    fn unpublished_reference_preflight_rejects_an_endpoint_with_an_active_waiter() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let thread = ThreadKey::new(0, 1).unwrap();
        waits.bind_thread(thread).unwrap();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        let source = authority.locate(endpoint).unwrap().wait_source;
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
            panic!("empty unpublished endpoint must register")
        };
        let snapshot_before = authority.waits.source_snapshot(source).unwrap();

        assert_eq!(
            authority.preflight_unpublished_reference_set(endpoint, provider, 1),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(authority.waits.source_snapshot(source), Ok(snapshot_before));
        assert_eq!(authority.waits.registration_count(), 1);

        assert_eq!(
            authority
                .waits
                .cancel_wait(wait, crate::wait::CancelCause::Cancelled),
            Ok(false)
        );
        assert_eq!(authority.waits.registration_count(), 0);
        assert_eq!(
            authority.preflight_unpublished_reference_set(endpoint, provider, 1),
            Ok(())
        );
    }

    #[test]
    fn bounded_receive_prefix_rejects_wrong_provider_epoch_generation_and_capacity_without_mutation(
    ) {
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
        let source = authority
            .resolve_wait_source(
                endpoint,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                ENDPOINT_REQUEST_AVAILABLE,
            )
            .unwrap();
        let source_before = authority.waits.source_snapshot(source).unwrap();
        assert!(matches!(
            authority.preflight_receive_prefix::<2>(endpoint, attacker, 1),
            Err(KernelStatus::OperationDenied)
        ));
        assert!(matches!(
            authority.preflight_receive_prefix::<2>(endpoint, provider, 2),
            Err(KernelStatus::OperationDenied)
        ));
        let replacement_generation =
            ObjectRef::new(HandleType::Endpoint, endpoint.slot, endpoint.generation + 1).unwrap();
        assert!(matches!(
            authority.preflight_receive_prefix::<2>(replacement_generation, provider, 1),
            Err(KernelStatus::StaleHandle)
        ));
        assert!(matches!(
            authority.preflight_receive_prefix::<1>(endpoint, provider, 1),
            Err(KernelStatus::ResourceExhausted)
        ));
        assert_eq!(authority.waits.source_snapshot(source), Ok(source_before));
        assert_eq!(authority.queue_len(endpoint), Ok(1));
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
    fn provider_closing_batch_state_only_commit_preserves_fifo_and_wait_source_until_wait_commit() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let first = object(HandleType::Invocation, 1);
        let second = object(HandleType::Invocation, 2);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        authority
            .publish_fixture(endpoint, provider, publication())
            .unwrap();
        authority.enqueue_bound_invocation(endpoint, first).unwrap();
        authority
            .enqueue_bound_invocation(endpoint, second)
            .unwrap();
        let source = authority
            .resolve_wait_source(
                endpoint,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                ENDPOINT_REQUEST_AVAILABLE,
            )
            .unwrap();
        let source_before = authority.waits.source_snapshot(source).unwrap();
        let live_before = *authority.locate(endpoint).unwrap();

        let prepared = authority.preflight_begin_provider_death(provider).unwrap();
        assert_eq!(prepared.provider(), provider);
        assert_eq!(
            prepared.disposition(),
            ProviderClosingBatchDisposition::Fresh
        );
        assert_eq!(prepared.matched_endpoint_count(), 1);
        assert_eq!(prepared.newly_closing_count(), 1);
        {
            let mut destroy_events = prepared.destroy_events();
            assert_eq!(
                destroy_events.next(),
                Some(WaitEvent::DestroySource { source })
            );
            assert_eq!(destroy_events.next(), None);
        }
        assert_eq!(authority.revalidate_begin_provider_death(&prepared), Ok(()));
        let slot = endpoint.slot as usize;
        let EndpointSlot::Live(mut drifted) = authority.arena.slots[slot] else {
            panic!("prepared endpoint must remain live")
        };
        drifted.endpoint_epoch += 1;
        authority.arena.slots[slot] = EndpointSlot::Live(drifted);
        assert_eq!(
            authority.revalidate_begin_provider_death(&prepared),
            Err(KernelStatus::StalePermit)
        );
        drifted.endpoint_epoch -= 1;
        authority.arena.slots[slot] = EndpointSlot::Live(drifted);
        assert_eq!(authority.revalidate_begin_provider_death(&prepared), Ok(()));

        authority.commit_begin_provider_death_state_only(prepared);
        let live_after = *authority.locate(endpoint).unwrap();
        assert_eq!(authority.waits.source_snapshot(source), Ok(source_before));
        assert_eq!(live_after.state, EndpointState::Closing);
        assert_eq!(live_after.endpoint_epoch, live_before.endpoint_epoch + 1);
        assert!(!live_after.source_live);
        assert_eq!(live_after.references, live_before.references);
        assert_eq!(live_after.queue_head, live_before.queue_head);
        assert_eq!(live_after.queue_len, live_before.queue_len);
        assert_eq!(live_after.queue_capacity, live_before.queue_capacity);
        assert_eq!(live_after.queue, live_before.queue);

        assert!(matches!(
            authority.preflight_begin_provider_death(provider),
            Err(KernelStatus::WrongState)
        ));
        assert_eq!(authority.waits.source_snapshot(source), Ok(source_before));
        let rejected = *authority.locate(endpoint).unwrap();
        assert_eq!(rejected.generation, live_after.generation);
        assert_eq!(rejected.provider, live_after.provider);
        assert_eq!(rejected.endpoint_epoch, live_after.endpoint_epoch);
        assert_eq!(rejected.revocation, live_after.revocation);
        assert_eq!(rejected.wait_source, live_after.wait_source);
        assert_eq!(rejected.source_live, live_after.source_live);
        assert_eq!(rejected.references, live_after.references);
        assert_eq!(rejected.queue_capacity, live_after.queue_capacity);
        assert_eq!(rejected.state, live_after.state);
        assert_eq!(rejected.queue, live_after.queue);
        assert_eq!(rejected.queue_head, live_after.queue_head);
        assert_eq!(rejected.queue_len, live_after.queue_len);

        assert!(authority
            .waits
            .destroy_source(source)
            .unwrap()
            .as_slice()
            .is_empty());
        let replay = authority.preflight_begin_provider_death(provider).unwrap();
        assert_eq!(
            replay.disposition(),
            ProviderClosingBatchDisposition::AlreadyClosing
        );
        assert_eq!(replay.matched_endpoint_count(), 1);
        assert_eq!(replay.newly_closing_count(), 0);
        assert!(replay.destroy_events().next().is_none());
    }

    #[test]
    fn provider_closing_batch_revalidation_checks_every_item_before_any_write() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let first = authority.create_unpublished(provider, 2).unwrap();
        let second = authority.create_unpublished(provider, 2).unwrap();
        authority
            .publish_fixture(first, provider, publication())
            .unwrap();
        authority
            .publish_fixture(second, provider, publication())
            .unwrap();
        let first_before = *authority.locate(first).unwrap();
        let prepared = authority.preflight_begin_provider_death(provider).unwrap();

        let second_slot = second.slot as usize;
        let EndpointSlot::Live(mut drifted) = authority.arena.slots[second_slot] else {
            panic!("prepared endpoint must remain live")
        };
        drifted.endpoint_epoch += 1;
        authority.arena.slots[second_slot] = EndpointSlot::Live(drifted);
        assert_eq!(
            authority.revalidate_begin_provider_death(&prepared),
            Err(KernelStatus::StalePermit)
        );
        let first_after = *authority.locate(first).unwrap();
        assert_eq!(first_after.generation, first_before.generation);
        assert_eq!(first_after.provider, first_before.provider);
        assert_eq!(first_after.state, first_before.state);
        assert_eq!(first_after.wait_source, first_before.wait_source);
        assert_eq!(first_after.endpoint_epoch, first_before.endpoint_epoch);
        assert_eq!(first_after.source_live, first_before.source_live);
        assert_eq!(first_after.references, first_before.references);
        assert_eq!(first_after.queue_head, first_before.queue_head);
        assert_eq!(first_after.queue_len, first_before.queue_len);
        assert_eq!(first_after.queue, first_before.queue);
    }

    #[test]
    fn provider_closing_batch_adds_unpublished_reference_and_rejects_epoch_max() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        let source = authority.locate(endpoint).unwrap().wait_source;
        let source_before = authority.waits.source_snapshot(source).unwrap();
        let references_before = authority.locate(endpoint).unwrap().references;

        let prepared = authority.preflight_begin_provider_death(provider).unwrap();
        authority.commit_begin_provider_death_state_only(prepared);
        let live = *authority.locate(endpoint).unwrap();
        assert_eq!(authority.waits.source_snapshot(source), Ok(source_before));
        assert_eq!(live.state, EndpointState::Closing);
        assert_eq!(live.references, references_before + 1);
        assert_eq!(live.endpoint_epoch, 2);

        let mut arena = Arena::new();
        let mut waits = Core::new();
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        let source = authority.locate(endpoint).unwrap().wait_source;
        let source_before = authority.waits.source_snapshot(source).unwrap();
        let slot = endpoint.slot as usize;
        let EndpointSlot::Live(mut live) = authority.arena.slots[slot] else {
            panic!("new endpoint must be live")
        };
        live.endpoint_epoch = u64::MAX;
        authority.arena.slots[slot] = EndpointSlot::Live(live);
        assert!(matches!(
            authority.preflight_begin_provider_death(provider),
            Err(KernelStatus::ResourceExhausted)
        ));
        let live = *authority.locate(endpoint).unwrap();
        assert_eq!(authority.waits.source_snapshot(source), Ok(source_before));
        assert_eq!(live.state, EndpointState::Unpublished);
        assert_eq!(live.endpoint_epoch, u64::MAX);
        assert!(live.source_live);
    }

    #[test]
    fn provider_closing_batch_rejects_mixed_open_and_terminal_then_replays_all_terminal() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let first = authority.create_unpublished(provider, 2).unwrap();
        let second = authority.create_unpublished(provider, 2).unwrap();
        authority
            .publish_fixture(first, provider, publication())
            .unwrap();
        authority
            .publish_fixture(second, provider, publication())
            .unwrap();
        let second_source = authority
            .resolve_wait_source(
                second,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                ENDPOINT_REQUEST_AVAILABLE,
            )
            .unwrap();
        let second_before = authority.waits.source_snapshot(second_source).unwrap();

        authority.begin_provider_death(first, provider).unwrap();
        let _ = authority.finish_provider_death(first, provider).unwrap();
        assert!(matches!(
            authority.preflight_begin_provider_death(provider),
            Err(KernelStatus::WrongState)
        ));
        assert_eq!(
            authority.waits.source_snapshot(second_source),
            Ok(second_before)
        );
        assert_eq!(authority.endpoint_epoch(second), Ok(1));
        assert!(authority.route(second).is_ok());

        authority.begin_provider_death(second, provider).unwrap();
        let replay = authority.preflight_begin_provider_death(provider).unwrap();
        assert_eq!(
            replay.disposition(),
            ProviderClosingBatchDisposition::AlreadyClosing
        );
        assert_eq!(replay.matched_endpoint_count(), 2);
        assert_eq!(replay.provider(), provider);
        assert_eq!(replay.newly_closing_count(), 0);
        assert!(replay.destroy_events().next().is_none());
    }

    #[test]
    fn provider_closing_batch_distinguishes_no_endpoints_from_already_closing() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let empty = authority.preflight_begin_provider_death(provider).unwrap();
        assert_eq!(
            empty.disposition(),
            ProviderClosingBatchDisposition::NoEndpoints
        );
        assert_eq!(empty.matched_endpoint_count(), 0);
        assert_eq!(empty.newly_closing_count(), 0);
        assert!(empty.destroy_events().next().is_none());

        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        authority
            .publish_fixture(endpoint, provider, publication())
            .unwrap();
        authority.begin_provider_death(endpoint, provider).unwrap();
        let source = authority.locate(endpoint).unwrap().wait_source;
        let closing = authority.preflight_begin_provider_death(provider).unwrap();
        assert_eq!(
            closing.disposition(),
            ProviderClosingBatchDisposition::AlreadyClosing
        );
        assert_eq!(closing.matched_endpoint_count(), 1);
        assert_eq!(closing.newly_closing_count(), 0);
        assert_eq!(closing.retained_wait_source(0), Some(source));
        assert!(closing.destroy_events().next().is_none());
        assert_eq!(authority.revalidate_begin_provider_death(&closing), Ok(()));

        let slot = endpoint.slot as usize;
        let EndpointSlot::Live(mut live) = authority.arena.slots[slot] else {
            panic!("closing endpoint must remain live")
        };
        live.wait_source.generation = 0;
        authority.arena.slots[slot] = EndpointSlot::Live(live);
        assert!(matches!(
            authority.preflight_begin_provider_death(provider),
            Err(KernelStatus::InvalidHandle)
        ));
        assert_eq!(
            authority.revalidate_begin_provider_death(&closing),
            Err(KernelStatus::StalePermit)
        );
        let EndpointSlot::Live(found) = authority.arena.slots[slot] else {
            panic!("malformed replay preflight must not mutate the endpoint")
        };
        assert_eq!(found.state, EndpointState::Closing);
        assert_eq!(found.wait_source.generation, 0);
        assert_eq!(closing.retained_wait_source(0), Some(source));
    }

    #[test]
    fn already_closing_rejects_missing_destroy_without_mutation() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        authority
            .publish_fixture(endpoint, provider, publication())
            .unwrap();
        let source = authority.locate(endpoint).unwrap().wait_source;
        let source_before = authority.waits.source_snapshot(source).unwrap();
        let prepared = authority.preflight_begin_provider_death(provider).unwrap();
        authority.commit_begin_provider_death_state_only(prepared);
        let live_before = *authority.locate(endpoint).unwrap();
        assert!(!live_before.source_live);
        assert_eq!(authority.waits.source_snapshot(source), Ok(source_before));
        assert!(matches!(
            authority.preflight_begin_provider_death(provider),
            Err(KernelStatus::WrongState)
        ));
        let live_after = *authority.locate(endpoint).unwrap();
        assert_eq!(live_after.generation, live_before.generation);
        assert_eq!(live_after.wait_source, source);
        assert_eq!(live_after.state, EndpointState::Closing);
        assert_eq!(live_after.source_live, live_before.source_live);
        assert_eq!(authority.waits.source_snapshot(source), Ok(source_before));

        assert!(authority
            .waits
            .destroy_source(source)
            .unwrap()
            .as_slice()
            .is_empty());
        let closing = authority.preflight_begin_provider_death(provider).unwrap();
        assert_eq!(
            closing.disposition(),
            ProviderClosingBatchDisposition::AlreadyClosing
        );
        assert_eq!(closing.retained_wait_source(0), Some(source));
        authority.waits.force_live_source(source);
        let resurrected = authority.waits.source_snapshot(source).unwrap();
        assert_eq!(
            authority.revalidate_begin_provider_death(&closing),
            Err(KernelStatus::WrongState)
        );
        assert_eq!(authority.waits.source_snapshot(source), Ok(resurrected));
        let live = *authority.locate(endpoint).unwrap();
        assert_eq!(live.state, EndpointState::Closing);
        assert_eq!(live.wait_source, source);
        assert!(!live.source_live);
    }

    #[test]
    fn already_closing_retained_id_survives_source_aba_and_rejects_replacement_proof() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        authority
            .publish_fixture(endpoint, provider, publication())
            .unwrap();
        authority.begin_provider_death(endpoint, provider).unwrap();
        let retained = authority.locate(endpoint).unwrap().wait_source;
        let closing = authority.preflight_begin_provider_death(provider).unwrap();
        assert_eq!(closing.retained_wait_source(0), Some(retained));
        assert_eq!(authority.revalidate_begin_provider_death(&closing), Ok(()));

        let replacement = authority.waits.create_source().unwrap();
        assert_eq!(replacement.slot, retained.slot);
        assert_eq!(replacement.generation, retained.generation + 1);
        let replacement_before = authority.waits.source_snapshot(replacement).unwrap();
        assert_eq!(authority.revalidate_begin_provider_death(&closing), Ok(()));
        assert_eq!(
            authority.waits.source_snapshot(replacement),
            Ok(replacement_before)
        );
        assert_eq!(
            authority.waits.source_snapshot(retained),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(authority.locate(endpoint).unwrap().wait_source, retained);

        let slot = endpoint.slot as usize;
        let EndpointSlot::Live(mut live) = authority.arena.slots[slot] else {
            panic!("closing endpoint must remain live")
        };
        live.wait_source = replacement;
        authority.arena.slots[slot] = EndpointSlot::Live(live);
        assert_eq!(
            authority.revalidate_begin_provider_death(&closing),
            Err(KernelStatus::StalePermit)
        );
        assert_eq!(
            authority.waits.source_snapshot(replacement),
            Ok(replacement_before)
        );
        let EndpointSlot::Live(found) = authority.arena.slots[slot] else {
            panic!("replacement proof must not mutate the endpoint")
        };
        assert_eq!(found.wait_source, replacement);
        assert_eq!(found.state, EndpointState::Closing);
        assert!(!found.source_live);
        assert_eq!(closing.retained_wait_source(0), Some(retained));
    }

    #[test]
    fn provider_closing_preflight_rejects_wrong_provider_and_stale_endpoint_without_mutation() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let provider = object(HandleType::Process, 1);
        let attacker = object(HandleType::Process, 2);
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
        let source_before = authority.waits.source_snapshot(source).unwrap();
        let epoch_before = authority.endpoint_epoch(endpoint).unwrap();
        let replacement =
            ObjectRef::new(HandleType::Endpoint, endpoint.slot, endpoint.generation + 1).unwrap();

        assert_eq!(
            authority.preflight_provider_died(endpoint, attacker),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            authority.preflight_provider_died(replacement, provider),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(authority.waits.source_snapshot(source), Ok(source_before));
        assert_eq!(authority.endpoint_epoch(endpoint), Ok(epoch_before));
        assert!(authority.route(endpoint).is_ok());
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
        boot_draft_with_count(life, 1)
    }

    /// Actual lifecycle + original boot publication permit, independent of the M1 ledger/source
    /// fixture. This proves the Endpoint/identity half only, not a signed source or guest Ready.
    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn local_workspace_advertisement_uses_live_boot_publication_without_mutation() {
        use shared::local_workspace_channel::KernelInstance;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let draft = boot_draft_with_count(&mut life, 0);
        let provider = draft.process();
        let instance = KernelInstance {
            workspace_id: 20,
            workspace_generation: 1,
            kernel_generation: 91,
            kernel_revision: [0x31; 32],
        };
        let publication = EndpointPublication {
            interface_id: shared::package_catalog_service::INTERFACE_ID,
            interface_revision: shared::package_catalog_service::INTERFACE_REVISION,
            operation_set_id: shared::package_catalog_service::OPERATION_SET_ID,
            ..bound_publication(41)
        };
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        assert_eq!(
            authority.local_workspace_advertisement(&life, endpoint, instance, 0),
            Err(KernelStatus::OperationDenied)
        );
        let mut permits = Permits::new();
        let issuer = PermitIssuer::BootServiceSet {
            generation: draft.boot_generation(),
        };
        let (policies, seal) = policy_for(draft.boot_generation(), issuer, publication, 1);
        let permit = permits
            .seal_boot(
                &draft,
                &policies,
                endpoint,
                publication,
                seal,
                TrampolineId::new(1).unwrap(),
            )
            .unwrap();
        let publication_plan = authority
            .preflight_boot_publication(&permits, permit, endpoint, provider, draft.context())
            .unwrap();
        let table = life.handles(provider).unwrap().snapshot_id();
        let start_plan = life
            .preflight_boot_start_commit(
                &draft,
                None,
                table,
                &NullObjects,
                security::Deadline::new(50, 3),
            )
            .unwrap();
        life.commit_boot_start_with(
            start_plan,
            crate::lifecycle::BootStartPublicationEffects {
                provides_ipc: true,
                requires_device_reclaim: false,
            },
            |_, _| {
                authority.commit_boot_publication(&mut permits, publication_plan);
            },
        );
        let before = *authority.locate(endpoint).unwrap();
        let start = life.start_fact(provider).unwrap();
        let observation = authority
            .local_workspace_advertisement(&life, endpoint, instance, 0)
            .unwrap();
        assert_eq!(
            observation.provider,
            life.sealed_caller(provider)
                .unwrap()
                .received_identity()
                .unwrap()
        );
        assert_eq!(
            start.context.subject,
            ExecutionSubject::BootRoot {
                generation: draft.boot_generation(),
                role: draft.role()
            }
        );
        assert_eq!(
            observation.provider.subject_primary,
            draft.boot_generation().raw()
        );
        assert_eq!(
            observation.export_generation,
            ((endpoint.generation as u64) << 32) | endpoint.slot as u64
        );
        assert_eq!(observation.policy_set_digest, seal.digest().bytes());
        let after = authority.locate(endpoint).unwrap();
        assert_eq!(
            (
                before.references,
                before.queue_head,
                before.queue_len,
                before.wait_source,
                before.endpoint_epoch
            ),
            (
                after.references,
                after.queue_head,
                after.queue_len,
                after.wait_source,
                after.endpoint_epoch
            )
        );
        assert_eq!(
            authority
                .waits
                .source_snapshot(before.wait_source)
                .unwrap()
                .1,
            0
        );
        for field in 0..3 {
            let mut wrong = instance;
            match field {
                0 => wrong.workspace_id += 1,
                1 => wrong.workspace_generation += 1,
                _ => wrong.kernel_generation += 1,
            };
            assert_eq!(
                authority.local_workspace_advertisement(&life, endpoint, wrong, 0),
                Err(KernelStatus::StalePermit)
            );
        }
        assert_eq!(
            authority.local_workspace_advertisement(&life, endpoint, instance, 1),
            Err(KernelStatus::StalePermit)
        );
        authority.provider_died(endpoint, provider).unwrap();
        assert_eq!(
            authority.local_workspace_advertisement(&life, endpoint, instance, 0),
            Err(KernelStatus::ProviderDead)
        );
    }

    fn boot_draft_with_count(life: &mut Life, initial_handle_count: u32) -> BootRootLaunchDraft {
        boot_draft_with_context(
            life,
            initial_handle_count,
            crate::lifecycle::BootGenerationId::new(91).unwrap(),
            crate::lifecycle::RootRoleId::new(41).unwrap(),
            crate::lifecycle::WorkspaceGeneration {
                workspace: crate::lifecycle::WorkspaceId::new(20).unwrap(),
                generation: 1,
            },
        )
    }

    fn boot_draft_with_context(
        life: &mut Life,
        initial_handle_count: u32,
        generation: crate::lifecycle::BootGenerationId,
        role: crate::lifecycle::RootRoleId,
        workspace: crate::lifecycle::WorkspaceGeneration,
    ) -> BootRootLaunchDraft {
        use crate::lifecycle::{
            testutil, BootRootLaunchSpec, BoundExecutionContext, ExecutionSubject,
            InitialPagerMode, MappingId, PackageInstanceId,
        };
        use shared::kernel_abi::{AbsoluteDeadline, ExecutionClass, KERNEL_ABI_REVISION};

        let launch = crate::lifecycle::LaunchOperationId::new(501).unwrap();
        let assembly = crate::lifecycle::AssemblyRevision::new(60).unwrap();
        let mut layout = testutil::fixture_boot_layout(launch, assembly);
        layout.seal.pager = InitialPagerMode::BootWired { generation, role };
        let space = life.address_space_begin().unwrap();
        let capacity = life
            .reserve_boot_root_launch_capacity(space, generation, role, initial_handle_count)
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
                        workspace,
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
                    initial_handle_count,
                },
            )
            .unwrap();
        life.commit_boot_root_launch_draft(capacity, plan)
    }

    #[cfg(feature = "c4-memory-import")]
    fn with_peer_boot_transaction(
        test: impl FnOnce(
            &mut crate::boot_generation_ledger::BootGenerationMaterialization<'_, '_>,
            &mut Life,
            &BootRootLaunchDraft,
        ),
    ) {
        use crate::boot_generation::{
            prepare_verified_boot_generation_source_into, verify_authenticated_boot_bundle,
        };
        use crate::boot_generation_ledger::{BootGenerationLedger, BootGenerationMaterialization};
        use std::boxed::Box;
        let (bytes, policy, receipt, lease) =
            crate::formal_bootstrap::local_compiler_tests::normal_peer_endpoint_fixture(31);
        let authenticated = verify_authenticated_boot_bundle(&bytes, receipt).unwrap();
        let mut ledger = Box::<BootGenerationLedger>::new_uninit();
        BootGenerationLedger::init_into(&mut ledger);
        let mut ledger = unsafe { ledger.assume_init() };
        let mut transaction = Box::<BootGenerationMaterialization<'_, '_>>::new_uninit();
        let source = unsafe { BootGenerationMaterialization::source_slot(&mut transaction) };
        prepare_verified_boot_generation_source_into(authenticated, lease, &policy, source)
            .unwrap();
        unsafe { ledger.begin_in_place(&mut transaction) }.unwrap();
        let mut transaction = unsafe { transaction.assume_init() };
        assert_eq!(transaction.blueprint_ref().requirements.endpoint_objects, 2);
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let draft = boot_draft_with_context(
            &mut life,
            1,
            transaction.generation(),
            crate::lifecycle::RootRoleId::new(11).unwrap(),
            crate::lifecycle::WorkspaceGeneration {
                workspace: crate::lifecycle::WorkspaceId::new(2).unwrap(),
                generation: 1,
            },
        );
        assert!(life.sealed_caller(draft.process()).is_err());
        test(&mut transaction, &mut life, &draft);
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn boot_peer_import_stages_and_aborts_with_no_provider_or_wait_capacity() {
        use crate::capability::PreparedBootInitialHandle;
        use security::{Deadline, GrantBounds, GrantCeiling};
        with_peer_boot_transaction(|transaction, life, draft| {
            let mut arena = EndpointArena::<1, 2>::new();
            let mut waits = WaitCore::<2, 0, 0>::new();
            let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
            let endpoint = authority
                .prepare_boot_system_peer_import(transaction, draft, 3, 0)
                .unwrap();
            let approval = transaction.initial_handle_approval(3, 0).unwrap();
            let intent = approval.intent();
            let stamp = authority.current_revocation(endpoint).unwrap();
            assert_eq!(stamp, authority.arena.current_revocation(endpoint).unwrap());
            assert_eq!(
                authority.preflight_boot_peer_import_reference_set(
                    endpoint,
                    draft,
                    3,
                    0,
                    approval.initial_handle_plan_digest(),
                    1
                ),
                Ok(())
            );
            let mut handles = [Some(
                PreparedBootInitialHandle::from_typed_producer(
                    intent.target_slot,
                    endpoint,
                    GrantCeiling::new(
                        GrantBounds::new(
                            Rights::from_bits(intent.rights),
                            Deadline::new(150, 3),
                            intent.operation_budget,
                            intent.delegation_depth,
                        ),
                        stamp,
                    ),
                )
                .unwrap(),
            )];
            let staged = life
                .prepare_boot_root_handle_staging(draft, &handles)
                .unwrap();
            let snapshot = life.commit_boot_root_handle_staging(draft, staged, &mut handles);
            assert!(handles[0].is_none());
            assert_eq!(life.boot_root_initial_handle_snapshot(draft), Ok(snapshot));
            assert!(life.sealed_caller(draft.process()).is_err());
            let abort = life.prepare_boot_root_handle_abort(draft).unwrap();
            authority
                .preflight_boot_peer_import_reference_set(
                    endpoint,
                    draft,
                    3,
                    0,
                    approval.initial_handle_plan_digest(),
                    1,
                )
                .unwrap();
            assert_eq!(life.commit_boot_root_handle_abort(abort, &mut authority), 1);
            assert_eq!(
                authority.current_revocation(endpoint),
                Err(KernelStatus::StaleHandle)
            );
            assert_eq!(
                authority.wait_core_mut().create_source(),
                Err(KernelStatus::ResourceExhausted)
            );
            let next = authority
                .prepare_boot_system_peer_import(transaction, draft, 3, 0)
                .unwrap();
            assert_eq!(next.slot, endpoint.slot);
            assert_eq!(next.generation, endpoint.generation + 1);
            authority.release(next);
        });
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn boot_peer_import_cannot_enter_local_route_receive_publication_or_provider_death() {
        with_peer_boot_transaction(|transaction, _life, draft| {
            let mut arena = EndpointArena::<1, 2>::new();
            let mut waits = WaitCore::<2, 0, 0>::new();
            let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
            let endpoint = authority
                .prepare_boot_system_peer_import(transaction, draft, 3, 0)
                .unwrap();
            assert_eq!(
                authority.route(endpoint),
                Err(KernelStatus::OperationDenied)
            );
            assert_eq!(
                authority.publication(endpoint),
                Err(KernelStatus::OperationDenied)
            );
            assert_eq!(
                authority.queue_len(endpoint),
                Err(KernelStatus::OperationDenied)
            );
            assert_eq!(
                authority.provider_died(endpoint, draft.process()),
                Err(KernelStatus::OperationDenied)
            );
            assert_eq!(
                authority.resolve_wait_source(
                    endpoint,
                    Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                    ENDPOINT_REQUEST_AVAILABLE
                ),
                Err(KernelStatus::OperationDenied)
            );
            assert_eq!(authority.provider_endpoints(draft.process()).unwrap().1, 0);
            assert_eq!(
                authority.is_boot_provider(endpoint, draft.process()),
                Ok(false)
            );
            assert_eq!(
                authority.is_boot_provider(
                    ObjectRef::new(HandleType::Endpoint, endpoint.slot, endpoint.generation + 1)
                        .unwrap(),
                    draft.process()
                ),
                Err(KernelStatus::StaleHandle)
            );
            assert_eq!(
                authority.is_boot_provider(draft.process(), draft.process()),
                Err(KernelStatus::WrongHandleType)
            );
            let EndpointSlot::M1SystemImport(peer) = authority.arena.slots[endpoint.slot as usize]
            else {
                panic!()
            };
            assert_eq!(
                peer.intent,
                transaction.initial_handle_approval(3, 0).unwrap().intent()
            );
            assert_eq!(peer.operation_mask, 31);
            assert_eq!(peer.owner, draft.process());
            authority.release(endpoint);
        });
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn boot_peer_import_rejects_foreign_draft_and_reference_drift_before_handback() {
        with_peer_boot_transaction(|transaction, _life, draft| {
            let mut wrong_life = Life::new(crate::lifecycle::NoopPublication::new());
            let wrong = boot_draft(&mut wrong_life);
            let mut arena = EndpointArena::<1, 2>::new();
            let mut waits = WaitCore::<2, 0, 0>::new();
            let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
            assert_eq!(
                authority.prepare_boot_system_peer_import(transaction, &wrong, 3, 0),
                Err(KernelStatus::StalePermit)
            );
            assert_eq!(
                authority.prepare_boot_system_peer_import(transaction, draft, 2, 0),
                Err(KernelStatus::StalePermit)
            );
            assert_eq!(
                authority.prepare_boot_system_peer_import(transaction, draft, 3, 1),
                Err(KernelStatus::OperationDenied)
            );
            assert!(matches!(
                authority.arena.slots[0],
                EndpointSlot::Vacant { next_generation: 1 }
            ));
            let endpoint = authority
                .prepare_boot_system_peer_import(transaction, draft, 3, 0)
                .unwrap();
            let digest = transaction
                .initial_handle_approval(3, 0)
                .unwrap()
                .initial_handle_plan_digest();
            authority.retain(endpoint).unwrap();
            assert_eq!(
                authority
                    .preflight_boot_peer_import_reference_set(endpoint, draft, 3, 0, digest, 1),
                Err(KernelStatus::StalePermit)
            );
            assert_eq!(
                authority
                    .preflight_boot_peer_import_reference_set(endpoint, &wrong, 3, 0, digest, 2),
                Err(KernelStatus::StalePermit)
            );
            assert_eq!(
                authority
                    .preflight_boot_peer_import_reference_set(endpoint, draft, 3, 1, digest, 2),
                Err(KernelStatus::StalePermit)
            );
            assert_eq!(
                authority
                    .preflight_boot_peer_import_reference_set(endpoint, draft, 3, 0, [1; 32], 2),
                Err(KernelStatus::StalePermit)
            );
            assert_eq!(
                authority
                    .preflight_boot_peer_import_reference_set(endpoint, draft, 3, 0, digest, 2),
                Ok(())
            );
            let EndpointSlot::M1SystemImport(peer) = authority.arena.slots[0] else {
                panic!()
            };
            assert_eq!(peer.references, 2);
            authority.release(endpoint);
            authority.release(endpoint);
        });
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn boot_peer_import_last_generation_retires_and_reference_overflow_is_effect_free() {
        with_peer_boot_transaction(|transaction, _life, draft| {
            let mut arena = EndpointArena::<1, 2>::new();
            arena.slots[0] = EndpointSlot::Vacant {
                next_generation: RawHandle::GENERATION_MASK as u32,
            };
            let mut waits = WaitCore::<2, 0, 0>::new();
            let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
            // An unrepresentable slot generation cannot mint an ABI identity or consume Wait.
            authority.arena.slots[0] = EndpointSlot::Vacant {
                next_generation: RawHandle::GENERATION_MASK as u32 + 1,
            };
            assert_eq!(
                authority.prepare_boot_system_peer_import(transaction, draft, 3, 0),
                Err(KernelStatus::ResourceExhausted)
            );
            assert!(
                matches!(authority.arena.slots[0], EndpointSlot::Vacant { next_generation } if next_generation == RawHandle::GENERATION_MASK as u32 + 1)
            );
            authority.arena.slots[0] = EndpointSlot::Vacant {
                next_generation: RawHandle::GENERATION_MASK as u32,
            };
            let endpoint = authority
                .prepare_boot_system_peer_import(transaction, draft, 3, 0)
                .unwrap();
            let EndpointSlot::M1SystemImport(mut peer) = authority.arena.slots[0] else {
                panic!()
            };
            peer.references = u32::MAX;
            authority.arena.slots[0] = EndpointSlot::M1SystemImport(peer);
            assert_eq!(
                authority.retain(endpoint),
                Err(KernelStatus::ResourceExhausted)
            );
            let EndpointSlot::M1SystemImport(mut peer) = authority.arena.slots[0] else {
                panic!()
            };
            assert_eq!(peer.references, u32::MAX);
            peer.references = 1;
            authority.arena.slots[0] = EndpointSlot::M1SystemImport(peer);
            authority.release(endpoint);
            assert!(matches!(authority.arena.slots[0], EndpointSlot::Retired));
            assert_eq!(
                authority.prepare_boot_system_peer_import(transaction, draft, 3, 0),
                Err(KernelStatus::ResourceExhausted)
            );
            assert_eq!(
                authority.current_revocation(endpoint),
                Err(KernelStatus::StaleHandle)
            );
            assert_eq!(
                authority.wait_core_mut().create_source(),
                Err(KernelStatus::ResourceExhausted)
            );
        });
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

    #[test]
    fn consumed_publication_permit_abort_is_already_completed_without_endpoint_mutation() {
        use crate::lifecycle::PermitIssuer;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let provider = start_live(&mut life, 41);
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let mut permits = Permits::new();
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        let publication = bound_publication(41);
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
            authority.publish_with_permit(&mut permits, &life, permit, endpoint, provider),
            Ok(1)
        );

        let route_before = authority.route(endpoint).unwrap();
        let epoch_before = authority.endpoint_epoch(endpoint).unwrap();
        let revocation_before = authority.current_revocation(endpoint).unwrap();
        let wait_source_before = authority
            .resolve_wait_source(
                endpoint,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                ENDPOINT_REQUEST_AVAILABLE,
            )
            .unwrap();

        assert_eq!(
            permits.preflight_abort_prepared(permit, endpoint, provider),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(authority.route(endpoint), Ok(route_before));
        assert_eq!(authority.endpoint_epoch(endpoint), Ok(epoch_before));
        assert_eq!(
            authority.current_revocation(endpoint),
            Ok(revocation_before)
        );
        assert_eq!(
            authority.resolve_wait_source(
                endpoint,
                Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits()),
                ENDPOINT_REQUEST_AVAILABLE,
            ),
            Ok(wait_source_before)
        );
    }

    #[test]
    fn mixed_publication_permit_preflight_rejects_without_aborting_prepared_prefix() {
        use crate::lifecycle::PermitIssuer;

        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let provider = start_live(&mut life, 43);
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let mut permits = Permits::new();
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let prepared_endpoint = authority.create_unpublished(provider, 2).unwrap();
        let published_endpoint = authority.create_unpublished(provider, 2).unwrap();
        let publication = bound_publication(43);
        let issuer = PermitIssuer::Assembler {
            assembly: crate::lifecycle::AssemblyRevision::new(60).unwrap(),
        };
        let (prepared_policies, prepared_policy_set) =
            policy_for(BootGenerationId::new(91).unwrap(), issuer, publication, 1);
        let (published_policies, published_policy_set) =
            policy_for(BootGenerationId::new(91).unwrap(), issuer, publication, 2);
        let prepared = permits
            .seal(
                &life,
                &prepared_policies,
                issuer,
                provider,
                prepared_endpoint,
                publication,
                prepared_policy_set,
                TrampolineId::new(1).unwrap(),
            )
            .unwrap();
        let consumed = permits
            .seal(
                &life,
                &published_policies,
                issuer,
                provider,
                published_endpoint,
                publication,
                published_policy_set,
                TrampolineId::new(1).unwrap(),
            )
            .unwrap();
        assert_eq!(
            authority.publish_with_permit(
                &mut permits,
                &life,
                consumed,
                published_endpoint,
                provider,
            ),
            Ok(1)
        );

        // A whole-generation rollback must preflight every exact permit before committing any
        // abort. `Consumed` means publication won, not that an abort already completed; the
        // still-Prepared sibling remains untouched when this later preflight rejects the batch.
        let prepared_generation = permits
            .preflight_abort_prepared(prepared, prepared_endpoint, provider)
            .unwrap();
        assert_eq!(
            permits.preflight_abort_prepared(consumed, published_endpoint, provider),
            Err(KernelStatus::AlreadyCompleted)
        );
        assert_eq!(
            permits.preflight_abort_prepared(prepared, prepared_endpoint, provider),
            Ok(prepared_generation)
        );
        assert_eq!(
            authority.publication(prepared_endpoint),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(authority.publication(published_endpoint), Ok(publication));

        // A later independently admitted abort advances exactly this Prepared permit once; its
        // old id cannot become an ABA alias for the published sibling or a replacement.
        permits.commit_abort_prepared(prepared, prepared_generation);
        assert_eq!(
            permits.preflight_abort_prepared(prepared, prepared_endpoint, provider),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(authority.publication(published_endpoint), Ok(publication));
    }

    #[test]
    fn aborted_publication_permit_cannot_cross_generation_into_replacement() {
        use crate::lifecycle::PermitIssuer;
        let mut life = Life::new(crate::lifecycle::NoopPublication::new());
        let provider = start_live(&mut life, 42);
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let mut permits = Permits::new();
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let endpoint = authority.create_unpublished(provider, 2).unwrap();
        let publication = bound_publication(42);
        let issuer = PermitIssuer::Assembler {
            assembly: crate::lifecycle::AssemblyRevision::new(60).unwrap(),
        };
        let (policies, policy_set) =
            policy_for(BootGenerationId::new(91).unwrap(), issuer, publication, 1);
        let old_permit = permits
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
        permits
            .abort_prepared(old_permit, endpoint, provider)
            .unwrap();
        let replacement = permits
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
        assert_ne!(replacement, old_permit);

        assert_eq!(
            permits.abort_prepared(old_permit, endpoint, provider),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            authority.publish_with_permit(&mut permits, &life, old_permit, endpoint, provider,),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            authority.publish_with_permit(&mut permits, &life, replacement, endpoint, provider,),
            Ok(1)
        );
        assert_eq!(authority.route(endpoint).unwrap().provider, provider);
        assert_eq!(authority.endpoint_epoch(endpoint), Ok(1));
    }
    // Suggested additions inside crates/sos-kernel/src/endpoint.rs's existing #[cfg(test)] module.
    // Uses that module's Arena = EndpointArena<3, 2>, Core = WaitCore<3, 5, 5>, and object helper.

    #[test]
    fn local_endpoint_last_raw_generation_retires_releases_wait_source_and_skips_slot() {
        let mut arena = Arena::new();
        arena.slots[0] = EndpointSlot::Vacant {
            next_generation: RawHandle::GENERATION_MASK as u32,
        };
        let mut waits = Core::new();
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let provider = object(HandleType::Process, 1);

        let endpoint = authority.create_unpublished(provider, 1).unwrap();
        assert_eq!(endpoint.slot, 0);
        assert_eq!(endpoint.generation, RawHandle::GENERATION_MASK as u32);
        let source = match authority.arena.slots[endpoint.slot as usize] {
            EndpointSlot::Live(live) => live.wait_source,
            _ => panic!("local endpoint must own a live WaitSource"),
        };
        assert_eq!(authority.wait_core().source_snapshot(source), Ok((0, 0)));

        // create_unpublished starts with the provider's sole local reference.
        authority.release(endpoint);
        assert_eq!(
            authority.wait_core().source_snapshot(source),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            authority.current_revocation(endpoint),
            Err(KernelStatus::StaleHandle)
        );

        // Allocation must pass the retired slot and use the next ordinary Vacant slot.
        let next = authority.create_unpublished(provider, 1).unwrap();
        assert!(matches!(authority.arena.slots[0], EndpointSlot::Retired));
        assert_eq!(next.slot, 1);
        assert_eq!(next.generation, 1);
        authority.release(next);
    }

    #[test]
    fn local_endpoint_nonmax_generation_releases_and_reuses_slot_without_ref_overflow() {
        let mut arena = Arena::new();
        let mut waits = Core::new();
        let mut authority = EndpointAuthority::new(&mut arena, &mut waits);
        let provider = object(HandleType::Process, 1);

        let endpoint = authority.create_unpublished(provider, 1).unwrap();
        let source = match authority.arena.slots[endpoint.slot as usize] {
            EndpointSlot::Live(live) => live.wait_source,
            _ => panic!("local endpoint must own a live WaitSource"),
        };

        // Exercise checked_add at the actual reference ceiling, then restore the fixture's original
        // sole-reference state so the ordinary final-release transition can run.
        let EndpointSlot::Live(mut live) = authority.arena.slots[endpoint.slot as usize] else {
            panic!()
        };
        live.references = u32::MAX;
        authority.arena.slots[endpoint.slot as usize] = EndpointSlot::Live(live);
        assert_eq!(
            authority.retain(endpoint),
            Err(KernelStatus::ResourceExhausted)
        );
        let EndpointSlot::Live(live) = authority.arena.slots[endpoint.slot as usize] else {
            panic!()
        };
        assert_eq!(
            live.references,
            u32::MAX,
            "overflow rejection must not mutate refs"
        );

        let EndpointSlot::Live(mut live) = authority.arena.slots[endpoint.slot as usize] else {
            panic!()
        };
        live.references = 1;
        authority.arena.slots[endpoint.slot as usize] = EndpointSlot::Live(live);
        authority.release(endpoint);
        assert!(matches!(
            authority.arena.slots[endpoint.slot as usize],
            EndpointSlot::Vacant { next_generation } if next_generation == endpoint.generation + 1
        ));
        assert_eq!(
            authority.wait_core().source_snapshot(source),
            Err(KernelStatus::StaleHandle)
        );
        assert_eq!(
            authority.current_revocation(endpoint),
            Err(KernelStatus::StaleHandle)
        );

        let replacement = authority.create_unpublished(provider, 1).unwrap();
        assert_eq!(replacement.slot, endpoint.slot);
        assert_eq!(replacement.generation, endpoint.generation + 1);
        assert_eq!(
            authority.current_revocation(endpoint),
            Err(KernelStatus::StaleHandle)
        );
        authority.release(replacement);
    }
}
