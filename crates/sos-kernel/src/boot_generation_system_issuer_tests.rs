// Two-root mechanism fixture. The separate actual SYSTEM9 producer/Guest gates are required.
use shared::boot_bundle::M1LocalSourceIdentity;

type IssuerAuth = StartCommitAuthority<2, 2, 2, 8, 2, 4, NoopPublication<2, 8>, 34>;

fn issuer_fixture() -> (Vec<u8>, TestBootRootPolicy, M1LocalSourceIdentity) {
    let bytes =
        semantic_bundle_with_issuer(true, true, 0x11, [0xA5; 32], false, true, false, true, true);
    let view = BootBundleView::parse(&bytes).unwrap();
    let handles = parse_handle_plan(view, 1).unwrap();
    let digest = boot_object_digest(
        BootObjectKind::InitialHandlePlan,
        view.object_bytes(view.root(1).unwrap().initial_handle_plan_object as usize)
            .unwrap(),
    );
    assert_eq!(handles.header().entry_count, 5);
    let profile = MachineSystemLaunchIssuerProfile {
        checked_source: None,
        workspace_id: 7,
        workspace_generation: 1,
        owner_role_id: 0x11,
        kernel_abi_revision: KERNEL_ABI_REVISION,
        execution_class: ExecutionClass::NativeRv64Integer,
        child_ceiling: 1,
        draft_ceiling: 2,
        staged_ceiling: 4,
    };
    let identity = M1LocalSourceIdentity::new(
        1,
        2,
        4,
        [0x31; 32],
        true,
        7,
        4096,
        bytes.len() as u64,
        bundle_digest(&bytes),
    )
    .unwrap();
    (
        bytes,
        TestBootRootPolicy {
            system_issuer: Some((digest, profile)),
            ..ALLOW_ROOTS
        },
        identity,
    )
}

#[test]
fn boot_system_issuer_needs_independent_exact_approval_and_system_source() {
    let (bytes, policy, identity) = issuer_fixture();
    let auth = || {
        verify_authenticated_boot_bundle(
            &bytes,
            BootBundleAuthenticityReceipt::from_m1_local(identity, 3, 9).unwrap(),
        )
        .unwrap()
    };
    let semantic = verify_boot_root_plans(auth(), &policy).unwrap();
    let source = prepare_boot_generation_materialization(
        semantic,
        BootBundleSourceLeaseReceipt::from_m1_local(identity),
    )
    .unwrap();
    let requirements = source.blueprint().requirements;
    assert_eq!(
        (
            requirements.root_launch_authorities,
            requirements.system_issuer_authorities,
            requirements.ordinary_child_authorities,
            requirements.launch_authority_slots()
        ),
        (2, 1, 1, Some(4))
    );
    assert!(verify_boot_root_plans(auth(), &ALLOW_ROOTS).is_err());
    let (digest, profile) = policy.system_issuer.unwrap();
    let mut wrong = policy;
    wrong.system_issuer = Some(([0xFF; 32], profile));
    assert!(verify_boot_root_plans(auth(), &wrong).is_err());
    for changed in [
        MachineSystemLaunchIssuerProfile {
        checked_source: None,
            workspace_id: 8,
            ..profile
        },
        MachineSystemLaunchIssuerProfile {
            workspace_generation: 2,
            ..profile
        },
        MachineSystemLaunchIssuerProfile {
            owner_role_id: 0x10,
            ..profile
        },
        MachineSystemLaunchIssuerProfile {
            kernel_abi_revision: KERNEL_ABI_REVISION - 1,
            ..profile
        },
        MachineSystemLaunchIssuerProfile {
            execution_class: ExecutionClass::None,
            ..profile
        },
        MachineSystemLaunchIssuerProfile {
            child_ceiling: 0,
            ..profile
        },
        MachineSystemLaunchIssuerProfile {
            draft_ceiling: 0,
            ..profile
        },
    ] {
        wrong.system_issuer = Some((digest, changed));
        assert!(verify_boot_root_plans(auth(), &wrong).is_err());
    }
    let untagged = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
    assert!(verify_boot_root_plans(untagged, &policy).is_err());
    let normal = M1LocalSourceIdentity::new(
        1,
        2,
        4,
        [0x31; 32],
        false,
        7,
        8192,
        bytes.len() as u64,
        bundle_digest(&bytes),
    )
    .unwrap();
    let authenticated = verify_authenticated_boot_bundle(
        &bytes,
        BootBundleAuthenticityReceipt::from_m1_local(normal, 3, 9).unwrap(),
    )
    .unwrap();
    assert!(verify_boot_root_plans(authenticated, &policy).is_err());
}

