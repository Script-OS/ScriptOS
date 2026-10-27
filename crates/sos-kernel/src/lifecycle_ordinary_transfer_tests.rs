// Internal owner/publication mechanism fixture. Both actors and the original target lease
// come from World. Original FakeHS adapters supply finite backing; this is not an HS or
// production-dispatcher test. Actual IpcAuthority commits mint the publication receipt.
use crate::{
    capability::{Capability, PublishedResultAttachments, TransferRequest, BUFFER_READ},
    fault::ResidentPageSource,
    endpoint::{EndpointAuthority, EndpointPublication, OrdinaryEndpointRecord,
        PublicationPermitArena, TrampolineId, ENDPOINT_INVOKE, ENDPOINT_RECEIVE},
    invocation::{BulkTerminalDisposition, InvocationArena, InvocationBudgetSet,
        InvocationPolicyAuthorization, InvocationPolicyDecision, InvocationRequest, PolicySetDigest},
    ipc_core::{InterfacePolicyAccess, InvocationCallKind, InvokeStartRequest, IpcAuthority,
        ReceiveResult, ReplyRequest},
    reply::ReplyArena,
    wait::{WaitCore, WaitObjectAccess},
};
use shared::kernel_abi::{HandleAttachment, InvocationDescriptorHeader, InvokeMode, OperationId,
    TransferMode};

struct RealActorSnapshots([SealedCaller; 2]);
impl CallerIdentityAccess for RealActorSnapshots {
    fn sealed_caller(&self, process: ObjectRef) -> Result<SealedCaller, KernelStatus> {
        self.0.iter().copied().find(|actor| actor.process == process)
            .ok_or(KernelStatus::InvalidHandle)
    }
}
struct OwnerTransferPolicy;
impl InterfacePolicyAccess for OwnerTransferPolicy {
    fn authorize(&self, publication: EndpointPublication, request: InvocationRequest,
        attachments: &[TransferRequest], mode: InvokeMode, _: InvocationCallKind)
        -> Result<InvocationPolicyAuthorization, KernelStatus>
    {
        if publication.operation_set_id != 7 || request.operation != OperationId(42)
            || !attachments.is_empty() || mode != InvokeMode::Start {
            return Err(KernelStatus::UnsupportedOperation);
        }
        Ok(InvocationPolicyAuthorization {
            decision: InvocationPolicyDecision {
                operation_units: 2, maximum_call_ticks: 1_000,
                reservation: InvocationBudgetSet::new(10, 1, 64, 1),
                per_origin_outstanding_limit: 8,
                per_origin_budget_limit: InvocationBudgetSet::new(80, 8, 512, 8),
                maximum_delegation_depth: 4,
                bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
            },
            policy_set_digest: PolicySetDigest::from_authority([0xa5; 32]),
        })
    }
}

struct LeaseReplyObjects<'a, const BUFFERS: usize, const BYTES: usize> {
    control: &'a mut MemoryControlAuthority,
    objects: &'a mut crate::objects::ObjectAuthority<BUFFERS, BYTES>,
    address_space: ObjectRef,
    transfer: Option<OrdinaryAddressSpaceTransfer>,
    published: Option<ObjectRef>,
    released: bool,
}
impl<const B: usize, const N: usize> ObjectAccess for LeaseReplyObjects<'_, B, N> {
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        if object == self.address_space { self.control.ordinary_address_space_revocation(object) }
        else { self.objects.current_revocation(object) }
    }
    fn preflight_final_reference_release(&self, object: ObjectRef, count: u32)
        -> Result<(), KernelStatus>
    {
        if object == self.address_space {
            self.control.preflight_ordinary_address_space_reference_release(object, count)
        } else { self.objects.preflight_final_reference_release(object, count) }
    }
    fn preflight_generic_ipc_transfer(&self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object == self.address_space {
            self.transfer.as_ref().filter(|proof| proof.address_space() ==
                AddressSpaceId::new(object.slot, object.generation).unwrap())
                .map(|_| ()).ok_or(KernelStatus::OperationDenied)
        } else { self.objects.preflight_generic_ipc_transfer(object) }
    }
    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        self.objects.buffer_len(object)
    }
    fn read_buffer_exact(&self, object: ObjectRef, output: &mut [u8]) -> Result<(), KernelStatus> {
        self.objects.read_buffer_exact(object, output)
    }
    fn retain(&mut self, object: ObjectRef) -> Result<(), KernelStatus> {
        if object == self.address_space { Err(KernelStatus::OperationDenied) }
        else { self.objects.retain(object) }
    }
    fn release(&mut self, object: ObjectRef) {
        if object == self.address_space {
            assert!(self.published.is_some(), "real publication must stamp the lease before last-reference Close");
            let (_, lease) = self.control.ordinary_address_space_owner(object).unwrap().unwrap();
            assert!(lease.is_address_space_owned());
            assert!(!lease.is_closing());
            assert!(!self.released);
            self.control.release_ordinary_address_space_reference(object);
            self.released = true;
        } else { self.objects.release(object); }
    }
    fn commit_result_attachment_publication(&mut self, published: PublishedResultAttachments) {
        let transfer = self.transfer.take().expect("real checked original lease transfer");
        assert_eq!(published.invocation(), transfer.invocation());
        assert_eq!(published.count(), 2);
        let (_, lease) = self.control.ordinary_address_space_owner(self.address_space).unwrap().unwrap();
        assert!(!lease.is_address_space_owned());
        assert!(!lease.is_closing());
        let invocation = published.invocation();
        self.control.commit_ordinary_address_space_transfer(transfer, &published);
        assert!(self.control.ordinary_address_space_owner(self.address_space).unwrap().unwrap().1
            .is_address_space_owned());
        assert!(self.published.replace(invocation).is_none());
    }
}

fn transfer_grant(rights: Rights, revocation: RevocationStamp) -> GrantCeiling {
    GrantCeiling::new(GrantBounds::new(rights, Deadline::new(90, 3), 16, 1), revocation)
}
fn transfer_descriptor(address_space: RawHandle, metadata: RawHandle, cap: Capability) -> Vec<u8> {
    let bounds = cap.grant.bounds;
    let attachments = [
        HandleAttachment { handle: address_space, rights: Rights::NONE.bits(), deadline_ticks: 0,
            operation_budget_ceiling: 0, deadline_epoch: 0, transfer_mode: TransferMode::Move as u8,
            delegation_depth: 0, reserved: 0 },
        HandleAttachment { handle: metadata, rights: bounds.rights.bits(),
            deadline_ticks: bounds.deadline.ticks, operation_budget_ceiling: bounds.operation_budget_ceiling,
            deadline_epoch: bounds.deadline.clock_epoch, transfer_mode: TransferMode::Move as u8,
            delegation_depth: bounds.delegation_depth, reserved: 0 },
    ];
    let len = InvocationDescriptorHeader::BYTE_LEN + 2 * HandleAttachment::BYTE_LEN;
    let header = InvocationDescriptorHeader { abi_revision: KERNEL_ABI_REVISION,
        header_bytes: InvocationDescriptorHeader::BYTE_LEN as u16, flags: 0, word_count: 0,
        attachment_count: 2, words_offset: 0,
        attachments_offset: InvocationDescriptorHeader::BYTE_LEN as u32, total_bytes: len as u32,
        context_handle_low: 0, context_handle_high: 0 };
    let mut bytes = vec![0; len];
    bytes[..InvocationDescriptorHeader::BYTE_LEN].copy_from_slice(&header.to_le_bytes());
    for (index, record) in attachments.into_iter().enumerate() {
        let offset = InvocationDescriptorHeader::BYTE_LEN + index * HandleAttachment::BYTE_LEN;
        bytes[offset..offset + HandleAttachment::BYTE_LEN].copy_from_slice(&record.to_le_bytes());
    }
    bytes
}

#[test]
fn genuine_lease_pair_publication_stamps_before_unobserved_close_and_unbound_owner_d130_retirement() {
    genuine_lease_pair_publication(TransferTargetPath::Unbound);
}

#[test]
fn genuine_lease_prepared_delivery_start_commit_publishes_original_retained_fault_views() {
    genuine_lease_pair_publication(TransferTargetPath::Started);
}

#[test]
fn genuine_lease_prepared_delivery_start_failed_rolls_back_original_retained_backings() {
    genuine_lease_pair_publication(TransferTargetPath::StartFailed);
}

#[test]
fn genuine_ordinary_permit_typed_request_cancel_joins_original_start_failed_d130() {
    genuine_lease_pair_publication(TransferTargetPath::TypedPermitCancel);
}

#[test]
fn genuine_ordinary_permit_typed_receive_joins_original_start_commit_and_live_d130() {
    genuine_lease_pair_publication(TransferTargetPath::TypedPermitReceive);
}

#[test]
fn genuine_ordinary_permit_published_epoch_revocation_still_cancels_and_reclaims() {
    genuine_lease_pair_publication(TransferTargetPath::TypedPermitCancelAfterEpoch);
}

#[test]
fn genuine_ordinary_permit_published_authority_revoke_still_cancels_and_reclaims() {
    genuine_lease_pair_publication(TransferTargetPath::TypedPermitCancelAfterRevoke);
}

#[test]
fn genuine_ordinary_permit_fresh_move_rejects_revoked_launch_authority() {
    genuine_lease_pair_publication(TransferTargetPath::TypedPermitAdmissionRevoked);
}

#[test]
fn genuine_ordinary_permit_receive_deadline_terminal_joins_original_failure_d130() {
    genuine_lease_pair_publication(TransferTargetPath::TypedPermitDeadlineReceive);
}

#[test]
fn genuine_ordinary_permit_received_prepared_close_after_revoke_joins_failure_d130() {
    genuine_lease_pair_publication(TransferTargetPath::TypedPermitPreparedOwnedClose);
}

#[test]
fn genuine_ordinary_permit_received_consumed_close_preserves_live_target_and_reclaims_once() {
    genuine_lease_pair_publication(TransferTargetPath::TypedPermitConsumedOwnedClose);
}

#[test]
fn genuine_ordinary_permit_provider_dead_reserved_terminal_joins_original_failure_d130() {
    genuine_lease_pair_publication(TransferTargetPath::TypedPermitProviderDead);
}

#[test]
fn genuine_ordinary_permit_commit_attempt_classifies_fresh_la_deadline_failure_pending() {
    genuine_lease_pair_publication(TransferTargetPath::TypedPermitCommitDeadline);
}

#[test]
fn genuine_ordinary_permit_commit_attempt_consumed_replay_preserves_original_fault_publication() {
    genuine_lease_pair_publication(TransferTargetPath::TypedPermitCommitReplay);
}

#[test]
fn genuine_ordinary_live_provenance_survives_pm_close_la_revoke_and_mm_exit_then_rejects_child_exit() {
    genuine_lease_pair_publication(TransferTargetPath::TypedPermitLiveProof);
}

#[test]
fn genuine_ordinary_runtime_owner_binds_exact_control_and_retains_revoking_mm_lineage() {
    genuine_lease_pair_publication(TransferTargetPath::RuntimeOwnerProof);
}

#[test]
fn genuine_rootless_d90_rejects_invalid_admission_without_freezing() {
    genuine_lease_pair_publication(TransferTargetPath::DynamicD90(DynamicD90Case::Admission));
}

#[test]
fn genuine_rootless_d90_without_endpoints_freezes_and_reclaims_once() {
    genuine_lease_pair_publication(TransferTargetPath::DynamicD90(DynamicD90Case::NoEndpoints));
}

#[test]
fn genuine_rootless_d90_closes_all_providers_and_wakes_shared_waiter_once() {
    genuine_lease_pair_publication(TransferTargetPath::DynamicD90(DynamicD90Case::Providers));
}

#[test]
fn genuine_rootless_d90_preserves_sticky_ipc_obligation_until_real_receipt() {
    genuine_lease_pair_publication(TransferTargetPath::DynamicD90(DynamicD90Case::StickyIpc));
}

#[test]
fn genuine_rootless_d90_rejects_already_closing_provider_without_freezing() {
    genuine_lease_pair_publication(TransferTargetPath::DynamicD90(DynamicD90Case::AlreadyClosing));
}

#[test]
fn genuine_rootless_d90_rejects_provider_and_wait_drift_before_commit() {
    genuine_lease_pair_publication(TransferTargetPath::DynamicD90(DynamicD90Case::Drift));
}

#[test]
fn genuine_rootless_d90_after_mm_death_and_la_revoke_uses_original_owner() {
    genuine_lease_pair_publication(TransferTargetPath::DynamicD90(DynamicD90Case::MmDead));
}

#[test]
fn genuine_rootless_d90_kernel_fault_freezes_and_reclaims_original_child() {
    genuine_lease_pair_publication(TransferTargetPath::DynamicD90(DynamicD90Case::KernelFault));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DynamicD90Case { Admission, NoEndpoints, Providers, StickyIpc, AlreadyClosing, Drift, MmDead, KernelFault, TerminalActive, TerminalRevoking }

#[derive(Clone, Copy, PartialEq, Eq)]
enum TransferTargetPath {
    Unbound,
    Started,
    StartFailed,
    StartFailedOwnerProof,
    TypedPermitCancel,
    TypedPermitReceive,
    TypedPermitCancelAfterEpoch,
    TypedPermitCancelAfterRevoke,
    TypedPermitAdmissionRevoked,
    TypedPermitDeadlineReceive,
    TypedPermitPreparedOwnedClose,
    TypedPermitConsumedOwnedClose,
    TypedPermitProviderDead,
    TypedPermitCommitDeadline,
    TypedPermitCommitReplay,
    TypedPermitLiveProof,
    RuntimeOwnerProof,
    DynamicD90(DynamicD90Case),
}

impl TransferTargetPath {
    fn typed_cancel(self) -> bool {
        matches!(self, Self::TypedPermitCancel | Self::TypedPermitCancelAfterEpoch
            | Self::TypedPermitCancelAfterRevoke)
    }
    fn typed_permit(self) -> bool {
        self.typed_cancel() || matches!(self, Self::TypedPermitReceive | Self::TypedPermitAdmissionRevoked
            | Self::TypedPermitDeadlineReceive | Self::TypedPermitPreparedOwnedClose
            | Self::TypedPermitConsumedOwnedClose | Self::TypedPermitProviderDead
            | Self::TypedPermitCommitDeadline | Self::TypedPermitCommitReplay | Self::TypedPermitLiveProof
            | Self::RuntimeOwnerProof
            | Self::DynamicD90(_))
    }
    fn live_owner_proof(self) -> bool {
        matches!(self, Self::TypedPermitLiveProof | Self::RuntimeOwnerProof
            | Self::DynamicD90(DynamicD90Case::MmDead))
    }
    fn typed_failure(self) -> bool {
        self.typed_cancel() || matches!(self, Self::TypedPermitDeadlineReceive
            | Self::TypedPermitPreparedOwnedClose | Self::TypedPermitProviderDead
            | Self::TypedPermitCommitDeadline)
    }
}

fn genuine_runtime_owner_proof(
    world: &World, control: &MemoryControlAuthority, active: ActiveMemoryControlFact,
    fact: StartFact, phase: crate::memory_control::MemoryControlPhase,
) {
    let usage = world.usage();
    let table = world.authority.handles(fact.process).unwrap().snapshot_id();
    let pool = world.authority.address_space_free_pool_pages();
    let leaves = world.authority.vm.free_leaf_attachments();
    let object = ObjectRef::new(HandleType::AddressSpace,
        fact.address_space.slot, fact.address_space.generation).unwrap();
    let key = control.ordinary_address_space_owner(object).unwrap().unwrap().0;
    assert_eq!(control.preflight_ordinary_execution_owner(&world.authority, &fact, active), Ok(phase));
    for wrong in active.ordinary_execution_negative_facts_for_test() {
        assert_eq!(control.preflight_ordinary_execution_owner(&world.authority, &fact, wrong),
            Err(KernelStatus::StalePermit));
    }
    assert_eq!(control.phase(), phase);
    assert_eq!(control.ordinary_address_space_owner(object).unwrap().unwrap().0, key);
    assert_eq!(world.authority.start_fact(fact.process), Ok(fact));
    assert_eq!(world.authority.handles(fact.process).unwrap().snapshot_id(), table);
    assert_eq!(world.usage(), usage);
    assert_eq!(world.authority.address_space_free_pool_pages(), pool);
    assert_eq!(world.authority.vm.free_leaf_attachments(), leaves);
}

fn genuine_runtime_owner_rejects_other_control(
    world: &World, control: &mut MemoryControlAuthority, active: ActiveMemoryControlFact,
    fact: StartFact,
) {
    for (root_index, advance_control) in [(1, false), (0, true)] {
        let mm = world.roots[root_index];
        let ExecutionSubject::BootRoot { generation, role } = mm.context.subject else { panic!() };
        let mut other = MemoryControlAuthority::new();
        if advance_control {
            // The original abort/re-mint protocol advances both object generation and epoch.
            let old = other.mint(BootGenerationId::new(generation.raw() - 1).unwrap(),
                root_index as u32, role, mm.process, mm.lifecycle_epoch, mm.address_space,
                [0x43; 32], 0, 0).unwrap();
            other.release(old);
        }
        let object = other.mint(generation, root_index as u32, role, mm.process,
            mm.lifecycle_epoch, mm.address_space, [0x43; 32], 0, 0).unwrap();
        other.commit_initial_table_binding(object,
            world.authority.handles(mm.process).unwrap().snapshot_id());
        let activation = other.preflight_activate(object, mm, [0x43; 32]).unwrap();
        let expected = other.commit_activate(activation);
        assert_eq!(other.active_fact(object, mm), Ok(expected));
        if advance_control {
            assert_ne!(expected.object(), active.object());
            assert_ne!(expected.control_epoch(), active.control_epoch());
            assert_eq!(expected.start(), active.start());
        } else {
            assert_eq!(expected.object(), active.object());
            assert_eq!(expected.control_epoch(), active.control_epoch());
            assert_ne!(expected.start().process, active.start().process);
        }
        // Inject only the misplaced original journal, never an invented successful fact.
        // Self and expected agree; only the child's captured control/MM lineage differs.
        core::mem::swap(&mut control.ordinary_creator_operations, &mut other.ordinary_creator_operations);
        let object = ObjectRef::new(HandleType::AddressSpace,
            fact.address_space.slot, fact.address_space.generation).unwrap();
        let (_, lease) = other.ordinary_address_space_owner(object).unwrap().unwrap();
        assert_eq!(world.authority.preflight_ordinary_live_execution(lease, &fact), Ok(()));
        assert_eq!(other.preflight_ordinary_execution_owner(&world.authority, &fact, expected),
            Err(KernelStatus::StalePermit));
        assert_eq!(other.active_fact(expected.object(), mm), Ok(expected));
        let revoke = other.prepare_d90_revocation(expected, false).unwrap().unwrap();
        other.commit_begin_revocation(revoke);
        assert!(other.prepare_d90_revocation(expected, true).unwrap().is_none());
        assert_eq!(other.preflight_ordinary_execution_owner(&world.authority, &fact, expected),
            Err(KernelStatus::StalePermit));
        assert_eq!(other.phase(), crate::memory_control::MemoryControlPhase::Revoking);
        core::mem::swap(&mut control.ordinary_creator_operations, &mut other.ordinary_creator_operations);
        genuine_runtime_owner_proof(world, control, active, fact,
            crate::memory_control::MemoryControlPhase::Active);
    }
}

struct OrdinaryPermitPolicy;
impl InterfacePolicyAccess for OrdinaryPermitPolicy {
    fn authorize(&self, publication: EndpointPublication, request: InvocationRequest,
        attachments: &[TransferRequest], mode: InvokeMode, kind: InvocationCallKind)
        -> Result<InvocationPolicyAuthorization, KernelStatus>
    {
        let plan = if request.descriptor_word_count as usize == shared::namespace::CORE_INITIAL_PLAN_WORDS {
            shared::namespace::CoreInitialPlan::from_words(
                &request.descriptor_words[..shared::namespace::CORE_INITIAL_PLAN_WORDS]).ok()
        } else { None };
        if publication.interface_id != shared::process_service::INTERFACE_ID
            || publication.interface_revision != shared::process_service::INTERFACE_REVISION
            || publication.operation_set_id != shared::process_service::OPERATION_SET_ID
            || request.expected_interface_revision != shared::process_service::INTERFACE_REVISION
            || request.operation != shared::process_service::START_ORDINARY
            || request.inline_count != 1 || request.inline[1] != 0
            || plan.is_none()
            || request.attachment_count as usize != 2 + plan.unwrap().extra_count()
            || attachments.len() != 2 + plan.unwrap().extra_count()
            || attachments[0].mode != TransferMode::Move
            || attachments[0].source.decode().is_none_or(|parts| parts.kind != HandleType::StartPermit)
            || attachments[0].requested != GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0)
            || attachments[1].mode != TransferMode::Move
            || attachments[1].source.decode().is_none_or(|parts| parts.kind != HandleType::Namespace)
            || attachments[1].requested != GrantBounds::new(
                Rights::from_bits(shared::namespace::RIGHT_READ),
                Deadline::new(plan.unwrap().deadline().ticks, plan.unwrap().deadline().clock_epoch), 1, 0)
            || mode != InvokeMode::Start || kind != InvocationCallKind::Own
        { return Err(KernelStatus::UnsupportedOperation); }
        Ok(InvocationPolicyAuthorization {
            decision: InvocationPolicyDecision {
                operation_units: 2, maximum_call_ticks: 1_000,
                reservation: InvocationBudgetSet::new(10, 1, 64, 1),
                per_origin_outstanding_limit: 8,
                per_origin_budget_limit: InvocationBudgetSet::new(80, 8, 512, 8),
                maximum_delegation_depth: 0,
                bulk_terminal_disposition: BulkTerminalDisposition::NoBulk,
            },
            policy_set_digest: PolicySetDigest::from_authority([0xa5; 32]),
        })
    }
}

// The provider is an existing live World actor. This validates the authority/IPC
// mechanism and original tables, not the production machine's approved PM role.
fn genuine_terminal_and_destroy_permit_wait(life: &mut Authority, permit: ObjectRef,
    source: crate::wait::WaitSourceId, waits: &mut WaitCore<32, 10, 8>,
    prepared_terminal: Option<PreparedOrdinaryStartPermitWaitTerminal>)
{
    let terminal = prepared_terminal.unwrap_or_else(||
        life.preflight_ordinary_start_permit_wait_terminal(permit, waits).unwrap());
    let mut wakes = crate::wait::WakeBatch::<32>::new();
    life.commit_ordinary_start_permit_wait_terminal(waits, terminal, &mut wakes);
    assert!(wakes.as_slice().is_empty());
    assert_eq!(waits.source_snapshot(source),
        Ok((u64::MAX, shared::kernel_abi::START_PERMIT_READY_TERMINAL)));
    assert_eq!(life.resolve_ordinary_start_permit_wait_source(permit,
        shared::kernel_abi::START_PERMIT_READY_MASK), Ok(source));
    let destroy = life.preflight_ordinary_start_permit_wait_destroy(permit, waits).unwrap();
    let destroyed_wakes = life.commit_ordinary_start_permit_wait_destroy(waits, destroy);
    assert!(destroyed_wakes.as_slice().is_empty());
    assert_eq!(waits.source_snapshot(source), Err(KernelStatus::StaleHandle));
    assert_eq!(waits.destroy_source(source), Err(KernelStatus::StaleHandle));
    assert!(life.resolve_ordinary_start_permit_wait_source(permit,
        shared::kernel_abi::START_PERMIT_READY_MASK).is_err());
    assert!(life.preflight_ordinary_start_permit_wait_destroy(permit, waits).is_err());
}

struct OrdinaryProviderPublicationTest {
    permits: PublicationPermitArena<1>,
    plan: crate::endpoint::PreparedBootEndpointPublication,
    endpoint: ObjectRef,
    publication: EndpointPublication,
}

fn prepared_ordinary_provider_publication(
    world: &mut World,
    endpoints: &mut EndpointArena<5, 2>,
    waits: &mut WaitCore<32, 10, 8>,
    proof: &PreparedOrdinaryStartPermitMove,
    current_assembler: StartFact,
) -> OrdinaryProviderPublicationTest {
    use crate::invocation_policy::{InvocationPolicyRegistry, InvocationPolicySetKey};
    use crate::lifecycle::BootGenerationId;
    let target = proof.process();
    assert_eq!(world.authority.sealed_caller(target), Err(KernelStatus::OperationDenied),
        "a genuine Prepared target has no Live caller identity");
    let prepared = world.authority
        .ordinary_prepared_publication_context(proof, current_assembler).unwrap();
    assert_eq!(prepared.permit(), proof.permit());
    assert!(matches!(prepared.issuer(), PermitIssuer::Assembler { .. }));
    let publication = EndpointPublication {
        package_instance_id: [prepared.context().package_instance.raw(), 0],
        workspace_id: [prepared.context().workspace.workspace.raw(), 0],
        interface_id: [0x534f_534f_5244_454e, 1],
        interface_revision: 1,
        operation_set_id: 0x534f_534f_5244_0001,
        invocation_policy_id: 1,
    };
    let key = InvocationPolicySetKey::from_publication(publication);
    let rules = &shared::system_boot::IDENTITY_INVOCATION_RULES;
    let mut policies = InvocationPolicyRegistry::<1, 2>::new(BootGenerationId::new(70).unwrap());
    let seal = policies.install_profile_set(prepared.issuer(), key, rules).unwrap();
    assert_eq!(policies.install_profile_set(prepared.issuer(), key, rules), Ok(seal),
        "same stable key and canonical set reuse the original row");
    assert_eq!(policies.installed_sets(), 1);

    let mut wrong_issuer_policies = InvocationPolicyRegistry::<1, 2>::new(
        BootGenerationId::new(70).unwrap());
    let wrong_issuer = PermitIssuer::BootServiceSet { generation: BootGenerationId::new(70).unwrap() };
    let wrong_issuer_seal = wrong_issuer_policies.install_profile_set(wrong_issuer, key, rules).unwrap();
    let mut permits = PublicationPermitArena::<1>::new();
    let target_endpoint = EndpointAuthority::new(&mut *endpoints, &mut *waits)
        .create_unpublished(target, 1).unwrap();
    let record = OrdinaryEndpointRecord {
        start_permit: proof.permit(), target_slot: 6, source_owner: current_assembler.process,
        provider_handle: RawHandle::INVALID, client_handle: RawHandle::INVALID,
        queue_capacity: 1, client_rights: ENDPOINT_INVOKE.bits(),
    };
    let trampoline = TrampolineId::new(1).unwrap();
    assert_eq!(permits.seal_ordinary(prepared, &wrong_issuer_policies, target_endpoint,
        publication, wrong_issuer_seal, trampoline, record), Err(KernelStatus::StalePermit));
    assert_eq!(permits.available(), 1, "wrong issuer cannot consume a publication slot");

    let permit = permits.seal_ordinary(prepared, &policies, target_endpoint, publication,
        seal, trampoline, record).unwrap();
    assert_eq!(permits.available(), 0);
    let row = permits.ordinary_records(proof.permit()).next().unwrap();
    let plan = EndpointAuthority::new(&mut *endpoints, &mut *waits)
        .preflight_ordinary_publication(&permits, prepared, row).unwrap();
    assert_eq!(row.record.start_permit, proof.permit());
    assert_eq!(row.endpoint, target_endpoint);

    let wrong_endpoint = EndpointAuthority::new(&mut *endpoints, &mut *waits)
        .create_unpublished(current_assembler.process, 1).unwrap();
    let mut wrong_target_permits = PublicationPermitArena::<1>::new();
    let wrong_target_permit = wrong_target_permits.seal_ordinary(prepared, &policies,
        wrong_endpoint, publication, seal, trampoline, record).unwrap();
    assert!(matches!(EndpointAuthority::new(&mut *endpoints, &mut *waits)
        .preflight_ordinary_publication(&wrong_target_permits, prepared,
            wrong_target_permits.ordinary_records(proof.permit()).next().unwrap()),
        Err(KernelStatus::StalePermit)), "the recorded target must own the actual Endpoint");
    wrong_target_permits.abort_prepared(wrong_target_permit, wrong_endpoint, target).unwrap();
    assert_eq!(wrong_target_permits.available(), 1);
    EndpointAuthority::new(&mut *endpoints, &mut *waits).release(wrong_endpoint);

    permits.abort_prepared(permit, target_endpoint, target).unwrap();
    assert_eq!(permits.available(), 1, "aborting a publication returns its registry slot");
    assert!(permits.ordinary_records(proof.permit()).next().is_none());
    assert_eq!(permits.abort_prepared(permit, target_endpoint, target), Err(KernelStatus::StaleHandle));
    let recycled = permits.seal_ordinary(prepared, &policies, target_endpoint, publication,
        seal, trampoline, record).unwrap();
    assert_ne!(recycled, permit, "recycling advances the publication permit generation");
    let row = permits.ordinary_records(proof.permit()).next().unwrap();
    let plan = EndpointAuthority::new(&mut *endpoints, &mut *waits)
        .preflight_ordinary_publication(&permits, prepared, row).unwrap();
    assert_eq!(permits.available(), 0);
    OrdinaryProviderPublicationTest { permits, plan, endpoint: target_endpoint, publication }
}

