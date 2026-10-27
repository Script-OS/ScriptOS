extern crate std;
use super::*;
use crate::objects::ObjectAuthority;
use shared::{
    boot_memory_import::BootMemoryImportIdentity,
    kernel_abi::{MemoryControlAddressSpaceIdentity, MemoryControlProcessIdentity},
    workspace_memory_gateway::WorkspaceMemoryAction,
};

pub(crate) type Life = StartCommitAuthority<2, 2, 2, 4, 2, 2, NoopPublication, 34>;

pub(crate) fn live(mut change: impl FnMut(&mut SealedLayout)) -> (Life, StartFact) {
    let mut life = Life::new(NoopPublication::new());
    let start = live_in(&mut life, RootRoleId::new(2).unwrap(), &mut change);
    (life, start)
}

pub(crate) fn live_in<const VM: usize>(
    life: &mut StartCommitAuthority<2, 2, 2, 4, 2, 2, NoopPublication, VM>,
    role: RootRoleId,
    mut change: impl FnMut(&mut SealedLayout),
) -> StartFact {
    let generation = BootGenerationId::new(7).unwrap();
    let launch = LaunchOperationId::new(70).unwrap();
    let assembly = AssemblyRevision::new(71).unwrap();
    let mut layout = testutil::fixture_boot_layout(launch, assembly);
    layout.seal.pager = InitialPagerMode::BootWired { generation, role };
    layout.seal.layout_window_end = 1 << 38;
    let owner = ChargeOwner {
        subject: ExecutionSubject::BootRoot { generation, role },
        workspace: WorkspaceId::new(20).unwrap(),
        package_instance: PackageInstanceId::new(30).unwrap(),
    };
    for mapping in layout.mappings.iter_mut().flatten() {
        mapping.charge_owner = owner;
    }
    change(&mut layout);
    layout.seal.mapping_set_digest = testutil::layout_mapping_digest(&layout.mappings);
    let space = life.address_space_begin().unwrap();
    let capacity = life
        .reserve_boot_root_launch_capacity(space, generation, role, 0)
        .unwrap();
    for record in layout.mappings.iter().flatten().copied() {
        life.address_space_map(space, record).unwrap();
    }
    life.address_space_seal(space, layout.seal).unwrap();
    let prepared = life
        .prepare_boot_root_launch_draft(
            &capacity,
            BootRootLaunchSpec {
                context: BoundExecutionContext {
                    subject: owner.subject,
                    workspace: WorkspaceGeneration {
                        workspace: owner.workspace,
                        generation: 1,
                    },
                    package_instance: owner.package_instance,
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
    let draft = life.commit_boot_root_launch_draft(capacity, prepared);
    let objects = ObjectAuthority::<1, 16, 1, 1>::new();
    let commit = life
        .preflight_boot_start_commit(
            &draft,
            None,
            life.handles(draft.process()).unwrap().snapshot_id(),
            &objects,
            Deadline::new(50, 3),
        )
        .unwrap();
    let start = life.commit_boot_start_with(
        commit,
        BootStartPublicationEffects {
            provides_ipc: false,
            requires_device_reclaim: false,
        },
        |_, _| {},
    );
    assert_eq!(life.start_fact(start.process), Ok(start));
    start
}

pub(crate) fn request(start: StartFact) -> MemoryControlAnonymousRequest {
    MemoryControlAnonymousRequest {
        operation_id: 7,
        process: MemoryControlProcessIdentity::new(start.process.slot, start.process.generation)
            .unwrap(),
        address_space: MemoryControlAddressSpaceIdentity::new(
            start.address_space.slot,
            start.address_space.generation,
        )
        .unwrap(),
        reservation: VirtualLayoutReservationId::new(0, 1).unwrap(),
        object: BootMemoryImportIdentity {
            slot: 70,
            generation: 8,
        },
        mapping_id: 90,
        mapping_epoch: 1,
        action: WorkspaceMemoryAction::Prepare,
        method: MemoryControlAnonymousMethod::Reserve,
        gva: 0x5000_0000,
        length: 2 * vm::PAGE_SIZE,
        base_page: 0,
        page_count: 2,
        import_digest: [0x55; 32],
    }
}

fn root(life: &Life, start: StartFact) -> vm::TableRef {
    match life.address_spaces[start.address_space.slot as usize] {
        AddressSpaceSlot::Live { root, .. } | AddressSpaceSlot::Frozen { root, .. } => root,
        _ => panic!("expected retained root"),
    }
}

/// Mechanical fixture only. Production publication authenticates the real Ready MM and Endpoint
/// through boot_runtime; the journal/resident tests here use an explicitly configured raw pager.
pub(crate) fn publish<const VM: usize>(
    life: &StartCommitAuthority<2, 2, 2, 4, 2, 2, NoopPublication, VM>,
    fault: &mut FaultDispatchAuthority<2, 2, MAX_LAYOUT_MAPPINGS>,
    record: AnonymousVirtualLayoutReservation,
) {
    if !life
        .preflight_anonymous_layout_publication(fault, record)
        .unwrap()
    {
        return;
    }
    let binding = pager_binding(record.start.address_space);
    match fault.preflight_anonymous_view_publication(record.start, record.mapping, binding) {
        Ok(prepared) => {
            fault.commit_anonymous_view_publication(prepared);
        }
        Err(KernelStatus::AlreadyCompleted) => {}
        Err(status) => panic!("mechanical anonymous publication: {status:?}"),
    }
}

pub(crate) fn vm_capacity(life: &Life) -> (usize, usize) {
    (life.vm.free_pages(), life.vm.free_leaf_attachments())
}

#[test]
fn live_empty_virtual_release_closes_view_retries_and_advances_slot() {
    let (mut life, start) = live(|_| {});
    let mut fault = testutil::fault_for_live_layouts(&life);
    let request = request(start);
    let record = life
        .prepare_anonymous_layout(&mut fault, start, request)
        .unwrap();
    life.commit_anonymous_layout(record);
    publish(&life, &mut fault, record);
    let resident =
        ResidentPageAuthority::<2, 1>::new(crate::fault::ResidentCapabilityKey::for_test());

    life.preflight_live_anonymous_virtual_release(&fault, &resident, record)
        .unwrap();
    life.begin_live_anonymous_virtual_release(&mut fault, &resident, record)
        .unwrap();
    assert_eq!(
        fault
            .retained_anonymous_view(start, record.mapping)
            .unwrap()
            .state,
        MappingViewState::Closing
    );
    // Unknown HS outcome retries the same closing view without reopening it or allocating a slot.
    life.preflight_live_anonymous_virtual_release(&fault, &resident, record)
        .unwrap();
    assert!(fault
        .classify_fault(
            start.address_space,
            record.mapping.base,
            crate::fault::AccessKind::Read
        )
        .is_err());
    life.finish_live_anonymous_virtual_release(&mut fault, record);
    assert!(fault
        .retained_anonymous_view(start, record.mapping)
        .is_err());
    assert!(matches!(
        life.runtime_mappings[record.id.slot() as usize],
        RuntimeAddressMappingSlot::Vacant {
            next_generation: 2,
            ..
        }
    ));
}

#[test]
fn live_sparse_large_virtual_release_uses_allocated_leaf_bound() {
    let (mut life, start) = live(|_| {});
    let mut fault = testutil::fault_for_live_layouts(&life);
    let mut request = request(start);
    // 16 GiB of empty virtual space contains millions of 4 KiB pages but allocates no leaves;
    // Place it beyond the initial mappings within the fixture's 256 GiB layout window.
    request.gva = 1 << 36;
    request.length = 1 << 34;
    request.page_count = request.length / vm::PAGE_SIZE;
    let record = life
        .prepare_anonymous_layout(&mut fault, start, request)
        .unwrap();
    life.commit_anonymous_layout(record);
    publish(&life, &mut fault, record);
    let resident =
        ResidentPageAuthority::<2, 1>::new(crate::fault::ResidentCapabilityKey::for_test());

    // The proof visits the allocated page-table leaves only; it must not iterate over the
    // reservation's virtual page count.
    life.preflight_live_anonymous_virtual_release(&fault, &resident, record)
        .unwrap();
}

#[test]
fn live_virtual_release_rejects_resident_page_and_pending_fault() {
    let (mut life, start) = live(|_| {});
    let mut fault = testutil::fault_for_live_layouts(&life);
    let request = request(start);
    let record = life
        .prepare_anonymous_layout(&mut fault, start, request)
        .unwrap();
    life.commit_anonymous_layout(record);
    publish(&life, &mut fault, record);
    let mut resident =
        ResidentPageAuthority::<2, 1>::new(crate::fault::ResidentCapabilityKey::for_test());
    resident
        .reserve_anonymous_page(record.page_identity(99, 0))
        .unwrap();
    assert_eq!(
        life.preflight_live_anonymous_virtual_release(&fault, &resident, record),
        Err(KernelStatus::OperationDenied)
    );

    let thread = ThreadKey::new(start.thread.slot, start.thread.generation).unwrap();
    assert!(matches!(
        fault.dispatch_fault(
            thread,
            record.mapping.base,
            0x4000,
            crate::fault::AccessKind::Read,
            crate::fault::FaultKind::NotPresent,
            false,
        ),
        crate::fault::DispatchDecision::Captured(_)
    ));
    // The page/source is still present, and the pending fault independently blocks the proof.
    assert_eq!(
        life.preflight_live_anonymous_virtual_release(
            &fault,
            &ResidentPageAuthority::<2, 1>::new(crate::fault::ResidentCapabilityKey::for_test()),
            record
        ),
        Err(KernelStatus::OperationDenied)
    );
}

#[test]
fn live_release_pending_continues_through_d90_frozen_tail() {
    let (mut life, start) = live(|_| {});
    let mut fault = testutil::fault_for_live_layouts(&life);
    let request = request(start);
    let record = life
        .prepare_anonymous_layout(&mut fault, start, request)
        .unwrap();
    life.commit_anonymous_layout(record);
    publish(&life, &mut fault, record);
    let resident =
        ResidentPageAuthority::<2, 1>::new(crate::fault::ResidentCapabilityKey::for_test());
    life.begin_live_anonymous_virtual_release(&mut fault, &resident, record)
        .unwrap();
    freeze(&mut life, &mut fault, start);
    // The live Closing view is accepted by the existing Frozen recovery primitive; no fake Live
    // process or second reservation is created during D90 continuation.
    life.finish_exited_anonymous_layout(&mut fault, record);
    assert!(fault
        .retained_anonymous_view(start, record.mapping)
        .is_err());
    assert!(matches!(
        life.runtime_mappings[record.id.slot() as usize],
        RuntimeAddressMappingSlot::Vacant {
            next_generation: 2,
            ..
        }
    ));
}

fn pager_binding(address_space: AddressSpaceId) -> PagerBinding {
    PagerBinding {
        address_space,
        endpoint: ObjectRef::new(HandleType::Endpoint, 5, 1).unwrap(),
        pager: ObjectRef::new(HandleType::Process, 5, 1).unwrap(),
        epoch: crate::fault::PagerEpoch::new(1).unwrap(),
        budget: crate::fault::FaultBudgetPolicy {
            per_thread: 1,
            per_address_space: 2,
        },
    }
}

#[test]
fn reserve_commit_and_preserve_use_the_original_slot_without_installing_ptes() {
    let (mut life, start) = live(|_| {});
    let mut fault = testutil::fault_for_live_layouts(&life);
    let request = request(start);
    let free = life.vm.free_pages();
    let record = life
        .prepare_anonymous_layout(&mut fault, start, request)
        .unwrap();
    assert_eq!(
        life.prepare_anonymous_layout(&mut fault, start, request),
        Ok(record)
    );
    assert_eq!(
        record.mapping.population,
        MappingPopulation::AnonymousReserved
    );
    assert_eq!(record.mapping.binding.kind, MappingObjectKind::Anonymous);
    assert_eq!(record.mapping.binding.share, PageShareMode::Private);
    assert_eq!(
        record.mapping.binding.security_scope,
        SecurityScopeId::new(40).unwrap()
    );
    assert_eq!(record.mapping.charge_owner.subject, start.context.subject);
    assert!(record.mapping.read && record.mapping.write && !record.mapping.execute);
    let preserve = MemoryControlAnonymousRequest {
        method: MemoryControlAnonymousMethod::Preserve,
        base_page: 1,
        page_count: 1,
        ..request
    };
    assert_eq!(
        life.committed_anonymous_layout(start, preserve),
        Err(KernelStatus::StalePermit)
    );
    life.commit_anonymous_layout(record);
    life.commit_anonymous_layout(record);
    assert_eq!(life.committed_anonymous_layout(start, preserve), Ok(record));
    for gva in (request.gva - vm::PAGE_SIZE..request.gva + request.length + vm::PAGE_SIZE)
        .step_by(vm::PAGE_SIZE as usize)
    {
        assert_eq!(life.vm.query_perms(root(&life, start), gva), Ok(None));
    }
    assert_eq!(life.vm.free_pages(), free);
    // Prepare occupies the original fault slot/range without publishing a fault view.
    assert!(fault
        .validate_unoccupied_published_range(
            start.address_space,
            start.process,
            record.mapping.id,
            (
                request.gva - vm::PAGE_SIZE,
                request.gva + request.length + vm::PAGE_SIZE
            )
        )
        .is_err());
    for bad in [
        MemoryControlAnonymousRequest {
            object: BootMemoryImportIdentity {
                slot: 71,
                ..request.object
            },
            ..preserve
        },
        MemoryControlAnonymousRequest {
            mapping_id: 91,
            ..preserve
        },
        MemoryControlAnonymousRequest {
            mapping_epoch: 2,
            ..preserve
        },
        MemoryControlAnonymousRequest {
            gva: request.gva + vm::PAGE_SIZE,
            ..preserve
        },
        MemoryControlAnonymousRequest {
            length: 3 * vm::PAGE_SIZE,
            ..preserve
        },
        MemoryControlAnonymousRequest {
            base_page: 2,
            ..preserve
        },
        MemoryControlAnonymousRequest {
            reservation: VirtualLayoutReservationId::new(0, 2).unwrap(),
            ..preserve
        },
        MemoryControlAnonymousRequest {
            process: MemoryControlProcessIdentity::new(
                start.process.slot,
                start.process.generation + 1,
            )
            .unwrap(),
            ..preserve
        },
        MemoryControlAnonymousRequest {
            address_space: MemoryControlAddressSpaceIdentity::new(
                start.address_space.slot,
                start.address_space.generation + 1,
            )
            .unwrap(),
            ..preserve
        },
    ] {
        assert!(
            life.committed_anonymous_layout(start, bad).is_err(),
            "{bad:?}"
        );
    }
    assert_eq!(
        life.committed_anonymous_layout(
            StartFact {
                start_commit_sequence: start.start_commit_sequence + 1,
                ..start
            },
            preserve
        ),
        Err(KernelStatus::StalePermit)
    );
}

#[test]
fn anonymous_and_device_share_slot_generation_and_complete_guard_occupancy() {
    let (mut life, start) = live(|_| {});
    let mut fault = testutil::fault_for_live_layouts(&life);
    let request = request(start);
    life.prepare_anonymous_layout(&mut fault, start, request)
        .unwrap();
    assert_eq!(
        life.project_device_layout_reservation(
            &mut fault,
            start.address_space,
            request.reservation,
            0x6000_0000,
            vm::PAGE_SIZE,
            true
        ),
        Err(KernelStatus::AlreadyCompleted)
    );
    for gva in [
        request.gva - vm::PAGE_SIZE,
        request.gva,
        request.gva + request.length,
    ] {
        assert_eq!(
            life.project_device_layout_reservation(
                &mut fault,
                start.address_space,
                VirtualLayoutReservationId::new(1, 1).unwrap(),
                gva,
                vm::PAGE_SIZE,
                true
            ),
            Err(KernelStatus::OperationDenied)
        );
    }
    let second = MemoryControlAnonymousRequest {
        reservation: VirtualLayoutReservationId::new(1, 1).unwrap(),
        object: BootMemoryImportIdentity {
            slot: 71,
            generation: 8,
        },
        mapping_id: 91,
        ..request
    };
    for gva in [
        request.gva - request.length - vm::PAGE_SIZE,
        request.gva + request.length + vm::PAGE_SIZE,
    ] {
        assert_eq!(
            life.prepare_anonymous_layout(
                &mut fault,
                start,
                MemoryControlAnonymousRequest { gva, ..second }
            ),
            Err(KernelStatus::OperationDenied)
        );
    }
    assert_eq!(
        life.prepare_anonymous_layout(
            &mut fault,
            start,
            MemoryControlAnonymousRequest {
                gva: 0x6000_0000,
                mapping_id: request.mapping_id,
                ..second
            }
        ),
        Err(KernelStatus::OperationDenied)
    );
    life.project_device_layout_reservation(
        &mut fault,
        start.address_space,
        second.reservation,
        0x6000_0000,
        vm::PAGE_SIZE,
        true,
    )
    .unwrap();
    assert_eq!(
        life.prepare_anonymous_layout(
            &mut fault,
            start,
            MemoryControlAnonymousRequest {
                gva: 0x7000_0000,
                ..second
            }
        ),
        Err(KernelStatus::AlreadyCompleted)
    );
    assert_eq!(
        life.prepare_anonymous_layout(
            &mut fault,
            start,
            MemoryControlAnonymousRequest {
                reservation: VirtualLayoutReservationId::new(2, 1).unwrap(),
                gva: 0x6000_0000 + vm::PAGE_SIZE,
                ..second
            }
        ),
        Err(KernelStatus::OperationDenied)
    );
}

#[test]
fn actual_ptes_in_each_guard_or_data_page_reject_prepare_without_slot_or_vm_effects() {
    for offset in [-1i64, 0, 1, 2] {
        let (mut life, start) = live(|_| {});
        let mut fault = testutil::fault_for_live_layouts(&life);
        let request = request(start);
        let root = root(&life, start);
        let gva = (request.gva as i64 + offset * vm::PAGE_SIZE as i64) as u64;
        let perms = vm::PagePerms {
            read: true,
            write: true,
            execute: false,
        };
        life.vm.map_4k(root, gva, perms).unwrap();
        let free = life.vm.free_pages();
        assert_eq!(
            life.prepare_anonymous_layout(&mut fault, start, request),
            Err(KernelStatus::OperationDenied)
        );
        assert!(matches!(
            life.runtime_mappings[0],
            RuntimeAddressMappingSlot::Vacant {
                next_generation: 1,
                ..
            }
        ));
        assert_eq!(life.vm.query_perms(root, gva), Ok(Some(perms)));
        assert_eq!(life.vm.free_pages(), free);
    }
}

#[test]
fn abort_releases_only_prepared_placement_and_advances_generation() {
    let (mut life, start) = live(|_| {});
    let mut fault = testutil::fault_for_live_layouts(&life);
    let request = request(start);
    let record = life
        .prepare_anonymous_layout(&mut fault, start, request)
        .unwrap();
    life.abort_anonymous_layout(&mut fault, record);
    assert!(
        matches!(life.runtime_mappings[0], RuntimeAddressMappingSlot::Vacant { next_generation: 2, last_release: Some(RuntimeVirtualLayoutReservation::Anonymous(found)) } if found == record)
    );
    assert_eq!(
        life.prepare_anonymous_layout(&mut fault, start, request),
        Err(KernelStatus::StaleHandle)
    );
    life.prepare_anonymous_layout(
        &mut fault,
        start,
        MemoryControlAnonymousRequest {
            reservation: VirtualLayoutReservationId::new(0, 2).unwrap(),
            object: BootMemoryImportIdentity {
                slot: 71,
                generation: 8,
            },
            mapping_id: 91,
            ..request
        },
    )
    .unwrap();
}

#[test]
fn class_scope_charge_and_epoch_come_from_the_exact_sealed_root_layout() {
    let (mut life, start) = live(|layout| {
        let stack = layout
            .mappings
            .iter_mut()
            .flatten()
            .find(|m| m.binding.kind == MappingObjectKind::Stack)
            .unwrap();
        stack.binding.security_class = MemorySecurityClass::SystemSecret;
    });
    let mut fault = testutil::fault_for_live_layouts(&life);
    let record = life
        .prepare_anonymous_layout(&mut fault, start, request(start))
        .unwrap();
    assert_eq!(
        record.mapping.binding.security_class,
        MemorySecurityClass::SystemSecret
    );
    for drift in 0..2 {
        let (mut life, start) = live(|layout| {
            let stack = layout
                .mappings
                .iter_mut()
                .flatten()
                .find(|m| m.binding.kind == MappingObjectKind::Stack)
                .unwrap();
            if drift == 0 {
                stack.binding.security_scope = SecurityScopeId::new(41).unwrap();
            } else {
                stack.charge_owner.package_instance = PackageInstanceId::new(31).unwrap();
            }
        });
        let mut fault = testutil::fault_for_live_layouts(&life);
        assert_eq!(
            life.prepare_anonymous_layout(&mut fault, start, request(start)),
            Err(KernelStatus::StalePermit)
        );
        assert!(matches!(
            life.runtime_mappings[0],
            RuntimeAddressMappingSlot::Vacant { .. }
        ));
    }
}

#[test]
fn initial_seal_rejects_anonymous_reserved_and_sparse_large_runtime_range_is_bounded() {
    let mut initial = testutil::fixture_boot_layout(
        LaunchOperationId::new(70).unwrap(),
        AssemblyRevision::new(71).unwrap(),
    );
    let record = initial
        .mappings
        .iter_mut()
        .flatten()
        .find(|m| m.binding.kind == MappingObjectKind::Anonymous)
        .unwrap();
    record.population = MappingPopulation::AnonymousReserved;
    assert_eq!(
        initial_mapped_range(record),
        Err(KernelStatus::InvalidDescriptor)
    );
    let mut unused = Life::new(NoopPublication::new());
    let space = unused.address_space_begin().unwrap();
    assert_eq!(
        unused.address_space_map(space, *record),
        Err(KernelStatus::InvalidDescriptor)
    );

    let (mut life, start) = live(|_| {});
    let mut fault = testutil::fault_for_live_layouts(&life);
    let request = MemoryControlAnonymousRequest {
        gva: 1 << 34,
        length: 1 << 36,
        page_count: 1 << 24,
        ..request(start)
    };
    let free = life.vm.free_pages();
    life.prepare_anonymous_layout(&mut fault, start, request)
        .unwrap();
    assert_eq!(life.vm.free_pages(), free);
}

#[test]
fn exit_blocks_new_admission_and_original_slot_blocks_premature_d90_release() {
    for commit in [false, true] {
        let (mut life, start) = live(|_| {});
        let mut fault = testutil::fault_for_live_layouts(&life);
        let request = request(start);
        let record = life
            .prepare_anonymous_layout(&mut fault, start, request)
            .unwrap();
        let generation = BootGenerationId::new(7).unwrap();
        let mut waits = WaitCore::<2, 4, 4>::new();
        waits
            .bind_thread(ThreadKey::new(start.thread.slot, start.thread.generation).unwrap())
            .unwrap();
        let exit = life
            .prepare_d90_exit_freeze_without_child_abort(
                &mut fault,
                start.process,
                ExitOperationId::new(80).unwrap(),
                TerminationCause::ExitDeclared,
                TerminationActor::ProcessSelf,
                0,
                &waits,
            )
            .unwrap();
        life.commit_d90_exit_freeze_without_child_abort(&mut fault, exit, &mut waits);
        assert!(life
            .prepare_anonymous_layout(&mut fault, start, request)
            .is_err());
        if commit {
            // A commit response can arrive after exit: finish the retained slot, retain charge.
            life.commit_anonymous_layout(record);
            assert!(life
                .exited_runtime_layout_to_reclaim(generation, start.address_space)
                .is_err());
            let mut objects = ObjectAuthority::<1, 16, 1, 1>::new();
            let resident =
                ResidentPageAuthority::<1, 1>::new(crate::fault::ResidentCapabilityKey::for_test());
            assert_eq!(
                life.release_exited_runtime_layout(
                    generation,
                    request.reservation,
                    &mut objects,
                    &resident
                ),
                Err(KernelStatus::WouldBlock)
            );
        } else {
            assert!(life
                .exited_runtime_layout_to_reclaim(generation, start.address_space)
                .is_err());
            life.abort_anonymous_layout(&mut fault, record);
            assert_eq!(
                life.exited_runtime_layout_to_reclaim(generation, start.address_space),
                Ok(None)
            );
        }
    }
}

pub(crate) fn freeze<const VM: usize>(
    life: &mut StartCommitAuthority<2, 2, 2, 4, 2, 2, NoopPublication, VM>,
    fault: &mut FaultDispatchAuthority<2, 2, MAX_LAYOUT_MAPPINGS>,
    start: StartFact,
) {
    let mut waits = WaitCore::<2, 4, 4>::new();
    waits
        .bind_thread(ThreadKey::new(start.thread.slot, start.thread.generation).unwrap())
        .unwrap();
    let plan = life
        .prepare_d90_exit_freeze_without_child_abort(
            fault,
            start.process,
            ExitOperationId::new(80).unwrap(),
            TerminationCause::ExitDeclared,
            TerminationActor::ProcessSelf,
            0,
            &waits,
        )
        .unwrap();
    life.commit_d90_exit_freeze_without_child_abort(fault, plan, &mut waits);
}

#[test]
fn preserve_resident_shortage_rolls_back_only_its_exact_prefix() {
    let (mut life, start) = live(|_| {});
    let mut fault = testutil::fault_for_live_layouts(&life);
    let request = request(start);
    let record = life
        .prepare_anonymous_layout(&mut fault, start, request)
        .unwrap();
    life.commit_anonymous_layout(record);
    let preserve = MemoryControlAnonymousRequest {
        operation_id: 8,
        method: MemoryControlAnonymousMethod::Preserve,
        ..request
    };
    let mut resident =
        ResidentPageAuthority::<2, 1>::new(crate::fault::ResidentCapabilityKey::for_test());
    // Occupy an unrelated page so this exercises capacity rollback, not ownership conflict.
    let other = record.page_identity(99, 2);
    let held = resident.reserve_anonymous_page(other).unwrap();
    let free = (life.vm.free_pages(), life.vm.free_leaf_attachments());
    assert_eq!(
        life.prepare_anonymous_preserve(&mut resident, start, preserve),
        Err(KernelStatus::ResourceExhausted)
    );
    assert_eq!(
        (life.vm.free_pages(), life.vm.free_leaf_attachments()),
        free
    );
    assert_eq!(resident.anonymous_reserved_page(other), Ok(held));
    assert_eq!(
        resident.anonymous_reserved_page(record.page_identity(8, 0)),
        Err(KernelStatus::StaleHandle)
    );
    let retry = MemoryControlAnonymousRequest {
        operation_id: 9,
        page_count: 1,
        ..preserve
    };
    life.prepare_anonymous_preserve(&mut resident, start, retry)
        .unwrap();
    let page = resident
        .anonymous_reserved_page(record.page_identity(9, 0))
        .unwrap();
    assert_eq!(page.generation_for_authority(), 2);
    assert_eq!(
        life.vm.query_perms(root(&life, start), request.gva),
        Ok(None)
    );
    life.abort_anonymous_preserve(&mut resident, record, retry);
    assert_eq!(
        (life.vm.free_pages(), life.vm.free_leaf_attachments()),
        free
    );
    assert_eq!(resident.anonymous_reserved_page(other), Ok(held));
    let mut no_attachment =
        ResidentPageAuthority::<2, 0>::new(crate::fault::ResidentCapabilityKey::for_test());
    assert_eq!(
        life.prepare_anonymous_preserve(&mut no_attachment, start, preserve),
        Err(KernelStatus::ResourceExhausted)
    );
    assert_eq!(
        (life.vm.free_pages(), life.vm.free_leaf_attachments()),
        free
    );
}

#[test]
fn preserve_second_page_table_failure_restores_both_owners_and_overlap_keeps_first_promise() {
    let (mut life, start) = live(|_| {});
    let mut fault = testutil::fault_for_live_layouts(&life);
    let request = MemoryControlAnonymousRequest {
        gva: 0x501f_f000,
        ..request(start)
    };
    let record = life
        .prepare_anonymous_layout(&mut fault, start, request)
        .unwrap();
    life.commit_anonymous_layout(record);
    // The fixture already owns this L2 branch. Leave one L0 table for the first page,
    // so the next page across 2 MiB fails after the first real reservation.
    let mut unused_roots = std::vec::Vec::new();
    while life.vm.free_pages() > 1 {
        unused_roots.push(life.vm.alloc_root().unwrap());
    }
    let mut resident =
        ResidentPageAuthority::<4, 1>::new(crate::fault::ResidentCapabilityKey::for_test());
    let preserve = MemoryControlAnonymousRequest {
        operation_id: 8,
        method: MemoryControlAnonymousMethod::Preserve,
        ..request
    };
    let free = (life.vm.free_pages(), life.vm.free_leaf_attachments());
    assert_eq!(
        life.prepare_anonymous_preserve(&mut resident, start, preserve),
        Err(KernelStatus::ResourceExhausted)
    );
    assert_eq!(
        (life.vm.free_pages(), life.vm.free_leaf_attachments()),
        free
    );
    for page_index in 0..2 {
        assert_eq!(
            resident.anonymous_reserved_page(record.page_identity(8, page_index)),
            Err(KernelStatus::StaleHandle)
        );
    }
    life.vm.free_root(unused_roots.pop().unwrap()).unwrap();
    let preserve = MemoryControlAnonymousRequest {
        operation_id: 9,
        ..preserve
    };
    life.prepare_anonymous_preserve(&mut resident, start, preserve)
        .unwrap();
    assert_eq!(life.vm.free_pages(), 0);
    let first = resident
        .anonymous_reserved_page(record.page_identity(9, 0))
        .unwrap();
    assert!(life
        .prepare_anonymous_preserve(
            &mut resident,
            start,
            MemoryControlAnonymousRequest {
                operation_id: 10,
                ..preserve
            }
        )
        .is_err());
    assert_eq!(
        resident.anonymous_reserved_page(record.page_identity(9, 0)),
        Ok(first)
    );
    assert_eq!(life.vm.free_pages(), 0);
    life.abort_anonymous_preserve(&mut resident, record, preserve);
    assert_eq!(
        (life.vm.free_pages(), life.vm.free_leaf_attachments()),
        (2, free.1)
    );
}

#[test]
fn prepared_views_hold_real_capacity_and_abort_never_reuses_the_view_epoch() {
    let (mut life, start) = live(|_| {});
    let mut fault = testutil::fault_for_live_layouts(&life);
    // Keep runtime ids outside the fixture's initial 100/200/300 namespace even when
    // the implementation's view capacity grows.
    let base = MemoryControlAnonymousRequest {
        mapping_id: 1000,
        ..request(start)
    };
    let initial_count = match &life.address_spaces[start.address_space.slot as usize] {
        AddressSpaceSlot::Live { layout, .. } => layout.mappings.iter().flatten().count(),
        _ => panic!("fixture must retain its live initial layout"),
    };
    let free = vm_capacity(&life);
    let mut held = std::vec::Vec::new();
    let rejected = loop {
        let i = held.len() as u32;
        let next = MemoryControlAnonymousRequest {
            reservation: VirtualLayoutReservationId::new(i, 1).unwrap(),
            object: BootMemoryImportIdentity {
                slot: base.object.slot + i,
                ..base.object
            },
            mapping_id: base.mapping_id + i,
            gva: base.gva + u64::from(i) * 8 * vm::PAGE_SIZE,
            ..base
        };
        match life.prepare_anonymous_layout(&mut fault, start, next) {
            Ok(record) => held.push((next, record)),
            Err(status) => {
                assert_eq!(status, KernelStatus::ResourceExhausted);
                break next;
            }
        }
        assert!(
            held.len() < MAX_LAYOUT_MAPPINGS,
            "initial and prepared views must share the layout capacity"
        );
    };
    assert!(!held.is_empty());
    assert_eq!(initial_count + held.len(), MAX_LAYOUT_MAPPINGS);
    assert!(matches!(
        life.runtime_mappings[rejected.reservation.slot() as usize],
        RuntimeAddressMappingSlot::Vacant {
            next_generation: 1,
            ..
        }
    ));
    let (first_request, first) = held[0];
    let old = fault.retained_anonymous_view(start, first.mapping).unwrap();
    let last = fault
        .retained_anonymous_view(start, held.last().unwrap().1.mapping)
        .unwrap();
    for (_, record) in &held {
        assert_eq!(
            fault.published_view_observation(start.address_space, record.mapping.id),
            Err(KernelStatus::InvalidHandle)
        );
        assert_eq!(
            fault.classify_fault(
                start.address_space,
                record.mapping.base,
                crate::fault::AccessKind::Write
            ),
            Err(crate::fault::MemoryViolationReason::AddressNotInView)
        );
    }
    // Abort gives back one original view slot, not the consumed epoch or another reservation.
    life.abort_anonymous_layout(&mut fault, first);
    assert!(fault.retained_anonymous_view(start, first.mapping).is_err());
    let replacement = life
        .prepare_anonymous_layout(
            &mut fault,
            start,
            MemoryControlAnonymousRequest {
                reservation: VirtualLayoutReservationId::new(0, 2).unwrap(),
                ..first_request
            },
        )
        .unwrap();
    let replacement_view = fault
        .retained_anonymous_view(start, replacement.mapping)
        .unwrap();
    assert!(replacement_view.epoch > last.epoch && replacement_view.epoch > old.epoch);
    life.commit_anonymous_layout(replacement);
    publish(&life, &mut fault, replacement);
    assert_eq!(
        fault
            .retained_anonymous_view(start, replacement.mapping)
            .unwrap()
            .epoch,
        replacement_view.epoch
    );
    for (_, record) in held.iter().skip(1) {
        let view = fault
            .retained_anonymous_view(start, record.mapping)
            .unwrap();
        assert_eq!(view.state, MappingViewState::Prepared);
        assert!(fault
            .preflight_dynamic_view_revoke(start.address_space, start.process, record.mapping, view)
            .is_err());
        assert_eq!(
            fault.classify_fault(
                start.address_space,
                record.mapping.base,
                crate::fault::AccessKind::Write
            ),
            Err(crate::fault::MemoryViolationReason::AddressNotInView)
        );
    }
    // Once ServicePager is active, even a different ordinary dynamic install cannot steal space.
    let competitor = MappingRecord {
        id: MappingId::new(500).unwrap(),
        base: 0x7000_0000,
        ..replacement.mapping
    };
    assert!(matches!(
        fault.preflight_dynamic_view_install(
            start.address_space,
            start.process,
            competitor,
            MappingViewState::Reserved
        ),
        Err(KernelStatus::ResourceExhausted)
    ));
    assert_eq!(vm_capacity(&life), free);
}

#[test]
fn prepared_view_is_hidden_from_live_reclaim_and_frozen_publication() {
    let (mut life, start) = live(|_| {});
    let mut fault = testutil::fault_for_live_layouts(&life);
    let record = life
        .prepare_anonymous_layout(&mut fault, start, request(start))
        .unwrap();
    let held = fault
        .retained_anonymous_view(start, record.mapping)
        .unwrap();
    assert!(fault
        .d130_live_view_observation(
            start.address_space,
            start.process,
            start.lifecycle_epoch,
            record.mapping.id,
            held.epoch,
            record.mapping.base
        )
        .is_err());
    assert!(fault
        .preflight_dynamic_view_install(
            start.address_space,
            start.process,
            record.mapping,
            MappingViewState::Prepared
        )
        .is_err());
    assert!(fault
        .preflight_dynamic_view_revoke(start.address_space, start.process, record.mapping, held)
        .is_err());
    life.commit_anonymous_layout(record);
    let prepared = fault
        .preflight_anonymous_view_publication(
            start,
            record.mapping,
            pager_binding(start.address_space),
        )
        .unwrap();
    freeze(&mut life, &mut fault, start);
    assert_eq!(
        life.preflight_anonymous_layout_publication(&fault, record),
        Ok(false)
    );
    assert!(fault
        .frozen_view_observation(start.address_space, record.mapping.id)
        .is_err());
    assert!(fault
        .d130_frozen_view_observation(
            start.address_space,
            start.process,
            start.lifecycle_epoch,
            record.mapping.id,
            held.epoch,
            record.mapping.base
        )
        .is_err());
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        fault.commit_anonymous_view_publication(prepared);
    }))
    .is_err());
    assert_eq!(
        fault
            .retained_anonymous_view(start, record.mapping)
            .unwrap(),
        held
    );
    assert_eq!(fault.address_space_pending(start.address_space), Ok(0));
}