#[test]
fn boot_system_issuer_aggregate_shortage_rejects_before_custody_or_reservation() {
    let (bytes, policy, identity) = issuer_fixture();
    let authenticated = verify_authenticated_boot_bundle(
        &bytes,
        BootBundleAuthenticityReceipt::from_m1_local(identity, 3, 9).unwrap(),
    )
    .unwrap();
    let semantic = verify_boot_root_plans(authenticated, &policy).unwrap();
    let source = prepare_boot_generation_materialization(
        semantic,
        BootBundleSourceLeaseReceipt::from_m1_local(identity),
    )
    .unwrap();
    let mut ledger = BootGenerationLedger::new();
    let mut transaction = ledger.begin(source).unwrap();
    bind_test_inventory(&mut transaction);
    let mut materializer = boxed_materializer::<6, 14, 2>(&transaction).unwrap();
    type ShortAuthority = StartCommitAuthority<2, 2, 2, 8, 2, 3, NoopPublication<2, 8>, 34>;
    let mut life = ShortAuthority::new(NoopPublication::new());
    let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
    let space = life.address_space_begin().unwrap();
    // Two roots + one issuer + its one future child require four slots together.
    assert_eq!(
        materializer.reserve_root_lifecycle_capacity(&transaction, 0, space, &mut life),
        Err(BootMaterializerError::AuthorityRejected(
            KernelStatus::ResourceExhausted
        ))
    );
    assert!(!materializer.owns_address_space(space));
    assert_eq!(
        life.address_space_phase(space),
        Ok(AddressSpacePhase::Building)
    );
    life.preflight_boot_launch_authority_capacity(3).unwrap();
    // The original root reservation remains available; failure consumed neither it nor AS.
    let token = life
        .reserve_boot_root_launch_capacity(
            space,
            transaction.generation(),
            RootRoleId::new(0x10).unwrap(),
            5,
        )
        .unwrap();
    assert!(life.abort_boot_root_launch_capacity(token).is_ok());
    life.abort_building_address_space(space, &mut resident)
        .unwrap();
    let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
    let mut gateway = FixtureBootResidentGateway::new();
    let rollback = materializer
        .abort_prepublication(&mut life, &mut fault, &mut gateway, &mut resident)
        .unwrap();
    assert_eq!(
        (
            rollback.released_root_launches(),
            rollback.released_address_spaces()
        ),
        (0, 0),
    );
}

#[test]
fn boot_system_issuer_extra_reserve_failure_keeps_the_root_token_in_the_journal() {
    let (bytes, policy, identity) = issuer_fixture();
    let authenticated = verify_authenticated_boot_bundle(
        &bytes,
        BootBundleAuthenticityReceipt::from_m1_local(identity, 3, 9).unwrap(),
    )
    .unwrap();
    let semantic = verify_boot_root_plans(authenticated, &policy).unwrap();
    let source = prepare_boot_generation_materialization(
        semantic,
        BootBundleSourceLeaseReceipt::from_m1_local(identity),
    )
    .unwrap();
    let mut ledger = BootGenerationLedger::new();
    let mut transaction = ledger.begin(source).unwrap();
    bind_test_inventory(&mut transaction);
    let mut materializer = boxed_materializer::<6, 14, 2>(&transaction).unwrap();
    let mut life = IssuerAuth::new(NoopPublication::new());
    let mut resident = MaterializerPages::new(ResidentCapabilityKey::for_test());
    let mut fault = TestFaultAuthority::<2, 2>::armed_for_test();
    let mut gateway = FixtureBootResidentGateway::new();
    let root0 = life.address_space_begin().unwrap();
    let root1 = life.address_space_begin().unwrap();
    materializer
        .reserve_root_lifecycle_capacity(&transaction, 0, root0, &mut life)
        .unwrap();
    // Consume one LA after the whole-generation read-only preflight, before root1's extra
    // reservation. This trusted interleaving forces root reserve success / issuer failure.
    let occupied = life
        .mint_launch_authority(crate::lifecycle::testutil::fixture_scope(1))
        .unwrap();
    assert_eq!(
        materializer.reserve_root_lifecycle_capacity(&transaction, 1, root1, &mut life),
        Err(BootMaterializerError::AuthorityRejected(
            KernelStatus::ResourceExhausted
        ))
    );
    assert!(materializer.owns_address_space(root0) && materializer.owns_address_space(root1));
    let rollback = materializer
        .abort_prepublication(&mut life, &mut fault, &mut gateway, &mut resident)
        .unwrap();
    assert_eq!(
        (
            rollback.released_root_launches(),
            rollback.released_address_spaces()
        ),
        (2, 2)
    );
    life.revoke_launch_authority(occupied).unwrap();
    life.preflight_boot_launch_authority_capacity(4).unwrap();
    let space = life.address_space_begin().unwrap();
    let token = life
        .reserve_boot_root_launch_capacity(
            space,
            transaction.generation(),
            RootRoleId::new(0x10).unwrap(),
            5,
        )
        .unwrap();
    assert!(life.abort_boot_root_launch_capacity(token).is_ok());
    life.abort_building_address_space(space, &mut resident)
        .unwrap();
}

