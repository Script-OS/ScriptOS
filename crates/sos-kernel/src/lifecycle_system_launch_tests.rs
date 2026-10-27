// Internal lifecycle/table mechanism tests; no machine-policy approval or Guest delivery is claimed.
extern crate std;
use super::tests::build_launch_unpublished_space;
use super::*;
use crate::boot_machine_facets::BootMachineFacetAuthority;
use crate::boot_memory_handoff::BootMemoryHandoffAuthority;
use crate::endpoint::EndpointArena;
use crate::fault::{ResidentCapabilityKey, ScrubbedResidentReceipt};
use crate::invocation::InvocationArena;
use crate::reply::ReplyArena;
use crate::MemoryControlAuthority;

type Authority = StartCommitAuthority<14, 32, 16, 8, 14, 11, NoopPublication<14, 8>, 238>;
type Fault = FaultDispatchAuthority<32, 14, MAX_LAYOUT_MAPPINGS>;
type Resident = ResidentPageAuthority<256, 256>;

#[path = "lifecycle_ordinary_creator_tests.rs"]
pub(super) mod ordinary_creator_tests;

struct Objects;
impl ObjectAccess for Objects {
    fn current_revocation(&self, _: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        Ok(RevocationStamp::new(11, 9))
    }
    fn buffer_len(&self, _: ObjectRef) -> Result<usize, KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }
    fn read_buffer_exact(&self, _: ObjectRef, _: &mut [u8]) -> Result<(), KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }
    fn retain(&mut self, _: ObjectRef) -> Result<(), KernelStatus> {
        Ok(())
    }
    fn release(&mut self, _: ObjectRef) {}
}

struct World {
    authority: Authority,
    fault: Fault,
    resident: Resident,
    roots: std::vec::Vec<StartFact>,
    issuer: ObjectRef,
}

fn publish(fault: &mut Fault, lease: UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>, fact: StartFact) {
    let prepared = fault
        .preflight_publish_initial_views(
            &lease,
            ThreadKey::new(fact.thread.slot, fact.thread.generation).unwrap(),
            fact.process,
            fact.lifecycle_epoch,
            crate::fault::FaultOrigin {
                subject: fact.context.subject,
                workspace: fact.context.workspace.workspace,
                package_instance: fact.context.package_instance,
            },
        )
        .unwrap();
    fault.commit_publish_initial_views(lease, prepared);
}

impl World {
    fn new(root_count: usize, drafts: u32, staged: u32, children: u32) -> Self {
        Self::new_with_layout(root_count,drafts,staged,children,|_,_| {})
    }

    fn new_with_layout(root_count:usize,drafts:u32,staged:u32,children:u32,
        mut change:impl FnMut(&mut SealedLayout,BoundExecutionContext)) -> Self {
        let mut authority = Authority::new(NoopPublication::new());
        let mut fault = Fault::armed_for_test();
        let mut resident = Resident::new(ResidentCapabilityKey::for_test());
        let mut roots = std::vec::Vec::new();
        for index in 0..root_count {
            let generation = BootGenerationId::new(70).unwrap();
            let role = RootRoleId::new(index as u64 + 1).unwrap();
            let launch = LaunchOperationId::new(index as u64 + 100).unwrap();
            let assembly = AssemblyRevision::new(33).unwrap();
            let space = authority.address_space_begin().unwrap();
            let capacity = authority
                .reserve_boot_root_launch_capacity(space, generation, role, 0)
                .unwrap();
            let mut layout = testutil::fixture_boot_layout(launch, assembly);
            layout.seal.pager = InitialPagerMode::BootWired { generation, role };
            let context=BoundExecutionContext {
                subject:ExecutionSubject::BootRoot {generation,role},
                workspace:testutil::fixture_scope(1).workspace,
                package_instance:PackageInstanceId::new(index as u64+1).unwrap(),
                process:capacity.process(),
            };
            change(&mut layout,context);
            let (_, _, lease, _) = build_launch_unpublished_space(
                &mut authority,
                &mut fault,
                &mut resident,
                layout,
                space,
                None,
                false,
            );
            let plan = authority
                .prepare_boot_root_launch_draft(
                    &capacity,
                    BootRootLaunchSpec {
                        context,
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
                        initial_handle_count: 0,
                    },
                )
                .unwrap();
            let draft = authority.commit_boot_root_launch_draft(capacity, plan);
            let snapshot = authority
                .publication
                .handles(draft.process().slot as usize)
                .snapshot_id();
            let start = authority
                .preflight_boot_start_commit(&draft, None, snapshot, &Objects, Deadline::new(50, 3))
                .unwrap();
            let fact = authority.commit_boot_start_with(
                start,
                BootStartPublicationEffects {
                    provides_ipc: false,
                    requires_device_reclaim: false,
                },
                |_, _| {},
            );
            publish(&mut fault, lease, fact);
            roots.push(fact);
        }
        let owner = *roots.last().unwrap();
        let issuer = authority
            .mint_system_launch_issuer(SystemLaunchIssuerScope {
                checked_source: None,
                owner: owner.process,
                workspace: owner.context.workspace,
                abi_revision: KERNEL_ABI_REVISION,
                execution_class: ExecutionClass::NativeRv64Integer,
                deadline: AbsoluteDeadline::new(100, 3),
                child_budget: children,
                draft_budget: drafts,
                resource_budget: staged,
            })
            .unwrap();
        Self {
            authority,
            fault,
            resident,
            roots,
            issuer,
        }
    }

    fn owner(&self) -> ObjectRef {
        self.roots.last().unwrap().process
    }

    fn usage(&self) -> (u32, u32, u32, bool) {
        match self.authority.authorities[self.issuer.slot as usize] {
            LaunchAuthoritySlot::SystemIssuer {
                children,
                drafts_remaining,
                staged,
                closing,
                ..
            } => (children, drafts_remaining, staged, closing),
            _ => panic!("issuer must retain its exact outstanding settlement state"),
        }
    }

    fn scope(&self, target: u64) -> LaunchAuthorityScope {
        LaunchAuthorityScope {
            issuer: IssuerClass::Assembler,
            subject: ExecutionSubject::System {
                assembly: AssemblyRevision::new(target + 200).unwrap(),
                package_instance: PackageInstanceId::new(target + 300).unwrap(),
            },
            workspace: self.roots.last().unwrap().context.workspace,
            abi_revision: KERNEL_ABI_REVISION,
            execution_class: ExecutionClass::NativeRv64Integer,
            deadline: AbsoluteDeadline::new(90, 3),
            draft_budget: 1,
            resource_budget: 1,
        }
    }

    fn derive(&mut self, table: &mut HandleTable<8>, target: u64) -> (RawHandle, ObjectRef) {
        let raw = self
            .authority
            .derive_system_launch_authority(
                table,
                self.owner(),
                self.issuer,
                self.scope(target),
                Deadline::new(50, 3),
            )
            .unwrap();
        let object = testutil::resolve_ref(table, raw, HandleType::LaunchAuthority).unwrap();
        (raw, object)
    }

    fn space(
        &mut self,
        target: u64,
        scope: LaunchAuthorityScope,
    ) -> (
        ObjectRef,
        UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>,
        [u64; 11],
    ) {
        let ExecutionSubject::System {
            assembly,
            package_instance,
        } = scope.subject
        else {
            panic!();
        };
        let launch = LaunchOperationId::new(target + 500).unwrap();
        let layout =
            testutil::mutate_layout(&testutil::fixture_layout(launch, assembly), |mappings| {
                for record in mappings.iter_mut().flatten() {
                    record.charge_owner.subject = scope.subject;
                    record.charge_owner.package_instance = package_instance;
                }
            });
        let space = self.authority.address_space_begin().unwrap();
        let (_, _, lease, _) = build_launch_unpublished_space(
            &mut self.authority,
            &mut self.fault,
            &mut self.resident,
            layout,
            space,
            None,
            false,
        );
        (
            space,
            lease,
            testutil::fixture_words(launch, assembly, package_instance.raw()),
        )
    }

    fn prepare(
        &mut self,
        table: &mut HandleTable<8>,
        child: ObjectRef,
        target: u64,
    ) -> (
        PreparedLaunch,
        ObjectRef,
        UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>,
    ) {
        let (space, lease, words) = self.space(target, self.scope(target));
        let prepared =
            testutil::prepare_launch(&mut self.authority, table, child, space, &words).unwrap();
        let permit =
            testutil::resolve_ref(table, prepared.permit, HandleType::StartPermit).unwrap();
        (prepared, permit, lease)
    }

    fn stage_self(
        &mut self,
        table: &mut HandleTable<8>,
        permit: ObjectRef,
        slot: u32,
    ) -> Result<usize, KernelStatus> {
        self.authority.start_stage_process_self(
            table,
            self.owner(),
            permit,
            slot,
            GrantBounds::new(Rights::NONE, Deadline::new(80, 3), 1, 0),
            Deadline::new(50, 3),
        )
    }

