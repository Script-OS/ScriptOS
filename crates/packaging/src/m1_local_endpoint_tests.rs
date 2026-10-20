// Reapproved local plans must still describe an actual local endpoint graph.
// These are synthetic host construction inputs, not production NORMAL grants.
use shared::kernel_abi::{ENDPOINT_RIGHT_INVOKE, ENDPOINT_RIGHT_RECEIVE};

const KEY: u64 = 0x707;

fn provider(root: usize) -> InitialHandleIntent {
    InitialHandleIntent {
        target_slot: 0,
        source_kind: BootHandleSourceKind::EndpointProvider,
        resource_key: KEY,
        source_root_index: root as u32,
        interface_revision: shared::package_catalog_service::INTERFACE_REVISION,
        rights: ENDPOINT_RIGHT_RECEIVE,
        operation_budget: 1,
        delegation_depth: 0,
        resource_units: 1,
        interface_id: shared::package_catalog_service::INTERFACE_ID,
    }
}

fn client(root: usize) -> InitialHandleIntent {
    InitialHandleIntent {
        source_kind: BootHandleSourceKind::EndpointClient,
        rights: ENDPOINT_RIGHT_INVOKE,
        ..provider(root)
    }
}

fn fixture(system: bool, rows: &[(usize, Vec<InitialHandleIntent>)]) -> NormalFixture {
    fixture_with_publications(system, rows, &[])
}

