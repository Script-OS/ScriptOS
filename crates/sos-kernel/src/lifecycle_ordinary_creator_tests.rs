//! Host mechanism tests use genuine original BootRoot start/Active control facts for the MM
//! provider and a different ordinary ServicePager target. No target Process exists before Move.
use super::*;
use crate::memory_control::ActiveMemoryControlFact;

fn fixture() -> (
    std::boxed::Box<World>,
    MemoryControlAuthority,
    ActiveMemoryControlFact,
    RawHandle,
) {
    let mut world = std::boxed::Box::new(World::new(2, 2, 2, 2));
    let mm = world.roots[0];
    let ExecutionSubject::BootRoot { generation, role } = mm.context.subject else {
        panic!()
    };
    let mut control = MemoryControlAuthority::new();
    let object = control
        .mint(
            generation,
            0,
            role,
            mm.process,
            mm.lifecycle_epoch,
            mm.address_space,
            [0x43; 32],
            0,
            0,
        )
        .unwrap();
    let snapshot = world.authority.handles(mm.process).unwrap().snapshot_id();
    control.commit_initial_table_binding(object, snapshot);
    let ready = control.preflight_activate(object, mm, [0x43; 32]).unwrap();
    let active = control.commit_activate(ready);
    let child = world
        .authority
        .derive_system_launch_authority_for_process(
            world.owner(),
            world.issuer,
            shared::kernel_abi::SystemLaunchNarrowDescriptor {
                assembly_revision: 201,
                package_instance: 301,
                deadline: AbsoluteDeadline::new(90, 3),
                draft_ceiling: 1,
                staged_ceiling: 1,
            },
            Deadline::new(50, 3),
        )
        .unwrap();
    (world, control, active, child)
}

fn begin(
    world: &mut World,
    control: &MemoryControlAuthority,
    active: ActiveMemoryControlFact,
    child: RawHandle,
    launch: u64,
) -> OrdinaryCreatorLease {
    control
        .begin_ordinary_launch_address_space(
            &mut world.authority,
            active,
            world.roots.last().unwrap().process,
            child,
            LaunchOperationId::new(launch).unwrap(),
            Deadline::new(50, 3),
        )
        .unwrap()
}

fn seal(
    world: &mut World,
    lease: &OrdinaryCreatorLease,
    launch: u64,
) -> (
    SealedLayout,
    UnpublishedViewLease<MAX_LAYOUT_MAPPINGS>,
    vm::ResolvedResidentPage,
) {
    let scope = world.scope(1);
    let mut layout = testutil::mutate_layout(
        &testutil::fixture_layout(
            LaunchOperationId::new(launch).unwrap(),
            AssemblyRevision::new(201).unwrap(),
        ),
        |mappings| {
            for record in mappings.iter_mut().flatten() {
                record.charge_owner.subject = scope.subject;
                record.charge_owner.package_instance = PackageInstanceId::new(301).unwrap();
            }
        },
    );
    let InitialPagerMode::ServicePager(ref mut pager) = layout.seal.pager else {
        panic!()
    };
    pager.pager = world.roots[0].process;
    let (layout, _, views, page) = build_launch_unpublished_space(
        &mut world.authority,
        &mut world.fault,
        &mut world.resident,
        layout,
        lease.address_space_object(),
        None,
        false,
    );
    (layout, views, page)
}

