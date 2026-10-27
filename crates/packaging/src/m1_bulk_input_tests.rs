// Reapproved complete input controls, distinct from runtime Buffer publication.
use shared::boot_policy::{MachineBulkBufferMode, MachineBulkBufferWindowProfile};
use shared::boot_root::{ROOT_IMAGE_MAPPING_BYTES, ROOT_IMAGE_PLAN_HEADER_BYTES};
use shared::kernel_abi::BulkBufferProfileKey;

fn bulk_profile() -> MachineBulkBufferWindowProfile {
    MachineBulkBufferWindowProfile {
        profile_key: BulkBufferProfileKey::new(71).unwrap(),
        owner_mapping_index: 3,
        endpoint_client_slot: 0,
        page_count: 1,
        mode: MachineBulkBufferMode::WriteTransferred,
        buffer_operation_budget: 2,
        buffer_deadline_window_ticks: 100,
    }
}

fn bulk_plan(bytes: &[u8]) -> RootImagePlanSpec {
    let plan = RootImagePlanView::parse(bytes).unwrap();
    let h = plan.header();
    RootImagePlanSpec {
        kernel_abi_revision: h.kernel_abi_revision,
        trap_abi_class: h.trap_abi_class,
        startup_abi_revision: h.startup_abi_revision,
        loader_policy_revision: h.loader_policy_revision,
        root_image_bytes_object: h.root_image_bytes_object,
        entry_mapping_index: h.entry_mapping_index,
        stack_mapping_index: h.stack_mapping_index,
        tls_mapping_index: h.tls_mapping_index,
        entry_offset: h.entry_offset,
        initial_sp_top_offset: h.initial_sp_top_offset,
        tls_offset: h.tls_offset,
        startup_mapping_index: h.startup_mapping_index,
        env_mapping_index: h.env_mapping_index,
        startup_data_offset: h.startup_data_offset,
        startup_data_bytes: h.startup_data_bytes,
        package_revision_digest: h.package_revision_digest,
        mappings: (0..h.mapping_count as usize)
            .map(|i| {
                let m = plan.mapping(i).unwrap();
                RootImageMappingSpec {
                    kind: m.kind,
                    security_class: m.security_class,
                    read: m.permissions.read(),
                    write: m.permissions.write(),
                    execute: m.permissions.execute(),
                    placement_group: m.placement_group,
                    relative_offset: m.relative_offset,
                    memory_bytes: m.memory_bytes,
                    alignment: m.alignment,
                    source_offset: m.source_offset,
                    source_bytes: m.source_bytes,
                    guard_low_bytes: m.guard_low_bytes,
                    guard_high_bytes: m.guard_high_bytes,
                }
            })
            .collect(),
    }
}

fn bulk_reapprove(
    input: NormalFixture,
    index: usize,
    replacements: &[(usize, Vec<u8>)],
    profiles: Vec<MachineBulkBufferWindowProfile>,
) -> NormalFixture {
    let mut objects = provisioning_objects(&input);
    let mut roots = input.approved.roots().roots().to_vec();
    for (offset, bytes) in replacements {
        objects[index * 4 + offset].bytes = bytes.clone();
    }
    let root = &mut roots[index];
    let digest = |offset: usize| {
        let object = &objects[index * 4 + offset];
        boot_object_digest(object.kind, &object.bytes)
    };
    root.root_image_plan_digest = digest(0);
    root.execution_context_digest = digest(1);
    root.initial_handle_plan_digest = digest(2);
    root.root_image_bytes_digest = digest(3);
    root.bulk_buffer_windows = Box::leak(profiles.into_boxed_slice());
    let roots = Box::leak(roots.into_boxed_slice());
    let set = BootServiceSetPolicyProfile::new_with_runtime_memory(
        roots,
        input.approved.roots().runtime_memory().unwrap(),
    )
    .unwrap();
    let approved = M1WorkspaceBootPolicyProfile::new(
        input.approved.is_system(),
        set,
        input.approved.kernel_revision_digest(),
        input.approved.kernel_plan_digest(),
        input.approved.kernel_image_digest(),
    )
    .unwrap();
    NormalFixture {
        bytes: local_bundle_from_objects(roots, 7, objects),
        approved,
        kernel: input.kernel,
    }
}