#[test]
fn approved_system_issuer_uses_the_local_slot_not_the_plan_record_index() {
    let positive = fixture(true, &[]);
    let handles = InitialHandlePlanView::parse(
        BootBundleView::parse(&positive.bytes)
            .unwrap()
            .object_bytes(8 * 4 + 2)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(handles.header().entry_count, 1);
    let intent = handles.intent(0).unwrap();
    assert_eq!(
        intent.target_slot,
        shared::system_boot::ASSEMBLER_SYSTEM_ISSUER_SLOT
    );
    assert!(validate_approved_local_bundle(
        &positive.bytes,
        positive.approved,
        &positive.kernel,
        7,
    )
    .is_ok());
    let wrong = fixture_with_publications(
        true,
        &[(
            8,
            vec![InitialHandleIntent {
                target_slot: 4,
                ..intent
            }],
        )],
        &[(
            8,
            0,
            positive.approved.roots().roots()[8].initial_handles[0].publication,
        )],
    );
    assert_eq!(
        validate_approved_local_bundle(&wrong.bytes, wrong.approved, &wrong.kernel, 7),
        Err(M1BootSourceEncodeError::ApprovalMismatch),
    );
}

fn fixture_with_publications(
    system: bool,
    rows: &[(usize, Vec<InitialHandleIntent>)],
    publications: &[(usize, u32, MachineHandlePublicationProfile)],
) -> NormalFixture {
    let base = if system {
        system_fixture().approved
    } else {
        normal_fixture().approved
    };
    let mut roots = base.roots().roots().to_vec();
    let elf = crate::elf_page_template::tests::formal_fixture();
    let kernel = build_kernel_elf_artifact(
        &elf,
        KernelElfBuildPolicy {
            kernel_image_bytes_object: base.kernel_image_object_index(),
            stack_bytes: 64 * 1024,
            page_table_bytes: 256 * 1024,
        },
    )
    .unwrap();
    let original = local_bundle_bytes(base, &kernel, 7, None);
    let view = BootBundleView::parse(&original).unwrap();
    let mut objects: Vec<_> = (0..view.header().object_count as usize)
        .map(|index| BootBundleObject {
            kind: view.object(index).unwrap().kind,
            bytes: view.object_bytes(index).unwrap().to_vec(),
        })
        .collect();
    for (index, intents) in rows {
        let mut intents = intents.clone();
        if system
            && *index == 8
            && !intents
                .iter()
                .any(|intent| intent.source_kind == BootHandleSourceKind::SystemLaunchIssuer)
        {
            intents.push(
                crate::qemu_virt_m1_c3::m1_assembler_initial_handle_intents(true)
                    [shared::system_boot::ASSEMBLER_SYSTEM_ISSUER_SLOT as usize],
            );
        }
        let bytes = encode_initial_handle_plan(1, &intents).unwrap();
        let digest = boot_object_digest(BootObjectKind::InitialHandlePlan, &bytes);
        objects[index * 4 + 2].bytes = bytes;
        let root = &mut roots[*index];
        root.initial_handle_plan_digest = digest;
        root.initial_handle_count = intents.len() as u32;
        root.initial_handles = Box::leak(
            intents
                .iter()
                .enumerate()
                .map(|(handle_index, intent)| MachineInitialHandlePolicy {
                    initial_handle_plan_digest: digest,
                    handle_index: handle_index as u32,
                    deadline_window_ticks: 10,
                    publication: if let Some((_, _, publication)) =
                        publications.iter().find(|(root_index, handle, _)| {
                            root_index == index && *handle == handle_index as u32
                        }) {
                        *publication
                    } else if intent.source_kind == BootHandleSourceKind::SystemLaunchIssuer {
                        // Preserve the independent base approval while reapproving this plan.
                        base.roots().roots()[*index].initial_handles[0].publication
                    } else if intent.source_kind == BootHandleSourceKind::EndpointProvider {
                        MachineHandlePublicationProfile::Endpoint(
                            &crate::qemu_virt_m1_c3::PACKAGE_ENDPOINT_POLICY,
                        )
                    } else {
                        MachineHandlePublicationProfile::None
                    },
                })
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        );
    }
    let roots = Box::leak(roots.into_boxed_slice());
    let root_set = BootServiceSetPolicyProfile::new_with_runtime_memory(
        roots,
        base.roots().runtime_memory().unwrap(),
    )
    .unwrap();
    let approved = M1WorkspaceBootPolicyProfile::new(
        system,
        root_set,
        base.kernel_revision_digest(),
        base.kernel_plan_digest(),
        base.kernel_image_digest(),
    )
    .unwrap();
    let bytes = local_bundle_from_objects(roots, 7, objects);
    NormalFixture {
        approved,
        kernel,
        bytes,
    }
}

#[test]
fn approved_local_endpoint_graph_accepts_direct_and_transitive_providers() {
    for system in [false, true] {
        let consumer = if system { 8 } else { 3 };
        for provider_root in [1, 2] {
            let input = fixture(
                system,
                &[
                    (provider_root, vec![provider(provider_root)]),
                    (consumer, vec![client(provider_root)]),
                ],
            );
            assert_eq!(
                validate_approved_local_bundle(&input.bytes, input.approved, &input.kernel, 7),
                Ok(()),
            );
        }
    }
}

#[test]
fn approved_local_endpoint_graph_rejects_reapproved_invalid_plans() {
    for system in [false, true] {
        let consumer = if system { 8 } else { 3 };
        let mut wrong_key = client(2);
        wrong_key.resource_key += 1;
        let mut wrong_interface = client(2);
        wrong_interface.interface_id[0] ^= 1;
        let mut wrong_revision = client(2);
        wrong_revision.interface_revision += 1;
        let mut wrong_queue = client(2);
        wrong_queue.resource_units += 1;
        for (label, rows) in [
            ("missing", vec![(consumer, vec![client(2)])]),
            (
                "foreign local index",
                vec![(consumer, vec![client(if system { 9 } else { 7 })])],
            ),
            (
                "self",
                vec![(
                    consumer,
                    vec![
                        provider(consumer),
                        InitialHandleIntent {
                            target_slot: 1,
                            ..client(consumer)
                        },
                    ],
                )],
            ),
            (
                "provider owner",
                vec![(2, vec![provider(1)]), (consumer, vec![client(2)])],
            ),
            (
                "duplicate key",
                vec![
                    (1, vec![provider(1)]),
                    (2, vec![provider(2)]),
                    (consumer, vec![client(2)]),
                ],
            ),
            (
                "wrong key",
                vec![(2, vec![provider(2)]), (consumer, vec![wrong_key])],
            ),
            (
                "wrong interface",
                vec![(2, vec![provider(2)]), (consumer, vec![wrong_interface])],
            ),
            (
                "wrong revision",
                vec![(2, vec![provider(2)]), (consumer, vec![wrong_revision])],
            ),
            (
                "wrong queue",
                vec![(2, vec![provider(2)]), (consumer, vec![wrong_queue])],
            ),
            (
                "missing ancestry",
                vec![
                    (2, vec![client(consumer)]),
                    (consumer, vec![provider(consumer)]),
                ],
            ),
        ] {
            let input = fixture(system, &rows);
            assert!(BootBundleView::parse(&input.bytes).is_ok());
            assert_eq!(
                validate_approved_local_bundle(&input.bytes, input.approved, &input.kernel, 7),
                Err(M1BootSourceEncodeError::ApprovalMismatch),
                "{system}: {label}",
            );
        }
    }
}

#[test]
fn approved_source_cannot_satisfy_a_normal_client_from_a_system_provider() {
    let system = fixture(true, &[(2, vec![provider(2)])]);
    let normal = fixture(false, &[(3, vec![client(2)])]);
    let topology = make_topology(system.approved, normal.approved);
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
    assert_eq!(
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
                page_table_bytes: 256 * 1024
            },
            KernelElfBuildPolicy {
                kernel_image_bytes_object: 17,
                stack_bytes: 64 * 1024,
                page_table_bytes: 256 * 1024
            },
            manifest,
            7,
        ),
        Err(M1BootSourceEncodeError::ApprovalMismatch),
    );
    // The exact same key is legal when this NORMAL bundle has its own approved provider.
    let normal = fixture(false, &[(2, vec![provider(2)]), (3, vec![client(2)])]);
    let topology = make_topology(system.approved, normal.approved);
    let manifest = machine_for(topology);
    let source = encode_approved_m1_boot_source(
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
    .unwrap();
    let policy = M1BootSourcePolicy::from_manifest(manifest, 7).unwrap();
    let parsed = M1BootSourceView::parse(&source, policy, &m1_boot_source_digest(&source)).unwrap();
    assert_eq!(parsed.normal_digest(), boot_bundle_digest(&normal.bytes));
    assert_eq!(parsed.system_digest(), boot_bundle_digest(&system.bytes));
}