fn genuine_ordinary_permit_ipc(world: &mut World,
    objects: &mut crate::objects::ObjectAuthority<4, 480>, assembler: ObjectRef,
    provider: ObjectRef, source_permit: RawHandle, permit: ObjectRef, path: TransferTargetPath, coordinate: bool,
    waits: &mut WaitCore<32, 10, 8>, permit_wait_source: Option<crate::wait::WaitSourceId>)
    -> (Option<RawHandle>, EndpointArena<5, 2>, Option<(RawHandle, LifecycleEpoch)>,
        Option<OrdinaryProviderPublicationTest>)
{
    use crate::ipc_core::{InvocationPeerTable, PreparedInvokeStart, InvokeStartResult,
        PreparedBoundedReceive, BoundedReceiveCommitOutcome};
    let mut endpoints = EndpointArena::<5, 2>::new();
    let mut invocations = InvocationArena::<6>::with_audit_capacity_for_test(64, waits);
    let mut replies = ReplyArena::<4>::new();
    let identities = RealActorSnapshots([world.authority.sealed_caller(assembler).unwrap(),
        world.authority.sealed_caller(provider).unwrap()]);
    let current_assembler = world.authority.start_fact(assembler).unwrap();
    let (endpoint, caller_endpoint, provider_endpoint) = {
        let mut owner = EndpointAuthority::new(&mut endpoints, &mut *waits);
        let endpoint = owner.create_unpublished(provider, 2).unwrap();
        let revocation = owner.current_revocation(endpoint).unwrap();
        let context = world.authority.start_fact(provider).unwrap().context;
        owner.publish_fixture(endpoint, provider, EndpointPublication {
            package_instance_id: [context.package_instance.raw(), 0],
            workspace_id: [context.workspace.workspace.raw(), 0],
            interface_id: shared::process_service::INTERFACE_ID,
            interface_revision: shared::process_service::INTERFACE_REVISION,
            operation_set_id: shared::process_service::OPERATION_SET_ID,
            invocation_policy_id: 8,
        }).unwrap();
        let (caller, service) = world.authority.publication.handle_pair_mut(
            assembler.slot as usize, provider.slot as usize);
        let provider_endpoint = service.issue(endpoint, transfer_grant(ENDPOINT_RECEIVE, revocation)).unwrap();
        owner.retain(endpoint).unwrap();
        let caller_endpoint = caller.issue(endpoint, transfer_grant(ENDPOINT_INVOKE, revocation)).unwrap();
        (endpoint, caller_endpoint, provider_endpoint)
    };
    let plan = shared::namespace::CoreInitialPlan::new(
        shared::startup_abi::EntryContractId::new([0xc3; 16]).unwrap(),
        5,
        7,
        shared::kernel_abi::AbsoluteDeadline::new(80, 3),
    ).unwrap();
    let plan = if path == TransferTargetPath::TypedPermitReceive {
        plan.with_byte_channel_creation().with_initial_handles(&[
            shared::namespace::InitialHandleSpec::new(6, HandleType::Endpoint, ENDPOINT_INVOKE.bits()).unwrap(),
        ]).unwrap()
    } else {
        plan
    };
    let (namespace_endpoint, namespace_provider_raw) = {
        let mut owner = EndpointAuthority::new(&mut endpoints, &mut *waits);
        let endpoint = owner.create_unpublished(assembler, 1).unwrap();
        let revocation = owner.current_revocation(endpoint).unwrap();
        let context = world.authority.start_fact(assembler).unwrap().context;
        owner.publish_fixture(endpoint, assembler, EndpointPublication {
            package_instance_id: [context.package_instance.raw(), 0],
            workspace_id: [context.workspace.workspace.raw(), 0],
            interface_id: shared::namespace::INTERFACE_ID,
            interface_revision: shared::namespace::INTERFACE_REVISION,
            operation_set_id: shared::namespace::OPERATION_SET_ID,
            invocation_policy_id: 9,
        }).unwrap();
        let grant = GrantCeiling::new(
            GrantBounds::new(ENDPOINT_RECEIVE, Deadline::new(80, 3), 1, 0), revocation);
        let raw = world.authority.publication.handles_mut(assembler.slot as usize)
            .issue(endpoint, grant).unwrap();
        (endpoint, raw)
    };
    let expected = *world.authority.handles(assembler).unwrap()
        .resolve(source_permit, HandleType::StartPermit, Rights::NONE).unwrap();
    assert_eq!(expected.grant.bounds,
        GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0));
    assert_eq!(expected.grant.revocation, RevocationStamp::new(0, 0));
    let authority = match world.authority.permits[permit.slot as usize] {
        PermitSlot::Prepared { authority, .. } => authority,
        _ => panic!("the genuine StartPrepare must retain its actual permit"),
    };
    if path == TransferTargetPath::TypedPermitAdmissionRevoked {
        let snapshot = world.authority.handles(assembler).unwrap().snapshot_id();
        world.authority.revoke_launch_authority(authority).unwrap();
        assert!(world.authority.preflight_ordinary_start_permit_ipc_move(
            world.authority.handles(assembler).unwrap(), source_permit, current_assembler,
            endpoint, permit).is_err(), "fresh admission must still reject a revoked LA");
        assert_eq!(world.authority.handles(assembler).unwrap().snapshot_id(), snapshot);
        assert_eq!(*world.authority.handles(assembler).unwrap().resolve(source_permit,
            HandleType::StartPermit, Rights::NONE).unwrap(), expected);
        assert!(matches!(world.authority.permits[permit.slot as usize], PermitSlot::Prepared { .. }),
            "the rejected effect-free Move cannot terminalize the actual Prepared target");
        return (None, endpoints, None, None);
    }
    let proof = world.authority.preflight_ordinary_start_permit_ipc_move(
        world.authority.handles(assembler).unwrap(), source_permit, current_assembler,
        endpoint, permit).unwrap();
    let selector = proof.launch().raw();
    let binding = world.authority.preflight_ordinary_namespace_binding(
        &proof, current_assembler, plan, selector, Deadline::new(50, 3)).unwrap();
    let (namespace_object, namespace_source_raw) = {
        let mut endpoint_authority = EndpointAuthority::new(&mut endpoints, &mut *waits);
        let birth = endpoint_authority.preflight_namespace_birth(namespace_endpoint, binding).unwrap();
        let namespace_object = birth.object();
        let grant = GrantCeiling::new(
            GrantBounds::new(
                Rights::from_bits(shared::namespace::RIGHT_READ),
                Deadline::new(plan.deadline().ticks, plan.deadline().clock_epoch),
                1,
                0,
            ),
            birth.revocation(),
        );
        assert_eq!(endpoint_authority.commit_namespace_birth(birth), namespace_object);
        let source_table = world.authority.publication.handles_mut(assembler.slot as usize);
        let raw = source_table.preflight_issue(HandleType::Namespace).unwrap();
        assert_eq!(source_table.issue(namespace_object, grant).unwrap(), raw);
        world.authority.commit_ordinary_namespace_birth(&proof, crate::lifecycle::OrdinaryNamespaceBirth {
            source_owner: assembler,
            source_handle: raw,
            namespace: namespace_object,
            grant,
            plan,
            checked_target: None,
        });
        (namespace_object, raw)
    };
    assert_eq!(endpoints.namespace_binding(namespace_object), Ok(binding));
    assert_eq!(endpoints.namespace_endpoint(namespace_object), Ok(namespace_endpoint));
    let provider_capability = *world.authority.handles(assembler).unwrap().resolve(
        namespace_provider_raw, HandleType::Endpoint, ENDPOINT_RECEIVE).unwrap();
    assert_eq!(provider_capability.object, namespace_endpoint);
    let namespace_source = *world.authority.handles(assembler).unwrap().resolve(
        namespace_source_raw, HandleType::Namespace, Rights::from_bits(shared::namespace::RIGHT_READ)).unwrap();
    assert_eq!(namespace_source.object, namespace_object);
    let extra_endpoint = if plan.extra_count() != 0 {
        let source = world.authority.publication.handles_mut(assembler.slot as usize);
        let cap = *source.resolve(caller_endpoint, HandleType::Endpoint, ENDPOINT_INVOKE).unwrap();
        let mut endpoint_owner = EndpointAuthority::new(&mut endpoints, &mut *waits);
        source.close(namespace_provider_raw, &mut endpoint_owner).unwrap();
        endpoint_owner.retain(cap.object).unwrap();
        Some(source.issue(cap.object, cap.grant).unwrap())
    } else { None };
    let initial_sources: &[RawHandle] = extra_endpoint.as_slice();
    let (descriptor_bytes, descriptor_length) = shared::process_service::encode_start_ordinary_initial_move_descriptor(
        source_permit, namespace_source_raw, initial_sources, plan).unwrap();
    let descriptor_object = objects.mint_buffer(&descriptor_bytes[..descriptor_length]).unwrap();
    let initial_requests: Vec<TransferRequest> = initial_sources.iter().enumerate().map(|(index, source)| {
        let spec = plan.extra(index).unwrap();
        TransferRequest { source: *source, mode: TransferMode::Move,
            requested: GrantBounds::new(Rights::from_bits(spec.rights),
                Deadline::new(plan.deadline().ticks, plan.deadline().clock_epoch), 1, 0) }
    }).collect();
    let descriptor_grant = transfer_grant(BUFFER_READ,
        objects.current_revocation(descriptor_object).unwrap());
    let descriptor = world.authority.publication.handles_mut(assembler.slot as usize)
        .issue(descriptor_object, descriptor_grant).unwrap();
    let proof = world.authority.preflight_ordinary_start_permit_ipc_move(
        world.authority.handles(assembler).unwrap(), source_permit, current_assembler,
        endpoint, permit).unwrap();
    let mut proof_ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, waits);
    let namespace_router = proof_ipc.object_router(objects);
    let proof = world.authority.complete_ordinary_pm_namespace_move(
        world.authority.handles(assembler).unwrap(), proof, namespace_source_raw,
        GrantBounds::new(Rights::from_bits(shared::namespace::RIGHT_READ),
            Deadline::new(plan.deadline().ticks, plan.deadline().clock_epoch), 1, 0),
        plan, &initial_requests, &namespace_router, Deadline::new(50, 3)).unwrap();
    drop(namespace_router);
    drop(proof_ipc);
    let ordinary_publication = if path == TransferTargetPath::TypedPermitReceive {
        Some(prepared_ordinary_provider_publication(
            world, &mut endpoints, &mut *waits, &proof, current_assembler,
        ))
    } else { None };
    let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, waits);
    let mut prepared = core::mem::MaybeUninit::<PreparedInvokeStart<32>>::uninit();
    let mut result = core::mem::MaybeUninit::<InvokeStartResult<32>>::uninit();
    let mut audit_failure = None;
    let mut descriptor_words = [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize];
    descriptor_words[..shared::namespace::CORE_INITIAL_PLAN_WORDS].copy_from_slice(&plan.words());
    {
        let (caller, service) = world.authority.publication.handle_pair_mut(
            assembler.slot as usize, provider.slot as usize);
        let mut peer = InvocationPeerTable::Distinct(service);
        unsafe {
            ipc.prepare_ordinary_start_permit_invoke_start_into(caller, &mut peer, objects,
                &OrdinaryPermitPolicy, &identities, InvokeStartRequest {
                    caller: assembler, endpoint: caller_endpoint,
                    request: InvocationRequest {
                        expected_interface_revision: shared::process_service::INTERFACE_REVISION,
                        operation: shared::process_service::START_ORDINARY,
                        inline_count: 1, inline: [0; 2],
                        descriptor_word_count: shared::namespace::CORE_INITIAL_PLAN_WORDS as u8,
                        descriptor_words,
                        attachment_count: (2 + plan.extra_count()) as u8,
                    }, descriptor, deadline: Deadline::new(plan.deadline().ticks, plan.deadline().clock_epoch),
                    invocation_revocation: RevocationStamp::new(31, 71),
                }, Deadline::new(50, 3), &proof, &mut audit_failure,
                prepared.as_mut_ptr()).unwrap();
            assert_eq!(caller.resolve(source_permit, HandleType::StartPermit, Rights::NONE),
                Err(KernelStatus::OperationDenied),
                "the original prepare escrows the real source before publication");
            ipc.revalidate_prepared_ordinary_start_permit_invoke_start(caller, &peer,
                prepared.assume_init_ref(), &proof).unwrap();
        }
    }
    world.authority.revalidate_ordinary_start_permit_ipc_move(&proof, current_assembler).unwrap();
    let started = {
        let (caller, service) = world.authority.publication.handle_pair_mut(
            assembler.slot as usize, provider.slot as usize);
        let mut peer = InvocationPeerTable::Distinct(service);
        unsafe {
            ipc.commit_prepared_ordinary_start_permit_invoke_start_in_place(caller,
                &mut peer, &proof, prepared.as_mut_ptr(), result.as_mut_ptr());
            result.assume_init()
        }
    };
    assert!(audit_failure.is_none());
    assert_eq!(world.authority.handles(assembler).unwrap().resolve(source_permit,
        HandleType::StartPermit, Rights::NONE), Err(KernelStatus::StaleHandle));
    let invocation = world.authority.handles(assembler).unwrap().resolve(started.invocation,
        HandleType::Invocation, Rights::NONE).unwrap().object;
    let original_release = crate::capability::preflight_release_request_attachments(
        world.authority.handles(provider).unwrap(), invocation).unwrap();
    let custody = crate::capability::prepare_release_ordinary_start_permit_request_attachments(
        world.authority.handles(provider).unwrap(), &original_release).unwrap().unwrap();
    assert_eq!(custody.permit(), permit);
    assert_eq!(custody.namespace(), namespace_object);
    assert_eq!(custody.namespace_grant().bounds, GrantBounds::new(
        Rights::from_bits(shared::namespace::RIGHT_READ),
        Deadline::new(plan.deadline().ticks, plan.deadline().clock_epoch), 1, 0));
    assert!(!original_release.is_empty());
    let reserved = crate::capability::preview_ordinary_start_permit_request_attachment(
        world.authority.handles(provider).unwrap(), &custody).unwrap();
    assert_eq!(custody.extra_count(), plan.extra_count());
    let mut reserved_initial = [RawHandle::INVALID; shared::namespace::MAX_INITIAL_EXTRAS];
    let reserved_namespace = crate::capability::preview_ordinary_start_namespace_request_attachment(
        world.authority.handles(provider).unwrap(), &custody).unwrap();
    assert_ne!(reserved.decode().unwrap().slot, reserved_namespace.decode().unwrap().slot);
    assert_eq!(world.authority.handles(provider).unwrap().resolve(reserved,
        HandleType::StartPermit, Rights::NONE), Err(KernelStatus::InvalidHandle),
        "published request custody remains Reserved until actual Receive");
    let provider_occupied_before_terminal = world.authority.handles(provider).unwrap().occupied();
    if path == TransferTargetPath::TypedPermitProviderDead {
        let (invalidated, _) = ipc.begin_provider_death(provider).unwrap();
        assert_eq!(invalidated, 1, "the actual Endpoint enters Closing before terminal cleanup");
        assert_eq!(ipc.next_pending_provider_invocation(provider), Ok(Some(invocation)));
        let mut attempt = ipc.prepare_provider_dead_attempt(world.authority.handles(provider).unwrap(),
            provider, invocation, Deadline::new(50, 3)).unwrap();
        let custody = crate::capability::prepare_release_ordinary_start_permit_request_attachments(
            world.authority.handles(provider).unwrap(), attempt.request_release().unwrap()).unwrap().unwrap();
        let request_release = attempt.take_request_release().unwrap();
        assert_eq!(request_release.invocation(), invocation);
        let failure = world.authority.preflight_ordinary_start_permit_reserved_failure_for_process(
            provider, custody, request_release, KernelStatus::ProviderDead).unwrap().unwrap();
        drop(ipc);
        let wait_terminal = world.authority.preflight_ordinary_start_permit_wait_terminal(
            permit, waits).unwrap();
        let mut routed_objects = crate::endpoint::NamespaceObjectRouter::new(&mut endpoints, objects);
        let terminal = world.authority.commit_ordinary_start_permit_reserved_failure_owned_with_terminal(
            failure, &mut routed_objects, |life, actual_permit, _| {
                assert_eq!(actual_permit, permit);
                genuine_terminal_and_destroy_permit_wait(life, permit,
                    permit_wait_source.unwrap(), waits, Some(wait_terminal));
            });
        drop(routed_objects);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut *waits);
        assert_eq!(terminal.invocation(), invocation);
        assert_eq!(terminal.status(), KernelStatus::ProviderDead);
        let failure = terminal.failure().unwrap();
        assert_eq!(failure.permit(), permit);
        let termination = failure.termination();
        assert_eq!(termination.cause, TerminationCause::StartFailed);
        assert_eq!(termination.actor, TerminationActor::Kernel);
        let provider_snapshot = world.authority.handles(provider).unwrap().snapshot_id();
        let parent_usage = world.usage();
        assert_eq!(world.authority.handles(provider).unwrap().resolve(reserved,
            HandleType::StartPermit, Rights::NONE), Err(KernelStatus::StaleHandle));
        assert_eq!(world.authority.handles(provider).unwrap().resolve(reserved_namespace,
            HandleType::Namespace, Rights::from_bits(shared::namespace::RIGHT_READ)), Err(KernelStatus::StaleHandle),
            "ProviderDead consumes the paired Namespace reservation with the permit reservation");
        ipc.commit_ordinary_start_permit_provider_dead_preterminal(world.authority.handles(provider).unwrap(),
            &mut attempt, &terminal);
        let wakes = ipc.commit_provider_dead_terminal(attempt);
        assert!(wakes.as_slice().is_empty());
        assert_eq!(ipc.next_pending_provider_invocation(provider), Ok(None));
        let release = crate::capability::preflight_release_request_attachments(
            world.authority.handles(provider).unwrap(), invocation).unwrap();
        assert!(release.is_empty(), "typed ProviderDead consumed the original reservation once");
        let finished = ipc.finish_provider_death(provider,
            world.authority.publication.handles_mut(provider.slot as usize), objects).unwrap();
        assert_eq!(finished.drained_invocations, 1);
        let finished_again = ipc.finish_provider_death(provider,
            world.authority.publication.handles_mut(provider.slot as usize), objects).unwrap();
        assert_eq!(finished_again.drained_invocations, 0);
        assert_eq!(world.authority.handles(provider).unwrap().snapshot_id(), provider_snapshot);
        assert_eq!(world.authority.handles(provider).unwrap().occupied(), provider_occupied_before_terminal,
            "ProviderDead releases both reserved destination slots without changing unrelated ownership");
        assert_eq!(world.authority.handles(provider).unwrap().resolve(reserved_namespace,
            HandleType::Namespace, Rights::from_bits(shared::namespace::RIGHT_READ)), Err(KernelStatus::StaleHandle));
        assert_eq!(world.authority.termination_fact(failure.process()), Ok(termination));
        assert_eq!(world.usage(), parent_usage);
        let result = ipc.take_result(world.authority.publication.handles_mut(assembler.slot as usize),
            objects, started.invocation, Deadline::new(50, 3)).unwrap();
        assert_eq!(result.result.transport, KernelStatus::ProviderDead);
        assert_eq!(result.delivery_status, KernelStatus::Success);
        assert_eq!(result.attachment_count, 0);
        ipc.close_invocation_handle(world.authority.publication.handles_mut(assembler.slot as usize),
            objects, started.invocation).unwrap();
        assert_eq!(ipc.close_invocation_handle(
            world.authority.publication.handles_mut(assembler.slot as usize), objects,
            started.invocation), Err(KernelStatus::StaleHandle));
        drop(ipc);
        assert_eq!(endpoints.namespace_binding(namespace_object),
            Err(KernelStatus::StaleHandle), "ProviderDead releases the actual Namespace view exactly once");
        assert_eq!(world.authority.handles(provider).unwrap().snapshot_id(), provider_snapshot);
        assert_eq!(world.authority.termination_fact(failure.process()), Ok(termination));
        assert_eq!(world.usage(), parent_usage);
        return (None, endpoints, None, None);
    }
    if path == TransferTargetPath::TypedPermitCancelAfterEpoch {
        let epoch = match world.authority.authorities[authority.slot as usize] {
            LaunchAuthoritySlot::Occupied { revocation_epoch, .. } => revocation_epoch,
            _ => panic!("the genuine child LA remains live before the monotonic epoch advance"),
        };
        world.authority.set_authority_revocation_epoch(authority, epoch.checked_add(1).unwrap()).unwrap();
    } else if path == TransferTargetPath::TypedPermitCancelAfterRevoke {
        world.authority.revoke_launch_authority(authority).unwrap();
    }
    if path.typed_cancel() {
        let mut attempt = ipc.prepare_cancel_attempt(world.authority.handles(assembler).unwrap(),
            world.authority.handles(provider).unwrap(), started.invocation, Deadline::new(50, 3)).unwrap();
        let custody = crate::capability::prepare_release_ordinary_start_permit_request_attachments(
            world.authority.handles(provider).unwrap(), attempt.request_release().unwrap()).unwrap().unwrap();
        let request_release = attempt.take_request_release().unwrap();
        assert_eq!(request_release.invocation(), invocation);
        let failure = world.authority.preflight_ordinary_start_permit_reserved_failure_for_process(
            provider, custody, request_release, KernelStatus::Cancelled).unwrap().unwrap();
        ipc.revalidate_cancel_attempt(world.authority.handles(assembler).unwrap(),
            world.authority.handles(provider).unwrap(), &attempt).unwrap();
        drop(ipc);
        let wait_terminal = world.authority.preflight_ordinary_start_permit_wait_terminal(
            permit, waits).unwrap();
        let mut routed_objects = crate::endpoint::NamespaceObjectRouter::new(&mut endpoints, objects);
        let terminal = world.authority.commit_ordinary_start_permit_reserved_failure_owned_with_terminal(
            failure, &mut routed_objects, |life, actual_permit, _| {
                assert_eq!(actual_permit, permit);
                genuine_terminal_and_destroy_permit_wait(life, permit,
                    permit_wait_source.unwrap(), waits, Some(wait_terminal));
            });
        drop(routed_objects);
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut *waits);
        assert_eq!(terminal.invocation(), invocation);
        assert_eq!(terminal.status(), KernelStatus::Cancelled);
        assert_eq!(terminal.failure().unwrap().permit(), permit);
        assert_eq!(world.authority.handles(provider).unwrap().resolve(reserved,
            HandleType::StartPermit, Rights::NONE), Err(KernelStatus::StaleHandle));
        ipc.commit_ordinary_start_permit_cancel_preterminal(world.authority.handles(provider).unwrap(),
            &mut attempt, &terminal);
        let wakes = ipc.commit_cancel_terminal(attempt);
        assert!(wakes.as_slice().is_empty());
        let result = ipc.take_result(world.authority.publication.handles_mut(assembler.slot as usize),
            objects, started.invocation, Deadline::new(50, 3)).unwrap();
        assert_eq!(result.result.transport, KernelStatus::Cancelled);
        assert_eq!(result.attachment_count, 0);
        drop(ipc);
        assert_eq!(world.authority.handles(provider).unwrap().occupied(), provider_occupied_before_terminal,
            "Cancel releases both reserved destination slots");
        assert_eq!(world.authority.handles(provider).unwrap().resolve(reserved_namespace,
            HandleType::Namespace, Rights::from_bits(shared::namespace::RIGHT_READ)), Err(KernelStatus::StaleHandle),
            "Cancel consumes the paired Namespace reservation");
        assert_eq!(endpoints.namespace_binding(namespace_object),
            Err(KernelStatus::StaleHandle), "Cancel releases the actual Namespace view exactly once");
        assert_eq!(EndpointAuthority::new(&mut endpoints, &mut *waits).queue_len(endpoint), Ok(1),
            "Cancel preserves the original FIFO terminal marker until Receive drains it");
        return (None, endpoints, None, None);
    }
    let mut receive = core::mem::MaybeUninit::<PreparedBoundedReceive<2, 8, 32>>::uninit();
    let mut outcome = core::mem::MaybeUninit::<BoundedReceiveCommitOutcome<32>>::uninit();
    let provider_snapshot_before_receive = world.authority.handles(provider).unwrap().snapshot_id();
    let provider_occupied_before_receive = world.authority.handles(provider).unwrap().occupied();
    let receive_now = if path == TransferTargetPath::TypedPermitDeadlineReceive {
        Deadline::new(81, 3)
    } else { Deadline::new(50, 3) };
    unsafe {
        ipc.prepare_ordinary_start_permit_bounded_receive_into(world.authority.handles(provider).unwrap(),
            objects, provider_endpoint, provider, receive_now, RevocationStamp::new(41, 71),
            receive.as_mut_ptr()).unwrap();
        let mut receipts = [None, None];
        ipc.revalidate_ordinary_start_permit_bounded_receive(world.authority.handles(provider).unwrap(),
            objects, receive.assume_init_ref(), &receipts).unwrap();
        if path == TransferTargetPath::TypedPermitDeadlineReceive {
            let prepared = receive.assume_init_mut();
            assert!(prepared.encoded_envelope().is_none());
            let indices: Vec<_> = prepared.request_releases().map(|(index, _)| index).collect();
            assert_eq!(indices, vec![0]);
            drop(ipc);
            for index in indices {
                assert_eq!(prepared.request_terminal_status(index), KernelStatus::DeadlineExceeded);
                let release = prepared.take_request_release(index).unwrap();
                let custody = crate::capability::prepare_release_ordinary_start_permit_request_attachments(
                    world.authority.handles(provider).unwrap(), &release).unwrap().unwrap();
                let failure = world.authority.preflight_ordinary_start_permit_reserved_failure_for_process(
                    provider, custody, release, KernelStatus::DeadlineExceeded).unwrap().unwrap();
                let wait_terminal = world.authority.preflight_ordinary_start_permit_wait_terminal(
                    permit, waits).unwrap();
                let mut routed_objects = crate::endpoint::NamespaceObjectRouter::new(&mut endpoints, objects);
                let receipt = world.authority.commit_ordinary_start_permit_reserved_failure_owned_with_terminal(
                    failure, &mut routed_objects, |life, actual_permit, _| {
                        assert_eq!(actual_permit, permit);
                        genuine_terminal_and_destroy_permit_wait(life, permit,
                            permit_wait_source.unwrap(), waits, Some(wait_terminal));
                    });
                drop(routed_objects);
                assert_eq!(receipt.invocation(), invocation);
                assert_eq!(receipt.status(), KernelStatus::DeadlineExceeded);
                assert_eq!(receipt.failure().unwrap().permit(), permit);
                receipts[index] = Some(receipt);
            }
            let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut *waits);
            ipc.revalidate_ordinary_start_permit_bounded_receive(world.authority.handles(provider).unwrap(),
                objects, prepared, &receipts).unwrap();
            ipc.commit_ordinary_start_permit_bounded_receive_in_place(
                world.authority.publication.handles_mut(provider.slot as usize), objects,
                &receipts, receive.as_mut_ptr(), outcome.as_mut_ptr());
            assert!(!outcome.assume_init_ref().delivered());
            assert!(outcome.assume_init_ref().wakes().as_slice().is_empty());
            assert_eq!(world.authority.handles(provider).unwrap().resolve(reserved,
                HandleType::StartPermit, Rights::NONE), Err(KernelStatus::StaleHandle));
            assert_eq!(world.authority.handles(provider).unwrap().resolve(reserved_namespace,
                HandleType::Namespace, Rights::from_bits(shared::namespace::RIGHT_READ)), Err(KernelStatus::StaleHandle),
                "deadline failure consumes the paired Namespace reservation");
            let result = ipc.take_result(world.authority.publication.handles_mut(assembler.slot as usize),
                objects, started.invocation, receive_now).unwrap();
            assert_eq!(result.result.transport, KernelStatus::DeadlineExceeded);
            assert_eq!(result.attachment_count, 0);
            drop(ipc);
            assert_eq!(world.authority.handles(provider).unwrap().occupied(), provider_occupied_before_terminal,
                "deadline failure releases both reserved destination slots");
            assert_eq!(endpoints.namespace_binding(namespace_object),
                Err(KernelStatus::StaleHandle), "deadline failure releases the actual Namespace view once");
            assert_eq!(EndpointAuthority::new(&mut endpoints, &mut *waits).queue_len(endpoint), Ok(0),
                "the original bounded Receive plan drains its exact expired FIFO prefix after permit source destruction");
            return (None, endpoints, None, None);
        }
        let prepared = receive.assume_init_ref();
        let envelope = shared::kernel_abi::ReceivedInvocationEnvelope::decode(
            prepared.encoded_envelope().unwrap()).unwrap();
        assert_eq!(envelope.attachment_count as usize, 2 + plan.extra_count());
        reserved_initial[..plan.extra_count()].copy_from_slice(&envelope.attachments[2..2 + plan.extra_count()]);
        assert_eq!(envelope.attachments[0], reserved);
        assert_eq!(envelope.attachments[1], reserved_namespace);
        assert!(prepared.request_releases().next().is_none());
        ipc.revalidate_ordinary_start_permit_bounded_receive(world.authority.handles(provider).unwrap(),
            objects, prepared, &receipts).unwrap();
        ipc.commit_ordinary_start_permit_bounded_receive_in_place(
            world.authority.publication.handles_mut(provider.slot as usize), objects,
            &receipts, receive.as_mut_ptr(), outcome.as_mut_ptr());
        assert!(outcome.assume_init_ref().delivered());
        assert_eq!(world.authority.handles(provider).unwrap().occupied(), provider_occupied_before_receive + 3 + plan.extra_count(),
            "the original Receive commits one Reply and both independently reserved destination slots");
        assert_ne!(world.authority.handles(provider).unwrap().snapshot_id(), provider_snapshot_before_receive,
            "the provider snapshot changes when both Move attachments become Owned");
    }
    let actual = *world.authority.handles(provider).unwrap().resolve(reserved,
        HandleType::StartPermit, Rights::NONE).unwrap();
    assert_eq!(actual.object, expected.object);
    assert_eq!(actual.grant, expected.grant,
        "the original canonical zero observation grant survives Move and Receive");
    let actual_namespace = *world.authority.handles(provider).unwrap().resolve(
        reserved_namespace, HandleType::Namespace, Rights::from_bits(shared::namespace::RIGHT_READ)).unwrap();
    assert_eq!(actual_namespace.object, namespace_object);
    assert_eq!(actual_namespace.grant, custody.namespace_grant());
    let release = crate::capability::preflight_release_request_attachments(
        world.authority.handles(provider).unwrap(), invocation).unwrap();
    assert!(crate::capability::prepare_release_ordinary_start_permit_request_attachments(
        world.authority.handles(provider).unwrap(), &release).unwrap().is_none(),
        "a received Owned handle is no longer an undelivered request reservation");
    if path == TransferTargetPath::TypedPermitPreparedOwnedClose {
        world.authority.revoke_launch_authority(authority).unwrap();
        let parent_usage = world.usage();
        let close = world.authority.preflight_ordinary_start_permit_owned_close(
            provider, reserved, KernelStatus::Cancelled).unwrap();
        world.authority.revalidate_ordinary_start_permit_owned_close(&close).unwrap();
        drop(ipc);
        let mut routed_objects = crate::endpoint::NamespaceObjectRouter::new(&mut endpoints, objects);
        let failure = world.authority.commit_ordinary_start_permit_owned_close(close, &mut routed_objects).unwrap();
        assert_eq!(*world.authority.handles(provider).unwrap().resolve(reserved_namespace,
            HandleType::Namespace, Rights::from_bits(shared::namespace::RIGHT_READ)).unwrap(), actual_namespace,
            "closing the permit preserves the independently received Owned Namespace");
        world.authority.publication.handles_mut(provider.slot as usize)
            .close(reserved_namespace, &mut routed_objects).unwrap();
        drop(routed_objects);
        assert_eq!(failure.permit(), permit);
        assert_eq!(world.authority.handles(provider).unwrap().resolve(reserved_namespace,
            HandleType::Namespace, Rights::from_bits(shared::namespace::RIGHT_READ)), Err(KernelStatus::StaleHandle));
        assert_eq!(endpoints.namespace_binding(namespace_object),
            Err(KernelStatus::StaleHandle), "the separate Namespace Close releases the actual view exactly once");
        assert_eq!(failure.termination().cause, TerminationCause::StartFailed);
        assert_eq!(failure.termination().actor, TerminationActor::Kernel);
        assert_eq!(world.usage(), parent_usage,
            "closing the observation cannot refund the target's physical backing budget");
        assert!(matches!(world.authority.preflight_ordinary_start_permit_owned_close(
            provider, reserved, KernelStatus::Cancelled), Err(KernelStatus::StaleHandle)));
        assert_eq!(world.usage(), parent_usage);
        return (None, endpoints, None, None);
    }
    drop(ipc);
    // Acquire precedes Stage, which pins this exact coordinator source.
    let target_observation = if coordinate {
        Some(world.authority.acquire_ordinary_target_process(provider, reserved).unwrap())
    } else { None };
    let self_bounds = GrantBounds::new(
        Rights::from_bits(plan.process_self_rights()),
        Deadline::new(plan.deadline().ticks, plan.deadline().clock_epoch), 1, 0);
    assert_eq!(world.authority.start_stage_ordinary_owned_process_self(
        provider, reserved, plan.process_self_slot(), self_bounds, Deadline::new(50, 3)), Ok(1),
        "a received StartPermit stages the exact ProcessSelf slot before StartCommit");
    let mut namespace_request = vec![TransferRequest {
        source: reserved_namespace, mode: TransferMode::Move, requested: actual_namespace.grant.bounds,
    }];
    let mut initial_slots = vec![plan.namespace_slot()];
    for index in 0..plan.extra_count() {
        let spec = plan.extra(index).unwrap();
        let cap = world.authority.handles(provider).unwrap().resolve(reserved_initial[index], spec.kind,
            Rights::from_bits(spec.rights)).unwrap();
        assert_eq!(cap.object, endpoint, "the real source Endpoint survives the same Move/Receive");
        namespace_request.push(TransferRequest { source: reserved_initial[index], mode: TransferMode::Move,
            requested: cap.grant.bounds });
        initial_slots.push(spec.slot);
    }
    let mut stage_ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, waits);
    let mut routed_objects = stage_ipc.object_router(objects);
    assert_eq!(world.authority.start_stage_ordinary_owned_handles(
        provider, reserved, &namespace_request, &initial_slots, &mut routed_objects), Ok(plan.initial_handle_count()),
        "the same received pair stages its actual Namespace handle and grant");
    drop(routed_objects);
    drop(stage_ipc);
    assert_eq!(world.authority.validate_ordinary_namespace_initial_pair(permit), Ok(()));
    assert_eq!(world.authority.handles(provider).unwrap().resolve(reserved_namespace,
        HandleType::Namespace, Rights::from_bits(shared::namespace::RIGHT_READ)),
        Err(KernelStatus::OperationDenied), "the Namespace Move escrows the provider source until StartCommit");
    (Some(reserved), endpoints, target_observation, ordinary_publication)
}