fn generic_bulk_fixture(system: bool, mode: MachineBulkBufferMode) -> NormalFixture {
    let index = if system { 8 } else { 3 };
    let input = fixture(system, &[(2, vec![provider(2)]), (index, vec![client(2)])]);
    let objects = provisioning_objects(&input);
    let mut plan = bulk_plan(&objects[index * 4].bytes);
    plan.mappings.push(RootImageMappingSpec {
        kind: RootImageMappingKind::ZeroedPrivate,
        security_class: MemorySecurityClass::Ordinary,
        read: true,
        write: true,
        execute: false,
        placement_group: 3,
        relative_offset: 0,
        memory_bytes: ROOT_PAGE_BYTES,
        alignment: ROOT_PAGE_BYTES,
        source_offset: 0,
        source_bytes: 0,
        guard_low_bytes: 0,
        guard_high_bytes: 0,
    });
    bulk_reapprove(
        input,
        index,
        &[(0, encode_root_image_plan(&plan).unwrap())],
        vec![MachineBulkBufferWindowProfile {
            mode,
            ..bulk_profile()
        }],
    )
}

fn bulk_source_case(
    label: &str,
    system: &NormalFixture,
    normal: &NormalFixture,
    generation: u64,
) -> Result<Vec<u8>, M1BootSourceEncodeError> {
    let manifest = machine_for(make_topology(system.approved, normal.approved));
    let result = provisioning_source(system, normal, manifest, generation);
    if let Some(output) = std::env::var_os("SCRIPTOS_M1_BULK_EVIDENCE_OUTPUT") {
        let dir = std::path::PathBuf::from(output).join(label);
        std::fs::create_dir_all(&dir).unwrap();
        for (side, input) in [("system", system), ("normal", normal)] {
            let bytes = local_bundle_from_objects(
                input.approved.roots().roots(),
                generation,
                provisioning_objects(input),
            );
            std::fs::write(dir.join(format!("{side}-bundle.bin")), bytes).unwrap();
            std::fs::write(
                dir.join(format!("{side}-profiles.txt")),
                format!("{:#?}", input.approved.roots().roots()),
            )
            .unwrap();
        }
        std::fs::write(
            dir.join("facts.txt"),
            format!(
                "generation={generation}\nresult={}\nmanifest={:02x?}\n",
                if result.is_ok() {
                    "accepted"
                } else {
                    "rejected"
                },
                manifest.policy_digest()
            ),
        )
        .unwrap();
        if let Ok(bytes) = &result {
            std::fs::write(dir.join("approved-source.bin"), bytes).unwrap();
        }
    }
    result
}