#[test]
fn anonymous_publication_rechecks_pte_holes_but_exact_published_replay_accepts_resident_ptes() {
    for publish_first in [false, true] {
        let (mut life, start) = live(|_| {});
        let mut fault = testutil::fault_for_live_layouts(&life);
        let record = life
            .prepare_anonymous_layout(&mut fault, start, request(start))
            .unwrap();
        life.commit_anonymous_layout(record);
        if publish_first {
            publish(&life, &mut fault, record);
        }
        let view = fault
            .retained_anonymous_view(start, record.mapping)
            .unwrap();
        let root = root(&life, start);
        let perms = vm::PagePerms {
            read: true,
            write: true,
            execute: false,
        };
        life.vm.map_4k(root, record.mapping.base, perms).unwrap();
        let free = vm_capacity(&life);
        assert_eq!(
            life.preflight_anonymous_layout_publication(&fault, record),
            if publish_first {
                Ok(true)
            } else {
                Err(KernelStatus::OperationDenied)
            }
        );
        if publish_first {
            publish(&life, &mut fault, record);
        }
        assert_eq!(
            fault
                .retained_anonymous_view(start, record.mapping)
                .unwrap(),
            view
        );
        assert_eq!(
            life.vm.query_perms(root, record.mapping.base),
            Ok(Some(perms))
        );
        assert_eq!(vm_capacity(&life), free);
    }
}

