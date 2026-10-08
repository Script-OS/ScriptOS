// Synthetic host construction inputs exercise the actual approved-source boundary. They are
// neither complete NORMAL producer artifacts nor runtime imports, exports or guest evidence.
fn peer_intent(package: bool) -> InitialHandleIntent {
    InitialHandleIntent {
        source_kind: BootHandleSourceKind::M1SystemEndpointClient,
        source_root_index: NO_ROOT_INDEX,
        target_slot: 0,
        resource_units: if package {
            shared::system_boot::PACKAGE_QUEUE_UNITS
        } else {
            shared::system_boot::RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS
        },
        interface_id: if package {
            shared::package_catalog_service::INTERFACE_ID
        } else {
            shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_ID
        },
        interface_revision: if package {
            shared::package_catalog_service::INTERFACE_REVISION
        } else {
            shared::raw_store_service::RAW_STORE_SERVICE_INTERFACE_REVISION
        },
        ..client(2)
    }
}

fn peer_provider(package: bool, root: usize) -> InitialHandleIntent {
    InitialHandleIntent {
        source_kind: BootHandleSourceKind::EndpointProvider,
        source_root_index: root as u32,
        target_slot: if package {
            shared::system_boot::PACKAGE_PROVIDER_SLOT
        } else {
            shared::system_boot::RAW_STORE_SERVICE_ENDPOINT_SLOT
        },
        rights: if package {
            shared::system_boot::PACKAGE_PROVIDER_RIGHTS
        } else {
            shared::system_boot::RAW_STORE_SERVICE_PROVIDER_RIGHTS
        },
        resource_units: if package {
            shared::system_boot::PACKAGE_QUEUE_UNITS
        } else {
            shared::system_boot::RAW_STORE_SERVICE_ENDPOINT_QUEUE_UNITS
        },
        ..peer_intent(package)
    }
}

fn peer_pair(package: bool, mask: u16) -> (NormalFixture, NormalFixture) {
    let root = if package { 7 } else { 5 };
    let policy = if package {
        &crate::qemu_virt_m1_c3::PACKAGE_ENDPOINT_POLICY
    } else {
        &crate::qemu_virt_m1_c3::RAW_STORE_SERVICE_ENDPOINT_POLICY
    };
    let system = fixture_with_publications(
        true,
        &[(root, vec![peer_provider(package, root)])],
        &[(root, 0, MachineHandlePublicationProfile::Endpoint(policy))],
    );
    let normal = fixture_with_publications(
        false,
        &[(3, vec![peer_intent(package)])],
        &[(
            3,
            0,
            MachineHandlePublicationProfile::PeerEndpoint {
                operation_mask: mask,
            },
        )],
    );
    (system, normal)
}

fn approved_peer_source(
    system: &NormalFixture,
    normal: &NormalFixture,
    topology: M1BootTopologyPolicyProfile<'static>,
) -> Result<Vec<u8>, M1BootSourceEncodeError> {
    let signing = SigningKey::from_bytes(&[0x53; 32]);
    let manifest = machine_for(topology);
    let system_records = synthetic_provenance_set(
        system.approved,
        manifest.provenance_policy().epoch(),
        &signing,
    );
    let normal_records = synthetic_provenance_set(
        normal.approved,
        manifest.provenance_policy().epoch(),
        &signing,
    );
    let system_provenance: Vec<&[u8]> = system_records
        .iter()
        .map(|record| record.as_slice())
        .collect();
    let normal_provenance: Vec<&[u8]> = normal_records
        .iter()
        .map(|record| record.as_slice())
        .collect();
    let elf = crate::elf_page_template::tests::formal_fixture();
    encode_approved_m1_boot_source(
        &system.bytes,
        &normal.bytes,
        &system_provenance,
        &normal_provenance,
        &elf,
        &elf,
        KernelElfBuildPolicy {
            kernel_image_bytes_object: 37,
            stack_bytes: 64 * 1024,
            page_table_bytes: 256 * 1024,
        },
        KernelElfBuildPolicy {
            kernel_image_bytes_object: 17,
            stack_bytes: 64 * 1024,
            page_table_bytes: 256 * 1024,
        },
        manifest,
        7,
    )
}