#[test]
fn genuine_terminal_owner_proof_survives_close_revoke_d130_and_backing_ack() {
    for case in [DynamicD90Case::TerminalActive, DynamicD90Case::TerminalRevoking] {
        genuine_lease_pair_publication(TransferTargetPath::DynamicD90(case));
    }
}

#[test]
fn genuine_start_failed_terminal_owner_rejects_another_exit_claiming_same_as() {
    genuine_lease_pair_publication(TransferTargetPath::StartFailedOwnerProof);
}

fn terminal_owner_case(path: TransferTargetPath) -> bool {
    matches!(path, TransferTargetPath::DynamicD90(
        DynamicD90Case::TerminalActive | DynamicD90Case::TerminalRevoking))
}

fn assert_original_terminal_owner(world: &mut World, control: &MemoryControlAuthority,
    active: ActiveMemoryControlFact, fact: StartFact) {
    let terminal = world.authority.termination_fact(fact.process).unwrap();
    assert_eq!(control.preflight_ordinary_termination_owner(&world.authority, terminal, active), Ok(()));
    let slot = fact.process.slot as usize;
    let original = world.authority.processes[slot];
    let mut changed = original;
    let (ProcessSlot::ExitPending { exit, .. } | ProcessSlot::Reclaiming { exit, .. }) = &mut changed
        else { unreachable!() };
    let context = exit.termination.context.as_mut().unwrap();
    context.package_instance = PackageInstanceId::new(context.package_instance.raw() + 1).unwrap();
    if let ExecutionSubject::System { package_instance, .. } = &mut context.subject {
        *package_instance = context.package_instance;
    }
    let changed_fact = exit.termination;
    world.authority.processes[slot] = changed;
    assert_eq!(world.authority.termination_fact(fact.process), Ok(changed_fact));
    assert_eq!(control.preflight_ordinary_termination_owner(&world.authority, changed_fact, active),
        Err(KernelStatus::StalePermit), "actual self-consistent Life context cannot replace captured owner");
    world.authority.processes[slot] = original;
}

// Original Endpoint/handle/WaitCore producers, with the real committed child as
// provider. publish_fixture tests the owner mechanism, not machine admission.
fn genuine_dynamic_endpoint(world: &mut World, fact: StartFact,
    arena: &mut EndpointArena<5, 2>, waits: &mut WaitCore<32, 10, 8>)
    -> (ObjectRef, RawHandle, crate::wait::WaitSourceId)
{
    use crate::endpoint::{ENDPOINT_REQUEST_AVAILABLE, ENDPOINT_WAIT_RECEIVE};
    let mut owner = EndpointAuthority::new(arena, waits);
    let endpoint = owner.create_unpublished(fact.process, 2).unwrap();
    owner.publish_fixture(endpoint, fact.process, EndpointPublication {
        package_instance_id: [fact.context.package_instance.raw(), 0],
        workspace_id: [fact.context.workspace.workspace.raw(), 0],
        interface_id: [5, 6], interface_revision: 3, operation_set_id: 7, invocation_policy_id: 8,
    }).unwrap();
    world.authority.require_ipc_reclaim(fact.process).unwrap();
    let rights = Rights::from_bits(ENDPOINT_RECEIVE.bits() | ENDPOINT_WAIT_RECEIVE.bits());
    let source = owner.resolve_wait_source(endpoint, rights, ENDPOINT_REQUEST_AVAILABLE).unwrap();
    let handle = world.authority.live_handles(fact.process).unwrap().issue(endpoint,
        transfer_grant(rights, owner.current_revocation(endpoint).unwrap())).unwrap();
    (endpoint, handle, source)
}

fn genuine_dynamic_d90(world: &mut World, control: &MemoryControlAuthority,
    active: ActiveMemoryControlFact, address_space: ObjectRef, fact: StartFact, case: DynamicD90Case,
    arena: &mut EndpointArena<5, 2>, waits: &mut WaitCore<32, 10, 8>) -> ExitOperationId
{
    use crate::wait::{CancelCause, WaitCommit, WaitSpec, WaitStart};
    use crate::fault::AddressSpaceFaultPhase;
    use core::mem::MaybeUninit;
    type Dynamic = PreparedOrdinaryDynamicD90<32, 5, 32>;
    let (_, lease) = control.ordinary_address_space_owner(address_space).unwrap().unwrap();
    let thread = ThreadKey::new(fact.thread.slot, fact.thread.generation).unwrap();
    assert!(thread.slot >= 2, "the real child must use its actual World thread slot");
    let exit = ExitOperationId::new(fact.launch.raw()).unwrap();
    let (terminal_cause, actor, status) = if case == DynamicD90Case::KernelFault {
        (TerminationCause::Fault, TerminationActor::Kernel, 23)
    } else { (TerminationCause::ExitDeclared, TerminationActor::ProcessSelf, 0) };
    let prepare = |world: &World, arena: &mut EndpointArena<5, 2>,
        waits: &mut WaitCore<32, 10, 8>, start: &StartFact,
        cause, output: &mut MaybeUninit<Dynamic>| {
        let endpoints = EndpointAuthority::new(arena, waits);
        unsafe { world.authority.prepare_ordinary_dynamic_d90_into(
            lease, start, exit, cause, actor, status,
            &endpoints, &world.fault, None, output.as_mut_ptr()) }
    };
    let revalidate = |world: &World, arena: &mut EndpointArena<5, 2>,
        waits: &mut WaitCore<32, 10, 8>, prepared: &Dynamic| {
        let endpoints = EndpointAuthority::new(arena, waits);
        world.authority.revalidate_ordinary_dynamic_d90(lease, &endpoints,
            &world.fault, prepared)
    };
    let assert_live = |world: &World| {
        assert_eq!(world.authority.start_fact(fact.process), Ok(fact));
        assert_eq!(world.authority.process_lifecycle(fact.process), Ok(ProcessLifecycle::Live));
        assert_eq!(world.authority.thread_lifecycle(fact.thread), Ok(ThreadLifecycle::Ready));
        assert_eq!(world.authority.address_space_phase(address_space), Ok(AddressSpacePhase::Live));
        assert_eq!(world.fault.address_space_fault_phase(fact.address_space),
            Ok(AddressSpaceFaultPhase::Published));
        assert!(world.authority.termination_fact(fact.process).is_err());
        assert!(lease.is_address_space_owned() && !lease.is_closing());
    };
    let mut prepared = MaybeUninit::<Dynamic>::uninit();
    if case == DynamicD90Case::Admission {
        assert_eq!(prepare(world, arena, waits, &fact, TerminationCause::ExitDeclared,
            &mut prepared), Err(KernelStatus::StaleHandle));
        assert_live(world);
    }
    waits.bind_thread(thread).unwrap();
    if case == DynamicD90Case::Admission {
        let snapshot = world.authority.handles(fact.process).unwrap().snapshot_id();
        let usage = world.usage();
        let mut wrong = fact;
        wrong.initial_layout_seal_digest[0] ^= 1;
        assert_eq!(prepare(world, arena, waits, &wrong, TerminationCause::ExitDeclared,
            &mut prepared), Err(KernelStatus::StalePermit));
        assert_eq!(prepare(world, arena, waits, &fact, TerminationCause::StartFailed,
            &mut prepared), Err(KernelStatus::InvalidDescriptor));
        assert_live(world);
        assert_eq!(world.authority.handles(fact.process).unwrap().snapshot_id(), snapshot);
        assert_eq!(world.usage(), usage);

        // Hostile target-table reservation through the real table API. Its key
        // comes from the actual MM, but no Source owner/birth/coverage is minted.
        // Dynamic D90 must refuse this state, not borrow the MM's death coverage.
        let mut before_reservation = MaybeUninit::uninit();
        prepare(world, arena, waits, &fact, TerminationCause::ExitDeclared,
            &mut before_reservation).unwrap();
        let mm = world.roots[0];
        let token = world.authority.live_handles(fact.process).unwrap().reserve_source_handle(
            crate::capability::SourceProducerKey {
                boot_generation: active.generation().raw(),
                control: active.object(),
                control_epoch: active.control_epoch(),
                process: mm.process, lifecycle_epoch: mm.lifecycle_epoch.raw(), operation_id: 901,
            }).unwrap();
        let table = world.authority.handles(fact.process).unwrap();
        let reserved_snapshot = table.snapshot_id();
        assert_eq!(table.source_reservation_count(), 1);
        assert_eq!(revalidate(world, arena, waits, unsafe { before_reservation.assume_init_ref() }),
            Err(KernelStatus::StalePermit));
        assert_eq!(prepare(world, arena, waits, &fact, TerminationCause::ExitDeclared,
            &mut prepared), Err(KernelStatus::InvalidDescriptor));
        assert_live(world);
        let table = world.authority.handles(fact.process).unwrap();
        assert_eq!(table.snapshot_id(), reserved_snapshot);
        assert_eq!(table.source_reservation_count(), 1);
        // The token never entered begin_source or HS, so cancel its reservation
        // through the same original table; no physical allocation is bypassed.
        world.authority.live_handles(fact.process).unwrap().cancel_source_handle_reservation(token);
    }

    let mut providers = Vec::new();
    if matches!(case, DynamicD90Case::Providers
        | DynamicD90Case::AlreadyClosing | DynamicD90Case::Drift)
    {
        providers.push(genuine_dynamic_endpoint(world, fact, arena, waits));
    }
    if case == DynamicD90Case::Providers {
        providers.push(genuine_dynamic_endpoint(world, fact, arena, waits));
    }
    if case == DynamicD90Case::StickyIpc {
        // Abandon a real unpublished Endpoint after registering its original
        // provider obligation. Last-reference Close destroys the Endpoint, but
        // only an actual IPC receipt can settle the conservative Life obligation.
        let mut owner = EndpointAuthority::new(&mut *arena, &mut *waits);
        let endpoint = owner.create_unpublished(fact.process, 2).unwrap();
        world.authority.require_ipc_reclaim(fact.process).unwrap();
        let handle = world.authority.live_handles(fact.process).unwrap().issue(endpoint,
            transfer_grant(ENDPOINT_RECEIVE, owner.current_revocation(endpoint).unwrap())).unwrap();
        world.authority.live_handles(fact.process).unwrap().close(handle, &mut owner).unwrap();
        assert_eq!(owner.provider_endpoints(fact.process).unwrap().1, 0);
    }
    if matches!(case, DynamicD90Case::AlreadyClosing | DynamicD90Case::Drift)
    {
        let (endpoint, handle, _) = providers.pop().unwrap();
        if case == DynamicD90Case::Drift {
            prepare(world, arena, waits, &fact, TerminationCause::ExitDeclared,
                &mut prepared).unwrap();
        }
        let mut owner = EndpointAuthority::new(&mut *arena, &mut *waits);
        if case != DynamicD90Case::StickyIpc {
            assert!(owner.begin_provider_death(endpoint, fact.process).unwrap().as_slice().is_empty());
            drop(owner);
            if case == DynamicD90Case::AlreadyClosing {
                assert_eq!(prepare(world, arena, waits, &fact, TerminationCause::ExitDeclared,
                    &mut prepared), Err(KernelStatus::WrongState));
            } else {
                assert_eq!(revalidate(world, arena, waits, unsafe { prepared.assume_init_ref() }),
                    Err(KernelStatus::StalePermit));
            }
            assert_live(world);
            owner = EndpointAuthority::new(&mut *arena, &mut *waits);
            assert_eq!(owner.provider_closing_endpoints(fact.process).unwrap().1, 1);
            assert_eq!(owner.finish_provider_death(endpoint, fact.process).unwrap().count(), 0);
        }
        world.authority.publication.handles_mut(fact.process.slot as usize)
            .close(handle, &mut owner).unwrap();
        assert_eq!(owner.provider_endpoints(fact.process).unwrap().1, 0);
    }
    if case == DynamicD90Case::Drift {
        prepare(world, arena, waits, &fact, TerminationCause::ExitDeclared, &mut prepared).unwrap();
        let source = waits.create_source().unwrap();
        let WaitStart::Prepared(wait) = waits.prepare_wait(thread,
            &[WaitSpec { source, interests: 1, observed_sequence: 0, user_key: 9 }],
            Deadline::new(100, 3), Deadline::new(50, 3)).unwrap() else { panic!() };
        assert_eq!(revalidate(world, arena, waits, unsafe { prepared.assume_init_ref() }),
            Err(KernelStatus::StalePermit));
        assert_live(world);
        assert_eq!(waits.take_result(wait), Err(KernelStatus::WouldBlock));
        waits.cancel_wait(wait, CancelCause::Cancelled).unwrap();
        assert_eq!(waits.take_result(wait).unwrap().status, KernelStatus::Cancelled);
        waits.destroy_source(source).unwrap();
    }
    let waiter = if case == DynamicD90Case::Providers {
        let observer = world.roots[1].thread;
        waits.bind_thread(ThreadKey::new(observer.slot, observer.generation).unwrap()).unwrap();
        let specs: Vec<_> = providers.iter().map(|(_, _, source)| WaitSpec {
            source: *source, interests: crate::endpoint::ENDPOINT_REQUEST_AVAILABLE,
            observed_sequence: 0, user_key: 11,
        }).collect();
        let WaitStart::Prepared(wait) = waits.prepare_wait(
            ThreadKey::new(observer.slot, observer.generation).unwrap(), &specs,
            Deadline::new(100, 3), Deadline::new(50, 3)).unwrap() else { panic!() };
        assert_eq!(waits.commit_wait(wait, Deadline::new(51, 3)), Ok(WaitCommit::Waiting));
        Some(wait)
    } else { None };
    let usage = world.usage();
    let table = world.authority.handles(fact.process).unwrap().snapshot_id();
    prepare(world, arena, waits, &fact, terminal_cause, &mut prepared).unwrap();
    assert_live(world);
    assert_eq!(world.authority.handles(fact.process).unwrap().snapshot_id(), table);
    assert_eq!(world.usage(), usage);
    let plan = unsafe { prepared.assume_init_ref() };
    assert_eq!(plan.process(), fact.process);
    assert_eq!(plan.threads(), &[thread]);
    let expected = *plan.expected_fact_ref();
    let expected_wakes: Vec<_> = waiter.into_iter().collect();
    assert_eq!(plan.wait_preview().as_slice(), expected_wakes);
    revalidate(world, arena, waits, plan).unwrap();
    assert_live(world);
    {
        let mut endpoints = EndpointAuthority::new(&mut *arena, &mut *waits);
        unsafe { world.authority.commit_prevalidated_ordinary_dynamic_d90_in_place(
            &mut endpoints, &mut world.fault, prepared.as_mut_ptr()); }
        assert_eq!(endpoints.provider_endpoints(fact.process).unwrap().1, 0);
        assert_eq!(endpoints.provider_closing_endpoints(fact.process).unwrap().1, providers.len());
    }
    assert_eq!(world.authority.termination_fact(fact.process), Ok(expected));
    assert_eq!(world.authority.thread_lifecycle(fact.thread), Ok(ThreadLifecycle::Frozen));
    assert_eq!(world.authority.address_space_phase(address_space), Ok(AddressSpacePhase::Frozen));
    assert_eq!(world.fault.address_space_fault_phase(fact.address_space),
        Ok(AddressSpaceFaultPhase::Frozen));
    for (endpoint, _, source) in &providers {
        assert_eq!(EndpointAuthority::new(&mut *arena, &mut *waits).endpoint_epoch(*endpoint), Ok(2));
        assert_eq!(waits.source_snapshot(*source), Err(KernelStatus::StaleHandle));
    }
    if let Some(wait) = waiter {
        assert_eq!(waits.take_result(wait).unwrap().status, KernelStatus::ProviderDead);
        assert_eq!(waits.take_result(wait), Err(KernelStatus::StaleHandle));
        assert_eq!(world.authority.process_lifecycle(world.roots[1].process), Ok(ProcessLifecycle::Live));
    }
    if matches!(case, DynamicD90Case::StickyIpc | DynamicD90Case::AlreadyClosing
        | DynamicD90Case::Drift | DynamicD90Case::Providers)
    {
        assert_eq!(world.authority.reclaim_requires_ipc(fact.process, exit), Ok(true));
        assert_eq!(world.authority.exit_record_ipc_reclaim_complete(fact.process, exit), Ok(false),
            "Closing/empty endpoints cannot manufacture the original IPC completion receipt");
    }
    // An already frozen child cannot mint or revalidate a second live transaction.
    assert_eq!(revalidate(world, arena, waits, unsafe { prepared.assume_init_ref() }),
        Err(KernelStatus::InvalidHandle));
    assert_eq!(prepare(world, arena, waits, &fact, terminal_cause,
        &mut MaybeUninit::uninit()), Err(KernelStatus::InvalidHandle));
    assert_eq!(world.authority.termination_fact(fact.process), Ok(expected));
    exit
}

#[test]
fn genuine_target_capability_replays_after_published_closure_and_mc_retirement() {
    genuine_lease_pair_publication_with_target_capability(
        TransferTargetPath::TypedPermitReceive,
        true,
    );
}

#[test]
fn genuine_target_capability_replays_after_start_failed_closure_and_process_reuse() {
    genuine_lease_pair_publication_with_target_capability(
        TransferTargetPath::TypedPermitCommitDeadline,
        true,
    );
}

fn genuine_lease_pair_publication(target_path: TransferTargetPath) {
    genuine_lease_pair_publication_with_target_capability(target_path, false);
}

fn assert_genuine_target_capability(
    world: &mut World,
    provider: ObjectRef,
    raw: RawHandle,
    process: ObjectRef,
    observation: (RawHandle, LifecycleEpoch),
) {
    let before = world.authority.handles(provider).unwrap().snapshot_id();
    assert_eq!(
        world
            .authority
            .acquire_ordinary_target_process(provider, raw),
        Ok(observation)
    );
    assert_eq!(
        world.authority.handles(provider).unwrap().snapshot_id(),
        before
    );
    let capability = world
        .authority
        .handles(provider)
        .unwrap()
        .resolve(
            observation.0,
            HandleType::Process,
            Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_COORDINATE_RECLAIM),
        )
        .unwrap();
    assert_eq!(capability.object, process);
    assert_eq!(
        capability.grant,
        crate::capability::process_reclaim_coordinator_grant()
    );
}

fn finish_genuine_target_capability(
    world: &mut World,
    provider: ObjectRef,
    raw: RawHandle,
    permit: ObjectRef,
    process: ObjectRef,
    observation: (RawHandle, LifecycleEpoch),
    waits: &mut WaitCore<32, 10, 8>,
    source: Option<crate::wait::WaitSourceId>,
    endpoints: &mut EndpointArena<5, 2>,
    objects: &mut crate::objects::ObjectAuthority<4, 480>,
) {
    assert_genuine_target_capability(world, provider, raw, process, observation);
    let completion = world.authority.completion_record(process).unwrap();
    crate::completion_record::assert_observation(&completion);
    let close = world
        .authority
        .preflight_ordinary_start_permit_owned_close(provider, raw, KernelStatus::Cancelled)
        .unwrap();
    let mut routed = crate::endpoint::NamespaceObjectRouter::new(endpoints, objects);
    let failed = world
        .authority
        .commit_ordinary_start_permit_owned_close_with_terminal(close, &mut routed, |life, actual, _| {
            assert_eq!(actual, permit);
            if let Some(source) = source {
                genuine_terminal_and_destroy_permit_wait(life, permit, source, waits, None);
            }
        });
    if let Some(failure) = failed {
        assert_eq!(
            failure.termination(),
            completion.termination,
            "Aborted Close may repeat only its original terminal observation"
        );
    } else {
        assert_ne!(completion.termination.cause, TerminationCause::StartFailed);
    }
    assert_eq!(
        world.authority.completion_record(process),
        Ok(completion),
        "observation Close cannot mint a second completion or change the reused Process"
    );
    assert!(
        world
            .authority
            .ordinary_target_process_observation(permit)
            .is_err(),
        "the original witness ends at actual permit recycling"
    );
    let table = world
        .authority
        .publication
        .handles_mut(provider.slot as usize);
    assert_eq!(
        table
            .resolve(
                observation.0,
                HandleType::Process,
                Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_COORDINATE_RECLAIM)
            )
            .unwrap()
            .object,
        process,
        "the exact target capability outlives its closed/recycled permit"
    );
    table
        .close_process_reclaim_coordinator(observation.0)
        .unwrap();
    assert_eq!(
        table.close_process_reclaim_coordinator(observation.0),
        Err(KernelStatus::StaleHandle)
    );
}

fn genuine_lease_pair_publication_with_target_capability(target_path: TransferTargetPath,
    coordinate: bool)
{
    genuine_lease_pair_publication_for_subject(target_path, coordinate, false);
}

#[test]
fn genuine_user_la_ordinary_move_prepare_commit_retains_exact_user_context() {
    genuine_lease_pair_publication_for_subject(TransferTargetPath::TypedPermitCommitReplay, false, true);
}

