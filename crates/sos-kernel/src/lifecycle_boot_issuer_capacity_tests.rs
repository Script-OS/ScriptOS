//! Internal capacity custody only: no machine issuer approval, grant or Native exposure.
extern crate std;
use super::tests::build_launch_unpublished_space;
use super::*;
use crate::fault::{ResidentCapabilityKey, ScrubbedResidentReceipt};

type Authority = StartCommitAuthority<4, 4, 4, 4, 4, 4, NoopPublication<4, 4>, 68>;
type Fault = FaultDispatchAuthority<4, 4, MAX_LAYOUT_MAPPINGS>;
type Resident = ResidentPageAuthority<32, 32>;

struct NoExternalRelease;
impl ObjectAccess for NoExternalRelease {
    fn current_revocation(&self, _: ObjectRef) -> Result<RevocationStamp, KernelStatus> {
        panic!("issuer capacity and ProcessSelf belong to lifecycle");
    }
    fn buffer_len(&self, _: ObjectRef) -> Result<usize, KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }
    fn read_buffer_exact(&self, _: ObjectRef, _: &mut [u8]) -> Result<(), KernelStatus> {
        Err(KernelStatus::WrongHandleType)
    }
    fn retain(&mut self, _: ObjectRef) -> Result<(), KernelStatus> {
        panic!("no external handle is installed");
    }
    fn release(&mut self, _: ObjectRef) {
        panic!("issuer reservation must use typed cancellation");
    }
}