fn pm_start_rows(system: bool, consumer: usize, client: InitialHandleIntent)
    -> Vec<(usize, Vec<InitialHandleIntent>)>
{
    let mut intents = Vec::new();
    if system && consumer == 8 {
        intents.push(crate::qemu_virt_m1_c3::m1_assembler_initial_handle_intents(true)
            [shared::system_boot::ASSEMBLER_SYSTEM_ISSUER_SLOT as usize]);
    }
    intents.push(client);
    vec![(consumer, intents)]
}

#[test]
fn approved_pm_start_endpoint_is_local_to_each_workspace_and_only_its_assembler() {
    for (system, assembler, root_count) in [(false, 3, 4), (true, 8, 9)] {
        let client = *crate::qemu_virt_m1_c3::m1_assembler_initial_handle_intents(system)
            .iter()
            .find(|intent| intent.resource_key == crate::qemu_virt_m1_c3::PM_START_RESOURCE_KEY)
            .unwrap();
        let rows = pm_start_rows(system, assembler, client);
        let positive = fixture(system, &rows);
        assert_eq!(validate_approved_local_bundle(&positive.bytes, positive.approved, &positive.kernel, 7), Ok(()));
        let bundle = BootBundleView::parse(&positive.bytes).unwrap();
        let pm = InitialHandlePlanView::parse(bundle.object_bytes(2).unwrap()).unwrap();
        let provider = pm.intent_at_slot(root_count + 1).unwrap();
        assert_eq!(pm.header().entry_count, root_count + 2);
        assert_eq!(provider.source_kind, BootHandleSourceKind::EndpointProvider);
        assert_eq!(provider.source_root_index, 0);
        assert_eq!(client.source_kind, BootHandleSourceKind::EndpointClient);
        assert_eq!(client.source_root_index, 0);
        assert_eq!(client.resource_key, provider.resource_key);
        assert_eq!(client.interface_id, shared::process_service::INTERFACE_ID);
        assert_eq!(client.interface_revision, shared::process_service::INTERFACE_REVISION);
        let unauthorized = fixture(system, &pm_start_rows(system, 2, client));
        assert_eq!(validate_approved_local_bundle(&unauthorized.bytes, unauthorized.approved,
            &unauthorized.kernel, 7), Err(M1BootSourceEncodeError::ApprovalMismatch),
            "independent reapproval cannot give Audit the PM StartPermit lane");
        for changed in [
            InitialHandleIntent { source_root_index: 1, ..client },
            InitialHandleIntent { target_slot: 7, ..client },
            InitialHandleIntent { resource_units: client.resource_units + 1, ..client },
            InitialHandleIntent { operation_budget: 2, ..client },
        ] {
            let negative = fixture(system, &pm_start_rows(system, assembler, changed));
            assert_eq!(validate_approved_local_bundle(&negative.bytes, negative.approved,
                &negative.kernel, 7), Err(M1BootSourceEncodeError::ApprovalMismatch));
        }
    }
}

#[test]
fn approved_pm_start_endpoint_rejects_reapproved_wider_invocation_contract() {
    for system in [false, true] {
        let mut rule = crate::qemu_virt_m1_c3::PM_START_INVOCATION_RULES[0];
        rule.maximum_inline_words = 1;
        let policy = Box::leak(Box::new(shared::boot_policy::MachineEndpointPolicyProfile {
            rules: Box::leak(Box::new([rule])),
            ..crate::qemu_virt_m1_c3::PM_START_ENDPOINT_POLICY
        }));
        assert!(policy.is_well_formed(), "negative is a valid producer profile with the wrong PM contract");
        let root_count = if system { 9 } else { 4 };
        let input = fixture_with_publications(system,
            &[(0, crate::qemu_virt_m1_c3::m1_pm_initial_handle_intents(system).to_vec())],
            &[(0, root_count + 1, MachineHandlePublicationProfile::Endpoint(policy))]);
        assert_eq!(validate_approved_local_bundle(&input.bytes, input.approved, &input.kernel, 7),
            Err(M1BootSourceEncodeError::ApprovalMismatch));
    }
}

#[test]
fn pm_start_local_approval_cannot_be_reapproved_across_workspaces() {
    let client = *crate::qemu_virt_m1_c3::m1_assembler_initial_handle_intents(false).last().unwrap();
    let input = fixture(false, &pm_start_rows(false, 3, client));
    let mut roots = input.approved.roots().roots().to_vec();
    roots[3].system_workspace_id = roots[0].system_workspace_id + 1;
    // The original root-set constructor rejects this before a source bundle can
    // acquire independent approval. Do not fabricate a profile past that boundary.
    assert!(BootServiceSetPolicyProfile::new_with_runtime_memory(&roots,
        input.approved.roots().runtime_memory().unwrap()).is_none());
}
