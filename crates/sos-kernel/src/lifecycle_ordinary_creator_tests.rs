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
    fixture_from_world(std::boxed::Box::new(World::new(2,2,2,2)), 1)
}

fn fixture_from_world(mut world:std::boxed::Box<World>, staged_ceiling: u32) -> (
    std::boxed::Box<World>,MemoryControlAuthority,ActiveMemoryControlFact,RawHandle,
) {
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
    #[cfg(feature = "c4-memory-import")]
    control.stage_anonymous_import(object, shared::boot_memory_import::BootMemoryImportPolicy {
        system_workspace_id: mm.context.workspace.workspace.raw(),
        ..crate::boot_generation::memory_policy_for_test()
    }, [0x71; 32], 70, 8, 90, 0x7001).unwrap();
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
                staged_ceiling,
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
    assert_ne!(space.decode().unwrap().slot, lease.address_space_object().slot,
        "the creator must resolve the actual caller-local handle, not reinterpret its arena id");
    assert_eq!(table.resolve(space, HandleType::AddressSpace, Rights::NONE).unwrap().object,
        lease.address_space_object());
    let snapshot = table.snapshot_id();
    let words = testutil::fixture_words(
        LaunchOperationId::new(501).unwrap(),
        AssemblyRevision::new(201).unwrap(),
        301,
    );
    let usage = world.usage();
    let free_pages = world.authority.address_space_free_pool_pages();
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
    assert_eq!(world.usage(), usage);
    assert_eq!(world.authority.address_space_free_pool_pages(), free_pages);
    for index in [0, 1, 2] {
        let mut wrong_identity = words;
        wrong_identity[index] += 1;
        assert!(world.authority.start_prepare_ordinary_creator(owner, child, &wrong_identity,
            space, Deadline::new(50, 3)).is_err());
        assert_eq!(world.authority.handles(owner).unwrap().snapshot_id(), snapshot);
        assert_eq!(world.authority.validate_ordinary_creator_custody(&lease), Ok(()));
        assert_eq!(world.authority.authority_usage(child_object), Ok((1, 0)));
        assert_eq!(world.usage(), usage);
        assert_eq!(world.authority.address_space_free_pool_pages(), free_pages);
    }
    let parts = space.decode().unwrap();
    let stale_space = RawHandle::new(parts.slot, parts.generation + 1, HandleType::AddressSpace).unwrap();
    let stale_child = {
        let parts = child.decode().unwrap();
        RawHandle::new(parts.slot, parts.generation + 1, HandleType::LaunchAuthority).unwrap()
    };
    for (target, raw_as) in [(child, stale_space), (stale_child, space)] {
        assert_eq!(world.authority.start_prepare_ordinary_creator(owner, target, &words,
            raw_as, Deadline::new(50, 3)), Err(KernelStatus::StaleHandle));
        assert_eq!(world.authority.handles(owner).unwrap().snapshot_id(), snapshot);
        assert_eq!(world.authority.validate_ordinary_creator_custody(&lease), Ok(()));
        assert_eq!(world.authority.authority_usage(child_object), Ok((1, 0)));
        assert_eq!(world.usage(), usage);
        assert_eq!(world.authority.address_space_free_pool_pages(), free_pages);
    }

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

fn retained_validate(
    world: &World,
    control: &mut MemoryControlAuthority,
    active: ActiveMemoryControlFact,
    child: RawHandle,
    launch: u64,
) -> u64 {
    control
        .validate_retained_ordinary_creator(
            &world.authority,
            active,
            world.owner(),
            child,
            LaunchOperationId::new(launch).unwrap(), None,
            Deadline::new(50, 3),
        )
        .unwrap()
}

fn retained_child(world: &mut World) -> RawHandle {
    world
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
        .unwrap()
}

fn retained_begin(
    world: &mut World,
    control: &mut MemoryControlAuthority,
    active: ActiveMemoryControlFact,
    child: RawHandle,
    launch: u64,
    key: u64,
) -> crate::lifecycle::ordinary_creator::RetainedOrdinaryCreatorObservation {
    let assembler = world.owner();
    control
        .begin_retained_ordinary_creator(
            &mut world.authority,
            active,
            key,
            assembler,
            child,
            LaunchOperationId::new(launch).unwrap(),
            Deadline::new(50, 3),
        )
        .unwrap()
}

#[test]
fn ordinary_creator_header_rpc_deadline_can_be_shorter_than_system_authority() {
    let (world, control, active, child) = fixture();
    let mut target = [0; shared::native_action::TARGET_BYTES];
    shared::native_action::NativeTargetReference {
        assembly_object_id: [1; 32],
        action: shared::native_action::NativeActionReference {
            source_object_id: [2; 32],
            realm: shared::native_action::DeploymentRealm::System,
            name: "service",
        },
    }
    .encode_into(&mut target)
    .unwrap();
    let mut header = shared::memory_service::MmOrdinaryHeader {
        caller_local_la: child,
        assembly_revision: 201,
        package_instance: 301,
        outer_end: AbsoluteDeadline::new(90, 3),
        catalog_bytes: 1,
        record_bytes: 1,
        source_bytes: 1,
        package_bytes: 1,
        startup_bytes: shared::startup_abi::STARTUP_DATA_HEADER_BYTES as u64,
        target,
        startup_digest: [3; 32],
    };
    for end in [AbsoluteDeadline::new(90, 3), AbsoluteDeadline::new(80, 3)] {
        header.outer_end = end;
        assert_eq!(
            control.preflight_ordinary_creator_header(
                &world.authority, active, world.owner(),
                LaunchOperationId::new(501).unwrap(), header, Deadline::new(50, 3),
            ),
            Ok(()), "{end:?}",
        );
    }
    for end in [AbsoluteDeadline::new(91, 3), AbsoluteDeadline::new(80, 4)] {
        header.outer_end = end;
        assert_eq!(
            control.preflight_ordinary_creator_header(
                &world.authority, active, world.owner(),
                LaunchOperationId::new(501).unwrap(), header, Deadline::new(50, 3),
            ),
            Err(KernelStatus::StalePermit),
        );
    }
}

#[test]
fn ordinary_creator_retained_validate_and_begin_exact_replay_allocate_once() {
    let (mut world, mut control, active, child) = fixture();
    let free = world.authority.address_space_free_pool_pages();
    let key = retained_validate(&world, &mut control, active, child, 501);
    assert_eq!(world.authority.address_space_free_pool_pages(), free);
    assert_eq!(
        retained_validate(&world, &mut control, active, child, 501),
        key
    );
    assert_eq!(
        control.acknowledge_retained_ordinary_creator(active, key),
        Err(KernelStatus::WouldBlock)
    );
    let first = retained_begin(&mut world, &mut control, active, child, 501, key);
    let after = world.authority.address_space_free_pool_pages();
    assert!(after < free);
    assert_eq!(
        retained_begin(&mut world, &mut control, active, child, 501, key),
        first
    );
    assert_eq!(
        retained_validate(&world, &mut control, active, child, 501),
        key
    );
    assert_eq!(world.authority.address_space_free_pool_pages(), after);
    let assembler = world.owner();
    assert_eq!(
        control.begin_retained_ordinary_creator(
            &mut world.authority,
            active,
            key,
            assembler,
            child,
            LaunchOperationId::new(502).unwrap(),
            Deadline::new(50, 3)
        ),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(
        control.begin_retained_ordinary_creator(
            &mut world.authority,
            active,
            key,
            assembler,
            child,
            LaunchOperationId::new(501).unwrap(),
            Deadline::new(90, 3)
        ),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(
        control.query_retained_ordinary_creator(&world.authority, active, key),
        Ok(first)
    );
    assert_eq!(world.authority.address_space_free_pool_pages(), after);
    assert!(!control.ordinary_creator_retirement_ready());
    std::println!("ordinary_creator storage: capacity={} operation={} option={} total={} identity={} lease={} control={}",
        ORDINARY_CREATOR_OPERATION_CAPACITY, core::mem::size_of::<OrdinaryCreatorOperation>(),
        core::mem::size_of::<Option<OrdinaryCreatorOperation>>(),
        core::mem::size_of::<Option<OrdinaryCreatorOperation>>() * ORDINARY_CREATOR_OPERATION_CAPACITY,
        core::mem::size_of::<OrdinaryCreatorIdentity>(), core::mem::size_of::<OrdinaryCreatorLease>(),
        core::mem::size_of::<MemoryControlAuthority>());
}

#[test]
fn ordinary_creator_retained_no_creator_lost_ack_and_lookup_are_exact() {
    use crate::lifecycle::ordinary_creator::RetainedOrdinaryCreatorPhase as Phase;
    let (mut world, mut control, active, child) = fixture();
    let key = retained_validate(&world, &mut control, active, child, 501);
    let assembler = world.authority.start_fact(world.owner()).unwrap();
    let free = world.authority.address_space_free_pool_pages();
    control
        .cancel_retained_ordinary_creator_before_begin(active, key)
        .unwrap();
    let observation = control
        .query_retained_ordinary_creator(&world.authority, active, key)
        .unwrap();
    assert_eq!(observation.phase, Phase::ConsumedNoCreator);
    assert_eq!(observation.address_space, None);
    let owner = world.owner();
    assert_eq!(
        control.begin_retained_ordinary_creator(
            &mut world.authority,
            active,
            key,
            owner,
            child,
            LaunchOperationId::new(501).unwrap(),
            Deadline::new(50, 3)
        ),
        Err(KernelStatus::AlreadyCompleted)
    );
    assert!(!control.ordinary_creator_retirement_ready());
    control
        .acknowledge_retained_ordinary_creator(active, key)
        .unwrap();
    control
        .acknowledge_retained_ordinary_creator(active, key)
        .unwrap();
    assert!(control.ordinary_creator_retirement_ready());
    assert_eq!(
        control.query_retained_ordinary_creator(&world.authority, active, key),
        Ok(observation)
    );
    assert_eq!(
        control.lookup_retained_ordinary_creator(
            active,
            assembler,
            child,
            LaunchOperationId::new(501).unwrap(),
            AssemblyRevision::new(201).unwrap(),
            PackageInstanceId::new(301).unwrap()
        ),
        Ok(key)
    );
    assert_eq!(
        control.lookup_retained_ordinary_creator(
            active,
            assembler,
            child,
            LaunchOperationId::new(501).unwrap(),
            AssemblyRevision::new(202).unwrap(),
            PackageInstanceId::new(301).unwrap()
        ),
        Err(KernelStatus::StalePermit)
    );
    // A live LA cannot forget consumed launch identity, even after another admission.
    retained_validate(&world, &mut control, active, child, 502);
    assert_eq!(
        control.query_retained_ordinary_creator(&world.authority, active, key),
        Ok(observation)
    );
    world
        .authority
        .close_local_system_launch_authority(owner, child)
        .unwrap();
    assert_eq!(
        control.lookup_retained_ordinary_creator(
            active,
            assembler,
            child,
            LaunchOperationId::new(501).unwrap(),
            AssemblyRevision::new(201).unwrap(),
            PackageInstanceId::new(301).unwrap()
        ),
        Ok(key)
    );
    let successor = retained_child(&mut world);
    let next = retained_validate(&world, &mut control, active, successor, 501);
    assert_ne!(next, key);
    assert_eq!(
        control.query_retained_ordinary_creator(&world.authority, active, key),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(
        control.acknowledge_retained_ordinary_creator(active, key),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(
        control
            .validate_retained_ordinary_creator(
                &world.authority,
                active,
                owner,
                child,
                LaunchOperationId::new(501).unwrap(), None,
                Deadline::new(50, 3)
            )
            .err(),
        Some(KernelStatus::StaleHandle)
    );
    assert_eq!(world.authority.address_space_free_pool_pages(), free);
}

#[test]
fn ordinary_creator_retained_k2_ack_cannot_cross_live_k1_or_fake_absent_terminal() {
    let (mut world, mut control, active, child) = fixture();
    let free = world.authority.address_space_free_pool_pages();
    let k1 = retained_validate(&world, &mut control, active, child, 501);
    let k2 = retained_validate(&world, &mut control, active, child, 502);
    control
        .cancel_retained_ordinary_creator_before_begin(active, k2)
        .unwrap();
    control
        .acknowledge_retained_ordinary_creator(active, k2)
        .unwrap();
    let terminal = control
        .query_retained_ordinary_creator(&world.authority, active, k2)
        .unwrap();
    for launch in 503..501 + ORDINARY_CREATOR_OPERATION_CAPACITY as u64 {
        retained_validate(&world, &mut control, active, child, launch);
    }
    let owner = world.owner();
    assert_eq!(
        control.validate_retained_ordinary_creator(
            &world.authority,
            active,
            owner,
            child,
            LaunchOperationId::new(600).unwrap(), None,
            Deadline::new(50, 3)
        ),
        Err(KernelStatus::ResourceExhausted)
    );
    assert_eq!(
        control.query_retained_ordinary_creator(&world.authority, active, k2),
        Ok(terminal)
    );
    assert!(control
        .query_retained_ordinary_creator(&world.authority, active, k1)
        .is_ok());
    assert_eq!(
        control.query_retained_ordinary_creator(&world.authority, active, 0),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(
        control.query_retained_ordinary_creator(&world.authority, active, 100),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(world.authority.address_space_free_pool_pages(), free);
    control
        .cancel_retained_ordinary_creator_before_begin(active, k1)
        .unwrap();
    control
        .acknowledge_retained_ordinary_creator(active, k1)
        .unwrap();
    // Real local LA Close retires its generation, but cannot erase live k1 custody.
    world
        .authority
        .close_local_system_launch_authority(owner, child)
        .unwrap();
    let successor = retained_child(&mut world);
    retained_validate(&world, &mut control, active, successor, 501);
    assert_eq!(
        control.query_retained_ordinary_creator(&world.authority, active, k1),
        Err(KernelStatus::StalePermit)
    );
    assert_eq!(
        control.query_retained_ordinary_creator(&world.authority, active, k2),
        Err(KernelStatus::StalePermit)
    );
}

#[test]
fn ordinary_creator_retained_ack_waits_for_actual_original_physical_closure() {
    let (mut world, mut control, active, child) = fixture();
    let key = retained_validate(&world, &mut control, active, child, 501);
    retained_begin(&mut world, &mut control, active, child, 501, key);
    assert_eq!(
        control.cancel_retained_ordinary_creator_before_begin(active, key),
        Err(KernelStatus::WrongState)
    );
    assert_eq!(
        control.acknowledge_retained_ordinary_creator(active, key),
        Err(KernelStatus::WouldBlock)
    );
    let (_, views, _) = seal(
        &mut world,
        control
            .retained_ordinary_creator_lease_mut(active, key)
            .unwrap(),
        501,
    );
    let plan = control
        .prepare_d90_revocation(active, false)
        .unwrap()
        .unwrap();
    control.commit_begin_revocation(plan);
    world.freeze(active.start());
    let termination = world
        .authority
        .termination_fact(active.start().process)
        .unwrap();
    assert_eq!(
        control.preflight_retire(active, &termination),
        Err(KernelStatus::WouldBlock)
    );
    let lease = control
        .retained_ordinary_creator_lease_mut(active, key)
        .unwrap();
    let cancel_key = world.authority.ordinary_creator_cancel_key(lease).unwrap();
    let custody = InitialViewsCustody::Unpublished(views);
    let prepared = world
        .authority
        .prepare_ordinary_creator_cancel(
            lease,
            cancel_key,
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
        .unwrap_or_else(|(status, _)| panic!("{status:?}"));
    assert_eq!(
        control.acknowledge_retained_ordinary_creator(active, key),
        Err(KernelStatus::WouldBlock)
    );
    assert!(!control.ordinary_creator_retirement_ready());
    assert_eq!(
        control.preflight_retire(active, &termination),
        Err(KernelStatus::WouldBlock)
    );
    let lease = control
        .retained_ordinary_creator_lease_mut(active, key)
        .unwrap();
    assert!(world
        .authority
        .close_ordinary_creator_physical(lease, &world.fault, &mut world.resident)
        .is_err());
    while let Some(request) = world
        .authority
        .next_ordinary_creator_scrub(
            control
                .retained_ordinary_creator_lease_mut(active, key)
                .unwrap(),
            &world.resident,
        )
        .unwrap()
    {
        assert_eq!(
            control.acknowledge_retained_ordinary_creator(active, key),
            Err(KernelStatus::WouldBlock)
        );
        let receipt =
            ScrubbedResidentReceipt::from_hivebase(request.page(), request.backing_operation())
                .unwrap();
        world
            .authority
            .commit_ordinary_creator_scrub(
                control
                    .retained_ordinary_creator_lease_mut(active, key)
                    .unwrap(),
                &mut world.resident,
                receipt,
            )
            .unwrap();
    }
    assert_eq!(
        control.acknowledge_retained_ordinary_creator(active, key),
        Err(KernelStatus::WouldBlock)
    );
    let lease = control
        .retained_ordinary_creator_lease_mut(active, key)
        .unwrap();
    world
        .authority
        .close_ordinary_creator_physical(lease, &world.fault, &mut world.resident)
        .unwrap();
    let terminal = control
        .query_retained_ordinary_creator(&world.authority, active, key)
        .unwrap();
    control
        .acknowledge_retained_ordinary_creator(active, key)
        .unwrap();
    control
        .acknowledge_retained_ordinary_creator(active, key)
        .unwrap();
    assert_eq!(
        control.query_retained_ordinary_creator(&world.authority, active, key),
        Ok(terminal)
    );
    assert!(control.ordinary_creator_retirement_ready());
    let later = world.authority.address_space_begin().unwrap();
    assert_eq!(later.slot, terminal.address_space.unwrap().slot);
    assert_ne!(later.generation, terminal.address_space.unwrap().generation);
    assert_eq!(
        control.query_retained_ordinary_creator(&world.authority, active, key),
        Ok(terminal)
    );
}

#[test]
fn ordinary_creator_retained_launch_deduplication_uses_each_actual_child_la() {
    let (mut world, mut control, active, first_child) = fixture();
    let second_child = retained_child(&mut world);
    let k1 = retained_validate(&world, &mut control, active, first_child, 501);
    let k2 = retained_validate(&world, &mut control, active, second_child, 501);
    assert_ne!(k1, k2);
    let owner = world.owner();
    let free = world.authority.address_space_free_pool_pages();
    assert_eq!(
        control.begin_retained_ordinary_creator(
            &mut world.authority,
            active,
            k1,
            owner,
            second_child,
            LaunchOperationId::new(501).unwrap(),
            Deadline::new(50, 3)
        ),
        Err(KernelStatus::OperationDenied)
    );
    assert_eq!(world.authority.address_space_free_pool_pages(), free);
    let first = retained_begin(&mut world, &mut control, active, first_child, 501, k1);
    let second = retained_begin(&mut world, &mut control, active, second_child, 501, k2);
    assert_ne!(first.address_space, second.address_space);
    assert_eq!(
        retained_begin(&mut world, &mut control, active, first_child, 501, k1),
        first
    );
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_creator_native_joint_building_cancel_requires_real_closure_and_replays_it() {
    use shared::memory_control_ordinary::MemoryControlOrdinaryPhase as Phase;
    let (mut world, mut control, active, child) = fixture();
    let key = retained_validate(&world, &mut control, active, child, 501);
    let free = world.authority.address_space_free_pool_pages();
    retained_begin(&mut world, &mut control, active, child, 501, key);
    let lease = control
        .retained_ordinary_creator_lease_mut(active, key)
        .unwrap();
    let token = world
        .authority
        .reserve_initial_mapping_slot(lease.address_space_object(), 0)
        .unwrap();
    assert_eq!(
        control.cancel_retained_building_ordinary_creator(
            &mut world.authority,
            active,
            key,
            &mut world.fault,
            &mut world.resident
        ),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(
        control.acknowledge_retained_ordinary_creator(active, key),
        Err(KernelStatus::WouldBlock)
    );
    world.authority.abort_initial_mapping_slot(token);
    let closed = control
        .cancel_retained_building_ordinary_creator(
            &mut world.authority,
            active,
            key,
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap();
    assert_eq!(closed.wire().phase, Phase::PhysicalClosed);
    assert_eq!(world.authority.address_space_free_pool_pages(), free);
    assert_eq!(
        control.cancel_retained_building_ordinary_creator(
            &mut world.authority,
            active,
            key,
            &mut world.fault,
            &mut world.resident
        ),
        Ok(closed)
    );
    control
        .acknowledge_retained_ordinary_creator(active, key)
        .unwrap();
    assert_eq!(
        control.query_retained_ordinary_creator(&world.authority, active, key),
        Ok(closed)
    );
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_creator_native_joint_retired_child_la_cycles_exceed_capacity_without_launch_order() {
    let (mut world, mut control, active, mut child) = fixture();
    for cycle in 0..(3 * ORDINARY_CREATOR_OPERATION_CAPACITY) {
        let key = retained_validate(&world, &mut control, active, child, 501);
        let terminal = control
            .cancel_retained_building_ordinary_creator(
                &mut world.authority,
                active,
                key,
                &mut world.fault,
                &mut world.resident,
            )
            .unwrap();
        control
            .acknowledge_retained_ordinary_creator(active, key)
            .unwrap();
        assert_eq!(
            control.query_retained_ordinary_creator(&world.authority, active, key),
            Ok(terminal)
        );
        // The actual original caller retires its child generation. MM never closes a selector.
        let owner = world.owner();
        world
            .authority
            .close_local_system_launch_authority(owner, child)
            .unwrap();
        assert_eq!(
            control.query_retained_ordinary_creator(&world.authority, active, key),
            Ok(terminal)
        );
        child = retained_child(&mut world);
        let next = retained_validate(&world, &mut control, active, child, 501);
        assert!(next > key);
        assert_eq!(
            control.query_retained_ordinary_creator(&world.authority, active, key),
            Err(KernelStatus::StalePermit)
        );
        assert!(cycle == 0 || key > 1);
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_creator_mm_death_cannot_consume_live_creator_or_held_source() {
    use crate::{
        capability::{ObjectAccess, SourceProducerKey},
        objects::{ObjectAuthority, PackageKeeper, SourceCreation, SourceGatewayAction},
    };
    use shared::{
        device_gateway::WorkspaceResourceIdentity,
        workspace_memory_gateway::{
            MappingIdentity, MemoryMethod, MemoryObjectIdentity, MemoryOperationRequest, PageRange,
        },
    };
    // Source birth and the HS transport are finite Host fixtures. Terminal facts below are
    // produced only by original D90/cancel/cache closure paths, never constructed by the test.
    let (mut world, mut control, active, child) = fixture();
    let key = retained_validate(&world, &mut control, active, child, 501);
    retained_begin(&mut world, &mut control, active, child, 501, key);
    let keeper_start = world.authority.start_fact(world.owner()).unwrap();
    let keeper = PackageKeeper {
        process: keeper_start.process,
        lifecycle_epoch: keeper_start.lifecycle_epoch,
    };
    let workspace = WorkspaceResourceIdentity::new(23, 29).unwrap();
    let mut hasher = blake3::Hasher::new();
    hasher.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
    hasher.update(&1u64.to_le_bytes());
    hasher.update(&[0x7a]);
    let content = shared::sealed_object::ContentBinding {
        store_id: [1; 32],
        publication: shared::package_catalog_service::NodePublication {
            revision: [2; 32],
            winner_record_id: [3; 32],
            ref_sequence: 4,
        },
        trust_epoch: 5,
        object_index: 0,
        kind: shared::package_manifest::ObjectKind::Content,
        object_hash: *hasher.finalize().as_bytes(),
        byte_length: 1,
        maximum_permissions: shared::sealed_object::PERMISSION_READ,
    };
    let reservation = MemoryOperationRequest {
        operation_id: 100,
        machine_policy_epoch: 11,
        boot_generation: active.generation().raw(),
        logical_workspace_id: active.start().context.workspace.workspace.raw(),
        logical_workspace_generation: active.start().context.workspace.generation,
        workspace,
        object: MemoryObjectIdentity {
            slot: 31,
            generation: 37,
        },
        mapping: MappingIdentity { id: 42, epoch: 43 },
        range: PageRange {
            base_page: 0,
            page_count: 1,
        },
        method: MemoryMethod::VirtualReserve {
            guard_low_pages: 0,
            guard_high_pages: 0,
        },
    };
    let creation = SourceCreation {
        producer: SourceProducerKey {
            boot_generation: active.generation().raw(),
            control: active.object(),
            control_epoch: active.control_epoch(),
            process: active.start().process,
            lifecycle_epoch: active.start().lifecycle_epoch.raw(),
            operation_id: 101,
        },
        keeper,
        content,
        virtual_reservation: reservation,
        residency: MemoryOperationRequest {
            operation_id: 101,
            method: MemoryMethod::CacheResident { execute: false },
            ..reservation
        },
    };
    let mut objects = ObjectAuthority::<2, 480>::new();
    let table = world
        .authority
        .live_handles(active.start().process)
        .unwrap();
    let token = table.reserve_source_handle(creation.producer).unwrap();
    let source = objects
        .begin_source(creation, token)
        .map_err(|(s, _)| s)
        .unwrap();
    let (mut gateway, _physical) =
        crate::objects::source_death_fixture_gateway(active.generation(), workspace);
    objects
        .drive_source_cache(
            source,
            SourceGatewayAction::Provision,
            &mut world.resident,
            &mut gateway,
        )
        .unwrap();
    objects
        .drive_source_cache(
            source,
            SourceGatewayAction::Write {
                page_index: 0,
                bytes: &[0x7a],
            },
            &mut world.resident,
            &mut gateway,
        )
        .unwrap();
    let handle = objects
        .seal_source_into(
            source,
            world
                .authority
                .live_handles(active.start().process)
                .unwrap(),
            GrantCeiling::new(
                GrantBounds::new(
                    Rights::from_bits(shared::sealed_object::SOURCE_RIGHT_READ),
                    Deadline::new(90, 3),
                    1,
                    0,
                ),
                source.revocation(),
            ),
            &mut world.resident,
            &mut gateway,
        )
        .unwrap();
    let revoke = control
        .prepare_d90_revocation(active, false)
        .unwrap()
        .unwrap();
    control.commit_begin_revocation(revoke);
    world.freeze(active.start());
    let termination = world
        .authority
        .termination_fact(active.start().process)
        .unwrap();
    assert_eq!(
        control.next_ordinary_creator_mm_death_key(active, &termination),
        Ok(Some(key))
    );
    assert_eq!(
        control.consume_ordinary_creator_mm_death(active, &termination, &objects),
        Err(KernelStatus::WouldBlock)
    );
    let terminal = control
        .cancel_retained_building_ordinary_creator(
            &mut world.authority,
            active,
            key,
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap();
    assert_eq!(
        control.next_ordinary_creator_mm_death_key(active, &termination),
        Ok(None)
    );
    assert!(!objects.source_generation_complete(active.generation().raw()));
    assert_eq!(
        control.consume_ordinary_creator_mm_death(active, &termination, &objects),
        Err(KernelStatus::WouldBlock)
    );
    assert_eq!(
        control.query_retained_ordinary_creator(&world.authority, active, key),
        Ok(terminal)
    );
    // Actual MM-held Source release and keeper D90 still precede original factory physical
    // closure. Creator consumption cannot substitute for either Source reference or backing.
    world
        .authority
        .reclaim_table(active.start().process)
        .unwrap()
        .close(handle, &mut objects)
        .unwrap();
    world.freeze(keeper_start);
    let keeper_death = world
        .authority
        .termination_fact(keeper_start.process)
        .unwrap();
    objects.source_business_owner_terminated(&keeper_death);
    objects.close_source_keeper(keeper);
    objects
        .drive_source_cache(
            source,
            SourceGatewayAction::Close,
            &mut world.resident,
            &mut gateway,
        )
        .unwrap();
    objects.retire_source(source).unwrap();
    assert!(objects.source_generation_complete(active.generation().raw()));
    control
        .consume_ordinary_creator_mm_death(active, &termination, &objects)
        .unwrap();
    assert_eq!(
        control.query_retained_ordinary_creator(&world.authority, active, key),
        Err(KernelStatus::StalePermit)
    );
    assert!(control.ordinary_creator_retirement_ready());
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_creator_live_mm_query_progress_after_actual_assembler_exit() {
    let (mut world, mut control, active, child) = fixture();
    let reserved = retained_validate(&world, &mut control, active, child, 501);
    let second = retained_child(&mut world);
    let building = retained_validate(&world, &mut control, active, second, 502);
    retained_begin(&mut world, &mut control, active, second, 502, building);
    let owner = world.owner();
    let assembler = world.authority.start_fact(owner).unwrap();
    // Host lifecycle mechanism: assembler exits separately. No MM/generation-death fiction.
    world.freeze(assembler);
    assert!(world.authority.termination_fact(owner).is_ok());
    assert_eq!(
        world.authority.start_fact(active.start().process),
        Ok(active.start())
    );
    assert_eq!(
        control.active_fact(active.object(), active.start()),
        Ok(active)
    );
    for key in [reserved, building] {
        assert!(control
            .retained_ordinary_creator_requires_cancel(
                &world.authority,
                active,
                key,
                Deadline::new(60, 3)
            )
            .unwrap());
        assert_eq!(
            control.acknowledge_retained_ordinary_creator(active, key),
            Err(KernelStatus::WouldBlock)
        );
        let terminal = control
            .progress_retained_ordinary_creator_query(
                &mut world.authority,
                active,
                key,
                Deadline::new(60, 3),
                &mut world.fault,
                &mut world.resident,
            )
            .unwrap();
        assert!(matches!(
            terminal.phase,
            RetainedOrdinaryCreatorPhase::ConsumedNoCreator
                | RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))
        ));
        assert_eq!(
            control.query_retained_ordinary_creator(&world.authority, active, key),
            Ok(terminal)
        );
        control
            .acknowledge_retained_ordinary_creator(active, key)
            .unwrap();
    }
    assert_eq!(
        control.active_fact(active.object(), active.start()),
        Ok(active)
    );
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_creator_live_mm_query_progress_after_real_la_close_or_scope_expiry() {
    let (mut world, mut control, active, child) = fixture();
    let reserved = retained_validate(&world, &mut control, active, child, 501);
    let owner = world.owner();
    world
        .authority
        .close_local_system_launch_authority(owner, child)
        .unwrap();
    let no_creator = control
        .progress_retained_ordinary_creator_query(
            &mut world.authority,
            active,
            reserved,
            Deadline::new(60, 3),
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap();
    assert_eq!(
        no_creator.phase,
        RetainedOrdinaryCreatorPhase::ConsumedNoCreator
    );
    let child = retained_child(&mut world);
    let building = retained_validate(&world, &mut control, active, child, 502);
    retained_begin(&mut world, &mut control, active, child, 502, building);
    assert!(!control
        .retained_ordinary_creator_requires_cancel(
            &world.authority,
            active,
            building,
            Deadline::new(89, 3)
        )
        .unwrap());
    let lease = control
        .retained_ordinary_creator_lease_mut(active, building)
        .unwrap();
    let token = world
        .authority
        .reserve_initial_mapping_slot(lease.address_space_object(), 0)
        .unwrap();
    // Expiry is a trigger, not a closure. Original staged token blocks real cancel.
    let pending = control
        .progress_retained_ordinary_creator_query(
            &mut world.authority,
            active,
            building,
            Deadline::new(90, 3),
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap();
    assert_eq!(
        pending.phase,
        RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::Building)
    );
    assert_eq!(
        control.acknowledge_retained_ordinary_creator(active, building),
        Err(KernelStatus::WouldBlock)
    );
    world.authority.abort_initial_mapping_slot(token);
    let closed = control
        .progress_retained_ordinary_creator_query(
            &mut world.authority,
            active,
            building,
            Deadline::new(91, 3),
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap();
    assert!(matches!(
        closed.phase,
        RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))
    ));
    assert_eq!(
        control.active_fact(active.object(), active.start()),
        Ok(active)
    );
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_creator_expired_unbound_query_retains_actual_custody_without_terminal() {
    let (mut world, mut control, active, child) = fixture();
    let key = retained_validate(&world, &mut control, active, child, 501);
    retained_begin(&mut world, &mut control, active, child, 501, key);
    let lease = control
        .retained_ordinary_creator_lease_mut(active, key)
        .unwrap();
    let (_layout, _held_views, _page) = seal(&mut world, lease, 501);
    let before = control
        .query_retained_ordinary_creator(&world.authority, active, key)
        .unwrap();
    assert_eq!(
        before.phase,
        RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::Unbound)
    );
    let free = world.authority.address_space_free_pool_pages();
    let observed = control
        .progress_retained_ordinary_creator_query(
            &mut world.authority,
            active,
            key,
            Deadline::new(91, 3),
            &mut world.fault,
            &mut world.resident,
        )
        .unwrap();
    assert_eq!(observed, before);
    assert_eq!(world.authority.address_space_free_pool_pages(), free);
    assert_eq!(
        control.acknowledge_retained_ordinary_creator(active, key),
        Err(KernelStatus::WouldBlock)
    );
    assert!(!control.ordinary_creator_retirement_ready());
    assert_eq!(
        control.active_fact(active.object(), active.start()),
        Ok(active)
    );
}

#[cfg(feature = "c4-memory-import")]
fn ordinary_stack_inputs(
    world: &World, control: &mut MemoryControlAuthority,
    active: ActiveMemoryControlFact, key: u64,
) -> (crate::memory_control::OrdinaryInitialStackSpec, crate::fault::PagerBinding) {
    let space = control.query_retained_ordinary_creator(&world.authority, active, key)
        .unwrap().address_space.unwrap();
    (crate::memory_control::OrdinaryInitialStackSpec {
        base: 0x6000_0000, pages: 1, guard_low_pages: 1, guard_high_pages: 1,
    }, crate::fault::PagerBinding {
        address_space: space, pager: active.start().process,
        ..testutil::fixture_pager_binding()
    })
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_initial_stack_prepares_real_capacity_and_retains_unknown_exact_key() {
    use crate::memory_control::OrdinaryInitialStackStep;
    let (mut world, mut control, active, child) = fixture();
    let assembler = world.owner();
    let key = retained_validate(&world, &mut control, active, child, 501);
    retained_begin(&mut world, &mut control, active, child, 501, key);
    let (spec, pager) = ordinary_stack_inputs(&world, &mut control, active, key);
    let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
    control.prepare_retained_ordinary_stack(&mut world.authority, &mut world.fault,
        &mut world.resident, active, key, assembler, child, LaunchOperationId::new(501).unwrap(),
        Deadline::new(50,3), workspace, spec, pager).unwrap();
    let pool = world.authority.address_space_free_pool_pages();
    let first = match control.ordinary_initial_stack_step(active, key).unwrap() {
        OrdinaryInitialStackStep::Transaction { action, request } => (action, request), _ => panic!(),
    };
    assert!(control.has_pending_ordinary_initial_stack());
    assert_eq!(control.prepare_ordinary_initial_namespace(active,workspace,1,1,1).err(),
        Some(KernelStatus::WouldBlock));
    // An unknown gateway result has no commit half. The same key, IDs, reservations and
    // exact immutable request survive; cancellation cannot infer HS absence from no PTE.
    assert_eq!(control.cancel_retained_building_ordinary_creator(&mut world.authority, active,
        key, &mut world.fault, &mut world.resident), Err(KernelStatus::WouldBlock));
    assert_eq!(control.acknowledge_retained_ordinary_creator(active,key), Err(KernelStatus::WouldBlock));
    // Cancel now retains a monotonic closing intent. The original request stays
    // available to mechanical cleanup, but creating dispatch cannot resume it.
    assert_eq!(control.prepare_retained_ordinary_stack(&mut world.authority, &mut world.fault,
        &mut world.resident, active, key, assembler, child, LaunchOperationId::new(501).unwrap(),
        Deadline::new(50,3), workspace, spec, pager), Err(KernelStatus::WrongState));
    assert_eq!(world.authority.address_space_free_pool_pages(), pool);
    match control.ordinary_initial_stack_step(active, key).unwrap() {
        OrdinaryInitialStackStep::Transaction { action, request } => assert_eq!((action,request),first),
        _ => panic!(),
    }
    let lease = control.retained_ordinary_creator_lease_mut(active,key).unwrap();
    let AddressSpaceSlot::Building { root, .. } = world.authority.address_spaces[lease.address_space().slot as usize] else {panic!()};
    assert_eq!(world.authority.vm.query_perms(root,spec.base), Ok(None));
    assert_eq!(world.authority.vm.query_perms(root,spec.base-vm::PAGE_SIZE), Ok(None));
    assert_eq!(world.authority.vm.query_perms(root,spec.base+vm::PAGE_SIZE), Ok(None));
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_initial_stack_rechecks_canonical_owner_deadline_before_reserving() {
    let (mut world, mut control, active, child) = fixture();
    let assembler = world.owner();
    let key = retained_validate(&world, &mut control, active, child, 501);
    retained_begin(&mut world, &mut control, active, child, 501, key);
    let (spec, pager) = ordinary_stack_inputs(&world, &mut control, active, key);
    let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23,29).unwrap();
    let pool = world.authority.address_space_free_pool_pages();
    for case in 0..4 {
        let mut changed = spec;
        let mut caller = assembler;
        let mut now = Deadline::new(50,3);
        if case == 0 { changed.pages=2; }
        if case == 1 { changed.base+=1; }
        if case == 2 { caller=active.start().process; }
        if case == 3 { now=Deadline::new(90,3); }
        assert!(control.prepare_retained_ordinary_stack(&mut world.authority, &mut world.fault,
            &mut world.resident, active,key,caller,child,LaunchOperationId::new(501).unwrap(),
            now,workspace,changed,pager).is_err());
        assert_eq!(world.authority.address_space_free_pool_pages(),pool);
    }
    control.prepare_retained_ordinary_stack(&mut world.authority, &mut world.fault,
        &mut world.resident,active,key,assembler,child,LaunchOperationId::new(501).unwrap(),
        Deadline::new(50,3),workspace,spec,pager).unwrap();
    let pool = world.authority.address_space_free_pool_pages();
    let drift = crate::memory_control::OrdinaryInitialStackSpec {base:spec.base+2*vm::PAGE_SIZE,..spec};
    assert_eq!(control.prepare_retained_ordinary_stack(&mut world.authority, &mut world.fault,
        &mut world.resident,active,key,assembler,child,LaunchOperationId::new(501).unwrap(),
        Deadline::new(50,3),workspace,drift,pager),Err(KernelStatus::StalePermit));
    assert_eq!(world.authority.address_space_free_pool_pages(),pool);
}

#[cfg(feature = "c4-memory-import")]
fn ordinary_stack_commit_hs_steps(control: &mut MemoryControlAuthority,
    active: ActiveMemoryControlFact, key: u64,
) -> crate::memory_control::OrdinaryInitialStackPage {
    use crate::boot_resident_gateway::workspace_memory_tests::{exchange_ordinary_stack_operation, Mode};
    use crate::memory_control::OrdinaryInitialStackStep;
    use shared::workspace_memory_gateway::WorkspaceMemoryAction;
    for _ in 0..4 {
        let OrdinaryInitialStackStep::Transaction {action,request} =
            control.ordinary_initial_stack_step(active,key).unwrap() else {panic!()};
        let (state,calls) = exchange_ordinary_stack_operation(action,request,
            if action == WorkspaceMemoryAction::Prepare {Mode::Prepared} else {Mode::Committed});
        assert_eq!(calls,1);
        control.commit_ordinary_initial_stack_step(active,key,action,request,state.unwrap()).unwrap();
    }
    let OrdinaryInitialStackStep::Materialize(page) = control.ordinary_initial_stack_step(active,key).unwrap() else {panic!()};
    page
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_initial_stack_maps_private_rw_nx_and_cancels_through_original_detach_release() {
    use crate::boot_resident_gateway::workspace_memory_tests::{exchange_ordinary_stack_materialization,
        exchange_ordinary_stack_release, exchange_ordinary_stack_cleanup, Mode};
    use crate::memory_control::OrdinaryInitialStackStep;
    use shared::workspace_memory_gateway::{WorkspaceResidentPage,WORKSPACE_MEMORY_RESIDENT_BASE};
    let (mut world, mut control, active, child) = fixture();
    let assembler=world.owner();
    let key=retained_validate(&world,&mut control,active,child,501);
    let pool=world.authority.address_space_free_pool_pages();
    retained_begin(&mut world,&mut control,active,child,501,key);
    let (spec,pager)=ordinary_stack_inputs(&world,&mut control,active,key);
    let workspace=shared::device_gateway::WorkspaceResourceIdentity::new(23,29).unwrap();
    control.prepare_retained_ordinary_stack(&mut world.authority,&mut world.fault,&mut world.resident,
        active,key,assembler,child,LaunchOperationId::new(501).unwrap(),Deadline::new(50,3),workspace,spec,pager).unwrap();
    let page=ordinary_stack_commit_hs_steps(&mut control,active,key);
    let page_id=page.page();
    let preserve_operation=page.request().operation_id;
    let mapping=page.mapping();
    for mode in [Mode::Uncertain, Mode::ZeroLeaseEpoch, Mode::MissingResident,
        Mode::InvalidMaterializedState,
        Mode::DriftIdentity, Mode::WrongCorrelation, Mode::BadDigest] {
        let OrdinaryInitialStackStep::Materialize(retry) =
            control.ordinary_initial_stack_step(active,key).unwrap() else { panic!() };
        let (rejected,calls)=exchange_ordinary_stack_materialization(retry,mode);
        assert_eq!(calls,1);
        assert!(rejected.is_err());
        let lease=control.retained_ordinary_creator_lease_mut(active,key).unwrap();
        let AddressSpaceSlot::Building {root,..}=
            world.authority.address_spaces[lease.address_space().slot as usize] else {panic!()};
        assert_eq!(world.authority.vm.query_perms(root,spec.base),Ok(None));
        assert!(matches!(control.ordinary_initial_stack_step(active,key),
            Ok(OrdinaryInitialStackStep::Materialize(_))));
    }
    let (receipt,calls)=exchange_ordinary_stack_materialization(page,Mode::Materialized(WorkspaceResidentPage {
        guest_physical_address:WORKSPACE_MEMORY_RESIDENT_BASE,lease_epoch:19,
    }));
    assert_eq!(calls,1);
    assert!(control.finish_retained_ordinary_stack_page(&mut world.authority,&world.fault,&mut world.resident,
        active,key,assembler,child,LaunchOperationId::new(501).unwrap(),Deadline::new(50,3),receipt.unwrap()).is_ok());
    assert!(matches!(control.ordinary_initial_stack_step(active,key),Ok(OrdinaryInitialStackStep::Mapped)));
    assert!(!control.has_pending_ordinary_initial_stack());
    let successor=control.prepare_ordinary_initial_namespace(active,workspace,1,1,1).unwrap();
    assert_eq!(successor.virtual_reservation().object.slot,mapping.binding.object.slot+1);
    assert_eq!(successor.virtual_reservation().operation_id,preserve_operation+1);
    let lease=control.retained_ordinary_creator_lease_mut(active,key).unwrap();
    let space=lease.address_space();
    let AddressSpaceSlot::Building{root,..}=world.authority.address_spaces[space.slot as usize] else{panic!()};
    assert_eq!(world.authority.vm.query_perms(root,spec.base),Ok(Some(vm::PagePerms{read:true,write:true,execute:false})));
    assert_eq!(world.authority.vm.query_resident(root,spec.base).unwrap().unwrap(),page_id);
    assert_eq!(world.authority.vm.query_perms(root,spec.base-vm::PAGE_SIZE),Ok(None));
    assert_eq!(world.authority.vm.query_perms(root,spec.base+vm::PAGE_SIZE),Ok(None));
    assert_eq!(mapping.binding.kind,MappingObjectKind::Stack);
    assert_eq!(mapping.binding.share,PageShareMode::Private);
    assert_eq!(mapping.binding.security_scope.raw(),0x7001);
    // Real D130 detaches the original root and keeps the exact Preserve page awaiting HS.
    {
        let lease=control.retained_ordinary_creator_lease_mut(active,key).unwrap();
        let cancel_key=world.authority.ordinary_creator_cancel_key(lease).expect("cancel key");
        let owner=world.authority.ordinary_initial_view_owner(lease,key).expect("view owner");
        let custody=world.fault.ordinary_creator_views_custody(owner).expect("retained views");
        let prepared=world.authority.prepare_ordinary_creator_cancel(lease,cancel_key,&custody,
            &mut world.fault,&mut world.resident).expect("prepare real mapped cancel");
        world.authority.commit_ordinary_creator_cancel(lease,prepared,custody,&mut world.fault,
            &mut world.resident).unwrap_or_else(|(status,_)|panic!("commit cancel {status:?}"));
        assert!(matches!(world.authority.ordinary_creator_progress(lease),
            Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: 1 })));
        let cursor=world.authority.next_ordinary_creator_scrub(lease,&world.resident).unwrap().unwrap();
        assert_eq!(cursor.page(),page_id);
        assert_eq!(world.authority.ordinary_creator_private_release_slot(lease,&world.resident,cursor.page()),Ok(None));
    }
    assert_eq!(control.acknowledge_retained_ordinary_creator(active,key),Err(KernelStatus::WouldBlock));
    for mode in [Mode::Uncertain, Mode::WrongCorrelation, Mode::DriftOperation,
        Mode::DriftIdentity, Mode::DriftRange, Mode::Reject] {
        let release=control.ordinary_initial_stack_release(&world.authority,&world.resident,active,key).unwrap();
        let (rejected,_)=exchange_ordinary_stack_release(release,mode);
        assert!(rejected.is_err());
        assert_eq!(control.acknowledge_retained_ordinary_creator(active,key),Err(KernelStatus::WouldBlock));
        let lease=control.retained_ordinary_creator_lease_mut(active,key).unwrap();
        assert!(matches!(world.authority.ordinary_creator_progress(lease),
            Ok(OrdinaryCreatorProgress::AwaitingScrub {remaining_pages:1})));
    }
    let release=control.ordinary_initial_stack_release(&world.authority,&world.resident,active,key).unwrap();
    let (unknown,calls)=exchange_ordinary_stack_release(release,Mode::Uncertain);
    assert_eq!(calls,1);
    assert!(unknown.is_err());
    assert_eq!(control.acknowledge_retained_ordinary_creator(active,key),Err(KernelStatus::WouldBlock));
    let release=control.ordinary_initial_stack_release(&world.authority,&world.resident,active,key).unwrap();
    let teardown_key=release.teardown_key();
    // Legacy boot scrub receipt must continue to reject this original Anonymous-origin page.
    assert!(world.resident.prepare_detached_recycle(teardown_key,page_id,
        &ScrubbedResidentReceipt::from_hivebase(page_id,release.preserve().operation_id).unwrap()).is_err());
    let (released,calls)=exchange_ordinary_stack_release(release,Mode::Released);
    assert_eq!(calls,2);
    let lease=control.retained_ordinary_creator_lease_mut(active,key).unwrap();
    assert!(world.authority.commit_ordinary_initial_stack_release(lease,&mut world.resident,released.unwrap()).is_ok());
    let closed=control.cancel_retained_building_ordinary_creator(&mut world.authority,active,key,
        &mut world.fault,&mut world.resident).unwrap();
    assert!(matches!(closed.phase,RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))));
    assert_eq!(world.authority.address_space_free_pool_pages(),pool);
    assert_eq!(control.cancel_retained_building_ordinary_creator(&mut world.authority,active,key,
        &mut world.fault,&mut world.resident),Ok(closed));
    assert_eq!(control.acknowledge_retained_ordinary_creator(active,key),Err(KernelStatus::WouldBlock));
    let (preserve,virtual_request)=control.ordinary_initial_stack_ack_requests(&world.authority,active,key).unwrap().unwrap();
    let action=shared::workspace_memory_gateway::WorkspaceMemoryAction::Acknowledge;
    let (lost,_)=exchange_ordinary_stack_cleanup(action,preserve,Mode::Acknowledged);
    drop(lost.unwrap());
    // PhysicalClosed remains the wire fact, but MM death must retain the still-unacknowledged
    // HS identities instead of dropping a physically terminal creator during D90 cleanup.
    let revoke=control.prepare_d90_revocation(active,false).unwrap().unwrap();
    control.commit_begin_revocation(revoke);
    world.freeze(active.start());
    let termination=world.authority.termination_fact(active.start().process).unwrap();
    let objects=crate::objects::ObjectAuthority::<2,480>::new();
    assert_eq!(control.query_retained_ordinary_creator(&world.authority,active,key),Ok(closed));
    assert_eq!(control.next_ordinary_creator_mm_death_key(active,&termination),Ok(Some(key)));
    assert_eq!(control.consume_ordinary_creator_mm_death(active,&termination,&objects),Err(KernelStatus::WouldBlock));
    assert_eq!(control.ordinary_initial_stack_ack_requests(&world.authority,active,key).unwrap(),Some((preserve,virtual_request)));
    let (first,_)=exchange_ordinary_stack_cleanup(action,preserve,Mode::Acknowledged);
    let (second,_)=exchange_ordinary_stack_cleanup(action,virtual_request,Mode::Acknowledged);
    assert!(control.commit_ordinary_initial_stack_ack(active,key,first.unwrap(),second.unwrap()).is_ok());
    assert_eq!(control.ordinary_initial_stack_ack_requests(&world.authority,active,key).unwrap(),None);
    assert_eq!(control.acknowledge_retained_ordinary_creator(active,key),Ok(()));
    assert_eq!(control.next_ordinary_creator_mm_death_key(active,&termination),Ok(None));
    control.consume_ordinary_creator_mm_death(active,&termination,&objects).unwrap();
    assert_eq!(control.query_retained_ordinary_creator(&world.authority,active,key),Err(KernelStatus::StalePermit));
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_initial_stack_unmapped_abort_retains_unknown_and_closes_every_original_phase() {
    use crate::boot_resident_gateway::workspace_memory_tests::{exchange_ordinary_stack_operation,
        exchange_ordinary_stack_cleanup,exchange_ordinary_stack_materialization,Mode};
    use crate::memory_control::{OrdinaryInitialStackStep,initial_stack::OrdinaryInitialStackCleanupStep};
    use shared::workspace_memory_gateway::{WorkspaceMemoryAction as A,WorkspaceResidentPage,
        WORKSPACE_MEMORY_RESIDENT_BASE};
    for completed in 0..=4 {
        let (mut world,mut control,active,child)=fixture();
        let assembler=world.owner();
        let key=retained_validate(&world,&mut control,active,child,501);
        let pool=world.authority.address_space_free_pool_pages();
        retained_begin(&mut world,&mut control,active,child,501,key);
        let (spec,pager)=ordinary_stack_inputs(&world,&mut control,active,key);
        let workspace=shared::device_gateway::WorkspaceResourceIdentity::new(23,29).unwrap();
        control.prepare_retained_ordinary_stack(&mut world.authority,&mut world.fault,&mut world.resident,
            active,key,assembler,child,LaunchOperationId::new(501).unwrap(),Deadline::new(50,3),workspace,spec,pager).unwrap();
        for _ in 0..completed {
            let OrdinaryInitialStackStep::Transaction {action,request}=control.ordinary_initial_stack_step(active,key).unwrap() else{panic!()};
            let (receipt,_)=exchange_ordinary_stack_operation(action,request,
                if action==A::Prepare {Mode::Prepared} else {Mode::Committed});
            control.commit_ordinary_initial_stack_step(active,key,action,request,receipt.unwrap()).unwrap();
        }
        if completed==4 {
            let OrdinaryInitialStackStep::Materialize(page)=control.ordinary_initial_stack_step(active,key).unwrap() else{panic!()};
            let (receipt,_)=exchange_ordinary_stack_materialization(page,Mode::Materialized(WorkspaceResidentPage {
                guest_physical_address:WORKSPACE_MEMORY_RESIDENT_BASE,lease_epoch:19 }));
            assert!(control.finish_retained_ordinary_stack_page(&mut world.authority,&world.fault,&mut world.resident,
                active,key,assembler,child,LaunchOperationId::new(501).unwrap(),Deadline::new(91,3),receipt.unwrap()).is_err());
        }
        control.begin_ordinary_initial_stack_abort(&world.authority,&world.fault,&world.resident,active,key).unwrap();
        assert!(control.has_pending_ordinary_initial_stack());
        assert!(control.finish_ordinary_initial_stack_abort(&mut world.authority,&mut world.fault,
            &mut world.resident,active,key).is_err());
        let mut exchanges=0;
        loop {
            let step=control.ordinary_initial_stack_cleanup_step(active,key).unwrap();
            let OrdinaryInitialStackCleanupStep::Transaction {action,request}=step else{break};
            let (unknown,calls)=exchange_ordinary_stack_cleanup(action,request,Mode::Uncertain);
            assert_eq!(calls,1);
            assert!(unknown.is_err());
            let OrdinaryInitialStackCleanupStep::Transaction {action:retry_action,request:retry_request}=
                control.ordinary_initial_stack_cleanup_step(active,key).unwrap() else{panic!()};
            assert_eq!((retry_action,retry_request),(action,request));
            assert!(control.has_pending_ordinary_initial_stack());
            assert_eq!(control.acknowledge_retained_ordinary_creator(active,key),Err(KernelStatus::WouldBlock));
            let committed = if matches!(request.method,shared::workspace_memory_gateway::MemoryMethod::VirtualReserve{..}) {
                completed>=2
            } else { completed==4 };
            let mode=match action { A::Prepare=>if committed {Mode::Committed}else{Mode::Prepared},
                A::Abort=>Mode::Aborted,A::Release=>Mode::Released,A::Acknowledge=>Mode::Acknowledged,_=>panic!() };
            if matches!(action,A::Abort | A::Release | A::Acknowledge) {
                // The real adapter authenticated a terminal reply, but the MM commit half
                // did not receive it. Keep the terminal action; never replay Prepare here.
                let (lost,calls)=exchange_ordinary_stack_cleanup(action,request,mode);
                assert_eq!(calls,1);
                drop(lost.unwrap());
                let OrdinaryInitialStackCleanupStep::Transaction {action:retry_action,request:retry_request}=
                    control.ordinary_initial_stack_cleanup_step(active,key).unwrap() else{panic!()};
                assert_eq!((retry_action,retry_request),(action,request));
            }
            let (receipt,calls)=exchange_ordinary_stack_cleanup(action,request,mode);
            assert_eq!(calls,1);
            assert!(control.commit_ordinary_initial_stack_cleanup_step(active,key,receipt.unwrap()).is_ok());
            exchanges+=1;
            assert!(exchanges<=6);
        }
        assert_eq!(exchanges,if completed<2 {3}else{6});
        control.finish_ordinary_initial_stack_abort(&mut world.authority,&mut world.fault,
            &mut world.resident,active,key).unwrap();
        assert!(!control.has_pending_ordinary_initial_stack());
        assert_eq!(world.authority.address_space_free_pool_pages(),pool);
        assert!(matches!(control.query_retained_ordinary_creator(&world.authority,active,key).unwrap().phase,
            RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))));
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_initial_stack_cleanup_consumes_only_authenticated_prepare_capacity_absence() {
    use crate::boot_resident_gateway::workspace_memory_tests::{exchange_ordinary_stack_operation,
        exchange_ordinary_stack_cleanup,Mode};
    use crate::memory_control::{OrdinaryInitialStackStep,initial_stack::OrdinaryInitialStackCleanupStep};
    use shared::workspace_memory_gateway::WorkspaceMemoryAction as A;
    for completed in [0,2] {
        let (mut world,mut control,active,child)=fixture();
        let assembler=world.owner();
        let key=retained_validate(&world,&mut control,active,child,501);
        let pool=world.authority.address_space_free_pool_pages();
        retained_begin(&mut world,&mut control,active,child,501,key);
        let (spec,pager)=ordinary_stack_inputs(&world,&mut control,active,key);
        let workspace=shared::device_gateway::WorkspaceResourceIdentity::new(23,29).unwrap();
        control.prepare_retained_ordinary_stack(&mut world.authority,&mut world.fault,&mut world.resident,
            active,key,assembler,child,LaunchOperationId::new(501).unwrap(),Deadline::new(50,3),workspace,spec,pager).unwrap();
        for _ in 0..completed {
            let OrdinaryInitialStackStep::Transaction {action,request}=control.ordinary_initial_stack_step(active,key).unwrap() else{panic!()};
            let (receipt,_)=exchange_ordinary_stack_operation(action,request,
                if action==A::Prepare {Mode::Prepared}else{Mode::Committed});
            control.commit_ordinary_initial_stack_step(active,key,action,request,receipt.unwrap()).unwrap();
        }
        control.begin_ordinary_initial_stack_abort(&world.authority,&world.fault,&world.resident,active,key).unwrap();
        let OrdinaryInitialStackCleanupStep::Transaction {action,request}=control.ordinary_initial_stack_cleanup_step(active,key).unwrap() else{panic!()};
        assert_eq!(action,A::Prepare);
        for mode in [Mode::Stale,Mode::Uncertain,Mode::Reject] {
            assert!(exchange_ordinary_stack_cleanup(action,request,mode).0.is_err());
            assert!(control.has_pending_ordinary_initial_stack());
            assert!(control.finish_ordinary_initial_stack_abort(&mut world.authority,&mut world.fault,
                &mut world.resident,active,key).is_err());
            let OrdinaryInitialStackCleanupStep::Transaction {action:again,request:exact}=
                control.ordinary_initial_stack_cleanup_step(active,key).unwrap() else{panic!()};
            assert_eq!((again,exact),(action,request));
        }
        let (not_sent,calls)=exchange_ordinary_stack_cleanup(A::Commit,request,Mode::ResourceExhausted);
        assert_eq!(calls,0);
        assert!(not_sent.is_err());
        assert!(control.has_pending_ordinary_initial_stack());
        let (absent,calls)=exchange_ordinary_stack_cleanup(action,request,Mode::ResourceExhausted);
        assert_eq!(calls,1);
        let absent=absent.unwrap();
        assert!(absent.prepare_absence_proven());
        assert_eq!(absent.state(),None);
        assert!(control.commit_ordinary_initial_stack_cleanup_step(active,key,absent).is_ok());
        if completed==2 {
            // Preserve never existed: no Preserve ACK. Only the real committed Virtual op
            // still needs Release and ACK; an unrelated absence cannot terminate that phase.
            let OrdinaryInitialStackCleanupStep::Transaction {action,request}=
                control.ordinary_initial_stack_cleanup_step(active,key).unwrap() else{panic!()};
            let (found,_)=exchange_ordinary_stack_cleanup(action,request,Mode::Committed);
            assert!(control.commit_ordinary_initial_stack_cleanup_step(active,key,found.unwrap()).is_ok());
            let (wrong_phase,_)=exchange_ordinary_stack_cleanup(A::Prepare,request,Mode::ResourceExhausted);
            assert!(control.commit_ordinary_initial_stack_cleanup_step(active,key,wrong_phase.unwrap()).is_err());
            for (action,mode) in [(A::Release,Mode::Released),(A::Acknowledge,Mode::Acknowledged)] {
                let OrdinaryInitialStackCleanupStep::Transaction {action:expected,request:exact}=
                    control.ordinary_initial_stack_cleanup_step(active,key).unwrap() else{panic!()};
                assert_eq!((expected,exact),(action,request));
                let (receipt,_)=exchange_ordinary_stack_cleanup(action,request,mode);
                assert!(control.commit_ordinary_initial_stack_cleanup_step(active,key,receipt.unwrap()).is_ok());
            }
        }
        assert!(matches!(control.ordinary_initial_stack_cleanup_step(active,key),
            Ok(OrdinaryInitialStackCleanupStep::LocalReady)));
        control.finish_ordinary_initial_stack_abort(&mut world.authority,&mut world.fault,
            &mut world.resident,active,key).unwrap();
        assert_eq!(world.authority.address_space_free_pool_pages(),pool);
        assert_eq!(control.acknowledge_retained_ordinary_creator(active,key),Ok(()));
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_initial_stack_pending_blocks_real_source_and_anonymous_admission_then_recovers() {
    use crate::memory_control::probe_ordinary_namespace_interleaving;
    use crate::memory_control::initial_stack::OrdinaryInitialStackCleanupStep;
    use crate::boot_resident_gateway::workspace_memory_tests::{exchange_ordinary_stack_materialization,
        exchange_ordinary_stack_cleanup,Mode};
    use shared::workspace_memory_gateway::{WorkspaceMemoryAction as A,WorkspaceResidentPage,
        WORKSPACE_MEMORY_RESIDENT_BASE};
    for kind in 0..4 {
        let mut canonical=None;
        // Both fixtures consume the same exact ordinary prefix. The first publishes the
        // real PTE, establishing that the successor request is legal before testing its gate.
        for mapped in [true,false] {
            let world=World::new_with_layout(2,2,2,2,|layout,context| {
                for record in layout.mappings.iter_mut().flatten() {
                    record.charge_owner=ChargeOwner { subject:context.subject,
                        workspace:context.workspace.workspace,package_instance:context.package_instance };
                }
                layout.seal.mapping_set_digest=testutil::layout_mapping_digest(&layout.mappings);
            });
            let (mut world,mut control,active,child)=fixture_from_world(std::boxed::Box::new(world), 1);
            let assembler=world.owner();
            let key=retained_validate(&world,&mut control,active,child,501);
            retained_begin(&mut world,&mut control,active,child,501,key);
            let (spec,pager)=ordinary_stack_inputs(&world,&mut control,active,key);
            let workspace=shared::device_gateway::WorkspaceResourceIdentity::new(23,29).unwrap();
            control.prepare_retained_ordinary_stack(&mut world.authority,&mut world.fault,&mut world.resident,
                active,key,assembler,child,LaunchOperationId::new(501).unwrap(),Deadline::new(50,3),workspace,spec,pager).unwrap();
            if mapped {
                let page=ordinary_stack_commit_hs_steps(&mut control,active,key);
                let (receipt,_)=exchange_ordinary_stack_materialization(page,Mode::Materialized(WorkspaceResidentPage {
                    guest_physical_address:WORKSPACE_MEMORY_RESIDENT_BASE,lease_epoch:19 }));
                assert!(control.finish_retained_ordinary_stack_page(&mut world.authority,&world.fault,&mut world.resident,
                    active,key,assembler,child,LaunchOperationId::new(501).unwrap(),Deadline::new(50,3),receipt.unwrap()).is_ok());
            }
            let mut objects=crate::objects::ObjectAuthority::<2,480>::new();
            let request=probe_ordinary_namespace_interleaving(&mut control,&mut world.authority,
                &mut world.fault,&mut world.resident,active,&mut objects,kind,!mapped);
            if mapped {canonical=Some(request);continue;}
            assert_eq!(Some(request),canonical);
            // Exact old ordinary replay remains admitted ahead of the shared namespace gate.
            control.prepare_retained_ordinary_stack(&mut world.authority,&mut world.fault,&mut world.resident,
                active,key,assembler,child,LaunchOperationId::new(501).unwrap(),Deadline::new(50,3),workspace,spec,pager).unwrap();
            control.begin_ordinary_initial_stack_abort(&world.authority,&world.fault,&world.resident,active,key).unwrap();
            loop {
                let OrdinaryInitialStackCleanupStep::Transaction {action,request}=
                    control.ordinary_initial_stack_cleanup_step(active,key).unwrap() else{break};
                let mode=match action {A::Prepare=>Mode::Prepared,A::Abort=>Mode::Aborted,
                    A::Acknowledge=>Mode::Acknowledged,_=>panic!()};
                let (receipt,_)=exchange_ordinary_stack_cleanup(action,request,mode);
                assert!(control.commit_ordinary_initial_stack_cleanup_step(active,key,receipt.unwrap()).is_ok());
            }
            control.finish_ordinary_initial_stack_abort(&mut world.authority,&mut world.fault,
                &mut world.resident,active,key).unwrap();
            let restored=probe_ordinary_namespace_interleaving(&mut control,&mut world.authority,
                &mut world.fault,&mut world.resident,active,&mut objects,kind,false);
            assert_eq!(Some(restored),canonical);
        }
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_initial_stack_pending_preserves_exact_closed_source_and_prepared_anonymous_replay() {
    use crate::memory_control::{seed_ordinary_namespace_replay_prefix,replay_ordinary_namespace_prefix};
    use crate::memory_control::initial_stack::OrdinaryInitialStackCleanupStep;
    use crate::boot_resident_gateway::workspace_memory_tests::{exchange_ordinary_stack_cleanup,Mode};
    use shared::workspace_memory_gateway::WorkspaceMemoryAction as A;
    let world=World::new_with_layout(2,2,2,2,|layout,context| {
        for record in layout.mappings.iter_mut().flatten() {
            record.charge_owner=ChargeOwner {subject:context.subject,
                workspace:context.workspace.workspace,package_instance:context.package_instance};
        }
        layout.seal.mapping_set_digest=testutil::layout_mapping_digest(&layout.mappings);
    });
    let (mut world,mut control,active,child)=fixture_from_world(std::boxed::Box::new(world), 1);
    let mut objects=crate::objects::ObjectAuthority::<2,480>::new();
    let prefix=seed_ordinary_namespace_replay_prefix(&mut control,&mut world.authority,
        &mut world.fault,&mut world.resident,active,&mut objects);
    assert!(!control.has_pending_ordinary_initial_stack());
    replay_ordinary_namespace_prefix(&mut control,&mut world.authority,&mut world.fault,
        &mut world.resident,active,&mut objects,&prefix);
    let assembler=world.owner();
    let key=retained_validate(&world,&mut control,active,child,501);
    retained_begin(&mut world,&mut control,active,child,501,key);
    let (spec,pager)=ordinary_stack_inputs(&world,&mut control,active,key);
    let workspace=shared::device_gateway::WorkspaceResourceIdentity::new(23,29).unwrap();
    control.prepare_retained_ordinary_stack(&mut world.authority,&mut world.fault,&mut world.resident,
        active,key,assembler,child,LaunchOperationId::new(501).unwrap(),Deadline::new(50,3),workspace,spec,pager).unwrap();
    assert!(control.has_pending_ordinary_initial_stack());
    assert_eq!(control.prepare_ordinary_initial_namespace(active,workspace,1,1,1).err(),Some(KernelStatus::WouldBlock));
    replay_ordinary_namespace_prefix(&mut control,&mut world.authority,&mut world.fault,
        &mut world.resident,active,&mut objects,&prefix);
    assert!(control.has_pending_ordinary_initial_stack());
    control.begin_ordinary_initial_stack_abort(&world.authority,&world.fault,&world.resident,active,key).unwrap();
    loop {
        let OrdinaryInitialStackCleanupStep::Transaction {action,request}=
            control.ordinary_initial_stack_cleanup_step(active,key).unwrap() else{break};
        let mode=match action {A::Prepare=>Mode::Prepared,A::Abort=>Mode::Aborted,
            A::Acknowledge=>Mode::Acknowledged,_=>panic!()};
        let (receipt,_)=exchange_ordinary_stack_cleanup(action,request,mode);
        assert!(control.commit_ordinary_initial_stack_cleanup_step(active,key,receipt.unwrap()).is_ok());
    }
    control.finish_ordinary_initial_stack_abort(&mut world.authority,&mut world.fault,
        &mut world.resident,active,key).unwrap();
    replay_ordinary_namespace_prefix(&mut control,&mut world.authority,&mut world.fault,
        &mut world.resident,active,&mut objects,&prefix);
    assert!(!control.has_pending_ordinary_initial_stack());
}
#[cfg(feature = "c4-memory-import")]
fn ordinary_stack_cancel_with_device_peer_case(hidden_alias: bool) {
    use crate::boot_resident_gateway::workspace_memory_tests::{
        exchange_ordinary_stack_cleanup, exchange_ordinary_stack_materialization,
        exchange_ordinary_stack_release, Mode,
    };
    use shared::workspace_memory_gateway::{
        WorkspaceMemoryAction, WorkspaceResidentPage, WORKSPACE_MEMORY_RESIDENT_BASE,
    };

    let (mut world, mut control, active, child) = fixture();
    let assembler = world.owner();
    let key = retained_validate(&world, &mut control, active, child, 501);
    retained_begin(&mut world, &mut control, active, child, 501, key);
    let (spec, pager) = ordinary_stack_inputs(&world, &mut control, active, key);
    let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
    control.prepare_retained_ordinary_stack(
        &mut world.authority, &mut world.fault, &mut world.resident, active, key,
        assembler, child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3),
        workspace, spec, pager,
    ).unwrap();
    let page = ordinary_stack_commit_hs_steps(&mut control, active, key);
    let page_id = page.page();
    let (receipt, calls) = exchange_ordinary_stack_materialization(
        page, Mode::Materialized(WorkspaceResidentPage {
            guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE, lease_epoch: 19,
        }),
    );
    assert_eq!(calls, 1);
    assert!(control.finish_retained_ordinary_stack_page(
        &mut world.authority, &world.fault, &mut world.resident, active, key,
        assembler, child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3),
        receipt.unwrap(),
    ).is_ok());
    let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
    let space = lease.address_space();
    let AddressSpaceSlot::Building { root: target_root, .. } =
        world.authority.address_spaces[space.slot as usize] else { panic!("Building target") };
    let peer_space = active.start().address_space;
    let AddressSpaceSlot::Live { root: peer_root, .. } =
        world.authority.address_spaces[peer_space.slot as usize] else { panic!("Live peer") };
    assert_ne!(space, peer_space);

    // This finite VM fixture tests mixed-owner traversal, not Device grant authorization.
    // Keep an actual typed Device leaf in the same Live root used by the alias negative case.
    let device_va = 0x7000_0000;
    let alias_va = device_va + vm::PAGE_SIZE;
    let device_owner = vm::DevicePteOwner::new(0, 1, 0xD001).unwrap();
    let device = world.authority.vm.resolve_device_page(device_owner, 0x9000_0000).unwrap();
    let device_map = world.authority.vm.prepare_map_device_4k(
        peer_root, device_va, device_owner, true,
    ).unwrap();
    world.authority.vm.commit_prepared_device_map(device_map, device);
    let device_perms = vm::PagePerms { read: true, write: true, execute: false };
    assert_eq!(world.authority.vm.query_device_owner(peer_root, device_va), Ok(Some(device_owner)));
    assert_eq!(world.authority.vm.query_perms(peer_root, device_va), Ok(Some(device_perms)));
    assert_eq!(world.authority.vm.for_each_4k_leaf_resident(peer_root, &mut |_, _, _| Ok(())),
        Err(vm::VmError::LeafOwnerMismatch), "the original strict traversal stays strict");

    if hidden_alias {
        // Publish only the VM alias: deliberately omit its ResidentAttachment. A mixed-root
        // scan must still inspect this Resident leaf, even though the Device leaf comes first.
        world.authority.vm.map_resident_4k(peer_root, alias_va,
            vm::ResolvedResidentPage::new(page_id, WORKSPACE_MEMORY_RESIDENT_BASE).unwrap(),
            device_perms).unwrap();
        let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
        let cancel_key = world.authority.ordinary_creator_cancel_key(lease).unwrap();
        let owner = world.authority.ordinary_initial_view_owner(lease, key).unwrap();
        let custody = world.fault.ordinary_creator_views_custody(owner).unwrap();
        let fault_before = world.fault.preflight_initial_views_rollback(space, &custody, None).unwrap();
        let resident_before = world.resident.preflight_d130_reservation(cancel_key).unwrap();
        let observed_before = control.query_retained_ordinary_creator(&world.authority, active, key).unwrap();
        let free_before = world.authority.address_space_free_pool_pages();
        assert_eq!(control.cancel_retained_building_ordinary_creator(
            &mut world.authority, active, key, &mut world.fault, &mut world.resident,
        ), Err(KernelStatus::OperationDenied));
        assert_eq!(control.query_retained_ordinary_creator(&world.authority, active, key), Ok(observed_before));
        assert_eq!(world.authority.address_space_free_pool_pages(), free_before);
        assert!(matches!(world.authority.address_space_mutations[space.slot as usize], AddressSpaceMutationSlot::Idle));
        assert!(matches!(world.authority.address_space_mutations[peer_space.slot as usize], AddressSpaceMutationSlot::Idle));
        assert_eq!(world.fault.preflight_initial_views_rollback(space, &custody, None), Ok(fault_before));
        assert_eq!(world.resident.preflight_d130_reservation(cancel_key), Ok(resident_before));
        assert_eq!(world.authority.vm.query_resident(target_root, spec.base), Ok(Some(page_id)));
        assert_eq!(world.authority.vm.query_resident(peer_root, alias_va), Ok(Some(page_id)));
        assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Err(KernelStatus::WouldBlock));
        assert_eq!(world.authority.vm.unmap_4k(peer_root, alias_va), Ok(page_id));
    }

    // Enter through the original retained Control cancellation, including its actual prepare
    // and commit. No hand-built D130 token may bypass the mixed-root reverse closure.
    assert_eq!(control.cancel_retained_building_ordinary_creator(
        &mut world.authority, active, key, &mut world.fault, &mut world.resident,
    ), Err(KernelStatus::WouldBlock));
    let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
    assert!(matches!(world.authority.ordinary_creator_progress(lease),
        Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: 1 })));
    assert_eq!(world.authority.vm.query_perms(target_root, spec.base), Ok(None));
    assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Err(KernelStatus::WouldBlock));
    let release = control.ordinary_initial_stack_release(&world.authority, &world.resident, active, key).unwrap();
    let (released, calls) = exchange_ordinary_stack_release(release, Mode::Released);
    assert_eq!(calls, 2);
    let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
    assert!(world.authority.commit_ordinary_initial_stack_release(lease, &mut world.resident, released.unwrap()).is_ok());
    let closed = control.cancel_retained_building_ordinary_creator(
        &mut world.authority, active, key, &mut world.fault, &mut world.resident,
    ).unwrap();
    assert!(matches!(closed.phase,
        RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))));
    assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Err(KernelStatus::WouldBlock));
    let (preserve, virtual_request) = control.ordinary_initial_stack_ack_requests(
        &world.authority, active, key,
    ).unwrap().unwrap();
    let (first, calls) = exchange_ordinary_stack_cleanup(WorkspaceMemoryAction::Acknowledge, preserve, Mode::Acknowledged);
    assert_eq!(calls, 1);
    let (second, calls) = exchange_ordinary_stack_cleanup(WorkspaceMemoryAction::Acknowledge, virtual_request, Mode::Acknowledged);
    assert_eq!(calls, 1);
    assert!(control.commit_ordinary_initial_stack_ack(active, key, first.unwrap(), second.unwrap()).is_ok());
    assert_eq!(control.ordinary_initial_stack_ack_requests(&world.authority, active, key).unwrap(), None);
    assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Ok(()));
    assert_eq!(world.authority.vm.query_device_owner(peer_root, device_va), Ok(Some(device_owner)));
    assert_eq!(world.authority.vm.query_perms(peer_root, device_va), Ok(Some(device_perms)));
    assert_eq!(world.authority.vm.for_each_4k_leaf_resident(peer_root, &mut |_, _, _| Ok(())),
        Err(vm::VmError::LeafOwnerMismatch));
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_initial_stack_control_cancel_preserves_other_live_device_leaf() {
    ordinary_stack_cancel_with_device_peer_case(false);
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_initial_stack_control_cancel_rejects_hidden_alias_in_device_peer() {
    ordinary_stack_cancel_with_device_peer_case(true);
}

#[cfg(feature = "c4-memory-import")]
fn ordinary_output_creation_fixture(
    active: ActiveMemoryControlFact,
    owner: OrdinaryInitialViewOwner,
    first_operation: u64,
    bytes: &[u8],
) -> crate::objects::OrdinaryOutputCreation {
    use shared::workspace_memory_gateway::{
        MappingIdentity, MemoryMethod, MemoryObjectIdentity, MemoryOperationRequest, PageRange,
    };
    // Only the owner comes from the live original creator. These finite HS identities are
    // fixture inputs, not evidence of production namespace admission or a mapped output.
    let request = MemoryOperationRequest {
        operation_id: first_operation,
        machine_policy_epoch: 11,
        boot_generation: active.generation().raw(),
        logical_workspace_id: active.start().context.workspace.workspace.raw(),
        logical_workspace_generation: active.start().context.workspace.generation,
        workspace: shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap(),
        object: MemoryObjectIdentity { slot: first_operation as u32, generation: 1 },
        mapping: MappingIdentity { id: first_operation, epoch: 1 },
        range: PageRange { base_page: 0, page_count: bytes.len() as u64 / 4096 },
        method: MemoryMethod::VirtualReserve { guard_low_pages: 0, guard_high_pages: 0 },
    };
    let mut hash = blake3::Hasher::new();
    hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
    hash.update(&(bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
    crate::objects::OrdinaryOutputCreation {
        owner,
        virtual_reservation: request,
        residency: MemoryOperationRequest {
            operation_id: first_operation + 1,
            method: MemoryMethod::CacheResident { execute: false },
            ..request
        },
        byte_length: bytes.len() as u64,
        object_hash: *hash.finalize().as_bytes(),
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_output_unknown_write_and_seal_replay_original_bytes_without_source_publication() {
    use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::{NotSent, Uncertain};
    use crate::objects::{ObjectAuthority, SealedCacheAction as Action};
    use shared::workspace_memory_gateway::{MemoryOperationState, WorkspaceMemoryAction as Hs};
    let (mut world, control, active, child) = fixture();
    let lease = begin(&mut world, &control, active, child, 501);
    let owner = world.authority.ordinary_initial_view_owner(&lease, 1).unwrap();
    let body = [0x7a; 8192];
    let creation = ordinary_output_creation_fixture(active, owner, 1000, &body);
    let mut objects = ObjectAuthority::<2, 480>::new();
    let table_before = world.authority.handles(active.start().process).unwrap().snapshot_id();
    assert_eq!(world.authority.handles(active.start().process).unwrap().source_reservation_count(), 0);
    let id = objects.begin_ordinary_output(creation).unwrap();
    assert_eq!(objects.begin_ordinary_output(creation), Ok(id));
    let (mut gateway, physical) = crate::objects::source_death_fixture_gateway(
        active.generation(), creation.residency.workspace,
    );
    objects.drive_ordinary_output(id, owner, Action::Provision, &mut world.resident, &mut gateway).unwrap();
    physical.borrow_mut().fail = Some((Hs::Write, creation.residency.operation_id));
    assert!(matches!(objects.drive_ordinary_output(id, owner,
        Action::Write { page_index: 0, bytes: &body[..4096] }, &mut world.resident, &mut gateway), Err(Uncertain)));
    let calls = physical.borrow().calls.len();
    assert!(matches!(objects.drive_ordinary_output(id, owner,
        Action::Write { page_index: 0, bytes: &[0x7b; 4096] }, &mut world.resident, &mut gateway),
        Err(NotSent(KernelStatus::OperationDenied))));
    assert_eq!(physical.borrow().calls.len(), calls);
    objects.drive_ordinary_output(id, owner, Action::Write { page_index: 0, bytes: &body[..4096] },
        &mut world.resident, &mut gateway).unwrap();
    let calls = physical.borrow().calls.len();
    assert!(matches!(objects.drive_ordinary_output(id, owner, Action::Seal,
        &mut world.resident, &mut gateway), Err(NotSent(KernelStatus::InvalidDescriptor))));
    assert_eq!(physical.borrow().calls.len(), calls, "incomplete hash cannot reach HS Seal");
    objects.drive_ordinary_output(id, owner, Action::Write { page_index: 1, bytes: &body[4096..] },
        &mut world.resident, &mut gateway).unwrap();
    physical.borrow_mut().fail = Some((Hs::Seal, creation.residency.operation_id));
    assert!(matches!(objects.drive_ordinary_output(id, owner, Action::Seal,
        &mut world.resident, &mut gateway), Err(Uncertain)));
    assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
    assert_eq!(objects.retire_ordinary_output(id, owner), Err(KernelStatus::WrongState));
    // Unit return is the cap-free output result: no OwnedSourceReference is adopted.
    let _: () = objects.drive_ordinary_output(id, owner, Action::Seal,
        &mut world.resident, &mut gateway).unwrap();
    for page in 0..2 {
        assert_eq!(world.resident.cache_backing(creation.residency, page).unwrap().2, MemoryOperationState::Sealed);
    }
    let calls = physical.borrow().calls.len();
    assert!(matches!(objects.drive_ordinary_output(id, owner, Action::Seal,
        &mut world.resident, &mut gateway), Err(NotSent(KernelStatus::AlreadyCompleted))));
    assert_eq!(physical.borrow().calls.len(), calls);
    assert_eq!(world.authority.handles(active.start().process).unwrap().snapshot_id(), table_before);
    assert_eq!(world.authority.handles(active.start().process).unwrap().source_reservation_count(), 0);
    assert_eq!(objects.next_source_closure(), None);
    assert!(!objects.source_generation_complete(active.generation().raw()));
    objects.close_ordinary_output(id, owner).unwrap();
    objects.drive_ordinary_output(id, owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
    objects.retire_ordinary_output(id, owner).unwrap();
    assert!(objects.source_generation_complete(active.generation().raw()));
    assert_eq!(world.authority.validate_ordinary_creator_custody(&lease), Ok(()));
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_output_one_effect_rechecks_and_replays_original_prepare_commit_and_materialize() {
    use core::cell::Cell;
    use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::{NotSent, Uncertain};
    use crate::objects::{ObjectAuthority, SealedCacheAction as Action};
    use shared::workspace_memory_gateway::WorkspaceMemoryAction as Hs;

    let (mut world, control, active, child) = fixture();
    let lease = begin(&mut world, &control, active, child, 501);
    let owner = world.authority.ordinary_initial_view_owner(&lease, 1).unwrap();
    let body = [0x6d; 4096];
    let creation = ordinary_output_creation_fixture(active, owner, 1000, &body);
    let mut objects = ObjectAuthority::<2, 480>::new();
    let id = objects.begin_ordinary_output(creation).unwrap();
    let (mut gateway, physical) = crate::objects::source_death_fixture_gateway(
        active.generation(), creation.residency.workspace,
    );

    // The first step reserves the complete local cache arena before any HS effect.
    let checks = Cell::new(0usize);
    let fail_at = Cell::new(None::<usize>);
    let mut recheck = || {
        let next = checks.get() + 1;
        checks.set(next);
        if fail_at.get() == Some(next) {
            Err(KernelStatus::StalePermit)
        } else {
            Ok(())
        }
    };
    assert_eq!(objects.provision_ordinary_output_one_with(
        id, owner, &mut world.resident, &mut gateway, &mut recheck,
    ), Ok(false));
    assert!(physical.borrow().calls.is_empty());
    assert_eq!(checks.get(), 0);

    // A pre-effect gate refusal is NotSent; the original Prepare can still be retried.
    fail_at.set(Some(1));
    let before = physical.borrow().calls.len();
    assert_eq!(objects.provision_ordinary_output_one_with(
        id, owner, &mut world.resident, &mut gateway, &mut recheck,
    ), Err(NotSent(KernelStatus::StalePermit)));
    assert_eq!(physical.borrow().calls.len(), before);
    assert_eq!(checks.get(), 1);

    // An unknown first Prepare also replays the exact request and retains its intent.
    fail_at.set(None);
    checks.set(0);
    physical.borrow_mut().fail = Some((Hs::Prepare, 1000));
    let before = physical.borrow().calls.len();
    assert_eq!(objects.provision_ordinary_output_one_with(
        id, owner, &mut world.resident, &mut gateway, &mut recheck,
    ), Err(Uncertain));
    assert_eq!(physical.borrow().calls.len(), before + 1);
    assert_eq!(checks.get(), 2);
    assert_eq!(physical.borrow().calls[before], (Hs::Prepare, 1000));

    // Fail the post-effect recheck after Virtual Prepare. Keep the exact Prepare intent;
    // retry that same request before allowing the next call to perform Commit.
    checks.set(0);
    fail_at.set(Some(2));
    let before = physical.borrow().calls.len();
    assert_eq!(objects.provision_ordinary_output_one_with(
        id, owner, &mut world.resident, &mut gateway, &mut recheck,
    ), Err(Uncertain));
    assert_eq!(physical.borrow().calls.len(), before + 1);
    assert_eq!(physical.borrow().calls[before], (Hs::Prepare, 1000));
    assert_eq!(checks.get(), 2);
    checks.set(0);
    fail_at.set(None);
    let before = physical.borrow().calls.len();
    assert_eq!(objects.provision_ordinary_output_one_with(
        id, owner, &mut world.resident, &mut gateway, &mut recheck,
    ), Ok(false));
    assert_eq!(physical.borrow().calls.len(), before + 1);
    assert_eq!(physical.borrow().calls[before], (Hs::Prepare, 1000));
    assert_eq!(checks.get(), 2);

    // Virtual Commit follows the same rule: a lost post-effect gate keeps Commit pending
    // and a retry sends the same Commit rather than advancing local custody prematurely.
    checks.set(0);
    fail_at.set(Some(2));
    let before = physical.borrow().calls.len();
    assert_eq!(objects.provision_ordinary_output_one_with(
        id, owner, &mut world.resident, &mut gateway, &mut recheck,
    ), Err(Uncertain));
    assert_eq!(physical.borrow().calls.len(), before + 1);
    assert_eq!(physical.borrow().calls[before], (Hs::Commit, 1000));
    assert_eq!(checks.get(), 2);
    checks.set(0);
    fail_at.set(None);
    let before = physical.borrow().calls.len();
    assert_eq!(objects.provision_ordinary_output_one_with(
        id, owner, &mut world.resident, &mut gateway, &mut recheck,
    ), Ok(false));
    assert_eq!(physical.borrow().calls.len(), before + 1);
    assert_eq!(physical.borrow().calls[before], (Hs::Commit, 1000));
    assert_eq!(checks.get(), 2);

    // The next two calls are each one cache HS operation in the original order.
    for expected in [(Hs::Prepare, 1001), (Hs::Commit, 1001)] {
        checks.set(0);
        let before = physical.borrow().calls.len();
        assert_eq!(objects.provision_ordinary_output_one_with(
            id, owner, &mut world.resident, &mut gateway, &mut recheck,
        ), Ok(false));
        assert_eq!(physical.borrow().calls.len(), before + 1);
        assert_eq!(physical.borrow().calls[before], expected);
        assert_eq!(checks.get(), 2);
    }

    // A failed post-effect check after Materialize drops only the receipt; the original
    // reserved RP page and exact page request remain available for replay and binding.
    checks.set(0);
    fail_at.set(Some(2));
    let before = physical.borrow().calls.len();
    assert_eq!(objects.provision_ordinary_output_one_with(
        id, owner, &mut world.resident, &mut gateway, &mut recheck,
    ), Err(Uncertain));
    assert_eq!(physical.borrow().calls.len(), before + 1);
    assert_eq!(physical.borrow().calls[before], (Hs::Materialize, 1001));
    assert_eq!(checks.get(), 2);
    checks.set(0);
    fail_at.set(None);
    let before = physical.borrow().calls.len();
    assert_eq!(objects.provision_ordinary_output_one_with(
        id, owner, &mut world.resident, &mut gateway, &mut recheck,
    ), Ok(false));
    assert_eq!(physical.borrow().calls.len(), before + 1);
    assert_eq!(physical.borrow().calls[before], (Hs::Materialize, 1001));
    assert_eq!(checks.get(), 2);

    checks.set(0);
    assert_eq!(objects.provision_ordinary_output_one_with(
        id, owner, &mut world.resident, &mut gateway, &mut recheck,
    ), Ok(true));
    assert_eq!(physical.borrow().calls.len(), 9);
    objects.close_ordinary_output(id, owner).unwrap();
    objects.drive_ordinary_output(id, owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
    objects.retire_ordinary_output(id, owner).unwrap();
    assert_eq!(world.authority.validate_ordinary_creator_custody(&lease), Ok(()));
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_output_close_retains_unknown_release_and_both_acks_before_slot_generation_reuse() {
    use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::{NotSent, Uncertain};
    use crate::objects::{ObjectAuthority, SealedCacheAction as Action};
    use shared::workspace_memory_gateway::WorkspaceMemoryAction as Hs;
    for failure in [(Hs::Release, 1001), (Hs::Acknowledge, 1001), (Hs::Acknowledge, 1000)] {
        let (mut world, control, active, child) = fixture();
        let lease = begin(&mut world, &control, active, child, 501);
        let other_lease = begin(&mut world, &control, active, child, 502);
        let owner = world.authority.ordinary_initial_view_owner(&lease, 1).unwrap();
        let other_key = world.authority.ordinary_initial_view_owner(&lease, 2).unwrap();
        let other_as = world.authority.ordinary_initial_view_owner(&other_lease, 1).unwrap();
        let body = [0x52; 4096];
        let creation = ordinary_output_creation_fixture(active, owner, 1000, &body);
        let mut objects = ObjectAuthority::<2, 480>::new();
        let id = objects.begin_ordinary_output(creation).unwrap();
        let (mut gateway, physical) = crate::objects::source_death_fixture_gateway(
            active.generation(), creation.residency.workspace,
        );
        for wrong in [other_key, other_as] {
            assert_eq!(objects.close_ordinary_output(id, wrong), Err(KernelStatus::StalePermit));
            assert_eq!(objects.retire_ordinary_output(id, wrong), Err(KernelStatus::StalePermit));
            assert!(matches!(objects.drive_ordinary_output(id, wrong, Action::Provision,
                &mut world.resident, &mut gateway), Err(NotSent(KernelStatus::StalePermit))));
            assert!(physical.borrow().calls.is_empty());
            assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
        }
        objects.drive_ordinary_output(id, owner, Action::Provision, &mut world.resident, &mut gateway).unwrap();
        objects.drive_ordinary_output(id, owner, Action::Write { page_index: 0, bytes: &body },
            &mut world.resident, &mut gateway).unwrap();
        objects.drive_ordinary_output(id, owner, Action::Seal, &mut world.resident, &mut gateway).unwrap();
        objects.close_ordinary_output(id, owner).unwrap();
        physical.borrow_mut().fail = Some(failure);
        assert!(matches!(objects.drive_ordinary_output(id, owner, Action::Close,
            &mut world.resident, &mut gateway), Err(Uncertain)));
        assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
        assert_eq!(objects.retire_ordinary_output(id, owner), Err(KernelStatus::WrongState));
        assert_eq!(objects.begin_ordinary_output(creation), Err(KernelStatus::AlreadyCompleted));
        assert!(!objects.source_generation_complete(active.generation().raw()));
        objects.drive_ordinary_output(id, owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
        assert!(world.resident.reserved_cache_operation(creation.residency).is_err());
        assert!(physical.borrow().calls.contains(&(Hs::Acknowledge, creation.residency.operation_id)));
        assert!(physical.borrow().calls.contains(&(Hs::Acknowledge, creation.virtual_reservation.operation_id)));
        assert!(!objects.source_generation_complete(active.generation().raw()), "closed ID remains retained until retirement");
        let calls = physical.borrow().calls.len();
        objects.drive_ordinary_output(id, owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
        assert_eq!(physical.borrow().calls.len(), calls);
        objects.retire_ordinary_output(id, owner).unwrap();
        assert!(objects.source_generation_complete(active.generation().raw()));
        let next_creation = ordinary_output_creation_fixture(active, owner, 1002, &body);
        let next = objects.begin_ordinary_output(next_creation).unwrap();
        assert_eq!(next.slot, id.slot);
        assert_eq!(next.generation, id.generation + 1);
        assert_eq!(objects.ordinary_output_creation(id), Err(KernelStatus::StaleHandle));
        assert_eq!(objects.close_ordinary_output(id, owner), Err(KernelStatus::StaleHandle));
        assert_eq!(objects.retire_ordinary_output(id, owner), Err(KernelStatus::StaleHandle));
        assert!(matches!(objects.drive_ordinary_output(id, owner, Action::Close,
            &mut world.resident, &mut gateway), Err(NotSent(KernelStatus::StaleHandle))));
        assert_eq!(objects.ordinary_output_creation(next), Ok(next_creation));
        objects.close_ordinary_output(next, owner).unwrap();
        objects.drive_ordinary_output(next, owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
        objects.retire_ordinary_output(next, owner).unwrap();
        assert_eq!(world.authority.validate_ordinary_creator_custody(&lease), Ok(()));
        assert_eq!(world.authority.validate_ordinary_creator_custody(&other_lease), Ok(()));
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_output_slot_cannot_become_source_or_enter_source_keeper_and_mm_death_coverage() {
    use crate::capability::ObjectAccess;
    use crate::objects::{ObjectAuthority, PackageKeeper, SealedCacheAction as Action, SourceId};
    use shared::workspace_memory_gateway::MemoryOperationState;
    let (mut world, control, active, child) = fixture();
    let lease = begin(&mut world, &control, active, child, 501);
    let owner = world.authority.ordinary_initial_view_owner(&lease, 1).unwrap();
    let body = [0x36; 4096];
    let creation = ordinary_output_creation_fixture(active, owner, 1000, &body);
    let mut objects = ObjectAuthority::<2, 480>::new();
    let id = objects.begin_ordinary_output(creation).unwrap();
    let (mut gateway, physical) = crate::objects::source_death_fixture_gateway(
        active.generation(), creation.residency.workspace,
    );
    objects.drive_ordinary_output(id, owner, Action::Provision, &mut world.resident, &mut gateway).unwrap();
    objects.drive_ordinary_output(id, owner, Action::Write { page_index: 0, bytes: &body },
        &mut world.resident, &mut gateway).unwrap();
    objects.drive_ordinary_output(id, owner, Action::Seal, &mut world.resident, &mut gateway).unwrap();
    let forged = SourceId { slot: id.slot, generation: id.generation };
    let calls = physical.borrow().calls.len();
    let table = world.authority.handles(active.start().process).unwrap();
    let table_before = table.snapshot_id();
    assert_eq!(objects.source_creation(forged), Err(KernelStatus::StaleHandle));
    assert_eq!(objects.source_observation(forged), Err(KernelStatus::StaleHandle));
    assert_eq!(objects.current_revocation(forged.object()), Err(KernelStatus::StaleHandle));
    assert_eq!(objects.retain(forged.object()), Err(KernelStatus::StaleHandle));
    assert_eq!(objects.preflight_generic_ipc_transfer(forged.object()), Err(KernelStatus::StaleHandle));
    assert_eq!(objects.retire_source(forged), Err(KernelStatus::StaleHandle));
    assert_eq!(objects.next_source_closure(), None);
    assert!(objects.prepare_source_mm_death(active, table,
        |_| panic!("output must not be projected as a Source reservation")).unwrap().is_none());
    for start in &world.roots {
        assert!(!objects.close_source_keeper(PackageKeeper {
            process: start.process, lifecycle_epoch: start.lifecycle_epoch,
        }));
    }
    assert_eq!(table.snapshot_id(), table_before);
    assert_eq!(table.source_reservation_count(), 0);
    assert_eq!(physical.borrow().calls.len(), calls);
    assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
    assert_eq!(world.resident.cache_backing(creation.residency, 0).unwrap().2, MemoryOperationState::Sealed);
    assert!(!objects.source_generation_complete(active.generation().raw()));
    objects.close_ordinary_output(id, owner).unwrap();
    assert_eq!(objects.next_source_closure(), None, "Source closer cannot select a Closing output");
    assert!(objects.prepare_source_mm_death(active, table,
        |_| panic!("Closing output is not a Source D90 reservation")).unwrap().is_none());
    objects.drive_ordinary_output(id, owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
    objects.retire_ordinary_output(id, owner).unwrap();
    assert!(objects.source_generation_complete(active.generation().raw()));
    assert_eq!(world.authority.validate_ordinary_creator_custody(&lease), Ok(()));
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn ordinary_output_and_real_source_reject_bidirectional_shared_namespace_collisions_atomically() {
    use crate::capability::SourceProducerKey;
    use crate::objects::{ObjectAuthority, OrdinaryOutputCreation, PackageKeeper,
        SealedCacheAction as Action, SourceCreation};

    fn source_creation(
        active: ActiveMemoryControlFact, keeper: PackageKeeper, output: OrdinaryOutputCreation,
    ) -> SourceCreation {
        // Fixed Package metadata is only a Source birth fixture; it claims no actual
        // Package admission. The original producer, table reservation and owner are real.
        SourceCreation {
            producer: SourceProducerKey {
                boot_generation: active.generation().raw(), control: active.object(),
                control_epoch: active.control_epoch(), process: active.start().process,
                lifecycle_epoch: active.start().lifecycle_epoch.raw(),
                operation_id: output.residency.operation_id,
            },
            keeper,
            content: shared::sealed_object::ContentBinding {
                store_id: [1; 32],
                publication: shared::package_catalog_service::NodePublication {
                    revision: [2; 32], winner_record_id: [3; 32], ref_sequence: 4,
                },
                trust_epoch: 5, object_index: 0,
                kind: shared::package_manifest::ObjectKind::Content,
                object_hash: output.object_hash, byte_length: output.byte_length,
                maximum_permissions: shared::sealed_object::PERMISSION_READ,
            },
            virtual_reservation: output.virtual_reservation,
            residency: output.residency,
        }
    }

    for source_first in [true, false] {
        let (mut world, control, active, child) = fixture();
        let lease = begin(&mut world, &control, active, child, 501);
        let owner = world.authority.ordinary_initial_view_owner(&lease, 1).unwrap();
        let keeper_start = *world.roots.last().unwrap();
        let keeper = PackageKeeper {
            process: keeper_start.process, lifecycle_epoch: keeper_start.lifecycle_epoch,
        };
        let body = [0x4b; 4096];
        let held = ordinary_output_creation_fixture(active, owner, 1000, &body);
        let held_creation = source_creation(active, keeper, held);
        held_creation.validate().unwrap();
        let mut objects = ObjectAuthority::<2, 480>::new();
        let table = world.authority.live_handles(active.start().process).unwrap();
        assert_eq!(table.source_reservation_count(), 0);
        let (held_source, held_output) = if source_first {
            let token = table.reserve_source_handle(held_creation.producer).unwrap();
            let id = objects.begin_source(held_creation, token)
                .map_err(|(status, _)| status).unwrap();
            (Some(id), None)
        } else {
            (None, Some(objects.begin_ordinary_output(held).unwrap()))
        };
        let (mut gateway, physical) = crate::objects::source_death_fixture_gateway(
            active.generation(), held.residency.workspace,
        );
        for collision in 0..6 {
            let mut proposed = ordinary_output_creation_fixture(active, owner, 2000, &body);
            match collision {
                0 => proposed.virtual_reservation.operation_id = held.virtual_reservation.operation_id,
                1 => {
                    proposed.virtual_reservation.operation_id = 999;
                    proposed.residency.operation_id = held.residency.operation_id;
                }
                2 => proposed.virtual_reservation.operation_id = held.residency.operation_id,
                3 => {
                    proposed.virtual_reservation.operation_id = 999;
                    proposed.residency.operation_id = held.virtual_reservation.operation_id;
                }
                4 => {
                    proposed.virtual_reservation.object = held.residency.object;
                    proposed.residency.object = held.residency.object;
                }
                5 => {
                    // The mapping namespace is its id, even when the proposed epoch differs.
                    proposed.virtual_reservation.mapping.id = held.residency.mapping.id;
                    proposed.residency.mapping.id = held.residency.mapping.id;
                    proposed.virtual_reservation.mapping.epoch += 1;
                    proposed.residency.mapping.epoch += 1;
                }
                _ => unreachable!(),
            }
            proposed.validate().unwrap();
            let source = source_creation(active, keeper, proposed);
            source.validate().unwrap();
            let snapshot = table.snapshot_id();
            let reservations = table.source_reservation_count();
            let calls = physical.borrow().calls.len();
            if source_first {
                assert_eq!(objects.begin_ordinary_output(proposed), Err(KernelStatus::OperationDenied),
                    "Source first, collision {collision}");
            } else {
                assert_eq!(objects.find_source_creation(source), Err(KernelStatus::OperationDenied),
                    "Output first lookup, collision {collision}");
                // Also exercise the real birth seam after lookup refusal: it must return the
                // caller's exact unspent reservation, which the caller rolls back locally.
                let token = table.reserve_source_handle(source.producer).unwrap();
                let status = match objects.begin_source(source, token) {
                    Err((status, returned)) => {
                        table.cancel_source_handle_reservation(returned);
                        status
                    }
                    Ok(_) => panic!("Output first birth bypassed collision {collision}"),
                };
                assert_eq!(status, KernelStatus::OperationDenied);
            }
            assert_eq!(table.snapshot_id(), snapshot);
            assert_eq!(table.source_reservation_count(), reservations);
            assert_eq!(physical.borrow().calls.len(), calls);
            if let Some(id) = held_source {
                assert_eq!(objects.source_creation(id), Ok(held_creation));
                assert_eq!(objects.find_source_creation(held_creation), Ok(Some(id)));
            }
            if let Some(id) = held_output {
                assert_eq!(objects.ordinary_output_creation(id), Ok(held));
                assert_eq!(objects.begin_ordinary_output(held), Ok(id));
            }
        }
        // A disjoint namespace must admit the other kind into the same two-slot table.
        // This positive control prevents a blanket cross-variant refusal from passing above.
        let companion = ordinary_output_creation_fixture(active, owner, 3000, &body);
        let companion_source = source_creation(active, keeper, companion);
        companion.validate().unwrap();
        companion_source.validate().unwrap();
        let (held_source, held_output, source_expected, output_expected) = if source_first {
            let id = objects.begin_ordinary_output(companion).unwrap();
            (held_source, Some(id), held_creation, companion)
        } else {
            assert_eq!(objects.find_source_creation(companion_source), Ok(None));
            let token = table.reserve_source_handle(companion_source.producer).unwrap();
            let id = objects.begin_source(companion_source, token)
                .map_err(|(status, _)| status).unwrap();
            (Some(id), held_output, companion_source, held)
        };
        let source_id = held_source.unwrap();
        let output_id = held_output.unwrap();
        assert_ne!(source_id.slot, output_id.slot);
        assert_eq!(objects.source_creation(source_id), Ok(source_expected));
        assert_eq!(objects.find_source_creation(source_expected), Ok(Some(source_id)));
        assert_eq!(objects.ordinary_output_creation(output_id), Ok(output_expected));
        assert_eq!(objects.begin_ordinary_output(output_expected), Ok(output_id));
        assert_eq!(table.source_reservation_count(), 1);
        assert_eq!(table.object_handle_count(source_id.object()), 0);
        assert!(!objects.source_generation_complete(active.generation().raw()));
        assert!(physical.borrow().calls.is_empty());

        // Both slots are occupied by different kinds. Fresh, nonconflicting identities
        // must fail for actual shared capacity, not collide or spend a Source reservation.
        let overflow = ordinary_output_creation_fixture(active, owner, 4000, &body);
        let overflow_source = source_creation(active, keeper, overflow);
        overflow.validate().unwrap();
        overflow_source.validate().unwrap();
        assert_eq!(objects.find_source_creation(overflow_source), Ok(None));
        let snapshot = table.snapshot_id();
        let reservations = table.source_reservation_count();
        let calls = physical.borrow().calls.len();
        assert_eq!(objects.begin_ordinary_output(overflow), Err(KernelStatus::ResourceExhausted));
        let token = table.reserve_source_handle(overflow_source.producer).unwrap();
        let status = match objects.begin_source(overflow_source, token) {
            Err((status, returned)) => {
                table.cancel_source_handle_reservation(returned);
                status
            }
            Ok(_) => panic!("Source birth bypassed the full shared table"),
        };
        assert_eq!(status, KernelStatus::ResourceExhausted);
        assert_eq!(table.snapshot_id(), snapshot);
        assert_eq!(table.source_reservation_count(), reservations);
        assert_eq!(physical.borrow().calls.len(), calls);
        assert_eq!(objects.source_creation(source_id), Ok(source_expected));
        assert_eq!(objects.find_source_creation(source_expected), Ok(Some(source_id)));
        assert_eq!(objects.ordinary_output_creation(output_id), Ok(output_expected));
        assert_eq!(objects.begin_ordinary_output(output_expected), Ok(output_id));
        assert!(!objects.source_generation_complete(active.generation().raw()));

        if let Some(id) = held_source {
            objects.cancel_source_build(id).unwrap();
            objects.drive_source_cache(id, Action::Close, &mut world.resident, &mut gateway).unwrap();
            objects.preflight_cancelled_source_reservation(id, table).unwrap();
            let token = objects.cancelled_source_reservation(id).unwrap().unwrap();
            table.cancel_source_handle_reservation(token);
            objects.retire_source(id).unwrap();
        }
        assert!(!objects.source_generation_complete(active.generation().raw()),
            "the coexisting Output remains an original generation blocker");
        if let Some(id) = held_output {
            objects.close_ordinary_output(id, owner).unwrap();
            objects.drive_ordinary_output(id, owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
            objects.retire_ordinary_output(id, owner).unwrap();
        }
        assert!(physical.borrow().calls.is_empty(), "unsent collision owners close without an HS request");
        assert_eq!(table.source_reservation_count(), 0);
        assert!(objects.source_generation_complete(active.generation().raw()));
        assert_eq!(world.authority.validate_ordinary_creator_custody(&lease), Ok(()));
    }
}

#[cfg(feature = "c4-memory-import")]
fn retained_output_page_spec(bytes: &[u8; 4096]) -> crate::memory_control::ordinary_output::OrdinaryOutputSpec {
    let mut hash = blake3::Hasher::new();
    hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
    hash.update(&4096u64.to_le_bytes());
    hash.update(bytes);
    crate::memory_control::ordinary_output::OrdinaryOutputSpec {
        canonical_slot: 0, byte_length: 4096, object_hash: *hash.finalize().as_bytes(), execute: false,
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn retained_ordinary_output_exact_namespace_replay_and_unsent_retirement_gate_original_admission() {
    use crate::memory_control::probe_ordinary_namespace_interleaving;
    use crate::objects::{ObjectAuthority, SealedCacheAction as Action};
    let (mut world, mut control, active, child) = fixture();
    let assembler = world.owner();
    let key = retained_validate(&world, &mut control, active, child, 501);
    retained_begin(&mut world, &mut control, active, child, 501, key);
    let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
    let spec = retained_output_page_spec(&[0x68; 4096]);
    let mut objects = ObjectAuthority::<2, 480>::new();
    let prepare = |control: &mut MemoryControlAuthority, objects: &mut ObjectAuthority<2, 480>,
        world: &World, key, authority, spec| {
        control.prepare_retained_ordinary_output(&world.authority, objects, active, key, assembler,
            authority, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3), workspace, spec)
    };
    let table_before = world.authority.handles(active.start().process).unwrap().snapshot_id();
    let pool = world.authority.address_space_free_pool_pages();
    let id = prepare(&mut control, &mut objects, &world, key, child, spec).unwrap();
    let creation = objects.ordinary_output_creation(id).unwrap();
    let binding = control.retained_ordinary_creator_lease_mut(active, key).unwrap().ordinary_output(0).unwrap();
    let (mut gateway, physical) = crate::objects::source_death_fixture_gateway(active.generation(), workspace);
    assert_eq!(control.next_retained_ordinary_output(&world.authority, &objects, active, key),
        Ok(Some((0, id, creation.owner))));
    for _ in 0..2 {
        assert_eq!(prepare(&mut control, &mut objects, &world, key, child, spec), Ok(id));
    }
    for changed in [
        crate::memory_control::ordinary_output::OrdinaryOutputSpec { byte_length: 8192, ..spec },
        crate::memory_control::ordinary_output::OrdinaryOutputSpec { object_hash: [0x19; 32], ..spec },
        crate::memory_control::ordinary_output::OrdinaryOutputSpec { execute: true, ..spec },
    ] {
        assert_eq!(prepare(&mut control, &mut objects, &world, key, child, changed), Err(KernelStatus::StalePermit));
    }
    assert!(prepare(&mut control, &mut objects, &world, key + 1, child, spec).is_err());
    assert!(prepare(&mut control, &mut objects, &world, key, RawHandle::INVALID, spec).is_err());
    assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
    assert_eq!(control.retained_ordinary_creator_lease_mut(active, key).unwrap().ordinary_output(0), Some(binding));
    for kind in 0..4 {
        probe_ordinary_namespace_interleaving(&mut control, &mut world.authority,
            &mut world.fault, &mut world.resident, active, &mut objects, kind, true);
    }
    assert_eq!(world.authority.handles(active.start().process).unwrap().snapshot_id(), table_before);
    assert_eq!(world.authority.handles(active.start().process).unwrap().source_reservation_count(), 0);
    assert_eq!(world.authority.address_space_free_pool_pages(), pool);
    assert!(physical.borrow().calls.is_empty());
    assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Err(KernelStatus::WouldBlock));
    assert_eq!(control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, id),
        Err(KernelStatus::WrongState));
    objects.close_ordinary_output(id, creation.owner).unwrap();
    objects.drive_ordinary_output(id, creation.owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
    assert!(!objects.source_generation_complete(active.generation().raw()));
    control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, id).unwrap();
    assert_eq!(control.next_retained_ordinary_output(&world.authority, &objects, active, key), Ok(None));
    assert!(objects.source_generation_complete(active.generation().raw()));
    // Replay/refusal never consumed another namespace tuple: the next actual birth is
    // exactly the successor of the original canonical request pair and security scope.
    let next = prepare(&mut control, &mut objects, &world, key, child, spec).unwrap();
    let successor = objects.ordinary_output_creation(next).unwrap();
    assert_eq!(next.slot, id.slot);
    assert_eq!(next.generation, id.generation + 1);
    assert_eq!(successor.virtual_reservation.operation_id, creation.residency.operation_id + 1);
    assert_eq!(successor.residency.operation_id, creation.residency.operation_id + 2);
    assert_eq!(successor.residency.object.slot, creation.residency.object.slot + 1);
    assert_eq!(successor.residency.mapping.id, creation.residency.mapping.id + 1);
    assert_eq!(control.retained_ordinary_creator_lease_mut(active, key).unwrap().ordinary_output(0).unwrap()
        .security_scope.raw(), binding.security_scope.raw() + 1);
    assert_eq!(control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
        &mut world.fault, &mut world.resident), Err(KernelStatus::WouldBlock));
    assert_eq!(prepare(&mut control, &mut objects, &world, key, child, spec), Err(KernelStatus::WrongState));
    let another = crate::memory_control::ordinary_output::OrdinaryOutputSpec { canonical_slot: 1, ..spec };
    assert_eq!(prepare(&mut control, &mut objects, &world, key, child, another), Err(KernelStatus::WrongState));
    objects.close_ordinary_output(next, successor.owner).unwrap();
    objects.drive_ordinary_output(next, successor.owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
    control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, next).unwrap();
    assert_eq!(prepare(&mut control, &mut objects, &world, key, child, spec), Err(KernelStatus::WrongState),
        "retirement cannot reopen the cancelled creator for a new output");
    probe_ordinary_namespace_interleaving(&mut control, &mut world.authority,
        &mut world.fault, &mut world.resident, active, &mut objects, 2, false);
    let terminal = control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
        &mut world.fault, &mut world.resident).unwrap();
    assert!(matches!(terminal.phase, RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))));
    assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Ok(()));
    assert_eq!(world.authority.handles(active.start().process).unwrap().snapshot_id(), table_before);
    assert_eq!(world.authority.handles(active.start().process).unwrap().source_reservation_count(), 0);
    assert!(physical.borrow().calls.is_empty(), "unsent retained outputs close locally");
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn retained_ordinary_output_unknown_prepare_release_and_acks_keep_original_namespace_and_as_owner() {
    use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::Uncertain;
    use crate::memory_control::probe_ordinary_namespace_interleaving;
    use crate::objects::{ObjectAuthority, SealedCacheAction as Action};
    use shared::workspace_memory_gateway::WorkspaceMemoryAction as Hs;
    // Exercise both possibly absent Prepare owners and each physical Close/ACK boundary.
    for (cache_prepare, close_action, cache_close) in [
        (false, Hs::Release, true), (true, Hs::Acknowledge, true), (true, Hs::Acknowledge, false),
    ] {
        let (mut world, mut control, active, child) = fixture();
        let assembler = world.owner();
        let key = retained_validate(&world, &mut control, active, child, 501);
        retained_begin(&mut world, &mut control, active, child, 501, key);
        let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
        let body = [0x69; 4096];
        let spec = retained_output_page_spec(&body);
        let mut objects = ObjectAuthority::<2, 480>::new();
        let prepare = |control: &mut MemoryControlAuthority, objects: &mut ObjectAuthority<2, 480>,
            world: &World, spec| {
            control.prepare_retained_ordinary_output(&world.authority, objects, active, key, assembler,
                child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3), workspace, spec)
        };
        let id = prepare(&mut control, &mut objects, &world, spec).unwrap();
        let creation = objects.ordinary_output_creation(id).unwrap();
        let (mut gateway, physical) = crate::objects::source_death_fixture_gateway(active.generation(), workspace);
        let prepare_operation = if cache_prepare { creation.residency.operation_id }
            else { creation.virtual_reservation.operation_id };
        physical.borrow_mut().fail = Some((Hs::Prepare, prepare_operation));
        assert!(matches!(objects.drive_ordinary_output(id, creation.owner, Action::Provision,
            &mut world.resident, &mut gateway), Err(Uncertain)));
        let table_before = world.authority.handles(active.start().process).unwrap().snapshot_id();
        let calls = physical.borrow().calls.len();
        control.settle_ordinary_output_prepare_barrier(&objects, id).unwrap();
        assert!(objects.ordinary_output_prepare_may_be_absent(id).unwrap());
        assert_eq!(prepare(&mut control, &mut objects, &world, spec), Ok(id));
        let other_spec = crate::memory_control::ordinary_output::OrdinaryOutputSpec { canonical_slot: 1, ..spec };
        assert_eq!(prepare(&mut control, &mut objects, &world, other_spec), Err(KernelStatus::WouldBlock));
        let (stack, pager) = ordinary_stack_inputs(&world, &mut control, active, key);
        assert_eq!(control.prepare_retained_ordinary_stack(&mut world.authority, &mut world.fault,
            &mut world.resident, active, key, assembler, child, LaunchOperationId::new(501).unwrap(),
            Deadline::new(50, 3), workspace, stack, pager), Err(KernelStatus::WouldBlock));
        assert!(!control.has_pending_ordinary_initial_stack());
        for kind in 0..4 {
            probe_ordinary_namespace_interleaving(&mut control, &mut world.authority,
                &mut world.fault, &mut world.resident, active, &mut objects, kind, true);
        }
        assert_eq!(physical.borrow().calls.len(), calls);
        assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
        assert_eq!(control.next_retained_ordinary_output(&world.authority, &objects, active, key),
            Ok(Some((0, id, creation.owner))));
        assert_eq!(control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
            &mut world.fault, &mut world.resident), Err(KernelStatus::WouldBlock));
        assert_eq!(prepare(&mut control, &mut objects, &world, spec), Err(KernelStatus::WrongState));
        assert_eq!(prepare(&mut control, &mut objects, &world, other_spec), Err(KernelStatus::WrongState));
        assert_eq!(control.prepare_retained_ordinary_stack(&mut world.authority, &mut world.fault,
            &mut world.resident, active, key, assembler, child, LaunchOperationId::new(501).unwrap(),
            Deadline::new(50, 3), workspace, stack, pager), Err(KernelStatus::WrongState));
        // Exercise only the raw backend's original-intent recovery here. A new
        // creating admission is denied by the retained cancellation intent above.
        objects.drive_ordinary_output(id, creation.owner, Action::Provision, &mut world.resident, &mut gateway).unwrap();
        assert_eq!(physical.borrow().calls.iter().filter(|call| **call == (Hs::Prepare, prepare_operation)).count(), 2);
        assert!(!objects.ordinary_output_prepare_may_be_absent(id).unwrap());
        // Even known backing cannot clear the namespace until the original settle seam runs.
        assert_eq!(control.prepare_ordinary_initial_namespace(active, workspace, 1, 1, 1).err(), Some(KernelStatus::WouldBlock));
        control.settle_ordinary_output_prepare_barrier(&objects, id).unwrap();
        let successor = control.prepare_ordinary_initial_namespace(active, workspace, 1, 1, 1).unwrap();
        assert_eq!(successor.virtual_reservation().operation_id, creation.residency.operation_id + 1);
        probe_ordinary_namespace_interleaving(&mut control, &mut world.authority,
            &mut world.fault, &mut world.resident, active, &mut objects, 2, false);
        objects.drive_ordinary_output(id, creation.owner, Action::Write { page_index: 0, bytes: &body },
            &mut world.resident, &mut gateway).unwrap();
        objects.drive_ordinary_output(id, creation.owner, Action::Seal, &mut world.resident, &mut gateway).unwrap();
        objects.close_ordinary_output(id, creation.owner).unwrap();
        let close_operation = if cache_close { creation.residency.operation_id }
            else { creation.virtual_reservation.operation_id };
        physical.borrow_mut().fail = Some((close_action, close_operation));
        assert!(matches!(objects.drive_ordinary_output(id, creation.owner, Action::Close,
            &mut world.resident, &mut gateway), Err(Uncertain)));
        assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
        assert_eq!(control.next_retained_ordinary_output(&world.authority, &objects, active, key),
            Ok(Some((0, id, creation.owner))));
        assert_eq!(control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, id),
            Err(KernelStatus::WrongState));
        assert_eq!(control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
            &mut world.fault, &mut world.resident), Err(KernelStatus::WouldBlock));
        let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
        assert_eq!(world.authority.close_ordinary_creator_physical(lease, &world.fault, &mut world.resident),
            Err(KernelStatus::WouldBlock));
        assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Err(KernelStatus::WouldBlock));
        assert!(!objects.source_generation_complete(active.generation().raw()));
        objects.drive_ordinary_output(id, creation.owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
        for operation in [creation.residency.operation_id, creation.virtual_reservation.operation_id] {
            assert!(physical.borrow().calls.contains(&(Hs::Acknowledge, operation)));
        }
        assert!(world.resident.reserved_cache_operation(creation.residency).is_err());
        // Both physical ACKs alone do not retire the original lease's canonical ID.
        assert_eq!(control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
            &mut world.fault, &mut world.resident), Err(KernelStatus::WouldBlock));
        assert!(!objects.source_generation_complete(active.generation().raw()));
        control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, id).unwrap();
        assert_eq!(control.next_retained_ordinary_output(&world.authority, &objects, active, key), Ok(None));
        assert!(objects.source_generation_complete(active.generation().raw()));
        let terminal = control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
            &mut world.fault, &mut world.resident).unwrap();
        assert!(matches!(terminal.phase, RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))));
        assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Ok(()));
        assert_eq!(world.authority.handles(active.start().process).unwrap().snapshot_id(), table_before);
        assert_eq!(world.authority.handles(active.start().process).unwrap().source_reservation_count(), 0);
        assert_eq!(objects.next_source_closure(), None);
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn retained_ordinary_output_preserves_exact_source_no_owner_receipt_through_pending_settle_and_retirement() {
    use crate::memory_control::probe_ordinary_namespace_interleaving;
    use crate::objects::{ObjectAuthority, SealedCacheAction as Action};
    use shared::memory_control_source::{MemoryControlSourceAction, MemoryControlSourceRequest};
    for settle_before_retire in [false, true] {
        let (mut world, mut control, active, child) = fixture();
        let assembler = world.owner();
        let key = retained_validate(&world, &mut control, active, child, 501);
        retained_begin(&mut world, &mut control, active, child, 501, key);
        let mut objects = ObjectAuthority::<2, 480>::new();
        let (source, _) = probe_ordinary_namespace_interleaving(&mut control, &mut world.authority,
            &mut world.fault, &mut world.resident, active, &mut objects, 2, false);
        let cancel = MemoryControlSourceRequest {
            action: MemoryControlSourceAction::Cancel, reply: RawHandle::INVALID,
            virtual_operation: source.virtual_reservation.operation_id,
            residency_operation: source.residency.operation_id, object: source.residency.object,
            mapping_id: source.residency.mapping.id, source_identity: 0, buffer: RawHandle::INVALID,
        };
        assert_eq!(control.source_no_owner_receipt(active, &objects, cancel), Ok(true));
        let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
        let spec = retained_output_page_spec(&[0x6a; 4096]);
        let table_before = world.authority.handles(active.start().process).unwrap().snapshot_id();
        let id = control.prepare_retained_ordinary_output(&world.authority, &mut objects, active, key,
            assembler, child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3), workspace, spec).unwrap();
        let creation = objects.ordinary_output_creation(id).unwrap();
        assert_eq!(creation.virtual_reservation.operation_id, source.residency.operation_id + 1);
        let (mut gateway, physical) = crate::objects::source_death_fixture_gateway(active.generation(), workspace);
        let check_receipt = |control: &MemoryControlAuthority, objects: &ObjectAuthority<2, 480>| {
            assert_eq!(control.source_no_owner_receipt(active, objects, cancel), Ok(true));
            for different in [
                MemoryControlSourceRequest { virtual_operation: cancel.virtual_operation + 2,
                    residency_operation: cancel.residency_operation + 2, ..cancel },
                MemoryControlSourceRequest { object: shared::workspace_memory_gateway::MemoryObjectIdentity {
                    slot: cancel.object.slot + 1, ..cancel.object }, ..cancel },
                MemoryControlSourceRequest { mapping_id: cancel.mapping_id + 1, ..cancel },
            ] {
                assert_eq!(control.source_no_owner_receipt(active, objects, different), Ok(false));
            }
        };
        check_receipt(&control, &objects);
        control.settle_ordinary_output_prepare_barrier(&objects, id).unwrap();
        assert_eq!(control.prepare_ordinary_initial_namespace(active, workspace, 1, 1, 1).err(), Some(KernelStatus::WouldBlock));
        check_receipt(&control, &objects);
        objects.close_ordinary_output(id, creation.owner).unwrap();
        objects.drive_ordinary_output(id, creation.owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
        check_receipt(&control, &objects);
        if settle_before_retire {
            control.settle_ordinary_output_prepare_barrier(&objects, id).unwrap();
            assert!(control.prepare_ordinary_initial_namespace(active, workspace, 1, 1, 1).is_ok());
            check_receipt(&control, &objects);
        }
        control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, id).unwrap();
        check_receipt(&control, &objects);
        assert_eq!(objects.find_source_creation(source), Ok(None));
        assert_eq!(objects.next_source_closure(), None);
        assert_eq!(world.authority.handles(active.start().process).unwrap().snapshot_id(), table_before);
        assert_eq!(world.authority.handles(active.start().process).unwrap().source_reservation_count(), 0);
        assert!(physical.borrow().calls.is_empty());
        assert!(objects.source_generation_complete(active.generation().raw()));
        control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
            &mut world.fault, &mut world.resident).unwrap();
        assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Ok(()));
    }
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn retained_ordinary_output_release_proof_waits_for_known_terminal_and_complete_close_keeps_both_acks() {
    use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::Uncertain;
    use crate::objects::{ObjectAuthority, SealedCacheAction as Action};
    use shared::workspace_memory_gateway::WorkspaceMemoryAction as Hs;
    let (mut world, mut control, active, child) = fixture();
    let assembler = world.owner();
    let key = retained_validate(&world, &mut control, active, child, 501);
    retained_begin(&mut world, &mut control, active, child, 501, key);
    let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
    let body = [0x6b; 4096];
    let mut objects = ObjectAuthority::<2, 480>::new();
    let id = control.prepare_retained_ordinary_output(&world.authority, &mut objects, active, key,
        assembler, child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3), workspace,
        retained_output_page_spec(&body)).unwrap();
    let creation = objects.ordinary_output_creation(id).unwrap();
    let (mut gateway, physical) = crate::objects::source_death_fixture_gateway(active.generation(), workspace);
    objects.drive_ordinary_output(id, creation.owner, Action::Provision, &mut world.resident, &mut gateway).unwrap();
    objects.drive_ordinary_output(id, creation.owner, Action::Write { page_index: 0, bytes: &body },
        &mut world.resident, &mut gateway).unwrap();
    objects.drive_ordinary_output(id, creation.owner, Action::Seal, &mut world.resident, &mut gateway).unwrap();
    let original_pages = world.resident.reserved_cache_operation(creation.residency).unwrap().reservation_digest();
    assert_eq!(objects.released_ordinary_output(id, creation.owner).err(), Some(KernelStatus::WrongState));
    objects.close_ordinary_output(id, creation.owner).unwrap();
    let close_at = physical.borrow().calls.len();
    physical.borrow_mut().fail = Some((Hs::Release, creation.residency.operation_id));
    assert!(matches!(objects.release_ordinary_output_cache(id, creation.owner,
        &mut world.resident, &mut gateway), Err(Uncertain)));
    assert_eq!(objects.released_ordinary_output(id, creation.owner).err(), Some(KernelStatus::WrongState));
    assert_eq!(control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, id),
        Err(KernelStatus::WrongState));
    objects.release_ordinary_output_cache(id, creation.owner, &mut world.resident, &mut gateway).unwrap();
    {
        let released = objects.released_ordinary_output(id, creation.owner).unwrap();
        assert_eq!(released.id(), id);
        assert_eq!(released.creation(), creation);
    }
    objects.release_ordinary_output_cache(id, creation.owner, &mut world.resident, &mut gateway).unwrap();
    assert_eq!(&physical.borrow().calls[close_at..], &[
        (Hs::Release, creation.residency.operation_id), (Hs::Release, creation.residency.operation_id),
    ], "terminal-only replay never ACKs the cache or closes the virtual reservation");
    // This digest binds the original RP slots and generations, including closed tombstones.
    assert_eq!(world.resident.reserved_cache_operation(creation.residency).unwrap().reservation_digest(), original_pages);
    assert_eq!(control.next_retained_ordinary_output(&world.authority, &objects, active, key),
        Ok(Some((0, id, creation.owner))));
    assert_eq!(control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
        &mut world.fault, &mut world.resident), Err(KernelStatus::WouldBlock));
    assert_eq!(control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, id),
        Err(KernelStatus::WrongState));
    physical.borrow_mut().fail = Some((Hs::Acknowledge, creation.residency.operation_id));
    assert!(matches!(objects.drive_ordinary_output(id, creation.owner, Action::Close,
        &mut world.resident, &mut gateway), Err(Uncertain)));
    assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
    assert_eq!(world.resident.reserved_cache_operation(creation.residency).unwrap().reservation_digest(), original_pages);
    assert_eq!(control.next_retained_ordinary_output(&world.authority, &objects, active, key),
        Ok(Some((0, id, creation.owner))));
    assert_eq!(control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, id),
        Err(KernelStatus::WrongState));
    objects.drive_ordinary_output(id, creation.owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
    assert_eq!(&physical.borrow().calls[close_at..], &[
        (Hs::Release, creation.residency.operation_id), (Hs::Release, creation.residency.operation_id),
        (Hs::Acknowledge, creation.residency.operation_id), (Hs::Acknowledge, creation.residency.operation_id),
        (Hs::Release, creation.virtual_reservation.operation_id),
        (Hs::Acknowledge, creation.virtual_reservation.operation_id),
    ]);
    assert!(world.resident.reserved_cache_operation(creation.residency).is_err());
    assert!(!objects.source_generation_complete(active.generation().raw()));
    assert_eq!(control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
        &mut world.fault, &mut world.resident), Err(KernelStatus::WouldBlock));
    control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, id).unwrap();
    assert_eq!(control.next_retained_ordinary_output(&world.authority, &objects, active, key), Ok(None));
    assert!(objects.source_generation_complete(active.generation().raw()));
    let terminal = control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
        &mut world.fault, &mut world.resident).unwrap();
    assert!(matches!(terminal.phase, RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))));
    assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Ok(()));
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn retained_ordinary_output_promotes_two_sealed_pages_in_place_and_closes_original_unattached_cache() {
    use crate::boot_materializer::BootResidentGateway;
    use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::Uncertain;
    use crate::memory_control::ordinary_output::OrdinaryOutputSpec;
    use crate::objects::{ObjectAuthority, SealedCacheAction as Action};
    use shared::workspace_memory_gateway::{MemoryOperationState, WorkspaceMemoryAction as Hs};
    let (mut world, mut control, active, child) = fixture();
    let assembler = world.owner();
    let key = retained_validate(&world, &mut control, active, child, 501);
    retained_begin(&mut world, &mut control, active, child, 501, key);
    let other_key = retained_validate(&world, &mut control, active, child, 502);
    retained_begin(&mut world, &mut control, active, child, 502, other_key);
    let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
    let mut body = [0x6c; 8192];
    body[4096..].fill(0x6d);
    let mut hash = blake3::Hasher::new();
    hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
    hash.update(&8192u64.to_le_bytes());
    hash.update(&body);
    let spec = OrdinaryOutputSpec {
        canonical_slot: 0, byte_length: 8192, object_hash: *hash.finalize().as_bytes(), execute: false,
    };
    let mut objects = ObjectAuthority::<2, 480>::new();
    let id = control.prepare_retained_ordinary_output(&world.authority, &mut objects, active, key,
        assembler, child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3), workspace, spec).unwrap();
    let creation = objects.ordinary_output_creation(id).unwrap();
    let (mut gateway, physical) = crate::objects::source_death_fixture_gateway(active.generation(), workspace);
    objects.drive_ordinary_output(id, creation.owner, Action::Provision, &mut world.resident, &mut gateway).unwrap();
    control.settle_ordinary_output_prepare_barrier(&objects, id).unwrap();
    let other_id = control.prepare_retained_ordinary_output(&world.authority, &mut objects, active, other_key,
        assembler, child, LaunchOperationId::new(502).unwrap(), Deadline::new(50, 3), workspace,
        retained_output_page_spec(&[0x6e; 4096])).unwrap();
    let other_creation = objects.ordinary_output_creation(other_id).unwrap();
    for page in 0..2 {
        objects.drive_ordinary_output(id, creation.owner,
            Action::Write { page_index: page as u64, bytes: &body[page * 4096..(page + 1) * 4096] },
            &mut world.resident, &mut gateway).unwrap();
    }
    let original = [world.resident.cache_backing(creation.residency, 0).unwrap(),
        world.resident.cache_backing(creation.residency, 1).unwrap()];
    assert_ne!(original[0].0.resident_id(), original[1].0.resident_id());
    assert_eq!(original[1].0.gpa_for_authority(), original[0].0.gpa_for_authority() + 4096);
    physical.borrow_mut().fail = Some((Hs::Seal, creation.residency.operation_id));
    assert!(matches!(objects.drive_ordinary_output(id, creation.owner, Action::Seal,
        &mut world.resident, &mut gateway), Err(Uncertain)));
    for page in 0..2 {
        assert_eq!(objects.sealed_ordinary_output_page(id, creation.owner, page as u64).err(), Some(KernelStatus::WrongState));
        assert_eq!(world.resident.cache_backing(creation.residency, page as u64), Ok(original[page]));
        assert_eq!(world.resident.backing_operation(original[page].0.resident_id()), None, "unknown Seal published no Live page");
    }
    objects.drive_ordinary_output(id, creation.owner, Action::Seal, &mut world.resident, &mut gateway).unwrap();
    let sealed_pages = [world.resident.cache_backing(creation.residency, 0).unwrap(),
        world.resident.cache_backing(creation.residency, 1).unwrap()];
    let original_generations = world.resident.reserved_cache_operation(creation.residency).unwrap().reservation_digest();
    let cancel_key = world.authority.ordinary_creator_cancel_key(
        control.retained_ordinary_creator_lease_mut(active, key).unwrap()).unwrap();
    assert_eq!(objects.sealed_ordinary_output_page(id, creation.owner, 2).err(), Some(KernelStatus::WrongState));
    {
        let wrong_target = control.ordinary_output_page_target(&world.authority, active, other_key, 0, Deadline::new(50, 3)).unwrap();
        let sealed = objects.sealed_ordinary_output_page(id, creation.owner, 0).unwrap();
        assert_eq!(world.resident.promote_ordinary_output_page(&sealed, &wrong_target), Err(KernelStatus::StalePermit));
    }
    for page in 0..2 {
        assert_eq!(world.resident.cache_backing(creation.residency, page as u64), Ok(sealed_pages[page]));
        assert_eq!(sealed_pages[page].2, MemoryOperationState::Sealed);
        assert_eq!(world.resident.backing_operation(original[page].0.resident_id()), None);
    }
    let calls = physical.borrow().calls.len();
    {
        let target = control.ordinary_output_page_target(&world.authority, active, key, 0, Deadline::new(50, 3)).unwrap();
        for page in 0..2 {
            let sealed = objects.sealed_ordinary_output_page(id, creation.owner, page as u64).unwrap();
            let promoted = world.resident.promote_ordinary_output_page(&sealed, &target).unwrap();
            assert_eq!(promoted, original[page].0, "same RP id, generation and GPA; no second registration");
            assert_eq!(world.resident.promote_ordinary_output_page(&sealed, &target), Ok(promoted));
            assert_eq!(world.resident.authorize_install(promoted.resident_id()).err(), Some(KernelStatus::OperationDenied));
            assert_eq!(world.resident.backing_operation(promoted.resident_id()), Some(creation.residency.operation_id));
            assert_eq!(world.resident.detached_scrub_request(cancel_key, promoted.resident_id()), Err(KernelStatus::StaleHandle));
            // The original creator key is genuine, but Live output is no detached
            // scrub authority and has no entry in the legacy backing journal.
            let scrub = crate::fault::ResidentScrubRequest::new(promoted.resident_id(), creation.residency.operation_id).unwrap();
            assert_eq!(gateway.scrub_backing(scrub).err(), Some(KernelStatus::StalePermit));
            assert_eq!(physical.borrow().calls.len(), calls);
            assert_eq!(world.resident.promote_ordinary_output_page(&sealed, &target), Ok(promoted));
        }
    }
    assert_eq!(world.resident.reserve_cache_pages(creation.residency), Err(KernelStatus::OperationDenied));
    {
        let wrong_target = control.ordinary_output_page_target(&world.authority, active, other_key, 0, Deadline::new(50, 3)).unwrap();
        let sealed = objects.sealed_ordinary_output_page(id, creation.owner, 0).unwrap();
        assert_eq!(world.resident.promote_ordinary_output_page(&sealed, &wrong_target), Err(KernelStatus::StalePermit));
    }
    {
        let target = control.ordinary_output_page_target(&world.authority, active, key, 0, Deadline::new(50, 3)).unwrap();
        for page in 0..2 {
            let sealed = objects.sealed_ordinary_output_page(id, creation.owner, page as u64).unwrap();
            assert_eq!(world.resident.promote_ordinary_output_page(&sealed, &target), Ok(original[page].0));
        }
    }
    assert_eq!(physical.borrow().calls.len(), calls);
    // These pages have no PTE/attachment. Only this original owner can return both
    // to their cache lanes before the original HS terminal and ACK transactions.
    objects.close_ordinary_output(id, creation.owner).unwrap();
    physical.borrow_mut().fail = Some((Hs::Release, creation.residency.operation_id));
    assert!(matches!(objects.release_ordinary_output_cache(id, creation.owner,
        &mut world.resident, &mut gateway), Err(Uncertain)));
    for page in 0..2 {
        assert_eq!(world.resident.cache_backing(creation.residency, page as u64), Ok(sealed_pages[page]));
        assert_eq!(world.resident.backing_operation(original[page].0.resident_id()), None);
    }
    assert_eq!(world.resident.reserved_cache_operation(creation.residency).unwrap().reservation_digest(), original_generations);
    assert_eq!(objects.released_ordinary_output(id, creation.owner).err(), Some(KernelStatus::WrongState));
    objects.release_ordinary_output_cache(id, creation.owner, &mut world.resident, &mut gateway).unwrap();
    {
        let released = objects.released_ordinary_output(id, creation.owner).unwrap();
        assert_eq!(released.id(), id);
        assert_eq!(released.creation(), creation);
    }
    assert_eq!(&physical.borrow().calls[calls..], &[
        (Hs::Release, creation.residency.operation_id), (Hs::Release, creation.residency.operation_id),
    ]);
    physical.borrow_mut().fail = Some((Hs::Acknowledge, creation.residency.operation_id));
    assert!(matches!(objects.drive_ordinary_output(id, creation.owner, Action::Close,
        &mut world.resident, &mut gateway), Err(Uncertain)));
    assert_eq!(world.resident.reserved_cache_operation(creation.residency).unwrap().reservation_digest(), original_generations);
    assert_eq!(control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, id), Err(KernelStatus::WrongState));
    objects.drive_ordinary_output(id, creation.owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
    assert_eq!(&physical.borrow().calls[calls..], &[
        (Hs::Release, creation.residency.operation_id), (Hs::Release, creation.residency.operation_id),
        (Hs::Acknowledge, creation.residency.operation_id), (Hs::Acknowledge, creation.residency.operation_id),
        (Hs::Release, creation.virtual_reservation.operation_id), (Hs::Acknowledge, creation.virtual_reservation.operation_id),
    ]);
    control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, id).unwrap();
    objects.close_ordinary_output(other_id, other_creation.owner).unwrap();
    objects.drive_ordinary_output(other_id, other_creation.owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
    control.retire_retained_ordinary_output(&world.authority, &mut objects, active, other_key, 0, other_id).unwrap();
    assert!(objects.source_generation_complete(active.generation().raw()));
    for closing_key in [key, other_key] {
        let terminal = control.cancel_retained_building_ordinary_creator(&mut world.authority, active, closing_key,
            &mut world.fault, &mut world.resident).unwrap();
        assert!(matches!(terminal.phase, RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))));
        assert_eq!(control.acknowledge_retained_ordinary_creator(active, closing_key), Ok(()));
    }
    assert_eq!(world.authority.handles(active.start().process).unwrap().source_reservation_count(), 0);
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn retained_ordinary_output_two_page_typed_install_prepares_before_pte_and_d130_accounts_before_ack() {
    use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::{NotSent, Uncertain};
    use crate::memory_control::ordinary_output::OrdinaryOutputSpec;
    use crate::objects::{ObjectAuthority, SealedCacheAction as Action};
    use shared::workspace_memory_gateway::WorkspaceMemoryAction as Hs;
    let (mut world, mut control, active, child) = fixture();
    let assembler = world.owner();
    let key = retained_validate(&world, &mut control, active, child, 501);
    let pool = world.authority.address_space_free_pool_pages();
    let observation = retained_begin(&mut world, &mut control, active, child, 501, key);
    let space = observation.address_space.unwrap();
    let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
    let mut body = [0x72; 8192];
    body[4096..].fill(0x73);
    let mut hash = blake3::Hasher::new();
    hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
    hash.update(&8192u64.to_le_bytes());
    hash.update(&body);
    let spec = OrdinaryOutputSpec {
        canonical_slot: 0, byte_length: 8192, object_hash: *hash.finalize().as_bytes(), execute: false,
    };
    let mut objects = ObjectAuthority::<2, 480>::new();
    let id = control.prepare_retained_ordinary_output(&world.authority, &mut objects, active, key,
        assembler, child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3), workspace, spec).unwrap();
    let creation = objects.ordinary_output_creation(id).unwrap();
    let (mut gateway, physical) = crate::objects::source_death_fixture_gateway(active.generation(), workspace);
    objects.drive_ordinary_output(id, creation.owner, Action::Provision, &mut world.resident, &mut gateway).unwrap();
    control.settle_ordinary_output_prepare_barrier(&objects, id).unwrap();
    for page in 0..2 {
        objects.drive_ordinary_output(id, creation.owner,
            Action::Write { page_index: page as u64, bytes: &body[page * 4096..(page + 1) * 4096] },
            &mut world.resident, &mut gateway).unwrap();
    }
    objects.drive_ordinary_output(id, creation.owner, Action::Seal, &mut world.resident, &mut gateway).unwrap();
    let resolved = [world.resident.cache_backing(creation.residency, 0).unwrap().0,
        world.resident.cache_backing(creation.residency, 1).unwrap().0];
    let original_generations = world.resident.reserved_cache_operation(creation.residency).unwrap().reservation_digest();
    {
        let target = control.ordinary_output_page_target(&world.authority, active, key, 0, Deadline::new(50, 3)).unwrap();
        for page in 0..2 {
            let sealed = objects.sealed_ordinary_output_page(id, creation.owner, page as u64).unwrap();
            assert_eq!(world.resident.promote_ordinary_output_page(&sealed, &target), Ok(resolved[page]));
        }
    }
    let base = 0x6200_0000;
    let record = control.ordinary_output_mapping_record(&world.authority, &objects, active, key, 0,
        base, Deadline::new(50, 3)).unwrap();
    assert_eq!(record.binding.kind, MappingObjectKind::OrdinaryOutput);
    assert_eq!(record.binding.object.slot, creation.residency.object.slot);
    assert_eq!(record.id.raw(), creation.residency.mapping.id);
    assert_eq!(record.size, 8192);
    assert!(record.read && !record.write && !record.execute && record.content_sealed);
    let slot = world.authority.reserve_initial_mapping_slot(
        control.retained_ordinary_creator_lease_mut(active, key).unwrap().address_space_object(), 0).unwrap();
    let root = slot.root();
    world.authority.preflight_initial_mapping_record(&slot, record).unwrap();
    let perms = vm::PagePerms { read: true, write: false, execute: false };
    let mut leaves = [None, None];
    for page in 0..2 {
        leaves[page] = Some(world.authority.reserve_initial_mapping_leaf(&slot,
            base + page as u64 * vm::PAGE_SIZE, resolved[page].resident_id(), perms).unwrap());
    }
    let (_, pager) = ordinary_stack_inputs(&world, &mut control, active, key);
    let view_token = world.fault.prepare_initial_views(space, InitialPagerMode::ServicePager(pager),
        &[KernelMappingView::from_initial_record(record, MappingViewState::Active)]).unwrap();
    let mapping = world.authority.commit_initial_mapping_record(slot, record);
    for page in 0..2 {
        let gva = base + page as u64 * vm::PAGE_SIZE;
        world.authority.preflight_initial_mapping_page(&mapping, gva).unwrap();
        world.authority.commit_initial_mapping_page_prepared(&mapping, gva);
    }
    let views = world.fault.commit_initial_views(view_token);
    world.fault.retain_ordinary_initial_views(views, creation.owner)
        .unwrap_or_else(|(status, _)| panic!("retain actual Output views: {status:?}"));

    // Reserve page zero, then fail page one's typed prepare using the real sealed
    // page-zero proof. Failure and its original abort must leave both PTEs absent.
    let first = {
        let target = control.ordinary_output_mapping_target(&world.authority, &world.fault, active,
            key, 0, &mapping, base, Deadline::new(50, 3)).unwrap();
        let sealed = objects.sealed_ordinary_output_page(id, creation.owner, 0).unwrap();
        world.resident.prepare_ordinary_output_install(&sealed, &target).unwrap()
    };
    {
        let target = control.ordinary_output_mapping_target(&world.authority, &world.fault, active,
            key, 0, &mapping, base + vm::PAGE_SIZE, Deadline::new(50, 3)).unwrap();
        let wrong_page = objects.sealed_ordinary_output_page(id, creation.owner, 0).unwrap();
        assert_eq!(world.resident.prepare_ordinary_output_install(&wrong_page, &target).err(), Some(KernelStatus::StalePermit));
    }
    for page in 0..2 {
        assert_eq!(world.authority.vm.query_perms(root, base + page * vm::PAGE_SIZE), Ok(None));
    }
    world.resident.abort_fault_install(first);
    for page in 0..2 {
        assert_eq!(world.authority.vm.query_perms(root, base + page * vm::PAGE_SIZE), Ok(None));
    }
    let mut installs = [None, None];
    for page in 0..2 {
        let target = control.ordinary_output_mapping_target(&world.authority, &world.fault, active,
            key, 0, &mapping, base + page as u64 * vm::PAGE_SIZE, Deadline::new(50, 3)).unwrap();
        let sealed = objects.sealed_ordinary_output_page(id, creation.owner, page as u64).unwrap();
        let prepared = world.resident.prepare_ordinary_output_install(&sealed, &target).unwrap();
        assert_eq!(prepared.resolved(), resolved[page]);
        assert!(!prepared.requires_zero());
        installs[page] = Some(prepared);
    }
    // Even a bind failure returns the exact original leaf capacity for retry.
    leaves[0] = Some(match world.authority.bind_initial_mapping_leaf(leaves[0].take().unwrap(), resolved[1]) {
        Err((status, leaf)) => { assert_eq!(status, KernelStatus::InvalidDescriptor); leaf }
        Ok(_) => panic!("cross-page leaf bind was admitted"),
    });
    let mut maps = [None, None];
    for page in 0..2 {
        maps[page] = Some(world.authority.bind_initial_mapping_leaf(leaves[page].take().unwrap(), resolved[page])
            .unwrap_or_else(|(status, _)| panic!("bind original Output leaf: {status:?}")));
        assert_eq!(world.authority.vm.query_perms(root, base + page as u64 * vm::PAGE_SIZE), Ok(None));
    }
    // Every resident and VM plan exists before the first attachment/PTE commit.
    for page in 0..2 {
        assert_eq!(world.authority.vm.query_perms(root, base + page * vm::PAGE_SIZE), Ok(None));
    }
    for page in 0..2 {
        assert_eq!(world.resident.commit_fault_install(installs[page].take().unwrap()), resolved[page]);
        world.authority.commit_initial_prepared_page_map(maps[page].take().unwrap());
        world.authority.commit_initial_mapping_page_live(&mapping, base + page as u64 * vm::PAGE_SIZE);
    }
    world.authority.finish_initial_mapping(mapping);
    for page in 0..2 {
        let gva = base + page as u64 * vm::PAGE_SIZE;
        assert_eq!(world.authority.vm.query_perms(root, gva), Ok(Some(perms)));
        assert_eq!(world.authority.vm.query_resident(root, gva), Ok(Some(resolved[page].resident_id())));
        assert_eq!(world.resident.authorize_install(resolved[page].resident_id()).err(), Some(KernelStatus::OperationDenied));
    }
    let (stack, pager) = ordinary_stack_inputs(&world, &mut control, active, key);
    let calls_before_stack = physical.borrow().calls.len();
    assert_eq!(control.prepare_retained_ordinary_stack(&mut world.authority, &mut world.fault,
        &mut world.resident, active, key, assembler, child, LaunchOperationId::new(501).unwrap(),
        Deadline::new(50, 3), workspace, stack, pager), Err(KernelStatus::WrongState));
    assert!(control.retained_ordinary_creator_lease_mut(active, key).unwrap().initial_stack.is_none());
    assert!(!control.has_pending_ordinary_initial_stack());
    assert_eq!(control.next_retained_ordinary_output(&world.authority, &objects, active, key),
        Ok(Some((0, id, creation.owner))));
    assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
    for page in 0..2 {
        let gva = base + page as u64 * vm::PAGE_SIZE;
        assert_eq!(world.authority.vm.query_perms(root, gva), Ok(Some(perms)));
        assert_eq!(world.authority.vm.query_resident(root, gva), Ok(Some(resolved[page].resident_id())));
    }
    assert_eq!(physical.borrow().calls.len(), calls_before_stack);
    let detached = control.detach_retained_ordinary_creator_with_outputs(&mut world.authority, &mut objects,
        active, key, &mut world.fault, &mut world.resident).unwrap();
    assert!(matches!(detached.phase, RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: 2 })));
    assert_eq!(control.next_retained_ordinary_output(&world.authority, &objects, active, key),
        Ok(Some((0, id, creation.owner))));
    for page in 0..2 {
        assert_eq!(world.authority.vm.query_perms(root, base + page * vm::PAGE_SIZE), Ok(None));
    }
    assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Err(KernelStatus::WouldBlock));
    let close_at = physical.borrow().calls.len();
    physical.borrow_mut().fail = Some((Hs::Release, creation.residency.operation_id));
    assert!(matches!(objects.release_ordinary_output_cache(id, creation.owner,
        &mut world.resident, &mut gateway), Err(Uncertain)));
    assert_eq!(objects.released_ordinary_output(id, creation.owner).err(), Some(KernelStatus::WrongState));
    assert_eq!(control.query_retained_ordinary_creator(&world.authority, active, key), Ok(detached));
    objects.release_ordinary_output_cache(id, creation.owner, &mut world.resident, &mut gateway).unwrap();
    let mut release_order = [resolved[0].resident_id(), resolved[1].resident_id()];
    release_order.sort_unstable_by_key(|page| page.slot_for_authority());
    {
        let proof = objects.released_ordinary_output(id, creation.owner).unwrap();
        let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
        assert_eq!(proof.id(), id);
        assert_eq!(proof.creation(), creation);
        assert_eq!(world.authority.commit_ordinary_output_cache_release(lease, &mut world.resident,
            release_order[1], &proof), Err(KernelStatus::OperationDenied));
        assert_eq!(world.authority.ordinary_creator_progress(lease),
            Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: 2 }));
        world.authority.commit_ordinary_output_cache_release(lease, &mut world.resident,
            release_order[0], &proof).unwrap();
        assert!(world.authority.commit_ordinary_output_cache_release(lease, &mut world.resident,
            release_order[0], &proof).is_err());
        assert_eq!(world.authority.ordinary_creator_progress(lease),
            Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: 1 }));
    }
    let calls = physical.borrow().calls.len();
    assert!(matches!(objects.drive_ordinary_output(id, creation.owner, Action::Close,
        &mut world.resident, &mut gateway), Err(NotSent(KernelStatus::WouldBlock))));
    assert_eq!(physical.borrow().calls.len(), calls, "ACK cannot precede the remaining original D130 page");
    {
        let proof = objects.released_ordinary_output(id, creation.owner).unwrap();
        let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
        world.authority.commit_ordinary_output_cache_release(lease, &mut world.resident,
            release_order[1], &proof).unwrap();
        assert_eq!(world.authority.ordinary_creator_progress(lease),
            Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: 0 }));
        assert_eq!(world.authority.close_ordinary_creator_physical(lease, &world.fault, &mut world.resident), Err(KernelStatus::WouldBlock));
    }
    assert_eq!(world.resident.reserved_cache_operation(creation.residency).unwrap().reservation_digest(), original_generations);
    physical.borrow_mut().fail = Some((Hs::Acknowledge, creation.residency.operation_id));
    assert!(matches!(objects.drive_ordinary_output(id, creation.owner, Action::Close,
        &mut world.resident, &mut gateway), Err(Uncertain)));
    assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
    assert_eq!(control.retained_ordinary_creator_lease_mut(active, key).unwrap().ordinary_output(0).unwrap().id, id);
    assert_eq!(control.next_retained_ordinary_output(&world.authority, &objects, active, key),
        Ok(Some((0, id, creation.owner))));
    assert_eq!(world.resident.reserved_cache_operation(creation.residency).unwrap().reservation_digest(), original_generations);
    assert_eq!(control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, id), Err(KernelStatus::WrongState));
    objects.drive_ordinary_output(id, creation.owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
    assert_eq!(&physical.borrow().calls[close_at..], &[
        (Hs::Release, creation.residency.operation_id), (Hs::Release, creation.residency.operation_id),
        (Hs::Acknowledge, creation.residency.operation_id), (Hs::Acknowledge, creation.residency.operation_id),
        (Hs::Release, creation.virtual_reservation.operation_id), (Hs::Acknowledge, creation.virtual_reservation.operation_id),
    ]);
    assert!(!objects.source_generation_complete(active.generation().raw()));
    control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, id).unwrap();
    assert_eq!(control.next_retained_ordinary_output(&world.authority, &objects, active, key), Ok(None));
    assert!(objects.source_generation_complete(active.generation().raw()));
    let terminal = control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
        &mut world.fault, &mut world.resident).unwrap();
    assert!(matches!(terminal.phase, RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))));
    assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Ok(()));
    assert_eq!(world.authority.address_space_free_pool_pages(), pool);
    assert_eq!(world.authority.handles(active.start().process).unwrap().source_reservation_count(), 0);
}