#[test]
fn approved_bulk_inputs_accept_both_generic_modes_and_typed_peer_shape() {
    for system in [false, true] {
        for mode in [
            MachineBulkBufferMode::ReadBorrowed,
            MachineBulkBufferMode::WriteTransferred,
        ] {
            let input = generic_bulk_fixture(system, mode);
            validate_approved_local_bundle(&input.bytes, input.approved, &input.kernel, 7).unwrap();
            let other = fixture(!system, &[]);
            let (sys, normal) = if system {
                (&input, &other)
            } else {
                (&other, &input)
            };
            for generation in [7, 8] {
                bulk_source_case(
                    &format!("generic-{system}-{mode:?}-{generation}"),
                    sys,
                    normal,
                    generation,
                )
                .unwrap();
            }
        }
    }
    let generic = generic_bulk_fixture(false, MachineBulkBufferMode::ReadBorrowed);
    let plan = provisioning_objects(&generic)[12].bytes.clone();
    for peer in [false, true] {
        let (system, normal) = if peer {
            let system = peer_pair(true, 3).0;
            let normal = fixture_with_publications(
                false,
                &[(
                    3,
                    vec![InitialHandleIntent {
                        target_slot: 5,
                        ..peer_intent(true)
                    }],
                )],
                &[(
                    3,
                    0,
                    MachineHandlePublicationProfile::PeerEndpoint { operation_mask: 3 },
                )],
            );
            (system, normal)
        } else {
            (
                fixture(true, &[]),
                fixture(
                    false,
                    &[
                        (2, vec![provider(2)]),
                        (
                            3,
                            vec![InitialHandleIntent {
                                target_slot: 5,
                                ..client(2)
                            }],
                        ),
                    ],
                ),
            )
        };
        let normal = bulk_reapprove(
            normal,
            3,
            &[(0, plan.clone())],
            vec![MachineBulkBufferWindowProfile {
                endpoint_client_slot: 5,
                mode: MachineBulkBufferMode::ReadBorrowed,
                ..bulk_profile()
            }],
        );
        bulk_source_case(&format!("sparse-client-{peer}"), &system, &normal, 7).unwrap();
    }
    for mode in [
        MachineBulkBufferMode::ReadBorrowed,
        MachineBulkBufferMode::WriteTransferred,
    ] {
        let (system, normal) = peer_pair(true, 3);
        let mut plan = bulk_plan(&provisioning_objects(&normal)[12].bytes);
        let generic = generic_bulk_fixture(false, mode);
        plan.mappings
            .push(bulk_plan(&provisioning_objects(&generic)[12].bytes).mappings[3]);
        let normal = bulk_reapprove(
            normal,
            3,
            &[(0, encode_root_image_plan(&plan).unwrap())],
            vec![MachineBulkBufferWindowProfile {
                mode,
                ..bulk_profile()
            }],
        );
        bulk_source_case(&format!("peer-{mode:?}"), &system, &normal, 7).unwrap();
    }
}

#[test]
fn approved_bulk_inputs_reject_reapproved_actual_selector_drift() {
    for system in [false, true] {
        let index = if system { 8 } else { 3 };
        for (label, mapping, slot, pages) in [
            ("slot-oob", 3, 1, 1),
            ("mapping-oob", 4, 0, 1),
            ("entry", 0, 0, 2),
            ("startup", 1, 0, 1),
            ("stack", 2, 0, 4),
            ("pages", 3, 0, 2),
        ] {
            let input = generic_bulk_fixture(system, MachineBulkBufferMode::WriteTransferred);
            let bad = bulk_reapprove(
                input,
                index,
                &[],
                vec![MachineBulkBufferWindowProfile {
                    owner_mapping_index: mapping,
                    endpoint_client_slot: slot,
                    page_count: pages,
                    ..bulk_profile()
                }],
            );
            let other = fixture(!system, &[]);
            let (sys, normal) = if system {
                (&bad, &other)
            } else {
                (&other, &bad)
            };
            assert_eq!(
                bulk_source_case(&format!("{system}-{label}"), sys, normal, 7),
                Err(M1BootSourceEncodeError::ApprovalMismatch),
                "{system}-{label}"
            );
        }
        for label in ["tls", "read-only", "secret"] {
            let input = generic_bulk_fixture(system, MachineBulkBufferMode::WriteTransferred);
            let mut plan = bulk_plan(&provisioning_objects(&input)[index * 4].bytes);
            match label {
                "tls" => plan.tls_mapping_index = 3,
                "read-only" => plan.mappings[3].write = false,
                _ => plan.mappings[3].security_class = MemorySecurityClass::SystemSecret,
            }
            let bad = bulk_reapprove(
                input,
                index,
                &[(0, encode_root_image_plan(&plan).unwrap())],
                vec![bulk_profile()],
            );
            let other = fixture(!system, &[]);
            let (sys, normal) = if system {
                (&bad, &other)
            } else {
                (&other, &bad)
            };
            assert_eq!(
                bulk_source_case(&format!("{system}-{label}"), sys, normal, 7),
                Err(M1BootSourceEncodeError::ApprovalMismatch),
                "{system}-{label}"
            );
        }
    }
}