#[test]
fn explicit_preserve_before_arm_retries_partial_install_and_rechecks_live_pte_owner() {
    use crate::boot_resident_gateway::workspace_memory_tests::{exchange_materialization, Mode};
    let (control, mut life, start, mut resident, request, mut fault) =
        crate::memory_control::committed_fixture_with_fault(FaultDispatchAuthority::unarmed());
    let generation = BootGenerationId::new(7).unwrap();
    let table = root(&life, start);
    let capacity = vm_capacity(&life);
    let journal = control
        .committed_anonymous_preserve_to_materialize(request.operation_id)
        .unwrap();
    let materialize = |committed: CommittedAnonymousPage| {
        let offset = committed.page_index() * vm::PAGE_SIZE;
        exchange_materialization(
            committed,
            Mode::Materialized(shared::workspace_memory_gateway::WorkspaceResidentPage {
                guest_physical_address:
                    shared::workspace_memory_gateway::WORKSPACE_MEMORY_RESIDENT_BASE + offset,
                lease_epoch: 41,
            }),
        )
        .0
        .map_err(|failure| match failure {
            crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent(status) => status,
            _ => KernelStatus::WouldBlock,
        })
    };
    assert_eq!(
        control.materialize_committed_preserve_range(
            &mut life,
            &fault,
            &mut resident,
            generation,
            |_| Ok(()),
            request.operation_id,
            |committed| if committed.page_index() == 1 {
                Err(KernelStatus::DeadlineExceeded)
            } else {
                materialize(committed)
            },
        ),
        Err(KernelStatus::DeadlineExceeded)
    );
    let rw = vm::PagePerms {
        read: true,
        write: true,
        execute: false,
    };
    let first = life
        .vm
        .query_user_resident(table, request.gva)
        .unwrap()
        .unwrap();
    assert_eq!(first.0, rw);
    assert_eq!(
        life.vm
            .query_user_resident(table, request.gva + vm::PAGE_SIZE),
        Ok(None)
    );
    assert_eq!(
        control
            .committed_anonymous_preserve_to_materialize(request.operation_id)
            .unwrap(),
        journal
    );
    assert_eq!(fault.address_space_pending(start.address_space), Ok(0));
    for _ in 0..2 {
        control
            .materialize_committed_preserve_range(
                &mut life,
                &fault,
                &mut resident,
                generation,
                |_| Ok(()),
                request.operation_id,
                materialize,
            )
            .unwrap();
    }
    assert_eq!(
        life.vm.query_user_resident(table, request.gva),
        Ok(Some(first))
    );
    for gva in [request.gva, request.gva + vm::PAGE_SIZE] {
        let selected = control
            .committed_anonymous_page(&life, &resident, generation, start, gva, |_| Ok(()))
            .unwrap();
        let view = fault
            .retained_anonymous_view(start, selected.mapping())
            .unwrap();
        assert_eq!(
            life.vm.query_user_resident(table, gva),
            Ok(Some((rw, selected.page())))
        );
        assert!(resident.has_attachment(start.address_space, view.mapping, view.epoch));
    }
    for guard in [request.gva - vm::PAGE_SIZE, request.gva + request.length] {
        assert_eq!(life.vm.query_user_resident(table, guard), Ok(None));
    }
    assert_eq!(vm_capacity(&life), capacity);
    assert_eq!(fault.preflight_boot_key_install(), Ok(()));
    // A matching page id alone cannot authorize replay over changed PTE permissions.
    life.vm
        .protect_4k(table, request.gva, vm::PagePerms { write: false, ..rw })
        .unwrap();
    assert!(control
        .materialize_committed_preserve_range(
            &mut life,
            &fault,
            &mut resident,
            generation,
            |_| Ok(()),
            request.operation_id,
            materialize,
        )
        .is_err());
    assert_eq!(
        life.vm
            .query_user_resident(table, request.gva)
            .unwrap()
            .unwrap()
            .0
            .write,
        false
    );
    life.vm.protect_4k(table, request.gva, rw).unwrap();
    freeze(&mut life, &mut fault, start);
    fault
        .arm(crate::fault::FaultCapabilityKey::for_test())
        .unwrap();
    assert!(control
        .materialize_committed_preserve_range(
            &mut life,
            &fault,
            &mut resident,
            generation,
            |_| Ok(()),
            request.operation_id,
            |_| panic!("frozen caller reached HS"),
        )
        .is_err());
    assert_eq!(vm_capacity(&life), capacity);
    assert_eq!(
        life.vm.query_user_resident(table, request.gva),
        Ok(Some(first))
    );
}