fn genuine_lease_pair_publication_for_subject(target_path: TransferTargetPath,
    coordinate: bool, user: bool)
{
    use crate::objects::{ObjectAuthority, SealedCacheAction as CacheAction};
    use shared::memory_service::{MmOrdinaryPreparedMetadata, MmOrdinaryState};
    use shared::kernel_abi::MemoryControlAddressSpaceIdentity;
    use shared::startup_abi::{StartupDataView, STARTUP_ABI_REVISION, STARTUP_ARG_RECORD_BYTES,
        STARTUP_DATA_FLAG_NO_ENVIRONMENT, STARTUP_DATA_HEADER_BYTES, STARTUP_DATA_MAGIC};
    // The paired route stages ProcessSelf and Namespace. Preserve the original single-slot
    // scope for the revoked-admission case, which returns before Namespace birth.
    let staged_ceiling = match target_path { TransferTargetPath::TypedPermitAdmissionRevoked => 1,
        TransferTargetPath::TypedPermitReceive => 3, _ => 2 };
    let (mut world, mut control, active, child) = fixture_from_world(
        std::boxed::Box::new(World::new(2, 2, staged_ceiling.max(2), 2)), staged_ceiling,
    );
    let assembler = world.owner();
    let child = if user {
        world.authority.close_local_system_launch_authority(assembler, child).unwrap();
        let workspace = world.authority.start_fact(assembler).unwrap().context.workspace;
        world.authority.import_user_launch_authority(assembler, UserId::new(17).unwrap(), workspace,
            AbsoluteDeadline::new(90, 3), Deadline::new(50, 3)).unwrap()
    } else { child };
    let key = if user {
        let metadata = Some((AssemblyRevision::new(201).unwrap(), PackageInstanceId::new(301).unwrap()));
        let key = control.validate_retained_ordinary_creator(&world.authority, active, assembler,
            child, LaunchOperationId::new(501).unwrap(), metadata, Deadline::new(50, 3)).unwrap();
        assert_eq!(control.validate_retained_ordinary_creator(&world.authority, active, assembler,
            child, LaunchOperationId::new(501).unwrap(), metadata, Deadline::new(50, 3)), Ok(key));
        assert_eq!(control.validate_retained_ordinary_creator(&world.authority, active, assembler,
            child, LaunchOperationId::new(501).unwrap(), Some((AssemblyRevision::new(202).unwrap(),
                PackageInstanceId::new(301).unwrap())), Deadline::new(50, 3)), Err(KernelStatus::OperationDenied));
        key
    } else { retained_validate(&world, &mut control, active, child, 501) };
    let pool = world.authority.address_space_free_pool_pages();
    let leaf_capacity = world.authority.vm.free_leaf_attachments();
    let table = world.authority.handles(active.start().process).unwrap().snapshot_id();
    let space = retained_begin(&mut world, &mut control, active, child, 501, key).address_space.unwrap();
    let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
    let state = Rc::new(RefCell::new(State::new()));
    let mut private_gateway = BootResidentGatewayAdapter::<_, 1>::for_test(
        Transport(state.clone()), active.generation(), 9);
    private_gateway.hivebase_workspace = Some(workspace);
    let (mut output_gateway, physical) = crate::objects::source_death_fixture_gateway(active.generation(), workspace);
    physical.borrow_mut().unique_operation_backing = true;
    let mut objects = ObjectAuthority::<4, 480>::new();
    // Canonical order is entry, StartupData, image, zero, stack. Stack's low
    // guard is the first page of the exact window used by the seal below.
    let bases = [0x7100_0000, 0x7200_0000, 0x7300_0000,
        0x7400_0000, 0x7000_1000];
    let mut ids = [None; 5];
    let mut creations = [None; 5];
    let mut resolved = [None; 5];
    let mut private_requests = [None; 5];
    let mut private_bodies = [None; 5];
    let mut startup = [0u8; 4096];
    startup[..8].copy_from_slice(&STARTUP_DATA_MAGIC);
    startup[8..10].copy_from_slice(&STARTUP_ABI_REVISION.to_le_bytes());
    startup[10..12].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u16).to_le_bytes());
    startup[12..16].copy_from_slice(&STARTUP_DATA_FLAG_NO_ENVIRONMENT.to_le_bytes());
    startup[16..20].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u32).to_le_bytes());
    startup[24..26].copy_from_slice(&(STARTUP_ARG_RECORD_BYTES as u16).to_le_bytes());
    startup[28..32].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u32).to_le_bytes());
    startup[32..36].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u32).to_le_bytes());
    startup[40..56].fill(0xc3);
    assert!(StartupDataView::parse(&startup[..STARTUP_DATA_HEADER_BYTES]).is_ok());
    for slot in [4, 3, 2, 1, 0] {
        if slot < 2 {
            let bytes = if slot == 1 { startup } else { [0x13; 4096] };
            let spec = crate::memory_control::ordinary_output::OrdinaryOutputSpec {
                canonical_slot: slot, execute: slot == 0, ..retained_output_page_spec(&bytes)
            };
            let id = control.prepare_retained_ordinary_output(&world.authority, &mut objects, active, key,
                assembler, child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3), workspace, spec).unwrap();
            let creation = objects.ordinary_output_creation(id).unwrap();
            objects.drive_ordinary_output(id, creation.owner, CacheAction::Provision,
                &mut world.resident, &mut output_gateway).unwrap();
            control.settle_ordinary_output_prepare_barrier(&objects, id).unwrap();
            objects.drive_ordinary_output(id, creation.owner, CacheAction::Write { page_index: 0, bytes: &bytes },
                &mut world.resident, &mut output_gateway).unwrap();
            objects.drive_ordinary_output(id, creation.owner, CacheAction::Seal,
                &mut world.resident, &mut output_gateway).unwrap();
            resolved[slot] = Some(world.resident.cache_backing(creation.residency, 0).unwrap().0);
            ids[slot] = Some(id);
            creations[slot] = Some(creation);
        } else {
            let kind = match slot {
                2 => OrdinaryPrivateKind::PrivateImage,
                3 => OrdinaryPrivateKind::ZeroedPrivate,
                4 => OrdinaryPrivateKind::Stack { guard_low_pages: 1, guard_high_pages: 1 },
                _ => unreachable!(),
            };
            let spec = OrdinaryPrivateSpec { canonical_slot: slot, base: bases[slot], pages: 1, kind,
                security_class: shared::memory_security::MemorySecurityClass::Ordinary };
            control.prepare_retained_ordinary_private(&world.authority, active, key,
                Deadline::new(50, 3), workspace, spec).unwrap();
            for _ in 0..4 {
                control.drive_retained_ordinary_private_transaction(&world.authority, &mut private_gateway,
                    active, key, slot, Deadline::new(50, 3)).unwrap();
            }
            control.materialize_retained_ordinary_private_page(&world.authority, &mut world.resident,
                &mut private_gateway, active, key, slot, Deadline::new(50, 3)).unwrap();
            let original = control.ordinary_private_test_state(active, key, slot).unwrap();
            let page = original.4.unwrap();
            let backing = original.5.unwrap();
            if slot == 3 {
                assert_eq!(control.snapshot_ordinary_private_page_for_test(&world.authority, active, key, slot,
                    Deadline::new(50, 3), &[0xff; 4096]), Err(KernelStatus::OperationDenied));
                control.prepare_retained_ordinary_zero_page(&world.authority, active, key, slot, Deadline::new(50, 3)).unwrap();
                assert!(control.ordinary_private_test_intent().unwrap().1.iter().all(|byte| *byte == 0));
            } else {
                let bytes = [0x90 + slot as u8; 137];
                control.snapshot_ordinary_private_page_for_test(&world.authority, active, key, slot,
                    Deadline::new(50, 3), &bytes).unwrap();
            }
            let initialized_bytes = *control.ordinary_private_test_intent().unwrap().1;
            private_bodies[slot] = Some(initialized_bytes);
            for _ in 0..2 {
                control.drive_retained_ordinary_private_init(&world.authority, &mut world.resident,
                    &mut private_gateway, active, key, slot, Deadline::new(50, 3)).unwrap();
            }
            assert_eq!(world.resident.source(page), Some(ResidentPageSource::OwnedInitialized));
            assert_eq!(world.resident.ordinary_private_backing_for_test(page),
                Some((backing.guest_physical_address, backing.lease_epoch)));
            assert_eq!(state.borrow().page(original.1.operation_id, 0).bytes, initialized_bytes);
            resolved[slot] = Some(vm::ResolvedResidentPage::new(page, backing.guest_physical_address).unwrap());
            private_requests[slot] = Some((original.0, original.1));
        }
    }
    let resolved = resolved.map(Option::unwrap);
    for (index, page) in resolved.iter().enumerate() {
        assert!(resolved[..index].iter().all(|other| other.resident_id() != page.resident_id()
            && other.gpa_for_authority() != page.gpa_for_authority()));
    }
    let (_, pager) = ordinary_stack_inputs(&world, &mut control, active, key);
    let placements = [(0, bases[0]), (1, bases[1]), (2, bases[2]), (3, bases[3]), (4, bases[4])];
    control.prepare_retained_ordinary_initial_layout(&mut world.authority, &mut world.fault,
        &objects, active, key, &placements, pager, Deadline::new(50, 3)).unwrap();
    let mut records = [None; MAX_LAYOUT_MAPPINGS];
    let AddressSpaceSlot::Building { initial_reservations, root, .. } =
        &world.authority.address_spaces[space.slot as usize] else { panic!() };
    let root = *root;
    for slot in 0..5 {
        let InitialMappingReservation::RetainedPrepared { record, .. } = initial_reservations[slot]
            else { panic!() };
        records[slot] = Some(record);
    }
    let seal = InitialLayoutSeal {
        generation: 9, launch_operation: LaunchOperationId::new(501).unwrap(),
        assembly_revision: AssemblyRevision::new(201).unwrap(),
        mapping_set_digest: testutil::layout_mapping_digest(&records),
        pager: InitialPagerMode::ServicePager(pager), startup_abi_revision: STARTUP_ABI_REVISION,
        startup_mapping: Some(records[1].unwrap().id), startup_data_offset: 0,
        startup_data_bytes: STARTUP_DATA_HEADER_BYTES as u32, env_mapping: None, boot_import_window: None,
        layout_window_start: bases[4] - vm::PAGE_SIZE, layout_window_end: 0x7500_0000,
        layout_generation: records[0].unwrap().generation, entropy_quality: 0,
        ordinary_bulk_windows: [None; shared::memory_control_ordinary::MAX_ORDINARY_INITIAL_BULK_WINDOWS],
    };
    for slot in 0..5 {
        control.prepare_retained_ordinary_initial_layout_page(&mut world.authority, &world.fault,
            &mut world.resident, &objects, active, key, slot, 0, Deadline::new(50, 3)).unwrap();
        assert_eq!(world.authority.vm.query_perms(root, bases[slot]), Ok(None));
    }
    let object = control.seal_retained_ordinary_initial_layout(&mut world.authority, &world.fault,
        &mut world.resident, &objects, active, key, seal, Deadline::new(50, 3)).unwrap();
    assert_eq!(control.with_retained_ordinary_creator(object, |_, _, _| Ok(())),
        Err(KernelStatus::WrongState), "MM custody cannot acquire the mechanical AS owner lane");
    assert_eq!(control.retire_closed_ordinary_address_space(object), Err(KernelStatus::WouldBlock));
    assert!(control.next_ordinary_address_space_cleanup().is_none());
    let metadata = MmOrdinaryPreparedMetadata {
        creator_key: key,
        address_space: MemoryControlAddressSpaceIdentity::new(space.slot, space.generation).unwrap(),
        seal_generation: seal.generation, layout_generation: seal.layout_generation,
        start_words: [301, 501, 201,
            u64::from(KERNEL_ABI_REVISION) | ((ExecutionClass::NativeRv64Integer as u64) << 32),
            records[0].unwrap().id.raw(), 0, records[4].unwrap().id.raw(), 4096 - 16, 0, 0, 0],
    };
    metadata.validate().unwrap();
    let provider = active.start().process;
    let identities = RealActorSnapshots([
        world.authority.sealed_caller(assembler).unwrap(),
        world.authority.sealed_caller(provider).unwrap(),
    ]);
    let metadata_object = objects.mint_buffer(&metadata.encode().unwrap()).unwrap();
    let as_grant = transfer_grant(Rights::NONE, control.ordinary_address_space_revocation(object).unwrap());
    let metadata_grant = transfer_grant(BUFFER_READ, objects.current_revocation(metadata_object).unwrap());
    let (as_handle, metadata_handle, expected_as, expected_metadata) = {
        let table = world.authority.publication.handles_mut(provider.slot as usize);
        let as_handle = table.issue(object, as_grant).unwrap();
        let metadata_handle = table.issue(metadata_object, metadata_grant).unwrap();
        (as_handle, metadata_handle, *table.resolve(as_handle, HandleType::AddressSpace, Rights::NONE).unwrap(),
            *table.resolve(metadata_handle, HandleType::Buffer, BUFFER_READ).unwrap())
    };
    let mut endpoints = EndpointArena::<2, 2>::new();
    let mut waits = WaitCore::<32, 10, 8>::new();
    let mut invocations = InvocationArena::<6>::with_audit_capacity_for_test(64, &mut waits);
    let mut replies = ReplyArena::<4>::new();
    let (caller_endpoint, provider_endpoint) = {
        let mut endpoint_owner = EndpointAuthority::new(&mut endpoints, &mut waits);
        let endpoint = endpoint_owner.create_unpublished(provider, 2).unwrap();
        let revocation = endpoint_owner.current_revocation(endpoint).unwrap();
        endpoint_owner.publish_fixture(endpoint, provider, EndpointPublication {
            package_instance_id: [active.start().context.package_instance.raw(), 0],
            workspace_id: [active.start().context.workspace.workspace.raw(), 0],
            interface_id: [5, 6], interface_revision: 3, operation_set_id: 7, invocation_policy_id: 8,
        }).unwrap();
        let (caller, mm) = world.authority.publication.handle_pair_mut(assembler.slot as usize, provider.slot as usize);
        let provider_endpoint = mm.issue(endpoint, transfer_grant(ENDPOINT_RECEIVE, revocation)).unwrap();
        endpoint_owner.retain(endpoint).unwrap();
        let caller_endpoint = caller.issue(endpoint, transfer_grant(ENDPOINT_INVOKE, revocation)).unwrap();
        (caller_endpoint, provider_endpoint)
    };
    let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
    let mut router = LeaseReplyObjects { control: &mut control, objects: &mut objects,
        address_space: object, transfer: None, published: None, released: false };
    let mut observer = None;
    let (invocation, reply) = {
        // These are the actual World actor tables, never a copied or shadow table.
        let (caller, mm) = world.authority.publication.handle_pair_mut(assembler.slot as usize, provider.slot as usize);
        let started = ipc.invoke_start(caller, mm, &mut router, &OwnerTransferPolicy, &identities,
            InvokeStartRequest {
                caller: assembler, endpoint: caller_endpoint,
                request: InvocationRequest { expected_interface_revision: 3, operation: OperationId(42),
                    inline_count: 1, inline: [0xcafe, 0], descriptor_word_count: 0,
                    descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize], attachment_count: 0 },
                descriptor: RawHandle::INVALID, deadline: Deadline::new(80, 3),
                invocation_revocation: RevocationStamp::new(30, 70),
            }, Deadline::new(50, 3)).unwrap();
        let invocation = caller.resolve(started.invocation, HandleType::Invocation, Rights::NONE).unwrap().object;
        if target_path != TransferTargetPath::Unbound { observer = Some(started.invocation); }
        else { ipc.close_invocation_handle(caller, &mut router, started.invocation).unwrap(); }
        caller.close(caller_endpoint, &mut ipc.object_router(&mut router)).unwrap();
        assert!(!router.released);
        assert!(router.published.is_none());
        let ReceiveResult::Delivered { reply, .. } = ipc.receive(mm, &mut router, provider_endpoint,
            provider, Deadline::new(50, 3), RevocationStamp::new(40, 70)).unwrap()
            else { panic!("the original Reply must retain the invocation after observer Close") };
        mm.close(provider_endpoint, &mut ipc.object_router(&mut router)).unwrap();
        (invocation, reply)
    };
    let transfer = router.control.preflight_ordinary_address_space_transfer(&world.authority, active,
        key, world.authority.start_fact(assembler).unwrap(), invocation, metadata, Deadline::new(50, 3)).unwrap();
    router.transfer = Some(transfer);
    let descriptor_object = router.objects.mint_buffer(&transfer_descriptor(as_handle, metadata_handle,
        expected_metadata)).unwrap();
    let descriptor_grant = transfer_grant(BUFFER_READ, router.objects.current_revocation(descriptor_object).unwrap());
    let descriptor = world.authority.publication.handles_mut(provider.slot as usize)
        .issue(descriptor_object, descriptor_grant).unwrap();
    let (caller, mm) = world.authority.publication.handle_pair_mut(assembler.slot as usize, provider.slot as usize);
    let mut attempt = ipc.prepare_reply_attempt(mm, caller, &mut router, reply, ReplyRequest {
        provider, now: Deadline::new(50, 3), provider_status: 0,
        inline: [key, MmOrdinaryState::Prepared as u64], descriptor, attachment_count: 2,
    }).unwrap();
    crate::capability::preflight_exact_result_move_pair(mm, caller, invocation,
        [(as_handle, expected_as), (metadata_handle, expected_metadata)]).unwrap();
    ipc.revalidate_reply_attempt(mm, caller, &attempt).unwrap();
    ipc.commit_reply_preterminal(mm, caller, &mut router, &mut attempt);
    assert_eq!(router.published, Some(invocation));
    assert!(!router.released);
    assert!(!router.control.ordinary_address_space_owner(object).unwrap().unwrap().1.is_closing());
    let committed = ipc.commit_reply_terminal(mm, caller, &mut router, attempt);
    assert_eq!(committed.invocation_status, KernelStatus::Success);
    let delivered_as = if target_path != TransferTargetPath::Unbound {
        assert!(!router.released);
        let result = ipc.take_result(caller, &mut router, observer.unwrap(), Deadline::new(50, 3)).unwrap();
        assert_eq!(result.delivery_status, KernelStatus::Success);
        assert_eq!(result.attachment_count, 2);
        assert_eq!(caller.resolve(result.attachments[0], HandleType::AddressSpace, Rights::NONE).unwrap().object, object);
        caller.close(result.attachments[1], &mut router).unwrap();
        ipc.close_invocation_handle(caller, &mut router, observer.unwrap()).unwrap();
        Some(result.attachments[0])
    } else {
        assert!(router.released, "last observer was closed before Reply, so terminal releases the published original AS");
        assert!(router.control.ordinary_address_space_owner(object).unwrap().unwrap().1.is_closing());
        None
    };
    assert_eq!(mm.resolve(as_handle, HandleType::AddressSpace, Rights::NONE), Err(KernelStatus::StaleHandle));
    mm.close(descriptor, &mut router).unwrap();
    drop(router);
    drop(ipc);
    assert!(control.ordinary_address_space_owner(object).unwrap().unwrap().1.is_address_space_owned());
    if let Some(delivered_as) = delivered_as {
        // Use the actual NarrowSystem child and original MM Reply Move custody at the
        // production call-preflight joint, before the existing StartPrepare effects.
        let (_, lease) = control.ordinary_address_space_owner(object).unwrap().unwrap();
        let snapshot = world.authority.handles(assembler).unwrap().snapshot_id();
        assert_eq!(world.authority.preflight_ordinary_start_prepare_call(
            lease, active, active.start().process, child, &metadata.start_words,
            Deadline::new(50, 3)), Err(KernelStatus::OperationDenied));
        let mut wrong_launch = metadata.start_words;
        wrong_launch[1] += 1;
        assert_eq!(world.authority.preflight_ordinary_start_prepare_call(
            lease, active, assembler, child, &wrong_launch, Deadline::new(50, 3)),
            Err(KernelStatus::StalePermit));
        assert_eq!(world.authority.preflight_ordinary_start_prepare_call(
            lease, active, assembler, child, &metadata.start_words, Deadline::new(50, 3)),
            Ok(()));
        assert_eq!(world.authority.handles(assembler).unwrap().snapshot_id(), snapshot);
        let prepared = world.authority.start_prepare_ordinary_creator(assembler, child,
            &metadata.start_words, delivered_as, Deadline::new(50, 3)).unwrap();
        let permit = world.authority.handles(assembler).unwrap()
            .resolve(prepared.permit, HandleType::StartPermit, Rights::NONE).unwrap().object;
        let authority = world.authority.handles(assembler).unwrap()
            .resolve(child, HandleType::LaunchAuthority, Rights::NONE).unwrap().object;
        let process = world.authority.handles(assembler).unwrap()
            .resolve(prepared.process, HandleType::Process, Rights::NONE).unwrap().object;
        if matches!(target_path, TransferTargetPath::TypedPermitCommitReplay
            | TransferTargetPath::TypedPermitCommitDeadline) {
            let snapshot = world.authority.handles(assembler).unwrap().snapshot_id();
            let child_usage = world.authority.authority_usage(authority).unwrap();
            let parent_usage = world.usage();
            assert_eq!(world.authority.close_local_system_launch_authority(assembler, child),
                Err(KernelStatus::OperationDenied), "the real Prepared permit still pins its LA");
            assert_eq!(world.authority.handles(assembler).unwrap().snapshot_id(), snapshot);
            assert_eq!(world.authority.authority_usage(authority), Ok(child_usage));
            assert_eq!(world.usage(), parent_usage);
            assert!(control.ordinary_address_space_owner(object).unwrap().unwrap().1.is_address_space_owned());
        }
        let permit_wait_source = if target_path.typed_cancel()
            || matches!(target_path, TransferTargetPath::TypedPermitCommitDeadline
                | TransferTargetPath::TypedPermitCommitReplay | TransferTargetPath::TypedPermitDeadlineReceive
                | TransferTargetPath::TypedPermitProviderDead)
        {
            let source = waits.create_source().unwrap();
            let wakes = waits.publish_readiness(source,
                shared::kernel_abi::START_PERMIT_READY_COMMIT_ELIGIBLE).unwrap();
            assert!(wakes.as_slice().is_empty());
            assert_eq!(waits.source_snapshot(source),
                Ok((1, shared::kernel_abi::START_PERMIT_READY_COMMIT_ELIGIBLE)));
            world.authority.bind_ordinary_start_permit_wait_source(permit, source, &waits).unwrap();
            assert_eq!(world.authority.resolve_ordinary_start_permit_wait_source(permit,
                shared::kernel_abi::START_PERMIT_READY_MASK), Ok(source));
            Some(source)
        } else { None };
        // This exercises the typed IPC mechanism using MM's actual actor/table as
        // provider. It does not authenticate the machine's production PM profile.
        let (received_permit, mut ordinary_pm_endpoints, target_observation, mut ordinary_publication) = if target_path.typed_permit()
        {
            genuine_ordinary_permit_ipc(&mut world, &mut objects, assembler, provider,
                prepared.permit, permit, target_path, coordinate, &mut waits, permit_wait_source)
        } else { (None, EndpointArena::<5, 2>::new(), None, None) };
        if target_path == TransferTargetPath::TypedPermitAdmissionRevoked {
            let (_, lease) = control.ordinary_address_space_owner(object).unwrap().unwrap();
            assert!(lease.is_address_space_owned() && !lease.is_closing());
            let snapshot = world.authority.handles(assembler).unwrap().snapshot_id();
            assert_eq!(world.authority.preflight_ordinary_start_prepare_call(
                lease, active, assembler, child, &metadata.start_words, Deadline::new(50, 3)),
                Err(KernelStatus::StaleHandle));
            assert_eq!(world.authority.handles(assembler).unwrap().snapshot_id(), snapshot);
            return;
        }
        // This is the original typed IPC/owner mechanism. The World provider is MM's
        // real actor; this does not authenticate the machine's production PM role.
        let commit_owner = if received_permit.is_some() { provider } else { assembler };
        // Older direct-core paths split Rust borrows by moving their actual table.
        // The owned StartCommit paths keep the original table in publication for
        // every preflight/commit; no replacement or second table supplies custody.
        let owned_attempt = matches!(target_path, TransferTargetPath::TypedPermitCommitDeadline
            | TransferTargetPath::TypedPermitCommitReplay | TransferTargetPath::TypedPermitReceive);
        let mut source = if owned_attempt { None } else {
            Some(core::mem::replace(world.authority.publication.handles_mut(commit_owner.slot as usize),
                HandleTable::new()))
        };
        if owned_attempt {
            assert_eq!(world.authority.handles(provider).unwrap().resolve(received_permit.unwrap(),
                HandleType::StartPermit, Rights::NONE).unwrap().object, permit,
                "owned attempts retain the original Occupied observation in publication");
        }
        let pending_commit_failure = if target_path == TransferTargetPath::TypedPermitCommitDeadline {
            // This is the lifecycle effect classifier below the production wrapper.
            // Its outer attempt deadline sample is still valid when the original LA
            // has expired; production must independently authenticate that sample.
            let attempt_deadline = Deadline::new(150, 3);
            let now = Deadline::new(101, 3);
            assert_eq!(attempt_deadline.clock_epoch, now.clock_epoch);
            assert!(now.ticks < attempt_deadline.ticks);
            let failure = match {
                let mut routed = crate::endpoint::NamespaceObjectRouter::new(&mut ordinary_pm_endpoints, &mut objects);
                world.authority.preflight_ordinary_owned_start_commit(
                    provider, received_permit.unwrap(), &mut routed, now)
            }.unwrap() {
                OrdinaryStartCommitAttempt::FailurePending(failure) => failure,
                OrdinaryStartCommitAttempt::Commit(_) => panic!("expired original LA cannot publish StartCommit"),
            };
            assert_eq!(failure.permit(), permit);
            assert_eq!(failure.process(), process);
            assert_eq!(failure.launch(), LaunchOperationId::new(501).unwrap());
            assert_eq!(failure.authority(), authority);
            assert_eq!(failure.status(), KernelStatus::DeadlineExceeded);
            assert_eq!(failure.exit().raw(), failure.lifecycle_epoch().raw());
            assert!(matches!(world.authority.processes[process.slot as usize],
                ProcessSlot::StartFailed { lifecycle_epoch, .. }
                    if lifecycle_epoch == failure.lifecycle_epoch()));
            assert!(matches!(world.authority.permits[permit.slot as usize],
                PermitSlot::Aborted { observation_open: true, target_finalized: false, .. }));
            assert!(world.authority.termination_fact(process).is_err(),
                "FailurePending alone cannot invent the D90 TerminationFact");
            assert_eq!(world.authority.handles(provider).unwrap().resolve(received_permit.unwrap(),
                HandleType::StartPermit, Rights::NONE).unwrap().object, permit,
                "terminal failure retains the same actual observation until typed Owned Close");
            let stale_attempt = {
                let mut routed = crate::endpoint::NamespaceObjectRouter::new(&mut ordinary_pm_endpoints, &mut objects);
                world.authority.preflight_ordinary_owned_start_commit(
                    provider, received_permit.unwrap(), &mut routed, now)
            };
            assert!(matches!(stale_attempt, Err(KernelStatus::StalePermit)),
                "a historical Aborted slot cannot be classified as a new attempt failure");
            Some(failure)
        } else { None };
        if matches!(target_path, TransferTargetPath::StartFailed | TransferTargetPath::StartFailedOwnerProof)
            || target_path.typed_failure() {
            let failure_status = if target_path == TransferTargetPath::TypedPermitProviderDead {
                KernelStatus::ProviderDead
            } else if target_path.typed_cancel()
                || target_path == TransferTargetPath::TypedPermitPreparedOwnedClose {
                KernelStatus::Cancelled
            } else { KernelStatus::DeadlineExceeded };
            // LA authorization expires at tick 100. The exact original permit is
            // found at tick 101, so the lifecycle's real preflight must terminally
            // abort and retain the StartFailed process/permit facts.
            if matches!(target_path, TransferTargetPath::StartFailed | TransferTargetPath::StartFailedOwnerProof) {
                assert!(matches!(world.authority.start_commit_preflight(source.as_mut().unwrap(), permit,
                    &mut objects, Deadline::new(101, 3)), Err(KernelStatus::DeadlineExceeded)));
            }
            if let Some(source) = source.take() {
                *world.authority.publication.handles_mut(commit_owner.slot as usize) = source;
            }
            if let Some(pending) = pending_commit_failure {
                if coordinate {
                    let terminal = world.authority.preflight_ordinary_start_permit_wait_terminal(permit, &waits).unwrap();
                    let failure = world.authority.commit_ordinary_start_failed_attempt(pending);
                    let mut wakes = crate::wait::WakeBatch::<32>::new();
                    world.authority.commit_ordinary_start_permit_wait_terminal(&mut waits, terminal, &mut wakes);
                    assert!(wakes.as_slice().is_empty());
                    assert_eq!(world.authority.termination_fact(process), Ok(failure.termination()));
                    assert_genuine_target_capability(&mut world, provider, received_permit.unwrap(),
                        process, target_observation.unwrap());
                } else {
                    let raw = received_permit.unwrap();
                    let close_usage = world.usage();
                    let close = world.authority.preflight_ordinary_start_permit_owned_close(
                        provider, raw, pending.status()).unwrap();
                    world.authority.revalidate_ordinary_start_permit_owned_close(&close).unwrap();
                    let failure = {
                        let mut routed = crate::endpoint::NamespaceObjectRouter::new(&mut ordinary_pm_endpoints, &mut objects);
                        world.authority.commit_ordinary_start_permit_owned_close_with_terminal(close, &mut routed,
                        |life, actual_permit, _| {
                            assert_eq!(actual_permit, permit);
                            genuine_terminal_and_destroy_permit_wait(life, permit,
                                permit_wait_source.unwrap(), &mut waits, None);
                        }).unwrap()
                    };
                    assert_eq!(failure.permit(), pending.permit());
                    assert_eq!(failure.process(), pending.process());
                    assert_eq!(failure.lifecycle_epoch(), pending.lifecycle_epoch());
                    assert_eq!(failure.exit(), pending.exit());
                    assert_eq!(world.authority.termination_fact(process), Ok(failure.termination()));
                    assert_eq!(world.usage(), close_usage,
                        "terminal readiness/destruction and observation Close do not refund the unfinished target");
                    assert_eq!(world.authority.handles(provider).unwrap().resolve(raw,
                        HandleType::StartPermit, Rights::NONE), Err(KernelStatus::StaleHandle));
                    assert_eq!(waits.source_snapshot(permit_wait_source.unwrap()), Err(KernelStatus::StaleHandle));
                    assert!(world.authority.resolve_ordinary_start_permit_wait_source(permit,
                        shared::kernel_abi::START_PERMIT_READY_MASK).is_err());
                    let usage = world.usage();
                    assert!(matches!(world.authority.preflight_ordinary_start_permit_owned_close(
                        provider, raw, pending.status()), Err(KernelStatus::StaleHandle)));
                    assert_eq!(world.usage(), usage);
                }
            }

            let (epoch, address_space) = match world.authority.processes[process.slot as usize] {
                ProcessSlot::StartFailed { generation, lifecycle_epoch, address_space, .. } => {
                    assert_eq!(generation, process.generation);
                    (lifecycle_epoch, address_space.expect("Prepared Start retained its exact AS"))
                }
                ProcessSlot::ExitPending { exit, .. } if target_path.typed_failure() => {
                    (exit.termination.lifecycle_epoch,
                        exit.termination.address_space.expect("typed Cancel retains the exact target AS"))
                }
                _ => panic!("real terminal abort must leave the exact Process in StartFailed"),
            };
            assert_eq!(address_space, space);
            let exit = ExitOperationId::new(epoch.raw()).expect("the actual lifecycle epoch is nonzero");
            let termination = world.authority.declare_exit_core(process, exit,
                TerminationCause::StartFailed, TerminationActor::Kernel,
                failure_status as u64).unwrap();
            assert_eq!(termination.process, process);
            assert_eq!(termination.exit, exit);
            assert_eq!(termination.cause, TerminationCause::StartFailed);
            assert_eq!(termination.actor, TerminationActor::Kernel);
            assert_eq!(termination.lifecycle_epoch, epoch);
            assert_eq!(termination.address_space, Some(address_space));
            assert_eq!(world.authority.termination_fact(process).unwrap(), termination);

            if target_path == TransferTargetPath::TypedPermitCommitDeadline {
                world.authority.close_local_system_launch_authority(assembler, child).unwrap();
                assert_eq!(world.authority.handles(assembler).unwrap().resolve(child,
                    HandleType::LaunchAuthority, Rights::NONE), Err(KernelStatus::StaleHandle));
                assert_eq!(world.authority.termination_fact(process), Ok(termination));
            }

            let (_, lease) = control.ordinary_address_space_owner(object).unwrap().unwrap();
            if target_path == TransferTargetPath::StartFailedOwnerProof {
                assert_eq!(control.preflight_ordinary_termination_owner(&world.authority, termination, active), Ok(()));
                // Keep A's true DraftBound/lease/aborted Permit intact. Corrupt only B's
                // original terminal row into a self-consistent claim of A's AS/context.
                let other = world.roots[0];
                world.freeze(other);
                let slot = other.process.slot as usize;
                let original = world.authority.processes[slot];
                let mut changed = original;
                let ProcessSlot::ExitPending { exit: record, .. } = &mut changed else { unreachable!() };
                let mut wrong = termination;
                wrong.process = other.process;
                wrong.context.as_mut().unwrap().process = other.process;
                record.termination = wrong;
                record.operation = wrong.exit;
                world.authority.processes[slot] = changed;
                let (_, held) = control.ordinary_address_space_owner(object).unwrap().unwrap();
                assert!(world.authority.ordinary_start_failed_reclaim(held, key).is_ok(),
                    "the original producer still proves A; only the new process join must reject B");
                assert_eq!(world.authority.termination_fact(other.process), Ok(wrong));
                assert_eq!(control.preflight_ordinary_termination_owner(&world.authority, wrong, active),
                    Err(KernelStatus::StalePermit));
                world.authority.processes[slot] = original;
            }
            let (_, lease) = control.ordinary_address_space_owner(object).unwrap().unwrap();
            let witness = world.authority.ordinary_start_failed_reclaim(lease, key).unwrap();
            let fault_custody = world.fault.retained_ordinary_initial_views(
                witness.view_owner()).unwrap();
            let rollback_fact = world.fault.preflight_ordinary_start_failed_views_rollback(
                witness, &fault_custody, None).unwrap();
            assert_eq!(rollback_fact.count, 5);
            let reservation_digest = [0xd1; 32];
            world.fault.commit_ordinary_start_failed_views_reservation(
                witness, &fault_custody, reservation_digest);
            let fault_reservation = world.fault.finish_d130_reservation(
                witness.teardown(), reservation_digest, 1);
            assert_eq!(control.detach_retained_ordinary_start_failed(&mut world.authority,
                object, &mut objects, &mut world.fault, &mut world.resident),
                Err(KernelStatus::WouldBlock),
                "a live original Fault D130 marker blocks view/PTE/RP detach");
            let (held_key, lease) = control.ordinary_address_space_owner(object).unwrap().unwrap();
            {
                assert_eq!(held_key, key);
                assert!(!lease.is_closing());
                assert_eq!(lease.address_space_cleanup_exit(), None);
            }
            assert_eq!(world.authority.process_lifecycle(process), Ok(ProcessLifecycle::ExitPending),
                "the Fault marker refuses detach before BeginReclaim is committed");
            for slot in 0..5 {
                assert_eq!(world.authority.vm.query_resident(root, bases[slot]),
                    Ok(Some(resolved[slot].resident_id())));
            }
            world.fault.release_d130_fault_reservation(fault_reservation);
            assert_eq!(world.fault.preflight_ordinary_start_failed_views_rollback(
                witness, &fault_custody, None), Ok(rollback_fact),
                "releasing the temporary marker preserves the exact original rollback fact");

            control.detach_retained_ordinary_start_failed(&mut world.authority, object,
                &mut objects, &mut world.fault, &mut world.resident).unwrap();
            assert_eq!(world.fault.validate_initial_views_terminal(address_space), Ok(()));
            control.detach_retained_ordinary_start_failed(&mut world.authority, object,
                &mut objects, &mut world.fault, &mut world.resident)
                .expect("exact detached replay retains the compact original rollback receipt");
            assert_eq!(world.fault.validate_initial_views_terminal(address_space), Ok(()),
                "replay does not consume or replace the already closed original view custody");
            let mut reclaim_waits = WaitCore::<32, 4, 4>::new();
            control.with_retained_ordinary_creator(object, |_, _, lease| {
                assert!(matches!(world.authority.prepare_ordinary_start_failed_final_release(
                    lease, &world.fault, &world.resident, &reclaim_waits), Err(KernelStatus::WouldBlock)),
                    "the finalizer requires all original backing Release/ACKs");
                Ok(())
            }).unwrap();
            control.with_retained_ordinary_creator(object, |control, held_key, lease| {
                assert_eq!(held_key, key);
                assert!(lease.is_address_space_owned() && lease.is_closing());
                assert_eq!(lease.address_space_cleanup_exit(), Some((process, exit)));
                assert_eq!(world.authority.ordinary_creator_progress(lease),
                    Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: 5 }));
                for base in bases {
                    assert_eq!(world.authority.vm.query_perms(root, base), Ok(None));
                }
                for slot in 2..5 {
                    MemoryControlAuthority::begin_ordinary_private_owner_close(lease,
                        &world.authority, &mut world.resident, slot)
                        .unwrap_or_else(|status| panic!("StartFailed Private close slot {slot}: {status:?}"));
                }
                let mut lost_private_cleanup_reply = false;
                let mut finished = [false; 5];
                for remaining in (0..5).rev() {
                    let page = world.authority.next_ordinary_creator_scrub(lease,
                        &world.resident)?.unwrap().page();
                    let slot = resolved.iter().position(|entry| entry.resident_id() == page).unwrap();
                    assert!(!finished[slot], "the original D130 cursor releases each initial RP once");
                    if slot < 2 {
                        let id = ids[slot].unwrap();
                        let owner = creations[slot].unwrap().owner;
                        objects.release_ordinary_output_cache(id, owner, &mut world.resident,
                            &mut output_gateway).unwrap_or_else(|status| panic!("StartFailed Output cache Release: {status:?}"));
                        let released = objects.released_ordinary_output(id, owner)
                            .unwrap_or_else(|status| panic!("StartFailed Output Release receipt: {status:?}"));
                        world.authority.commit_ordinary_output_cache_release(lease,
                            &mut world.resident, page, &released)
                            .unwrap_or_else(|status| panic!("StartFailed D130 Output Release commit: {status:?}"));
                        objects.drive_ordinary_output(id, owner, CacheAction::Close,
                            &mut world.resident, &mut output_gateway)
                            .unwrap_or_else(|status| panic!("StartFailed Output Cache ACK: {status:?}"));
                        control.retire_ordinary_output_owner(&world.authority, &mut objects,
                            lease, key, slot, id)
                            .unwrap_or_else(|status| panic!("StartFailed Output owner retire: {status:?}"));
                    } else {
                        assert_eq!(world.authority.ordinary_creator_private_release_slot(
                            lease, &world.resident, page), Ok(Some(slot)));
                        for _ in 0..3 {
                            if lease.ordinary_private_preserve_released(slot).is_ok() { break; }
                            let OrdinaryPrivateCleanupStep::Transaction { action, request } =
                                MemoryControlAuthority::ordinary_private_owner_cleanup_step(
                                    lease, &world.resident, slot)?
                                else { panic!("the original Preserve must reach Released before D130 commit") };
                            let receipt = private_gateway.exchange_ordinary_initial_stack_cleanup(
                                action, request).unwrap();
                            if !lost_private_cleanup_reply && matches!(action,
                                shared::workspace_memory_gateway::WorkspaceMemoryAction::Release
                                    | shared::workspace_memory_gateway::WorkspaceMemoryAction::Acknowledge)
                            {
                                let cleanup_exit = lease.address_space_cleanup_exit();
                                let progress = world.authority.ordinary_creator_progress(lease)?;
                                drop(receipt); // HS applied the exact operation; its reply is lost.
                                let OrdinaryPrivateCleanupStep::Transaction {
                                    action: retry_action, request: retry_request,
                                } = MemoryControlAuthority::ordinary_private_owner_cleanup_step(
                                    lease, &world.resident, slot)? else {
                                    panic!("unknown reply retains the original private transaction")
                                };
                                assert_eq!((retry_action, retry_request), (action, request));
                                assert_eq!(lease.address_space_cleanup_exit(), cleanup_exit);
                                assert_eq!(world.authority.ordinary_creator_progress(lease), Ok(progress));
                                let replay = private_gateway.exchange_ordinary_initial_stack_cleanup(
                                    action, request).unwrap();
                                assert_eq!((replay.action(), replay.request()), (action, request));
                                MemoryControlAuthority::commit_ordinary_private_owner_cleanup_step(
                                    lease, &world.resident, slot, replay)
                                    .unwrap_or_else(|(status, _)| panic!(
                                        "same original HS replay receipt: {status:?}"));
                                lost_private_cleanup_reply = true;
                            } else {
                            MemoryControlAuthority::commit_ordinary_private_owner_cleanup_step(
                                lease, &world.resident, slot, receipt)
                                .unwrap_or_else(|(status, _)| panic!("same original Release receipt: {status:?}"));
                            }
                        }
                        let released = lease.ordinary_private_preserve_released(slot)?;
                        world.authority.commit_ordinary_private_preserve_release(lease,
                            &mut world.resident, page, &released)?;
                        while let OrdinaryPrivateCleanupStep::Transaction { action, request } =
                            MemoryControlAuthority::ordinary_private_owner_cleanup_step(
                                lease, &world.resident, slot)?
                        {
                            let receipt = private_gateway.exchange_ordinary_initial_stack_cleanup(
                                action, request).unwrap();
                            MemoryControlAuthority::commit_ordinary_private_owner_cleanup_step(
                                lease, &world.resident, slot, receipt)
                                .unwrap_or_else(|(status, _)| panic!("same original terminal/ACK: {status:?}"));
                        }
                        control.finish_ordinary_private_owner_close(lease, &mut world.resident,
                            key, slot)?;
                    }
                    finished[slot] = true;
                    assert_eq!(world.authority.ordinary_creator_progress(lease),
                        Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: remaining }));
                }
                assert!(finished.into_iter().all(|done| done));
                assert!(lost_private_cleanup_reply,
                    "the original backend Release/ACK lost one reply and exact replay completed it");
                assert!(lease.initial_backings_complete());
                assert_eq!(world.authority.next_ordinary_creator_scrub(lease,
                    &world.resident)?, None);
                Ok(())
            }).unwrap();
            let completion = control.with_retained_ordinary_creator(object, |_, _, lease| {
                let prepared = world.authority.prepare_ordinary_start_failed_final_release(
                    lease, &world.fault, &world.resident, &reclaim_waits)?;
                Ok(world.authority.commit_ordinary_start_failed_final_release(
                    lease, prepared, &world.fault, &mut world.resident, &mut reclaim_waits))
            }).unwrap();
            assert_eq!(completion.exit, exit);
            assert_eq!(completion.termination, termination);
            assert_eq!(completion.address_space_closure.process(), process);
            assert_eq!(completion.address_space_closure.exit(), exit);
            assert_eq!(completion.address_space_closure.kind(),
                AddressSpaceClosureKind::OrdinaryUnpublishedRollback);
            let details = completion.address_space_closure
                .ordinary_unpublished_rollback_details().unwrap();
            assert_eq!(details.permit(), permit);
            assert_eq!(details.authority(), authority);
            assert_eq!(details.launch(), LaunchOperationId::new(501).unwrap());
            assert_eq!(details.lease_count(), rollback_fact.count);
            assert_eq!(details.lease_digest(), rollback_fact.digest);
            assert_eq!(details.fault_closure_digest(), rollback_fact.closure_digest);
            assert_ne!(details.lease_digest(), [0; 32]);
            assert_ne!(details.fault_closure_digest(), [0; 32]);
            control.retire_closed_ordinary_address_space(object).unwrap();
            assert!(control.ordinary_address_space_owner(object).unwrap().is_none());
            if let Some(observation) = target_observation {
                assert_eq!(world.authority.completion_acknowledged(process, exit), Ok(false));
                assert_genuine_target_capability(&mut world, provider, received_permit.unwrap(), process, observation);
            }
            world.authority.acknowledge_completion(process, exit).unwrap();
            assert_eq!(world.authority.completion_acknowledged(process, exit), Ok(true));
            assert_eq!(process.slot, world.roots.len() as u32);
            let reused = world.authority.allocate_draft(LifecycleEpoch::new(20_001).unwrap()).unwrap();
            assert_eq!(reused.slot, process.slot,
                "only the exact StartFailed D90 completion ACK returns the original Process slot");
            assert_eq!(reused.generation, process.generation + 1,
                "reusing that slot advances the original Process generation");
            if let Some(observation) = target_observation {
                finish_genuine_target_capability(&mut world, provider, received_permit.unwrap(),
                    permit, process, observation, &mut waits, permit_wait_source,
                    &mut ordinary_pm_endpoints, &mut objects);
            }
            assert_eq!(world.authority.address_space_free_pool_pages(), pool);
            assert_eq!(world.authority.vm.free_leaf_attachments(), leaf_capacity);
            assert!(objects.source_generation_complete(active.generation().raw()));
            assert!(state.borrow().pages.iter().all(|page| page.released && page.bytes == [0; 4096]));
            for slot in 2..5 {
                for request in [private_requests[slot].unwrap().0, private_requests[slot].unwrap().1] {
                    assert_eq!(state.borrow().operation(request).state, S::Acknowledged);
                }
            }
            return;
        }
        let plan = if owned_attempt {
            match {
                let mut commit_invocations = InvocationArena::<6>::with_audit_capacity_for_test(64, &mut waits);
                let mut commit_replies = ReplyArena::<4>::new();
                let mut commit_ipc = IpcAuthority::new(&mut ordinary_pm_endpoints, &mut commit_invocations,
                    &mut commit_replies, &mut waits);
                let mut routed = commit_ipc.object_router(&mut objects);
                world.authority.preflight_ordinary_owned_start_commit(provider, received_permit.unwrap(),
                    &mut routed, Deadline::new(50, 3))
            }.unwrap() {
                OrdinaryStartCommitAttempt::Commit(plan) => plan,
                OrdinaryStartCommitAttempt::FailurePending(_) => panic!("the genuine fresh attempt is valid"),
            }
        } else if received_permit.is_some() {
            let mut routed = crate::endpoint::NamespaceObjectRouter::new(&mut ordinary_pm_endpoints, &mut objects);
            world.authority.start_commit_preflight(source.as_mut().unwrap(), permit,
                &mut routed, Deadline::new(50, 3)).unwrap()
        } else {
            world.authority.start_commit_preflight(source.as_mut().unwrap(), permit,
                &mut objects, Deadline::new(50, 3)).unwrap()
        };
        let (_, lease) = control.ordinary_address_space_owner(object).unwrap().unwrap();
        assert!(world.authority.preflight_ordinary_start_views(&plan, lease, key + 1, &world.fault).is_err());
        let views = world.authority.preflight_ordinary_start_views(&plan, lease, key, &world.fault)
            .unwrap().unwrap();
        let fact = if owned_attempt {
            if let Some(mut publication) = ordinary_publication.take() {
                let fact = world.authority.commit_ordinary_owned_start_with(
                    provider, received_permit.unwrap(), plan, |_| {
                        let mut endpoint_authority = EndpointAuthority::new(
                            &mut ordinary_pm_endpoints, &mut waits,
                        );
                        endpoint_authority.commit_boot_publication(
                            &mut publication.permits, publication.plan,
                        );
                        world.fault.commit_publish_ordinary_initial_views(views);
                    },
                );
                assert!(world.authority.sealed_caller(fact.process).is_ok(),
                    "Live identity appears only after the original StartCommit");
                assert_eq!(EndpointAuthority::new(&mut ordinary_pm_endpoints, &mut waits)
                    .publication(publication.endpoint), Ok(publication.publication));
                // The fixture has no installed client handles to own the published endpoint.
                // Drop its initial and publication references so the finite Endpoint/WaitSource
                // arenas remain available to later cases.
                let mut endpoint_authority = EndpointAuthority::new(
                    &mut ordinary_pm_endpoints, &mut waits,
                );
                endpoint_authority.release(publication.endpoint);
                endpoint_authority.release(publication.endpoint);
                fact
            } else {
                world.authority.commit_ordinary_owned_start_with(provider, received_permit.unwrap(), plan, |_| {
                    world.fault.commit_publish_ordinary_initial_views(views);
                })
            }
        } else {
            world.authority.commit_start_with(source.as_mut().unwrap(), plan, |_| {
                world.fault.commit_publish_ordinary_initial_views(views);
            })
        };
        assert_eq!(world.authority.start_fact(fact.process).unwrap(), fact);
        if let Some(source) = permit_wait_source {
            let terminal = world.authority.preflight_ordinary_start_permit_wait_terminal(permit,
                &waits).unwrap();
            let mut wakes = crate::wait::WakeBatch::<32>::new();
            world.authority.commit_ordinary_start_permit_wait_terminal(&mut waits, terminal, &mut wakes);
            assert!(wakes.as_slice().is_empty());
            assert_eq!(waits.source_snapshot(source),
                Ok((u64::MAX, shared::kernel_abi::START_PERMIT_READY_TERMINAL)));
        }
        for record in records.iter().flatten() {
            assert_eq!(world.fault.published_view_observation(space, record.id).unwrap().base, record.base);
        }
        let published_views: Vec<_> = records.iter().flatten().map(|record|
            world.fault.published_view_observation(space, record.id).unwrap()).collect();
        let retry = if owned_attempt {
            match {
                let mut routed = crate::endpoint::NamespaceObjectRouter::new(&mut ordinary_pm_endpoints, &mut objects);
                world.authority.preflight_ordinary_owned_start_commit(
                    provider, received_permit.unwrap(), &mut routed, Deadline::new(101, 3))
            }.unwrap() {
                OrdinaryStartCommitAttempt::Commit(plan) => {
                    assert!(matches!(&plan.inner, CommitPlanInner::AlreadyCommitted(cached) if *cached == fact));
                    plan
                }
                OrdinaryStartCommitAttempt::FailurePending(_) => panic!("Consumed replay preserves its original StartFact"),
            }
        } else if received_permit.is_some() {
            let mut routed = crate::endpoint::NamespaceObjectRouter::new(&mut ordinary_pm_endpoints, &mut objects);
            world.authority.start_commit_preflight(
                source.as_mut().unwrap(), permit, &mut routed, Deadline::new(50, 3)).unwrap()
        } else {
            world.authority.start_commit_preflight(
                source.as_mut().unwrap(), permit, &mut objects, Deadline::new(50, 3)).unwrap()
        };
        assert!(world.authority.preflight_ordinary_start_views(&retry, lease, key, &world.fault)
            .unwrap().is_none());
        let replayed = if owned_attempt {
            world.authority.commit_ordinary_owned_start_with(provider, received_permit.unwrap(), retry,
                |_| panic!("AlreadyCommitted must not publish the original Fault views twice"))
        } else {
            world.authority.commit_start_with(source.as_mut().unwrap(), retry,
                |_| panic!("AlreadyCommitted must not publish the original Fault views twice"))
        };
        assert_eq!(replayed, fact);
        if owned_attempt {
            assert_eq!(world.authority.handles(provider).unwrap().resolve(received_permit.unwrap(),
                HandleType::StartPermit, Rights::NONE).unwrap().object, permit);
        }
        assert_eq!(records.iter().flatten().map(|record|
            world.fault.published_view_observation(space, record.id).unwrap()).collect::<Vec<_>>(),
            published_views);
        if let Some(source) = source.take() {
            *world.authority.publication.handles_mut(commit_owner.slot as usize) = source;
        }
        if target_path.live_owner_proof() {
            let (_, lease) = control.ordinary_address_space_owner(object).unwrap().unwrap();
            assert_eq!(world.authority.preflight_ordinary_live_execution(lease, &fact), Ok(()));
            let reject = |candidate: &StartFact| {
                assert!(world.authority.preflight_ordinary_live_execution(lease, candidate).is_err());
                if target_path == TransferTargetPath::RuntimeOwnerProof {
                    assert!(control.preflight_ordinary_execution_owner(&world.authority,
                        candidate, active).is_err());
                }
            };
            reject(&world.roots[0]);
            let mut wrong = fact;
            wrong.start_commit_sequence += 1;
            reject(&wrong);
            wrong = fact;
            wrong.address_space = AddressSpaceId::new(space.slot, space.generation + 1).unwrap();
            reject(&wrong);
            wrong = fact;
            wrong.process = ObjectRef::new(HandleType::Process, fact.process.slot,
                fact.process.generation + 1).unwrap();
            reject(&wrong);
            wrong = fact;
            wrong.thread = ObjectRef::new(HandleType::Thread, fact.thread.slot,
                fact.thread.generation + 1).unwrap();
            reject(&wrong);
            wrong = fact;
            wrong.context.package_instance = PackageInstanceId::new(
                fact.context.package_instance.raw() + 1).unwrap();
            reject(&wrong);
            wrong = fact;
            wrong.initial_layout_seal_digest[0] ^= 1;
            reject(&wrong);

            // Mint a different real creator lease, rather than cloning or rebuilding
            // the live child's retained owner. Its empty Building AS is cleaned by
            // the original no-target cancellation path before continuing this child.
            let extra_pool = world.authority.address_space_free_pool_pages();
            let extra_leaves = world.authority.vm.free_leaf_attachments();
            let mut other_lease = begin(&mut world, &control, active, child, 502);
            assert!(world.authority.preflight_ordinary_live_execution(&other_lease, &fact).is_err());
            cancel(&mut world, &other_lease, crate::fault::InitialViewsCustody::Vacant);
            world.authority.close_ordinary_creator_physical(&mut other_lease,
                &world.fault, &mut world.resident).unwrap();
            assert_eq!(world.authority.address_space_free_pool_pages(), extra_pool);
            assert_eq!(world.authority.vm.free_leaf_attachments(), extra_leaves);
            if target_path == TransferTargetPath::RuntimeOwnerProof {
                genuine_runtime_owner_proof(&world, &control, active, fact,
                    crate::memory_control::MemoryControlPhase::Active);
                // An original lease misplaced in an empty authority cannot create control
                // authority. Restore the same journal before continuing the real child.
                let mut vacant = MemoryControlAuthority::new();
                core::mem::swap(&mut control.ordinary_creator_operations,
                    &mut vacant.ordinary_creator_operations);
                assert_eq!(vacant.preflight_ordinary_execution_owner(&world.authority, &fact, active),
                    Err(KernelStatus::StaleHandle));
                core::mem::swap(&mut control.ordinary_creator_operations,
                    &mut vacant.ordinary_creator_operations);
                genuine_runtime_owner_rejects_other_control(&world, &mut control, active, fact);
            }
        }
        if matches!(target_path, TransferTargetPath::TypedPermitConsumedOwnedClose
            | TransferTargetPath::TypedPermitCommitReplay | TransferTargetPath::TypedPermitLiveProof
            | TransferTargetPath::RuntimeOwnerProof | TransferTargetPath::DynamicD90(_))
        {
            let received = received_permit.unwrap();
            let usage = world.authority.authority_usage(authority).unwrap();
            let parent_usage = world.usage();
            let close = world.authority.preflight_ordinary_start_permit_owned_close(
                provider, received, KernelStatus::Cancelled).unwrap();
            world.authority.revalidate_ordinary_start_permit_owned_close(&close).unwrap();
            let closed_failure = if let Some(wait_source) = permit_wait_source {
                let mut routed = crate::endpoint::NamespaceObjectRouter::new(&mut ordinary_pm_endpoints, &mut objects);
                world.authority.commit_ordinary_start_permit_owned_close_with_terminal(close, &mut routed,
                    |life, actual_permit, _| {
                        assert_eq!(actual_permit, permit);
                        genuine_terminal_and_destroy_permit_wait(life, permit, wait_source, &mut waits, None);
                    })
            } else {
                let mut routed = crate::endpoint::NamespaceObjectRouter::new(&mut ordinary_pm_endpoints, &mut objects);
                world.authority.commit_ordinary_start_permit_owned_close(close, &mut routed)
            };
            assert!(closed_failure.is_none());
            assert_eq!(world.authority.start_fact(fact.process), Ok(fact));
            if user { assert_eq!(fact.context.subject, ExecutionSubject::User(UserId::new(17).unwrap())); }
            assert_eq!(world.authority.process_lifecycle(fact.process), Ok(ProcessLifecycle::Live));
            assert_eq!(world.authority.authority_usage(authority), Ok(usage));
            assert_eq!(world.usage(), parent_usage);
            if let Some(wait_source) = permit_wait_source {
                assert_eq!(waits.source_snapshot(wait_source), Err(KernelStatus::StaleHandle));
                assert!(world.authority.resolve_ordinary_start_permit_wait_source(permit,
                    shared::kernel_abi::START_PERMIT_READY_MASK).is_err());
            }
            assert!(matches!(world.authority.preflight_ordinary_start_permit_owned_close(
                provider, received, KernelStatus::Cancelled), Err(KernelStatus::StaleHandle)));
            assert_eq!(world.authority.start_fact(fact.process), Ok(fact));
            assert_eq!(world.authority.authority_usage(authority), Ok(usage));
            assert_eq!(world.usage(), parent_usage);
        }
        if target_path == TransferTargetPath::TypedPermitCommitReplay {
            world.authority.close_local_system_launch_authority(assembler, child).unwrap();
            assert_eq!(world.authority.handles(assembler).unwrap().resolve(child,
                HandleType::LaunchAuthority, Rights::NONE), Err(KernelStatus::StaleHandle));
            assert_eq!(world.authority.start_fact(fact.process), Ok(fact));
            assert_eq!(world.authority.process_lifecycle(fact.process), Ok(ProcessLifecycle::Live));
        }
        if target_path.live_owner_proof() {
            let (_, lease) = control.ordinary_address_space_owner(object).unwrap().unwrap();
            assert_eq!(world.authority.preflight_ordinary_live_execution(lease, &fact), Ok(()),
                "real PM Close removes the observation, not the committed child's physical provenance");
            if target_path == TransferTargetPath::RuntimeOwnerProof {
                genuine_runtime_owner_proof(&world, &control, active, fact,
                    crate::memory_control::MemoryControlPhase::Active);
            }
            assert!(matches!(world.authority.permits[permit.slot as usize],
                PermitSlot::Consumed { observation_open: false, target_finalized: false, .. }));
            assert_eq!(world.authority.preflight_ordinary_start_permit_terminal_release(permit)
                .err(), Some(KernelStatus::OperationDenied));
            assert!(control.preflight_ordinary_launch_identity(&world.authority, active,
                assembler, child, LaunchOperationId::new(503).unwrap(), None, Deadline::new(101, 3)).is_err(),
                "expiry still denies a fresh launch even though the committed child remains live");
            assert_eq!(world.authority.preflight_ordinary_live_execution(lease, &fact), Ok(()));
            world.authority.revoke_launch_authority(authority).unwrap();
            assert!(world.authority.authority_usage(authority).is_err());
            assert!(control.preflight_ordinary_launch_identity(&world.authority, active,
                assembler, child, LaunchOperationId::new(503).unwrap(), None, Deadline::new(102, 3)).is_err(),
                "revocation cannot reauthorize the original issuer's fresh admission");
            assert_eq!(world.authority.preflight_ordinary_live_execution(lease, &fact), Ok(()),
                "running provenance never substitutes the closed observation or revoked LA for its actual lease");
            if target_path == TransferTargetPath::RuntimeOwnerProof {
                genuine_runtime_owner_proof(&world, &control, active, fact,
                    crate::memory_control::MemoryControlPhase::Active);
                let revoke = control.prepare_d90_revocation(active, false).unwrap().unwrap();
                control.commit_begin_revocation(revoke);
                assert_eq!(control.active_fact(active.object(), active.start()),
                    Err(KernelStatus::ProviderDead), "Revoking never regains fresh control operations");
                genuine_runtime_owner_proof(&world, &control, active, fact,
                    crate::memory_control::MemoryControlPhase::Revoking);
            }
            let mm_exit = world.freeze(active.start());
            assert_eq!(world.authority.termination_fact(active.start().process).unwrap().exit, mm_exit);
            assert_eq!(world.authority.process_lifecycle(fact.process), Ok(ProcessLifecycle::Live));
            let (_, lease) = control.ordinary_address_space_owner(object).unwrap().unwrap();
            assert_eq!(world.authority.preflight_ordinary_live_execution(lease, &fact), Ok(()),
                "MM's actual D90 does not erase the captured pager lineage needed by a child's terminal-only exit");
            if target_path == TransferTargetPath::RuntimeOwnerProof {
                genuine_runtime_owner_proof(&world, &control, active, fact,
                    crate::memory_control::MemoryControlPhase::Revoking);
            }
        }

        if terminal_owner_case(target_path) {
            world.authority.revoke_launch_authority(authority).unwrap();
        }

        // Follow the actual StartCommit with its original lifecycle exit and D130
        // reservation. The MM owner does not fabricate a second closure: it binds
        // this lease to the lifecycle's exact detached reclaim before releasing the
        // same Output/Private initial backings through their original ACK protocols.
        // Keep the actual Namespace arena through D90. Its five entries cover PM,
        // the Namespace provider/view, and at most two child providers (the old 3+2).
        let namespace = received_permit.map(|_| world.authority.handles(fact.process).unwrap()
            .unique_occupied_capability(HandleType::Namespace,
                Rights::from_bits(shared::namespace::RIGHT_READ)).unwrap().object);
        let mut final_endpoints = ordinary_pm_endpoints;
        let exit = if let TransferTargetPath::DynamicD90(case) = target_path {
            genuine_dynamic_d90(&mut world, &control, active, object, fact, case,
                &mut final_endpoints, &mut waits)
        } else { world.freeze(fact) };
        if target_path.live_owner_proof() {
            let (_, lease) = control.ordinary_address_space_owner(object).unwrap().unwrap();
            assert_eq!(world.authority.address_space_phase(object), Ok(AddressSpacePhase::Frozen));
            assert!(world.authority.preflight_ordinary_live_execution(lease, &fact).is_err(),
                "the actual D90 exit/Frozen AS is cleanup provenance, never new execution authority");
            if target_path == TransferTargetPath::RuntimeOwnerProof {
                assert!(control.preflight_ordinary_execution_owner(&world.authority, &fact, active).is_err());
            }
        }
        if terminal_owner_case(target_path) {
            assert_original_terminal_owner(&mut world, &control, active, fact);
            if target_path == TransferTargetPath::DynamicD90(DynamicD90Case::TerminalRevoking) {
                let prepared = control.prepare_d90_revocation(active, false).unwrap().unwrap();
                control.commit_begin_revocation(prepared);
                world.freeze(active.start());
                assert_original_terminal_owner(&mut world, &control, active, fact);
            }
        }
        world.authority.begin_reclaim(fact.process, exit).unwrap();
        let reclaim = world.authority.prepare_d130_address_space_reclaim(
            fact.process, exit, &mut world.fault, &mut world.resident,
        ).unwrap();
        world.authority.commit_d130_address_space_reclaim(
            reclaim, &mut world.fault, &mut world.resident,
        ).unwrap();
        control.bind_retained_ordinary_address_space_reclaim(&world.authority, object).unwrap();
        if terminal_owner_case(target_path) {
            assert_original_terminal_owner(&mut world, &control, active, fact);
        }

        control.with_retained_ordinary_creator(object, |control, held_key, lease| {
            assert_eq!(held_key, key);
            assert!(lease.is_address_space_owned() && lease.is_closing());
            assert_eq!(lease.address_space_cleanup_exit(), Some((fact.process, exit)));
            assert_eq!(world.authority.ordinary_creator_progress(lease),
                Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: 5 }));
            // Binding to lifecycle D130 means the old unpublished-detach helper is
            // intentionally idempotent. Close the original Output records explicitly
            // before their cache Release/ACK sequence.
            for slot in 0..2 {
                objects.close_ordinary_output(ids[slot].unwrap(), creations[slot].unwrap().owner)?;
            }
            world.authority.detach_ordinary_address_space_owner(lease, key, &mut objects,
                &mut world.fault, &mut world.resident)?;
            for slot in 2..5 {
                MemoryControlAuthority::begin_ordinary_private_owner_close(lease,
                    &world.authority, &mut world.resident, slot)?;
            }
            let mut finished = [false; 5];
            for remaining in (0..5).rev() {
                let page = world.authority.next_ordinary_creator_scrub(lease,
                    &world.resident)?.unwrap().page();
                let slot = resolved.iter().position(|entry| entry.resident_id() == page).unwrap();
                assert!(!finished[slot], "the original D130 cursor releases each actual initial page once");
                if slot < 2 {
                    let id = ids[slot].unwrap();
                    let owner = creations[slot].unwrap().owner;
                    objects.release_ordinary_output_cache(id, owner, &mut world.resident,
                        &mut output_gateway).unwrap();
                    let released = objects.released_ordinary_output(id, owner)?;
                    world.authority.commit_ordinary_output_cache_release(lease,
                        &mut world.resident, page, &released)?;
                    objects.drive_ordinary_output(id, owner, CacheAction::Close,
                        &mut world.resident, &mut output_gateway).unwrap();
                    control.retire_ordinary_output_owner(&world.authority, &mut objects,
                        lease, key, slot, id)?;
                } else {
                    assert_eq!(world.authority.ordinary_creator_private_release_slot(
                        lease, &world.resident, page), Ok(Some(slot)));
                    for _ in 0..3 {
                        if lease.ordinary_private_preserve_released(slot).is_ok() { break; }
                        let OrdinaryPrivateCleanupStep::Transaction { action, request } =
                            MemoryControlAuthority::ordinary_private_owner_cleanup_step(
                                lease, &world.resident, slot)?
                            else { panic!("the original Preserve must reach Released before D130 commit") };
                        let receipt = private_gateway.exchange_ordinary_initial_stack_cleanup(
                            action, request).unwrap();
                        MemoryControlAuthority::commit_ordinary_private_owner_cleanup_step(
                            lease, &world.resident, slot, receipt)
                            .unwrap_or_else(|(status, _)| panic!("same original Release receipt: {status:?}"));
                    }
                    let released = lease.ordinary_private_preserve_released(slot)?;
                    world.authority.commit_ordinary_private_preserve_release(lease,
                        &mut world.resident, page, &released)?;
                    while let OrdinaryPrivateCleanupStep::Transaction { action, request } =
                        MemoryControlAuthority::ordinary_private_owner_cleanup_step(
                            lease, &world.resident, slot)?
                    {
                        let receipt = private_gateway.exchange_ordinary_initial_stack_cleanup(
                            action, request).unwrap();
                        MemoryControlAuthority::commit_ordinary_private_owner_cleanup_step(
                            lease, &world.resident, slot, receipt)
                            .unwrap_or_else(|(status, _)| panic!("same original terminal/ACK: {status:?}"));
                    }
                    control.finish_ordinary_private_owner_close(lease, &mut world.resident,
                        key, slot)?;
                }
                finished[slot] = true;
                assert_eq!(world.authority.ordinary_creator_progress(lease),
                    Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: remaining }));
            }
            assert!(finished.into_iter().all(|done| done));
            assert!(lease.initial_backings_complete());
            assert!(world.authority.next_ordinary_creator_scrub(lease, &world.resident)?.is_none());
            Ok(())
        }).unwrap();

        // Run the original published D90 finalizer for the real child process, then
        // retain its exact closure fact on the original MC lease before retiring it.
        if !matches!(target_path, TransferTargetPath::DynamicD90(_)) {
            waits.bind_thread(ThreadKey::new(fact.thread.slot, fact.thread.generation).unwrap()).unwrap();
        }
        let mut handoff = crate::boot_memory_handoff::BootMemoryHandoffAuthority::new();
        let mut facets = crate::boot_machine_facets::BootMachineFacetAuthority::new();
        let mut final_invocations = InvocationArena::<1>::with_audit_capacity_for_test(64,
            &mut waits);
        let mut final_replies = ReplyArena::<1>::new();
        let mut final_ipc = IpcAuthority::new(&mut final_endpoints, &mut final_invocations,
            &mut final_replies, &mut waits);
        if matches!(target_path, TransferTargetPath::DynamicD90(_))
            && world.authority.reclaim_requires_ipc(fact.process, exit).unwrap()
        {
            assert_eq!(world.authority.preflight_typed_final_release(
                fact.process, exit, &world.resident, false).map(|_| ()),
                Err(KernelStatus::StalePermit), "physical release alone cannot clear sticky IPC");
            let progress = world.authority.reclaim_provider_ipc_step(&mut final_ipc,
                &mut objects, &world.fault, &mut world.resident, fact.process, exit,
                Deadline::new(52, 3), |wakes| { assert!(wakes.wakes().as_slice().is_empty()); Ok(()) })
                .unwrap();
            assert!(progress.complete && progress.wakes.as_slice().is_empty());
            assert_eq!(world.authority.exit_record_ipc_reclaim_complete(fact.process, exit), Ok(true));
            let replay = world.authority.reclaim_provider_ipc_step(&mut final_ipc,
                &mut objects, &world.fault, &mut world.resident, fact.process, exit,
                Deadline::new(52, 3), |_| panic!("completed IPC receipt cannot terminalize twice")).unwrap();
            assert!(replay.complete && replay.wakes.as_slice().is_empty());
            assert_eq!((replay.invalidated_endpoints, replay.terminalized_invocations,
                replay.drained_invocations), (0, 0, 0));
        }
        let mut final_router = crate::boot_memory_handoff::BootObjectRouter::new_with_memory_control(
            &mut objects, &mut handoff, &mut control, &mut facets, None,
        );
        assert_eq!(world.authority.preflight_typed_final_release(
            fact.process, exit, &world.resident, false).map(|_| ()), Ok(()));
        assert_eq!(world.authority.preflight_detached_address_space_closure(space).map(|_| ()),
            Ok(()), "the exact D130 detach and all backing releases must settle before D90");
        let final_release = world.authority.prepare_published_d90_final_release(
            fact.process, exit, &world.fault, &mut final_ipc, &mut final_router,
            &world.resident,
        ).unwrap();
        let completion = world.authority.commit_published_d90_final_release(
            &mut world.fault, final_release, &mut final_ipc, &mut final_router,
            &mut world.resident,
        );
        drop(final_ipc);
        drop(final_router);
        if let Some(namespace) = namespace {
            assert_eq!(final_endpoints.namespace_binding(namespace), Err(KernelStatus::StaleHandle),
                "published D90 releases the child's original Namespace view");
        }
        assert_eq!(completion.exit, exit);
        control.with_retained_ordinary_creator(object, |_, held_key, lease| {
            assert_eq!(held_key, key);
            world.authority.record_ordinary_address_space_closure(
                lease, &completion.address_space_closure,
            )?;
            assert!(lease.is_physically_closed());
            Ok(())
        }).unwrap();
        control.retire_closed_ordinary_address_space(object).unwrap();
        assert!(control.ordinary_address_space_owner(object).unwrap().is_none());
        if target_path == TransferTargetPath::RuntimeOwnerProof {
            assert_eq!(control.preflight_ordinary_execution_owner(&world.authority, &fact, active),
                Err(KernelStatus::StalePermit));
        }
        if terminal_owner_case(target_path) {
            assert_eq!(world.authority.completion_acknowledged(fact.process, exit), Ok(false));
            let next = world.authority.allocate_draft(LifecycleEpoch::new(30_001).unwrap()).unwrap();
            assert_ne!(next.slot, fact.process.slot,
                "physical closure/MC retirement cannot substitute the real PM journal and ACK");
        }
        if let Some(observation) = target_observation {
            assert_eq!(world.authority.completion_acknowledged(fact.process, exit), Ok(false));
            assert_genuine_target_capability(&mut world, provider, received_permit.unwrap(), fact.process, observation);
        }
        world.authority.acknowledge_completion(fact.process, exit).unwrap();
        assert_eq!(world.authority.completion_acknowledged(fact.process, exit), Ok(true));
        assert!(control.ordinary_creator_retirement_ready());
        assert_eq!(world.authority.address_space_free_pool_pages(), pool);
        assert_eq!(world.authority.vm.free_leaf_attachments(), leaf_capacity);
        assert_eq!(fact.process.slot, world.roots.len() as u32,
            "the two World roots precede this actual child in the finite process arena");
        let recycled = world.authority.allocate_draft(LifecycleEpoch::new(10_000).unwrap()).unwrap();
        assert_eq!(recycled.slot, fact.process.slot,
            "only the exact D90 completion ACK makes the original slot reusable");
        assert_eq!(recycled.generation, fact.process.generation + 1,
            "reuse advances the same Process slot generation");
        if let Some(observation) = target_observation {
            finish_genuine_target_capability(&mut world, provider, received_permit.unwrap(),
                permit, fact.process, observation, &mut waits, permit_wait_source,
                &mut final_endpoints, &mut objects);
        }
        for slot in 2..5 {
            for request in [private_requests[slot].unwrap().0, private_requests[slot].unwrap().1] {
                assert_eq!(state.borrow().operation(request).state, S::Acknowledged);
            }
        }
        assert!(objects.source_generation_complete(active.generation().raw()));
        return;
    }
    assert!(matches!(control.query_retained_ordinary_creator(&world.authority, active, key).unwrap().phase,
        RetainedOrdinaryCreatorPhase::Transferred));
    let original_calls = (physical.borrow().calls.len(), state.borrow().calls.len());
    assert_eq!(control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
        &mut world.fault, &mut world.resident), Err(KernelStatus::WrongState));
    assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Err(KernelStatus::WouldBlock));
    assert_eq!(control.retire_closed_ordinary_address_space(object), Err(KernelStatus::WouldBlock));
    assert_eq!((physical.borrow().calls.len(), state.borrow().calls.len()), original_calls);
    for slot in 0..5 {
        assert_eq!(world.authority.vm.query_resident(root, bases[slot]), Ok(Some(resolved[slot].resident_id())));
    }
    let revoke = control.prepare_d90_revocation(active, false).unwrap().unwrap();
    control.commit_begin_revocation(revoke);
    world.freeze(active.start());
    let mm_death = world.authority.termination_fact(provider).unwrap();
    assert_eq!(control.next_ordinary_creator_mm_death_key(active, &mm_death), Ok(None),
        "MM death cannot select the original transferred AS lease");
    assert_eq!(control.consume_ordinary_creator_mm_death(active, &mm_death, &objects), Err(KernelStatus::WouldBlock));
    assert!(control.ordinary_address_space_owner(object).unwrap().unwrap().1.is_address_space_owned());
    assert!(!control.ordinary_creator_retirement_ready());
    assert_eq!(control.next_ordinary_address_space_cleanup(), Some(object));
    assert_eq!(control.with_retained_ordinary_creator(object, |_, held_key, lease| {
        assert_eq!(held_key, key);
        assert_eq!(lease.address_space_object(), object);
        Err::<(), _>(KernelStatus::WouldBlock)
    }), Err(KernelStatus::WouldBlock));
    assert_eq!(control.ordinary_address_space_owner(object).unwrap().unwrap().0, key,
        "a refused owner step returns the same payload to its original slot");
    control.with_retained_ordinary_creator(object, |control, held_key, lease| {
        assert_eq!(held_key, key);
        assert!(lease.is_address_space_owned() && lease.is_closing());
        assert!(lease.address_space_cleanup_exit().is_none(), "unbound target has no fabricated Process/Exit");
        world.authority.detach_ordinary_address_space_owner(lease, key, &mut objects,
            &mut world.fault, &mut world.resident)?;
        assert_eq!(world.authority.ordinary_creator_progress(lease),
            Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: 5 }));
        assert_eq!(world.authority.close_ordinary_creator_physical(lease, &world.fault, &mut world.resident),
            Err(KernelStatus::WouldBlock));
        for base in bases {
            assert_eq!(world.authority.vm.query_perms(root, base), Ok(None));
        }
        for slot in 2..5 {
            MemoryControlAuthority::begin_ordinary_private_owner_close(lease, &world.authority,
                &mut world.resident, slot)?;
        }
        let mut finished = [false; 5];
        for remaining in (0..5).rev() {
            let page = world.authority.next_ordinary_creator_scrub(lease, &world.resident)?.unwrap().page();
            let slot = resolved.iter().position(|resolved| resolved.resident_id() == page).unwrap();
            assert!(!finished[slot], "the sole original D130 cursor chooses each actual RP exactly once");
            if slot < 2 {
                let id = ids[slot].unwrap();
                let owner = creations[slot].unwrap().owner;
                objects.release_ordinary_output_cache(id, owner, &mut world.resident, &mut output_gateway).unwrap();
                let released = objects.released_ordinary_output(id, owner)?;
                world.authority.commit_ordinary_output_cache_release(lease, &mut world.resident, page, &released)?;
                assert_eq!(world.authority.close_ordinary_creator_physical(lease, &world.fault, &mut world.resident),
                    Err(KernelStatus::WouldBlock), "page accounting is not the owner terminal ACK");
                objects.drive_ordinary_output(id, owner, CacheAction::Close,
                    &mut world.resident, &mut output_gateway).unwrap();
                control.retire_ordinary_output_owner(&world.authority, &mut objects, lease, key, slot, id)?;
            } else {
                assert_eq!(world.authority.ordinary_creator_private_release_slot(lease, &world.resident, page), Ok(Some(slot)));
                for _ in 0..3 {
                    if lease.ordinary_private_preserve_released(slot).is_ok() { break; }
                    let OrdinaryPrivateCleanupStep::Transaction { action, request } =
                        MemoryControlAuthority::ordinary_private_owner_cleanup_step(lease, &world.resident, slot)?
                        else { panic!("original Preserve is not yet Released") };
                    let receipt = private_gateway.exchange_ordinary_initial_stack_cleanup(action, request).unwrap();
                    MemoryControlAuthority::commit_ordinary_private_owner_cleanup_step(lease, &world.resident,
                        slot, receipt).unwrap_or_else(|(status, _)| panic!("same original receipt: {status:?}"));
                }
                let released = lease.ordinary_private_preserve_released(slot)?;
                world.authority.commit_ordinary_private_preserve_release(lease, &mut world.resident, page, &released)?;
                while let OrdinaryPrivateCleanupStep::Transaction { action, request } =
                    MemoryControlAuthority::ordinary_private_owner_cleanup_step(lease, &world.resident, slot)? {
                    let receipt = private_gateway.exchange_ordinary_initial_stack_cleanup(action, request).unwrap();
                    MemoryControlAuthority::commit_ordinary_private_owner_cleanup_step(lease, &world.resident,
                        slot, receipt).unwrap_or_else(|(status, _)| panic!("same original terminal/ACK: {status:?}"));
                }
                control.finish_ordinary_private_owner_close(lease, &mut world.resident, key, slot)?;
            }
            finished[slot] = true;
            assert_eq!(world.authority.ordinary_creator_progress(lease),
                Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: remaining }));
        }
        assert!(finished.into_iter().all(|done| done));
        assert!(lease.initial_backings_complete());
        assert!(world.authority.next_ordinary_creator_scrub(lease, &world.resident)?.is_none());
        world.authority.close_ordinary_creator_physical(lease, &world.fault, &mut world.resident)?;
        assert!(lease.is_physically_closed());
        Ok(())
    }).unwrap();
    assert_eq!(control.next_ordinary_address_space_cleanup(), Some(object),
        "a physically closed original owner is still selected for kernel retirement");
    control.retire_closed_ordinary_address_space(object).unwrap();
    assert!(control.ordinary_address_space_owner(object).unwrap().is_none());
    assert!(control.next_ordinary_address_space_cleanup().is_none());
    assert!(matches!(control.query_retained_ordinary_creator(&world.authority, active, key).unwrap().phase,
        RetainedOrdinaryCreatorPhase::Transferred), "scalar terminal retains the exact original key/AS observation");
    assert!(control.ordinary_creator_retirement_ready(), "real physical closure kernel-settles the transferred payload");
    assert!(objects.source_generation_complete(active.generation().raw()));
    assert!(state.borrow().pages.iter().all(|page| page.released && page.bytes == [0; 4096]));
    for slot in 2..5 {
        for request in [private_requests[slot].unwrap().0, private_requests[slot].unwrap().1] {
            assert_eq!(state.borrow().operation(request).state, S::Acknowledged);
        }
    }
    control.consume_ordinary_creator_mm_death(active, &mm_death, &objects).unwrap();
    assert!(matches!(control.query_retained_ordinary_creator(&world.authority, active, key).unwrap().phase,
        RetainedOrdinaryCreatorPhase::Transferred), "MM death does not consume the AS owner terminal namespace");
    assert_eq!(world.authority.address_space_free_pool_pages(), pool);
    assert_eq!(world.authority.vm.free_leaf_attachments(), leaf_capacity);
    assert_eq!(world.authority.handles(provider).unwrap().source_reservation_count(), 0);
    assert_ne!(world.authority.handles(provider).unwrap().snapshot_id(), table,
        "actual AS/metadata/descriptor result tables participated in publication");
}