#[test]
fn approved_bulk_inputs_reject_nonclient_mm_and_malformed_reapproved_mapping() {
    for system in [false, true] {
        let index = if system { 8 } else { 3 };
        for label in ["nonclient", "mm"] {
            let input = generic_bulk_fixture(system, MachineBulkBufferMode::WriteTransferred);
            let mut objects = provisioning_objects(&input);
            let original = InitialHandlePlanView::parse(&objects[index * 4 + 2].bytes)
                .unwrap()
                .intent(0)
                .unwrap();
            let intent = if label == "nonclient" {
                InitialHandleIntent {
                    source_kind: BootHandleSourceKind::BootMonotonicClock,
                    resource_key: 0,
                    source_root_index: NO_ROOT_INDEX,
                    interface_id: BOOT_MONOTONIC_CLOCK_INTERFACE_ID,
                    interface_revision: BOOT_MONOTONIC_CLOCK_INTERFACE_REVISION,
                    rights: CLOCK_RIGHT_READ_NOW,
                    resource_units: 0,
                    ..original
                }
            } else {
                InitialHandleIntent {
                    interface_id: shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_ID,
                    interface_revision: shared::memory_service::MM_SYSTEM_MEMORY_INTERFACE_REVISION,
                    ..original
                }
            };
            // Rebuild both provider and consumer through the original publication fixture.
            let mut producer = provider(2);
            producer.interface_id = intent.interface_id;
            producer.interface_revision = intent.interface_revision;
            let publications = if label == "nonclient" {
                vec![(
                    index,
                    0,
                    MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
                        operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
                        facet_policy_id: crate::qemu_virt_m1_c3::BOOT_CLOCK_FACET_POLICY_ID,
                    }),
                )]
            } else {
                vec![]
            };
            let rebuilt = fixture_with_publications(
                system,
                &[(2, vec![producer]), (index, vec![intent])],
                &publications,
            );
            let bad = bulk_reapprove(
                rebuilt,
                index,
                &[(0, objects.remove(index * 4).bytes)],
                vec![bulk_profile()],
            );
            let other = fixture(!system, &[]);
            let (sys, normal) = if system {
                (&bad, &other)
            } else {
                (&other, &bad)
            };
            assert_eq!(
                bulk_source_case(&format!("{system}-{label}"), sys, normal, 7),
                Err(M1BootSourceEncodeError::ApprovalMismatch)
            );
        }
        // These mapping bytes are already forbidden by the original RootImagePlan parser.
        // Reapproval cannot bypass that schema; they are not claimed as new-gate controls.
        for (label, field, value) in [
            ("execute", 2, 7u64),
            ("source-offset", 32, 4096),
            ("source-bytes", 40, 4096),
            ("guard-low", 48, 4096),
            ("guard-high", 56, 4096),
        ] {
            let input = generic_bulk_fixture(system, MachineBulkBufferMode::WriteTransferred);
            let mut bytes = provisioning_objects(&input)[index * 4].bytes.clone();
            let at = ROOT_IMAGE_PLAN_HEADER_BYTES + 3 * ROOT_IMAGE_MAPPING_BYTES + field;
            if field == 2 {
                bytes[at..at + 2].copy_from_slice(&(value as u16).to_le_bytes());
            } else {
                bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
            }
            assert!(RootImagePlanView::parse(&bytes).is_err());
            let bad = bulk_reapprove(input, index, &[(0, bytes)], vec![bulk_profile()]);
            let other = fixture(!system, &[]);
            let (sys, normal) = if system {
                (&bad, &other)
            } else {
                (&other, &bad)
            };
            assert_eq!(
                bulk_source_case(&format!("{system}-{label}"), sys, normal, 7),
                Err(M1BootSourceEncodeError::ApprovalMismatch)
            );
        }
    }
}