    fn commit(
        &mut self,
        table: &mut HandleTable<8>,
        permit: ObjectRef,
        lease: UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>,
    ) -> StartFact {
        let plan = self
            .authority
            .start_commit_preflight(table, permit, &mut Objects, Deadline::new(50, 3))
            .unwrap();
        let fact = self.authority.commit_start(table, plan);
        publish(&mut self.fault, lease, fact);
        fact
    }

    fn freeze(&mut self, fact: StartFact) -> ExitOperationId {
        let exit = ExitOperationId::new(fact.launch.raw()).unwrap();
        let mut waits: WaitCore<32, 4, 4> = WaitCore::new();
        waits
            .bind_thread(ThreadKey::new(fact.thread.slot, fact.thread.generation).unwrap())
            .unwrap();
        let freeze = self
            .authority
            .prepare_d90_exit_freeze(
                &self.fault,
                fact.process,
                exit,
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
                &waits,
            )
            .unwrap();
        self.authority
            .revalidate_d90_exit_freeze(&self.fault, &freeze, &waits)
            .unwrap();
        self.authority
            .commit_d90_exit_freeze(&mut self.fault, freeze, &mut Objects, &mut waits);
        exit
    }

    fn finalize(&mut self, fact: StartFact) -> CompletionRecord {
        let exit = self.freeze(fact);
        self.finalize_frozen(fact, exit)
    }

    fn finalize_frozen(&mut self, fact: StartFact, exit: ExitOperationId) -> CompletionRecord {
        let mut waits: WaitCore<32, 4, 4> = WaitCore::new();
        waits
            .bind_thread(ThreadKey::new(fact.thread.slot, fact.thread.generation).unwrap())
            .unwrap();
        self.authority.begin_reclaim(fact.process, exit).unwrap();
        let reclaim = self
            .authority
            .prepare_d130_address_space_reclaim(
                fact.process,
                exit,
                &mut self.fault,
                &mut self.resident,
            )
            .unwrap();
        self.authority
            .commit_d130_address_space_reclaim(reclaim, &mut self.fault, &mut self.resident)
            .unwrap();
        while let Some(request) = self
            .authority
            .next_resident_scrub_request(fact.process, exit, &self.resident)
            .unwrap()
        {
            let receipt =
                ScrubbedResidentReceipt::from_hivebase(request.page(), request.backing_operation())
                    .unwrap();
            self.authority
                .commit_resident_scrub(fact.process, exit, &mut self.resident, receipt)
                .unwrap();
        }
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut control = MemoryControlAuthority::new();
        let mut facets = BootMachineFacetAuthority::new();
        let mut endpoints: EndpointArena<1, 1> = EndpointArena::new();
        let mut invocations: InvocationArena<1> =
            InvocationArena::with_audit_capacity_for_test(64, &mut waits);
        let mut replies: ReplyArena<1> = ReplyArena::new();
        let mut objects = Objects;
        let mut router = BootObjectRouter::new_with_memory_control(
            &mut objects,
            &mut handoff,
            &mut control,
            &mut facets,
            None,
        );
        let mut ipc = IpcAuthority::new(&mut endpoints, &mut invocations, &mut replies, &mut waits);
        let release = self
            .authority
            .prepare_published_d90_final_release(
                fact.process,
                exit,
                &self.fault,
                &mut ipc,
                &mut router,
                &self.resident,
            )
            .unwrap();
        self.authority.commit_published_d90_final_release(
            &mut self.fault,
            release,
            &mut ipc,
            &mut router,
            &mut self.resident,
        )
    }
}

fn close_permit(world: &mut World, table: &mut HandleTable<8>, prepared: PreparedLaunch) {
    let request = CapInvokeRequest {
        target: prepared.permit,
        control: shared::kernel_abi::CapInvokeControl::new(
            META_OPERATION_CLOSE,
            InvokeMode::Blocking,
            0,
            0,
        )
        .unwrap(),
        deadline: AbsoluteDeadline::new(0, 0),
        inline_words: [0, 0],
        descriptor: RawHandle::INVALID,
    };
    assert_eq!(
        route_close_start_permit(&mut world.authority, table, &mut Objects, request),
        Ok([0, 0, 0])
    );
}

fn reclaim_world_child(world: &mut World, target: u64) -> (StartFact, HandleTable<8>) {
    let mut source = HandleTable::new();
    let (_, child) = world.derive(&mut source, target);
    let (_, permit, lease) = world.prepare(&mut source, child, target);
    (world.commit(&mut source, permit, lease), source)
}

#[test]
fn ordinary_reclaim_observation_borrows_acquired_prepared_start_and_real_completion() {
    let mut world = World::new(1, 1, 1, 1);
    let coordinator = world.owner();
    let mut source = HandleTable::new();
    let (_, child) = world.derive(&mut source, 1);
    let (prepared, permit, lease) = world.prepare(&mut source, child, 1);
    let process = testutil::resolve_ref(&source, prepared.process, HandleType::Process).unwrap();
    *world
        .authority
        .publication
        .handles_mut(coordinator.slot as usize) = source;
    let (raw, epoch) = world
        .authority
        .acquire_ordinary_target_process(coordinator, prepared.permit)
        .unwrap();
    let before = world.authority.handles(coordinator).unwrap().snapshot_id();
    {
        let observed = world
            .authority
            .ordinary_reclaim_target_observation(coordinator, raw)
            .unwrap();
        assert_eq!(observed.process(), process);
        assert_eq!(observed.lifecycle_epoch(), epoch);
        assert_eq!(observed.lifecycle(), ProcessLifecycle::Prepared);
        assert!(matches!(
            observed,
            OrdinaryReclaimTargetObservation::Prepared { .. }
        ));
    }
    let mut source = core::mem::replace(
        world
            .authority
            .publication
            .handles_mut(coordinator.slot as usize),
        HandleTable::new(),
    );
    let fact = world.commit(&mut source, permit, lease);
    *world
        .authority
        .publication
        .handles_mut(coordinator.slot as usize) = source;
    {
        let observed = world
            .authority
            .ordinary_reclaim_target_observation(coordinator, raw)
            .unwrap();
        assert_eq!(observed.lifecycle_epoch(), epoch);
        assert_eq!(observed.context(), Some(fact.context));
        let OrdinaryReclaimTargetObservation::Live(borrowed) = observed else {
            panic!()
        };
        assert!(core::ptr::eq(
            borrowed,
            world.authority.start_fact_ref(process).unwrap()
        ));
    }
    let exit = world.freeze(fact);
    {
        let observed = world
            .authority
            .ordinary_reclaim_target_observation(coordinator, raw)
            .unwrap();
        let OrdinaryReclaimTargetObservation::ExitPending(term) = observed else {
            panic!()
        };
        assert_eq!(term.exit, exit);
        assert_eq!(term.lifecycle_epoch, epoch);
    }
    world.authority.begin_reclaim(process, exit).unwrap();
    assert!(
        matches!(world.authority.ordinary_reclaim_target_observation(coordinator, raw).unwrap(),
        OrdinaryReclaimTargetObservation::Reclaiming(term) if term.exit == exit)
    );
    let completion = world.finalize_frozen(fact, exit);
    {
        let observed = world
            .authority
            .ordinary_reclaim_target_observation(coordinator, raw)
            .unwrap();
        let OrdinaryReclaimTargetObservation::Completed(borrowed) = observed else {
            panic!()
        };
        assert_eq!(*borrowed, completion);
        assert!(core::ptr::eq(
            borrowed,
            world.authority.completion_ref(process).unwrap()
        ));
    }
    assert!(!world
        .authority
        .completion_acknowledged(process, exit)
        .unwrap());
    // Commit legitimately changed the Permit's state; each observation leaves its table fixed.
    assert_eq!(
        world.authority.handles(coordinator).unwrap().snapshot_id(),
        before
    );
}