#[cfg(feature = "c4-memory-import")]
fn retained_ordinary_two_output_batch_case(cancel_prefix: bool, exhaust_tables: bool) {
    use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::{NotSent, Uncertain};
    use crate::memory_control::ordinary_output::OrdinaryOutputSpec;
    use crate::objects::{ObjectAuthority, SealedCacheAction as Action};
    use shared::workspace_memory_gateway::WorkspaceMemoryAction as Hs;
    let (mut world, mut control, active, child) = fixture();
    let assembler = world.owner();
    let key = retained_validate(&world, &mut control, active, child, 501);
    let pool = world.authority.address_space_free_pool_pages();
    let leaf_capacity = world.authority.vm.free_leaf_attachments();
    let abort_prefix = cancel_prefix || exhaust_tables;
    let space = retained_begin(&mut world, &mut control, active, child, 501, key).address_space.unwrap();
    let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
    let table_before = world.authority.handles(active.start().process).unwrap().snapshot_id();
    let mut objects = ObjectAuthority::<3, 480>::new();
    let (mut gateway, physical) = crate::objects::source_death_fixture_gateway(active.generation(), workspace);
    // The original FakeHS has one finite backing namespace, keyed by real operation ID.
    physical.borrow_mut().unique_operation_backing = true;
    let bases = [0x6400_0000, if exhaust_tables { 0x651f_f000 } else { 0x6500_0000 }];
    let mut ids = [None, None];
    let mut creations = [None, None];
    let mut resolved = [[None, None], [None, None]];
    let mut reservation_digests = [[0; 32]; 2];
    // Birth order deliberately differs from canonical placement and view order.
    for slot in [1, 0] {
        let mut bytes = [0x81 + slot as u8 * 2; 8192];
        bytes[4096..].fill(0x82 + slot as u8 * 2);
        let mut hash = blake3::Hasher::new();
        hash.update(shared::package_manifest::OBJECT_HASH_DOMAIN);
        hash.update(&8192u64.to_le_bytes());
        hash.update(&bytes);
        let spec = OrdinaryOutputSpec {
            canonical_slot: slot, byte_length: 8192, object_hash: *hash.finalize().as_bytes(), execute: false,
        };
        let id = control.prepare_retained_ordinary_output(&world.authority, &mut objects, active, key,
            assembler, child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3), workspace, spec).unwrap();
        let creation = objects.ordinary_output_creation(id).unwrap();
        objects.drive_ordinary_output(id, creation.owner, Action::Provision, &mut world.resident, &mut gateway).unwrap();
        control.settle_ordinary_output_prepare_barrier(&objects, id).unwrap();
        for page in 0..2 {
            objects.drive_ordinary_output(id, creation.owner,
                Action::Write { page_index: page as u64, bytes: &bytes[page * 4096..(page + 1) * 4096] },
                &mut world.resident, &mut gateway).unwrap();
        }
        objects.drive_ordinary_output(id, creation.owner, Action::Seal, &mut world.resident, &mut gateway).unwrap();
        for page in 0..2 {
            resolved[slot][page] = Some(world.resident.cache_backing(creation.residency, page as u64).unwrap().0);
        }
        reservation_digests[slot] = world.resident.reserved_cache_operation(creation.residency).unwrap().reservation_digest();
        ids[slot] = Some(id);
        creations[slot] = Some(creation);
    }
    let ids = ids.map(Option::unwrap);
    let creations = creations.map(Option::unwrap);
    let resolved = resolved.map(|pages| pages.map(Option::unwrap));
    let pages = [resolved[0][0], resolved[0][1], resolved[1][0], resolved[1][1]];
    for (index, page) in pages.iter().enumerate() {
        assert!(pages[..index].iter().all(|previous| previous.resident_id() != page.resident_id()
            && previous.gpa_for_authority() != page.gpa_for_authority()));
    }
    let AddressSpaceSlot::Building { root, .. } = world.authority.address_spaces[space.slot as usize] else { panic!() };
    let (_, pager) = ordinary_stack_inputs(&world, &mut control, active, key);
    let placements = [(0, bases[0]), (1, bases[1])];
    let records: [MappingRecord; 2] = core::array::from_fn(|slot| {
        control.ordinary_output_mapping_record(&world.authority, &objects, active, key, slot,
            bases[slot], Deadline::new(50, 3)).unwrap()
    });
    assert!(records[1].id.raw() < records[0].id.raw());
    let late_spec = OrdinaryOutputSpec { canonical_slot: 2, ..retained_output_page_spec(&[0x91; 4096]) };
    let assert_late_birth_refused = |control: &mut MemoryControlAuthority, world: &World,
        objects: &mut ObjectAuthority<3, 480>| {
        let before = control.prepare_ordinary_output_namespace(active, workspace, 1, false).unwrap();
        let calls = physical.borrow().calls.len();
        assert_eq!(control.prepare_retained_ordinary_output(&world.authority, objects, active, key,
            assembler, child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3), workspace, late_spec),
            Err(KernelStatus::WrongState));
        let after = control.prepare_ordinary_output_namespace(active, workspace, 1, false).unwrap();
        assert_eq!(after.virtual_reservation(), before.virtual_reservation());
        assert_eq!(after.backing(), before.backing());
        assert_eq!(after.security_scope(), before.security_scope());
        assert!(control.retained_ordinary_creator_lease_mut(active, key).unwrap().initial_backings[2].is_none());
        for slot in 0..2 {
            let exact = OrdinaryOutputSpec { canonical_slot: slot, byte_length: creations[slot].byte_length,
                object_hash: creations[slot].object_hash, execute: false };
            assert_eq!(control.prepare_retained_ordinary_output(&world.authority, objects, active, key,
                assembler, child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3), workspace, exact), Ok(ids[slot]));
            assert_eq!(objects.ordinary_output_creation(ids[slot]), Ok(creations[slot]));
        }
        assert_eq!(physical.borrow().calls.len(), calls);
        assert_eq!(world.authority.handles(active.start().process).unwrap().snapshot_id(), table_before);
        assert_eq!(world.authority.handles(active.start().process).unwrap().source_reservation_count(), 0);
    };
    let hs_before_layout = physical.borrow().calls.len();
    control.prepare_retained_ordinary_initial_layout(&mut world.authority, &mut world.fault, &objects,
        active, key, &placements, pager, Deadline::new(50, 3)).unwrap();
    let custody = world.fault.retained_ordinary_initial_views(creations[0].owner).unwrap();
    let original_views = world.fault.preflight_initial_views_rollback(space, &custody, None).unwrap();
    assert_eq!(original_views.count, 2);
    for record in records {
        assert!(world.fault.initial_views_custody_view(&custody, record.id).unwrap().matches_record(record));
    }
    assert!(world.fault.initial_views_custody_view(&custody, records[1].id).unwrap().epoch
        < world.fault.initial_views_custody_view(&custody, records[0].id).unwrap().epoch);
    assert_late_birth_refused(&mut control, &world, &mut objects);
    control.prepare_retained_ordinary_initial_layout(&mut world.authority, &mut world.fault, &objects,
        active, key, &placements, pager, Deadline::new(50, 3)).unwrap();
    assert_eq!(world.fault.preflight_initial_views_rollback(space, &custody, None), Ok(original_views));
    assert_eq!(world.resident.retained_initial_install_count(space), Ok(0));
    assert_eq!(control.commit_retained_ordinary_initial_layout(&mut world.authority, &world.fault,
        &mut world.resident, &objects, active, key, Deadline::new(50, 3)), Err(KernelStatus::WouldBlock));
    assert_eq!(control.prepare_retained_ordinary_initial_layout_page(&mut world.authority, &world.fault,
        &mut world.resident, &objects, active, key, 0, 1, Deadline::new(50, 3)), Err(KernelStatus::InvalidDescriptor));
    assert_eq!(world.resident.retained_initial_install_count(space), Ok(0));
    assert_eq!(world.authority.vm.for_each_retained_resident_leaf(root, &mut |_, _| Ok(())), Ok(0));
    for (ordinal, (slot, index)) in [(0, 0), (0, 1), (1, 0)].into_iter().enumerate() {
        control.prepare_retained_ordinary_initial_layout_page(&mut world.authority, &world.fault,
            &mut world.resident, &objects, active, key, slot, index, Deadline::new(50, 3)).unwrap();
        // Exact page replay must inspect the original retained RP/VM pair, not reserve another.
        control.prepare_retained_ordinary_initial_layout_page(&mut world.authority, &world.fault,
            &mut world.resident, &objects, active, key, slot, index, Deadline::new(50, 3)).unwrap();
        let expected = ordinal as u32 + 1;
        assert_eq!(world.resident.retained_initial_install_count(space), Ok(expected));
        assert_eq!(world.authority.vm.for_each_retained_resident_leaf(root, &mut |gva, page| {
            let found = placements.iter().enumerate().find_map(|(slot, (_, base))| {
                (gva >= *base && gva < *base + 8192).then(|| resolved[slot][((gva - *base) / vm::PAGE_SIZE) as usize].resident_id())
            });
            assert_eq!(found, Some(page));
            Ok(())
        }), Ok(expected));
        assert_eq!(control.commit_retained_ordinary_initial_layout(&mut world.authority, &world.fault,
            &mut world.resident, &objects, active, key, Deadline::new(50, 3)), Err(KernelStatus::WouldBlock));
        for base in bases {
            for page in 0..2 {
                assert_eq!(world.authority.vm.query_perms(root, base + page * vm::PAGE_SIZE), Ok(None));
            }
        }
    }
    assert_eq!(physical.borrow().calls.len(), hs_before_layout);
    let mut pressure_roots = std::vec::Vec::new();
    if exhaust_tables {
        // Only the fourth page crosses into a new L0 table. Occupy the real
        // remaining pool with independently owned empty roots, without PTEs/ASIDs.
        assert_eq!((bases[1] + vm::PAGE_SIZE) & ((1 << 21) - 1), 0);
        let namespace_before = control.prepare_ordinary_output_namespace(active, workspace, 1, false).unwrap();
        let leaves_before = world.authority.vm.free_leaf_attachments();
        assert!(leaves_before > 0, "this failure must come from table capacity, not leaf capacity");
        let available_tables = world.authority.vm.free_pages();
        assert!(available_tables > 0);
        for _ in 0..available_tables {
            pressure_roots.push(world.authority.vm.alloc_root().unwrap());
        }
        assert_eq!(world.authority.vm.free_pages(), 0);
        assert_eq!(control.prepare_retained_ordinary_initial_layout_page(&mut world.authority, &world.fault,
            &mut world.resident, &objects, active, key, 1, 1, Deadline::new(50, 3)), Err(KernelStatus::ResourceExhausted));
        assert_eq!(world.authority.vm.free_pages(), 0);
        assert_eq!(world.authority.vm.free_leaf_attachments(), leaves_before);
        assert_eq!(world.resident.retained_initial_install_count(space), Ok(3));
        assert_eq!(world.authority.vm.for_each_retained_resident_leaf(root, &mut |gva, page| {
            let expected = placements.iter().enumerate().find_map(|(slot, (_, base))| {
                (gva >= *base && gva < *base + 8192).then(|| resolved[slot][((gva - *base) / vm::PAGE_SIZE) as usize].resident_id())
            });
            assert_eq!(Some(page), expected);
            Ok(())
        }), Ok(3));
        let namespace_after = control.prepare_ordinary_output_namespace(active, workspace, 1, false).unwrap();
        assert_eq!(namespace_after.virtual_reservation(), namespace_before.virtual_reservation());
        assert_eq!(namespace_after.backing(), namespace_before.backing());
        assert_eq!(namespace_after.security_scope(), namespace_before.security_scope());
        for slot in 0..2 {
            assert_eq!(objects.ordinary_output_creation(ids[slot]), Ok(creations[slot]));
            assert_eq!(control.retained_ordinary_creator_lease_mut(active, key).unwrap().ordinary_output(slot).unwrap().id, ids[slot]);
            assert_eq!(world.resident.reserved_cache_operation(creations[slot].residency).unwrap().reservation_digest(), reservation_digests[slot]);
            for page in 0..2 {
                assert_eq!(world.authority.vm.query_perms(root, bases[slot] + page * vm::PAGE_SIZE), Ok(None));
            }
        }
        assert_eq!(world.fault.preflight_initial_views_rollback(space, &custody, None), Ok(original_views));
        assert_eq!(physical.borrow().calls.len(), hs_before_layout);
    }
    if cancel_prefix {
        assert_eq!(control.retained_ordinary_creator_requires_cancel(&world.authority, active, key, Deadline::new(90, 3)), Ok(true));
        assert!(control.prepare_retained_ordinary_initial_layout_page(&mut world.authority, &world.fault,
            &mut world.resident, &objects, active, key, 1, 1, Deadline::new(90, 3)).is_err());
        assert_eq!(world.resident.retained_initial_install_count(space), Ok(3));
    } else if !exhaust_tables {
        control.prepare_retained_ordinary_initial_layout_page(&mut world.authority, &world.fault,
            &mut world.resident, &objects, active, key, 1, 1, Deadline::new(50, 3)).unwrap();
        assert_eq!(world.resident.retained_initial_install_count(space), Ok(4));
        for base in bases {
            for page in 0..2 {
                assert_eq!(world.authority.vm.query_perms(root, base + page * vm::PAGE_SIZE), Ok(None));
            }
        }
        control.commit_retained_ordinary_initial_layout(&mut world.authority, &world.fault,
            &mut world.resident, &objects, active, key, Deadline::new(50, 3)).unwrap();
        assert_late_birth_refused(&mut control, &world, &mut objects);
        assert_eq!(world.resident.retained_initial_install_count(space), Ok(0));
        for slot in 0..2 {
            for page in 0..2 {
                let gva = bases[slot] + page as u64 * vm::PAGE_SIZE;
                assert_eq!(world.authority.vm.query_perms(root, gva), Ok(Some(vm::PagePerms { read: true, write: false, execute: false })));
                assert_eq!(world.authority.vm.query_resident(root, gva), Ok(Some(resolved[slot][page].resident_id())));
            }
        }
    }
    assert_eq!(physical.borrow().calls.len(), hs_before_layout);
    if exhaust_tables { assert_eq!(world.authority.vm.free_pages(), 0); }
    let detached = control.detach_retained_ordinary_creator_with_outputs(&mut world.authority, &mut objects,
        active, key, &mut world.fault, &mut world.resident).unwrap();
    let total = if abort_prefix { 0 } else { 4 };
    assert!(matches!(detached.phase, RetainedOrdinaryCreatorPhase::Created(
        OrdinaryCreatorProgress::AwaitingScrub { remaining_pages }) if remaining_pages == total));
    assert_eq!(world.resident.retained_initial_install_count(space), Ok(0));
    assert_eq!(world.authority.vm.for_each_retained_resident_leaf(root, &mut |_, _| Ok(())), Ok(0));
    assert_eq!(world.fault.validate_initial_views_terminal(space), Ok(()));
    for slot in 0..2 {
        for page in 0..2 {
            assert_eq!(world.authority.vm.query_perms(root, bases[slot] + page as u64 * vm::PAGE_SIZE), Ok(None));
            assert!(!world.authority.vm.has_resident_leaf(resolved[slot][page].resident_id()));
        }
    }
    if abort_prefix {
        let AddressSpaceSlot::DetachedAwaitingScrub { reclaim, .. } = world.authority.address_spaces[space.slot as usize] else { panic!() };
        assert_eq!(reclaim.unique_page_count, 0);
        assert_eq!(reclaim.leaf_count, 0);
        assert_eq!(world.authority.next_ordinary_creator_scrub(
            control.retained_ordinary_creator_lease_mut(active, key).unwrap(), &world.resident), Ok(None));
    }
    if exhaust_tables {
        assert!(world.authority.vm.free_pages() > 0, "automatic unwind refunds original prepared paths while pressure roots remain owned");
        assert_eq!(world.authority.vm.free_leaf_attachments(), leaf_capacity);
    }
    assert_eq!(physical.borrow().calls.len(), hs_before_layout, "automatic unwind and D130 send no HS request");
    let mut accounted = 0;
    let mut retired = [false; 2];
    for ordinal in 0..2 {
        // Follow the original D130 cursor, whose RP order follows birth rather than
        // canonical placement. The unmapped abort case has no D130 page cursor.
        let slot = if abort_prefix {
            [1, 0][ordinal]
        } else {
            let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
            let next = world.authority.next_ordinary_creator_scrub(lease, &world.resident).unwrap().unwrap();
            (0..2).find(|slot| !retired[*slot]
                && resolved[*slot].iter().any(|page| page.resident_id() == next.page())).unwrap()
        };
        let id = ids[slot];
        let creation = creations[slot];
        objects.release_ordinary_output_cache(id, creation.owner, &mut world.resident, &mut gateway).unwrap();
        if !abort_prefix {
            for page_ordinal in 0..2 {
                {
                    let proof = objects.released_ordinary_output(id, creation.owner).unwrap();
                    let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
                    let next = world.authority.next_ordinary_creator_scrub(lease, &world.resident).unwrap().unwrap();
                    assert!(resolved[slot].iter().any(|page| page.resident_id() == next.page()));
                    world.authority.commit_ordinary_output_cache_release(lease, &mut world.resident, next.page(), &proof).unwrap();
                    accounted += 1;
                    assert_eq!(world.authority.ordinary_creator_progress(lease),
                        Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: 4 - accounted }));
                }
                if page_ordinal == 0 {
                    let calls = physical.borrow().calls.len();
                    assert!(matches!(objects.drive_ordinary_output(id, creation.owner, Action::Close,
                        &mut world.resident, &mut gateway), Err(NotSent(KernelStatus::WouldBlock))));
                    assert_eq!(physical.borrow().calls.len(), calls);
                }
            }
        }
        assert_eq!(world.resident.reserved_cache_operation(creation.residency).unwrap().reservation_digest(), reservation_digests[slot]);
        physical.borrow_mut().fail = Some((Hs::Acknowledge, creation.residency.operation_id));
        assert!(matches!(objects.drive_ordinary_output(id, creation.owner, Action::Close,
            &mut world.resident, &mut gateway), Err(Uncertain)));
        assert_eq!(objects.ordinary_output_creation(id), Ok(creation));
        let next_slot = (0..2).find(|slot| !retired[*slot]).unwrap();
        assert_eq!(control.next_retained_ordinary_output(&world.authority, &objects, active, key),
            Ok(Some((next_slot, ids[next_slot], creations[next_slot].owner))));
        assert_eq!(control.retained_ordinary_creator_lease_mut(active, key).unwrap().ordinary_output(slot).unwrap().id, id);
        assert_eq!(control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, slot, id), Err(KernelStatus::WrongState));
        assert_eq!(world.resident.reserved_cache_operation(creation.residency).unwrap().reservation_digest(), reservation_digests[slot]);
        objects.drive_ordinary_output(id, creation.owner, Action::Close, &mut world.resident, &mut gateway).unwrap();
        assert!(physical.borrow().calls.contains(&(Hs::Acknowledge, creation.residency.operation_id)));
        assert!(physical.borrow().calls.contains(&(Hs::Acknowledge, creation.virtual_reservation.operation_id)));
        control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, slot, id).unwrap();
        retired[slot] = true;
        assert_eq!(objects.ordinary_output_creation(id), Err(KernelStatus::StaleHandle));
        assert_eq!(objects.source_generation_complete(active.generation().raw()), ordinal == 1);
    }
    assert_eq!(control.next_retained_ordinary_output(&world.authority, &objects, active, key), Ok(None));
    let terminal = control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
        &mut world.fault, &mut world.resident).unwrap();
    assert!(matches!(terminal.phase, RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))));
    assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Ok(()));
    assert_eq!(world.authority.address_space_free_pool_pages() + pressure_roots.len(), pool);
    for root in pressure_roots.into_iter().rev() {
        world.authority.vm.free_root(root).unwrap();
    }
    assert_eq!(world.authority.address_space_free_pool_pages(), pool);
    assert_eq!(world.authority.vm.free_leaf_attachments(), leaf_capacity);
    assert_eq!(world.authority.handles(active.start().process).unwrap().snapshot_id(), table_before);
    assert_eq!(world.authority.handles(active.start().process).unwrap().source_reservation_count(), 0);
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn retained_ordinary_two_output_batch_commits_only_complete_four_page_set_then_original_d130_acks() {
    retained_ordinary_two_output_batch_case(false, false);
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn retained_ordinary_two_output_prefix_detach_unwinds_all_original_arenas_after_la_expiry() {
    retained_ordinary_two_output_batch_case(true, false);
}

#[cfg(feature = "c4-memory-import")]
#[test]
fn retained_ordinary_two_output_fourth_page_real_table_exhaustion_unwinds_and_refunds_original_capacity() {
    retained_ordinary_two_output_batch_case(false, true);
}

#[cfg(feature = "c4-memory-import")]
pub(in crate::lifecycle) mod ordinary_private_applied_reply_tests {
    use super::*;
    use crate::boot_resident_gateway::{BootResidentExchangeTransport, BootResidentGatewayAdapter,
        BootResidentTransportFailure, WorkspaceMemoryExchangeFailure};
    use crate::memory_control::ordinary_private::{OrdinaryPrivateCleanupStep, OrdinaryPrivateKind, OrdinaryPrivateSpec};
    use shared::workspace_memory_gateway::{MemoryMethod, MemoryOperationRequest,
        MemoryOperationState as S, WorkspaceMemoryAction as A, WorkspaceMemoryPage,
        WorkspaceMemoryStatus, WorkspaceResidentPage, WORKSPACE_MEMORY_RESIDENT_BASE};
    use std::{cell::RefCell, rc::Rc, vec::Vec};

    struct Operation {
        request: MemoryOperationRequest,
        state: S,
        initialize_cursor: u64,
    }
    struct PhysicalPage {
        operation: u64,
        index: u64,
        backing: WorkspaceResidentPage,
        bytes: [u8; 4096],
        initialize_nonce: Option<[u8; 32]>,
        acknowledged: bool,
        released: bool,
    }
    struct State {
        operations: Vec<Operation>,
        pages: Vec<PhysicalPage>,
        scratch: [u8; 4096],
        calls: Vec<WorkspaceMemoryPage>,
        lose_applied_reply: Option<A>,
        applied_initializations: usize,
        applied_init_acks: usize,
    }
    impl State {
        fn new() -> Self {
            Self { operations: Vec::new(), pages: Vec::new(), scratch: [0; 4096], calls: Vec::new(),
                lose_applied_reply: None, applied_initializations: 0, applied_init_acks: 0 }
        }
        fn page(&self, operation: u64, index: u64) -> &PhysicalPage {
            self.pages.iter().find(|page| page.operation == operation && page.index == index).unwrap()
        }
        fn operation(&self, request: MemoryOperationRequest) -> &Operation {
            self.operations.iter().find(|operation| operation.request == request).unwrap()
        }
    }
    struct Transport(Rc<RefCell<State>>);
    impl BootResidentExchangeTransport for Transport {
        fn exchange_in_place(&mut self, _: &mut [u8; 4096]) -> Result<(), BootResidentTransportFailure> {
            panic!("PrivateImage uses only the original workspace gateway");
        }
        fn publish_scratch(&mut self, page: &[u8; 4096]) -> Result<(), KernelStatus> {
            self.0.borrow_mut().scratch.copy_from_slice(page);
            Ok(())
        }
        fn exchange_workspace_memory_in_place(&mut self, wire: &mut [u8; 4096])
            -> Result<(), BootResidentTransportFailure>
        {
            // This backend is local to these tests. Unlike the older FakeHS, loss
            // occurs only after the physical bytes/cursor transition below applied.
            let sent = WorkspaceMemoryPage::parse_digest_verified(wire).unwrap();
            let request = sent.request_parts();
            let action = sent.action();
            let mut state = self.0.borrow_mut();
            state.calls.push(sent);
            if !state.operations.iter().any(|operation| operation.request.operation_id == request.operation_id) {
                assert_eq!(action, A::Prepare);
                assert!(matches!(request.method, MemoryMethod::VirtualReserve { .. } | MemoryMethod::PreserveCommit));
                state.operations.push(Operation { request, state: S::Prepared, initialize_cursor: 0 });
            }
            let operation = state.operations.iter().position(|operation| operation.request.operation_id == request.operation_id).unwrap();
            assert_eq!(state.operations[operation].request, request, "a replay cannot replace an original operation tuple");
            let response = match action {
                A::Prepare | A::Observe => WorkspaceMemoryPage::response(sent,
                    WorkspaceMemoryStatus::Success, Some(state.operations[operation].state)).unwrap(),
                A::Commit => {
                    assert!(matches!(state.operations[operation].state, S::Prepared | S::Committed));
                    state.operations[operation].state = S::Committed;
                    WorkspaceMemoryPage::response(sent, WorkspaceMemoryStatus::Success, Some(S::Committed)).unwrap()
                }
                A::Materialize => {
                    assert_eq!(request.method, MemoryMethod::PreserveCommit);
                    assert_eq!(state.operations[operation].state, S::Committed);
                    assert!(sent.page_index() < request.range.page_count);
                    let index = sent.page_index();
                    if !state.pages.iter().any(|page| page.operation == request.operation_id && page.index == index) {
                        assert_eq!(index, state.operations[operation].initialize_cursor);
                        state.pages.push(PhysicalPage {
                            operation: request.operation_id, index,
                            backing: WorkspaceResidentPage {
                                guest_physical_address: WORKSPACE_MEMORY_RESIDENT_BASE
                                    + (4096 + request.operation_id * 8 + index) * 4096,
                                lease_epoch: 101 + index,
                            },
                            bytes: [0xcd; 4096], initialize_nonce: None, acknowledged: false, released: false,
                        });
                    }
                    let page = state.page(request.operation_id, index);
                    assert!(!page.released);
                    WorkspaceMemoryPage::materialized_response(sent, page.backing, S::Committed).unwrap()
                }
                A::InitializePrivatePage => {
                    assert_eq!(request.method, MemoryMethod::PreserveCommit);
                    assert_eq!(state.operations[operation].state, S::Committed);
                    assert_eq!(sent.payload_bytes(), 4096);
                    let bytes = state.scratch;
                    assert_eq!(sent.payload_digest(), shared::workspace_memory_gateway::private_page_init_digest(&bytes));
                    let index = state.pages.iter().position(|page| page.operation == request.operation_id
                        && page.index == sent.page_index()).unwrap();
                    assert_eq!(sent.resident(), Some(state.pages[index].backing));
                    assert!(!state.pages[index].released);
                    assert!(!state.pages[index].acknowledged, "an acknowledged page cannot be initialized again");
                    if let Some(nonce) = state.pages[index].initialize_nonce {
                        assert_eq!(nonce, sent.message_digest());
                        assert_eq!(state.pages[index].bytes, bytes, "unknown Init replays the immutable original body");
                    } else {
                        assert_eq!(sent.page_index(), state.operations[operation].initialize_cursor);
                        state.pages[index].bytes = bytes;
                        state.pages[index].initialize_nonce = Some(sent.message_digest());
                        state.applied_initializations += 1;
                    }
                    WorkspaceMemoryPage::response(sent, WorkspaceMemoryStatus::Success, Some(S::Committed)).unwrap()
                }
                A::AcknowledgePrivatePage => {
                    assert_eq!(request.method, MemoryMethod::PreserveCommit);
                    assert_eq!(state.operations[operation].state, S::Committed);
                    let index = state.pages.iter().position(|page| page.operation == request.operation_id
                        && page.index == sent.page_index()).unwrap();
                    assert_eq!(sent.resident(), Some(state.pages[index].backing));
                    assert_eq!(Some(sent.payload_digest()), state.pages[index].initialize_nonce);
                    assert!(!state.pages[index].released);
                    if !state.pages[index].acknowledged {
                        assert_eq!(sent.page_index(), state.operations[operation].initialize_cursor);
                        state.pages[index].acknowledged = true;
                        state.operations[operation].initialize_cursor += 1;
                        state.applied_init_acks += 1;
                    } else {
                        assert!(sent.page_index() < state.operations[operation].initialize_cursor);
                    }
                    WorkspaceMemoryPage::response(sent, WorkspaceMemoryStatus::Success, Some(S::Committed)).unwrap()
                }
                A::Abort | A::Release => {
                    let terminal = if action == A::Abort { S::Aborted } else { S::Released };
                    assert!(state.operations[operation].state == terminal
                        || state.operations[operation].state == if action == A::Abort { S::Prepared } else { S::Committed });
                    state.operations[operation].state = terminal;
                    for page in &mut state.pages {
                        if page.operation == request.operation_id {
                            page.bytes.fill(0);
                            page.released = true;
                        }
                    }
                    WorkspaceMemoryPage::response(sent, WorkspaceMemoryStatus::Success, Some(terminal)).unwrap()
                }
                A::Acknowledge => {
                    assert!(matches!(state.operations[operation].state, S::Aborted | S::Released | S::Acknowledged));
                    state.operations[operation].state = S::Acknowledged;
                    WorkspaceMemoryPage::response(sent, WorkspaceMemoryStatus::Success, Some(S::Acknowledged)).unwrap()
                }
                _ => panic!("this finite backend implements only original PrivateImage transactions"),
            };
            if state.lose_applied_reply == Some(action) {
                state.lose_applied_reply = None;
                return Err(BootResidentTransportFailure::Uncertain);
            }
            *wire = response.encode().unwrap();
            Ok(())
        }
    }

    fn run(close_after_unknown: Option<A>) {
        use crate::fault::{AnonymousResidentPageIdentity, ResidentPageSource};
        use crate::objects::{ObjectAuthority, SealedCacheAction as CacheAction};
        use WorkspaceMemoryExchangeFailure::{NotSent, Uncertain};
        let (mut world, mut control, active, child) = fixture();
        let assembler = world.owner();
        let key = retained_validate(&world, &mut control, active, child, 501);
        let pool = world.authority.address_space_free_pool_pages();
        let space = retained_begin(&mut world, &mut control, active, child, 501, key).address_space.unwrap();
        let AddressSpaceSlot::Building { root, .. } = world.authority.address_spaces[space.slot as usize] else { panic!() };
        let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
        let state = Rc::new(RefCell::new(State::new()));
        let mut gateway = BootResidentGatewayAdapter::<_, 1>::for_test(Transport(state.clone()), active.generation(), 9);
        gateway.hivebase_workspace = Some(workspace);
        let specs = [OrdinaryPrivateSpec { canonical_slot: 0, base: 0x6700_0000, pages: 2, kind: OrdinaryPrivateKind::PrivateImage,
            security_class: shared::memory_security::MemorySecurityClass::Ordinary },
            OrdinaryPrivateSpec { canonical_slot: 1, base: 0x6800_0000, pages: 1, kind: OrdinaryPrivateKind::PrivateImage,
                security_class: shared::memory_security::MemorySecurityClass::Ordinary }];
        for spec in specs {
            if spec.canonical_slot == 1 {
                let original = control.ordinary_private_test_state(active, key, 0).unwrap();
                let before = control.prepare_ordinary_private_namespace(active, workspace, 1).unwrap();
                let calls = state.borrow().calls.len();
                assert!(control.retained_ordinary_creator_lease_mut(active, key).unwrap().initial_backings[1].is_none());
                assert_eq!(control.prepare_retained_ordinary_private(&world.authority, active, key,
                    Deadline::new(50, 3), workspace,
                    OrdinaryPrivateSpec { base: specs[0].base + vm::PAGE_SIZE, ..spec }), Err(KernelStatus::OperationDenied));
                let after = control.prepare_ordinary_private_namespace(active, workspace, 1).unwrap();
                assert_eq!(after.virtual_reservation(), before.virtual_reservation());
                assert_eq!(after.preserve(), before.preserve());
                assert_eq!(after.security_scope(), before.security_scope());
                assert!(control.retained_ordinary_creator_lease_mut(active, key).unwrap().initial_backings[1].is_none());
                assert_eq!(control.ordinary_private_test_state(active, key, 0), Ok(original));
                assert_eq!(state.borrow().calls.len(), calls);
            }
            control.prepare_retained_ordinary_private(&world.authority, active, key, Deadline::new(50, 3), workspace, spec).unwrap();
            for _ in 0..4 {
                control.drive_retained_ordinary_private_transaction(&world.authority, &mut gateway,
                    active, key, spec.canonical_slot, Deadline::new(50, 3)).unwrap();
            }
            assert_eq!(control.ordinary_private_transaction(active, key, spec.canonical_slot), Ok(None));
        }
        let originals = [control.ordinary_private_test_state(active, key, 0).unwrap(),
            control.ordinary_private_test_state(active, key, 1).unwrap()];
        let (virtual_request, preserve, mapping, _, _, _) = originals[0];
        let mut objects = ObjectAuthority::<3, 480>::new();
        let output_bytes = [0x49; 4096];
        let output_spec = crate::memory_control::ordinary_output::OrdinaryOutputSpec {
            canonical_slot: 2, ..retained_output_page_spec(&output_bytes)
        };
        assert_eq!(control.prepare_retained_ordinary_output(&world.authority, &mut objects, active, key,
            assembler, child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3), workspace,
            crate::memory_control::ordinary_output::OrdinaryOutputSpec { canonical_slot: 0, ..output_spec }), Err(KernelStatus::StalePermit));
        assert_eq!(control.ordinary_private_test_state(active, key, 0), Ok(originals[0]));
        let output = control.prepare_retained_ordinary_output(&world.authority, &mut objects, active, key,
            assembler, child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3), workspace, output_spec).unwrap();
        let output_creation = objects.ordinary_output_creation(output).unwrap();
        let (mut cache_gateway, _) = crate::objects::source_death_fixture_gateway(active.generation(), workspace);
        objects.drive_ordinary_output(output, output_creation.owner, CacheAction::Provision, &mut world.resident, &mut cache_gateway).unwrap();
        control.settle_ordinary_output_prepare_barrier(&objects, output).unwrap();
        objects.drive_ordinary_output(output, output_creation.owner, CacheAction::Write { page_index: 0, bytes: &output_bytes },
            &mut world.resident, &mut cache_gateway).unwrap();
        objects.drive_ordinary_output(output, output_creation.owner, CacheAction::Seal, &mut world.resident, &mut cache_gateway).unwrap();
        assert_eq!(control.prepare_retained_ordinary_private(&world.authority, active, key, Deadline::new(50, 3), workspace,
            OrdinaryPrivateSpec { canonical_slot: 2, base: 0x6900_0000, pages: 1, kind: OrdinaryPrivateKind::PrivateImage,
                security_class: shared::memory_security::MemorySecurityClass::Ordinary }), Err(KernelStatus::StalePermit));
        assert_eq!(objects.ordinary_output_creation(output), Ok(output_creation));
        assert_eq!(control.ordinary_output_page_target(&world.authority, active, key, 2, Deadline::new(50, 3)).err(), Some(KernelStatus::WrongState));
        let (_, pager) = ordinary_stack_inputs(&world, &mut control, active, key);
        // The unified layout accepts mixed kinds, but requires placements for
        // all three original backings rather than this Output-only subset.
        assert_eq!(control.prepare_retained_ordinary_initial_layout(&mut world.authority, &mut world.fault, &objects,
            active, key, &[(2, 0x6900_0000)], pager, Deadline::new(50, 3)), Err(KernelStatus::InvalidDescriptor));

        control.materialize_retained_ordinary_private_page(&world.authority, &mut world.resident, &mut gateway,
            active, key, 0, Deadline::new(50, 3)).unwrap();
        let first = control.ordinary_private_test_state(active, key, 0).unwrap();
        let first_page = first.4.unwrap();
        let first_backing = first.5.unwrap();
        let identity = |index| AnonymousResidentPageIdentity { boot_generation: active.generation(),
            operation_id: preserve.operation_id, object: mapping.binding.object, page_index: index };
        assert_eq!(world.resident.anonymous_reserved_page(identity(0)), Ok(first_page));
        assert_eq!(world.resident.source(first_page), None);
        assert_eq!(world.resident.ordinary_private_backing_for_test(first_page), None);
        let input = [0x61; 137];
        control.snapshot_ordinary_private_page_for_test(&world.authority, active, key, 0, Deadline::new(50, 3), &input).unwrap();
        let (initialize, body) = { let (sent, body) = control.ordinary_private_test_intent().unwrap(); (sent, *body) };
        assert_eq!(&body[..137], &input);
        assert!(body[137..].iter().all(|byte| *byte == 0));
        assert_eq!(initialize.payload_digest(), shared::workspace_memory_gateway::private_page_init_digest(&body));
        state.borrow_mut().lose_applied_reply = Some(A::InitializePrivatePage);
        assert!(matches!(control.drive_retained_ordinary_private_init(&world.authority, &mut world.resident,
            &mut gateway, active, key, 0, Deadline::new(50, 3)), Err(Uncertain)));
        assert_eq!(state.borrow().page(preserve.operation_id, 0).bytes, body);
        assert_eq!(state.borrow().page(preserve.operation_id, 0).initialize_nonce, Some(initialize.message_digest()));
        assert_eq!(state.borrow().applied_initializations, 1);
        assert_eq!(state.borrow().operation(preserve).initialize_cursor, 0);
        assert_eq!(control.ordinary_private_test_state(active, key, 0).unwrap().3, 0);
        assert_eq!(world.resident.anonymous_reserved_page(identity(0)), Ok(first_page));
        assert_eq!(world.resident.source(first_page), None);
        control.snapshot_ordinary_private_page_for_test(&world.authority, active, key, 0, Deadline::new(50, 3), &[0xff; 137]).unwrap();
        assert_eq!(control.ordinary_private_test_intent().unwrap(), (initialize, &body));
        assert_eq!(control.snapshot_ordinary_private_page_for_test(&world.authority, active, key, 0,
            Deadline::new(50, 3), &[0xff; 136]), Err(KernelStatus::StalePermit));
        // Another genuine Ready private slot may materialize, but cannot replace
        // the one MC snapshot while its original Init/ACK outcome is uncertain.
        control.materialize_retained_ordinary_private_page(&world.authority, &mut world.resident, &mut gateway,
            active, key, 1, Deadline::new(50, 3)).unwrap();
        let calls = state.borrow().calls.len();
        assert_eq!(control.snapshot_ordinary_private_page_for_test(&world.authority, active, key, 1,
            Deadline::new(50, 3), &[0x77; 137]), Err(KernelStatus::WouldBlock));
        assert_eq!(control.ordinary_private_test_intent().unwrap(), (initialize, &body));
        assert_eq!(state.borrow().calls.len(), calls);
        let mut completed = false;
        if close_after_unknown != Some(A::InitializePrivatePage) {
            control.drive_retained_ordinary_private_init(&world.authority, &mut world.resident, &mut gateway,
                active, key, 0, Deadline::new(50, 3)).unwrap();
            assert_eq!(state.borrow().applied_initializations, 1);
            let acknowledge = control.ordinary_private_test_intent().unwrap().0;
            assert_eq!(acknowledge.action(), A::AcknowledgePrivatePage);
            assert_eq!(acknowledge.payload_digest(), initialize.message_digest());
            state.borrow_mut().lose_applied_reply = Some(A::AcknowledgePrivatePage);
            assert!(matches!(control.drive_retained_ordinary_private_init(&world.authority, &mut world.resident,
                &mut gateway, active, key, 0, Deadline::new(50, 3)), Err(Uncertain)));
            assert!(state.borrow().page(preserve.operation_id, 0).acknowledged);
            assert_eq!(state.borrow().operation(preserve).initialize_cursor, 1);
            assert_eq!(state.borrow().applied_init_acks, 1);
            assert_eq!(control.ordinary_private_test_state(active, key, 0).unwrap().3, 0);
            assert_eq!(world.resident.anonymous_reserved_page(identity(0)), Ok(first_page));
            assert_eq!(world.resident.source(first_page), None);
            assert_eq!(world.resident.ordinary_private_backing_for_test(first_page), None);
            control.snapshot_ordinary_private_page_for_test(&world.authority, active, key, 0,
                Deadline::new(50, 3), &[0xee; 137]).unwrap();
            assert_eq!(control.ordinary_private_test_intent().unwrap(), (acknowledge, &body));
            if close_after_unknown.is_none() {
                control.drive_retained_ordinary_private_init(&world.authority, &mut world.resident, &mut gateway,
                    active, key, 0, Deadline::new(50, 3)).unwrap();
                assert_eq!(world.resident.source(first_page), Some(ResidentPageSource::OwnedInitialized));
                assert_eq!(world.resident.anonymous_page(identity(0)), Ok(first_page));
                assert!(world.resident.anonymous_reserved_page(identity(0)).is_err());
                assert_eq!(world.resident.ordinary_private_backing_for_test(first_page),
                    Some((first_backing.guest_physical_address, first_backing.lease_epoch)));
                assert_eq!(state.borrow().applied_init_acks, 1);
                control.materialize_retained_ordinary_private_page(&world.authority, &mut world.resident, &mut gateway,
                    active, key, 0, Deadline::new(50, 3)).unwrap();
                let second = control.ordinary_private_test_state(active, key, 0).unwrap();
                let second_page = second.4.unwrap();
                let second_backing = second.5.unwrap();
                assert_ne!(second_page, first_page);
                assert_ne!(second_backing.guest_physical_address, first_backing.guest_physical_address);
                assert_eq!(world.resident.anonymous_reserved_page(identity(1)), Ok(second_page));
                control.snapshot_ordinary_private_page_for_test(&world.authority, active, key, 0,
                    Deadline::new(50, 3), &[0x62; 4096]).unwrap();
                for _ in 0..2 {
                    control.drive_retained_ordinary_private_init(&world.authority, &mut world.resident, &mut gateway,
                        active, key, 0, Deadline::new(50, 3)).unwrap();
                }
                assert_eq!(world.resident.source(second_page), Some(ResidentPageSource::OwnedInitialized));
                assert_eq!(world.resident.anonymous_page(identity(1)), Ok(second_page));
                assert_eq!(world.resident.ordinary_private_backing_for_test(second_page),
                    Some((second_backing.guest_physical_address, second_backing.lease_epoch)));
                assert_eq!(control.ordinary_private_test_state(active, key, 0).unwrap().3, 2);
                assert!(control.ordinary_private_test_intent().is_none());
                assert_eq!(state.borrow().page(preserve.operation_id, 1).bytes, [0x62; 4096]);
                assert_eq!(state.borrow().operation(preserve).initialize_cursor, 2);
                assert_eq!((state.borrow().applied_initializations, state.borrow().applied_init_acks), (2, 2));
                completed = true;
            }
        }
        assert_eq!(world.authority.vm.first_4k_leaf(root), Ok(None));
        assert_eq!(world.authority.vm.query_perms(root, specs[0].base), Ok(None));
        assert_eq!(world.authority.vm.query_perms(root, specs[0].base + vm::PAGE_SIZE), Ok(None));
        if !completed {
            assert_eq!(control.retained_ordinary_creator_requires_cancel(&world.authority, active, key, Deadline::new(90, 3)), Ok(true));
            let calls = state.borrow().calls.len();
            assert!(matches!(control.drive_retained_ordinary_private_init(&world.authority, &mut world.resident,
                &mut gateway, active, key, 0, Deadline::new(90, 3)), Err(NotSent(_))));
            assert_eq!(state.borrow().calls.len(), calls);
        }
        let retained_intent = control.ordinary_private_test_intent().map(|(sent, bytes)| (sent, *bytes));
        for slot in 0..2 {
            control.begin_retained_ordinary_private_close(&world.authority, &mut world.resident, active, key, slot).unwrap();
            if slot == 0 && !completed {
                let calls = state.borrow().calls.len();
                assert!(matches!(control.drive_retained_ordinary_private_init(&world.authority, &mut world.resident,
                    &mut gateway, active, key, 0, Deadline::new(50, 3)), Err(NotSent(_))));
                assert_eq!(state.borrow().calls.len(), calls);
                let (sent, bytes) = control.ordinary_private_test_intent().unwrap();
                assert_eq!((sent, *bytes), retained_intent.unwrap());
            }
            assert_eq!(control.finish_retained_ordinary_private_close(&mut world.resident, active, key, slot), Err(KernelStatus::WouldBlock));
            let mut steps = 0;
            loop {
                let OrdinaryPrivateCleanupStep::Transaction { action, request } =
                    control.ordinary_private_cleanup_step(&world.resident, active, key, slot).unwrap() else { break; };
                let receipt = gateway.exchange_ordinary_initial_stack_cleanup(action, request).unwrap();
                control.commit_ordinary_private_cleanup_step(&world.resident, active, key, slot, receipt)
                    .unwrap_or_else(|(status, _)| panic!("consume original private cleanup: {status:?}"));
                steps += 1;
                assert!(steps <= 6);
                if slot == 0 && !completed {
                    let (sent, bytes) = control.ordinary_private_test_intent().unwrap();
                    assert_eq!((sent, *bytes), retained_intent.unwrap(), "retain the original bytes through both terminal ACKs");
                }
            }
            assert_eq!(steps, 6);
            control.finish_retained_ordinary_private_close(&mut world.resident, active, key, slot).unwrap();
            assert!(control.ordinary_private_test_intent().is_none());
            assert_eq!(state.borrow().operation(originals[slot].0).state, S::Acknowledged);
            assert_eq!(state.borrow().operation(originals[slot].1).state, S::Acknowledged);
        }
        assert_eq!(control.next_retained_ordinary_private(active, key), Ok(None));
        assert!(world.resident.anonymous_page(identity(0)).is_err());
        assert!(world.resident.anonymous_page(identity(1)).is_err());
        assert!(state.borrow().pages.iter().all(|page| page.released && page.bytes.iter().all(|byte| *byte == 0)));
        assert_eq!(state.borrow().operation(virtual_request).state, S::Acknowledged);
        objects.close_ordinary_output(output, output_creation.owner).unwrap();
        objects.drive_ordinary_output(output, output_creation.owner, CacheAction::Close, &mut world.resident, &mut cache_gateway).unwrap();
        control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 2, output).unwrap();
        let terminal = control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
            &mut world.fault, &mut world.resident).unwrap();
        assert!(matches!(terminal.phase, RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))));
        assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Ok(()));
        assert_eq!(world.authority.address_space_free_pool_pages(), pool);
        assert_eq!(world.authority.handles(active.start().process).unwrap().source_reservation_count(), 0);
    }

    #[test]
    fn private_image_applied_lost_init_and_ack_replay_original_zero_tailed_bytes_before_live() {
        run(None);
    }

    #[test]
    fn private_image_applied_lost_init_or_ack_closes_original_backing_after_la_expiry() {
        for action in [A::InitializePrivatePage, A::AcknowledgePrivatePage] {
            run(Some(action));
        }
    }

    fn commit_next_private_cleanup<const RP: usize, const RA: usize>(
        control: &mut MemoryControlAuthority,
        resident: &ResidentPageAuthority<RP, RA>,
        gateway: &mut BootResidentGatewayAdapter<Transport, 1>,
        active: ActiveMemoryControlFact,
        key: u64,
        slot: usize,
    ) -> (A, MemoryOperationRequest) {
        let OrdinaryPrivateCleanupStep::Transaction { action, request } =
            control.ordinary_private_cleanup_step(resident, active, key, slot).unwrap()
        else { panic!("the original private window still has a transaction"); };
        let receipt = gateway.exchange_ordinary_initial_stack_cleanup(action, request).unwrap();
        control.commit_ordinary_private_cleanup_step(resident, active, key, slot, receipt)
            .unwrap_or_else(|(status, _)| panic!("consume authenticated private cleanup: {status:?}"));
        (action, request)
    }

    fn installed_private_d130_case(lost_action: A, security_class: shared::memory_security::MemorySecurityClass) {
        use crate::fault::{AnonymousResidentPageIdentity, ResidentPageSource};
        use crate::objects::ObjectAuthority;
        use WorkspaceMemoryExchangeFailure::Uncertain;
        let (mut world, mut control, active, child) = fixture();
        let key = retained_validate(&world, &mut control, active, child, 501);
        let pool = world.authority.address_space_free_pool_pages();
        let table = world.authority.handles(active.start().process).unwrap().snapshot_id();
        let space = retained_begin(&mut world, &mut control, active, child, 501, key).address_space.unwrap();
        let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
        let state = Rc::new(RefCell::new(State::new()));
        let mut gateway = BootResidentGatewayAdapter::<_, 1>::for_test(Transport(state.clone()), active.generation(), 9);
        gateway.hivebase_workspace = Some(workspace);
        let specs = [OrdinaryPrivateSpec { canonical_slot: 0, base: 0x6a00_0000, pages: 2, kind: OrdinaryPrivateKind::PrivateImage,
            security_class },
            OrdinaryPrivateSpec { canonical_slot: 1, base: 0x6b00_0000, pages: 1, kind: OrdinaryPrivateKind::PrivateImage,
                security_class: shared::memory_security::MemorySecurityClass::Ordinary }];
        // The second genuine window supplies a different operation's Released proof.
        // It has no materialized RP and is never fabricated into a mapping or page.
        for spec in specs {
            control.prepare_retained_ordinary_private(&world.authority, active, key, Deadline::new(50, 3), workspace, spec).unwrap();
            for _ in 0..4 {
                control.drive_retained_ordinary_private_transaction(&world.authority, &mut gateway,
                    active, key, spec.canonical_slot, Deadline::new(50, 3)).unwrap();
            }
        }
        let original = control.ordinary_private_test_state(active, key, 0).unwrap();
        let auxiliary = control.ordinary_private_test_state(active, key, 1).unwrap();
        let (virtual_request, preserve, projected_record, _, _, _) = original;
        let record = {
            let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
            let crate::memory_control::ordinary_private::OrdinaryInitialBacking::Private(window) =
                lease.initial_backings[0].as_ref().unwrap() else { panic!() };
            *window.record()
        };
        assert_eq!(record, projected_record);
        assert_eq!(record.binding.security_class, security_class);
        let identity = |index| AnonymousResidentPageIdentity { boot_generation: active.generation(),
            operation_id: preserve.operation_id, object: record.binding.object, page_index: index };
        let mut pages = [None, None];
        for index in 0..2 {
            control.materialize_retained_ordinary_private_page(&world.authority, &mut world.resident, &mut gateway,
                active, key, 0, Deadline::new(50, 3)).unwrap();
            let materialized = control.ordinary_private_test_state(active, key, 0).unwrap();
            let page = materialized.4.unwrap();
            let backing = materialized.5.unwrap();
            let bytes = [0x81 + index as u8; 4096];
            control.snapshot_ordinary_private_page_for_test(&world.authority, active, key, 0,
                Deadline::new(50, 3), &bytes).unwrap();
            for _ in 0..2 {
                control.drive_retained_ordinary_private_init(&world.authority, &mut world.resident,
                    &mut gateway, active, key, 0, Deadline::new(50, 3)).unwrap();
            }
            assert_eq!(world.resident.source(page), Some(ResidentPageSource::OwnedInitialized));
            assert_eq!(world.resident.anonymous_materialization_page(identity(index as u64)), Ok(page));
            assert_eq!(world.resident.ordinary_private_backing_for_test(page),
                Some((backing.guest_physical_address, backing.lease_epoch)));
            assert_eq!(state.borrow().page(preserve.operation_id, index as u64).bytes, bytes);
            // This is identity reconstruction from the actual acknowledged backing. The
            // original install gate below independently verifies its live claims and MAC.
            pages[index] = Some(vm::ResolvedResidentPage::new(page, backing.guest_physical_address).unwrap());
        }
        let resolved = [pages[0].unwrap(), pages[1].unwrap()];
        assert!(control.ordinary_private_test_intent().is_none());
        let initialized_window = control.ordinary_private_test_state(active, key, 0).unwrap();
        let owner = world.authority.ordinary_initial_view_owner(
            control.retained_ordinary_creator_lease_mut(active, key).unwrap(), key).unwrap();
        {
            let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
            assert_eq!(lease.ordinary_private_preserve_released(0).err(), Some(KernelStatus::WouldBlock));
        }

        // Internal mechanism fixture: original mapping/view/VM/claims APIs install
        // genuine initialized pages. This does not stand in for a mixed loader batch.
        let mapping_slot = world.authority.reserve_initial_mapping_slot(
            control.retained_ordinary_creator_lease_mut(active, key).unwrap().address_space_object(), 0).unwrap();
        let root = mapping_slot.root();
        world.authority.preflight_initial_mapping_record(&mapping_slot, record).unwrap();
        let perms = vm::PagePerms { read: true, write: true, execute: false };
        let mut leaves = [None, None];
        for index in 0..2 {
            leaves[index] = Some(world.authority.reserve_initial_mapping_leaf(&mapping_slot,
                record.base + index as u64 * vm::PAGE_SIZE, resolved[index].resident_id(), perms).unwrap());
        }
        let (_, pager) = ordinary_stack_inputs(&world, &mut control, active, key);
        let views = world.fault.prepare_initial_views(space, InitialPagerMode::ServicePager(pager),
            &[KernelMappingView::from_initial_record(record, MappingViewState::Active)]).unwrap();
        let mapping = world.authority.commit_initial_mapping_record(mapping_slot, record);
        for index in 0..2 {
            let gva = record.base + index as u64 * vm::PAGE_SIZE;
            world.authority.preflight_initial_mapping_page(&mapping, gva).unwrap();
            world.authority.commit_initial_mapping_page_prepared(&mapping, gva);
        }
        let views = world.fault.commit_initial_views(views);
        world.fault.retain_ordinary_initial_views(views, owner)
            .unwrap_or_else(|(status, _)| panic!("retain actual Private views: {status:?}"));
        let custody = world.fault.ordinary_creator_views_custody(owner).unwrap();
        let view = world.fault.initial_views_custody_view(&custody, record.id).unwrap();
        let mut installs = [None, None];
        let mut maps = [None, None];
        for index in 0..2 {
            let gva = record.base + index as u64 * vm::PAGE_SIZE;
            let prepared = world.resident.prepare_initial_install(resolved[index], space, record, view, gva).unwrap();
            assert_eq!(prepared.resolved(), resolved[index]);
            assert!(!prepared.requires_zero(), "InitAck established the existing initialized bytes");
            installs[index] = Some(prepared);
            maps[index] = Some(world.authority.bind_initial_mapping_leaf(leaves[index].take().unwrap(), resolved[index])
                .unwrap_or_else(|(status, _)| panic!("bind genuine Private leaf: {status:?}")));
        }
        for index in 0..2 {
            assert_eq!(world.authority.vm.query_perms(root, record.base + index * vm::PAGE_SIZE), Ok(None));
        }
        for index in 0..2 {
            let gva = record.base + index as u64 * vm::PAGE_SIZE;
            world.resident.commit_fault_install(installs[index].take().unwrap());
            world.authority.commit_initial_prepared_page_map(maps[index].take().unwrap());
            world.authority.commit_initial_mapping_page_live(&mapping, gva);
        }
        world.authority.finish_initial_mapping(mapping);
        for index in 0..2 {
            let gva = record.base + index as u64 * vm::PAGE_SIZE;
            assert_eq!(world.authority.vm.query_perms(root, gva), Ok(Some(perms)));
            assert_eq!(world.authority.vm.query_resident(root, gva), Ok(Some(resolved[index].resident_id())));
        }
        assert_eq!(control.retained_ordinary_creator_requires_cancel(&world.authority, active, key,
            Deadline::new(90, 3)), Ok(true));
        let calls = state.borrow().calls.len();
        let mut objects = ObjectAuthority::<1, 480>::new();
        let detached = control.detach_retained_ordinary_creator_with_outputs(&mut world.authority, &mut objects,
            active, key, &mut world.fault, &mut world.resident).unwrap();
        assert!(matches!(detached.phase, RetainedOrdinaryCreatorPhase::Created(
            OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: 2 })));
        for index in 0..2 {
            assert_eq!(world.authority.vm.query_perms(root, record.base + index as u64 * vm::PAGE_SIZE), Ok(None));
            assert_eq!(world.resident.anonymous_page(identity(index as u64)), Ok(resolved[index].resident_id()));
            assert_eq!(world.resident.closed_anonymous_page(identity(index as u64)), Err(KernelStatus::WouldBlock));
        }
        assert_eq!(state.borrow().calls.len(), calls, "D130 does not manufacture an HS terminal result");
        for slot in 0..2 {
            control.begin_retained_ordinary_private_close(&world.authority, &mut world.resident, active, key, slot).unwrap();
            assert_eq!(commit_next_private_cleanup(&mut control, &world.resident, &mut gateway, active, key, slot).0, A::Prepare);
        }
        assert_eq!(commit_next_private_cleanup(&mut control, &world.resident, &mut gateway, active, key, 1),
            (A::Release, auxiliary.1));
        let OrdinaryPrivateCleanupStep::Transaction { action, request } =
            control.ordinary_private_cleanup_step(&world.resident, active, key, 0).unwrap() else { panic!() };
        assert_eq!((action, request), (A::Release, preserve));
        if lost_action == A::Release {
            state.borrow_mut().lose_applied_reply = Some(A::Release);
            assert!(matches!(gateway.exchange_ordinary_initial_stack_cleanup(action, request), Err(Uncertain)));
            assert_eq!(state.borrow().operation(preserve).state, S::Released);
            let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
            assert_eq!(lease.ordinary_private_preserve_released(0).err(), Some(KernelStatus::WouldBlock));
            assert_eq!(world.authority.ordinary_creator_progress(lease),
                Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: 2 }));
            for index in 0..2 {
                assert_eq!(world.resident.anonymous_page(identity(index as u64)), Ok(resolved[index].resident_id()));
                assert_eq!(world.resident.closed_anonymous_page(identity(index as u64)), Err(KernelStatus::WouldBlock));
            }
            assert_eq!(control.ordinary_private_test_state(active, key, 0), Ok(initialized_window));
            assert!(control.ordinary_private_test_intent().is_none());
        }
        assert_eq!(commit_next_private_cleanup(&mut control, &world.resident, &mut gateway, active, key, 0),
            (A::Release, preserve));
        assert!(control.retained_ordinary_creator_lease_mut(active, key.wrapping_add(1)).is_err());
        {
            let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
            let wrong_window = lease.ordinary_private_preserve_released(1).unwrap();
            assert_ne!(wrong_window.request().operation_id, preserve.operation_id);
            assert!(world.authority.commit_ordinary_private_preserve_release(lease, &mut world.resident,
                resolved[0].resident_id(), &wrong_window).is_err());
            let released = lease.ordinary_private_preserve_released(0).unwrap();
            assert_eq!(released.owner(), owner);
            assert_eq!(released.mapping(), record);
            assert_eq!(released.request(), preserve);
            let cursor = world.authority.next_ordinary_creator_scrub(lease, &world.resident).unwrap().unwrap().page();
            let later = resolved.iter().find(|page| page.resident_id() != cursor).unwrap().resident_id();
            assert_eq!(world.authority.commit_ordinary_private_preserve_release(lease, &mut world.resident,
                later, &released), Err(KernelStatus::OperationDenied));
            assert_eq!(world.authority.ordinary_creator_progress(lease),
                Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: 2 }));
            for index in 0..2 {
                assert_eq!(world.resident.anonymous_page(identity(index as u64)), Ok(resolved[index].resident_id()));
                assert_eq!(world.resident.closed_anonymous_page(identity(index as u64)), Err(KernelStatus::WouldBlock));
            }
        }
        for ordinal in 0..2 {
            let closed_page;
            {
                let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
                let released = lease.ordinary_private_preserve_released(0).unwrap();
                closed_page = world.authority.next_ordinary_creator_scrub(lease, &world.resident).unwrap().unwrap().page();
                assert_eq!(world.authority.ordinary_creator_private_release_slot(lease, &world.resident,
                    closed_page), Ok(Some(0)));
                let index = resolved.iter().position(|page| page.resident_id() == closed_page).unwrap();
                world.authority.commit_ordinary_private_preserve_release(lease, &mut world.resident, closed_page, &released).unwrap();
                assert_eq!(world.resident.closed_anonymous_page(identity(index as u64)), Ok(closed_page));
                assert_eq!(world.resident.anonymous_page(identity(index as u64)), Ok(closed_page), "D130 retains the original RP generation");
                assert_eq!(world.resident.anonymous_materialization_page(identity(index as u64)), Err(KernelStatus::WouldBlock));
                assert!(world.authority.commit_ordinary_private_preserve_release(lease, &mut world.resident,
                    closed_page, &released).is_err());
                assert_eq!(world.authority.ordinary_creator_progress(lease),
                    Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: 1 - ordinal }));
            }
            if ordinal == 0 {
                let before = state.borrow().calls.len();
                assert_eq!(control.ordinary_private_cleanup_step(&world.resident, active, key, 0).err(), Some(KernelStatus::WouldBlock));
                assert_eq!(state.borrow().calls.len(), before, "the original ACK gate waits for the last detached page");
            }
        }
        assert_eq!(control.finish_retained_ordinary_private_close(&mut world.resident, active, key, 0), Err(KernelStatus::WouldBlock));
        if lost_action == A::Acknowledge {
            let OrdinaryPrivateCleanupStep::Transaction { action, request } =
                control.ordinary_private_cleanup_step(&world.resident, active, key, 0).unwrap() else { panic!() };
            assert_eq!((action, request), (A::Acknowledge, preserve));
            state.borrow_mut().lose_applied_reply = Some(A::Acknowledge);
            assert!(matches!(gateway.exchange_ordinary_initial_stack_cleanup(action, request), Err(Uncertain)));
            assert_eq!(state.borrow().operation(preserve).state, S::Acknowledged);
            assert_eq!(control.finish_retained_ordinary_private_close(&mut world.resident, active, key, 0), Err(KernelStatus::WouldBlock));
            assert_eq!(control.ordinary_private_test_state(active, key, 0), Ok(initialized_window));
            assert!(control.ordinary_private_test_intent().is_none());
            let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
            assert_eq!(lease.ordinary_private_preserve_released(0).unwrap().owner(), owner);
            for index in 0..2 {
                assert_eq!(world.resident.closed_anonymous_page(identity(index as u64)), Ok(resolved[index].resident_id()));
            }
        }
        assert_eq!(control.acknowledge_retained_ordinary_creator(active, key), Err(KernelStatus::WouldBlock));
        for slot in 0..2 {
            while matches!(control.ordinary_private_cleanup_step(&world.resident, active, key, slot).unwrap(),
                OrdinaryPrivateCleanupStep::Transaction { .. }) {
                commit_next_private_cleanup(&mut control, &world.resident, &mut gateway, active, key, slot);
            }
            control.finish_retained_ordinary_private_close(&mut world.resident, active, key, slot).unwrap();
        }
        assert_eq!(control.next_retained_ordinary_private(active, key), Ok(None));
        for index in 0..2 {
            assert!(world.resident.anonymous_page(identity(index)).is_err());
        }
        for request in [virtual_request, preserve, auxiliary.0, auxiliary.1] {
            assert_eq!(state.borrow().operation(request).state, S::Acknowledged);
        }
        assert!(state.borrow().pages.iter().all(|page| page.released && page.bytes == [0; 4096]));
        assert!(control.ordinary_private_test_intent().is_none());
        let terminal = control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
            &mut world.fault, &mut world.resident).unwrap();
        assert!(matches!(terminal.phase, RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))));
        control.acknowledge_retained_ordinary_creator(active, key).unwrap();
        assert_eq!(world.authority.address_space_free_pool_pages(), pool);
        assert_eq!(world.authority.handles(active.start().process).unwrap().snapshot_id(), table);
        assert_eq!(world.authority.handles(active.start().process).unwrap().source_reservation_count(), 0);
    }

    #[test]
    fn installed_private_two_page_d130_waits_for_known_release_and_accounts_before_original_ack() {
        installed_private_d130_case(A::Release, shared::memory_security::MemorySecurityClass::Ordinary);
    }

    #[test]
    fn installed_private_two_page_d130_keeps_closing_ids_across_applied_lost_terminal_ack() {
        installed_private_d130_case(A::Acknowledge, shared::memory_security::MemorySecurityClass::Ordinary);
    }

    #[test]
    fn installed_secret_private_pages_keep_class_through_real_install_scrub_and_original_ack() {
        installed_private_d130_case(A::Release, shared::memory_security::MemorySecurityClass::SystemSecret);
    }

    fn retained_mixed_initial_layout_case(cancel_prefix: bool, exhaust_tables: bool) {
        use crate::fault::{AnonymousResidentPageIdentity, ResidentPageSource};
        use crate::objects::{ObjectAuthority, SealedCacheAction as CacheAction};
        use shared::startup_abi::{StartupDataView, STARTUP_ABI_REVISION, STARTUP_ARG_RECORD_BYTES,
            STARTUP_DATA_FLAG_NO_ENVIRONMENT, STARTUP_DATA_HEADER_BYTES, STARTUP_DATA_MAGIC};
        let (mut world, mut control, active, child) = fixture();
        let assembler = world.owner();
        let key = retained_validate(&world, &mut control, active, child, 501);
        let pool = world.authority.address_space_free_pool_pages();
        let leaf_capacity = world.authority.vm.free_leaf_attachments();
        let abort_prefix = cancel_prefix || exhaust_tables;
        let table = world.authority.handles(active.start().process).unwrap().snapshot_id();
        let space = retained_begin(&mut world, &mut control, active, child, 501, key).address_space.unwrap();
        let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
        let state = Rc::new(RefCell::new(State::new()));
        let mut private_gateway = BootResidentGatewayAdapter::<_, 1>::for_test(
            Transport(state.clone()), active.generation(), 9);
        private_gateway.hivebase_workspace = Some(workspace);
        let (mut output_gateway, physical) = crate::objects::source_death_fixture_gateway(active.generation(), workspace);
        physical.borrow_mut().unique_operation_backing = true;
        let mut objects = ObjectAuthority::<3, 480>::new();
        // Canonical order is entry, StartupData, image, zero, stack. Stack's low
        // guard is the first page of the exact window used by the seal below.
        let bases = [0x7100_0000, 0x7200_0000, 0x7300_0000,
            if exhaust_tables { 0x7320_0000 } else { 0x7400_0000 }, 0x7000_1000];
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
        let owner = creations[0].unwrap().owner;
        let (_, pager) = ordinary_stack_inputs(&world, &mut control, active, key);
        let AddressSpaceSlot::Building { root, .. } = world.authority.address_spaces[space.slot as usize] else { panic!() };
        let hs_calls = (physical.borrow().calls.len(), state.borrow().calls.len());
        let namespace = control.prepare_ordinary_output_namespace(active, workspace, 1, false).unwrap();
        let placements = [(0, bases[0]), (1, bases[1]), (2, bases[2]), (3, bases[3]), (4, bases[4])];
        let mut wrong_placement = placements;
        wrong_placement[2].1 += vm::PAGE_SIZE;
        assert!(control.prepare_retained_ordinary_initial_layout(&mut world.authority, &mut world.fault, &objects,
            active, key, &wrong_placement, pager, Deadline::new(50, 3)).is_err());
        assert_eq!(world.resident.retained_initial_install_count(space), Ok(0));
        assert_eq!(world.authority.vm.for_each_retained_resident_leaf(root, &mut |_, _| Ok(())), Ok(0));
        for _ in 0..2 {
            control.prepare_retained_ordinary_initial_layout(&mut world.authority, &mut world.fault, &objects,
                active, key, &placements, pager, Deadline::new(50, 3)).unwrap();
        }
        let mut records = [None; MAX_LAYOUT_MAPPINGS];
        let AddressSpaceSlot::Building { initial_reservations, .. } =
            &world.authority.address_spaces[space.slot as usize] else { panic!() };
        for slot in 0..5 {
            let InitialMappingReservation::RetainedPrepared { record, .. } = initial_reservations[slot] else { panic!() };
            records[slot] = Some(record);
        }
        for slot in 0..4 {
            assert!(records[slot].unwrap().id.raw() > records[slot + 1].unwrap().id.raw());
        }
        assert!(records[0].unwrap().execute && !records[0].unwrap().write);
        assert!(!records[1].unwrap().execute && !records[1].unwrap().write);
        for slot in 2..5 {
            assert!(records[slot].unwrap().read && records[slot].unwrap().write && !records[slot].unwrap().execute);
        }
        assert_eq!(records[4].unwrap().binding.kind, MappingObjectKind::Stack);
        assert_eq!(records[4].unwrap().guard_low_size, vm::PAGE_SIZE);
        assert_eq!(records[4].unwrap().guard_high_size, vm::PAGE_SIZE);
        let custody = world.fault.retained_ordinary_initial_views(owner).unwrap();
        let initial_views = world.fault.preflight_initial_views_rollback(space, &custody, None).unwrap();
        assert_eq!(initial_views.count, 5);
        for slot in 0..5 {
            let record = records[slot].unwrap();
            let view = world.fault.initial_views_custody_view(&custody, record.id).unwrap();
            assert!(view.matches_record(record));
            if slot != 0 {
                let previous = world.fault.initial_views_custody_view(&custody, records[slot - 1].unwrap().id).unwrap();
                assert!(view.epoch < previous.epoch);
            }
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
        for slot in [4, 0, 2] {
            for _ in 0..2 {
                control.prepare_retained_ordinary_initial_layout_page(&mut world.authority, &world.fault,
                    &mut world.resident, &objects, active, key, slot, 0, Deadline::new(50, 3)).unwrap();
            }
        }
        assert_eq!(world.resident.retained_initial_install_count(space), Ok(3));
        assert_eq!(world.authority.vm.for_each_retained_resident_leaf(root, &mut |_, _| Ok(())), Ok(3));
        assert_eq!(control.seal_retained_ordinary_initial_layout(&mut world.authority, &world.fault,
            &mut world.resident, &objects, active, key, seal, Deadline::new(50, 3)), Err(KernelStatus::WouldBlock));
        for base in bases {
            assert_eq!(world.authority.vm.query_perms(root, base), Ok(None));
        }
        let mut pressure_roots = Vec::new();
        if exhaust_tables {
            // The fifth page is genuine ZeroedPrivate and needs a new L0 table.
            // Its original RP install is prepared before the VM pool failure.
            assert_eq!(bases[3] & ((1 << 21) - 1), 0);
            assert_eq!(bases[3] >> 30, bases[2] >> 30);
            assert!(bases.iter().enumerate().all(|(slot, base)| slot == 3 || base >> 21 != bases[3] >> 21));
            control.prepare_retained_ordinary_initial_layout_page(&mut world.authority, &world.fault,
                &mut world.resident, &objects, active, key, 1, 0, Deadline::new(50, 3)).unwrap();
            let failed_window = control.ordinary_private_test_state(active, key, 3).unwrap();
            let failed_identity = control.retained_ordinary_creator_lease_mut(active, key).unwrap()
                .ordinary_private_identity(3, 0).unwrap();
            let failed_page = resolved[3].resident_id();
            let install_before = world.resident.authorize_install(failed_page).unwrap();
            let leaves_before = world.authority.vm.free_leaf_attachments();
            assert!(leaves_before > 0, "leaf attachment capacity must not cause this failure");
            let available_tables = world.authority.vm.free_pages();
            assert!(available_tables > 0);
            for _ in 0..available_tables {
                pressure_roots.push(world.authority.vm.alloc_root().unwrap());
            }
            assert_eq!(world.authority.vm.free_pages(), 0);
            // A second real attempt also fails at VM capacity. The exact original
            // authorization survives both abort_fault_install compensations.
            for _ in 0..2 {
                assert_eq!(control.prepare_retained_ordinary_initial_layout_page(&mut world.authority, &world.fault,
                    &mut world.resident, &objects, active, key, 3, 0, Deadline::new(50, 3)), Err(KernelStatus::ResourceExhausted));
                assert_eq!(world.authority.vm.free_pages(), 0);
                assert_eq!(world.authority.vm.free_leaf_attachments(), leaves_before);
                assert_eq!(world.resident.retained_initial_install_count(space), Ok(4));
                assert_eq!(world.authority.vm.for_each_retained_resident_leaf(root, &mut |gva, page| {
                    let slot = bases.iter().position(|base| *base == gva).unwrap();
                    assert_ne!(slot, 3);
                    assert_eq!(page, resolved[slot].resident_id());
                    Ok(())
                }), Ok(4));
                assert_eq!(world.resident.authorize_install(failed_page), Ok(install_before),
                    "the original claims/MAC/epoch gate requires Idle after compensation");
                assert_eq!(world.resident.anonymous_page(failed_identity), Ok(failed_page));
                assert_eq!(world.resident.anonymous_materialization_page(failed_identity), Ok(failed_page));
                assert_eq!(world.resident.source(failed_page), Some(ResidentPageSource::OwnedInitialized));
                let backing = state.borrow().page(private_requests[3].unwrap().1.operation_id, 0).backing;
                assert_eq!(world.resident.ordinary_private_backing_for_test(failed_page),
                    Some((resolved[3].gpa_for_authority(), backing.lease_epoch)));
                assert_eq!(control.ordinary_private_test_state(active, key, 3), Ok(failed_window));
                let AddressSpaceSlot::Building { initial_reservations, .. } =
                    &world.authority.address_spaces[space.slot as usize] else { panic!() };
                for slot in 0..5 {
                    assert!(matches!(initial_reservations[slot], InitialMappingReservation::RetainedPrepared {
                        record, expected_pages: 1, prepared_pages, committed_pages: 0,
                    } if record == records[slot].unwrap() && prepared_pages == u32::from(slot != 3)));
                    assert_eq!(world.authority.vm.query_perms(root, bases[slot]), Ok(None));
                }
                let unchanged = control.prepare_ordinary_output_namespace(active, workspace, 1, false).unwrap();
                assert_eq!(unchanged.virtual_reservation(), namespace.virtual_reservation());
                assert_eq!(unchanged.backing(), namespace.backing());
                assert_eq!(unchanged.security_scope(), namespace.security_scope());
                assert_eq!(world.fault.preflight_initial_views_rollback(space, &custody, None), Ok(initial_views));
                assert_eq!((physical.borrow().calls.len(), state.borrow().calls.len()), hs_calls);
                for slot in 0..2 {
                    assert_eq!(objects.ordinary_output_creation(ids[slot].unwrap()), Ok(creations[slot].unwrap()));
                }
            }
        } else if abort_prefix {
            assert_eq!(control.retained_ordinary_creator_requires_cancel(&world.authority, active, key,
                Deadline::new(90, 3)), Ok(true));
            assert!(control.prepare_retained_ordinary_initial_layout_page(&mut world.authority, &world.fault,
                &mut world.resident, &objects, active, key, 1, 0, Deadline::new(90, 3)).is_err());
            assert_eq!(world.resident.retained_initial_install_count(space), Ok(3));
        } else {
            for slot in [1, 3] {
                control.prepare_retained_ordinary_initial_layout_page(&mut world.authority, &world.fault,
                    &mut world.resident, &objects, active, key, slot, 0, Deadline::new(50, 3)).unwrap();
            }
            let mut bad_startup = seal;
            bad_startup.startup_mapping = Some(records[0].unwrap().id);
            let mut bad_startup_range = seal;
            bad_startup_range.startup_data_offset = vm::PAGE_SIZE as u32;
            let mut bad_window = seal;
            bad_window.layout_window_end = bases[3];
            let mut bad_guard_window = seal;
            bad_guard_window.layout_window_start = bases[4];
            let mut bad_digest = seal;
            bad_digest.mapping_set_digest[0] ^= 1;
            // These are the original seal's record/field checks, not a claim that
            // Kernel has decoded StartupData's physical application input bytes.
            for bad in [bad_startup, bad_startup_range, bad_window, bad_guard_window, bad_digest] {
                assert_eq!(control.seal_retained_ordinary_initial_layout(&mut world.authority, &world.fault,
                    &mut world.resident, &objects, active, key, bad, Deadline::new(50, 3)), Err(KernelStatus::InvalidDescriptor));
                assert_eq!(world.resident.retained_initial_install_count(space), Ok(5));
                assert_eq!(world.authority.vm.for_each_retained_resident_leaf(root, &mut |_, _| Ok(())), Ok(5));
                for base in bases {
                    assert_eq!(world.authority.vm.query_perms(root, base), Ok(None));
                }
                assert_eq!((physical.borrow().calls.len(), state.borrow().calls.len()), hs_calls);
                let unchanged = control.prepare_ordinary_output_namespace(active, workspace, 1, false).unwrap();
                assert_eq!(unchanged.virtual_reservation(), namespace.virtual_reservation());
                assert_eq!(unchanged.backing(), namespace.backing());
                assert_eq!(unchanged.security_scope(), namespace.security_scope());
                for slot in 0..2 {
                    assert_eq!(objects.ordinary_output_creation(ids[slot].unwrap()), Ok(creations[slot].unwrap()));
                }
            }
            let object = control.retained_ordinary_creator_lease_mut(active, key).unwrap().address_space_object();
            assert_eq!(control.seal_retained_ordinary_initial_layout(&mut world.authority, &world.fault,
                &mut world.resident, &objects, active, key, seal, Deadline::new(50, 3)), Ok(object));
            assert_eq!(world.authority.address_space_phase(object), Ok(AddressSpacePhase::InitialLayoutSealed));
            assert!(matches!(control.query_retained_ordinary_creator(&world.authority, active, key).unwrap().phase,
                RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::Unbound)));
            for slot in 0..5 {
                let perms = vm::PagePerms { read: true, write: slot >= 2, execute: slot == 0 };
                assert_eq!(world.authority.vm.query_perms(root, bases[slot]), Ok(Some(perms)));
                assert_eq!(world.authority.vm.query_resident(root, bases[slot]), Ok(Some(resolved[slot].resident_id())));
            }
        }
        assert_eq!(world.authority.vm.query_perms(root, bases[4] - vm::PAGE_SIZE), Ok(None));
        assert_eq!(world.authority.vm.query_perms(root, bases[4] + vm::PAGE_SIZE), Ok(None));
        assert_eq!((physical.borrow().calls.len(), state.borrow().calls.len()), hs_calls);
        if exhaust_tables {
            assert_eq!(world.authority.vm.free_pages(), 0, "cancel must unwind while the actual table pool is still full");
        }
        let detached = control.detach_retained_ordinary_creator_with_outputs(&mut world.authority, &mut objects,
            active, key, &mut world.fault, &mut world.resident).unwrap();
        let total = if abort_prefix { 0 } else { 5 };
        assert!(matches!(detached.phase, RetainedOrdinaryCreatorPhase::Created(
            OrdinaryCreatorProgress::AwaitingScrub { remaining_pages }) if remaining_pages == total));
        assert_eq!(world.resident.retained_initial_install_count(space), Ok(0));
        assert_eq!(world.authority.vm.for_each_retained_resident_leaf(root, &mut |_, _| Ok(())), Ok(0));
        if exhaust_tables {
            assert!(world.authority.vm.free_pages() > 0, "original prepared paths were refunded with pressure roots still owned");
            assert_eq!(world.authority.vm.free_leaf_attachments(), leaf_capacity);
        }
        for base in bases {
            assert_eq!(world.authority.vm.query_perms(root, base), Ok(None));
        }
        assert_eq!((physical.borrow().calls.len(), state.borrow().calls.len()), hs_calls);
        for slot in 2..5 {
            assert_eq!(state.borrow().page(private_requests[slot].unwrap().1.operation_id, 0).bytes,
                private_bodies[slot].unwrap(), "original D130/abort does not replace authenticated initialized bytes");
        }
        let mut finished = [false; 5];
        for ordinal in 0..5 {
            let slot = if abort_prefix { [4, 3, 2, 1, 0][ordinal] } else {
                let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
                let page = world.authority.next_ordinary_creator_scrub(lease, &world.resident).unwrap().unwrap().page();
                resolved.iter().position(|resolved| resolved.resident_id() == page).unwrap()
            };
            assert!(!finished[slot]);
            if slot < 2 {
                let id = ids[slot].unwrap();
                let creation = creations[slot].unwrap();
                objects.release_ordinary_output_cache(id, creation.owner, &mut world.resident, &mut output_gateway).unwrap();
                if !abort_prefix {
                    let released = objects.released_ordinary_output(id, creation.owner).unwrap();
                    let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
                    assert_eq!(world.authority.ordinary_creator_private_release_slot(lease, &world.resident,
                        resolved[slot].resident_id()), Ok(None));
                    world.authority.commit_ordinary_output_cache_release(lease, &mut world.resident,
                        resolved[slot].resident_id(), &released).unwrap();
                }
                objects.drive_ordinary_output(id, creation.owner, CacheAction::Close,
                    &mut world.resident, &mut output_gateway).unwrap();
                control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, slot, id).unwrap();
            } else {
                control.begin_retained_ordinary_private_close(&world.authority, &mut world.resident, active, key, slot).unwrap();
                assert_eq!(commit_next_private_cleanup(&mut control, &world.resident, &mut private_gateway,
                    active, key, slot).0, A::Prepare);
                assert_eq!(commit_next_private_cleanup(&mut control, &world.resident, &mut private_gateway,
                    active, key, slot), (A::Release, private_requests[slot].unwrap().1));
                if !abort_prefix {
                    let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
                    assert_eq!(world.authority.ordinary_creator_private_release_slot(lease, &world.resident,
                        resolved[slot].resident_id()), Ok(Some(slot)));
                    let released = lease.ordinary_private_preserve_released(slot).unwrap();
                    world.authority.commit_ordinary_private_preserve_release(lease, &mut world.resident,
                        resolved[slot].resident_id(), &released).unwrap();
                    let identity = AnonymousResidentPageIdentity { boot_generation: active.generation(),
                        operation_id: private_requests[slot].unwrap().1.operation_id,
                        object: records[slot].unwrap().binding.object, page_index: 0 };
                    assert_eq!(world.resident.closed_anonymous_page(identity), Ok(resolved[slot].resident_id()));
                }
                while matches!(control.ordinary_private_cleanup_step(&world.resident, active, key, slot).unwrap(),
                    OrdinaryPrivateCleanupStep::Transaction { .. }) {
                    commit_next_private_cleanup(&mut control, &world.resident, &mut private_gateway, active, key, slot);
                }
                control.finish_retained_ordinary_private_close(&mut world.resident, active, key, slot).unwrap();
            }
            finished[slot] = true;
            let lease = control.retained_ordinary_creator_lease_mut(active, key).unwrap();
            assert_eq!(world.authority.ordinary_creator_progress(lease),
                Ok(OrdinaryCreatorProgress::AwaitingScrub { remaining_pages: if abort_prefix { 0 } else { 4 - ordinal as u32 } }));
        }
        assert_eq!(control.next_retained_ordinary_private(active, key), Ok(None));
        assert_eq!(control.next_retained_ordinary_output(&world.authority, &objects, active, key), Ok(None));
        assert!(objects.source_generation_complete(active.generation().raw()));
        assert!(state.borrow().pages.iter().all(|page| page.released && page.bytes == [0; 4096]));
        for slot in 2..5 {
            for request in [private_requests[slot].unwrap().0, private_requests[slot].unwrap().1] {
                assert_eq!(state.borrow().operation(request).state, S::Acknowledged);
            }
            let identity = AnonymousResidentPageIdentity { boot_generation: active.generation(),
                operation_id: private_requests[slot].unwrap().1.operation_id,
                object: records[slot].unwrap().binding.object, page_index: 0 };
            assert!(world.resident.anonymous_page(identity).is_err());
        }
        let terminal = control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
            &mut world.fault, &mut world.resident).unwrap();
        assert!(matches!(terminal.phase, RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))));
        control.acknowledge_retained_ordinary_creator(active, key).unwrap();
        assert_eq!(world.authority.address_space_free_pool_pages() + pressure_roots.len(), pool);
        for root in pressure_roots.into_iter().rev() {
            world.authority.vm.free_root(root).unwrap();
        }
        assert_eq!(world.authority.address_space_free_pool_pages(), pool);
        assert_eq!(world.authority.vm.free_leaf_attachments(), leaf_capacity);
        assert_eq!(world.authority.handles(active.start().process).unwrap().snapshot_id(), table);
        assert_eq!(world.authority.handles(active.start().process).unwrap().source_reservation_count(), 0);
    }

    #[test]
    fn retained_mixed_initial_layout_seals_all_four_backing_classes_before_first_pte_then_original_d130() {
        retained_mixed_initial_layout_case(false, false);
    }

    #[test]
    fn retained_mixed_initial_layout_expired_partial_prepare_aborts_original_rp_vm_views_before_close() {
        retained_mixed_initial_layout_case(true, false);
    }

    #[test]
    fn retained_mixed_initial_layout_private_vm_capacity_failure_refunds_real_install_and_prefix() {
        retained_mixed_initial_layout_case(false, true);
    }

    #[test]
    fn ordinary_initial_page_single_intent_replays_output_bytes_and_retains_cancel_body_until_exact_retirement() {
        use crate::fault::{AnonymousResidentPageIdentity, ResidentPageSource};
        use crate::objects::{ObjectAuthority, SealedCacheAction as CacheAction};
        use WorkspaceMemoryExchangeFailure::{NotSent, Uncertain};
        let (mut world, mut control, active, child) = fixture();
        let assembler = world.owner();
        let key = retained_validate(&world, &mut control, active, child, 501);
        let pool = world.authority.address_space_free_pool_pages();
        let table = world.authority.handles(active.start().process).unwrap().snapshot_id();
        let space = retained_begin(&mut world, &mut control, active, child, 501, key).address_space.unwrap();
        let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
        let (mut gateway, physical) = crate::objects::source_death_fixture_gateway(active.generation(), workspace);
        physical.borrow_mut().unique_operation_backing = true;
        let mut objects = ObjectAuthority::<2, 480>::new();
        let bodies = [[0xa1; 4096], [0xa2; 4096]];
        let mut ids = [None, None];
        let mut creations = [None, None];
        for slot in 0..2 {
            let spec = crate::memory_control::ordinary_output::OrdinaryOutputSpec {
                canonical_slot: slot, ..retained_output_page_spec(&bodies[slot])
            };
            let id = control.prepare_retained_ordinary_output(&world.authority, &mut objects, active, key,
                assembler, child, LaunchOperationId::new(501).unwrap(), Deadline::new(50, 3), workspace, spec).unwrap();
            let creation = objects.ordinary_output_creation(id).unwrap();
            objects.drive_ordinary_output(id, creation.owner, CacheAction::Provision, &mut world.resident, &mut gateway).unwrap();
            control.settle_ordinary_output_prepare_barrier(&objects, id).unwrap();
            ids[slot] = Some(id);
            creations[slot] = Some(creation);
        }
        let ids = ids.map(Option::unwrap);
        let creations = creations.map(Option::unwrap);
        let private_state = Rc::new(RefCell::new(State::new()));
        let mut private_gateway = BootResidentGatewayAdapter::<_, 1>::for_test(
            Transport(private_state.clone()), active.generation(), 9);
        private_gateway.hivebase_workspace = Some(workspace);
        control.prepare_retained_ordinary_private(&world.authority, active, key, Deadline::new(50, 3), workspace,
            OrdinaryPrivateSpec { canonical_slot: 2, base: 0x6c00_0000, pages: 1, kind: OrdinaryPrivateKind::PrivateImage,
                security_class: shared::memory_security::MemorySecurityClass::Ordinary }).unwrap();
        for _ in 0..4 {
            control.drive_retained_ordinary_private_transaction(&world.authority, &mut private_gateway,
                active, key, 2, Deadline::new(50, 3)).unwrap();
        }
        control.materialize_retained_ordinary_private_page(&world.authority, &mut world.resident, &mut private_gateway,
            active, key, 2, Deadline::new(50, 3)).unwrap();
        let private = control.ordinary_private_test_state(active, key, 2).unwrap();
        let private_page = private.4.unwrap();
        let private_identity = AnonymousResidentPageIdentity { boot_generation: active.generation(),
            operation_id: private.1.operation_id, object: private.2.binding.object, page_index: 0 };
        let namespace = control.prepare_ordinary_output_namespace(active, workspace, 1, false).unwrap();
        let assert_output_body = |control: &MemoryControlAuthority, slot: usize| {
            let (intent, bytes) = control.ordinary_output_test_intent();
            assert_eq!(intent, Some((ids[slot], slot, 0, 0x4000, 4096)));
            assert_eq!(bytes, &bodies[slot]);
        };
        let mut sender = bodies[0];
        control.snapshot_ordinary_output_page_for_test(&world.authority, &objects, active, key,
            0, 0, 0x4000, &sender, Deadline::new(50, 3)).unwrap();
        physical.borrow_mut().fail = Some((A::Write, creations[0].residency.operation_id));
        // This is the original FakeHS: the failure happens before it applies Write.
        // Kernel's original CacheWritePending still owns the exact page digest.
        assert!(matches!(control.drive_retained_ordinary_output_write(&world.authority, &mut objects,
            &mut world.resident, &mut gateway, active, key, 0, 0, Deadline::new(50, 3)), Err(Uncertain)));
        assert_output_body(&control, 0);
        let calls = physical.borrow().calls.len();
        let private_calls = private_state.borrow().calls.len();
        sender.fill(0xff);
        control.snapshot_ordinary_output_page_for_test(&world.authority, &objects, active, key,
            0, 0, 0x4000, &sender, Deadline::new(50, 3)).unwrap();
        assert_output_body(&control, 0);
        assert_eq!(control.snapshot_ordinary_output_page_for_test(&world.authority, &objects, active, key,
            0, 0, 0x8000, &sender, Deadline::new(50, 3)), Err(KernelStatus::StalePermit));
        assert_eq!(control.snapshot_ordinary_output_page_for_test(&world.authority, &objects, active, key,
            0, 0, 0x4000, &sender[..4095], Deadline::new(50, 3)), Err(KernelStatus::InvalidDescriptor));
        assert_eq!(control.snapshot_ordinary_output_page_for_test(&world.authority, &objects, active, key,
            1, 0, 0x4000, &bodies[1], Deadline::new(50, 3)), Err(KernelStatus::WouldBlock));
        assert_eq!(control.snapshot_ordinary_private_page_for_test(&world.authority, active, key,
            2, Deadline::new(50, 3), &[0x69; 137]), Err(KernelStatus::WouldBlock));
        assert_output_body(&control, 0);
        assert_eq!(physical.borrow().calls.len(), calls);
        assert_eq!(private_state.borrow().calls.len(), private_calls);
        assert_eq!(world.resident.anonymous_reserved_page(private_identity), Ok(private_page));
        control.drive_retained_ordinary_output_write(&world.authority, &mut objects,
            &mut world.resident, &mut gateway, active, key, 0, 0, Deadline::new(50, 3)).unwrap();
        let (intent, bytes) = control.ordinary_output_test_intent();
        assert_eq!(intent, None);
        assert_eq!(bytes, &[0; 4096]);
        objects.drive_ordinary_output(ids[0], creations[0].owner, CacheAction::Seal,
            &mut world.resident, &mut gateway).unwrap();
        // The declared whole-object hash and original RP write journal both reject
        // substituted sender bytes; successful Seal verifies the original body replay.
        control.snapshot_ordinary_private_page_for_test(&world.authority, active, key,
            2, Deadline::new(50, 3), &[0x69; 137]).unwrap();
        let private_intent = {
            let (sent, bytes) = control.ordinary_private_test_intent().unwrap();
            (sent, *bytes)
        };
        assert_eq!(control.snapshot_ordinary_output_page_for_test(&world.authority, &objects, active, key,
            1, 0, 0x4000, &bodies[1], Deadline::new(50, 3)), Err(KernelStatus::WouldBlock));
        assert!(matches!(control.drive_retained_ordinary_output_write(&world.authority, &mut objects,
            &mut world.resident, &mut gateway, active, key, 1, 0, Deadline::new(50, 3)), Err(NotSent(KernelStatus::WouldBlock))));
        let (sent, bytes) = control.ordinary_private_test_intent().unwrap();
        assert_eq!((sent, *bytes), private_intent);
        for _ in 0..2 {
            control.drive_retained_ordinary_private_init(&world.authority, &mut world.resident,
                &mut private_gateway, active, key, 2, Deadline::new(50, 3)).unwrap();
        }
        assert_eq!(world.resident.source(private_page), Some(ResidentPageSource::OwnedInitialized));
        assert_eq!(private_state.borrow().page(private.1.operation_id, 0).bytes, private_intent.1);
        let (intent, bytes) = control.ordinary_output_test_intent();
        assert_eq!(intent, None);
        assert_eq!(bytes, &[0; 4096]);
        control.snapshot_ordinary_output_page_for_test(&world.authority, &objects, active, key,
            1, 0, 0x4000, &bodies[1], Deadline::new(50, 3)).unwrap();
        physical.borrow_mut().fail = Some((A::Write, creations[1].residency.operation_id));
        assert!(matches!(control.drive_retained_ordinary_output_write(&world.authority, &mut objects,
            &mut world.resident, &mut gateway, active, key, 1, 0, Deadline::new(50, 3)), Err(Uncertain)));
        assert_output_body(&control, 1);
        let unchanged = control.prepare_ordinary_output_namespace(active, workspace, 1, false).unwrap();
        assert_eq!(unchanged.virtual_reservation(), namespace.virtual_reservation());
        assert_eq!(unchanged.backing(), namespace.backing());
        assert_eq!(unchanged.security_scope(), namespace.security_scope());
        for slot in 0..2 {
            assert_eq!(objects.ordinary_output_creation(ids[slot]), Ok(creations[slot]));
        }
        assert_eq!(control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
            &mut world.fault, &mut world.resident), Err(KernelStatus::WouldBlock));
        assert_output_body(&control, 1);
        control.begin_retained_ordinary_private_close(&world.authority, &mut world.resident, active, key, 2).unwrap();
        while matches!(control.ordinary_private_cleanup_step(&world.resident, active, key, 2).unwrap(),
            OrdinaryPrivateCleanupStep::Transaction { .. }) {
            commit_next_private_cleanup(&mut control, &world.resident, &mut private_gateway, active, key, 2);
            assert_output_body(&control, 1);
        }
        control.finish_retained_ordinary_private_close(&mut world.resident, active, key, 2).unwrap();
        assert_output_body(&control, 1);
        objects.close_ordinary_output(ids[0], creations[0].owner).unwrap();
        objects.drive_ordinary_output(ids[0], creations[0].owner, CacheAction::Close,
            &mut world.resident, &mut gateway).unwrap();
        control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 0, ids[0]).unwrap();
        assert_output_body(&control, 1);
        objects.close_ordinary_output(ids[1], creations[1].owner).unwrap();
        for failure in [(A::Release, creations[1].residency.operation_id),
            (A::Acknowledge, creations[1].residency.operation_id),
            (A::Acknowledge, creations[1].virtual_reservation.operation_id)] {
            physical.borrow_mut().fail = Some(failure);
            assert!(matches!(objects.drive_ordinary_output(ids[1], creations[1].owner, CacheAction::Close,
                &mut world.resident, &mut gateway), Err(Uncertain)));
            assert_eq!(objects.ordinary_output_creation(ids[1]), Ok(creations[1]));
            assert_eq!(control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 1, ids[1]),
                Err(KernelStatus::WrongState));
            assert_output_body(&control, 1);
        }
        objects.drive_ordinary_output(ids[1], creations[1].owner, CacheAction::Close,
            &mut world.resident, &mut gateway).unwrap();
        // Physical close alone cannot clear the singleton before exact retirement.
        assert_output_body(&control, 1);
        control.retire_retained_ordinary_output(&world.authority, &mut objects, active, key, 1, ids[1]).unwrap();
        let (intent, bytes) = control.ordinary_output_test_intent();
        assert_eq!(intent, None);
        assert_eq!(bytes, &[0; 4096]);
        assert!(world.resident.anonymous_page(private_identity).is_err());
        assert_eq!(objects.next_source_closure(), None);
        assert!(objects.source_generation_complete(active.generation().raw()));
        let AddressSpaceSlot::Building { root, .. } = world.authority.address_spaces[space.slot as usize] else { panic!() };
        assert_eq!(world.authority.vm.first_4k_leaf(root), Ok(None));
        let terminal = control.cancel_retained_building_ordinary_creator(&mut world.authority, active, key,
            &mut world.fault, &mut world.resident).unwrap();
        assert!(matches!(terminal.phase, RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))));
        control.acknowledge_retained_ordinary_creator(active, key).unwrap();
        assert_eq!(world.authority.address_space_free_pool_pages(), pool);
        assert_eq!(world.authority.handles(active.start().process).unwrap().snapshot_id(), table);
        assert_eq!(world.authority.handles(active.start().process).unwrap().source_reservation_count(), 0);
    }

    #[test]
    fn one_effect_output_provision_settles_real_namespace_before_output_private_birth_and_cancel_refunds(
    ) {
        use crate::boot_resident_gateway::WorkspaceMemoryExchangeFailure::Uncertain;
        use crate::memory_control::ordinary_output::OrdinaryOutputSpec;
        use crate::memory_control::ordinary_private::{OrdinaryPrivateKind, OrdinaryPrivateSpec};
        use crate::objects::{ObjectAuthority, SealedCacheAction as CacheAction};
        use shared::workspace_memory_gateway::WorkspaceMemoryAction as Hs;

        let (mut world, mut control, active, child) = fixture();
        let assembler = world.owner();
        let key = retained_validate(&world, &mut control, active, child, 501);
        let pool = world.authority.address_space_free_pool_pages();
        let space = retained_begin(&mut world, &mut control, active, child, 501, key)
            .address_space
            .unwrap();
        let handle_snapshot = world
            .authority
            .handles(active.start().process)
            .unwrap()
            .snapshot_id();
        let workspace = shared::device_gateway::WorkspaceResourceIdentity::new(23, 29).unwrap();
        let bodies = [[0x31; 4096], [0x32; 4096]];
        let mut objects = ObjectAuthority::<3, 480>::new();
        let (mut cache_gateway, physical) =
            crate::objects::source_death_fixture_gateway(active.generation(), workspace);
        physical.borrow_mut().unique_operation_backing = true;
        let private_state = Rc::new(RefCell::new(State::new()));
        let mut private_gateway = BootResidentGatewayAdapter::<_, 1>::for_test(
            Transport(private_state.clone()),
            active.generation(),
            9,
        );
        private_gateway.hivebase_workspace = Some(workspace);

        let make_output = |control: &mut MemoryControlAuthority,
                           objects: &mut ObjectAuthority<3, 480>,
                           world: &World,
                           slot: usize|
         -> (
            crate::objects::OrdinaryOutputId,
            crate::objects::OrdinaryOutputCreation,
        ) {
            let spec = OrdinaryOutputSpec {
                canonical_slot: slot,
                ..retained_output_page_spec(&bodies[slot])
            };
            let id = control
                .prepare_retained_ordinary_output(
                    &world.authority,
                    objects,
                    active,
                    key,
                    assembler,
                    child,
                    LaunchOperationId::new(501).unwrap(),
                    Deadline::new(50, 3),
                    workspace,
                    spec,
                )
                .unwrap();
            let creation = objects.ordinary_output_creation(id).unwrap();
            (id, creation)
        };

        let (output0, creation0) = make_output(&mut control, &mut objects, &world, 0);
        assert_eq!(creation0.byte_length, 4096);
        physical.borrow_mut().fail =
            Some((Hs::Prepare, creation0.virtual_reservation.operation_id));
        let mut output0_done = false;
        let mut saw_unknown_prepare = false;
        for _ in 0..16 {
            let calls_before = physical.borrow().calls.len();
            let step = objects.provision_ordinary_output_one_with(
                output0,
                creation0.owner,
                &mut world.resident,
                &mut cache_gateway,
                || {
                    control
                        .recheck_retained_ordinary_creator(
                            &world.authority,
                            active,
                            key,
                            assembler,
                            child,
                            LaunchOperationId::new(501).unwrap(),
                            Deadline::new(50, 3),
                        )
                        .map(|_| ())
                },
            );
            // Settle even an uncertain result, exactly at the original namespace seam.
            control
                .settle_ordinary_output_prepare_barrier(&objects, output0)
                .unwrap();
            let calls_after = physical.borrow().calls.len();
            assert!(
                calls_after == calls_before || calls_after == calls_before + 1,
                "one Provision call performed more than one HS exchange"
            );
            match step {
                Ok(done) => output0_done = done,
                Err(Uncertain) => {
                    assert!(!saw_unknown_prepare);
                    saw_unknown_prepare = true;
                    assert!(objects
                        .ordinary_output_prepare_may_be_absent(output0)
                        .unwrap());
                    let blocked = OrdinaryOutputSpec {
                        canonical_slot: 1,
                        ..retained_output_page_spec(&bodies[1])
                    };
                    assert_eq!(
                        control.prepare_retained_ordinary_output(
                            &world.authority,
                            &mut objects,
                            active,
                            key,
                            assembler,
                            child,
                            LaunchOperationId::new(501).unwrap(),
                            Deadline::new(50, 3),
                            workspace,
                            blocked,
                        ),
                        Err(KernelStatus::WouldBlock)
                    );
                }
                Err(error) => panic!("unexpected one-effect Provision error: {error:?}"),
            }
            if output0_done {
                break;
            }
        }
        assert!(saw_unknown_prepare && output0_done);
        assert!(!objects
            .ordinary_output_prepare_may_be_absent(output0)
            .unwrap());
        assert_eq!(
            physical
                .borrow()
                .calls
                .iter()
                .filter(|call| **call == (Hs::Prepare, creation0.virtual_reservation.operation_id))
                .count(),
            2,
            "unknown Prepare must replay the same original operation"
        );
        assert_eq!(
            physical
                .borrow()
                .calls
                .iter()
                .filter(|call| **call == (Hs::Prepare, creation0.residency.operation_id))
                .count(),
            1
        );
        assert_eq!(
            physical.borrow().calls.as_slice(),
            &[
                (Hs::Prepare, creation0.virtual_reservation.operation_id),
                (Hs::Prepare, creation0.virtual_reservation.operation_id),
                (Hs::Commit, creation0.virtual_reservation.operation_id),
                (Hs::Prepare, creation0.residency.operation_id),
                (Hs::Commit, creation0.residency.operation_id),
                (Hs::Materialize, creation0.residency.operation_id),
            ]
        );

        let (output1, creation1) = make_output(&mut control, &mut objects, &world, 1);
        let mut output1_done = false;
        for _ in 0..16 {
            let calls_before = physical.borrow().calls.len();
            let step = objects.provision_ordinary_output_one_with(
                output1,
                creation1.owner,
                &mut world.resident,
                &mut cache_gateway,
                || {
                    control
                        .recheck_retained_ordinary_creator(
                            &world.authority,
                            active,
                            key,
                            assembler,
                            child,
                            LaunchOperationId::new(501).unwrap(),
                            Deadline::new(50, 3),
                        )
                        .map(|_| ())
                },
            );
            control
                .settle_ordinary_output_prepare_barrier(&objects, output1)
                .unwrap();
            let calls_after = physical.borrow().calls.len();
            assert!(
                calls_after == calls_before || calls_after == calls_before + 1,
                "one Provision call performed more than one HS exchange"
            );
            match step {
                Ok(done) => output1_done = done,
                Err(error) => panic!("unexpected second Output Provision error: {error:?}"),
            }
            if output1_done {
                break;
            }
        }
        assert!(output1_done);

        // The third birth uses the real shared initial-backing namespace after both Output
        // prepares are settled; this test exercises mechanisms, not the RV64 dispatcher.
        let private_spec = OrdinaryPrivateSpec {
            canonical_slot: 2,
            base: 0x6d00_0000,
            pages: 1,
            kind: OrdinaryPrivateKind::ZeroedPrivate,
            security_class: shared::memory_security::MemorySecurityClass::Ordinary,
        };
        control
            .prepare_retained_ordinary_private(
                &world.authority,
                active,
                key,
                Deadline::new(50, 3),
                workspace,
                private_spec,
            )
            .unwrap();
        for _ in 0..4 {
            control
                .drive_retained_ordinary_private_transaction(
                    &world.authority,
                    &mut private_gateway,
                    active,
                    key,
                    2,
                    Deadline::new(50, 3),
                )
                .unwrap();
        }
        control
            .materialize_retained_ordinary_private_page(
                &world.authority,
                &mut world.resident,
                &mut private_gateway,
                active,
                key,
                2,
                Deadline::new(50, 3),
            )
            .unwrap();
        control
            .prepare_retained_ordinary_zero_page(
                &world.authority,
                active,
                key,
                2,
                Deadline::new(50, 3),
            )
            .unwrap();
        for _ in 0..2 {
            control
                .drive_retained_ordinary_private_init(
                    &world.authority,
                    &mut world.resident,
                    &mut private_gateway,
                    active,
                    key,
                    2,
                    Deadline::new(50, 3),
                )
                .unwrap();
        }

        control
            .begin_retained_ordinary_private_close(
                &world.authority,
                &mut world.resident,
                active,
                key,
                2,
            )
            .unwrap();
        while matches!(
            control
                .ordinary_private_cleanup_step(&world.resident, active, key, 2)
                .unwrap(),
            OrdinaryPrivateCleanupStep::Transaction { .. }
        ) {
            commit_next_private_cleanup(
                &mut control,
                &world.resident,
                &mut private_gateway,
                active,
                key,
                2,
            );
        }
        control
            .finish_retained_ordinary_private_close(&mut world.resident, active, key, 2)
            .unwrap();

        for (slot, id, creation) in [(0, output0, creation0), (1, output1, creation1)] {
            objects.close_ordinary_output(id, creation.owner).unwrap();
            objects
                .drive_ordinary_output(
                    id,
                    creation.owner,
                    CacheAction::Close,
                    &mut world.resident,
                    &mut cache_gateway,
                )
                .unwrap();
            control
                .retire_retained_ordinary_output(
                    &world.authority,
                    &mut objects,
                    active,
                    key,
                    slot,
                    id,
                )
                .unwrap();
        }
        assert!(objects.source_generation_complete(active.generation().raw()));
        let terminal = control
            .cancel_retained_building_ordinary_creator(
                &mut world.authority,
                active,
                key,
                &mut world.fault,
                &mut world.resident,
            )
            .unwrap();
        assert!(matches!(
            terminal.phase,
            RetainedOrdinaryCreatorPhase::Created(OrdinaryCreatorProgress::PhysicalClosed(_))
        ));
        control
            .acknowledge_retained_ordinary_creator(active, key)
            .unwrap();
        assert_eq!(world.authority.address_space_free_pool_pages(), pool);
        assert_eq!(
            world
                .authority
                .handles(active.start().process)
                .unwrap()
                .snapshot_id(),
            handle_snapshot
        );
        assert_eq!(
            world
                .authority
                .handles(active.start().process)
                .unwrap()
                .source_reservation_count(),
            0
        );
        assert_eq!(
            private_state
                .borrow()
                .calls
                .iter()
                .filter(|page| page.action() == A::AcknowledgePrivatePage)
                .count(),
            1
        );
    }
    pub(in crate::lifecycle) mod transferred_owner_tests {
        use super::*;
        include!("lifecycle_ordinary_transfer_tests.rs");
    }

}

#[cfg(feature = "c4-memory-import")]
#[path = "lifecycle_ordinary_output_ledger_tests.rs"]
mod ordinary_output_ledger_tests;