#[test]
fn genuine_output_seal_guard_denies_before_hs_and_retains_post_effect_unknown_for_exact_replay() {
    use crate::objects::{ObjectAuthority, SealedCacheAction as CacheAction};
    use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::{NotSent, Uncertain};
    use core::cell::Cell;
    let (mut world, mut control, active, child) = fixture();
    let assembler = world.owner();
    let key = retained_validate(&world, &mut control, active, child, 501);
    let pool = world.authority.address_space_free_pool_pages();
    retained_begin(&mut world, &mut control, active, child, 501, key);
    let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
    let body = [0x5c; 4096];
    let spec = retained_output_page_spec(&body);
    let mut objects = ObjectAuthority::<2, 480>::new();
    let id = control.prepare_retained_ordinary_output(&world.authority, &mut objects, active, key,
        assembler, child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3), workspace, spec).unwrap();
    let creation = objects.ordinary_output_creation(id).unwrap();
    let (mut gateway, physical) = crate::objects::source_death_fixture_gateway(active.generation(), workspace);
    objects.drive_ordinary_output(id, creation.owner, CacheAction::Provision,
        &mut world.resident, &mut gateway).unwrap();
    control.settle_ordinary_output_prepare_barrier(&objects, id).unwrap();
    objects.drive_ordinary_output(id, creation.owner, CacheAction::Write { page_index: 0, bytes: &body },
        &mut world.resident, &mut gateway).unwrap();
    let backing = world.resident.cache_backing(creation.residency, 0).unwrap();
    let handle_snapshot = world.authority.handles(active.start().process).unwrap().snapshot_id();
    let calls = physical.borrow().calls.len();
    let before_guard = Cell::new(0);
    assert!(matches!(objects.seal_ordinary_output_with(id, creation.owner,
        &mut world.resident, &mut gateway, || {
            before_guard.set(before_guard.get() + 1);
            Err(KernelStatus::DeadlineExceeded)
        }), Err(NotSent(KernelStatus::DeadlineExceeded))));
    assert_eq!(before_guard.get(), 1);
    assert_eq!(physical.borrow().calls.len(), calls, "pre-effect denial sends no HS Seal");
    assert_eq!(world.resident.cache_backing(creation.residency, 0), Ok(backing));
    assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
    assert!(objects.sealed_ordinary_output_page(id, creation.owner, 0).is_err());
    let post_guard = Cell::new(0);
    assert!(matches!(objects.seal_ordinary_output_with(id, creation.owner,
        &mut world.resident, &mut gateway, || {
            post_guard.set(post_guard.get() + 1);
            if post_guard.get() == 1 {
                control.recheck_retained_ordinary_creator(&world.authority, active, key, assembler,
                    child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3))
            } else { Err(KernelStatus::DeadlineExceeded) }
        }), Err(Uncertain)));
    assert_eq!(post_guard.get(), 2);
    assert_eq!(&physical.borrow().calls[calls..], &[(A::Seal, creation.residency.operation_id)],
        "the original FakeHS returned an authenticated Seal reply before postguard denial");
    // This tests receipt/guard ordering using the unchanged finite FakeHS. It does not
    // claim physical HS applied-loss semantics or a new HS replay/deduplication contract.
    assert_eq!(world.resident.cache_backing(creation.residency, 0), Ok(backing),
        "postguard failure cannot consume local Sealed authority from that receipt");
    assert!(objects.sealed_ordinary_output_page(id, creation.owner, 0).is_err());
    assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
    let replay_guards = Cell::new(0);
    objects.seal_ordinary_output_with(id, creation.owner, &mut world.resident, &mut gateway, || {
        replay_guards.set(replay_guards.get() + 1);
        control.recheck_retained_ordinary_creator(&world.authority, active, key, assembler,
            child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3))
    }).unwrap();
    assert_eq!(replay_guards.get(), 2);
    assert_eq!(&physical.borrow().calls[calls..], &[
        (A::Seal, creation.residency.operation_id), (A::Seal, creation.residency.operation_id)]);
    let sealed_backing = world.resident.cache_backing(creation.residency, 0).unwrap();
    assert_eq!(sealed_backing.0, backing.0);
    assert_eq!(sealed_backing.1, backing.1);
    assert_eq!(sealed_backing.2, S::Sealed);
    assert!(objects.sealed_ordinary_output_page(id, creation.owner, 0).is_ok());
    assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
    assert_eq!(world.authority.handles(active.start().process).unwrap().snapshot_id(), handle_snapshot);
    assert_eq!(world.authority.handles(active.start().process).unwrap().source_reservation_count(), 0);
    objects.close_ordinary_output(id, creation.owner).unwrap();
    objects.drive_ordinary_output(id, creation.owner, CacheAction::Close,
        &mut world.resident, &mut gateway).unwrap();
    control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, id).unwrap();
    control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
        &mut world.fault, &mut world.resident).unwrap();
    control.acknowledge_retained_ordinary_creator(active, key).unwrap();
    assert_eq!(world.authority.address_space_free_pool_pages(), pool);
    assert!(objects.source_generation_complete(active.generation().raw()));
}