#[test]
fn ordinary_reclaim_observation_reports_start_failed_without_inventing_an_exit() {
    let mut world = World::new(1, 1, 1, 1);
    let coordinator = world.owner();
    let mut source = HandleTable::new();
    let (_, child) = world.derive(&mut source, 1);
    let (prepared, _, _lease) = world.prepare(&mut source, child, 1);
    let process = testutil::resolve_ref(&source, prepared.process, HandleType::Process).unwrap();
    *world
        .authority
        .publication
        .handles_mut(coordinator.slot as usize) = source;
    let (raw, epoch) = world
        .authority
        .acquire_ordinary_target_process(coordinator, prepared.permit)
        .unwrap();
    let mut source = core::mem::replace(
        world
            .authority
            .publication
            .handles_mut(coordinator.slot as usize),
        HandleTable::new(),
    );
    world
        .authority
        .abort(&mut source, process, &mut Objects)
        .unwrap();
    *world
        .authority
        .publication
        .handles_mut(coordinator.slot as usize) = source;
    let before = world.authority.handles(coordinator).unwrap().snapshot_id();
    let observed = world
        .authority
        .ordinary_reclaim_target_observation(coordinator, raw)
        .unwrap();
    assert_eq!(observed.lifecycle_epoch(), epoch);
    assert_eq!(observed.lifecycle(), ProcessLifecycle::StartFailed);
    assert!(matches!(
        observed,
        OrdinaryReclaimTargetObservation::StartFailed { .. }
    ));
    assert!(world.authority.termination_fact(process).is_err());
    assert_eq!(
        world.authority.handles(coordinator).unwrap().snapshot_id(),
        before
    );
}

#[test]
fn ordinary_reclaim_observation_requires_canonical_local_coord_even_when_table_is_full() {
    use crate::capability::{prepare_request_attachments, TransferRequest};
    let mut world = World::new(1, 1, 1, 1);
    let (fact, _source) = reclaim_world_child(&mut world, 1);
    let coordinator = world.owner();
    world.freeze(fact);
    let term = world.authority.termination_fact(fact.process).unwrap();
    let (raw, _) = world
        .authority
        .acquire_discovered_reclaim_target(coordinator, &term)
        .unwrap();
    let table = world
        .authority
        .publication
        .handles_mut(coordinator.slot as usize);
    let observer = table
        .issue(
            fact.process,
            GrantCeiling::new(
                GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0),
                RevocationStamp::new(0, 0),
            ),
        )
        .unwrap();
    let malformed = table
        .issue(
            fact.process,
            GrantCeiling::new(
                GrantBounds::new(
                    Rights::from_bits(shared::kernel_abi::PROCESS_RIGHT_COORDINATE_RECLAIM),
                    Deadline::new(0, 0),
                    1,
                    0,
                ),
                RevocationStamp::new(0, 0),
            ),
        )
        .unwrap();
    let mut peer = HandleTable::<8>::new();
    let before = table.snapshot_id();
    let peer_before = peer.snapshot_id();
    // The original transfer gate cannot manufacture a borrowed canonical Coord facet.
    assert_eq!(
        prepare_request_attachments(
            table,
            &mut peer,
            &[TransferRequest {
                source: raw,
                mode: TransferMode::Borrow,
                requested: crate::capability::process_reclaim_coordinator_grant().bounds,
            }],
            ObjectRef::new(HandleType::Invocation, 7, 1).unwrap(),
            &mut Objects,
            Deadline::new(0, 0)
        ),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(table.snapshot_id(), before);
    assert_eq!(peer.snapshot_id(), peer_before);
    for invalid in [observer, malformed] {
        assert_eq!(
            world
                .authority
                .ordinary_reclaim_target_observation(coordinator, invalid),
            Err(KernelStatus::OperationDenied)
        );
    }
    let table = world
        .authority
        .publication
        .handles_mut(coordinator.slot as usize);
    while table.occupied() < 8 {
        table
            .issue(
                fact.process,
                GrantCeiling::new(
                    GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0),
                    RevocationStamp::new(0, 0),
                ),
            )
            .unwrap();
    }
    let full = table.snapshot_id();
    assert!(world
        .authority
        .ordinary_reclaim_target_observation(coordinator, raw)
        .is_ok());
    let parts = raw.decode().unwrap();
    let wrong_generation =
        RawHandle::new(parts.slot, parts.generation + 1, HandleType::Process).unwrap();
    assert_eq!(
        world
            .authority
            .ordinary_reclaim_target_observation(coordinator, wrong_generation),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(
        world.authority.handles(coordinator).unwrap().snapshot_id(),
        full
    );
    world
        .authority
        .publication
        .handles_mut(coordinator.slot as usize)
        .close_process_reclaim_coordinator(raw)
        .unwrap();
    let closed = world.authority.handles(coordinator).unwrap().snapshot_id();
    assert_eq!(
        world
            .authority
            .ordinary_reclaim_target_observation(coordinator, raw),
        Err(KernelStatus::StaleHandle)
    );
    assert_eq!(
        world.authority.handles(coordinator).unwrap().snapshot_id(),
        closed
    );
    let replacement = world
        .authority
        .publication
        .handles_mut(coordinator.slot as usize)
        .issue(
            fact.process,
            crate::capability::process_reclaim_coordinator_grant(),
        )
        .unwrap();
    assert_eq!(replacement.decode().unwrap().slot, parts.slot);
    assert_eq!(
        replacement.decode().unwrap().generation,
        parts.generation + 1
    );
    let reused = world.authority.handles(coordinator).unwrap().snapshot_id();
    assert_eq!(
        world
            .authority
            .ordinary_reclaim_target_observation(coordinator, raw),
        Err(KernelStatus::StaleHandle)
    );
    assert!(world
        .authority
        .ordinary_reclaim_target_observation(coordinator, replacement)
        .is_ok());
    assert_eq!(
        world.authority.handles(coordinator).unwrap().snapshot_id(),
        reused
    );
}