#[test]
fn approved_peer_source_accepts_typed_canonical_provider_imports() {
    for (package, mask) in [(true, 3), (false, 1)] {
        let (system, normal) = peer_pair(package, mask);
        let topology = make_topology(system.approved, normal.approved);
        let source = approved_peer_source(&system, &normal, topology).unwrap();
        let policy = M1BootSourcePolicy::from_manifest(machine_for(topology), 7).unwrap();
        assert!(M1BootSourceView::parse(&source, policy, &m1_boot_source_digest(&source)).is_ok());
        // A peer intent does not silently become a local graph edge to NORMAL root 5/7.
        assert!(shared::boot_root::validate_boot_endpoint_graph(
            BootBundleView::parse(&normal.bytes).unwrap()
        )
        .is_ok());
    }
}

#[test]
fn approved_peer_source_rejects_wrong_key_slot_role_and_queue() {
    let (system, _) = peer_pair(true, 3);
    let mut wrong_key = peer_intent(true);
    wrong_key.resource_key += 1;
    let mut wrong_queue = peer_intent(true);
    wrong_queue.resource_units += 1;
    for intent in [wrong_key, wrong_queue] {
        let normal = fixture_with_publications(
            false,
            &[(3, vec![intent])],
            &[(
                3,
                0,
                MachineHandlePublicationProfile::PeerEndpoint { operation_mask: 3 },
            )],
        );
        assert_eq!(
            approved_peer_source(
                &system,
                &normal,
                make_topology(system.approved, normal.approved)
            ),
            Err(M1BootSourceEncodeError::ApprovalMismatch)
        );
    }
    let (_, normal) = peer_pair(true, 3);
    for (root, slot) in [(7, 2), (2, 1)] {
        let mut intent = peer_provider(true, root);
        intent.target_slot = slot;
        let wrong = fixture_with_publications(
            true,
            &[(root, vec![intent])],
            &[(
                root,
                0,
                MachineHandlePublicationProfile::Endpoint(
                    &crate::qemu_virt_m1_c3::PACKAGE_ENDPOINT_POLICY,
                ),
            )],
        );
        // Both local graphs remain valid; the complete peer source gate must still reject.
        assert!(
            validate_approved_local_bundle(&wrong.bytes, wrong.approved, &wrong.kernel, 7).is_ok()
        );
        assert_eq!(
            approved_peer_source(
                &wrong,
                &normal,
                make_topology(wrong.approved, normal.approved)
            ),
            Err(M1BootSourceEncodeError::ApprovalMismatch)
        );
    }
    let canonical = peer_provider(true, 7);
    let secondary = InitialHandleIntent {
        target_slot: 2,
        resource_key: KEY + 1,
        ..canonical
    };
    let wrong = fixture_with_publications(true, &[(7, vec![canonical, secondary])], &[]);
    let normal = fixture_with_publications(
        false,
        &[(3, vec![wrong_key])],
        &[(
            3,
            0,
            MachineHandlePublicationProfile::PeerEndpoint { operation_mask: 3 },
        )],
    );
    assert!(validate_approved_local_bundle(&wrong.bytes, wrong.approved, &wrong.kernel, 7).is_ok());
    assert_eq!(
        approved_peer_source(
            &wrong,
            &normal,
            make_topology(wrong.approved, normal.approved)
        ),
        Err(M1BootSourceEncodeError::ApprovalMismatch)
    );
}