/// Build through the original retained creator, five backing owners, real IPC Move and owned
/// StartCommit directly in a stable production aggregate. The caller supplies the genuine
/// finite three-root assembler actor; policy/HS transports remain explicit Host fixture inputs.
/// Original World dimensions and all its existing tests are unchanged.
/// # Safety
/// The stable raw allocation must outlive the returned closure. Invoke that closure only
/// under the same inactive Runtime gate after its real D130 has bound this original lease;
/// dropping it only releases Host adapter ownership, as in the preexisting fixtures.
pub(crate) unsafe fn build_runtime_ordinary_child_for_test<PUB>(
    target: *mut crate::production_runtime::ProductionRuntimeAuthority<PUB>,
    assembler_start: StartFact,
) -> (StartFact, RawHandle, ObjectRef, impl FnOnce())
where
    PUB: ProcessPublicationAccess
        + ProcessHandleTableAccess<{ crate::capability::MAX_HANDLES_PER_PROCESS }>,
{
    unsafe { build_runtime_ordinary_child_pages_for_test(target, assembler_start, 1) }
}

/// Same original creator and publication owners, with a bounded two-page image for bulk tests.
pub(crate) unsafe fn build_runtime_ordinary_child_pages_for_test<PUB>(
    target: *mut crate::production_runtime::ProductionRuntimeAuthority<PUB>,
    assembler_start: StartFact,
    image_pages: u64,
) -> (StartFact, RawHandle, ObjectRef, impl FnOnce())
where PUB: ProcessPublicationAccess
    + ProcessHandleTableAccess<{ crate::capability::MAX_HANDLES_PER_PROCESS }>,
{
    use crate::production_runtime::ProductionRuntimeAuthority as Runtime;
    let life = unsafe { &mut *Runtime::lifecycle_ptr(target) };
    let issuer = life.mint_system_launch_issuer(SystemLaunchIssuerScope {
                checked_source: None,
        owner: assembler_start.process, workspace: assembler_start.context.workspace,
        abi_revision: KERNEL_ABI_REVISION, execution_class: ExecutionClass::NativeRv64Integer,
        deadline: AbsoluteDeadline::new(2_000, 9), child_budget: 1,
        draft_budget: 1, resource_budget: 1,
    }).unwrap();
    // Only this legacy three-root fixture needs a finite Host audit admission.
    // Canonical SYSTEM9 instead retains the AuditStream activated by its real Boot path.
    let active = unsafe { &*Runtime::boot_generation_ptr(target) }
        .active_ready_mm_pager_owner().unwrap();
    crate::invocation::InvocationAuthority::new(
        unsafe { &mut *Runtime::invocations_ptr(target) },
        unsafe { &mut *Runtime::waits_ptr(target) },
    ).bind_generation_audit_admission(active.generation(), 64).unwrap();
    let (prepared, authority, backings) = unsafe {
        prepare_runtime_ordinary_child_pages_for_test(
            target,
            assembler_start,
            issuer,
            false,
            image_pages,
            1,
        )
    };
    let life = unsafe { &mut *Runtime::lifecycle_ptr(target) };
    let control = unsafe { &*Runtime::memory_control_ptr(target) };
    let fault = unsafe { &mut *Runtime::fault_ptr(target) };
    let objects = unsafe { &mut *Runtime::objects_ptr(target) };
    let assembler = assembler_start.process;
    let permit = life.handles(assembler).unwrap().resolve(prepared.permit,
        HandleType::StartPermit, Rights::NONE).unwrap().object;
    let space = life.ordinary_start_permit_retained_space(permit).unwrap().unwrap();
    let object = ObjectRef::new(HandleType::AddressSpace, space.slot, space.generation).unwrap();
    let (key, lease) = control.ordinary_address_space_owner(object).unwrap().unwrap();
    let process = life.handles(assembler).unwrap().resolve(prepared.process,
        HandleType::Process, Rights::NONE).unwrap().object;
    let plan = match life.preflight_ordinary_owned_start_commit(assembler, prepared.permit,
        objects, Deadline::new(1_002, 9)).unwrap() {
        OrdinaryStartCommitAttempt::Commit(plan) => plan,
        OrdinaryStartCommitAttempt::FailurePending(_) => panic!("fresh original creator commits"),
    };
    let views = life.preflight_ordinary_start_views(&plan, lease, key, fault).unwrap().unwrap();
    let fact = life.commit_ordinary_owned_start_with(assembler, prepared.permit, plan,
        |_| fault.commit_publish_ordinary_initial_views(views));
    assert_eq!(fact.process, process);
    assert_eq!(control.preflight_ordinary_execution_owner(life, &fact, active),
        Ok(crate::memory_control::MemoryControlPhase::Active));
    (fact, prepared.permit, authority, backings)
}

/// Stop at the original StartPrepare, retaining the same five physical backing owners.
/// The caller must deliver the actual Permit before exercising a different owner.
/// # Safety
/// The stable allocation and inactive-only backing closure contract above still apply.
pub(crate) unsafe fn prepare_runtime_ordinary_child_for_test<PUB>(
    target: *mut crate::production_runtime::ProductionRuntimeAuthority<PUB>,
    assembler_start: StartFact,
    issuer: ObjectRef,
    intrinsic_wait: bool,
) -> (PreparedLaunch, ObjectRef, impl FnOnce())
where
    PUB: ProcessPublicationAccess
        + ProcessHandleTableAccess<{ crate::capability::MAX_HANDLES_PER_PROCESS }>,
{
    unsafe {
        prepare_runtime_ordinary_child_pages_for_test(
            target,
            assembler_start,
            issuer,
            intrinsic_wait,
            1,
            1,
        )
    }
}

/// Same genuine creator/MC/IPC fixture, narrowing within the unchanged machine's
/// staged ceiling (16). Existing callers keep their original child ceiling of one.
pub(crate) unsafe fn prepare_runtime_ordinary_staged_child_for_test<PUB>(
    target: *mut crate::production_runtime::ProductionRuntimeAuthority<PUB>,
    assembler_start: StartFact,
    issuer: ObjectRef,
) -> (PreparedLaunch, ObjectRef, impl FnOnce())
where PUB: ProcessPublicationAccess
    + ProcessHandleTableAccess<{ crate::capability::MAX_HANDLES_PER_PROCESS }>,
{
    prepare_runtime_ordinary_child_pages_for_test(target, assembler_start, issuer, true, 1, 3)
}