#[test]
fn explicit_preserve_keeps_pending_fault_authenticated_and_completes_exact_installed_replay() {
    use crate::boot_resident_gateway::workspace_memory_tests::{exchange_materialization, Mode};
    use crate::fault::{AccessKind, DispatchDecision, FaultKind, FaultReplyOutcome};
    let (control, mut life, start, mut resident, request, mut fault) =
        crate::memory_control::committed_fault_fixture();
    let generation = BootGenerationId::new(7).unwrap();
    let thread = ThreadKey::new(start.thread.slot, start.thread.generation).unwrap();
    assert!(matches!(
        fault.dispatch_fault(
            thread,
            request.gva,
            0x4008,
            AccessKind::Write,
            FaultKind::NotPresent,
            false
        ),
        DispatchDecision::Captured(_)
    ));
    let route = pager_binding(start.address_space);
    let delivery = fault
        .preflight_next_fault_delivery(route.endpoint, route.pager, route.epoch)
        .unwrap();
    let context = fault.commit_fault_delivery(delivery);
    let materialize = |committed: CommittedAnonymousPage| {
        let offset = committed.page_index() * vm::PAGE_SIZE;
        exchange_materialization(
            committed,
            Mode::Materialized(shared::workspace_memory_gateway::WorkspaceResidentPage {
                guest_physical_address:
                    shared::workspace_memory_gateway::WORKSPACE_MEMORY_RESIDENT_BASE + offset,
                lease_epoch: 41,
            }),
        )
        .0
        .map_err(|failure| match failure {
            crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::NotSent(status) => status,
            _ => KernelStatus::WouldBlock,
        })
    };
    let capacity = vm_capacity(&life);
    control
        .materialize_committed_preserve_range(
            &mut life,
            &fault,
            &mut resident,
            generation,
            |_| Ok(()),
            request.operation_id,
            materialize,
        )
        .unwrap();
    assert_eq!(fault.address_space_pending(start.address_space), Ok(1));
    let selected = control
        .committed_anonymous_page(&life, &resident, generation, start, request.gva, |_| Ok(()))
        .unwrap();
    let resolved = resident
        .bind_anonymous_backing(materialize(selected).unwrap())
        .unwrap();
    let selected = control
        .committed_anonymous_page(&life, &resident, generation, start, request.gva, |_| Ok(()))
        .unwrap();
    let mut terminal = 0;
    assert_eq!(
        life.reply_anonymous_fault_install(
            &mut fault,
            &mut resident,
            route.pager,
            start,
            context,
            &selected,
            resolved,
            |found, outcome| {
                assert_eq!(found, start.thread);
                assert_eq!(outcome, FaultReplyOutcome::Installed);
                terminal += 1;
            },
        ),
        Ok(FaultReplyOutcome::Installed)
    );
    assert_eq!(terminal, 1);
    assert_eq!(fault.address_space_pending(start.address_space), Ok(0));
    assert_eq!(vm_capacity(&life), capacity);
    assert_eq!(
        life.reply_anonymous_fault_install(
            &mut fault,
            &mut resident,
            route.pager,
            start,
            context,
            &selected,
            resolved,
            |_, _| panic!("duplicate fault replay published terminal twice"),
        ),
        Err(KernelStatus::AlreadyCompleted)
    );
}