fn bulk_raw_build_profile() -> shared::boot_policy::M1RawStoreRootBuildProfile {
    let rows = core::array::from_fn::<_, 9, _>(|index| M1RawStoreCallerBinding {
        caller: M1_RAW_STORE_CALLERS[index],
        domain: RawStoreDomainId::new(index as u64 + 1).unwrap(),
        operation_mask: 1,
    });
    shared::boot_policy::M1RawStoreRootBuildProfile::new(
        M1RawStorePolicyProfile::new(&rows).unwrap(),
        6,
        3,
        8,
        9,
        2,
        11,
    )
    .unwrap()
}

#[test]
#[ignore = "emits the explicit pre-ELF RawStore input for the controlled native build"]
fn approved_bulk_emit_current_raw_compile_input() {
    let path = std::env::var_os("SCRIPTOS_M1_BULK_RAW_PROFILE_OUT")
        .expect("SCRIPTOS_M1_BULK_RAW_PROFILE_OUT");
    let source =
        crate::c3_profile::emit_m1_raw_store_root_source(bulk_raw_build_profile()).unwrap();
    std::fs::write(path, source).unwrap();
}

fn build_current_secret_parts(directory: &std::path::Path) {
    use crate::system_root_package::{NativeBuildContract, SystemRootBuildProvenance};
    let signing = SigningKey::from_bytes(&[0x53; 32]);
    let provenance = || SystemRootBuildProvenance {
        source_revision_digest: [0xa5; 32],
        source_content_digest: [0xa5; 32],
        native_build: NativeBuildContract {
            compiler: b"syntheticNativeBuild",
            target_spec: b"syntheticNativeBuild",
            cargo: b"syntheticNativeBuild",
            codegen: b"syntheticNativeBuild",
            linker_script: b"syntheticNativeBuild",
        },
        build_environment_digest: [0xa5; 32],
        builder_identity: [0xa5; 32],
        trust_policy_epoch: 1,
        signing_key: &signing,
    };
    let raw_elf = std::fs::read(
        std::env::var_os("SCRIPTOS_M1_RAW_STORE_ROOT_ELF").expect("SCRIPTOS_M1_RAW_STORE_ROOT_ELF"),
    )
    .unwrap();
    let entropy_elf = std::fs::read(
        std::env::var_os("SCRIPTOS_M1_ENTROPY_ROOT_ELF").expect("SCRIPTOS_M1_ENTROPY_ROOT_ELF"),
    )
    .unwrap();
    let raw = crate::c3_system_boot::build_m1_raw_store_root_artifact(
        &raw_elf,
        crate::c3_system_boot::C3SystemRootBuildPolicy {
            root_image_bytes_object: 23,
            stack_bytes: 512 * 1024,
            system_workspace_id: 8,
            workspace_generation: 1,
            identity_policy_revision: 1,
            charge_policy_revision: 1,
        },
        provenance(),
        bulk_raw_build_profile(),
        None,
    )
    .unwrap();
    let entropy = crate::c3_system_boot::build_m1_entropy_root_artifact(
        &entropy_elf,
        crate::entropy_root::EntropyRootBuildPolicy {
            root_image_bytes_object: 27,
            stack_bytes: 64 * 1024,
            system_workspace_id: 8,
            workspace_generation: 1,
            identity_policy_revision: 1,
            charge_policy_revision: 1,
        },
        provenance(),
        None,
    )
    .unwrap();
    raw.m1_raw_store_machine_boot_root_profile(bulk_raw_build_profile())
        .unwrap();
    entropy.m1_machine_boot_root_profile().unwrap();
    std::fs::create_dir_all(directory).unwrap();
    for (name, parts) in [
        (
            "raw-store",
            [
                raw.plan(),
                raw.image(),
                raw.initial_handle_plan(),
                raw.execution_context(),
                raw.build_provenance_attestation(),
            ],
        ),
        (
            "entropy",
            [
                entropy.plan(),
                entropy.image(),
                entropy.initial_handle_plan(),
                entropy.execution_context(),
                entropy.build_provenance_attestation(),
            ],
        ),
    ] {
        for (kind, bytes) in ["plan", "image", "handles", "context", "provenance"]
            .into_iter()
            .zip(parts)
        {
            std::fs::write(directory.join(format!("{name}.{kind}")), bytes).unwrap();
        }
    }
}