#[test]
fn boot_system_issuer_producer_and_staged_returns_precede_original_start_failed_cancel() {
    for staged in [false, true] {
        let (bytes, policy, identity) = issuer_fixture();
        let authenticated = verify_authenticated_boot_bundle(
            &bytes,
            BootBundleAuthenticityReceipt::from_m1_local(identity, 3, 9).unwrap(),
        )
        .unwrap();
        let semantic = verify_boot_root_plans(authenticated, &policy).unwrap();
        let source = prepare_boot_generation_materialization(
            semantic,
            BootBundleSourceLeaseReceipt::from_m1_local(identity),
        )
        .unwrap();
        let mut ledger = BootGenerationLedger::new();
        let mut transaction = ledger.begin(source).unwrap();
        bind_test_inventory(&mut transaction);
        let mut materializer = boxed_materializer::<6, 14, 2>(&transaction).unwrap();
        let mut life = Box::new(IssuerAuth::new(NoopPublication::new()));
        let mut resident = Box::new(MaterializerPages::new(ResidentCapabilityKey::for_test()));
        let mut gateway = Box::new(FixtureBootResidentGateway::new());
        let mut fault = Box::new(TestFaultAuthority::<2, 2>::armed_for_test());
        advance_fixture_to_launch_drafts(
            &mut materializer,
            &mut transaction,
            &mut fault,
            &mut life,
            &mut resident,
            &mut gateway,
        );
        let mut arena = EndpointArena::<1, 4>::new();
        let mut waits = WaitCore::<2, 2, 0>::new();
        let mut endpoints = EndpointAuthority::new(&mut arena, &mut waits);
        let mut permits = PublicationPermitArena::<1>::new();
        let mut handoff = BootMemoryHandoffAuthority::new();
        let mut control = heap_memory_control();
        let mut facets = BootMachineFacetAuthority::new();
        let mut devices = DeviceAuthority::<0, 0>::new();
        let mut invocations = InvocationArena::<4>::new();
        materializer
            .prepare_initial_handle_producers(
                &mut transaction,
                &mut life,
                &mut endpoints,
                &mut permits,
                &mut handoff,
                &mut control,
                &mut facets,
                &mut devices,
                &mut invocations,
            )
            .unwrap();
        let issuer = materializer.initial_handle_object(1, 4).unwrap();
        let draft = materializer.root_launch_draft_for_test(1).unwrap();
        assert_eq!(draft.system_issuer(), Some(issuer));
        assert!(life
            .system_launch_issuer_revocation(draft.process(), issuer)
            .is_ok());
        if staged {
            materializer
                .stage_prepared_initial_handles(
                    &mut life,
                    &mut endpoints,
                    &mut permits,
                    &mut handoff,
                    &mut control,
                    &mut facets,
                    &mut devices,
                    &mut invocations,
                )
                .unwrap();
            assert_eq!(
                life.handles(
                    materializer
                        .root_launch_draft_for_test(1)
                        .unwrap()
                        .process()
                )
                .unwrap()
                .pending(),
                5
            );
        }
        materializer
            .abort_initial_handle_staging(
                &mut life,
                &mut endpoints,
                &mut permits,
                &mut handoff,
                &mut control,
                &mut facets,
                &mut devices,
                &mut invocations,
            )
            .unwrap();
        let draft = materializer.root_launch_draft_for_test(1).unwrap();
        assert_eq!(draft.system_issuer(), Some(issuer));
        assert!(life
            .system_launch_issuer_revocation(draft.process(), issuer)
            .is_err());
        assert!(life.handles(draft.process()).unwrap().is_quiescent());
        transaction
            .rollback_published_pages(
                &mut materializer,
                &mut life,
                &mut fault,
                &mut *gateway,
                &mut ObjectAuthority::<0, 0>::new(),
                &mut WaitCore::<2, 0, 0>::new(),
                &mut resident,
            )
            .unwrap()
            .retired_receipt()
            .unwrap();
        life.preflight_boot_launch_authority_capacity(4).unwrap();
        assert_eq!(transaction.phase(), BootGenerationPhase::InventoryBound);
    }
}