fn root(
    authority: &mut Authority,
    fault: &mut Fault,
    resident: &mut Resident,
) -> (
    BootRootLaunchDraft,
    UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>,
    [u8; 32],
) {
    let generation = BootGenerationId::new(70).unwrap();
    let role = RootRoleId::new(7).unwrap();
    let launch = LaunchOperationId::new(100).unwrap();
    let assembly = AssemblyRevision::new(33).unwrap();
    let space = authority.address_space_begin().unwrap();
    let mut capacity = authority
        .reserve_boot_root_launch_capacity(space, generation, role, 1)
        .unwrap();
    authority
        .reserve_boot_system_launch_issuer_capacity(&mut capacity, 1)
        .unwrap();
    let issuer = capacity.system_issuer().unwrap();
    let mut layout = testutil::fixture_boot_layout(launch, assembly);
    layout.seal.pager = InitialPagerMode::BootWired { generation, role };
    let (layout, _, lease, _) =
        build_launch_unpublished_space(authority, fault, resident, layout, space, None, false);
    let seal = initial_layout_seal_digest(&layout.seal);
    let plan = authority
        .prepare_boot_root_launch_draft(
            &capacity,
            BootRootLaunchSpec {
                context: BoundExecutionContext {
                    subject: ExecutionSubject::BootRoot { generation, role },
                    workspace: testutil::fixture_scope(1).workspace,
                    package_instance: PackageInstanceId::new(1).unwrap(),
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
    let draft = authority.commit_boot_root_launch_draft(capacity, plan);
    assert_eq!(draft.system_issuer(), Some(issuer));
    (draft, lease, seal)
}

fn ledger_plan(
    draft: &BootRootLaunchDraft,
    seal: [u8; 32],
    issuer: Option<ObjectRef>,
    table: HandleTableSnapshotId,
) -> BootRootStartPlan {
    crate::boot_generation_ledger::boot_root_start_plan_for_test(
        draft.boot_generation,
        1,
        0,
        draft.process,
        draft.thread,
        draft.permit,
        draft.role,
        draft.address_space,
        draft.authority,
        issuer,
        draft.launch,
        draft.context,
        draft.lifecycle_epoch,
        seal,
        table,
        None,
    )
}

#[test]
fn boot_issuer_capacity_rejects_unproduced_start_and_wrong_draft_identity() {
    let mut authority = Authority::new(NoopPublication::new());
    let mut fault = Fault::armed_for_test();
    let mut resident = Resident::new(ResidentCapabilityKey::for_test());
    let (mut draft, _lease, seal) = root(&mut authority, &mut fault, &mut resident);
    let issuer = draft.system_issuer().unwrap();
    let before = authority.authorities;
    let table = authority.handles(draft.process).unwrap().snapshot_id();
    let plan = ledger_plan(&draft, seal, Some(issuer), table);
    let rehydrated = authority.boot_launch_draft_from_ledger(plan).unwrap();
    assert_eq!(rehydrated.system_issuer(), Some(issuer));
    assert_eq!(
        authority
            .boot_launch_draft_from_ledger(ledger_plan(&draft, seal, None, table),)
            .err(),
        Some(KernelStatus::StalePermit)
    );
    assert_eq!(authority.authorities, before);
    assert_eq!(
        authority
            .preflight_boot_start_commit(
                &draft,
                None,
                table,
                &NoExternalRelease,
                Deadline::new(50, 3),
            )
            .err(),
        Some(KernelStatus::OperationDenied)
    );
    assert_eq!(authority.authorities, before);
    assert!(authority
        .mint_system_launch_issuer(SystemLaunchIssuerScope {
                checked_source: None,
            owner: draft.process,
            workspace: draft.context.workspace,
            abi_revision: KERNEL_ABI_REVISION,
            execution_class: ExecutionClass::NativeRv64Integer,
            deadline: AbsoluteDeadline::new(100, 3),
            child_budget: 1,
            draft_budget: 1,
            resource_budget: 1,
        })
        .is_err());
    assert_eq!(authority.authorities, before);
    assert_eq!(
        authority.revoke_launch_authority(draft.authority),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(
        authority.set_authority_revocation_epoch(draft.authority, u32::MAX),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(authority.authorities, before);

    draft.system_issuer = None;
    assert_eq!(
        authority.prepare_boot_root_handle_abort(&draft).err(),
        Some(KernelStatus::StalePermit)
    );
    assert_eq!(
        authority.prepare_boot_start_failure(&draft, None).err(),
        Some(KernelStatus::StalePermit)
    );
    draft.system_issuer = Some(issuer);
    for case in 0..4 {
        let LaunchAuthoritySlot::BootIssuerReserved {
            generation,
            boot_generation,
            role,
            owner,
            ..
        } = &mut authority.authorities[issuer.slot as usize]
        else {
            unreachable!();
        };
        match case {
            0 => *generation += 1,
            1 => *boot_generation = BootGenerationId::new(71).unwrap(),
            2 => *role = RootRoleId::new(8).unwrap(),
            3 => owner.generation += 1,
            _ => unreachable!(),
        }
        let rejected = authority.authorities;
        assert_eq!(
            authority.prepare_boot_root_handle_abort(&draft).err(),
            Some(KernelStatus::StalePermit)
        );
        assert_eq!(
            authority.prepare_boot_start_failure(&draft, None).err(),
            Some(KernelStatus::StalePermit)
        );
        assert_eq!(authority.authorities, rejected);
        assert_eq!(
            authority.handles(draft.process).unwrap().snapshot_id(),
            table
        );
        assert_eq!(
            authority.process_lifecycle(draft.process),
            Ok(ProcessLifecycle::Prepared)
        );
        authority.authorities = before; // Reset this private adversarial fixture for the next case.
    }
}

#[test]
fn boot_issuer_capacity_cancels_once_through_original_unpublished_d90() {
    for staged in [false, true] {
        let mut authority = Authority::new(NoopPublication::new());
        let mut fault = Fault::armed_for_test();
        let mut resident = Resident::new(ResidentCapabilityKey::for_test());
        let (draft, lease, seal) = root(&mut authority, &mut fault, &mut resident);
        let issuer = draft.system_issuer().unwrap();
        if staged {
            let mut handles = [Some(
                authority
                    .prepare_boot_process_self_handle(
                        &draft,
                        0,
                        GrantBounds::new(
                            Rights::from_bits(
                                shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
                            ),
                            Deadline::new(90, 3),
                            1,
                            0,
                        ),
                    )
                    .unwrap(),
            )];
            let plan = authority
                .prepare_boot_root_handle_staging(&draft, &handles)
                .unwrap();
            authority.commit_boot_root_handle_staging(&draft, plan, &mut handles);
        }
        let table = authority.handles(draft.process).unwrap().snapshot_id();
        let original_plan = ledger_plan(&draft, seal, Some(issuer), table);
        let before = authority.authorities;
        assert_eq!(
            authority
                .preflight_boot_start_commit(
                    &draft,
                    None,
                    table,
                    &NoExternalRelease,
                    Deadline::new(50, 3),
                )
                .err(),
            Some(KernelStatus::OperationDenied)
        );
        assert_eq!(authority.authorities, before);
        assert_eq!(
            authority.handles(draft.process).unwrap().snapshot_id(),
            table
        );
        // The complete original detach/table/fault/failure set is prepared before any effect.
        let detach = authority
            .preflight_boot_unpublished_detach_from_draft(&draft, seal, &lease, &fault, &resident)
            .unwrap();
        let rollback = fault.prepare_unpublished_fault_rollback(&lease).unwrap();
        let abort = authority.prepare_boot_root_handle_abort(&draft).unwrap();
        let failure = authority.prepare_boot_start_failure(&draft, None).unwrap();
        authority.commit_boot_unpublished_detach(detach, &mut resident);
        let rollback = fault
            .commit_unpublished_fault_rollback(lease, rollback)
            .unwrap();
        assert_eq!(
            authority.commit_boot_root_handle_abort(abort, &mut NoExternalRelease),
            usize::from(staged)
        );
        let termination = authority.commit_boot_start_failure(failure, 0);
        assert_eq!(termination.cause, TerminationCause::StartFailed);
        assert!(matches!(authority.authorities[issuer.slot as usize],
            LaunchAuthoritySlot::Vacant { next_generation } if next_generation == issuer.generation + 1));

        // A real new BootRoot capacity uses A's returned issuer slot as B's root LA, and owns
        // its own issuer reservation. Both stay protected while A completes the original D90.
        let new_space = authority.address_space_begin().unwrap();
        let mut replacement = authority
            .reserve_boot_root_launch_capacity(
                new_space,
                BootGenerationId::new(71).unwrap(),
                RootRoleId::new(8).unwrap(),
                1,
            )
            .unwrap();
        authority
            .reserve_boot_system_launch_issuer_capacity(&mut replacement, 1)
            .unwrap();
        assert_eq!(replacement.authority().slot, issuer.slot);
        assert_ne!(replacement.authority().generation, issuer.generation);
        let before = authority.authorities;
        let observe = |authority: &Authority| {
            (
                authority.process_lifecycle(replacement.process()),
                authority.thread_lifecycle(replacement.thread()),
                authority.address_space_phase(new_space),
                authority
                    .publication
                    .handles(replacement.process_slot)
                    .snapshot_id(),
                authority
                    .publication
                    .handles(replacement.process_slot)
                    .pending(),
                authority
                    .publication
                    .handles(replacement.process_slot)
                    .occupied(),
                authority.next_lifecycle_epoch,
            )
        };
        let replacement_before = observe(&authority);
        assert_eq!(
            authority.prepare_boot_start_failure(&draft, None).err(),
            Some(KernelStatus::StalePermit)
        );
        assert_eq!(
            authority.prepare_boot_root_handle_abort(&draft).err(),
            Some(KernelStatus::StalePermit)
        );
        assert_eq!(authority.authorities, before);
        assert_eq!(observe(&authority), replacement_before);
        assert!(
            matches!(authority.processes[replacement.process_slot], ProcessSlot::BootReserved {
            generation, boot_generation, role,
        } if generation == replacement.process().generation
            && boot_generation == replacement.boot_generation() && role == replacement.role())
        );
        assert!(
            matches!(authority.threads[replacement.thread_slot], ThreadSlot::BootReserved {
            generation, process, boot_generation, role,
        } if generation == replacement.thread().generation && process == replacement.process()
            && boot_generation == replacement.boot_generation() && role == replacement.role())
        );
        while let Some(request) = authority
            .next_resident_scrub_request(draft.process, termination.exit, &resident)
            .unwrap()
        {
            let receipt =
                ScrubbedResidentReceipt::from_hivebase(request.page(), request.backing_operation())
                    .unwrap();
            authority
                .commit_resident_scrub(draft.process, termination.exit, &mut resident, receipt)
                .unwrap();
        }
        let mut waits: WaitCore<4, 4, 4> = WaitCore::new();
        let finalization = authority
            .prepare_unpublished_rollback_final_release(
                &draft, 0, seal, rollback, &resident, &waits,
            )
            .unwrap();
        let completion = authority.commit_unpublished_rollback_final_release(
            finalization,
            &mut waits,
            &mut resident,
        );
        crate::completion_record::assert_observation(&completion);
        assert_eq!(completion.process, draft.process);
        assert_eq!(completion.termination, termination);
        assert_eq!(
            completion.address_space_closure.kind(),
            AddressSpaceClosureKind::UnpublishedRollback
        );
        for object in [
            replacement.authority(),
            replacement.system_issuer().unwrap(),
        ] {
            assert_eq!(
                authority.authorities[object.slot as usize],
                before[object.slot as usize]
            );
        }
        assert_eq!(observe(&authority), replacement_before);
        assert!(
            matches!(authority.prepare_boot_root_terminal_cleanup_from_ledger(
            original_plan, replacement.process(),
        ).unwrap(), PreparedBootRootTerminalCleanup::AlreadyCompleted(record) if record == completion)
        );
        assert_eq!(observe(&authority), replacement_before);
        assert!(
            matches!(authority.permits[replacement.permit_slot], PermitSlot::BootReserved {
            generation, process, boot_generation, role,
        } if generation == replacement.permit().generation && process == replacement.process()
            && boot_generation == replacement.boot_generation() && role == replacement.role())
        );
        for object in [
            replacement.authority(),
            replacement.system_issuer().unwrap(),
        ] {
            assert_eq!(
                authority.authorities[object.slot as usize],
                before[object.slot as usize]
            );
        }
        assert!(matches!(
            authority.authorities[draft.authority.slot as usize],
            LaunchAuthoritySlot::Vacant { next_generation: 2 }
        ));
        assert_eq!(
            authority.handles(draft.process).err(),
            Some(KernelStatus::StaleHandle)
        );
        assert!(authority
            .abort_boot_root_launch_capacity(replacement)
            .is_ok());
        authority
            .abort_building_address_space(new_space, &mut resident)
            .unwrap();
    }
}