unsafe fn prepare_runtime_ordinary_child_pages_for_test<PUB>(
    target: *mut crate::production_runtime::ProductionRuntimeAuthority<PUB>,
    assembler_start: StartFact,
    issuer: ObjectRef,
    intrinsic_wait: bool,
    image_pages: u64,
    staged_ceiling: u32,
) -> (PreparedLaunch, ObjectRef, impl FnOnce())
where PUB: ProcessPublicationAccess
    + ProcessHandleTableAccess<{ crate::capability::MAX_HANDLES_PER_PROCESS }>,
{
    use crate::production_runtime::ProductionRuntimeAuthority as Runtime;
    use crate::objects::SealedCacheAction as CacheAction;
    use shared::memory_service::{MmOrdinaryPreparedMetadata, MmOrdinaryState};
    use shared::kernel_abi::MemoryControlAddressSpaceIdentity;
    use shared::startup_abi::{StartupDataView, STARTUP_ABI_REVISION, STARTUP_ARG_RECORD_BYTES,
        STARTUP_DATA_FLAG_NO_ENVIRONMENT, STARTUP_DATA_HEADER_BYTES, STARTUP_DATA_MAGIC};
    assert!(matches!(image_pages, 1 | 2));
    let page_counts = [1, 1, image_pages, 1, 1];
    let total_pages = (4 + image_pages) as u32;
    let life = unsafe { &mut *Runtime::lifecycle_ptr(target) };
    let control = unsafe { &mut *Runtime::memory_control_ptr(target) };
    let fault = unsafe { &mut *Runtime::fault_ptr(target) };
    let resident = unsafe { &mut *Runtime::resident_ptr(target) }.authority_mut().unwrap();
    let objects = unsafe { &mut *Runtime::objects_ptr(target) };
    let ledger = unsafe { &*Runtime::boot_generation_ptr(target) };
    let active = ledger.active_ready_mm_pager_owner().unwrap();
    let assembler = assembler_start.process;
    assert_eq!(life.start_fact(assembler), Ok(assembler_start));
    let now = Deadline::new(1_002, 9);
    let child = life.derive_system_launch_authority_for_process(assembler, issuer,
        shared::kernel_abi::SystemLaunchNarrowDescriptor {
            assembly_revision: 201, package_instance: 301,
            deadline: AbsoluteDeadline::new(1_900, 9), draft_ceiling: 1, staged_ceiling,
        }, now).unwrap();
    let key = control.validate_retained_ordinary_creator(life, active, assembler, child,
        LaunchOperationId::new(501).unwrap(), None, now).unwrap();
    let space = control.begin_retained_ordinary_creator(life, active, key, assembler, child,
        LaunchOperationId::new(501).unwrap(), now).unwrap().address_space.unwrap();
    // This Host fixture has no connected F2 gateway. Its physical transport
    // identity is an explicit finite input, as in the original genuine creator fixture;
    // the runtime MM/ledger/control and pager authorities below remain the real owners.
    let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
    let pager = {
        let endpoints = EndpointAuthority::new(unsafe { &mut *Runtime::endpoints_ptr(target) },
            unsafe { &mut *Runtime::waits_ptr(target) });
        crate::boot_runtime::authorize_ready_ordinary_pager_binding(
            ledger, life, control, &endpoints, active, key, now).unwrap()
    };
    let state = Rc::new(RefCell::new(State::new()));
    let mut private_gateway = BootResidentGatewayAdapter::<_, 1>::for_test(
        Transport(state.clone()), active.generation(), 9);
    private_gateway.hivebase_workspace = Some(workspace);
    let (mut output_gateway, physical) = crate::objects::source_death_fixture_gateway(active.generation(), workspace);
    physical.borrow_mut().unique_operation_backing = true;
    // Canonical order is entry, StartupData, image, zero, stack. Stack's low
    // guard is the first page of the exact window used by the seal below.
    let bases = [0x7100_0000, 0x7200_0000, 0x7300_0000,
        0x7400_0000, 0x7000_1000];
    let mut ids = [None; 5];
    let mut creations = [None; 5];
    let mut resolved = std::vec::Vec::new();
    let mut private_requests = [None; 5];
    let mut private_bodies = [[None; 2]; 5];
    let mut startup = [0u8; 4096];
    startup[..8].copy_from_slice(&STARTUP_DATA_MAGIC);
    startup[8..10].copy_from_slice(&STARTUP_ABI_REVISION.to_le_bytes());
    startup[10..12].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u16).to_le_bytes());
    startup[12..16].copy_from_slice(&STARTUP_DATA_FLAG_NO_ENVIRONMENT.to_le_bytes());
    startup[16..20].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u32).to_le_bytes());
    startup[24..26].copy_from_slice(&(STARTUP_ARG_RECORD_BYTES as u16).to_le_bytes());
    startup[28..32].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u32).to_le_bytes());
    startup[32..36].copy_from_slice(&(STARTUP_DATA_HEADER_BYTES as u32).to_le_bytes());
    startup[40..56].fill(0xc3);
    assert!(StartupDataView::parse(&startup[..STARTUP_DATA_HEADER_BYTES]).is_ok());
    for slot in [4, 3, 2, 1, 0] {
        if slot < 2 {
            let bytes = if slot == 1 { startup } else { [0x13; 4096] };
            let spec = crate::memory_control::ordinary_output::OrdinaryOutputSpec {
                canonical_slot: slot, execute: slot == 0, ..retained_output_page_spec(&bytes)
            };
            let id = control.prepare_retained_ordinary_output(life, objects, active, key,
                assembler, child, LaunchOperationId::new(501).unwrap(), now, workspace, spec).unwrap();
            let creation = objects.ordinary_output_creation(id).unwrap();
            objects
                .drive_ordinary_output(
                    id,
                    creation.owner,
                    CacheAction::Provision,
                    resident,
                    &mut output_gateway,
                )
                .unwrap();
            control
                .settle_ordinary_output_prepare_barrier(objects, id)
                .unwrap();
            objects
                .drive_ordinary_output(
                    id,
                    creation.owner,
                    CacheAction::Write {
                        page_index: 0,
                        bytes: &bytes,
                    },
                    resident,
                    &mut output_gateway,
                )
                .unwrap();
            objects
                .drive_ordinary_output(
                    id,
                    creation.owner,
                    CacheAction::Seal,
                    resident,
                    &mut output_gateway,
                )
                .unwrap();
            resolved.push((
                slot,
                0,
                resident.cache_backing(creation.residency, 0).unwrap().0,
            ));
            ids[slot] = Some(id);
            creations[slot] = Some(creation);
        } else {
            let kind = match slot {
                2 => OrdinaryPrivateKind::PrivateImage,
                3 => OrdinaryPrivateKind::ZeroedPrivate,
                4 => OrdinaryPrivateKind::Stack { guard_low_pages: 1, guard_high_pages: 1 },
                _ => unreachable!(),
            };
            let spec = OrdinaryPrivateSpec {
                canonical_slot: slot,
                base: bases[slot],
                pages: page_counts[slot],
                kind,
                security_class: shared::memory_security::MemorySecurityClass::Ordinary,
            };
            control
                .prepare_retained_ordinary_private(life, active, key, now, workspace, spec)
                .unwrap();
            for _ in 0..4 {
                control.drive_retained_ordinary_private_transaction(life, &mut private_gateway,
                    active, key, slot, now).unwrap();
            }
            for page_index in 0..page_counts[slot] {
                control
                    .materialize_retained_ordinary_private_page(
                        life,
                        resident,
                        &mut private_gateway,
                        active,
                        key,
                        slot,
                        now,
                    )
                    .unwrap();
                let original = control
                    .ordinary_private_test_state(active, key, slot)
                    .unwrap();
                assert_eq!(original.3, page_index);
                let page = original.4.unwrap();
                let backing = original.5.unwrap();
                if slot == 3 {
                    assert_eq!(
                        control.snapshot_ordinary_private_page_for_test(
                            life,
                            active,
                            key,
                            slot,
                            now,
                            &[0xff; 4096]
                        ),
                        Err(KernelStatus::OperationDenied)
                    );
                    control
                        .prepare_retained_ordinary_zero_page(life, active, key, slot, now)
                        .unwrap();
                    assert!(control
                        .ordinary_private_test_intent()
                        .unwrap()
                        .1
                        .iter()
                        .all(|byte| *byte == 0));
                } else {
                    let bytes = [0x90 + slot as u8; 137];
                    control
                        .snapshot_ordinary_private_page_for_test(
                            life, active, key, slot, now, &bytes,
                        )
                        .unwrap();
                }
                let initialized_bytes = *control.ordinary_private_test_intent().unwrap().1;
                private_bodies[slot][page_index as usize] = Some(initialized_bytes);
                for _ in 0..2 {
                    control
                        .drive_retained_ordinary_private_init(
                            life,
                            resident,
                            &mut private_gateway,
                            active,
                            key,
                            slot,
                            now,
                        )
                        .unwrap();
                }
                assert_eq!(
                    resident.source(page),
                    Some(ResidentPageSource::OwnedInitialized)
                );
                assert_eq!(
                    resident.ordinary_private_backing_for_test(page),
                    Some((backing.guest_physical_address, backing.lease_epoch))
                );
                assert_eq!(
                    state
                        .borrow()
                        .page(original.1.operation_id, page_index)
                        .bytes,
                    initialized_bytes
                );
                resolved.push((
                    slot,
                    page_index,
                    vm::ResolvedResidentPage::new(page, backing.guest_physical_address).unwrap(),
                ));
                private_requests[slot] = Some((original.0, original.1));
            }
        }
    }
    assert_eq!(resolved.len(), total_pages as usize);
    for (index, (_, _, page)) in resolved.iter().enumerate() {
        assert!(resolved[..index]
            .iter()
            .all(|(_, _, other)| other.resident_id() != page.resident_id()
                && other.gpa_for_authority() != page.gpa_for_authority()));
    }
    let placements = [(0, bases[0]), (1, bases[1]), (2, bases[2]), (3, bases[3]), (4, bases[4])];
    control.prepare_retained_ordinary_initial_layout(life, fault,
        objects, active, key, &placements, pager, now).unwrap();
    let mut records = [None; MAX_LAYOUT_MAPPINGS];
    let AddressSpaceSlot::Building { initial_reservations, root, .. } =
        life.address_spaces[space.slot as usize] else { panic!() };
    for slot in 0..5 {
        let InitialMappingReservation::RetainedPrepared { record, .. } = initial_reservations[slot]
            else { panic!() };
        records[slot] = Some(record);
    }
    let seal = InitialLayoutSeal {
        generation: 9, launch_operation: LaunchOperationId::new(501).unwrap(),
        assembly_revision: AssemblyRevision::new(201).unwrap(),
        mapping_set_digest: testutil::layout_mapping_digest(&records),
        pager: InitialPagerMode::ServicePager(pager), startup_abi_revision: STARTUP_ABI_REVISION,
        startup_mapping: Some(records[1].unwrap().id), startup_data_offset: 0,
        startup_data_bytes: STARTUP_DATA_HEADER_BYTES as u32, env_mapping: None, boot_import_window: None,
        layout_window_start: bases[4] - vm::PAGE_SIZE, layout_window_end: 0x7500_0000,
        layout_generation: records[0].unwrap().generation, entropy_quality: 0,
        ordinary_bulk_windows: [None; shared::memory_control_ordinary::MAX_ORDINARY_INITIAL_BULK_WINDOWS],
    };
    for slot in 0..5 {
        for page_index in 0..page_counts[slot] {
            control
                .prepare_retained_ordinary_initial_layout_page(
                    life, fault, resident, objects, active, key, slot, page_index, now,
                )
                .unwrap();
            assert_eq!(
                life.vm
                    .query_perms(root, bases[slot] + page_index * vm::PAGE_SIZE),
                Ok(None)
            );
        }
    }
    let object = control.seal_retained_ordinary_initial_layout(life, fault,
        resident, objects, active, key, seal, now).unwrap();
    assert_eq!(control.with_retained_ordinary_creator(object, |_, _, _| Ok(())),
        Err(KernelStatus::WrongState), "MM custody cannot acquire the mechanical AS owner lane");
    assert_eq!(control.retire_closed_ordinary_address_space(object), Err(KernelStatus::WouldBlock));
    assert!(control.next_ordinary_address_space_cleanup().is_none());
    let metadata = MmOrdinaryPreparedMetadata {
        creator_key: key,
        address_space: MemoryControlAddressSpaceIdentity::new(space.slot, space.generation).unwrap(),
        seal_generation: seal.generation, layout_generation: seal.layout_generation,
        start_words: [301, 501, 201,
            u64::from(KERNEL_ABI_REVISION) | ((ExecutionClass::NativeRv64Integer as u64) << 32),
            records[0].unwrap().id.raw(), 0, records[4].unwrap().id.raw(), 4096 - 16, 0, 0, 0],
    };
    metadata.validate().unwrap();

    let provider = active.start().process;
    let identities = RealActorSnapshots([life.sealed_caller(assembler).unwrap(),
        life.sealed_caller(provider).unwrap()]);
    let grant = |rights, revocation| GrantCeiling::new(GrantBounds::new(rights,
        Deadline::new(1_900, 9), 16, 1), revocation);
    let metadata_object = objects.mint_buffer(&metadata.encode().unwrap()).unwrap();
    let as_grant = grant(Rights::NONE, control.ordinary_address_space_revocation(object).unwrap());
    let metadata_grant = grant(BUFFER_READ, objects.current_revocation(metadata_object).unwrap());
    let (as_handle, metadata_handle, expected_as, expected_metadata) = {
        let table = life.publication.handles_mut(provider.slot as usize);
        let as_handle = table.issue(object, as_grant).unwrap();
        let metadata_handle = table.issue(metadata_object, metadata_grant).unwrap();
        (as_handle, metadata_handle, *table.resolve(as_handle, HandleType::AddressSpace, Rights::NONE).unwrap(),
            *table.resolve(metadata_handle, HandleType::Buffer, BUFFER_READ).unwrap())
    };
    let arena = unsafe { &mut *Runtime::endpoints_ptr(target) };
    let waits = unsafe { &mut *Runtime::waits_ptr(target) };
    let invocations = unsafe { &mut *Runtime::invocations_ptr(target) };
    let replies = unsafe { &mut *Runtime::replies_ptr(target) };
    let (endpoint, caller_endpoint, provider_endpoint) = {
        let mut owner = EndpointAuthority::new(&mut *arena, &mut *waits);
        let endpoint = owner.create_unpublished(provider, 2).unwrap();
        let revocation = owner.current_revocation(endpoint).unwrap();
        owner.publish_fixture(endpoint, provider, EndpointPublication {
            package_instance_id: [active.start().context.package_instance.raw(), 0],
            workspace_id: [active.start().context.workspace.workspace.raw(), 0],
            interface_id: [5, 6], interface_revision: 3, operation_set_id: 7, invocation_policy_id: 8,
        }).unwrap();
        let (caller, mm) = life.live_tables_mut(assembler, provider).unwrap();
        let receive = mm.issue(endpoint, grant(ENDPOINT_RECEIVE, revocation)).unwrap();
        owner.retain(endpoint).unwrap();
        let invoke = caller.issue(endpoint, grant(ENDPOINT_INVOKE, revocation)).unwrap();
        (endpoint, invoke, receive)
    };
    let mut ipc = IpcAuthority::new(&mut *arena, &mut *invocations, &mut *replies, &mut *waits);
    let mut router = LeaseReplyObjects { control: &mut *control, objects: &mut *objects, address_space: object,
        transfer: None, published: None, released: false };
    let (invocation, observer, reply) = {
        let (caller, mm) = life.live_tables_mut(assembler, provider).unwrap();
        let started = ipc.invoke_start(caller, mm, &mut router, &OwnerTransferPolicy, &identities,
            InvokeStartRequest { caller: assembler, endpoint: caller_endpoint,
                request: InvocationRequest { expected_interface_revision: 3, operation: OperationId(42),
                    inline_count: 1, inline: [0xcafe, 0], descriptor_word_count: 0,
                    descriptor_words: [0; shared::kernel_abi::MAX_DESCRIPTOR_WORDS as usize], attachment_count: 0 },
                descriptor: RawHandle::INVALID, deadline: Deadline::new(1_800, 9),
                invocation_revocation: RevocationStamp::new(30, 70),
            }, now).unwrap();
        let invocation = caller.resolve(started.invocation, HandleType::Invocation, Rights::NONE).unwrap().object;
        caller.close(caller_endpoint, &mut ipc.object_router(&mut router)).unwrap();
        let ReceiveResult::Delivered { reply, .. } = ipc.receive(mm, &mut router, provider_endpoint,
            provider, now, RevocationStamp::new(40, 70)).unwrap() else { panic!() };
        mm.close(provider_endpoint, &mut ipc.object_router(&mut router)).unwrap();
        (invocation, started.invocation, reply)
    };
    router.transfer = Some(router.control.preflight_ordinary_address_space_transfer(life, active,
        key, assembler_start, invocation, metadata, now).unwrap());
    let descriptor_object = router.objects.mint_buffer(&transfer_descriptor(as_handle,
        metadata_handle, expected_metadata)).unwrap();
    let descriptor_grant = grant(BUFFER_READ, router.objects.current_revocation(descriptor_object).unwrap());
    let descriptor = life.publication.handles_mut(provider.slot as usize).issue(descriptor_object, descriptor_grant).unwrap();
    let delivered = {
        let (caller, mm) = life.live_tables_mut(assembler, provider).unwrap();
        let mut attempt = ipc.prepare_reply_attempt(mm, caller, &mut router, reply, ReplyRequest {
            provider, now, provider_status: 0, inline: [key, MmOrdinaryState::Prepared as u64],
            descriptor, attachment_count: 2,
        }).unwrap();
        crate::capability::preflight_exact_result_move_pair(mm, caller, invocation,
            [(as_handle, expected_as), (metadata_handle, expected_metadata)]).unwrap();
        ipc.revalidate_reply_attempt(mm, caller, &attempt).unwrap();
        ipc.commit_reply_preterminal(mm, caller, &mut router, &mut attempt);
        assert_eq!(router.published, Some(invocation));
        let committed = ipc.commit_reply_terminal(mm, caller, &mut router, attempt);
        assert_eq!(committed.invocation_status, KernelStatus::Success);
        let result = ipc.take_result(caller, &mut router, observer, now).unwrap();
        assert_eq!(result.delivery_status, KernelStatus::Success);
        assert_eq!(result.attachment_count, 2);
        assert_eq!(caller.resolve(result.attachments[0], HandleType::AddressSpace, Rights::NONE).unwrap().object, object);
        caller.close(result.attachments[1], &mut router).unwrap();
        ipc.close_invocation_handle(caller, &mut router, observer).unwrap();
        mm.close(descriptor, &mut router).unwrap();
        result.attachments[0]
    };
    drop(router);
    drop(ipc);
    // Remove only the temporary fixture endpoint, preserving the canonical MM roster.
    let mut endpoint_owner = EndpointAuthority::new(arena, waits);
    let death = endpoint_owner.provider_died(endpoint, provider).unwrap();
    assert_eq!(death.count(), 0);
    assert!(death.wakes.as_slice().is_empty());
    drop(endpoint_owner);
    let prepared = if intrinsic_wait {
        Runtime::start_prepare_ordinary_creator_with_wait_source(life, waits, assembler,
            child, &metadata.start_words, delivered, now)
    } else {
        life.start_prepare_ordinary_creator(assembler, child, &metadata.start_words, delivered, now)
    }.unwrap();
    let authority = life.handles(assembler).unwrap().resolve(child,
        HandleType::LaunchAuthority, Rights::NONE).unwrap().object;
    let process = life.handles(assembler).unwrap().resolve(prepared.process,
        HandleType::Process, Rights::NONE).unwrap().object;
    (prepared, authority, move || {
        // Retain the original raw allocation and both original HS namespaces. No World,
        // replacement lease, copied owner table or synthetic release receipt participates.
        let life = unsafe { &mut *Runtime::lifecycle_ptr(target) };
        assert!(life.execution_inactive());
        let exit = life.termination_fact(process).unwrap().exit;
        let control = unsafe { &mut *Runtime::memory_control_ptr(target) };
        let resident = unsafe { &mut *Runtime::resident_ptr(target) }.authority_mut().unwrap();
        let objects = unsafe { &mut *Runtime::objects_ptr(target) };
        control.with_retained_ordinary_creator(object, |control, held_key, lease| {
            assert_eq!(held_key, key);
            assert_eq!(lease.address_space_cleanup_exit(), Some((process, exit)));
            assert_eq!(life.ordinary_creator_progress(lease),
                Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: total_pages }));
            for slot in 0..2 {
                objects.close_ordinary_output(ids[slot].unwrap(), creations[slot].unwrap().owner)?;
            }
            for slot in 2..5 {
                MemoryControlAuthority::begin_ordinary_private_owner_close(lease, life, resident, slot)?;
            }
            let mut finished = std::vec![false; resolved.len()];
            let mut lost_reply = false;
            for remaining in (0..total_pages).rev() {
                let page = life.next_ordinary_creator_scrub(lease, resident)?.unwrap().page();
                let index = resolved.iter().position(|(_, _, entry)| entry.resident_id() == page).unwrap();
                let (slot, _, _) = resolved[index];
                assert!(!finished[index]);
                if slot < 2 {
                    let id = ids[slot].unwrap();
                    let owner = creations[slot].unwrap().owner;
                    objects.release_ordinary_output_cache(id, owner, resident, &mut output_gateway).unwrap();
                    let released = objects.released_ordinary_output(id, owner)?;
                    life.commit_ordinary_output_cache_release(lease, resident, page, &released)?;
                    objects.drive_ordinary_output(id, owner, CacheAction::Close, resident, &mut output_gateway).unwrap();
                    control.retire_ordinary_output_owner(life, objects, lease, key, slot, id)?;
                } else {
                    assert_eq!(life.ordinary_creator_private_release_slot(lease, resident, page), Ok(Some(slot)));
                    for _ in 0..3 {
                        if lease.ordinary_private_preserve_released(slot).is_ok() { break; }
                        let OrdinaryPrivateCleanupStep::Transaction { action, request } =
                            MemoryControlAuthority::ordinary_private_owner_cleanup_step(lease, resident, slot)?
                            else { panic!("original Preserve Release must precede D130 cursor commit") };
                        let receipt = private_gateway.exchange_ordinary_initial_stack_cleanup(action, request).unwrap();
                        MemoryControlAuthority::commit_ordinary_private_owner_cleanup_step(lease, resident, slot, receipt)
                            .unwrap_or_else(|(status, _)| panic!("same original Release: {status:?}"));
                    }
                    let released = lease.ordinary_private_preserve_released(slot)?;
                    life.commit_ordinary_private_preserve_release(lease, resident, page, &released)?;
                    // Preserve ACK retires the window's RP identities: close every actual
                    // resident in that same window before ACK or finish, including page two.
                    if resolved.iter().enumerate().all(|(other, (window, _, _))|
                        *window != slot || other == index || finished[other]) {
                    while let OrdinaryPrivateCleanupStep::Transaction { action, request } =
                        MemoryControlAuthority::ordinary_private_owner_cleanup_step(lease, resident, slot)?
                    {
                        let mut receipt = private_gateway.exchange_ordinary_initial_stack_cleanup(action, request).unwrap();
                        if !lost_reply && matches!(action,
                            shared::workspace_memory_gateway::WorkspaceMemoryAction::Release
                                | shared::workspace_memory_gateway::WorkspaceMemoryAction::Acknowledge) {
                            let held_exit = lease.address_space_cleanup_exit();
                            let held_progress = life.ordinary_creator_progress(lease)?;
                            drop(receipt); // HS applied the real operation; its response is lost.
                            let OrdinaryPrivateCleanupStep::Transaction { action: retry_action, request: retry_request } =
                                MemoryControlAuthority::ordinary_private_owner_cleanup_step(lease, resident, slot)?
                                else { panic!("unknown response must retain its original cleanup transaction") };
                            assert_eq!((retry_action, retry_request), (action, request));
                            assert_eq!(lease.address_space_cleanup_exit(), held_exit);
                            assert_eq!(life.ordinary_creator_progress(lease)?, held_progress);
                            receipt = private_gateway.exchange_ordinary_initial_stack_cleanup(action, request).unwrap();
                            lost_reply = true;
                        }
                        MemoryControlAuthority::commit_ordinary_private_owner_cleanup_step(lease, resident, slot, receipt)
                            .unwrap_or_else(|(status, _)| panic!("same original terminal/ACK: {status:?}"));
                    }
                    control.finish_ordinary_private_owner_close(lease, resident, key, slot)?;
                    }
                }
                finished[index] = true;
                assert_eq!(life.ordinary_creator_progress(lease),
                    Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: remaining }));
            }
            assert!(lost_reply && finished.into_iter().all(|done| done));
            assert!(lease.initial_backings_complete());
            assert!(life.next_ordinary_creator_scrub(lease, resident)?.is_none());
            Ok(())
        }).unwrap();
        for slot in 2..5 {
            for request in [private_requests[slot].unwrap().0, private_requests[slot].unwrap().1] {
                assert_eq!(state.borrow().operation(request).state, S::Acknowledged);
            }
        }
        // The real Runtime finalizer still must close the AS and retire this exact lease.
        assert!(!control.ordinary_creator_retirement_ready());
        assert!(life.completion_record(process).is_err());
        drop((state, physical, private_gateway, output_gateway));
    })
}

// Original Noop World mechanism only: the holder is not authenticated as machine PM,
// and these tests do not stand in for the Runtime's retained MC lease check or D130.
// The original table is moved out solely for World's existing external-table Prepare
// fixture, then restored before every operation under test; no table is cloned.
fn with_pm_loss_mechanism_world(test: impl FnOnce(&mut World, [ObjectRef; 2], [ObjectRef; 2],
    [crate::wait::WaitSourceId; 2], &mut WaitCore<32, 8, 8>,
    Vec<UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>>))
{
    let mut world = World::new(2, 4, 4, 2);
    let owner = world.owner();
    let mut table = core::mem::take(world.authority.publication.handles_mut(owner.slot as usize));
    let mut permits = Vec::new();
    let mut targets = Vec::new();
    let mut views = Vec::new();
    for target in [101, 102] {
        let (_, child) = world.derive(&mut table, target);
        let (prepared, permit, unpublished) = world.prepare(&mut table, child, target);
        permits.push(permit);
        views.push(unpublished);
        targets.push(table.resolve(prepared.process, HandleType::Process, Rights::NONE).unwrap().object);
    }
    *world.authority.publication.handles_mut(owner.slot as usize) = table;
    let mut waits = WaitCore::new();
    for root in &world.roots {
        waits.bind_thread(ThreadKey::new(root.thread.slot, root.thread.generation).unwrap()).unwrap();
    }
    let sources = [waits.create_source().unwrap(), waits.create_source().unwrap()];
    for (permit, source) in permits.iter().copied().zip(sources) {
        assert!(waits.publish_readiness(source, shared::kernel_abi::START_PERMIT_READY_COMMIT_ELIGIBLE)
            .unwrap().as_slice().is_empty());
        world.authority.bind_ordinary_start_permit_wait_source(permit, source, &waits).unwrap();
    }
    test(&mut world, permits.try_into().unwrap(), targets.try_into().unwrap(), sources, &mut waits, views)
}

#[test]
fn pm_loss_fresh_subset_rejects_late_child_and_source_drift_before_any_effect() {
    for case in 0..17 {
        with_pm_loss_mechanism_world(|world, permits, targets, sources, waits, mut views| {
        let owner = world.owner();
        if case == 12 || case == 13 {
            let terminal = world.authority.preflight_ordinary_start_permit_wait_terminal(permits[0], waits).unwrap();
            if case == 12 {
                let raw = world.authority.handles(owner).unwrap()
                    .unique_occupied_handle_for_object(permits[0]).unwrap().unwrap().0;
                let OrdinaryStartCommitAttempt::FailurePending(pending) =
                    world.authority.preflight_ordinary_owned_start_commit(owner, raw,
                        &mut Objects, Deadline::new(91, 3)).unwrap() else { panic!() };
                world.authority.commit_ordinary_start_failed_attempt(pending);
            } else {
                let mut table = core::mem::take(world.authority.publication.handles_mut(owner.slot as usize));
                world.stage_self(&mut table, permits[0], 0).unwrap();
                world.commit(&mut table, permits[0], views.remove(0));
                *world.authority.publication.handles_mut(owner.slot as usize) = table;
            }
            let mut wakes = crate::wait::WakeBatch::new();
            world.authority.commit_ordinary_start_permit_wait_terminal(waits, terminal, &mut wakes);
            assert!(wakes.as_slice().is_empty());
        }
        let mut proof = MaybeUninit::<PreparedOrdinaryPmPreparedChildren>::uninit();
        unsafe { world.authority.preflight_ordinary_pm_prepared_children_into(
            owner, &waits, proof.as_mut_ptr()).unwrap(); }
        assert_eq!(unsafe { proof.assume_init_ref() }.len(), if case == 12 || case == 13 { 1 } else { 2 });
        match case {
            1 => match &mut world.authority.processes[targets[1].slot as usize] {
                ProcessSlot::Prepared { permit, .. } => *permit = Some(permits[0]),
                _ => unreachable!(),
            },
            2 => {
                let ProcessSlot::Prepared { image, .. } = world.authority.processes[targets[1].slot as usize]
                    else { unreachable!() };
                match &mut world.authority.address_spaces[image.address_space.slot as usize] {
                    AddressSpaceSlot::DraftBound { process, .. } => *process = owner,
                    _ => unreachable!(),
                }
            }
            3 => {
                let mut table = core::mem::take(world.authority.publication.handles_mut(owner.slot as usize));
                world.stage_self(&mut table, permits[1], 0).unwrap();
                *world.authority.publication.handles_mut(owner.slot as usize) = table;
            }
            4 => {
                assert!(waits.destroy_source(sources[1]).unwrap().as_slice().is_empty());
                let replacement = waits.create_source().unwrap();
                assert_eq!(replacement.slot, sources[1].slot);
                assert_ne!(replacement.generation, sources[1].generation);
            }
            5 => { world.authority.publication.handles_mut(owner.slot as usize)
                .issue(ObjectRef::new(HandleType::Buffer, 7, 1).unwrap(),
                    transfer_grant(Rights::NONE, RevocationStamp::new(11, 9))).unwrap(); }
            6 => match &mut world.authority.permits[permits[1].slot as usize] {
                PermitSlot::Prepared { ordinary_wait_source, .. } => *ordinary_wait_source = Some(sources[0]),
                _ => unreachable!(),
            },
            7 => {
                for permit in permits {
                    let PermitSlot::Prepared { authority, .. } = world.authority.permits[permit.slot as usize]
                        else { unreachable!() };
                    world.authority.set_authority_revocation_epoch(authority, 1).unwrap();
                }
            }
            8 => world.authority.close_system_launch_issuer(world.issuer).unwrap(),
            9 => {
                let ProcessSlot::Prepared { image, .. } = world.authority.processes[targets[1].slot as usize]
                    else { unreachable!() };
                match &mut world.authority.threads[image.thread.slot as usize] {
                    ThreadSlot::Created { process, .. } => *process = owner,
                    _ => unreachable!(),
                }
            }
            10 => world.authority.publication.handles_mut(owner.slot as usize).commit_pin_start_permit(permits[1]),
            11 => { assert!(waits.publish_readiness(sources[1],
                shared::kernel_abi::START_PERMIT_READY_COMMIT_ELIGIBLE).unwrap().as_slice().is_empty()); }
            14 => {
                let table = world.authority.publication.handles_mut(owner.slot as usize);
                let grant = transfer_grant(Rights::NONE, RevocationStamp::new(11, 9));
                let raw = table.issue(ObjectRef::new(HandleType::Buffer, 7, 1).unwrap(), grant).unwrap();
                crate::capability::prepare_request_attachments_same(table,
                    &[TransferRequest { source: raw, mode: TransferMode::Move, requested: grant.bounds }],
                    ObjectRef::new(HandleType::Invocation, 0, 1).unwrap(), &mut Objects,
                    Deadline::new(50, 3)).unwrap();
            }
            15 => match &mut world.authority.permits[permits[1].slot as usize] {
                PermitSlot::Prepared { coordinator, .. } => *coordinator = Some(owner),
                _ => unreachable!(),
            },
            _ => {}
        }
        let snapshot = |world: &World, waits: &WaitCore<32, 8, 8>| (
            world.authority.handles(owner).unwrap().snapshot_id(), world.usage(),
            targets.map(|p| (world.authority.process_lifecycle(p), world.authority.termination_fact(p))),
            sources.map(|source| waits.source_snapshot(source)),
        );
        let before = snapshot(&world, &waits);
        // N4 now admits this valid staged pair on a newly prepared whole proof.
        // The earlier fresh proof below must still reject the changed source identity.
        if case == 3 {
            let mut staged = MaybeUninit::<PreparedOrdinaryPmPreparedChildren>::uninit();
            unsafe { world.authority.preflight_ordinary_pm_prepared_children_into(
                owner, waits, staged.as_mut_ptr()).unwrap(); }
            assert_eq!(unsafe { staged.assume_init_ref() }.len(), 2);
            assert_eq!(snapshot(&world, &waits), before);
        }
        if [1, 2, 4, 9, 10, 14, 15].contains(&case) {
            let mut rejected = MaybeUninit::<PreparedOrdinaryPmPreparedChildren>::uninit();
            assert!(unsafe { world.authority.preflight_ordinary_pm_prepared_children_into(
                owner, waits, rejected.as_mut_ptr()) }.is_err(),
                "new whole prepare must reject invalid initial state {case}");
            assert_eq!(snapshot(&world, &waits), before);
        }
        let retained_start = world.authority.start_fact(targets[0]);
        let revalidated = world.authority.revalidate_ordinary_pm_prepared_children(
            unsafe { proof.assume_init_ref() },
            if case == 16 { world.roots[0].process } else { owner }, &waits);
        if ![0, 7, 8, 12, 13].contains(&case) {
            assert!(revalidated.is_err(), "negative case {case} must reject before effects");
            assert_eq!(snapshot(&world, &waits), before);
            assert!(targets.iter().all(|p| world.authority.termination_fact(*p).is_err()));
            return;
        }
        revalidated.unwrap();
        world.authority.commit_ordinary_pm_prepared_children(unsafe { proof.assume_init_ref() }, &mut Objects);
        assert_eq!(world.authority.handles(owner).unwrap().snapshot_id(), before.0);
        assert_eq!(world.usage(), before.1, "no outstanding parent draft was refunded");
        for target in targets {
            if (case == 12 || case == 13) && target == targets[0] {
                assert_eq!((world.authority.process_lifecycle(target), world.authority.termination_fact(target)), before.2[0]);
                assert_eq!(world.authority.start_fact(target), retained_start);
                continue;
            }
            let term = world.authority.termination_fact(target).unwrap();
            assert_eq!((term.cause, term.status), (TerminationCause::StartFailed, KernelStatus::ProviderDead as u64));
        }
        });
    }
}

