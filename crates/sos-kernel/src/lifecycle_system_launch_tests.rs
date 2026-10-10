// Internal mechanism tests; no machine-policy approval or Native issuer delivery is claimed.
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

type Authority = StartCommitAuthority<14, 32, 16, 4, 14, 11, NoopPublication<14, 4>, 238>;
type Fault = FaultDispatchAuthority<32, 14, MAX_LAYOUT_MAPPINGS>;
type Resident = ResidentPageAuthority<256, 256>;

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
                        context: BoundExecutionContext {
                            subject: ExecutionSubject::BootRoot { generation, role },
                            workspace: testutil::fixture_scope(1).workspace,
                            package_instance: PackageInstanceId::new(index as u64 + 1).unwrap(),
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

    fn finalize(&mut self, fact: StartFact) -> CompletionRecord {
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
    a_table.close(a_raw, &mut Objects).unwrap(); // Original ABI14 generic Close remains unchanged.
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
    assert_eq!(world.usage(), (1, 0, 0, true));
    world.authority.retire_system_launch_child(child).unwrap();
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