#[test]
fn ordinary_reclaim_observation_rejects_subject_workspace_and_original_fact_tears() {
    let mut world = World::new(1, 1, 1, 1);
    let (fact, _source) = reclaim_world_child(&mut world, 1);
    let coordinator = world.owner();
    let raw = world
        .authority
        .publication
        .handles_mut(coordinator.slot as usize)
        .issue(
            fact.process,
            crate::capability::process_reclaim_coordinator_grant(),
        )
        .unwrap();
    let root_raw = world
        .authority
        .publication
        .handles_mut(coordinator.slot as usize)
        .issue(
            coordinator,
            crate::capability::process_reclaim_coordinator_grant(),
        )
        .unwrap();
    let before = world.authority.handles(coordinator).unwrap().snapshot_id();
    assert_eq!(
        world
            .authority
            .ordinary_reclaim_target_observation(coordinator, root_raw),
        Err(KernelStatus::OperationDenied)
    );
    let slot = fact.process.slot as usize;
    let original = world.authority.processes[slot];
    for case in 0..4 {
        let mut changed = original;
        let ProcessSlot::Live { fact, .. } = &mut changed else {
            unreachable!()
        };
        match case {
            0 => fact.context.subject = ExecutionSubject::User(UserId::new(10).unwrap()),
            1 => fact.context.workspace.generation += 1,
            2 => fact.context.process.generation += 1,
            3 => fact.context.package_instance = PackageInstanceId::new(999).unwrap(),
            _ => unreachable!(),
        }
        world.authority.processes[slot] = changed;
        assert_eq!(
            world
                .authority
                .ordinary_reclaim_target_observation(coordinator, raw),
            Err(if case < 2 {
                KernelStatus::OperationDenied
            } else {
                KernelStatus::StalePermit
            })
        );
        assert_eq!(
            world.authority.handles(coordinator).unwrap().snapshot_id(),
            before
        );
        world.authority.processes[slot] = original;
    }
    world.freeze(fact);
    let original = world.authority.processes[slot];
    let ProcessSlot::ExitPending { exit, .. } = &mut world.authority.processes[slot] else {
        unreachable!()
    };
    exit.operation = ExitOperationId::new(exit.operation.raw() + 1).unwrap();
    assert_eq!(
        world
            .authority
            .ordinary_reclaim_target_observation(coordinator, raw),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(
        world.authority.handles(coordinator).unwrap().snapshot_id(),
        before
    );
    world.authority.processes[slot] = original;
}

#[test]
fn ordinary_reclaim_observation_keeps_ack_history_across_prepared_live_and_next_completion() {
    let mut world = World::new(1, 2, 2, 2);
    let (fact, _old_source) = reclaim_world_child(&mut world, 1);
    let coordinator = world.owner();
    let completion = world.finalize(fact);
    let (raw, _) = world
        .authority
        .acquire_discovered_reclaim_target(coordinator, &completion.termination)
        .unwrap();
    world
        .authority
        .acknowledge_completion(fact.process, completion.exit)
        .unwrap();
    let mut source = HandleTable::new();
    let (_, child) = world.derive(&mut source, 2);
    let (prepared, permit, lease) = world.prepare(&mut source, child, 2);
    let replacement =
        testutil::resolve_ref(&source, prepared.process, HandleType::Process).unwrap();
    assert_eq!(replacement.slot, fact.process.slot);
    assert_eq!(replacement.generation, fact.process.generation + 1);
    assert!(matches!(
        world.authority.processes[replacement.slot as usize],
        ProcessSlot::Prepared { .. }
    ));
    let before = world.authority.handles(coordinator).unwrap().snapshot_id();
    assert!(
        matches!(world.authority.ordinary_reclaim_target_observation(coordinator, raw).unwrap(),
        OrdinaryReclaimTargetObservation::Completed(old) if *old == completion)
    );
    let next = world.commit(&mut source, permit, lease);
    assert!(
        matches!(world.authority.ordinary_reclaim_target_observation(coordinator, raw).unwrap(),
        OrdinaryReclaimTargetObservation::Completed(old) if *old == completion)
    );
    assert_eq!(
        world.authority.handles(coordinator).unwrap().snapshot_id(),
        before
    );
    let next_completion = world.finalize(next);
    assert_ne!(next_completion.process, completion.process);
    assert_eq!(
        world
            .authority
            .ordinary_reclaim_target_observation(coordinator, raw),
        Err(KernelStatus::StaleHandle)
    );
    assert!(!world
        .authority
        .completion_acknowledged(next.process, next_completion.exit)
        .unwrap());
    assert_eq!(
        world.authority.handles(coordinator).unwrap().snapshot_id(),
        before
    );
}

#[test]
fn ordinary_reclaim_observation_checks_real_completion_cross_fields_without_ack_effect() {
    let mut world = World::new(1, 1, 1, 1);
    let (fact, _source) = reclaim_world_child(&mut world, 1);
    let coordinator = world.owner();
    let completion = world.finalize(fact);
    let (raw, _) = world
        .authority
        .acquire_discovered_reclaim_target(coordinator, &completion.termination)
        .unwrap();
    let slot = fact.process.slot as usize;
    let original = world.authority.tombstones[slot];
    let before = world.authority.handles(coordinator).unwrap().snapshot_id();
    for case in 0..5 {
        let mut changed = original;
        let current = changed.completion.as_mut().unwrap();
        match case {
            0 => current.exit = ExitOperationId::new(completion.exit.raw() + 1).unwrap(),
            1 => {
                current.address_space_closure.lifecycle_epoch =
                    LifecycleEpoch::new(fact.lifecycle_epoch.raw() + 1).unwrap()
            }
            2 => current.finalized.handles_closed += 1,
            3 => current.handle_table_closure.process.generation += 1,
            4 => {
                current
                    .termination
                    .context
                    .as_mut()
                    .unwrap()
                    .process
                    .generation += 1
            }
            _ => unreachable!(),
        }
        world.authority.tombstones[slot] = changed;
        assert_eq!(
            world
                .authority
                .ordinary_reclaim_target_observation(coordinator, raw),
            Err(KernelStatus::StalePermit)
        );
        assert!(!world.authority.tombstones[slot].acknowledged);
        assert_eq!(
            world.authority.handles(coordinator).unwrap().snapshot_id(),
            before
        );
        world.authority.tombstones[slot] = original;
    }
    assert!(world
        .authority
        .ordinary_reclaim_target_observation(coordinator, raw)
        .is_ok());
}

#[test]
fn ordinary_reclaim_observation_keeps_real_max_generation_retired_completion_after_ack() {
    let mut world = World::new(1, 1, 1, 1);
    world.authority.processes[1] = ProcessSlot::Vacant {
        next_generation: RawHandle::GENERATION_MASK as u32,
    };
    let (fact, _source) = reclaim_world_child(&mut world, 1);
    let coordinator = world.owner();
    let completion = world.finalize(fact);
    let (raw, _) = world
        .authority
        .acquire_discovered_reclaim_target(coordinator, &completion.termination)
        .unwrap();
    assert!(matches!(world.authority.processes[1], ProcessSlot::Retired));
    world
        .authority
        .acknowledge_completion(fact.process, completion.exit)
        .unwrap();
    let before = world.authority.handles(coordinator).unwrap().snapshot_id();
    assert!(
        matches!(world.authority.ordinary_reclaim_target_observation(coordinator, raw).unwrap(),
        OrdinaryReclaimTargetObservation::Completed(old) if *old == completion)
    );
    assert_eq!(
        world.authority.handles(coordinator).unwrap().snapshot_id(),
        before
    );
}

#[test]
fn reclaim_projection_keeps_real_roots_for_the_outer_membership_join() {
    let mut world = World::new(2, 1, 1, 1);
    let root = world.roots[0];
    let coordinator = world.owner();
    world.freeze(root);
    let term = world.authority.termination_fact(root.process).unwrap();
    assert!(matches!(term.context.unwrap().subject, ExecutionSubject::BootRoot { .. }));
    assert_eq!(world.authority.reclaim_termination_at(root.process.slot as usize).unwrap().1,
        Some(&term));
    let before = world.authority.handles(coordinator).unwrap().snapshot_id();
    assert_eq!(world.authority.acquire_discovered_reclaim_target(coordinator, &term),
        Err(KernelStatus::OperationDenied));
    assert_eq!(world.authority.handles(coordinator).unwrap().snapshot_id(), before);
}

#[test]
fn discovered_completion_revalidates_real_finalizer_tombstone_before_cached_grant() {
    let mut world = World::new(1, 1, 1, 1);
    let (fact, _source) = reclaim_world_child(&mut world, 1);
    let coordinator = world.owner();
    let exit = world.freeze(fact);
    let term = world.authority.termination_fact(fact.process).unwrap();
    let observation = world.authority.acquire_discovered_reclaim_target(coordinator, &term).unwrap();
    let completion = world.finalize_frozen(fact, exit);
    assert_eq!(completion.termination, term);
    let slot = fact.process.slot as usize;
    assert_eq!(world.authority.reclaim_termination_at(slot).unwrap().1, Some(&term));
    assert_eq!(world.authority.acquire_discovered_reclaim_target(coordinator, &term),
        Ok(observation), "the same Term may advance to its exact unACK completion");
    let snapshot = world.authority.handles(coordinator).unwrap().snapshot_id();
    let original = world.authority.tombstones[slot];
    for case in 0..10 {
        let mut changed = original;
        if case == 0 { changed.generation += 1; }
        else {
            let completion = changed.completion.as_mut().unwrap();
            match case {
                1 => completion.process.generation += 1,
                2 => completion.termination.process.slot += 1,
                3 => completion.exit = ExitOperationId::new(exit.raw() + 1).unwrap(),
                4 => completion.termination.context.as_mut().unwrap().process.generation += 1,
                5 => completion.handle_table_closure.exit = ExitOperationId::new(exit.raw() + 1).unwrap(),
                6 => completion.address_space_closure.lifecycle_epoch =
                    LifecycleEpoch::new(fact.lifecycle_epoch.raw() + 1).unwrap(),
                7 => completion.finalized.handles_closed += 1,
                8 => completion.termination.context.as_mut().unwrap().package_instance =
                    PackageInstanceId::new(fact.context.package_instance.raw() + 1).unwrap(),
                9 => completion.ipc_closure = Some(IpcClosureFact::new(coordinator, exit)),
                _ => unreachable!(),
            }
        }
        world.authority.tombstones[slot] = changed;
        assert_eq!(world.authority.reclaim_termination_at(slot), Err(KernelStatus::StalePermit));
        assert_eq!(world.authority.acquire_discovered_reclaim_target(coordinator, &term),
            Err(KernelStatus::StalePermit));
        assert_eq!(world.authority.handles(coordinator).unwrap().snapshot_id(), snapshot);
        world.authority.tombstones[slot] = original;
    }
    let other = world.authority.allocate_draft(fact.lifecycle_epoch).unwrap();
    assert_ne!(other.slot, fact.process.slot, "unACK still reserves the original slot");
    world.authority.acknowledge_completion(fact.process, exit).unwrap();
    assert_eq!(world.authority.reclaim_termination_at(slot).unwrap().1, None);
    assert_eq!(world.authority.acquire_discovered_reclaim_target(coordinator, &term),
        Err(KernelStatus::StalePermit), "ACK exclusion precedes the existing cached grant");
    assert_eq!(world.authority.handles(coordinator).unwrap().snapshot_id(), snapshot);
    let replacement = world.authority.allocate_draft(fact.lifecycle_epoch).unwrap();
    assert_eq!(replacement.slot, fact.process.slot);
    assert_eq!(replacement.generation, fact.process.generation + 1);
    assert_eq!(world.authority.reclaim_termination_at(slot).unwrap().1, None);
    assert_eq!(world.authority.completion_record(fact.process), Ok(completion));
}

#[test]
fn reclaim_projection_includes_real_unacknowledged_max_generation_retirement() {
    let mut world = World::new(1, 1, 1, 1);
    // Seed only a vacant allocator generation. Creation, D90, D130 and Completion are real.
    world.authority.processes[1] = ProcessSlot::Vacant {
        next_generation: RawHandle::GENERATION_MASK as u32,
    };
    let (fact, _source) = reclaim_world_child(&mut world, 1);
    assert_eq!(fact.process.generation, RawHandle::GENERATION_MASK as u32);
    let coordinator = world.owner();
    let completion = world.finalize(fact);
    assert!(matches!(world.authority.processes[1], ProcessSlot::Retired));
    assert_eq!(world.authority.reclaim_termination_at(1).unwrap().1,
        Some(&completion.termination));
    world.authority.acquire_discovered_reclaim_target(coordinator, &completion.termination).unwrap();
    world.authority.acknowledge_completion(fact.process, completion.exit).unwrap();
    assert_eq!(world.authority.reclaim_termination_at(1).unwrap().1, None);
    assert_eq!(world.authority.acquire_discovered_reclaim_target(coordinator, &completion.termination),
        Err(KernelStatus::StalePermit));
}

#[test]
fn reclaim_cursor_can_pass_known_full_table_and_replay_the_next_cached_target() {
    let mut world = World::new(1, 2, 2, 2);
    let (first, _first_source) = reclaim_world_child(&mut world, 1);
    let (second, _second_source) = reclaim_world_child(&mut world, 2);
    let coordinator = world.owner();
    world.freeze(first);
    world.freeze(second);
    let first_term = world.authority.termination_fact(first.process).unwrap();
    let second_term = world.authority.termination_fact(second.process).unwrap();
    let cached = world.authority.acquire_discovered_reclaim_target(coordinator, &second_term).unwrap();
    let table = world.authority.publication.handles_mut(coordinator.slot as usize);
    while table.occupied() < 8 {
        table.issue(first.process, GrantCeiling::new(
            GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0),
            RevocationStamp::new(0, 0))).unwrap();
    }
    let before = table.snapshot_id();
    let (next, projected) = world.authority.reclaim_termination_at(first.process.slot as usize).unwrap();
    assert_eq!(projected, Some(&first_term));
    assert_eq!(next, Some(second.process.slot as usize));
    assert_eq!(world.authority.acquire_discovered_reclaim_target(coordinator, &first_term),
        Err(KernelStatus::HandleTableFull));
    let cursor = next.unwrap();
    assert_eq!(world.authority.reclaim_termination_at(cursor).unwrap().1, Some(&second_term));
    for _ in 0..2 {
        assert_eq!(world.authority.acquire_discovered_reclaim_target(coordinator, &second_term),
            Ok(cached));
        assert_eq!(world.authority.handles(coordinator).unwrap().snapshot_id(), before);
        assert_eq!(world.authority.reclaim_termination_at(cursor).unwrap().1, Some(&second_term));
    }
    // Same-input cached replay is the core mechanism; no PM Unknown protocol is simulated.
}

