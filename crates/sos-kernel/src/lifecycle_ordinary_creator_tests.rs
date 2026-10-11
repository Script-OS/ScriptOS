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