#[test]
fn approved_peer_source_rejects_provider_policy_and_raw_domain_subset_drift() {
    let (_, normal) = peer_pair(true, 3);
    let original = &crate::qemu_virt_m1_c3::PACKAGE_ENDPOINT_POLICY;
    let narrowed = Box::leak(Box::new(
        shared::boot_policy::MachineEndpointPolicyProfile {
            rules: &shared::system_boot::PACKAGE_INVOCATION_RULES[..1],
            ..*original
        },
    ));
    let wrong = fixture_with_publications(
        true,
        &[(7, vec![peer_provider(true, 7)])],
        &[(7, 0, MachineHandlePublicationProfile::Endpoint(narrowed))],
    );
    assert_eq!(
        approved_peer_source(
            &wrong,
            &normal,
            make_topology(wrong.approved, normal.approved)
        ),
        Err(M1BootSourceEncodeError::ApprovalMismatch)
    );
    let (system, normal) = peer_pair(false, 3);
    // The transport supports bits1/2, but this approved NormalAssembler domain allows only bit1.
    assert_eq!(
        approved_peer_source(
            &system,
            &normal,
            make_topology(system.approved, normal.approved)
        ),
        Err(M1BootSourceEncodeError::ApprovalMismatch)
    );
    let base = make_topology(system.approved, normal.approved);
    let mut bindings = base.raw_store().bindings();
    bindings[5].operation_mask = 3;
    let topology = M1BootTopologyPolicyProfile::new(
        system.approved,
        normal.approved,
        M1RawStorePolicyProfile::new(&bindings).unwrap(),
    )
    .unwrap();
    assert!(approved_peer_source(&system, &normal, topology).is_ok());
    assert_ne!(base.policy_digest(), topology.policy_digest());
}

#[test]
fn approved_peer_source_requires_exact_machine_import_behavior_and_subset() {
    let (system, _) = peer_pair(true, 3);
    for mask in [None, Some(32)] {
        let behavior = mask.map_or(MachineHandlePublicationProfile::None, |operation_mask| {
            MachineHandlePublicationProfile::PeerEndpoint { operation_mask }
        });
        let normal =
            fixture_with_publications(false, &[(3, vec![peer_intent(true)])], &[(3, 0, behavior)]);
        assert_eq!(
            approved_peer_source(
                &system,
                &normal,
                make_topology(system.approved, normal.approved)
            ),
            Err(M1BootSourceEncodeError::ApprovalMismatch)
        );
    }
    let normal = fixture_with_publications(
        false,
        &[(2, vec![peer_intent(true)])],
        &[(
            2,
            0,
            MachineHandlePublicationProfile::PeerEndpoint { operation_mask: 3 },
        )],
    );
    assert_eq!(
        approved_peer_source(
            &system,
            &normal,
            make_topology(system.approved, normal.approved)
        ),
        Err(M1BootSourceEncodeError::ApprovalMismatch)
    );
}

#[test]
fn peer_import_pre_elf_source_roundtrip_binds_mask_without_final_kernel_values() {
    let (system, normal) = peer_pair(true, 3);
    let topology = make_topology(system.approved, normal.approved);
    let manifest = machine_for(topology);
    let placement = manifest.m1_kernel_bootstrap_profiles().unwrap()[1];
    let build = KernelElfBuildPolicy {
        kernel_image_bytes_object: 17,
        stack_bytes: 64 * 1024,
        page_table_bytes: 256 * 1024,
    };
    let emitted = crate::c3_profile::emit_m1_local_kernel_source(
        manifest.machine_policy_epoch(),
        false,
        normal.approved.roots(),
        placement,
        build,
    )
    .unwrap();
    assert!(emitted.contains("PeerEndpoint { operation_mask: 3 }"));
    assert!(!emitted.contains("kernel_revision_digest"));
    assert!(!emitted.contains("topology_policy_digest"));
    crate::c3_profile::check_m1_local_kernel_source(
        &emitted,
        manifest.machine_policy_epoch(),
        normal.approved,
        placement,
        build,
    )
    .unwrap();
    let wrong = emitted.replace(
        "PeerEndpoint { operation_mask: 3 }",
        "PeerEndpoint { operation_mask: 1 }",
    );
    assert!(crate::c3_profile::check_m1_local_kernel_source(
        &wrong,
        manifest.machine_policy_epoch(),
        normal.approved,
        placement,
        build
    )
    .is_err());
}