#[test]
fn child_generic_alias_and_actual_move_use_gate_reject_before_table_mutation() {
    use crate::capability::{
        prepare_initial_handles, prepare_request_attachments, TransferRequest,
    };
    let mut world = World::new(9, 2, 1, 2);
    let mut source = HandleTable::<8>::new();
    let (raw, _) = world.derive(&mut source, 1);
    let mut target = HandleTable::<4>::new();
    let bounds = GrantBounds::new(Rights::NONE, Deadline::new(0, 0), 0, 0);
    let snapshot = source.snapshot_id();
    let target_snapshot = target.snapshot_id();
    let before = world.authority.authorities;
    assert_eq!(
        source.close(raw, &mut Objects),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(
        source.restrict(raw, bounds),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(
        source.duplicate(raw, bounds, &mut Objects),
        Err(KernelStatus::OperationDenied)
    );
    for (mode, expected) in [
        (TransferMode::Delegate, KernelStatus::OperationDenied),
        (TransferMode::DelegateExact, KernelStatus::InvalidDescriptor),
        (TransferMode::Borrow, KernelStatus::InvalidDescriptor),
    ] {
        assert_eq!(
            prepare_initial_handles(
                &mut source,
                &mut target,
                &[TransferRequest {
                    source: raw,
                    mode,
                    requested: bounds
                }],
                ObjectRef::new(HandleType::StartPermit, 15, 1).unwrap(),
                &mut Objects
            ),
            Err(expected)
        );
        assert_eq!(source.snapshot_id(), snapshot);
        assert_eq!(target.snapshot_id(), target_snapshot);
    }
    // The production ObjectAuthority rejects LA before the original grant/Clock gate.
    // Mechanical Move reservations are not evidence of a Native cross-process transfer.
    assert_eq!(
        prepare_request_attachments(
            &mut source,
            &mut target,
            &[TransferRequest {
                source: raw,
                mode: TransferMode::Move,
                requested: bounds
            }],
            ObjectRef::new(HandleType::Invocation, 0, 1).unwrap(),
            &mut crate::objects::ObjectAuthority::<0, 0>::new(),
            Deadline::new(50, 3)
        ),
        Err(KernelStatus::WrongHandleType)
    );
    assert_eq!(source.snapshot_id(), snapshot);
    assert_eq!(target.snapshot_id(), target_snapshot);
    assert_eq!(world.authority.authorities, before);
}

#[test]
fn owner_freeze_retires_mixed_child_and_stale_close_preserves_late_permit_debits() {
    for staged in [false, true] {
        let mut world = World::new(9, 2, 2, 1);
        let owner = *world.roots.last().unwrap();
        let descriptor = shared::kernel_abi::SystemLaunchNarrowDescriptor {
            assembly_revision: 201,
            package_instance: 301,
            deadline: AbsoluteDeadline::new(90, 3),
            draft_ceiling: 2,
            staged_ceiling: 2,
        };
        let raw = world
            .authority
            .derive_system_launch_authority_for_process(
                owner.process,
                world.issuer,
                descriptor,
                Deadline::new(50, 3),
            )
            .unwrap();
        let child = world
            .authority
            .handles(owner.process)
            .unwrap()
            .resolve(raw, HandleType::LaunchAuthority, Rights::NONE)
            .unwrap()
            .object;
        let mut a_table = HandleTable::new();
        let (a_prepared, a_permit, a_lease) = world.prepare(&mut a_table, child, 1);
        let a = world.commit(&mut a_table, a_permit, a_lease);
        let mut b_table = HandleTable::new();
        let (space, _lease, words) = world.space(2, world.scope(1));
        let b_prepared =
            testutil::prepare_launch(&mut world.authority, &mut b_table, child, space, &words)
                .unwrap();
        let b_permit =
            testutil::resolve_ref(&b_table, b_prepared.permit, HandleType::StartPermit).unwrap();
        let b = testutil::resolve_ref(&b_table, b_prepared.process, HandleType::Process).unwrap();
        if staged {
            world.stage_self(&mut b_table, b_permit, 0).unwrap();
        }
        let snapshot = world
            .authority
            .handles(owner.process)
            .unwrap()
            .snapshot_id();
        assert_eq!(
            world
                .authority
                .close_local_system_launch_authority(owner.process, raw),
            Err(KernelStatus::OperationDenied)
        );
        assert_eq!(
            world
                .authority
                .handles(owner.process)
                .unwrap()
                .snapshot_id(),
            snapshot
        );
        let exit = world.freeze(owner);
        assert_eq!(world.usage(), (0, 0, u32::from(staged), true));
        let authorities = world.authority.authorities;
        let b_table_snapshot = b_table.snapshot_id();
        let parent = match world.authority.permits[b_permit.slot as usize] {
            PermitSlot::Prepared { system_parent, .. } => system_parent,
            _ => panic!("B must remain Prepared"),
        };
        world
            .authority
            .close_local_system_launch_authority(owner.process, raw)
            .unwrap();
        assert_eq!(world.authority.authorities, authorities);
        assert_eq!(b_table.snapshot_id(), b_table_snapshot);
        assert!(matches!(world.authority.permits[b_permit.slot as usize],
            PermitSlot::Prepared { authority, process, system_parent, .. }
                if authority == child && process == b && system_parent == parent));
        world.finalize_frozen(owner, exit);
        // Reuse the old child slot. Late B/A settlement must only touch the original
        // parent; the replacement authority stays unchanged.
        let replacement = world
            .authority
            .mint_launch_authority(testutil::fixture_scope(1))
            .unwrap();
        assert_eq!(replacement.slot, child.slot);
        assert_ne!(replacement.generation, child.generation);
        let replacement_state = world.authority.authorities[replacement.slot as usize];
        close_permit(&mut world, &mut b_table, b_prepared);
        assert_eq!(world.usage(), (0, 0, 0, true));
        world.authority.recycle_permits_of(b);
        assert_eq!(world.usage(), (0, 1, 0, true));
        close_permit(&mut world, &mut a_table, a_prepared);
        world.finalize(a);
        assert!(matches!(
            world.authority.authorities[world.issuer.slot as usize],
            LaunchAuthoritySlot::Vacant { .. }
        ));
        assert_eq!(
            world.authority.authorities[replacement.slot as usize],
            replacement_state
        );
        let before = world.authority.authorities;
        world.authority.recycle_permits_of(b);
        world
            .authority
            .preflight_owned_system_launch_close(world.roots[0].process, child)
            .unwrap();
        world.authority.commit_owned_system_launch_close(child);
        assert_eq!(world.authority.authorities, before);
    }
}

#[test]
fn system9_child_slot_reuse_preserves_two_live_debits_until_real_d90() {
    let mut world = World::new(9, 2, 1, 1);
    let mut a_table = HandleTable::new();
    let (a_raw, a) = world.derive(&mut a_table, 1);
    let (a_prepared, a_permit, a_lease) = world.prepare(&mut a_table, a, 1);
    world.stage_self(&mut a_table, a_permit, 0).unwrap();
    assert_eq!(world.usage(), (1, 1, 1, false));
    let a_fact = world.commit(&mut a_table, a_permit, a_lease);
    assert_eq!(world.usage(), (1, 1, 0, false));
    world.authority.retire_system_launch_child(a).unwrap();
    assert_eq!(world.usage(), (0, 1, 0, false));
    let mut b_table = HandleTable::new();
    let (_, b) = world.derive(&mut b_table, 2);
    assert_eq!(a.slot, b.slot);
    assert_ne!(a.generation, b.generation);
    let (b_prepared, b_permit, b_lease) = world.prepare(&mut b_table, b, 2);
    let b_fact = world.commit(&mut b_table, b_permit, b_lease);
    assert_eq!(world.usage(), (1, 0, 0, false));
    let b_usage = world.authority.authority_usage(b).unwrap();
    assert_eq!(
        world.authority.retire_system_launch_child(a),
        Err(KernelStatus::StaleHandle)
    );
    world
        .authority
        .preflight_owned_system_launch_close(world.owner(), a)
        .unwrap();
    assert_eq!(a_table.take_launch_authority_observation(a_raw).unwrap(), a);
    world.authority.commit_owned_system_launch_close(a);
    close_permit(&mut world, &mut a_table, a_prepared);
    assert_eq!(world.usage(), (1, 0, 0, false));
    let a_completion = world.finalize(a_fact);
    assert_eq!(world.usage(), (1, 1, 0, false));
    assert_eq!(world.authority.authority_usage(b), Ok(b_usage));
    assert_eq!(
        world.authority.completion_record(a_fact.process),
        Ok(a_completion)
    );
    world
        .authority
        .begin_reclaim(a_fact.process, a_completion.exit)
        .unwrap();
    assert_eq!(world.usage(), (1, 1, 0, false));
    world.finalize(b_fact);
    close_permit(&mut world, &mut b_table, b_prepared);
    assert_eq!(world.usage(), (1, 2, 0, false));
    world.authority.retire_system_launch_child(b).unwrap();
    let old_issuer = world.issuer;
    world
        .authority
        .close_system_launch_issuer(old_issuer)
        .unwrap();
    let replacement = world
        .authority
        .mint_system_launch_issuer(SystemLaunchIssuerScope {
                checked_source: None,
            owner: world.owner(),
            workspace: a_fact.context.workspace,
            abi_revision: KERNEL_ABI_REVISION,
            execution_class: ExecutionClass::NativeRv64Integer,
            deadline: AbsoluteDeadline::new(100, 3),
            child_budget: 1,
            draft_budget: 1,
            resource_budget: 0,
        })
        .unwrap();
    assert_eq!(old_issuer.slot, replacement.slot);
    assert_ne!(old_issuer.generation, replacement.generation);
    let before = world.authority.authorities;
    world
        .authority
        .begin_reclaim(a_fact.process, a_completion.exit)
        .unwrap();
    assert_eq!(world.authority.authorities, before);
}

#[test]
fn closing_max_epoch_owner_finalizes_before_late_target_without_losing_debit() {
    let mut world = World::new(9, 1, 1, 1);
    let mut table = HandleTable::new();
    let (_, child) = world.derive(&mut table, 1);
    let (prepared, permit, lease) = world.prepare(&mut table, child, 1);
    let target = world.commit(&mut table, permit, lease);
    world
        .authority
        .set_authority_revocation_epoch(world.issuer, u32::MAX)
        .unwrap();
    assert_eq!(world.usage(), (1, 0, 0, true));
    let owner = *world.roots.last().unwrap();
    world.finalize(owner);
    assert_eq!(world.usage(), (0, 0, 0, true));
    close_permit(&mut world, &mut table, prepared);
    world.finalize(target);
    assert!(matches!(
        world.authority.authorities[world.issuer.slot as usize],
        LaunchAuthoritySlot::Vacant { next_generation: 2 }
    ));
}

#[test]
fn system9_parent_draft_limit_blocks_reused_child_until_target_d90() {
    let mut world = World::new(9, 1, 1, 1);
    let mut a_table = HandleTable::new();
    let (_, a) = world.derive(&mut a_table, 1);
    let (_, a_permit, a_lease) = world.prepare(&mut a_table, a, 1);
    let a_fact = world.commit(&mut a_table, a_permit, a_lease);
    world.authority.retire_system_launch_child(a).unwrap();
    let mut b_table = HandleTable::new();
    let (_, b) = world.derive(&mut b_table, 2);
    let (space, lease, words) = world.space(2, world.scope(2));
    let raw_space = install_kernel_handle(&mut b_table, space).unwrap();
    let before = world.authority.authorities;
    let snapshot = b_table.snapshot_id();
    let next_epoch = world.authority.next_lifecycle_epoch;
    assert_eq!(
        world.authority.start_prepare(
            &mut b_table,
            b,
            &words,
            raw_space,
            TransferMode::Move,
            Deadline::new(50, 3)
        ),
        Err(KernelStatus::ResourceExhausted)
    );
    assert_eq!(world.authority.authorities, before);
    assert_eq!(b_table.snapshot_id(), snapshot);
    assert_eq!(world.authority.next_lifecycle_epoch, next_epoch);
    assert_eq!(
        world.authority.address_space_phase(space),
        Ok(AddressSpacePhase::InitialLayoutSealed)
    );
    assert_eq!(
        testutil::resolve_ref(&b_table, raw_space, HandleType::AddressSpace),
        Ok(space)
    );
    world.finalize(a_fact);
    assert_eq!(world.usage(), (1, 1, 0, false));
    let prepared = world
        .authority
        .start_prepare(
            &mut b_table,
            b,
            &words,
            raw_space,
            TransferMode::Move,
            Deadline::new(50, 3),
        )
        .unwrap();
    let permit = testutil::resolve_ref(&b_table, prepared.permit, HandleType::StartPermit).unwrap();
    let b_fact = world.commit(&mut b_table, permit, lease);
    assert_eq!(world.usage(), (1, 0, 0, false));
    world.finalize(b_fact);
    assert_eq!(world.usage(), (1, 1, 0, false));
}

#[test]
fn prepare_result_capacity_and_wrong_seal_leave_parent_child_and_space_unchanged() {
    let mut world = World::new(4, 1, 1, 1);
    let mut child_table = HandleTable::new();
    let (_, child) = world.derive(&mut child_table, 1);
    let (space, _lease, words) = world.space(1, world.scope(1));
    let mut table: HandleTable<1> = HandleTable::new();
    let raw_space = install_kernel_handle(&mut table, space).unwrap();
    let before = world.authority.authorities;
    let snapshot = table.snapshot_id();
    let next_epoch = world.authority.next_lifecycle_epoch;
    assert_eq!(
        world.authority.start_prepare(
            &mut table,
            child,
            &words,
            raw_space,
            TransferMode::Move,
            Deadline::new(50, 3)
        ),
        Err(KernelStatus::HandleTableFull)
    );
    assert_eq!(world.authority.authorities, before);
    assert_eq!(table.snapshot_id(), snapshot);
    assert_eq!(world.authority.next_lifecycle_epoch, next_epoch);
    assert_eq!(
        world.authority.address_space_phase(space),
        Ok(AddressSpacePhase::InitialLayoutSealed)
    );
    let raw_space = install_kernel_handle(&mut child_table, space).unwrap();
    let mut wrong = words;
    wrong[1] += 1; // Original descriptor launch must match the immutable layout seal.
    let snapshot = child_table.snapshot_id();
    assert_eq!(
        world.authority.start_prepare(
            &mut child_table,
            child,
            &wrong,
            raw_space,
            TransferMode::Move,
            Deadline::new(50, 3)
        ),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(world.authority.authorities, before);
    assert_eq!(child_table.snapshot_id(), snapshot);
    assert_eq!(world.authority.next_lifecycle_epoch, next_epoch);
    assert_eq!(
        world.authority.address_space_phase(space),
        Ok(AddressSpacePhase::InitialLayoutSealed)
    );
}

#[test]
fn expired_child_commit_aborts_but_terminal_close_and_parent_refund_remain_legal() {
    let mut world = World::new(4, 1, 1, 1);
    let mut table = HandleTable::new();
    let (_, child) = world.derive(&mut table, 1);
    let (prepared, permit, _lease) = world.prepare(&mut table, child, 1);
    let process = testutil::resolve_ref(&table, prepared.process, HandleType::Process).unwrap();
    world.stage_self(&mut table, permit, 0).unwrap();
    assert!(matches!(
        world.authority.start_commit_preflight(
            &mut table,
            permit,
            &mut Objects,
            Deadline::new(90, 3)
        ),
        Err(KernelStatus::DeadlineExceeded)
    ));
    assert_eq!(world.usage(), (1, 0, 0, false));
    close_permit(&mut world, &mut table, prepared);
    world.authority.retire_system_launch_child(child).unwrap();
    world
        .authority
        .close_system_launch_issuer(world.issuer)
        .unwrap();
    assert_eq!(world.usage(), (0, 0, 0, true));
    world.authority.recycle_permits_of(process);
    assert!(matches!(
        world.authority.authorities[world.issuer.slot as usize],
        LaunchAuthoritySlot::Vacant { next_generation: 2 }
    ));
    let before = world.authority.authorities;
    world.authority.recycle_permits_of(process);
    assert_eq!(world.authority.authorities, before);
}

struct Retains {
    fail: bool,
    live: usize,
}
impl ObjectAccess for Retains {
    fn current_revocation(&self, object: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        Objects.current_revocation(object)
    }
    fn buffer_len(&self, object: ObjectRef) -> Result<usize, KernelStatus> {
        Objects.buffer_len(object)
    }
    fn read_buffer_exact(&self, object: ObjectRef, out: &mut [u8]) -> Result<(), KernelStatus> {
        Objects.read_buffer_exact(object, out)
    }
    fn retain(&mut self, _: ObjectRef) -> Result<(), KernelStatus> {
        if self.fail && self.live == 1 {
            return Err(KernelStatus::ProviderDead);
        }
        self.live += 1;
        Ok(())
    }
    fn release(&mut self, _: ObjectRef) {
        self.live -= 1;
    }
}

#[test]
fn batch_staging_counts_actual_handles_and_rolls_back_failed_retain_before_charging() {
    let mut world = World::new(4, 2, 2, 2);
    let mut table = HandleTable::new();
    let mut scope = world.scope(1);
    scope.resource_budget = 2;
    let raw = world
        .authority
        .derive_system_launch_authority(
            &mut table,
            world.owner(),
            world.issuer,
            scope,
            Deadline::new(50, 3),
        )
        .unwrap();
    let child = testutil::resolve_ref(&table, raw, HandleType::LaunchAuthority).unwrap();
    let (prepared, permit, _lease) = world.prepare(&mut table, child, 1);
    let process = testutil::resolve_ref(&table, prepared.process, HandleType::Process).unwrap();
    let ceiling = GrantCeiling::new(
        GrantBounds::new(Rights::NONE, Deadline::new(80, 3), 2, 1),
        RevocationStamp::new(11, 9),
    );
    let first = table
        .issue(ObjectRef::new(HandleType::File, 7, 1).unwrap(), ceiling)
        .unwrap();
    let second = table
        .issue(ObjectRef::new(HandleType::File, 8, 1).unwrap(), ceiling)
        .unwrap();
    let bounds = GrantBounds::new(Rights::NONE, Deadline::new(80, 3), 1, 0);
    let requests = [
        TransferRequest {
            source: first,
            mode: TransferMode::Delegate,
            requested: bounds,
        },
        TransferRequest {
            source: second,
            mode: TransferMode::Delegate,
            requested: bounds,
        },
    ];
    let before = world.authority.authorities;
    let source_snapshot = table.snapshot_id();
    let target_snapshot = world.authority.handles(process).unwrap().snapshot_id();
    let mut objects = Retains {
        fail: true,
        live: 0,
    };
    assert_eq!(
        world.authority.start_stage_handles(
            &mut table,
            world.owner(),
            permit,
            &requests,
            &[0, 1],
            &mut objects
        ),
        Err(KernelStatus::ProviderDead)
    );
    assert_eq!(objects.live, 0);
    assert_eq!(world.authority.authorities, before);
    assert_eq!(table.snapshot_id(), source_snapshot);
    assert_eq!(
        world.authority.handles(process).unwrap().snapshot_id(),
        target_snapshot
    );
    assert!(matches!(
        world.authority.permits[permit.slot as usize],
        PermitSlot::Prepared {
            coordinator: None,
            ..
        }
    ));
    objects.fail = false;
    assert_eq!(
        world.authority.start_stage_handles(
            &mut table,
            world.owner(),
            permit,
            &requests,
            &[0, 1],
            &mut objects
        ),
        Ok(2)
    );
    assert_eq!(world.usage(), (1, 1, 2, false));
    assert_eq!(world.authority.authority_usage(child).unwrap().1, 2);
    let mut other_table = HandleTable::new();
    let (_, other) = world.derive(&mut other_table, 2);
    let (_, other_permit, _lease) = world.prepare(&mut other_table, other, 2);
    let before = world.authority.authorities;
    assert_eq!(
        world.stage_self(&mut other_table, other_permit, 0),
        Err(KernelStatus::ResourceExhausted)
    );
    assert_eq!(world.authority.authorities, before);
    world
        .authority
        .close_permit(&mut table, permit, &mut objects)
        .unwrap();
    assert_eq!(objects.live, 0);
    assert_eq!(world.usage(), (2, 0, 0, false));
}

#[test]
fn derive_rejects_widening_wrong_owner_table_and_authority_exhaustion_atomically() {
    let mut world = World::new(9, 2, 1, 1);
    let owner = world.owner();
    for case in 0..10 {
        let mut scope = world.scope(1);
        let mut caller = owner;
        let mut now = Deadline::new(50, 3);
        match case {
            0 => scope.subject = ExecutionSubject::User(UserId::new(10).unwrap()),
            1 => scope.subject = world.roots[0].context.subject,
            2 => scope.workspace.generation += 1,
            3 => scope.abi_revision -= 1,
            4 => scope.deadline = AbsoluteDeadline::new(101, 3),
            5 => scope.draft_budget = 3,
            6 => scope.resource_budget = 2,
            7 => caller.generation += 1,
            8 => now = Deadline::new(90, 3),
            9 => now = Deadline::new(50, 4),
            _ => unreachable!(),
        }
        let mut table: HandleTable<8> = HandleTable::new();
        let before = world.authority.authorities;
        let snapshot = table.snapshot_id();
        assert!(world
            .authority
            .derive_system_launch_authority(&mut table, caller, world.issuer, scope, now)
            .is_err());
        assert_eq!(world.authority.authorities, before);
        assert_eq!(table.snapshot_id(), snapshot);
    }
    let mut full: HandleTable<0> = HandleTable::new();
    let before = world.authority.authorities;
    assert_eq!(
        world.authority.derive_system_launch_authority(
            &mut full,
            owner,
            world.issuer,
            world.scope(1),
            Deadline::new(50, 3)
        ),
        Err(KernelStatus::HandleTableFull)
    );
    assert_eq!(world.authority.authorities, before);
    let mut table = HandleTable::new();
    world.derive(&mut table, 1);
    let before = world.authority.authorities;
    let snapshot = table.snapshot_id();
    assert_eq!(
        world.authority.derive_system_launch_authority(
            &mut table,
            owner,
            world.issuer,
            world.scope(2),
            Deadline::new(50, 3)
        ),
        Err(KernelStatus::ResourceExhausted)
    );
    assert_eq!(world.authority.authorities, before);
    assert_eq!(table.snapshot_id(), snapshot);
    // Isolate the physical LA capacity gate from the live-child quota gate.
    let mut full_world = World::new(9, 2, 1, 2);
    let mut table = HandleTable::new();
    full_world.derive(&mut table, 1);
    let before = full_world.authority.authorities;
    let snapshot = table.snapshot_id();
    assert_eq!(
        full_world.authority.derive_system_launch_authority(
            &mut table,
            full_world.owner(),
            full_world.issuer,
            full_world.scope(2),
            Deadline::new(50, 3)
        ),
        Err(KernelStatus::ResourceExhausted)
    );
    assert_eq!(full_world.authority.authorities, before);
    assert_eq!(table.snapshot_id(), snapshot);
}

#[test]
fn aggregate_staging_failure_and_revocation_abort_preserve_terminal_draft_debit() {
    let mut world = World::new(4, 2, 1, 2);
    let mut a_table = HandleTable::new();
    let (_, a) = world.derive(&mut a_table, 1);
    let (a_prepared, a_permit, a_lease) = world.prepare(&mut a_table, a, 1);
    world.stage_self(&mut a_table, a_permit, 0).unwrap();
    let mut b_table = HandleTable::new();
    let (_, b) = world.derive(&mut b_table, 2);
    let (b_prepared, b_permit, _b_lease) = world.prepare(&mut b_table, b, 2);
    let before = world.authority.authorities;
    let snapshot = b_table.snapshot_id();
    assert_eq!(
        world.stage_self(&mut b_table, b_permit, 0),
        Err(KernelStatus::ResourceExhausted)
    );
    assert_eq!(world.authority.authorities, before);
    assert_eq!(b_table.snapshot_id(), snapshot);
    assert_eq!(
        world
            .authority
            .handles(
                testutil::resolve_ref(&b_table, b_prepared.process, HandleType::Process).unwrap()
            )
            .unwrap()
            .pending(),
        0
    );
    world
        .authority
        .close_system_launch_issuer(world.issuer)
        .unwrap();
    assert_eq!(
        world.authority.retire_system_launch_child(a),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(
        world.stage_self(&mut b_table, b_permit, 0),
        Err(KernelStatus::StalePermit)
    );
    assert!(matches!(
        world.authority.start_commit_preflight(
            &mut a_table,
            a_permit,
            &mut Objects,
            Deadline::new(100, 3)
        ),
        Err(KernelStatus::StalePermit)
    ));
    assert_eq!(world.usage(), (2, 0, 0, true));
    assert!(matches!(
        world.authority.permits[a_permit.slot as usize],
        PermitSlot::Aborted { .. }
    ));
    close_permit(&mut world, &mut b_table, b_prepared);
    assert_eq!(world.usage(), (2, 0, 0, true));
    let a_process =
        testutil::resolve_ref(&a_table, a_prepared.process, HandleType::Process).unwrap();
    let b_process =
        testutil::resolve_ref(&b_table, b_prepared.process, HandleType::Process).unwrap();
    world.authority.retire_system_launch_child(a).unwrap();
    world.authority.retire_system_launch_child(b).unwrap();
    assert_eq!(world.usage(), (0, 0, 0, true));
    // Focused original D90 permit-recycler seam for genuine Aborted permits. The ordinary
    // unpublished typed final-release wrapper remains the F2 delivery gate.
    world.authority.recycle_permits_of(a_process);
    assert_eq!(world.usage(), (0, 1, 0, true));
    world.authority.recycle_permits_of(a_process);
    assert_eq!(world.usage(), (0, 1, 0, true));
    close_permit(&mut world, &mut a_table, a_prepared);
    world.authority.recycle_permits_of(b_process);
    assert!(matches!(
        world.authority.authorities[world.issuer.slot as usize],
        LaunchAuthoritySlot::Vacant { next_generation: 2 }
    ));
    let before = world.authority.authorities;
    world.authority.recycle_permits_of(a_process);
    world.authority.recycle_permits_of(b_process);
    assert_eq!(world.authority.authorities, before);
    drop(a_lease);
}

#[cfg(feature="formal-m1")]
#[test]
fn retained_identity_admission_crosses_exact_pair_into_original_user_la_owner() {
    use crate::production_runtime::user_admission::commit_user_admission_handoff;
    use crate::endpoint::{EndpointAuthority,EndpointPublication};
    use shared::local_workspace_channel::{KernelInstance,RequestBinding,user_admission::{UserAdmission,INTERFACE_ID},binding::{ChannelBinding,NO_ADVERTISEMENTS}};
    let right=shared::kernel_abi::PROCESS_RIGHT_IMPORT_USER_ADMISSION;
    assert_eq!(shared::kernel_abi::PROCESS_KNOWN_RIGHTS,3);
    assert_eq!(shared::system_boot::ASSEMBLER_PROCESS_SELF_RIGHTS & right,0);
    assert_eq!(packaging::qemu_virt_m1_c3::m1_assembler_initial_handle_intents(false)[0].rights & right,right);
    assert_eq!(packaging::qemu_virt_m1_c3::m1_assembler_initial_handle_intents(true)[0].rights & right,0);
    let mut world=World::new(1,1,1,1);
    let owner=world.owner();
    let workspace=world.roots[0].context.workspace;
    let normal=KernelInstance {workspace_id:workspace.workspace.raw(),workspace_generation:workspace.generation,
        kernel_generation:70,kernel_revision:[2;32]};
    let system=KernelInstance {workspace_id:99,workspace_generation:1,kernel_generation:71,kernel_revision:[3;32]};
    let pair=ChannelBinding { peer_startup_checkpoint: None,machine_epoch:4,channel_generation:5,local:normal,peer:system,peer_exports:NO_ADVERTISEMENTS};
    let claims=shared::identity_admission::Claims {user_id:10,credential_id:12,credential_generation:1,
        normal_workspace:normal.workspace_id,normal_generation:normal.workspace_generation,clock_epoch:3,
        identity_revision:21,membership_epoch:22,expires_ticks:90,seat_process_slot:8,seat_process_generation:1};
    let provider=ObjectRef::new(HandleType::Process,30,1).unwrap();
    let wrong_provider=ObjectRef::new(HandleType::Process,31,1).unwrap();
    let mut arena=EndpointArena::<4,2>::new();
    let mut waits=WaitCore::<2,4,4>::new();
    let mut endpoints=EndpointAuthority::new(&mut arena,&mut waits);
    let endpoint=endpoints.create_unpublished(provider,1).unwrap();
    endpoints.publish_fixture(endpoint,provider,EndpointPublication {package_instance_id:[1,0],workspace_id:[99,0],
        interface_id:shared::identity_service::INTERFACE_ID,interface_revision:shared::identity_service::INTERFACE_REVISION,
        operation_set_id:shared::identity_service::OPERATION_SET_ID,invocation_policy_id:1}).unwrap();
    let reference=endpoints.mint_service_reference(endpoint,provider,7,INTERFACE_ID,claims.words()).unwrap();
    let mut published=false;
    assert_eq!(commit_user_admission_handoff(&mut endpoints,reference,wrong_provider,|_,_|{published=true;Ok(())}),Err(KernelStatus::OperationDenied));
    assert!(!published);
    assert_eq!(commit_user_admission_handoff(&mut endpoints,reference,provider,|_,_|Err(KernelStatus::WouldBlock)),Err(KernelStatus::WouldBlock));
    assert!(endpoints.resolve_service_reference(reference,INTERFACE_ID).is_ok());
    let mut frame=None;
    assert_eq!(commit_user_admission_handoff(&mut endpoints,reference,provider,|key,facts| {
        frame=Some(UserAdmission {binding:RequestBinding {machine_epoch:4,channel_generation:5,sequence:1,
            export_id:3,export_generation:key,source:system,destination:normal},facts}.encode().unwrap());Ok(())
    }),Ok(7));
    assert_eq!(endpoints.resolve_service_reference(reference,INTERFACE_ID),Err(KernelStatus::OperationDenied));
    assert_eq!(commit_user_admission_handoff(&mut endpoints,reference,provider,|_,_|panic!("revoked replay cannot publish")),Err(KernelStatus::OperationDenied));
    let admission=UserAdmission::decode(&frame.unwrap()).unwrap().require_pair(pair,true).unwrap();
    assert!(admission.require_pair(ChannelBinding {channel_generation:6,..pair},true).is_err());
    let user=shared::identity_admission::Claims::from_words(admission.facts).unwrap();
    let imported=world.authority.import_user_launch_authority(owner,UserId::new(user.user_id).unwrap(),workspace,
        AbsoluteDeadline::new(user.expires_ticks,user.clock_epoch),Deadline::new(50,3)).unwrap();
    let object=world.authority.process_handle_table(owner).unwrap().resolve(imported,HandleType::LaunchAuthority,Rights::NONE).unwrap().object;
    assert!(matches!(world.authority.authorities[object.slot as usize],LaunchAuthoritySlot::Occupied {
        scope:LaunchAuthorityScope {subject:ExecutionSubject::User(id),workspace:w,deadline,draft_budget:1,..},..
    } if id.raw()==10 && w==workspace && deadline==AbsoluteDeadline::new(90,3)));
    world.authority.close_local_system_launch_authority(owner,imported).unwrap();
    assert!(world.authority.process_handle_table(owner).unwrap().resolve(imported,HandleType::LaunchAuthority,Rights::NONE).is_err());
    assert_eq!(world.authority.import_user_launch_authority(owner,UserId::new(10).unwrap(),workspace,
        AbsoluteDeadline::new(90,3),Deadline::new(90,3)),Err(KernelStatus::DeadlineExceeded));
}