#[test]
fn anonymous_fault_reply_installs_retained_leaf_and_keeps_backing_on_failed_attempt() {
    use crate::boot_resident_gateway::workspace_memory_tests::{exchange_materialization, Mode};
    use crate::fault::{
        AccessKind, DispatchDecision, FaultKind, FaultReplyOutcome, FaultWaitPhase,
    };
    let (control, mut life, start, mut resident, request, mut fault) =
        crate::memory_control::committed_fault_fixture();
    let generation = BootGenerationId::new(7).unwrap();
    let committed = control
        .committed_anonymous_page(&life, &resident, generation, start, request.gva, |_| Ok(()))
        .unwrap();
    let page = committed.page();
    let receipt = exchange_materialization(
        committed,
        Mode::Materialized(shared::workspace_memory_gateway::WorkspaceResidentPage {
            guest_physical_address:
                shared::workspace_memory_gateway::WORKSPACE_MEMORY_RESIDENT_BASE,
            lease_epoch: 41,
        }),
    )
    .0
    .unwrap();
    let resolved = resident.bind_anonymous_backing(receipt).unwrap();
    let committed = control
        .committed_anonymous_page(&life, &resident, generation, start, request.gva, |_| Ok(()))
        .unwrap();
    let thread = ThreadKey::new(start.thread.slot, start.thread.generation).unwrap();
    let DispatchDecision::Captured(id) = fault.dispatch_fault(
        thread,
        request.gva + 17,
        0x4008,
        AccessKind::Write,
        FaultKind::NotPresent,
        false,
    ) else {
        panic!("anonymous view must dispatch");
    };
    let route = pager_binding(start.address_space);
    let delivery = fault
        .preflight_next_fault_delivery(route.endpoint, route.pager, route.epoch)
        .unwrap();
    let context = fault.commit_fault_delivery(delivery);
    assert_eq!(context.fault, id);
    assert_eq!(context.instruction_pc, 0x4008);
    assert_ne!(context.mapping_epoch, committed.mapping().generation);
    let table = root(&life, start);
    let capacity = vm_capacity(&life);
    let rw = vm::PagePerms {
        read: true,
        write: true,
        execute: false,
    };
    // Another local owner temporarily holds this exact original leaf. The fault install must
    // release its resident mutation on rejection without losing backing or the retained promise.
    let held = life
        .vm
        .prepare_retained_resident_leaf(table, request.gva, page, rw)
        .unwrap();
    assert!(life
        .reply_anonymous_fault_install(
            &mut fault,
            &mut resident,
            route.pager,
            start,
            context,
            &committed,
            resolved,
            |_, _| panic!("failed leaf preflight cannot wake the thread")
        )
        .is_err());
    assert!(resident.authorize_install(page).is_ok());
    assert_eq!(fault.fault_state(thread), Ok(FaultWaitPhase::Pending));
    assert_eq!(fault.address_space_pending(start.address_space), Ok(1));
    assert_eq!(life.vm.query_perms(table, request.gva), Ok(None));
    life.vm.abort_leaf_reservation(held);
    let mut callbacks = 0;
    assert_eq!(
        life.reply_anonymous_fault_install(
            &mut fault,
            &mut resident,
            route.pager,
            start,
            context,
            &committed,
            resolved,
            |found, outcome| {
                assert_eq!(found, start.thread);
                assert_eq!(outcome, FaultReplyOutcome::Installed);
                callbacks += 1;
            }
        ),
        Ok(FaultReplyOutcome::Installed)
    );
    assert_eq!(callbacks, 1);
    assert_eq!(vm_capacity(&life), capacity);
    assert_eq!(life.vm.query_perms(table, request.gva), Ok(Some(rw)));
    assert_eq!(life.vm.query_resident(table, request.gva), Ok(Some(page)));
    assert_eq!(fault.address_space_pending(start.address_space), Ok(0));
    assert!(resident.has_attachment(start.address_space, context.mapping, context.mapping_epoch));
    assert_eq!(
        life.reply_anonymous_fault_install(
            &mut fault,
            &mut resident,
            route.pager,
            start,
            context,
            &committed,
            resolved,
            |_, _| panic!("replay cannot wake")
        ),
        Err(KernelStatus::AlreadyCompleted)
    );
    assert_eq!(life.vm.query_resident(table, request.gva), Ok(Some(page)));

    // A second page already has HS backing but no installed PTE. Closing only the mapped
    // page would leak this retained capacity; closing early would corrupt a partial batch.
    let second = control
        .committed_anonymous_page(
            &life,
            &resident,
            generation,
            start,
            request.gva + vm::PAGE_SIZE,
            |_| Ok(()),
        )
        .unwrap();
    let second_page = second.page();
    resident
        .bind_anonymous_backing(
            exchange_materialization(
                second,
                Mode::Materialized(shared::workspace_memory_gateway::WorkspaceResidentPage {
                    guest_physical_address:
                        shared::workspace_memory_gateway::WORKSPACE_MEMORY_RESIDENT_BASE + 4096,
                    lease_epoch: 41,
                }),
            )
            .0
            .unwrap(),
        )
        .unwrap();
    let projection = control
        .committed_anonymous_layout_to_publish(7)
        .unwrap()
        .unwrap();
    let pending = fault.dispatch_fault(
        thread,
        request.gva + vm::PAGE_SIZE,
        0x4010,
        AccessKind::Read,
        FaultKind::NotPresent,
        false,
    );
    assert!(matches!(pending, DispatchDecision::Captured(_)));
    assert_eq!(fault.address_space_pending(start.address_space), Ok(1));
    freeze(&mut life, &mut fault, start);
    let held = life
        .vm
        .prepare_retained_resident_leaf(table, request.gva + vm::PAGE_SIZE, second_page, rw)
        .unwrap();
    let capacity = vm_capacity(&life);
    assert!(life
        .close_exited_anonymous_preserve(
            &mut fault,
            &mut resident,
            projection,
            request,
            shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap(),
            0
        )
        .is_err());
    assert_eq!(life.vm.query_resident(table, request.gva), Ok(Some(page)));
    assert!(resident.authorize_install(page).is_ok());
    assert_eq!(vm_capacity(&life), capacity);
    assert_eq!(fault.address_space_pending(start.address_space), Ok(1));
    life.vm.abort_leaf_reservation(held);
    life.close_exited_anonymous_preserve(
        &mut fault,
        &mut resident,
        projection,
        request,
        shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap(),
        0,
    )
    .unwrap();
    assert_eq!(life.vm.query_resident(table, request.gva), Ok(None));
    assert_eq!(fault.address_space_pending(start.address_space), Ok(0));
    assert!(!life.vm.has_resident_leaf(page) && !life.vm.has_resident_leaf(second_page));
    assert!(!resident.has_attachment(start.address_space, context.mapping, context.mapping_epoch));
    for index in 0..2 {
        let identity = projection.page_identity(request.operation_id, index);
        assert!(resident.closed_anonymous_page(identity).is_ok());
        assert!(resident.anonymous_materialization_page(identity).is_err());
    }
    assert!(resident.authorize_install(page).is_err());
    life.preflight_closed_anonymous_preserve(&fault, &resident, projection, request, 0)
        .unwrap();
    assert!(life
        .reply_anonymous_fault_install(
            &mut fault,
            &mut resident,
            route.pager,
            start,
            context,
            &committed,
            resolved,
            |_, _| panic!("D90 cannot resume a thread")
        )
        .is_err());
    life.finish_exited_anonymous_preserve(&mut resident, projection, request, |_, _| {});
    assert!(resident
        .anonymous_page(projection.page_identity(request.operation_id, 0))
        .is_err());
}