fn actual_secret_system_fixture(directory: &std::path::Path) -> NormalFixture {
    let load =
        |name: &str, kind: &str| std::fs::read(directory.join(format!("{name}.{kind}"))).unwrap();
    let raw_handles = load("raw-store", "handles");
    let entropy_handles = load("entropy", "handles");
    let intents = |bytes: &[u8]| {
        let view = InitialHandlePlanView::parse(bytes).unwrap();
        (0..view.header().entry_count as usize)
            .map(|i| view.intent(i).unwrap())
            .collect::<Vec<_>>()
    };
    let raw = intents(&raw_handles);
    let entropy = intents(&entropy_handles);
    let provider_from = |client: InitialHandleIntent, root: u32| InitialHandleIntent {
        target_slot: 0,
        source_kind: BootHandleSourceKind::EndpointProvider,
        source_root_index: root,
        rights: ENDPOINT_RIGHT_RECEIVE,
        ..client
    };
    let mut rows = vec![
        (1, vec![provider_from(raw[4], 1)]),
        (5, raw.clone()),
        (6, entropy.clone()),
    ];
    let base = system_fixture();
    let mut publications = vec![(
        5,
        1,
        MachineHandlePublicationProfile::Endpoint(
            &crate::qemu_virt_m1_c3::RAW_STORE_SERVICE_ENDPOINT_POLICY,
        ),
    )];
    for (root, client) in [(3, raw[3]), (4, entropy[1])] {
        let bundle = BootBundleView::parse(&base.bytes).unwrap();
        let mut device = InitialHandlePlanView::parse(bundle.object_bytes(root * 4 + 2).unwrap())
            .unwrap()
            .intent(0)
            .unwrap();
        device.target_slot = 1;
        rows.push((root, vec![provider_from(client, root as u32), device]));
        publications.push((
            root,
            1,
            base.approved.roots().roots()[root].initial_handles[0].publication,
        ));
    }
    for root in [5, 6] {
        publications.push((
            root,
            2,
            MachineHandlePublicationProfile::MachineFacet(MachineFacetPolicyProfile {
                operation_set_id: BOOT_MONOTONIC_CLOCK_OPERATION_SET_ID,
                facet_policy_id: crate::qemu_virt_m1_c3::BOOT_CLOCK_FACET_POLICY_ID,
            }),
        ));
    }
    let input = fixture_with_publications(true, &rows, &publications);
    let mut objects = provisioning_objects(&input);
    let mut roots = input.approved.roots().roots().to_vec();
    for (index, name, profiles) in [
        (
            5,
            "raw-store",
            crate::qemu_virt_m1_c3::raw_store_bulk_buffer_profiles(3, 4)
                .unwrap()
                .to_vec(),
        ),
        (
            6,
            "entropy",
            vec![crate::qemu_virt_m1_c3::entropy_source_bulk_profile(3).unwrap()],
        ),
    ] {
        let plan_bytes = load(name, "plan");
        let image = load(name, "image");
        let plan = RootImagePlanView::parse(&plan_bytes).unwrap();
        let startup = plan
            .validate_image_bytes((index * 4 + 3) as u32, &image)
            .unwrap();
        roots[index].entry_contract = startup.header().entry_contract;
        roots[index].package_revision_digest = plan.header().package_revision_digest;
        let context = encode_execution_context(BootExecutionContextPlan {
            root_role_id: roots[index].root_role_id,
            system_workspace_id: roots[index].system_workspace_id,
            workspace_generation: roots[index].workspace_generation,
            identity_policy_revision: roots[index].identity_policy_revision,
            charge_policy_revision: roots[index].charge_policy_revision,
            package_revision_digest: roots[index].package_revision_digest,
        })
        .unwrap();
        assert_eq!(context, load(name, "context"));
        objects[index * 4].bytes = plan_bytes;
        objects[index * 4 + 1].bytes = context;
        objects[index * 4 + 2].bytes = load(name, "handles");
        objects[index * 4 + 3].bytes = image;
        let handle_digest =
            boot_object_digest(objects[index * 4 + 2].kind, &objects[index * 4 + 2].bytes);
        let handles = InitialHandlePlanView::parse(&objects[index * 4 + 2].bytes).unwrap();
        roots[index].initial_handle_plan_digest = handle_digest;
        roots[index].grant_policy_revision = handles.header().grant_policy_revision;
        roots[index].initial_handles = Box::leak(
            roots[index]
                .initial_handles
                .iter()
                .map(|handle| MachineInitialHandlePolicy {
                    initial_handle_plan_digest: handle_digest,
                    ..*handle
                })
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        );
        roots[index].root_image_plan_digest =
            boot_object_digest(objects[index * 4].kind, &objects[index * 4].bytes);
        roots[index].execution_context_digest =
            boot_object_digest(objects[index * 4 + 1].kind, &objects[index * 4 + 1].bytes);
        roots[index].root_image_bytes_digest =
            boot_object_digest(objects[index * 4 + 3].kind, &objects[index * 4 + 3].bytes);
        roots[index].bulk_buffer_windows = Box::leak(profiles.into_boxed_slice());
    }
    // Explicit host fixture ceilings use the original published SYSTEM dimensions.
    // They are not new production ceilings or a physical-resource admission proof.
    let limits = crate::qemu_virt_m1_c3::SYSTEM_MEMORY_POLICY.workspace;
    let memory_rows = Box::leak(
        roots
            .iter()
            .map(|root| MachineBootRootMemoryPolicy {
                root_role_id: root.root_role_id,
                limits: crate::qemu_virt_m1_c3::ROOT_MEMORY_LIMITS[0].limits,
            })
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    let memory = Box::leak(Box::new(BootServiceSetMemoryPolicyProfile {
        workspace: limits,
        roots: memory_rows,
        reserves: input.approved.roots().runtime_memory().unwrap().reserves,
    }));
    let roots = Box::leak(roots.into_boxed_slice());
    let set = BootServiceSetPolicyProfile::new_with_runtime_memory(roots, memory).unwrap();
    let approved = M1WorkspaceBootPolicyProfile::new(
        true,
        set,
        input.approved.kernel_revision_digest(),
        input.approved.kernel_plan_digest(),
        input.approved.kernel_image_digest(),
    )
    .unwrap();
    NormalFixture {
        bytes: local_bundle_from_objects(roots, 7, objects),
        approved,
        kernel: input.kernel,
    }
}

#[test]
#[ignore = "requires current M1 RawStore/Entropy native ELFs and a controlled artifact output directory"]
fn approved_bulk_inputs_preserve_actual_raw12_entropy20_secret_windows() {
    let directory = std::path::PathBuf::from(
        std::env::var_os("SCRIPTOS_B1_SYSTEM_ARTIFACT_DIR")
            .expect("SCRIPTOS_B1_SYSTEM_ARTIFACT_DIR"),
    );
    build_current_secret_parts(&directory);
    let system = actual_secret_system_fixture(&directory);
    assert_eq!(
        system.approved.roots().roots()[5].direct_dependency_mask,
        12
    );
    assert_eq!(
        system.approved.roots().roots()[6].direct_dependency_mask,
        20
    );
    validate_approved_local_bundle(&system.bytes, system.approved, &system.kernel, 7).unwrap();
    let normal = fixture(false, &[]);
    for generation in [7, 8] {
        bulk_source_case(
            &format!("actual-secret-{generation}"),
            &system,
            &normal,
            generation,
        )
        .unwrap();
    }
    for index in [5, 6] {
        for label in ["ordinary", "mode", "page-count", "slot"] {
            let input = actual_secret_system_fixture(&directory);
            let mut plan = bulk_plan(&provisioning_objects(&input)[index * 4].bytes);
            let mut profiles = input.approved.roots().roots()[index]
                .bulk_buffer_windows
                .to_vec();
            match label {
                "ordinary" => {
                    plan.mappings[profiles[0].owner_mapping_index as usize].security_class =
                        MemorySecurityClass::Ordinary
                }
                "mode" => profiles[0].mode = MachineBulkBufferMode::ReadBorrowed,
                "page-count" => profiles[0].page_count += 1,
                _ => profiles[0].endpoint_client_slot = 0,
            }
            let input = bulk_reapprove(
                input,
                index,
                &[(0, encode_root_image_plan(&plan).unwrap())],
                profiles,
            );
            assert_eq!(
                bulk_source_case(&format!("actual-{index}-{label}"), &input, &normal, 7),
                Err(M1BootSourceEncodeError::ApprovalMismatch)
            );
        }
    }
}

#[test]
fn approved_bulk_inputs_reject_reapproved_nonzeroed_and_write_only_windows() {
    for system in [false, true] {
        let index = if system { 8 } else { 3 };
        for label in ["private-image", "write-only", "env"] {
            let input = generic_bulk_fixture(system, MachineBulkBufferMode::ReadBorrowed);
            let objects = provisioning_objects(&input);
            let mut plan = bulk_plan(&objects[index * 4].bytes);
            let mut image = objects[index * 4 + 3].bytes.clone();
            let plan_bytes = if label == "env" || label == "write-only" {
                let mut bytes = objects[index * 4].bytes.clone();
                if label == "env" {
                    bytes[116..120].copy_from_slice(&3u32.to_le_bytes());
                } else {
                    let at = ROOT_IMAGE_PLAN_HEADER_BYTES + 3 * ROOT_IMAGE_MAPPING_BYTES + 2;
                    bytes[at..at + 2].copy_from_slice(&2u16.to_le_bytes());
                }
                assert!(RootImagePlanView::parse(&bytes).is_err());
                bytes
            } else {
                if label == "private-image" {
                    plan.mappings[3].kind = RootImageMappingKind::PrivateImage;
                    plan.mappings[3].source_offset = image.len() as u64;
                    plan.mappings[3].source_bytes = ROOT_PAGE_BYTES;
                    image.resize(image.len() + ROOT_PAGE_BYTES as usize, 0);
                } else {
                    plan.mappings[3].read = false;
                }
                let bytes = encode_root_image_plan(&plan).unwrap();
                RootImagePlanView::parse(&bytes)
                    .unwrap()
                    .validate_image_bytes((index * 4 + 3) as u32, &image)
                    .unwrap();
                bytes
            };
            let bad = bulk_reapprove(
                input,
                index,
                &[(0, plan_bytes), (3, image)],
                vec![MachineBulkBufferWindowProfile {
                    mode: MachineBulkBufferMode::ReadBorrowed,
                    ..bulk_profile()
                }],
            );
            let other = fixture(!system, &[]);
            let (sys, normal) = if system {
                (&bad, &other)
            } else {
                (&other, &bad)
            };
            assert_eq!(
                bulk_source_case(&format!("{system}-{label}"), sys, normal, 7),
                Err(M1BootSourceEncodeError::ApprovalMismatch)
            );
        }
    }
}