#[test]
fn ordinary_creator_duplicate_and_wrong_owner_reject_before_allocating() {
    let (mut world, control, active, child) = fixture();
    let lease = begin(&mut world, &control, active, child, 501);
    assert_eq!(
        world.authority.validate_ordinary_creator_custody(&lease),
        Ok(())
    );
    let free = world.authority.address_space_free_pool_pages();
    let owner = world.owner();
    assert_eq!(
        control
            .begin_ordinary_launch_address_space(
                &mut world.authority,
                active,
                owner,
                child,
                LaunchOperationId::new(501).unwrap(),
                Deadline::new(50, 3)
            )
            .unwrap_err(),
        KernelStatus::AlreadyCompleted
    );
    assert!(control
        .begin_ordinary_launch_address_space(
            &mut world.authority,
            active,
            active.start().process,
            child,
            LaunchOperationId::new(502).unwrap(),
            Deadline::new(50, 3)
        )
        .is_err());
    assert_eq!(world.authority.address_space_free_pool_pages(), free);
    assert_eq!(
        world
            .authority
            .abort_building_address_space(lease.address_space_object(), &mut world.resident),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(
        world.authority.validate_ordinary_creator_custody(&lease),
        Ok(())
    );
    assert!(matches!(
        world.authority.ordinary_creator_teardown_key(&lease),
        Err(KernelStatus::WrongState)
    ));
    world
        .authority
        .close_system_launch_issuer(world.issuer)
        .unwrap();
    assert!(control
        .begin_ordinary_launch_address_space(
            &mut world.authority,
            active,
            owner,
            child,
            LaunchOperationId::new(502).unwrap(),
            Deadline::new(50, 3)
        )
        .is_err());
    assert_eq!(world.authority.address_space_free_pool_pages(), free);
    assert_eq!(
        world.authority.validate_ordinary_creator_custody(&lease),
        Ok(())
    );
}

#[test]
fn ordinary_creator_seal_rejects_wrong_launch_and_boot_target_atomically() {
    let (mut world, control, active, child) = fixture();
    let lease = begin(&mut world, &control, active, child, 501);
    let mut wrong = testutil::fixture_layout(
        LaunchOperationId::new(502).unwrap(),
        AssemblyRevision::new(201).unwrap(),
    )
    .seal;
    wrong
        .pager
        .bind_fixture_address_space(lease.address_space());
    assert_eq!(
        world
            .authority
            .address_space_seal(lease.address_space_object(), wrong),
        Err(KernelStatus::OperationDenied)
    );
    wrong.launch_operation = LaunchOperationId::new(501).unwrap();
    for process in [
        world.owner(),
        ObjectRef::new(
            HandleType::Process,
            active.start().process.slot,
            active.start().process.generation + 1,
        )
        .unwrap(),
    ] {
        let InitialPagerMode::ServicePager(ref mut pager) = wrong.pager else {
            panic!()
        };
        pager.pager = process;
        assert_eq!(
            world
                .authority
                .address_space_seal(lease.address_space_object(), wrong),
            Err(KernelStatus::OperationDenied)
        );
    }
    wrong.pager = InitialPagerMode::BootWired {
        generation: active.generation(),
        role: active.mm_role(),
    };
    assert_eq!(
        world
            .authority
            .address_space_seal(lease.address_space_object(), wrong),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(
        world
            .authority
            .address_space_phase(lease.address_space_object()),
        Ok(AddressSpacePhase::Building)
    );
    let (layout, _, _) = seal(&mut world, &lease, 501);
    let key = world
        .authority
        .ordinary_creator_teardown_key(&lease)
        .unwrap();
    assert_eq!(key.lifecycle_identity(), None);
    assert_eq!(key.address_space(), lease.address_space());
    assert!(matches!(
        layout.seal.pager,
        InitialPagerMode::ServicePager(_)
    ));
}

#[test]
fn ordinary_creator_prepare_refusal_retains_custody_and_real_table_move_ends_it() {
    let (mut world, control, active, child) = fixture();
    let lease = begin(&mut world, &control, active, child, 501);
    seal(&mut world, &lease, 501);
    let owner = world.owner();
    let child_object = world
        .authority
        .handles(owner)
        .unwrap()
        .resolve(child, HandleType::LaunchAuthority, Rights::NONE)
        .unwrap()
        .object;
    let table = world.authority.publication.handles_mut(owner.slot as usize);
    let space = install_kernel_handle(table, lease.address_space_object()).unwrap();
    let snapshot = table.snapshot_id();
    let words = testutil::fixture_words(
        LaunchOperationId::new(501).unwrap(),
        AssemblyRevision::new(201).unwrap(),
        301,
    );
    let mut malformed = words;
    malformed[3] = 0; // Wrong ABI revision, no Process/permit/Move.
    assert!(world
        .authority
        .start_prepare_ordinary_creator(owner, child, &malformed, space, Deadline::new(50, 3))
        .is_err());
    assert_eq!(
        world.authority.handles(owner).unwrap().snapshot_id(),
        snapshot
    );
    assert_eq!(
        world.authority.validate_ordinary_creator_custody(&lease),
        Ok(())
    );
    assert_eq!(world.authority.authority_usage(child_object), Ok((1, 0)));

    // Inject an external observation to challenge the old table-only entry. It cannot consume
    // the creator's AS even with the correct LA, layout and descriptor selectors.
    let mut external = HandleTable::<4>::new();
    let external_space =
        install_kernel_handle(&mut external, lease.address_space_object()).unwrap();
    assert!(world
        .authority
        .start_prepare(
            &mut external,
            child_object,
            &words,
            external_space,
            TransferMode::Move,
            Deadline::new(50, 3)
        )
        .is_err());
    assert_eq!(external.occupied(), 1);
    assert_eq!(
        world.authority.handles(owner).unwrap().snapshot_id(),
        snapshot
    );
    let prepared = world
        .authority
        .start_prepare_ordinary_creator(owner, child, &words, space, Deadline::new(50, 3))
        .unwrap();
    let process = world
        .authority
        .handles(owner)
        .unwrap()
        .resolve(prepared.process, HandleType::Process, Rights::NONE)
        .unwrap()
        .object;
    assert_eq!(
        world.authority.process_lifecycle(process),
        Ok(ProcessLifecycle::Prepared)
    );
    assert_eq!(
        world.authority.validate_ordinary_creator_custody(&lease),
        Err(KernelStatus::OperationDenied)
    );
    assert!(world
        .authority
        .ordinary_creator_teardown_key(&lease)
        .is_err());
    assert!(world
        .authority
        .handles(owner)
        .unwrap()
        .resolve(space, HandleType::AddressSpace, Rights::NONE)
        .is_err());
    assert_eq!(world.authority.authority_usage(child_object), Ok((0, 0)));
}

#[test]
fn ordinary_creator_retained_key_survives_control_revocation_without_new_creation() {
    let (mut world, mut control, active, child) = fixture();
    let lease = begin(&mut world, &control, active, child, 501);
    let (_, _, resolved) = seal(&mut world, &lease, 501);
    let key = world
        .authority
        .ordinary_creator_teardown_key(&lease)
        .unwrap();
    let plan = control
        .prepare_d90_revocation(active, false)
        .unwrap()
        .unwrap();
    control.commit_begin_revocation(plan);
    world.freeze(active.start());
    assert_eq!(
        world.authority.process_lifecycle(active.start().process),
        Ok(ProcessLifecycle::ExitPending)
    );
    assert_eq!(
        world.authority.start_fact(active.start().process),
        Err(KernelStatus::InvalidHandle)
    );
    assert_eq!(
        control.active_fact(active.object(), active.start()),
        Err(KernelStatus::ProviderDead)
    );
    let free = world.authority.address_space_free_pool_pages();
    let owner = world.owner();
    assert_eq!(
        control
            .begin_ordinary_launch_address_space(
                &mut world.authority,
                active,
                owner,
                child,
                LaunchOperationId::new(502).unwrap(),
                Deadline::new(50, 3)
            )
            .unwrap_err(),
        KernelStatus::ProviderDead
    );
    assert_eq!(world.authority.address_space_free_pool_pages(), free);
    assert_eq!(
        world.authority.ordinary_creator_teardown_key(&lease),
        Ok(key)
    );
    // The same real page-set reservation lane can accept the typed creator lineage without
    // inventing Process/Exit. Abort releases it; this is not the outer AS/fault detach proof.
    let identity = world.resident.preflight_d130_reservation(key).unwrap();
    assert!(identity.page_count() > 0);
    let reservation = world
        .resident
        .commit_d130_reservation(key, identity, [0x9b; 32]);
    world
        .resident
        .validate_d130_reservation(&reservation)
        .unwrap();
    world.resident.abort_d130_reservation(reservation);
    let (detach, fact) = world
        .resident
        .prepare_address_space_detach(resolved.resident_id(), key)
        .unwrap();
    assert_eq!(fact.teardown_key(), key);
    drop(detach); // Effect-free local observation; no PTE/fault/resource closure is asserted.
}

#[test]
fn ordinary_creator_owned_entry_rejects_plain_sealed_as_without_custody() {
    let (mut world, _, _, child) = fixture();
    let owner = world.owner();
    let scope = world.scope(1);
    let (space, _, words) = world.space(1, scope);
    let child_object = world
        .authority
        .handles(owner)
        .unwrap()
        .resolve(child, HandleType::LaunchAuthority, Rights::NONE)
        .unwrap()
        .object;
    let raw = install_kernel_handle(
        world.authority.publication.handles_mut(owner.slot as usize),
        space,
    )
    .unwrap();
    let before = world.authority.handles(owner).unwrap().snapshot_id();
    let free = world.authority.address_space_free_pool_pages();
    assert_eq!(
        world.authority.start_prepare_ordinary_creator(
            owner,
            child,
            &words,
            raw,
            Deadline::new(50, 3)
        ),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(
        world.authority.handles(owner).unwrap().snapshot_id(),
        before
    );
    assert_eq!(
        world.authority.address_space_phase(space),
        Ok(AddressSpacePhase::InitialLayoutSealed)
    );
    assert_eq!(world.authority.authority_usage(child_object), Ok((1, 0)));
    assert_eq!(world.authority.address_space_free_pool_pages(), free);
}

#[test]
fn ordinary_creator_seal_rejects_foreign_charge_before_mutation() {
    let (mut world, control, active, child) = fixture();
    let lease = begin(&mut world, &control, active, child, 501);
    let mut layout = testutil::fixture_layout(
        LaunchOperationId::new(501).unwrap(),
        AssemblyRevision::new(201).unwrap(),
    );
    let InitialPagerMode::ServicePager(ref mut pager) = layout.seal.pager else {
        panic!()
    };
    pager.pager = active.start().process;
    pager.address_space = lease.address_space();
    // This record/PTE fixture tests charge selection only; actual resident installation is
    // exercised by seal() in the positive tests. The old User charge cannot enter this target.
    world
        .authority
        .address_space_map(lease.address_space_object(), layout.mappings[0].unwrap())
        .unwrap();
    let before = world.authority.address_space_free_pool_pages();
    assert_eq!(
        world
            .authority
            .address_space_seal(lease.address_space_object(), layout.seal),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(world.authority.address_space_free_pool_pages(), before);
    assert_eq!(
        world
            .authority
            .address_space_phase(lease.address_space_object()),
        Ok(AddressSpacePhase::Building)
    );
    assert_eq!(
        world.authority.validate_ordinary_creator_custody(&lease),
        Ok(())
    );
}

use crate::fault::InitialViewsCustody;

fn cancel(
    world: &mut World,
    lease: &OrdinaryCreatorLease,
    custody: InitialViewsCustody<MAX_LAYOUT_MAPPINGS>,
) -> ResidentD130DetachSummary {
    let key = world.authority.ordinary_creator_cancel_key(lease).unwrap();
    let prepared = world
        .authority
        .prepare_ordinary_creator_cancel(
            lease,
            key,
            &custody,
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap();
    world
        .authority
        .commit_ordinary_creator_cancel(
            lease,
            prepared,
            custody,
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap_or_else(|(status, _)| panic!("{status:?}"))
}

#[test]
fn ordinary_creator_saved_key_cannot_cancel_after_actual_move() {
    let (mut world, control, active, child) = fixture();
    let lease = begin(&mut world, &control, active, child, 501);
    let (_, views, _) = seal(&mut world, &lease, 501);
    let key = world.authority.ordinary_creator_cancel_key(&lease).unwrap();
    let custody = InitialViewsCustody::Unpublished(views);
    let owner = world.owner();
    let space = install_kernel_handle(
        world.authority.publication.handles_mut(owner.slot as usize),
        lease.address_space_object(),
    )
    .unwrap();
    let words = testutil::fixture_words(
        LaunchOperationId::new(501).unwrap(),
        AssemblyRevision::new(201).unwrap(),
        301,
    );
    world
        .authority
        .start_prepare_ordinary_creator(owner, child, &words, space, Deadline::new(50, 3))
        .unwrap();
    let pool = world.authority.address_space_free_pool_pages();
    let table = world.authority.handles(owner).unwrap().snapshot_id();
    let before = world
        .fault
        .preflight_initial_views_rollback(lease.address_space(), &custody, None)
        .unwrap();
    assert_eq!(
        world
            .authority
            .prepare_ordinary_creator_cancel(
                &lease,
                key,
                &custody,
                &mut world.fault,
                &mut world.resident
            )
            .err(),
        Some(KernelStatus::OperationDenied)
    );
    assert_eq!(
        world
            .fault
            .preflight_initial_views_rollback(lease.address_space(), &custody, None),
        Ok(before)
    );
    assert_eq!(
        world
            .authority
            .address_space_phase(lease.address_space_object()),
        Ok(AddressSpacePhase::DraftBound)
    );
    assert_eq!(world.authority.address_space_free_pool_pages(), pool);
    assert_eq!(world.authority.handles(owner).unwrap().snapshot_id(), table);
}

#[test]
fn ordinary_creator_cancel_reservation_blocks_move_and_abort_retains_original_views() {
    let (mut world, control, active, child) = fixture();
    let lease = begin(&mut world, &control, active, child, 501);
    let (_, views, _) = seal(&mut world, &lease, 501);
    let custody = InitialViewsCustody::Unpublished(views);
    let key = world.authority.ordinary_creator_cancel_key(&lease).unwrap();
    let before = world
        .fault
        .preflight_initial_views_rollback(lease.address_space(), &custody, None)
        .unwrap();
    let prepared = world
        .authority
        .prepare_ordinary_creator_cancel(
            &lease,
            key,
            &custody,
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap();
    let owner = world.owner();
    let space = install_kernel_handle(
        world.authority.publication.handles_mut(owner.slot as usize),
        lease.address_space_object(),
    )
    .unwrap();
    let snapshot = world.authority.handles(owner).unwrap().snapshot_id();
    let words = testutil::fixture_words(
        LaunchOperationId::new(501).unwrap(),
        AssemblyRevision::new(201).unwrap(),
        301,
    );
    assert_eq!(
        world.authority.start_prepare_ordinary_creator(
            owner,
            child,
            &words,
            space,
            Deadline::new(50, 3)
        ),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(
        world.authority.handles(owner).unwrap().snapshot_id(),
        snapshot
    );
    world
        .authority
        .abort_ordinary_creator_cancel(prepared, &mut world.fault, &mut world.resident);
    assert_eq!(
        world
            .fault
            .preflight_initial_views_rollback(lease.address_space(), &custody, None),
        Ok(before)
    );
    assert_eq!(
        world.authority.validate_ordinary_creator_custody(&lease),
        Ok(())
    );
    let prepared = world
        .authority
        .prepare_ordinary_creator_cancel(
            &lease,
            key,
            &custody,
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap();
    let other = begin(&mut world, &control, active, child, 502);
    let (status, custody) = world
        .authority
        .commit_ordinary_creator_cancel(
            &other,
            prepared,
            custody,
            &mut world.fault,
            &mut world.resident,
        )
        .err()
        .unwrap();
    assert_eq!(status, KernelStatus::StalePermit);
    assert_eq!(
        world
            .fault
            .preflight_initial_views_rollback(lease.address_space(), &custody, None),
        Ok(before)
    );
    cancel(&mut world, &lease, custody);
}

#[test]
fn ordinary_creator_physical_terminal_survives_death_wrong_receipt_and_generation_reuse() {
    let (mut world, mut control, active, child) = fixture();
    let pool = world.authority.address_space_free_pool_pages();
    let mut lease = begin(&mut world, &control, active, child, 501);
    let (_, views, _) = seal(&mut world, &lease, 501);
    let custody = InitialViewsCustody::Unpublished(views);
    let revoke = control
        .prepare_d90_revocation(active, false)
        .unwrap()
        .unwrap();
    control.commit_begin_revocation(revoke);
    world.freeze(active.start());
    let summary = cancel(&mut world, &lease, custody);
    assert!(summary.detached_page_count > 0);
    assert_eq!(
        world
            .authority
            .address_space_phase(lease.address_space_object()),
        Ok(AddressSpacePhase::DetachedAwaitingScrub)
    );
    assert!(world
        .authority
        .close_ordinary_creator_physical(&mut lease, &world.fault, &mut world.resident)
        .is_err());
    while let Some(request) = world
        .authority
        .next_ordinary_creator_scrub(&lease, &world.resident)
        .unwrap()
    {
        let before = world.authority.ordinary_creator_progress(&lease).unwrap();
        let wrong =
            ScrubbedResidentReceipt::from_hivebase(request.page(), request.backing_operation() + 1)
                .unwrap();
        let (status, returned) = world
            .authority
            .commit_ordinary_creator_scrub(&lease, &mut world.resident, wrong)
            .unwrap_err();
        assert_eq!(status, KernelStatus::OperationDenied);
        assert_eq!(
            returned.backing_operation(),
            request.backing_operation() + 1
        );
        assert_eq!(
            world.authority.ordinary_creator_progress(&lease),
            Ok(before)
        );
        let exact =
            ScrubbedResidentReceipt::from_hivebase(request.page(), request.backing_operation())
                .unwrap();
        world
            .authority
            .commit_ordinary_creator_scrub(&lease, &mut world.resident, exact)
            .unwrap();
        let after = world.authority.ordinary_creator_progress(&lease).unwrap();
        let replay =
            ScrubbedResidentReceipt::from_hivebase(request.page(), request.backing_operation())
                .unwrap();
        assert!(world
            .authority
            .commit_ordinary_creator_scrub(&lease, &mut world.resident, replay)
            .is_err());
        assert_eq!(world.authority.ordinary_creator_progress(&lease), Ok(after));
    }
    let fact = world
        .authority
        .close_ordinary_creator_physical(&mut lease, &world.fault, &mut world.resident)
        .unwrap();
    assert_eq!(world.authority.address_space_free_pool_pages(), pool);
    assert_eq!(
        world.authority.ordinary_creator_progress(&lease),
        Ok(OrdinaryCreatorProgress::PhysicalClosed(fact))
    );
    let next = world.authority.address_space_begin().unwrap();
    assert_eq!(next.slot, lease.address_space().slot);
    assert_eq!(next.generation, lease.address_space().generation + 1);
    let pool = world.authority.address_space_free_pool_pages();
    assert_eq!(
        world.authority.close_ordinary_creator_physical(
            &mut lease,
            &world.fault,
            &mut world.resident
        ),
        Ok(fact)
    );
    assert_eq!(
        world.authority.ordinary_creator_progress(&lease),
        Ok(OrdinaryCreatorProgress::PhysicalClosed(fact))
    );
    assert!(world
        .authority
        .next_ordinary_creator_scrub(&lease, &world.resident)
        .is_err());
    assert_eq!(world.authority.address_space_free_pool_pages(), pool);
    assert_eq!(
        world.authority.address_space_phase(next),
        Ok(AddressSpacePhase::Building)
    );
}

#[test]
fn ordinary_creator_detached_duplicate_is_rejected_before_new_allocation() {
    let (mut world, control, active, child) = fixture();
    let lease = begin(&mut world, &control, active, child, 501);
    let (_, views, _) = seal(&mut world, &lease, 501);
    cancel(&mut world, &lease, InitialViewsCustody::Unpublished(views));
    let pool = world.authority.address_space_free_pool_pages();
    let owner = world.owner();
    assert_eq!(
        control
            .begin_ordinary_launch_address_space(
                &mut world.authority,
                active,
                owner,
                child,
                LaunchOperationId::new(501).unwrap(),
                Deadline::new(50, 3)
            )
            .unwrap_err(),
        KernelStatus::AlreadyCompleted
    );
    assert_eq!(world.authority.address_space_free_pool_pages(), pool);
}

#[test]
fn ordinary_creator_building_vacant_reservation_blocks_real_mutations_and_pending_tokens() {
    let (mut world, control, active, child) = fixture();
    let mut lease = begin(&mut world, &control, active, child, 501);
    let key = world.authority.ordinary_creator_cancel_key(&lease).unwrap();
    let custody = InitialViewsCustody::Vacant;
    let token = world
        .authority
        .reserve_initial_mapping_slot(lease.address_space_object(), 0)
        .unwrap();
    assert_eq!(
        world
            .authority
            .prepare_ordinary_creator_cancel(
                &lease,
                key,
                &custody,
                &mut world.fault,
                &mut world.resident
            )
            .err(),
        Some(KernelStatus::WouldBlock)
    );
    world.authority.abort_initial_mapping_slot(token);
    let prepared = world
        .authority
        .prepare_ordinary_creator_cancel(
            &lease,
            key,
            &custody,
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap();
    let pool = world.authority.address_space_free_pool_pages();
    let mapping = MappingId::new(testutil::FIXTURE_ENTRY).unwrap();
    assert_eq!(
        world.authority.address_space_unmap_resident(
            lease.address_space_object(),
            mapping,
            &mut world.resident
        ),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(
        world.authority.address_space_protect(
            lease.address_space_object(),
            mapping,
            true,
            false,
            true
        ),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(
        world
            .authority
            .reserve_initial_mapping_slot(lease.address_space_object(), 0)
            .err(),
        Some(KernelStatus::WouldBlock)
    );
    let page = world
        .authority
        .vm
        .first_4k_leaf(
            match world.authority.address_spaces[world.roots[1].address_space.slot as usize] {
                AddressSpaceSlot::Live { root, .. } => root,
                _ => panic!(),
            },
        )
        .unwrap()
        .unwrap()
        .1;
    assert_eq!(
        world
            .authority
            .reserve_boot_import_window_leaf(
                lease.address_space_object(),
                0x4000,
                vm::PAGE_SIZE,
                0,
                page
            )
            .err(),
        Some(KernelStatus::WouldBlock)
    );
    assert_eq!(world.authority.address_space_free_pool_pages(), pool);
    world
        .authority
        .commit_ordinary_creator_cancel(
            &lease,
            prepared,
            custody,
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap_or_else(|(status, _)| panic!("{status:?}"));
    assert_eq!(
        world
            .authority
            .next_ordinary_creator_scrub(&lease, &world.resident),
        Ok(None)
    );
    world
        .authority
        .close_ordinary_creator_physical(&mut lease, &world.fault, &mut world.resident)
        .unwrap();
}

#[test]
fn ordinary_creator_building_staged_original_token_is_consumed_and_fault_floor_stays_terminal() {
    let (mut world, control, active, child) = fixture();
    let mut lease = begin(&mut world, &control, active, child, 501);
    let mut layout = testutil::fixture_layout(
        LaunchOperationId::new(501).unwrap(),
        AssemblyRevision::new(201).unwrap(),
    );
    layout
        .seal
        .pager
        .bind_fixture_address_space(lease.address_space());
    let InitialPagerMode::ServicePager(ref mut pager) = layout.seal.pager else {
        panic!()
    };
    pager.pager = active.start().process;
    let record = layout.mappings.iter().flatten().next().copied().unwrap();
    let views = [KernelMappingView::from_initial_record(
        record,
        MappingViewState::Active,
    )];
    let token = world
        .fault
        .prepare_initial_views(lease.address_space(), layout.seal.pager, &views)
        .unwrap();
    let custody = InitialViewsCustody::Staged(token);
    let key = world.authority.ordinary_creator_cancel_key(&lease).unwrap();
    let prepared = world
        .authority
        .prepare_ordinary_creator_cancel(
            &lease,
            key,
            &custody,
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap();
    let InitialViewsCustody::Staged(ref token) = custody else {
        panic!()
    };
    assert!(world.fault.preflight_commit_initial_views(token).is_err());
    world
        .authority
        .commit_ordinary_creator_cancel(
            &lease,
            prepared,
            custody,
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap_or_else(|(status, _)| panic!("{status:?}"));
    assert_eq!(
        world
            .fault
            .validate_initial_views_terminal(lease.address_space()),
        Ok(())
    );
    assert_eq!(
        world
            .fault
            .prepare_initial_views(lease.address_space(), layout.seal.pager, &views)
            .err(),
        Some(KernelStatus::StaleHandle)
    );
    world
        .authority
        .close_ordinary_creator_physical(&mut lease, &world.fault, &mut world.resident)
        .unwrap();
}

#[test]
fn ordinary_creator_cancel_shared_page_reserves_actual_remaining_owner_and_rejects_pte_drift() {
    let (mut world, control, active, child) = fixture();
    let original = begin(&mut world, &control, active, child, 501);
    let (_, _original_views, shared) = seal(&mut world, &original, 501);
    let owner = world.owner();
    let handle = install_kernel_handle(
        world.authority.publication.handles_mut(owner.slot as usize),
        original.address_space_object(),
    )
    .unwrap();
    let words = testutil::fixture_words(
        LaunchOperationId::new(501).unwrap(),
        AssemblyRevision::new(201).unwrap(),
        301,
    );
    world
        .authority
        .start_prepare_ordinary_creator(owner, child, &words, handle, Deadline::new(50, 3))
        .unwrap();
    let lease = begin(&mut world, &control, active, child, 502);
    let scope = world.scope(1);
    let mut layout = testutil::mutate_layout(
        &testutil::fixture_layout(
            LaunchOperationId::new(502).unwrap(),
            AssemblyRevision::new(201).unwrap(),
        ),
        |mappings| {
            for record in mappings.iter_mut().flatten() {
                record.charge_owner.subject = scope.subject;
                record.charge_owner.package_instance = PackageInstanceId::new(301).unwrap();
            }
        },
    );
    let InitialPagerMode::ServicePager(ref mut pager) = layout.seal.pager else {
        panic!()
    };
    pager.pager = active.start().process;
    let (layout, _, views, _) = build_launch_unpublished_space(
        &mut world.authority,
        &mut world.fault,
        &mut world.resident,
        layout,
        lease.address_space_object(),
        Some(shared),
        true,
    );
    let custody = InitialViewsCustody::Unpublished(views);
    let key = world.authority.ordinary_creator_cancel_key(&lease).unwrap();
    let AddressSpaceSlot::InitialLayoutSealed { root, .. } =
        world.authority.address_spaces[lease.address_space().slot as usize]
    else {
        panic!()
    };
    let entry = layout.mappings[0].unwrap();
    world
        .authority
        .vm
        .protect_4k(
            root,
            entry.base,
            vm::PagePerms {
                read: true,
                write: false,
                execute: false,
            },
        )
        .unwrap();
    let pool = world.authority.address_space_free_pool_pages();
    assert!(world
        .authority
        .prepare_ordinary_creator_cancel(
            &lease,
            key,
            &custody,
            &mut world.fault,
            &mut world.resident
        )
        .is_err());
    assert_eq!(world.authority.address_space_free_pool_pages(), pool);
    assert!(world
        .fault
        .preflight_initial_views_rollback(lease.address_space(), &custody, None)
        .is_ok());
    world
        .authority
        .vm
        .protect_4k(root, entry.base, mapping_page_perms(&entry))
        .unwrap();
    let prepared = world
        .authority
        .prepare_ordinary_creator_cancel(
            &lease,
            key,
            &custody,
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap();
    let remaining = original.address_space().slot as usize;
    assert!(matches!(
        world.authority.address_space_mutations[remaining],
        AddressSpaceMutationSlot::D130 { .. }
    ));
    let summary = world
        .authority
        .commit_ordinary_creator_cancel(
            &lease,
            prepared,
            custody,
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap_or_else(|(status, _)| panic!("{status:?}"));
    assert_eq!(summary.retained_page_count, 1);
    assert!(summary.remaining_attachment_count > 0);
    assert!(matches!(
        world.authority.address_space_mutations[remaining],
        AddressSpaceMutationSlot::Idle
    ));
    let AddressSpaceSlot::DraftBound { root, .. } = world.authority.address_spaces[remaining]
    else {
        panic!()
    };
    assert!(world
        .authority
        .vm
        .query_resident(root, entry.base)
        .unwrap()
        .is_some());
}

#[test]
fn ordinary_creator_completed_building_records_require_full_initial_coverage_before_cancel() {
    let (mut world, control, active, child) = fixture();
    let lease = begin(&mut world, &control, active, child, 501);
    let scope = world.scope(1);
    let mut layout = testutil::mutate_layout(
        &testutil::fixture_layout(
            LaunchOperationId::new(501).unwrap(),
            AssemblyRevision::new(201).unwrap(),
        ),
        |mappings| {
            for record in mappings.iter_mut().flatten() {
                record.charge_owner.subject = scope.subject;
                record.charge_owner.package_instance = PackageInstanceId::new(301).unwrap();
            }
        },
    );
    let InitialPagerMode::ServicePager(ref mut pager) = layout.seal.pager else {
        panic!()
    };
    pager.pager = active.start().process;
    let (layout, _, views, _) = super::super::tests::build_launch_initial_space(
        &mut world.authority,
        &mut world.fault,
        &mut world.resident,
        layout,
        lease.address_space_object(),
        None,
        false,
        false,
    );
    let custody = InitialViewsCustody::Unpublished(views);
    assert_eq!(
        world
            .authority
            .address_space_phase(lease.address_space_object()),
        Ok(AddressSpacePhase::Building)
    );
    let key = world.authority.ordinary_creator_cancel_key(&lease).unwrap();
    let prepared = world
        .authority
        .prepare_ordinary_creator_cancel(
            &lease,
            key,
            &custody,
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap();
    world
        .authority
        .abort_ordinary_creator_cancel(prepared, &mut world.fault, &mut world.resident);
    let AddressSpaceSlot::Building { root, .. } =
        world.authority.address_spaces[lease.address_space().slot as usize]
    else {
        panic!()
    };
    let record = layout.mappings[0].unwrap();
    for gva in record_pages(&record) {
        let page = world.authority.vm.unmap_4k(root, gva).unwrap();
        ResidentPageLifecycle::commit_release(
            &mut world.resident,
            ResidentReleaseSite {
                page,
                address_space: lease.address_space(),
                gva,
            },
        );
    }
    // Both directions now omit those pages, but the original completed record still exists.
    let pool = world.authority.address_space_free_pool_pages();
    let views = world
        .fault
        .preflight_initial_views_rollback(lease.address_space(), &custody, None)
        .unwrap();
    assert_eq!(
        world
            .authority
            .prepare_ordinary_creator_cancel(
                &lease,
                key,
                &custody,
                &mut world.fault,
                &mut world.resident
            )
            .err(),
        Some(KernelStatus::OperationDenied)
    );
    assert_eq!(world.authority.address_space_free_pool_pages(), pool);
    assert_eq!(
        world
            .fault
            .preflight_initial_views_rollback(lease.address_space(), &custody, None),
        Ok(views)
    );
    assert_eq!(
        world
            .authority
            .address_space_phase(lease.address_space_object()),
        Ok(AddressSpacePhase::Building)
    );
}