#[test]
fn consumed_secret_input_decommit_uses_original_anonymous_hs_owner_and_retries_unknown() {
    use crate::{buffer::BulkBufferBinding, ipc_core::PreparedCallerInvocation};
    use shared::{invocation_policy::BulkTerminalDisposition, kernel_abi::{BulkBufferProfileKey, TransferMode},
        memory_control_anonymous::{MemoryControlAnonymousMethod as Method, MemoryControlAnonymousRequest as Request},
        workspace_memory_gateway::{MemoryOperationState as State, WorkspaceMemoryAction as Action}};
    let (mut control, mut life, owner, provider, mut resident, preserve, mut fault) =
        crate::memory_control::committed_secret_input_fixture();
    let generation = BootGenerationId::new(7).unwrap();
    let committed = control.committed_anonymous_page(&life, &resident, generation, owner, preserve.gva, |_| Ok(())).unwrap();
    let owner_mapping = committed.mapping();
    assert_eq!(owner_mapping.population, MappingPopulation::AnonymousReserved);
    assert_eq!(owner_mapping.binding.security_class, MemorySecurityClass::SystemSecret);
    let page = committed.page();
    crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident,
        Request { action: Action::Acknowledge, ..preserve }, |_, _| panic!("Preserve ACK retains its real source")).unwrap();
    let provider_layout = match life.address_spaces[provider.address_space.slot as usize] {
        AddressSpaceSlot::Live { layout, .. } => layout, _ => unreachable!(),
    };
    let provider_gva = (provider_layout.seal.layout_window_start..provider_layout.seal.layout_window_end)
        .step_by(vm::PAGE_SIZE as usize).find(|base| provider_layout.mappings.iter().flatten().all(|record| {
            let guard = guard_ranges(record).unwrap();
            !range_overlaps((*base, *base + vm::PAGE_SIZE),
                (guard.0.map_or(record.base, |r| r.0), guard.1.map_or(record.base + record.size, |r| r.1)))
        })).unwrap();
    let reservation = shared::kernel_abi::VirtualLayoutReservationId::new(1, 1).unwrap();
    let provider_mapping = life.derive_transferred_system_secret_provider_mapping(provider, owner_mapping, reservation, provider_gva).unwrap();
    let endpoint = ObjectRef::new(HandleType::Endpoint, 1, 1).unwrap();
    let publication = crate::endpoint::EndpointPublication { package_instance_id: [30, 0], workspace_id: [20, 0],
        interface_id: [0x4242, 0], interface_revision: 1, operation_set_id: 2, invocation_policy_id: 3 };
    let binding = BulkBufferBinding::from_mm_authority(generation, 60, BulkBufferProfileKey::new(17).unwrap(),
        Deadline::new(100, 7), owner.process, owner.address_space, owner_mapping, 0, vm::PAGE_SIZE,
        endpoint, 5, publication, provider.process, provider.address_space, reservation, provider_mapping,
        PageShareMode::WriteTransferred).unwrap();
    let mut objects = ObjectAuthority::<2, 64>::new();
    let latent = fault.preflight_custody_latent_view_install(provider.address_space, provider.process, provider_mapping).unwrap();
    let invisible = objects.reserve_bulk_buffer(reservation).unwrap();
    assert_eq!(life.project_bulk_layout_reservation(&fault, &invisible, binding).err(), Some(KernelStatus::StalePermit));
    life.project_committed_anonymous_bulk_reservation(&fault, &invisible, binding, &committed).unwrap();
    fault.commit_dynamic_view_install(latent);
    let buffer = objects.commit_bulk_buffer(invisible, binding);
    crate::memory_control::track_secret_bulk_publication(&mut control, &committed, binding, buffer);
    let invocation = ObjectRef::new(HandleType::Invocation, 1, 1).unwrap();
    let request = PreparedCallerInvocation::for_test_bulk_projection(owner.process, invocation, endpoint, 5,
        publication, provider.process, BulkTerminalDisposition::ConsumeOnAnyTerminal,
        &[(buffer, TransferMode::Move, BUFFER_READ_WRITE)], Deadline::new(90, 7), Deadline::new(10, 7));
    life.adopt_schedulable_harts(1).unwrap();
    let owner_space = ObjectRef::new(HandleType::AddressSpace, owner.address_space.slot, owner.address_space.generation).unwrap();
    let provider_space = ObjectRef::new(HandleType::AddressSpace, provider.address_space.slot, provider.address_space.generation).unwrap();
    life.switch_address_space(None, Some(owner_space), 0, |_| {}).unwrap();
    let mut out = core::mem::MaybeUninit::uninit();
    assert!(unsafe { life.prepare_bulk_invocation_publication_inner_into(&request, &mut objects,
        &fault, &mut resident, Some(BulkAddressSpaceExecutionProjection::for_test_current(owner.address_space, 0)),
        out.as_mut_ptr()) }.unwrap());
    let lease = life.commit_bulk_invocation_publication(unsafe { out.assume_init() }, &mut objects, &mut resident);
    life.release_bulk_address_space_mutation(lease);
    life.switch_address_space(Some(owner_space), Some(provider_space), 0, |_| {}).unwrap();
    let terminal = objects.prepare_bulk_buffer_terminal(buffer, invocation, crate::invocation::InvocationTerminalCause::ProviderReply).unwrap();
    let prepared = life.prepare_bulk_mapping_terminal_with_views(&terminal, &fault, &mut resident,
        BulkAddressSpaceExecutionProjection::for_test_current(provider.address_space, 0)).unwrap();
    let (receipt, lease) = life.commit_bulk_mapping_terminal(prepared, &terminal, &mut resident);
    let closed = objects.commit_bulk_buffer_terminal(terminal, receipt);
    objects.close_bulk_buffer_terminal(closed);
    life.release_bulk_address_space_mutation(lease);
    assert!(!life.vm.has_resident_leaf(page));
    assert!(life.next_secret_bulk_scrub(&resident).unwrap().is_none());
    assert_eq!(resident.anonymous_materialization_page(committed.identity()), Err(KernelStatus::WouldBlock));
    let discard = Request { operation_id: 9, method: Method::Decommit, action: Action::Prepare, ..preserve };
    crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident, discard,
        |action, _| { assert_eq!(action, Action::Prepare); Ok(State::Prepared) }).unwrap();
    let commit = Request { action: Action::Commit, ..discard };
    let mut original_wire = None;
    for _ in 0..2 {
        assert_eq!(crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident, commit,
            |action, wire| { assert_eq!(action, Action::Commit); if let Some(old) = original_wire { assert_eq!(old, wire); }
                else { original_wire = Some(wire); } Err(crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::Uncertain) }),
            Err(KernelStatus::WouldBlock));
        assert_eq!(resident.closed_anonymous_page(committed.identity()), Ok(page));
        assert_eq!(crate::memory_control::secret_bulk_publication_state(&control), (true, false, false, 60));
        assert!(!life.vm.has_resident_leaf(page));
        assert!(fault.published_view_observation(provider.address_space, provider_mapping.id).is_err());
    }
    let done = crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident, commit,
        |action, wire| { assert_eq!(action, Action::Commit); assert_eq!(original_wire, Some(wire)); Ok(State::Committed) }).unwrap();
    assert_eq!(done.refunded_resident_pages, 1);
    assert_eq!(crate::memory_control::secret_bulk_publication_state(&control), (true, true, true, 60));
    assert_eq!(resident.anonymous_page(committed.identity()), Err(KernelStatus::StaleHandle));
    assert!(matches!(life.runtime_mappings[reservation.slot() as usize],
        RuntimeAddressMappingSlot::Vacant { next_generation: 2,
            last_release: Some(RuntimeVirtualLayoutReservation::Bulk(found)) } if found.id == reservation));
    assert!(!life.vm.has_resident_leaf(page));
    crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident, commit,
        |_, _| panic!("committed discard was sent twice")).unwrap();
    // The original source ACK and discard ACK precede a new Preserve on the same reservation.
    let ack = Request { action: Action::Acknowledge, ..discard };
    assert_eq!(crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident, ack,
        |_, _| Err(crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::Uncertain)), Err(KernelStatus::WouldBlock));
    assert_eq!(crate::memory_control::secret_bulk_publication_state(&control), (true, true, true, 60));
    assert_eq!(crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident, ack,
        |action, wire| { assert_eq!(action, Action::Acknowledge); assert_eq!(wire.operation_id, 8); Ok(State::Acknowledged) }),
        Err(KernelStatus::WouldBlock));
    assert_eq!(crate::memory_control::secret_bulk_publication_state(&control), (true, true, true, 60));
    assert_eq!(crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident, ack,
        |action, wire| { assert_eq!(action, Action::Acknowledge); assert_eq!(wire.operation_id, 9);
            Err(crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::Uncertain) }), Err(KernelStatus::WouldBlock));
    assert_eq!(crate::memory_control::secret_bulk_publication_state(&control), (true, true, true, 60));
    crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident, ack,
        |action, wire| { assert_eq!(action, Action::Acknowledge); assert_eq!(wire.operation_id, 9); Ok(State::Acknowledged) }).unwrap();
    assert_eq!(crate::memory_control::secret_bulk_publication_state(&control), (false, false, false, 60));
    let next = Request { operation_id: 10, action: Action::Prepare, ..preserve };
    for (action, state) in [(Action::Prepare, State::Prepared), (Action::Commit, State::Committed)] {
        crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident,
            Request { action, ..next }, |found, _| { assert_eq!(found, action); Ok(state) }).unwrap();
    }
    let fresh = control.unique_committed_anonymous_bulk_page(&life, &resident, generation, owner, |_| Ok(())).unwrap();
    assert_eq!(fresh.mapping(), committed.mapping());
    assert_eq!(fresh.page().slot_for_authority(), page.slot_for_authority());
    assert_ne!(fresh.page().generation_for_authority(), page.generation_for_authority());
    assert_eq!(fresh.identity().operation_id, 10);
}