#[test]
fn pm_loss_joint_wait_freezes_holder_and_preserves_survivor_winner_and_exact_terminal_retry() {
    use crate::wait::{WaitSpec, WaitStart, WaitCommit};
    with_pm_loss_mechanism_world(|world, _, targets, sources, waits, _views| {
    let owner = world.owner();
    let holder = world.roots[1];
    let survivor = world.roots[0];
    let specs = [WaitSpec { source: sources[1], interests: shared::kernel_abi::START_PERMIT_READY_TERMINAL,
        observed_sequence: 1, user_key: 0x72 },
        WaitSpec { source: sources[0], interests: shared::kernel_abi::START_PERMIT_READY_TERMINAL,
            observed_sequence: 1, user_key: 0x71 }];
    let mut pending = Vec::new();
    for actor in [holder, survivor] {
        let WaitStart::Prepared(wait) = waits.prepare_wait(
            ThreadKey::new(actor.thread.slot, actor.thread.generation).unwrap(), &specs,
            Deadline::new(90, 3), Deadline::new(50, 3)).unwrap() else { panic!() };
        assert_eq!(waits.commit_wait(wait, Deadline::new(50, 3)), Ok(WaitCommit::Waiting));
        pending.push(wait);
    }
    let mut proof = MaybeUninit::<PreparedOrdinaryPmPreparedChildren>::uninit();
    unsafe { world.authority.preflight_ordinary_pm_prepared_children_into(owner, &waits, proof.as_mut_ptr()).unwrap(); }
    let proof = unsafe { proof.assume_init() };
    let freeze = waits.preflight_freeze_threads_exact(&[
        ThreadKey::new(holder.thread.slot, holder.thread.generation).unwrap()]).unwrap();
    let events: Vec<_> = proof.events().collect();
    let mut batch = waits.preflight_wait_event_batch_after_prepared_freeze::<32, 1>(&events, &freeze).unwrap();
    assert_eq!(batch.wakes().as_slice(), &[pending[1]]);
    let oversized = vec![events[0]; 33];
    assert_eq!(waits.preflight_wait_event_batch_after_prepared_freeze::<32, 1>(
        &oversized, &freeze).err(), Some(KernelStatus::ResourceExhausted));
    // The original exact preview still revalidates after oversized admission rejected.

    world.authority.revalidate_ordinary_pm_prepared_children(&proof, owner, &waits).unwrap();
    waits.revalidate_wait_event_batch_after_prepared_freeze(&batch, &freeze).unwrap();
    world.authority.commit_ordinary_pm_prepared_children(&proof, &mut Objects);
    waits.commit_prepared_freeze_batch(freeze);
    waits.commit_wait_event_batch_in_place(&mut batch);
    let result = waits.take_result(pending[1]).unwrap();
    assert_eq!((result.status, result.spec_index, result.user_key, result.readiness_sequence),
        (KernelStatus::Success, 1, 0x71, u64::MAX));
    assert_eq!(waits.take_result(pending[0]).unwrap().status, KernelStatus::ProcessExiting,
        "the holder keeps its frozen terminal result but is absent from the wake batch");
    for target in targets { assert!(world.authority.termination_fact(target).is_ok()); }
    let replay_freeze = waits.observe_frozen_threads_exact::<1>(&[
        ThreadKey::new(holder.thread.slot, holder.thread.generation).unwrap()]).unwrap();
    let replay = waits.preflight_wait_event_batch_after_prepared_freeze::<32, 1>(&events, &replay_freeze).unwrap();
    assert!(replay.wakes().as_slice().is_empty());
    waits.revalidate_prepared_freeze_batch(&replay_freeze).unwrap();
    waits.revalidate_wait_event_batch_after_prepared_freeze(&replay, &replay_freeze).unwrap();
    let replayed = waits.commit_wait_event_batch(replay);
    assert!(replayed.as_slice().is_empty());
    for source in sources {
        assert_eq!(waits.source_snapshot(source), Ok((u64::MAX, shared::kernel_abi::START_PERMIT_READY_TERMINAL)));
    }
    });
}

// Deliberate captured-lineage corruption for the actual Runtime whole-prepare negative
// control. Changing current LA epoch is a different, valid cleanup case tested above.
impl<const P: usize, const T: usize, const Q: usize, const H: usize,
    const AS: usize, const A: usize,
    PUB: ProcessPublicationAccess + ProcessHandleTableAccess<H>, const V: usize>
    StartCommitAuthority<P, T, Q, H, AS, { A }, PUB, V>
{
    pub(crate) fn drift_pm_loss_retained_permit_epoch_for_test(&mut self, permit: ObjectRef) {
        let slot = self.locate_permit(permit).unwrap();
        match &mut self.permits[slot] {
            PermitSlot::Prepared { revocation_epoch, .. } => *revocation_epoch ^= 1,
            _ => panic!("negative control requires the original fresh permit"),
        }
    }

    /// Deliberately corrupt only the captured observation for the actual Stage negative
    /// control. It cannot mint a grant or run in production.
    pub(crate) fn replace_pm_stage_observation_for_test(&mut self, permit: ObjectRef,
        owner: ObjectRef, handle: RawHandle)
    {
        let slot = self.locate_permit(permit).unwrap();
        match &mut self.permits[slot] {
            PermitSlot::Prepared { ordinary_target: Some(observation), .. } => {
                *observation = OrdinaryTargetProcess { coordinator: owner, handle };
            }
            _ => panic!("negative control retains the original acquired Prepared permit"),
        }
    }

    pub(crate) fn readonly_pm_loss_commit_status_for_test<O: ObjectAccess>(
        &self, owner: ObjectRef, permit: ObjectRef, objects: &mut O, now: Deadline,
    ) -> Result<(), KernelStatus> {
        let table = self.publication.handles(self.locate_process(owner)?);
        self.start_commit_preflight_readonly(table, permit, objects, now).map(|_| ())
            .map_err(|failure| match failure {
                StartCommitPreflightFailure::NoEffect(status)
                | StartCommitPreflightFailure::Terminal(status) => status,
            })
    }

    pub(crate) fn pm_loss_free_authority_generation_for_test(&self, authority: ObjectRef) -> Option<u32> {
        match self.authorities.get(authority.slot as usize)? {
            LaunchAuthoritySlot::Vacant { next_generation } => Some(*next_generation),
            _ => None,
        }
    }
}

// Original Core/Noop World tables only. No M1 PM/current, retained MC, producer,
// Namespace, hardware or Guest delivery is claimed. The temporary external table
// is only World's existing Prepare fixture and is restored before each tested operation.
fn with_owned_staging_mechanism_world(parent_staged: u32,
    test: impl FnOnce(&mut World, &[(PreparedLaunch, ObjectRef, ObjectRef, ObjectRef)],
        &mut crate::objects::ObjectAuthority<4, 480>, [RawHandle; 2], [ObjectRef; 2]))
{
    let mut world = World::new(2, 2, parent_staged, 2);
    let owner = world.owner();
    let mut table = core::mem::take(world.authority.publication.handles_mut(owner.slot as usize));
    let mut children = Vec::new();
    let mut views = Vec::new();
    for target in [101, 102] {
        let mut scope = world.scope(target);
        scope.resource_budget = 3;
        let raw = world.authority.derive_system_launch_authority(&mut table, owner,
            world.issuer, scope, Deadline::new(50, 3)).unwrap();
        let authority = table.resolve(raw, HandleType::LaunchAuthority, Rights::NONE).unwrap().object;
        let (prepared, permit, view) = world.prepare(&mut table, authority, target);
        let process = table.resolve(prepared.process, HandleType::Process, Rights::NONE).unwrap().object;
        children.push((prepared, permit, process, authority));
        views.push(view);
    }
    let mut objects = crate::objects::ObjectAuthority::<4, 480>::new();
    let buffers = [objects.mint_buffer(b"owned Move").unwrap(),
        objects.mint_buffer(b"owned Delegate").unwrap()];
    let sources = buffers.map(|object| table.issue(object,
        transfer_grant(BUFFER_READ, objects.current_revocation(object).unwrap())).unwrap());
    *world.authority.publication.handles_mut(owner.slot as usize) = table;
    test(&mut world, &children, &mut objects, sources, buffers);
    drop(views); // These tests do not publish/reclaim physical fault views or claim Completion.
}

fn owned_staging_self_bounds() -> GrantBounds {
    GrantBounds::new(Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER),
        Deadline::new(85, 3), 4, 0)
}

fn owned_staging_requests(sources: [RawHandle; 2], deadline: u64) -> [TransferRequest; 2] {
    let requested = GrantBounds::new(BUFFER_READ, Deadline::new(deadline, 3), 8, 0);
    [TransferRequest { source: sources[0], mode: TransferMode::Move, requested },
        TransferRequest { source: sources[1], mode: TransferMode::Delegate, requested }]
}

#[test]
fn owned_staging_uses_original_tables_and_publishes_self_move_delegate_once() {
    // pending=0 is not enough: a malformed Prepared table with an Occupied grant is not fresh.
    with_owned_staging_mechanism_world(3, |world, children, objects, _, buffers| {
        let owner = world.owner();
        let (prepared, _, process, authority) = children[0];
        objects.retain(buffers[0]).unwrap();
        world.authority.publication.handles_mut(process.slot as usize).issue(buffers[0],
            transfer_grant(BUFFER_READ, objects.current_revocation(buffers[0]).unwrap())).unwrap();
        let before = (world.authority.handles(owner).unwrap().snapshot_id(),
            world.authority.handles(process).unwrap().snapshot_id(),
            world.authority.authority_usage(authority), world.usage(), objects.buffer_references(buffers[0]));
        assert_eq!(world.authority.handles(process).unwrap().pending(), 0);
        assert_eq!(world.authority.start_stage_ordinary_owned_process_self(owner, prepared.permit,
            1, owned_staging_self_bounds(), Deadline::new(50, 3)), Err(KernelStatus::OperationDenied));
        assert_eq!(before, (world.authority.handles(owner).unwrap().snapshot_id(),
            world.authority.handles(process).unwrap().snapshot_id(),
            world.authority.authority_usage(authority), world.usage(), objects.buffer_references(buffers[0])));
    });
    with_owned_staging_mechanism_world(6, |world, children, objects, sources, buffers| {
        let owner = world.owner();
        let (prepared, permit, process, authority) = children[0];
        assert_eq!(world.authority.start_stage_ordinary_owned_process_self(owner, prepared.permit,
            0, owned_staging_self_bounds(), Deadline::new(50, 3)), Ok(1));
        let PermitSlot::Prepared { lifecycle_epoch, .. } = world.authority.permits[permit.slot as usize]
            else { panic!() };
        let revocation = world.authority.process_revocation(process, lifecycle_epoch).unwrap();
        // Deliberately corrupt the hidden set with a different operation. A count alone is insufficient.
        crate::capability::stage_process_self_initial_handle(
            world.authority.publication.handles_mut(process.slot as usize), children[1].1, 7,
            process, GrantCeiling::new(owned_staging_self_bounds(), revocation)).unwrap();
        let before = (world.authority.handles(owner).unwrap().snapshot_id(),
            world.authority.handles(process).unwrap().snapshot_id(),
            world.authority.authority_usage(authority), world.usage(), buffers.map(|b| objects.buffer_references(b)));
        assert!(world.authority.start_stage_ordinary_owned_handles(owner, prepared.permit,
            &owned_staging_requests(sources, 80), &[1, 2], objects).is_err());
        assert!(world.authority.preflight_ordinary_owned_start_commit(owner, prepared.permit,
            objects, Deadline::new(50, 3)).is_err());
        assert!(world.authority.preflight_ordinary_start_permit_owned_close(owner, prepared.permit,
            KernelStatus::Cancelled).is_err());
        assert_eq!(before, (world.authority.handles(owner).unwrap().snapshot_id(),
            world.authority.handles(process).unwrap().snapshot_id(),
            world.authority.authority_usage(authority), world.usage(), buffers.map(|b| objects.buffer_references(b))));
    });
    with_owned_staging_mechanism_world(3, |world, children, objects, sources, buffers| {
        let owner = world.owner();
        let (prepared, permit, process, authority) = children[0];
        let snapshot = |world: &World, objects: &crate::objects::ObjectAuthority<4, 480>| (
            world.authority.handles(owner).unwrap().snapshot_id(),
            children.iter().map(|(_, _, process, authority)| (
                world.authority.handles(*process).unwrap().snapshot_id(),
                world.authority.authority_usage(*authority))).collect::<Vec<_>>(),
            world.usage(), buffers.map(|buffer| objects.buffer_references(buffer)));
        let before = snapshot(world, objects);
        let raw = prepared.permit.decode().unwrap();
        let bad_owner = ObjectRef::new(HandleType::Process, owner.slot, owner.generation + 1).unwrap();
        let bad_raw = RawHandle::new(raw.slot, raw.generation + 1, HandleType::StartPermit).unwrap();
        let good = owned_staging_self_bounds();
        for (actor, permit, slot, bounds, now) in [
            (bad_owner, prepared.permit, 0, good, Deadline::new(50, 3)),
            (world.roots[0].process, prepared.permit, 0, good, Deadline::new(50, 3)),
            (owner, bad_raw, 0, good, Deadline::new(50, 3)),
            (owner, prepared.permit, 8, good, Deadline::new(50, 3)),
            (owner, prepared.permit, 0, GrantBounds { rights: Rights::from_bits(2), ..good }, Deadline::new(50, 3)),
            (owner, prepared.permit, 0, GrantBounds { operation_budget_ceiling: 0, ..good }, Deadline::new(50, 3)),
            (owner, prepared.permit, 0, GrantBounds { deadline: Deadline::new(91, 3), ..good }, Deadline::new(50, 3)),
            (owner, prepared.permit, 0, good, Deadline::new(85, 3)),
            (owner, prepared.permit, 0, good, Deadline::new(50, 4)),
        ] {
            assert!(world.authority.start_stage_ordinary_owned_process_self(actor, permit,
                slot, bounds, now).is_err());
            assert_eq!(snapshot(world, objects), before);
        }
        assert_eq!(world.authority.start_stage_ordinary_owned_process_self(owner, prepared.permit,
            0, good, Deadline::new(50, 3)), Ok(1));
        assert_eq!(world.authority.handles(process).unwrap().resolve(
            RawHandle::new(0, 1, HandleType::Process).unwrap(), HandleType::Process, Rights::NONE),
            Err(KernelStatus::InvalidHandle));
        assert_eq!(world.authority.handles(owner).unwrap().start_permit_is_coordinator_pinned(permit), Ok(true));
        assert_eq!(world.authority.ordinary_start_permit_retained_space(permit),
            Err(KernelStatus::OperationDenied), "the original fresh-only selector must stay closed");
        let requests = owned_staging_requests(sources, 80);
        let staged = snapshot(world, objects);
        assert!(world.authority.start_stage_ordinary_owned_handles(owner, prepared.permit,
            &[], &[], objects).is_err());
        assert_eq!(snapshot(world, objects), staged);
        for (requests, slots) in [
            (requests, [1, 1]),
            (requests, [1, 8]),
            ([requests[0], TransferRequest { source: RawHandle::INVALID, ..requests[1] }], [1, 2]),
            ([requests[0], requests[0]], [1, 2]),
            ([TransferRequest { mode: TransferMode::Borrow, ..requests[0] }, requests[1]], [1, 2]),
            ([TransferRequest { mode: TransferMode::DelegateExact, ..requests[0] }, requests[1]], [1, 2]),
            ([TransferRequest { requested: GrantBounds { rights: Rights::from_bits(2), ..requests[0].requested }, ..requests[0] }, requests[1]], [1, 2]),
        ] {
            assert!(world.authority.start_stage_ordinary_owned_handles(owner, prepared.permit,
                &requests, &slots, objects).is_err());
            assert_eq!(snapshot(world, objects), staged);
        }
        assert_eq!(world.authority.start_stage_ordinary_owned_handles(owner, prepared.permit,
            &requests, &[1, 2], objects), Ok(3));
        assert!(world.authority.handles(owner).unwrap().resolve(sources[0], HandleType::Buffer, BUFFER_READ).is_err());
        assert_eq!(buffers.map(|buffer| objects.buffer_references(buffer)), [Ok(1), Ok(2)]);
        let full = snapshot(world, objects);
        assert_eq!(world.authority.start_stage_ordinary_owned_process_self(owner, prepared.permit,
            3, good, Deadline::new(50, 3)), Err(KernelStatus::ResourceExhausted));
        assert_eq!(snapshot(world, objects), full);
        assert_eq!(world.authority.start_stage_ordinary_owned_process_self(owner, children[1].0.permit,
            0, good, Deadline::new(50, 3)), Err(KernelStatus::ResourceExhausted));
        assert_eq!(snapshot(world, objects), full, "parent staged capacity rejects without changing either child");
        let OrdinaryStartCommitAttempt::Commit(plan) = world.authority.preflight_ordinary_owned_start_commit(
            owner, prepared.permit, objects, Deadline::new(50, 3)).unwrap() else { panic!("valid original stage must commit") };
        let fact = world.authority.commit_ordinary_owned_start_with(owner, prepared.permit, plan, |_| {});
        assert_eq!(world.authority.start_fact(process), Ok(fact));
        let target = world.authority.handles(process).unwrap();
        assert_eq!((target.pending(), target.occupied()), (0, 3));
        for (slot, object, kind, bounds) in [(0, process, HandleType::Process, good),
            (1, buffers[0], HandleType::Buffer, requests[0].requested),
            (2, buffers[1], HandleType::Buffer, requests[1].requested)] {
            let cap = target.resolve(RawHandle::new(slot, 1, kind).unwrap(), kind, bounds.rights).unwrap();
            assert_eq!(cap.object, object);
            assert_eq!(cap.grant.bounds, bounds);
        }
        assert_eq!(world.authority.handles(owner).unwrap().start_permit_is_coordinator_pinned(permit), Ok(false));
        assert_eq!(world.authority.authority_usage(authority), Ok((0, 0)));
        assert_eq!(world.usage().2, 0);
        let committed = snapshot(world, objects);
        let OrdinaryStartCommitAttempt::Commit(replay) = world.authority.preflight_ordinary_owned_start_commit(
            owner, prepared.permit, objects, Deadline::new(50, 3)).unwrap() else { panic!("original cached fact") };
        assert_eq!(replay.committed_fact(), Some(fact));
        assert_eq!(world.authority.commit_ordinary_owned_start_with(owner, prepared.permit, replay, |_| {}), fact);
        assert_eq!(snapshot(world, objects), committed);
        let close = world.authority.preflight_ordinary_start_permit_owned_close(owner,
            prepared.permit, KernelStatus::Cancelled).unwrap();
        assert!(world.authority.commit_ordinary_start_permit_owned_close(close, objects).is_none());
        assert_eq!(world.authority.start_fact(process), Ok(fact));
        assert_eq!(world.authority.handles(process).unwrap().occupied(), 3);
        assert_eq!(buffers.map(|buffer| objects.buffer_references(buffer)), [Ok(1), Ok(2)]);
        assert_eq!(world.authority.authority_usage(authority), Ok((0, 0)));
        assert_eq!(world.usage().2, 0);
    });
}

#[test]
fn owned_staging_close_and_commit_failure_restore_exact_sources_without_draft_refund() {
    for mode in 0..4 {
        with_owned_staging_mechanism_world(6, |world, children, objects, sources, buffers| {
            let owner = world.owner();
            let (prepared, permit, process, authority) = children[0];
            let original = *world.authority.handles(owner).unwrap()
                .resolve(sources[0], HandleType::Buffer, BUFFER_READ).unwrap();
            let parent = world.usage();
            let usage = world.authority.authority_usage(authority).unwrap();
            assert_eq!(world.authority.start_stage_ordinary_owned_process_self(owner, prepared.permit,
                0, owned_staging_self_bounds(), Deadline::new(50, 3)), Ok(1));
            assert_eq!(world.authority.start_stage_ordinary_owned_handles(owner, prepared.permit,
                &owned_staging_requests(sources, 70), &[1, 2], objects), Ok(3));
            assert_eq!(buffers.map(|buffer| objects.buffer_references(buffer)), [Ok(1), Ok(2)]);
            let termination = if mode == 0 {
                world.authority.revoke_launch_authority(authority).unwrap();
                let close = world.authority.preflight_ordinary_start_permit_owned_close(owner,
                    prepared.permit, KernelStatus::Cancelled).unwrap();
                world.authority.revalidate_ordinary_start_permit_owned_close(&close).unwrap();
                world.authority.commit_ordinary_start_permit_owned_close(close, objects).unwrap().termination()
            } else {
                if mode == 2 { world.authority.revoke_launch_authority(authority).unwrap(); }
                let now = Deadline::new(if mode == 1 { 91 } else if mode == 3 { 75 } else { 50 }, 3);
                let OrdinaryStartCommitAttempt::FailurePending(pending) = world.authority
                    .preflight_ordinary_owned_start_commit(owner, prepared.permit, objects, now).unwrap()
                    else { panic!("intrinsic failure must rollback the original owned staging") };
                let failure = world.authority.commit_ordinary_start_failed_attempt(pending);
                let close = world.authority.preflight_ordinary_start_permit_owned_close(owner,
                    prepared.permit, KernelStatus::Cancelled).unwrap();
                let closed = world.authority.commit_ordinary_start_permit_owned_close(close, objects).unwrap();
                assert_eq!(closed.termination(), failure.termination());
                failure.termination()
            };
            assert_eq!(termination.process, process);
            assert_eq!(termination.cause, TerminationCause::StartFailed);
            assert_eq!(termination.actor, TerminationActor::Kernel);
            assert_eq!(world.authority.termination_fact(process), Ok(termination));
            assert_eq!(*world.authority.handles(owner).unwrap()
                .resolve(sources[0], HandleType::Buffer, BUFFER_READ).unwrap(), original);
            assert!(world.authority.handles(process).unwrap().is_quiescent());
            assert_eq!(buffers.map(|buffer| objects.buffer_references(buffer)), [Ok(1), Ok(1)]);
            if mode == 0 || mode == 2 {
                assert_eq!(world.authority.authority_usage(authority), Err(KernelStatus::StaleHandle));
                assert_eq!(world.authority.pm_loss_free_authority_generation_for_test(authority),
                    Some(authority.generation + 1));
            } else {
                assert_eq!(world.authority.authority_usage(authority), Ok(usage));
            }
            assert_eq!(world.usage(), (parent.0 - u32::from(mode == 0 || mode == 2),
                parent.1, parent.2, parent.3),
                "revocation retires its child authority; rollback settles staging without refunding the physical draft");
            let before = (world.authority.handles(owner).unwrap().snapshot_id(), world.usage(),
                buffers.map(|buffer| objects.buffer_references(buffer)));
            assert!(world.authority.preflight_ordinary_start_permit_owned_close(owner,
                prepared.permit, KernelStatus::Cancelled).is_err());
            assert_eq!(before, (world.authority.handles(owner).unwrap().snapshot_id(), world.usage(),
                buffers.map(|buffer| objects.buffer_references(buffer))));
            assert!(world.authority.completion_record(process).is_err());
            assert!(matches!(world.authority.permits[permit.slot as usize], PermitSlot::Aborted { .. }));
        });
    }
}

#[test]
fn owned_staging_coordinator_d90_preflights_all_children_and_rolls_back_actual_pair() {
    for source_drift in [false, true] {
        with_owned_staging_mechanism_world(6, |world, children, objects, sources, buffers| {
            let owner = world.owner();
            let (prepared, _, _, _) = children[0];
            assert_eq!(world.authority.start_stage_ordinary_owned_process_self(owner, prepared.permit,
                0, owned_staging_self_bounds(), Deadline::new(50, 3)), Ok(1));
            assert_eq!(world.authority.start_stage_ordinary_owned_handles(owner, prepared.permit,
                &owned_staging_requests(sources, 80), &[1, 2], objects), Ok(3));
            assert_eq!(world.authority.start_stage_ordinary_owned_process_self(owner, children[1].0.permit,
                0, owned_staging_self_bounds(), Deadline::new(50, 3)), Ok(1));
            let snapshot = |world: &World, objects: &crate::objects::ObjectAuthority<4, 480>| (
                world.authority.publication.handles(owner.slot as usize).snapshot_id(),
                children.iter().map(|(_, _, process, authority)| (
                    world.authority.handles(*process).unwrap().snapshot_id(),
                    world.authority.authority_usage(*authority))).collect::<Vec<_>>(),
                world.usage(), buffers.map(|buffer| objects.buffer_references(buffer)));
            let mut waits = WaitCore::<32, 4, 4>::new();
            let thread = world.roots.last().unwrap().thread;
            waits.bind_thread(ThreadKey::new(thread.slot, thread.generation).unwrap()).unwrap();
            let exit = ExitOperationId::new(40_001).unwrap();
            if !source_drift {
                let other = world.roots[0].process;
                let PermitSlot::Prepared { coordinator, .. } = &mut world.authority.permits[children[1].1.slot as usize]
                    else { panic!() };
                *coordinator = Some(other);
                let before = snapshot(world, objects);
                assert!(world.authority.preflight_coordinator_abort_closure(owner).is_err());
                assert_eq!(snapshot(world, objects), before, "late child rejection leaves every earlier plan effect-free");
                let PermitSlot::Prepared { coordinator, .. } = &mut world.authority.permits[children[1].1.slot as usize]
                    else { panic!() };
                *coordinator = Some(owner);
                let ProcessSlot::Prepared { image, .. } = world.authority.processes[children[1].2.slot as usize]
                    else { panic!() };
                let space = image.address_space;
                world.authority.address_space_mutations[space.slot as usize] = AddressSpaceMutationSlot::View {
                    generation: space.generation, process: children[1].2, mapping: MappingId::new(1).unwrap(),
                    operation: crate::fault::DynamicViewMutationOperation::Install,
                    view_epoch: 1, set_count: 0, set_digest: [0; 32], next_epoch: 2,
                    view_digest: [0; 32], mutation_digest: [0; 32],
                };
                let before = snapshot(world, objects);
                assert!(world.authority.preflight_coordinator_abort_closure(owner).is_err());
                assert_eq!(snapshot(world, objects), before, "late child busy AS tag must not abort the first child");
                world.authority.address_space_mutations[space.slot as usize] = AddressSpaceMutationSlot::Idle;
            }
            // This original rollback primitive is distinct from the full generic D90 gate:
            // the latter still rejects unpublished source staging. Do not claim an atomic
            // PM/MC/Wait closure from the two separate Core mechanism steps below.
            let (plans, count) = world.authority.preflight_coordinator_abort_closure(owner).unwrap();
            assert_eq!(count, 2);
            if source_drift {
                // Close carries the exact original source snapshot. A Delegate source may
                // legally close while the target keeps its own reference; the saved Close
                // proof must nevertheless reject that changed whole-source identity.
                let close = world.authority.preflight_ordinary_start_permit_owned_close(owner,
                    prepared.permit, KernelStatus::Cancelled).unwrap();
                world.authority.publication.handles_mut(owner.slot as usize).close(sources[1], objects).unwrap();
                let before = snapshot(world, objects);
                assert!(world.authority.revalidate_ordinary_start_permit_owned_close(&close).is_err());
                assert_eq!(snapshot(world, objects), before);
                assert!(world.authority.termination_fact(owner).is_err());
                return;
            }
            let parent = world.usage();
            world.authority.commit_coordinator_abort_closure(owner, &plans, count, objects);
            for (_, _, _, authority) in children {
                assert_eq!(world.authority.authority_usage(*authority), Ok((0, 0)));
            }
            let freeze = world.authority.prepare_d90_exit_freeze(&world.fault, owner, exit,
                TerminationCause::ExitDeclared, TerminationActor::ProcessSelf, 0, &waits).unwrap();
            world.authority.revalidate_d90_exit_freeze(&world.fault, &freeze, &waits).unwrap();
            world.authority.commit_d90_exit_freeze(&mut world.fault, freeze, objects, &mut waits);
            assert_eq!(world.authority.termination_fact(owner).unwrap().exit, exit);
            for (_, permit, process, authority) in children {
                assert!(world.authority.handles(*process).unwrap().is_quiescent());
                assert_eq!(world.authority.process_lifecycle(*process), Ok(ProcessLifecycle::StartFailed));
                assert_eq!(world.authority.publication.handles(owner.slot as usize)
                    .start_permit_is_coordinator_pinned(*permit), Ok(false));
                assert_eq!(world.authority.authority_usage(*authority), Err(KernelStatus::StaleHandle));
                assert_eq!(world.authority.pm_loss_free_authority_generation_for_test(*authority),
                    Some(authority.generation + 1));
            }
            assert_eq!(world.authority.publication.handles(owner.slot as usize)
                .resolve(sources[0], HandleType::Buffer, BUFFER_READ).unwrap().object, buffers[0]);
            assert_eq!(buffers.map(|buffer| objects.buffer_references(buffer)), [Ok(1), Ok(1)]);
            assert_eq!((world.usage().0, world.usage().1, world.usage().2), (0, parent.1, 0));
            assert!(world.usage().3);
            assert!(world.authority.completion_record(owner).is_err());
            let owner_term = world.authority.termination_fact(owner).unwrap();
            let before = snapshot(world, objects);
            assert!(world.authority.start_stage_ordinary_owned_process_self(owner, prepared.permit,
                3, owned_staging_self_bounds(), Deadline::new(50, 3)).is_err());
            assert!(world.authority.preflight_ordinary_owned_start_commit(owner, prepared.permit,
                objects, Deadline::new(50, 3)).is_err());
            assert_eq!(snapshot(world, objects), before, "a frozen owner cannot start new work");
            let close = world.authority.preflight_ordinary_start_permit_owned_close(owner,
                prepared.permit, KernelStatus::Cancelled).unwrap();
            world.authority.commit_ordinary_start_permit_owned_close(close, objects).unwrap();
            assert_eq!(world.authority.termination_fact(owner), Ok(owner_term));
            assert_eq!(buffers.map(|buffer| objects.buffer_references(buffer)), [Ok(1), Ok(1)]);
            assert_eq!((world.usage().0, world.usage().1, world.usage().2), (0, parent.1, 0));
        });
    }
}