#[test]
fn returned_secret_input_closes_projection_before_original_anonymous_discard() {
    use crate::{buffer::BulkBufferBinding, ipc_core::PreparedCallerInvocation};
    use shared::{invocation_policy::BulkTerminalDisposition, kernel_abi::{BulkBufferProfileKey, TransferMode},
        memory_control_anonymous::{MemoryControlAnonymousMethod as Method, MemoryControlAnonymousRequest as Request},
        workspace_memory_gateway::{MemoryOperationState as State, WorkspaceMemoryAction as Action}};
    let (mut control, mut life, owner, provider, mut resident, preserve, mut fault) =
        crate::memory_control::committed_secret_input_fixture();
    let generation = BootGenerationId::new(7).unwrap();
    let committed = control.committed_anonymous_page(&life, &resident, generation, owner, preserve.gva, |_| Ok(())).unwrap();
    let owner_mapping = committed.mapping();
    assert_eq!(owner_mapping.population, MappingPopulation::AnonymousReserved);
    assert_eq!(owner_mapping.binding.security_class, MemorySecurityClass::SystemSecret);
    let page = committed.page();
    crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident,
        Request { action: Action::Acknowledge, ..preserve }, |_, _| panic!("Preserve ACK retains its real source")).unwrap();
    let provider_layout = match life.address_spaces[provider.address_space.slot as usize] {
        AddressSpaceSlot::Live { layout, .. } => layout, _ => unreachable!(),
    };
    let provider_gva = (provider_layout.seal.layout_window_start..provider_layout.seal.layout_window_end)
        .step_by(vm::PAGE_SIZE as usize).find(|base| provider_layout.mappings.iter().flatten().all(|record| {
            let guard = guard_ranges(record).unwrap();
            !range_overlaps((*base, *base + vm::PAGE_SIZE),
                (guard.0.map_or(record.base, |r| r.0), guard.1.map_or(record.base + record.size, |r| r.1)))
        })).unwrap();
    let reservation = shared::kernel_abi::VirtualLayoutReservationId::new(1, 1).unwrap();
    let provider_mapping = life.derive_transferred_system_secret_provider_mapping(provider, owner_mapping, reservation, provider_gva).unwrap();
    let endpoint = ObjectRef::new(HandleType::Endpoint, 1, 1).unwrap();
    let publication = crate::endpoint::EndpointPublication { package_instance_id: [30, 0], workspace_id: [20, 0],
        interface_id: [0x4242, 0], interface_revision: 1, operation_set_id: 2, invocation_policy_id: 3 };
    let binding = BulkBufferBinding::from_mm_authority(generation, 60, BulkBufferProfileKey::new(17).unwrap(),
        Deadline::new(100, 7), owner.process, owner.address_space, owner_mapping, 0, vm::PAGE_SIZE,
        endpoint, 5, publication, provider.process, provider.address_space, reservation, provider_mapping,
        PageShareMode::WriteTransferred).unwrap();
    let mut objects = ObjectAuthority::<2, 64>::new();
    let latent = fault.preflight_custody_latent_view_install(provider.address_space, provider.process, provider_mapping).unwrap();
    let invisible = objects.reserve_bulk_buffer(reservation).unwrap();
    assert_eq!(life.project_bulk_layout_reservation(&fault, &invisible, binding).err(), Some(KernelStatus::StalePermit));
    life.project_committed_anonymous_bulk_reservation(&fault, &invisible, binding, &committed).unwrap();
    fault.commit_dynamic_view_install(latent);
    let buffer = objects.commit_bulk_buffer(invisible, binding);
    crate::memory_control::track_secret_bulk_publication(&mut control, &committed, binding, buffer);
    let invocation = ObjectRef::new(HandleType::Invocation, 1, 1).unwrap();
    let request = PreparedCallerInvocation::for_test_bulk_projection(owner.process, invocation, endpoint, 5,
        publication, provider.process, BulkTerminalDisposition::ReturnOnAnyTerminal,
        &[(buffer, TransferMode::Borrow, BUFFER_READ_WRITE)], Deadline::new(90, 7), Deadline::new(10, 7));
    life.adopt_schedulable_harts(1).unwrap();
    let owner_space = ObjectRef::new(HandleType::AddressSpace, owner.address_space.slot, owner.address_space.generation).unwrap();
    let provider_space = ObjectRef::new(HandleType::AddressSpace, provider.address_space.slot, provider.address_space.generation).unwrap();
    life.switch_address_space(None, Some(owner_space), 0, |_| {}).unwrap();
    let mut out = core::mem::MaybeUninit::uninit();
    assert!(unsafe { life.prepare_bulk_invocation_publication_inner_into(&request, &mut objects,
        &fault, &mut resident, Some(BulkAddressSpaceExecutionProjection::for_test_current(owner.address_space, 0)),
        out.as_mut_ptr()) }.unwrap());
    let lease = life.commit_bulk_invocation_publication(unsafe { out.assume_init() }, &mut objects, &mut resident);
    life.release_bulk_address_space_mutation(lease);
    life.switch_address_space(Some(owner_space), Some(provider_space), 0, |_| {}).unwrap();
    let terminal = objects.prepare_bulk_buffer_terminal(buffer, invocation, crate::invocation::InvocationTerminalCause::ProviderReply).unwrap();
    let prepared = life.prepare_bulk_mapping_terminal_with_views(&terminal, &fault, &mut resident,
        BulkAddressSpaceExecutionProjection::for_test_current(provider.address_space, 0)).unwrap();
    let (receipt, lease) = life.commit_bulk_mapping_terminal(prepared, &terminal, &mut resident);
    let closed = objects.commit_bulk_buffer_terminal(terminal, receipt);
    objects.close_bulk_buffer_terminal(closed);
    life.release_bulk_address_space_mutation(lease);
    assert!(life.vm.has_resident_leaf(page));
    let discard = Request { operation_id: 9, method: Method::Decommit, action: Action::Prepare, ..preserve };
    crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident, discard,
        |_, _| Ok(State::Prepared)).unwrap();
    let commit = Request { action: Action::Commit, ..discard };
    assert_eq!(crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident, commit,
        |_, _| panic!("live Buffer projection cannot release its source")), Err(KernelStatus::WouldBlock));
    let released = life.close_caller_owned_anonymous_bulk(owner, buffer, binding, &mut objects, &mut fault, &resident).unwrap();
    control.close_idle_anonymous_bulk_publication(released);
    objects.release(buffer);
    assert!(fault.published_view_observation(provider.address_space, provider_mapping.id).is_err());
    assert!(life.vm.has_resident_leaf(page));
    assert_eq!(crate::memory_control::secret_bulk_publication_state(&control), (true, true, false, 60));
    assert_eq!(crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident, commit,
        |_, _| Err(crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::Uncertain)), Err(KernelStatus::WouldBlock));
    assert_eq!(crate::memory_control::secret_bulk_publication_state(&control), (true, true, false, 60));
    crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident, commit,
        |_, _| Ok(State::Committed)).unwrap();
    assert_eq!(crate::memory_control::secret_bulk_publication_state(&control), (true, true, true, 60));
    let ack = Request { action: Action::Acknowledge, ..discard };
    assert_eq!(crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident, ack,
        |_, _| Ok(State::Acknowledged)), Err(KernelStatus::WouldBlock));
    crate::memory_control::transact_with_exchange(&mut control, &mut life, &mut fault, &mut resident, ack,
        |_, _| Ok(State::Acknowledged)).unwrap();
    assert_eq!(crate::memory_control::secret_bulk_publication_state(&control), (false, false, false, 60));
    assert_eq!(resident.anonymous_page(committed.identity()), Err(KernelStatus::StaleHandle));
}
