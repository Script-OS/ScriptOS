//! Actual signed Native builds. Synthetic graph metadata has separate tests.
use packaging::dependency_bindings::{
    ContentBinding, ContentProvider, DependencyBindings, Error, PackageInput, ServiceBinding,
    MAX_BINDINGS_PER_KIND, MAX_PACKAGES,
};
use packaging::native_elf::ProvenanceError;
use shared::build_provenance::{
    provenance_signing_key_id, BuildProvenanceError, TrustedProvenanceKey,
};
use shared::package_manifest::PackageManifest;

macro_rules! content {
    ($name:literal) => {
        include_bytes!(concat!("fixtures/native-content/", $name)).as_slice()
    };
}
macro_rules! evidence {
    ($name:literal) => {
        include_bytes!(concat!("fixtures/native-provenance/", $name)).as_slice()
    };
}
const CONTRACT: &[u8] = content!("answer.contract");
const FULL: [PackageInput<'static>; 3] = [
    PackageInput {
        manifest: content!("consumer.manifest"),
        objects: &[
            CONTRACT,
            content!("consumer.elf"),
            content!("consumer.entry-contract"),
        ],
        provenance: evidence!("consumer.provenance"),
    },
    PackageInput {
        manifest: content!("provider1.manifest"),
        objects: &[CONTRACT, content!("provider1.elf")],
        provenance: evidence!("provider1.provenance"),
    },
    PackageInput {
        manifest: content!("provider2.manifest"),
        objects: &[CONTRACT, content!("provider2.elf")],
        provenance: evidence!("provider2.provenance"),
    },
];
const STRIPPED: [PackageInput<'static>; 3] = [
    PackageInput {
        manifest: content!("consumer-no-sections.manifest"),
        objects: &[
            CONTRACT,
            content!("consumer-no-sections.elf"),
            content!("consumer.entry-contract"),
        ],
        provenance: evidence!("consumer-no-sections.provenance"),
    },
    PackageInput {
        manifest: content!("provider1-no-sections.manifest"),
        objects: &[CONTRACT, content!("provider1-no-sections.elf")],
        provenance: evidence!("provider1-no-sections.provenance"),
    },
    PackageInput {
        manifest: content!("provider2-no-sections.manifest"),
        objects: &[CONTRACT, content!("provider2-no-sections.elf")],
        provenance: evidence!("provider2-no-sections.provenance"),
    },
];
fn trusted() -> TrustedProvenanceKey {
    let public = evidence!("builder.pub").try_into().unwrap();
    TrustedProvenanceKey::new(provenance_signing_key_id(public), public).unwrap()
}
fn edge(consumer: u16, provider: u16) -> ContentBinding {
    ContentBinding {
        consumer,
        slot: 9,
        provider: Some(ContentProvider {
            node: provider,
            export: 0,
            executable: Some(0),
        }),
    }
}
fn check<'a>(
    inputs: &[PackageInput<'a>],
    content: &[ContentBinding],
    services: &[ServiceBinding],
) -> Result<DependencyBindings<'a>, Error> {
    DependencyBindings::check(inputs, content, services, 1, &[trusted()])
}
fn copy_input(input: &PackageInput<'static>) -> PackageInput<'static> {
    PackageInput {
        manifest: input.manifest,
        objects: input.objects,
        provenance: input.provenance,
    }
}

#[test]
fn checked_entry_contract_borrows_original_bytes_and_rejects_unknown_indices() {
    let graph = check(&FULL, &[edge(0, 1)], &[]).unwrap();
    let contract = graph.entry_contract(0, 0).unwrap();
    assert_eq!(contract.as_bytes().as_ptr(), FULL[0].objects[2].as_ptr());
    assert!(matches!(
        graph.entry_contract(u16::MAX, 0),
        Err(Error::Reference)
    ));
    assert!(matches!(
        graph.entry_contract(0, u16::MAX),
        Err(Error::Reference)
    ));
}

#[test]
fn actual_two_providers_change_only_the_chosen_dependency_closure() {
    for inputs in [&FULL, &STRIPPED] {
        let one = check(inputs, &[edge(0, 1)], &[]).unwrap();
        let two = check(inputs, &[edge(0, 2)], &[]).unwrap();
        let self_revision = PackageManifest::parse(inputs[0].manifest)
            .unwrap()
            .revision_digest();
        let first = one.dependency_projection(0).unwrap();
        let second = two.dependency_projection(0).unwrap();
        assert_eq!(&first[..2], &2u16.to_le_bytes());
        assert_eq!(&first[2..34], &self_revision);
        // Consumer and its exact edge labels are identical; only the reachable
        // provider self revision changes. The third node is not pulled in.
        assert_eq!(&first[..50], &second[..50]);
        assert_eq!(first.len(), 86);
        for (bytes, provider) in [(&first, 1), (&second, 2)] {
            let revision = PackageManifest::parse(inputs[provider].manifest)
                .unwrap()
                .revision_digest();
            assert_eq!(&bytes[50..82], &revision);
        }
        assert_ne!(first, second);
        assert_ne!(one.dependency_digest(0), two.dependency_digest(0));
        assert_eq!(
            one.dependency_digest(1),
            two.dependency_digest(1),
            "unrelated consumer choices cannot change the provider projection"
        );
        let minimal = check(&inputs[..2], &[edge(0, 1)], &[]).unwrap();
        assert_eq!(minimal.dependency_projection(0), Ok(first));
    }
}

#[test]
fn actual_provider_choices_bind_imported_assembly_action_and_load_cache() {
    use packaging::external_views::ExternalViews;
    use packaging::initial_capability_bindings::{
        Deployment, DeploymentRealm, GrantChoice, GrantLimits, SlotChoice, Source,
    };
    use packaging::namespace_bindings::{
        ActionView, ActionVisibility, NamespaceBindings, NamespaceInput, TmpPolicy,
    };
    use packaging::native_capability_bindings::{InstanceInput, NativeCapabilityBindings};
    use packaging::native_deployment_bindings::{
        NativeAction, NativeDeploymentBindings, NativeSelectionProjection, UserLimits,
        WorkspaceIsolation, WorkspacePolicy, WorkspaceSelectionProjection,
    };
    use packaging::native_load_plan::{
        Error as PlanError, NativeLoadPlan, NativeLoadPlanProjection,
    };
    use packaging::state_bindings::{self, StateBindings};
    use shared::environment_policy::EnvironmentPolicy;
    use shared::resource_policy::ResourceLimits;

    for inputs in [&FULL, &STRIPPED] {
        // Both graphs borrow the exact same signed consumer manifest, original
        // ELF and provenance. Only the selected, independently built provider
        // changes; neither this fixture nor the checker rewrites consumer self.
        let derive = |provider, other: Option<(&[u8], &[u8], &[u8])>| {
            let graph = check(inputs, &[edge(0, provider)], &[]).unwrap();
            let states = StateBindings::check(
                &inputs
                    .iter()
                    .map(|input| state_bindings::PackageInput {
                        manifest: input.manifest,
                        objects: input.objects,
                        workspace: 7,
                        user: Some(11),
                    })
                    .collect::<Vec<_>>(),
                &[],
            )
            .unwrap();
            let namespace = NamespaceBindings::check(
                &graph,
                &states,
                &ExternalViews::check(&[]).unwrap(),
                NamespaceInput {
                    node: 0,
                    workspace: 7,
                    user: Some(11),
                    deployment: "consumer",
                    actions: ActionView {
                        assembler_deployment: "assembler",
                        visibility: ActionVisibility::AllAuthorized,
                    },
                    tmp: TmpPolicy {
                        max_bytes: 0,
                        max_entries: 0,
                    },
                    aliases: &[],
                    data: &[],
                    mounts: &[],
                },
            )
            .unwrap();
            let choices = [Source::ProcessSelf, Source::Namespace]
                .into_iter()
                .enumerate()
                .map(|(index, source)| SlotChoice {
                    target_slot: index as u32,
                    grant: Some(GrantChoice {
                        source,
                        limits: GrantLimits {
                            rights: if index == 0 {
                                shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER
                            } else {
                                0
                            },
                            operation_budget: 1,
                            max_lease_ticks: 1,
                            delegation_depth: 0,
                        },
                    }),
                })
                .collect::<Vec<_>>();
            let capabilities = NativeCapabilityBindings::check(
                &graph,
                &[InstanceInput {
                    root: 0,
                    entry: 0,
                    executable: 0,
                    deployment: Deployment {
                        workspace: 7,
                        realm: DeploymentRealm::User(11),
                        key: "consumer",
                    },
                    namespace: &namespace,
                    uses: &[],
                    policies: &[],
                    choices: &choices,
                    environment: EnvironmentPolicy::NoEnvironment,
                }],
                &[],
            )
            .unwrap();
            let limits = ResourceLimits {
                period_ns: 1000,
                cpu_time_ns: 1000,
                io_bytes: 0,
                virtual_pages: 8,
                preserve_pages: 8,
                resident_pages: 8,
                io_queue_entries: 0,
                processes: 1,
                threads: 1,
                handle_entries: 2,
                inbound_invocations: 0,
            };
            let owner = WorkspacePolicy {
                workspace: 7,
                isolation: WorkspaceIsolation::VirtualMachine,
                assembler_deployment: "assembler",
                limits,
            };
            let checked = NativeDeploymentBindings::check(
                &capabilities,
                &[owner],
                &[UserLimits {
                    workspace: 7,
                    user: 11,
                    limits,
                }],
                &[limits],
                &[NativeAction {
                    name: "run",
                    instance: 0,
                }],
                &[],
            )
            .unwrap();
            let plan = NativeLoadPlan::check(&checked, owner, 0).unwrap();
            // Reconstruct the complete selection from its original bytes and the actual
            // independently checked package graph, then derive the entire identity chain.
            let window = checked.selection_projection();
            let workspace = checked.workspace_selection_projection(owner).unwrap();
            let workspace_view = WorkspaceSelectionProjection::parse(&workspace).unwrap();
            NativeSelectionProjection::parse(&window)
                .unwrap()
                .with_checked(&graph, &[&namespace], |imported| {
                    workspace_view.check(owner, imported).unwrap();
                    assert_eq!(
                        imported.related_projection(0).unwrap(),
                        checked.related_projection(0).unwrap()
                    );
                    assert_eq!(
                        imported.related_selection_digest(0).unwrap(),
                        checked.related_selection_digest(0).unwrap()
                    );
                    assert_eq!(
                        imported.assembly_content_digest(owner).unwrap(),
                        checked.assembly_content_digest(owner).unwrap()
                    );
                    assert_eq!(
                        imported
                            .action_binding_projection(owner, DeploymentRealm::User(11), "run")
                            .unwrap(),
                        checked
                            .action_binding_projection(owner, DeploymentRealm::User(11), "run")
                            .unwrap()
                    );
                    assert_eq!(
                        imported
                            .action_binding_digest(owner, DeploymentRealm::User(11), "run")
                            .unwrap(),
                        checked
                            .action_binding_digest(owner, DeploymentRealm::User(11), "run")
                            .unwrap()
                    );
                    let imported_plan = NativeLoadPlan::check(imported, owner, 0).unwrap();
                    assert_eq!(imported_plan.projection(), plan.projection());
                    assert_eq!(imported_plan.content_digest(), plan.content_digest());
                })
                .unwrap();
            if let Some((other_window, other_workspace, other_plan)) = other {
                // Each artifact is structurally valid and came from the other fully checked
                // provider choice. It must not bind to this graph or reach its consumer.
                assert!(NativeSelectionProjection::parse(other_window)
                    .unwrap()
                    .with_checked(&graph, &[&namespace], |_| panic!(
                        "wrong provider must not reach imported consumer"
                    ))
                    .is_err());
                assert!(WorkspaceSelectionProjection::parse(other_workspace)
                    .unwrap()
                    .check(owner, &checked)
                    .is_err());
                assert_eq!(
                    NativeLoadPlanProjection::parse(other_plan)
                        .unwrap()
                        .check(&plan),
                    Err(PlanError::Projection)
                );
            }

            assert_eq!(
                plan.target(),
                capabilities.instances()[0].initial().deployment()
            );
            assert_eq!(
                plan.source_assembly_content(),
                checked.assembly_content_digest(owner).unwrap()
            );
            assert_eq!(
                plan.related_selection(),
                checked.related_selection_digest(0).unwrap()
            );
            assert_eq!(plan.members().len(), 2);
            assert_eq!(plan.members()[0].providers(), &[1]);
            assert!(plan.members()[1].providers().is_empty());
            let bytes = plan.projection();
            let parsed = NativeLoadPlanProjection::parse(&bytes).unwrap();
            parsed.check(&plan).unwrap();
            for length in 0..bytes.len() {
                assert!(
                    NativeLoadPlanProjection::parse(&bytes[..length]).is_err(),
                    "truncated at {length}"
                );
            }
            assert_eq!(plan.check_projection(&bytes), Ok(()));
            for at in [0, 8, 40, 56, 64, bytes.len() - 1] {
                let mut altered = bytes.clone();
                altered[at] ^= 1;
                assert_eq!(plan.check_projection(&altered), Err(PlanError::Projection));
            }
            let mut truncated = bytes.clone();
            truncated.pop();
            assert_eq!(
                plan.check_projection(&truncated),
                Err(PlanError::Projection)
            );
            let mut trailing = bytes.clone();
            trailing.push(0);
            assert_eq!(plan.check_projection(&trailing), Err(PlanError::Projection));
            assert!(NativeLoadPlanProjection::parse(&trailing).is_err());

            // Source changes invalidate the plan/cache even when no code or
            // related instance changed. Source is the only changed plan field.
            let renamed = NativeDeploymentBindings::check(
                &capabilities,
                checked.workspaces(),
                checked.users(),
                checked.instances(),
                &[NativeAction {
                    name: "renamed",
                    instance: 0,
                }],
                &[],
            )
            .unwrap();
            let new_plan = NativeLoadPlan::check(&renamed, owner, 0).unwrap();
            assert_eq!(parsed.check(&new_plan), Err(PlanError::Projection));
            assert_eq!(new_plan.related_selection(), plan.related_selection());
            assert_ne!(new_plan.content_digest(), plan.content_digest());
            assert_eq!(
                new_plan.check_projection(&bytes),
                Err(PlanError::Projection)
            );
            let mut new_source = bytes.clone();
            new_source[8..40].copy_from_slice(&new_plan.source_assembly_content());
            assert_eq!(new_plan.projection(), new_source);
            assert!(matches!(
                NativeLoadPlan::check(&checked, owner, u16::MAX),
                Err(PlanError::Reference)
            ));
            assert!(matches!(
                NativeLoadPlan::check(
                    &checked,
                    WorkspacePolicy {
                        workspace: 8,
                        ..owner
                    },
                    0
                ),
                Err(PlanError::Reference)
            ));
            assert!(matches!(
                NativeLoadPlan::check(
                    &checked,
                    WorkspacePolicy {
                        assembler_deployment: "other",
                        ..owner
                    },
                    0
                ),
                Err(PlanError::Deployment(
                    packaging::native_deployment_bindings::Error::WorkspacePolicy
                ))
            ));

            // An independent wire construction from the selected raw objects,
            // including the direct provider's actual symbol definition.
            let mut expected = b"SOSNLDP2".to_vec();
            let mut bad_framing: Vec<(usize, Vec<u8>)> = vec![
                (0, b"SOSNACT2".to_vec()),
                (40, 0u64.to_le_bytes().to_vec()),
                (48, vec![0]),
                (49, 0u64.to_le_bytes().to_vec()),
                (57, u64::MAX.to_le_bytes().to_vec()),
                (65, vec![0xff]),
                (115, vec![0]), // Full namespace mode cannot become related-only.
            ];
            let mut unchecked_fields = vec![8, 65, 73]; // source, target key, related digest
            expected.extend_from_slice(&checked.assembly_content_digest(owner).unwrap());
            expected.extend_from_slice(&7u64.to_le_bytes());
            expected.push(2); // User realm.
            expected.extend_from_slice(&11u64.to_le_bytes());
            expected.extend_from_slice(&8u64.to_le_bytes());
            expected.extend_from_slice(b"consumer");
            expected.extend_from_slice(&checked.related_selection_digest(0).unwrap());
            for blob in [
                namespace.namespace_projection(),
                capabilities.instances()[0]
                    .initial()
                    .services()
                    .code()
                    .code_projection(),
            ] {
                bad_framing.push((expected.len(), u64::MAX.to_le_bytes().to_vec()));
                unchecked_fields.push(expected.len() + 8 + blob.len() - 1);
                expected.extend_from_slice(&(blob.len() as u64).to_le_bytes());
                expected.extend_from_slice(&blob);
            }
            bad_framing.push((expected.len(), 4097u32.to_le_bytes().to_vec()));
            bad_framing.push((expected.len(), 0u32.to_le_bytes().to_vec()));
            bad_framing.push((expected.len(), 1u32.to_le_bytes().to_vec()));
            expected.extend_from_slice(&2u32.to_le_bytes());
            let raw = [inputs[0].objects[1], inputs[provider as usize].objects[1]];
            let recipes =
                raw.map(|raw| packaging::native_load::NativeLoadRecipe::parse(raw).unwrap());
            for (index, recipe) in recipes.iter().enumerate() {
                let note = packaging::native_elf::NativeElfDeclarations::parse(raw[index])
                    .unwrap()
                    .abi();
                let mut abi = [0; shared::native_notes::ABI_BYTES];
                note.encode(&mut abi).unwrap();
                for field in [8, 14, 16, 48, 56, 72, 76, 78, 96, 128, 160] {
                    bad_framing.push((expected.len() + field, vec![abi[field] ^ 0x80]));
                }
                unchecked_fields.extend([expected.len() + 192, expected.len() + 224]);
                expected.extend_from_slice(&abi);
                unchecked_fields.push(expected.len()); // image geometry is not trusted at parse
                expected.extend_from_slice(&recipe.image_bytes().to_le_bytes());
                bad_framing.push((expected.len(), vec![2]));
                expected.push(u8::from(index == 0));
                if index == 0 {
                    expected.extend_from_slice(&recipe.entry().unwrap().to_le_bytes());
                }
                let (start, end) = recipe.relro_pages();
                expected.extend_from_slice(&start.to_le_bytes());
                expected.extend_from_slice(&end.to_le_bytes());
                bad_framing.push((expected.len(), 257u32.to_le_bytes().to_vec()));
                bad_framing.push((expected.len(), 0u32.to_le_bytes().to_vec()));
                expected.extend_from_slice(&(recipe.segments().len() as u32).to_le_bytes());
                for segment in recipe.segments() {
                    unchecked_fields.push(expected.len() + 32); // actual LOAD alignment
                    unchecked_fields.push(expected.len() + 40); // actual final flags input
                    for value in [
                        segment.address,
                        segment.file_offset,
                        segment.file_bytes,
                        segment.memory_bytes,
                        segment.alignment,
                    ] {
                        expected.extend_from_slice(&value.to_le_bytes());
                    }
                    expected.extend_from_slice(&segment.flags.to_le_bytes());
                }
                bad_framing.push((expected.len(), 65u32.to_le_bytes().to_vec()));
                if index == 0 {
                    bad_framing.push((expected.len() + 4, 2u16.to_le_bytes().to_vec()));
                    unchecked_fields.push(expected.len() + 4); // valid index, wrong provider
                    expected.extend_from_slice(&[1, 0, 0, 0, 1, 0]);
                } else {
                    expected.extend_from_slice(&[0; 4]);
                }
                bad_framing.push((expected.len(), 4097u32.to_le_bytes().to_vec()));
                expected.extend_from_slice(&(recipe.relocations().len() as u32).to_le_bytes());
                for relocation in recipe.relocations() {
                    bad_framing.push((expected.len() + 24, 2u16.to_le_bytes().to_vec()));
                    unchecked_fields.extend([
                        expected.len(),
                        expected.len() + 24,
                        expected.len() + 26,
                    ]);
                    assert_eq!(index, 0);
                    let (target, value) = if relocation.kind == object::elf::R_RISCV_RELATIVE {
                        assert_eq!(relocation.symbol, 0);
                        (0u16, relocation.addend as u64)
                    } else {
                        assert!(matches!(
                            relocation.kind,
                            object::elf::R_RISCV_JUMP_SLOT | object::elf::R_RISCV_64
                        ));
                        let import = recipe
                            .symbols()
                            .imports()
                            .iter()
                            .find(|s| s.dynsym_index == relocation.symbol)
                            .unwrap();
                        let definition = recipes[1]
                            .symbols()
                            .exports()
                            .iter()
                            .find(|s| s.name == import.name && s.version == import.version)
                            .unwrap();
                        (
                            1u16,
                            definition
                                .value
                                .checked_add_signed(relocation.addend)
                                .unwrap(),
                        )
                    };
                    expected.extend_from_slice(&relocation.offset.to_le_bytes());
                    expected.extend_from_slice(&relocation.kind.to_le_bytes());
                    expected.extend_from_slice(&relocation.symbol.to_le_bytes());
                    expected.extend_from_slice(&relocation.addend.to_le_bytes());
                    expected.extend_from_slice(&target.to_le_bytes());
                    expected.extend_from_slice(&value.to_le_bytes());
                }
            }
            assert_eq!(bytes, expected);
            for (at, replacement) in bad_framing {
                let mut bad = bytes.clone();
                bad[at..at + replacement.len()].copy_from_slice(&replacement);
                assert!(
                    NativeLoadPlanProjection::parse(&bad).is_err(),
                    "field at {at}"
                );
            }
            for at in unchecked_fields {
                let mut bad = bytes.clone();
                bad[at] ^= 1;
                // Framing can be valid while source, geometry, a valid member
                // reference or the derived relocation is wrong. Never trust it.
                let parsed = NativeLoadPlanProjection::parse(&bad).unwrap();
                assert_eq!(
                    parsed.check(&plan),
                    Err(PlanError::Projection),
                    "field at {at}"
                );
            }
            let mut hash_input = b"ScriptOS Ordinary Native Load Plan v2\0".to_vec();
            hash_input.extend_from_slice(&(expected.len() as u64).to_le_bytes());
            hash_input.extend_from_slice(&expected);
            assert_eq!(plan.content_digest(), *blake3::hash(&hash_input).as_bytes());
            (
                checked.related_selection_digest(0).unwrap(),
                checked.assembly_content_digest(owner).unwrap(),
                checked
                    .action_binding_digest(owner, DeploymentRealm::User(11), "run")
                    .unwrap(),
                plan.content_digest(),
                bytes,
                window,
                workspace,
            )
        };
        let one = derive(1, None);
        let two = derive(2, Some((&one.5, &one.6, &one.4)));
        assert_ne!(one.0, two.0, "related instance selection");
        assert_ne!(one.1, two.1, "owner Assembly content");
        assert_ne!(one.2, two.2, "source-bound Action content");
        assert_ne!(one.3, two.3, "LoadPlan / binding-sensitive cache key");
        assert_ne!(one.4, two.4, "LoadPlan content");
        assert_ne!(one.5, two.5, "complete checked selection window");
        assert_ne!(one.6, two.6, "persisted owner selection");
        assert_eq!(one, derive(1, Some((&two.5, &two.6, &two.4))));
    }
}

#[test]
fn dependency_forest_handles_empty_repeated_invalid_and_bounded_roots() {
    let graph = check(&FULL, &[edge(0, 1)], &[]).unwrap();
    let empty = graph.dependency_forest(&[]).unwrap();
    assert_eq!(empty.as_bytes(), &[0, 0, 0, 0]);
    assert_eq!(empty.node_ordinal(0), None);
    let repeated = graph.dependency_forest(&[1, 1, 0]).unwrap();
    assert_eq!(&repeated.as_bytes()[..8], &[3, 0, 0, 0, 0, 0, 1, 0]);
    assert_eq!(repeated.node_ordinal(1), Some(0));
    assert_eq!(repeated.node_ordinal(0), Some(1));
    assert_eq!(repeated.node_ordinal(2), None);
    assert_eq!(graph.dependency_forest(&[3]).err(), Some(Error::Reference));
    assert_eq!(
        graph.dependency_forest(&[u16::MAX]).err(),
        Some(Error::Reference)
    );
    let maximum = graph.dependency_forest(&[0; MAX_PACKAGES]).unwrap();
    assert_eq!(
        &maximum.as_bytes()[..2],
        &(MAX_PACKAGES as u16).to_le_bytes()
    );
    assert_eq!(
        graph.dependency_forest(&vec![0; MAX_PACKAGES + 1]).err(),
        Some(Error::Capacity)
    );
}

#[test]
fn dependency_forest_preserves_alias_roots_and_distinguishes_duplicate_nodes() {
    let inputs = [
        copy_input(&FULL[0]),
        copy_input(&FULL[1]),
        copy_input(&FULL[0]),
        copy_input(&FULL[1]),
    ];
    let shared = check(&inputs, &[edge(0, 1), edge(2, 1)], &[]).unwrap();
    let duplicated = check(&inputs, &[edge(0, 1), edge(2, 3)], &[]).unwrap();
    // Independent rooted projections lose the distinction between these graphs.
    for root in [0, 2] {
        assert_eq!(
            shared.dependency_projection(root).unwrap(),
            duplicated.dependency_projection(root).unwrap()
        );
    }
    let shared_forest = shared.dependency_forest(&[0, 2]).unwrap();
    let duplicated_forest = duplicated.dependency_forest(&[0, 2]).unwrap();
    assert_ne!(shared_forest.as_bytes(), duplicated_forest.as_bytes());
    assert_eq!(duplicated_forest.node_ordinal(3), Some(3));
    assert_eq!(shared_forest.node_ordinal(3), None);
    assert_eq!(shared_forest.node_ordinal(2), Some(1));

    // Independent full expected bytes: two root references, three nodes, both
    // consumer edges point to canonical node 2 regardless of their input IDs.
    let mut golden = vec![2, 0, 0, 0, 1, 0, 3, 0];
    for (ordinal, input) in [0, 2, 1].into_iter().enumerate() {
        golden.extend_from_slice(
            &PackageManifest::parse(inputs[input].manifest)
                .unwrap()
                .revision_digest(),
        );
        let consumer = ordinal < 2;
        golden.extend_from_slice(&(u16::from(consumer)).to_le_bytes());
        golden.extend_from_slice(&0u16.to_le_bytes());
        if consumer {
            golden.extend_from_slice(&9u32.to_le_bytes());
            golden.extend_from_slice(&[1, 0, 2, 0, 0, 0, 0, 0]);
        }
    }
    assert_eq!(shared_forest.as_bytes(), golden);
}

#[test]
fn single_root_forest_body_is_the_existing_projection_and_is_renumber_stable() {
    let original = check(&FULL, &[edge(0, 1)], &[]).unwrap();
    let expected = original.dependency_projection(0).unwrap();
    let forest = original.dependency_forest(&[0]).unwrap();
    assert_eq!(&forest.as_bytes()[4..], expected.as_slice());
    assert_eq!(forest.node_ordinal(0), Some(0));
    assert_eq!(forest.node_ordinal(1), Some(1));

    for order in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [2, 1, 0]] {
        let consumer = order.iter().position(|&n| n == 0).unwrap() as u16;
        let provider = order.iter().position(|&n| n == 1).unwrap() as u16;
        let inputs = order.map(|n| copy_input(&FULL[n]));
        let graph = check(&inputs, &[edge(consumer, provider)], &[]).unwrap();
        let projection = graph.dependency_projection(consumer).unwrap();
        let forest = graph.dependency_forest(&[consumer]).unwrap();
        assert_eq!(&forest.as_bytes()[4..], projection.as_slice());
        assert_eq!(&forest.as_bytes()[4..], expected.as_slice());
    }
}

#[test]
fn content_mounts_use_exact_self_and_only_the_direct_export() {
    for inputs in [&FULL, &STRIPPED] {
        let first = check(inputs, &[edge(0, 1)], &[]).unwrap();
        let second = check(inputs, &[edge(0, 2)], &[]).unwrap();
        let mounts = first.content_mounts(0).unwrap();
        let changed = second.content_mounts(0).unwrap();
        let consumer = PackageManifest::parse(inputs[0].manifest).unwrap();
        let provider = PackageManifest::parse(inputs[1].manifest).unwrap();
        assert_eq!(mounts.len(), 2);
        assert_eq!(mounts[0].path, "/app");
        assert_eq!(mounts[0].package_revision, consumer.revision_digest());
        assert_eq!(
            mounts[0].objects,
            vec![
                (0, consumer.object(0).unwrap()),
                (1, consumer.object(1).unwrap()),
                (2, consumer.object(2).unwrap())
            ]
        );
        assert_eq!(
            mounts[1].path,
            format!("/deps/{}", consumer.alias(0).unwrap().name)
        );
        assert_eq!(mounts[1].package_revision, provider.revision_digest());
        // The provider ABI contract is self metadata, outside this export.
        assert_eq!(mounts[1].objects, vec![(1, provider.object(1).unwrap())]);
        assert_eq!(mounts[0], changed[0]);
        assert_ne!(mounts[1], changed[1]);
        // Each consumer gets its own /app. A provider with no direct bindings
        // sees neither its consumer nor other installed revisions in /deps.
        let provider_mounts = first.content_mounts(1).unwrap();
        assert_eq!(provider_mounts.len(), 1);
        assert_eq!(provider_mounts[0].path, "/app");
        assert_eq!(
            provider_mounts[0].package_revision,
            provider.revision_digest()
        );
        assert_eq!(provider_mounts[0].objects.len(), provider.counts()[0]);
        assert_eq!(first.content_mounts(3), Err(Error::Reference));
        assert_eq!(first.content_mounts(u16::MAX), Err(Error::Reference));
        assert_eq!(
            mounts,
            check(&inputs[..2], &[edge(0, 1)], &[])
                .unwrap()
                .content_mounts(0)
                .unwrap()
        );
    }
}

#[test]
fn original_ordinals_and_additional_attestation_are_not_dependency_identity() {
    let original = check(&FULL, &[edge(0, 1)], &[]).unwrap();
    // All six original node permutations, with input edges relabelled exactly.
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let consumer = order.iter().position(|&n| n == 0).unwrap() as u16;
        let provider = order.iter().position(|&n| n == 1).unwrap() as u16;
        let inputs = order.map(|n| copy_input(&FULL[n]));
        let graph = check(&inputs, &[edge(consumer, provider)], &[]).unwrap();
        assert_eq!(
            graph.dependency_projection(consumer),
            original.dependency_projection(0)
        );
        assert_eq!(
            graph.dependency_digest(consumer),
            original.dependency_digest(0)
        );
        assert_eq!(graph.content_mounts(consumer), original.content_mounts(0));
    }
    let mut inputs = FULL.each_ref().map(copy_input);
    inputs[0].provenance = evidence!("second-consumer.provenance");
    let second = check(&inputs, &[edge(0, 1)], &[]).unwrap();
    assert_eq!(second.dependency_digest(0), original.dependency_digest(0));
    assert_eq!(second.content_mounts(0), original.content_mounts(0));
    assert_eq!(original.dependency_projection(3), Err(Error::Reference));
}

#[test]
fn explicit_choices_are_total_unique_bounded_and_never_resolved_implicitly() {
    assert_eq!(check(&FULL, &[], &[]).err(), Some(Error::Coverage));
    let valid = edge(0, 1);
    assert_eq!(check(&FULL, &[valid, valid], &[]).err(), Some(Error::Order));
    assert_eq!(
        check(&FULL, &[edge(1, 1), valid], &[]).err(),
        Some(Error::Order)
    );
    assert_eq!(
        check(&FULL, &[valid, edge(1, 1)], &[]).err(),
        Some(Error::Coverage)
    );
    for binding in [ContentBinding { slot: 8, ..valid }, edge(1, 1)] {
        assert_eq!(check(&FULL, &[binding], &[]).err(), Some(Error::Coverage));
    }
    for (provider, expected) in [
        (None, Error::Provider),
        (
            Some(ContentProvider {
                node: 0,
                ..valid.provider.unwrap()
            }),
            Error::Reference,
        ),
        (
            Some(ContentProvider {
                node: 3,
                ..valid.provider.unwrap()
            }),
            Error::Reference,
        ),
        (
            Some(ContentProvider {
                export: 1,
                ..valid.provider.unwrap()
            }),
            Error::Reference,
        ),
        (
            Some(ContentProvider {
                executable: None,
                ..valid.provider.unwrap()
            }),
            Error::Variant,
        ),
        (
            Some(ContentProvider {
                executable: Some(u16::MAX),
                ..valid.provider.unwrap()
            }),
            Error::Variant,
        ),
    ] {
        assert_eq!(
            check(&FULL, &[ContentBinding { provider, ..valid }], &[]).err(),
            Some(expected)
        );
    }
    let extra_service = ServiceBinding {
        consumer: 0,
        interface_id: [1, 1],
        provider: 1,
        provided_interface: 0,
        executable: 0,
    };
    assert_eq!(
        check(&FULL, &[valid], &[extra_service]).err(),
        Some(Error::Coverage)
    );
    assert_eq!(check(&[], &[], &[]).err(), Some(Error::Capacity));
    let oversized: Vec<_> = (0..=MAX_PACKAGES).map(|_| copy_input(&FULL[1])).collect();
    assert_eq!(check(&oversized, &[], &[]).err(), Some(Error::Capacity));
    assert_eq!(
        check(&FULL, &vec![valid; MAX_BINDINGS_PER_KIND + 1], &[]).err(),
        Some(Error::Capacity)
    );
    assert_eq!(
        check(&FULL, &[], &vec![extra_service; MAX_BINDINGS_PER_KIND + 1]).err(),
        Some(Error::Capacity)
    );
}

#[test]
fn current_trust_and_same_raw_objects_are_required_even_for_unreachable_inputs() {
    let edges = [edge(0, 1)];
    for (epoch, keys, expected) in [
        (
            2,
            vec![trusted()],
            BuildProvenanceError::TrustPolicyEpochMismatch,
        ),
        (1, vec![], BuildProvenanceError::InvalidTrustRoster),
        (
            1,
            vec![TrustedProvenanceKey::new(provenance_signing_key_id([42; 32]), [42; 32]).unwrap()],
            BuildProvenanceError::UnknownSigningKey,
        ),
    ] {
        assert_eq!(
            DependencyBindings::check(&FULL, &edges, &[], epoch, &keys).err(),
            Some(Error::Provenance(ProvenanceError::Attestation(expected)))
        );
    }
    let mut inputs = FULL.each_ref().map(copy_input);
    // The valid signature for another self revision cannot authenticate node 2,
    // even though root 0 selects node 1. Validation covers the entire input graph.
    inputs[2].provenance = FULL[1].provenance;
    assert_eq!(
        check(&inputs, &edges, &[]).err(),
        Some(Error::Provenance(ProvenanceError::Attestation(
            BuildProvenanceError::PackageRevisionMismatch
        )))
    );
    inputs[2].provenance = FULL[2].provenance;
    inputs[2].objects = FULL[1].objects;
    assert_eq!(
        check(&inputs, &edges, &[]).err(),
        Some(Error::Profile(packaging::native_profile::Error::Contents(
            packaging::native_elf::Error::ObjectContent
        )))
    );
}

#[test]
fn native_code_members_match_actual_full_and_stripped_packages_and_golden_bytes() {
    for inputs in [&FULL, &STRIPPED] {
        let mut projections = Vec::new();
        for provider in [1, 2] {
            let graph = check(inputs, &[edge(0, provider)], &[]).unwrap();
            let closure = graph.native_code_closure(0, 0, 0).unwrap();
            assert_eq!(closure.members().len(), 2);
            assert_eq!(closure.edges().len(), 1);
            assert!(closure.services().is_empty());
            let link = &closure.edges()[0];
            assert_eq!(
                (link.consumer, link.slot, link.provider, link.export),
                (0, 9, 1, 0)
            );
            let mut golden = Vec::new();
            golden.extend_from_slice(&0u16.to_le_bytes()); // Root entry.
            golden.extend_from_slice(&2u16.to_le_bytes()); // Two code members.
            for (ordinal, node) in [0, provider].into_iter().enumerate() {
                let manifest = PackageManifest::parse(inputs[node as usize].manifest).unwrap();
                let executable = manifest.executable(0).unwrap();
                let object = manifest.object(executable.object as usize).unwrap();
                let member = &closure.members()[ordinal];
                assert_eq!(
                    (member.node, member.executable, member.object),
                    (node, 0, executable.object as u16)
                );
                assert_eq!(member.package_revision, manifest.revision_digest());
                assert_eq!(member.object_hash, object.hash);
                golden.extend_from_slice(&(ordinal as u16).to_le_bytes());
                golden.extend_from_slice(&0u16.to_le_bytes());
                golden.extend_from_slice(&manifest.revision_digest());
                golden.extend_from_slice(&(executable.object as u16).to_le_bytes());
                golden.extend_from_slice(&object.hash);
                golden.extend_from_slice(&(if ordinal == 0 { 1u16 } else { 0 }).to_le_bytes());
                if ordinal == 0 {
                    golden.extend_from_slice(&9u32.to_le_bytes());
                    golden.extend_from_slice(&1u16.to_le_bytes());
                    golden.extend_from_slice(&0u16.to_le_bytes());
                }
            }
            assert_eq!(closure.code_projection(), golden);
            assert_eq!(golden.len(), 156);
            projections.push(golden);
            for (root, entry, executable, error) in [
                (3, 0, 0, Error::Reference),
                (0, 1, 0, Error::Reference),
                (0, 0, 64, Error::Variant),
                (0, 0, u16::MAX, Error::Variant),
                (provider, 0, 0, Error::Reference),
            ] {
                assert_eq!(
                    graph.native_code_closure(root, entry, executable).err(),
                    Some(error)
                );
            }
        }
        assert_ne!(projections[0], projections[1]);
    }
}

#[test]
fn native_code_projection_retains_selection_under_all_package_node_permutations() {
    let graph = check(&FULL, &[edge(0, 1)], &[]).unwrap();
    let original = graph
        .native_code_closure(0, 0, 0)
        .unwrap()
        .code_projection();
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let consumer = order.iter().position(|&n| n == 0).unwrap() as u16;
        let provider = order.iter().position(|&n| n == 1).unwrap() as u16;
        let inputs = order.map(|n| copy_input(&FULL[n]));
        let graph = check(&inputs, &[edge(consumer, provider)], &[]).unwrap();
        let closure = graph.native_code_closure(consumer, 0, 0).unwrap();
        assert_eq!(closure.members()[0].node, consumer);
        assert_eq!(closure.members()[1].node, provider);
        assert_eq!(closure.code_projection(), original);
    }
    let minimal = check(&FULL[..2], &[edge(0, 1)], &[]).unwrap();
    assert_eq!(
        minimal
            .native_code_closure(0, 0, 0)
            .unwrap()
            .code_projection(),
        original
    );
}

#[test]
fn imported_forest_rechecks_self_trust_exact_revisions_and_binding_semantics() {
    use shared::dependency_forest::DependencyForest as ParsedForest;
    for source in [&FULL, &STRIPPED] {
        let graph = check(source, &[edge(0, 1)], &[]).unwrap();
        let encoded = graph.dependency_forest(&[0, 0]).unwrap();
        let parsed = ParsedForest::parse(encoded.as_bytes()).unwrap();
        let inputs = [copy_input(&source[0]), copy_input(&source[1])];
        let restored = DependencyBindings::check_forest(&parsed, &inputs, 1, &[trusted()]).unwrap();
        assert_eq!(
            restored.dependency_forest(&[0, 0]).unwrap().as_bytes(),
            encoded.as_bytes()
        );
        assert_eq!(
            DependencyBindings::check_forest(&parsed, &inputs[..1], 1, &[trusted()]).err(),
            Some(Error::Coverage)
        );
        let another_valid_provider = [copy_input(&source[0]), copy_input(&source[2])];
        assert_eq!(
            DependencyBindings::check_forest(&parsed, &another_valid_provider, 1, &[trusted()])
                .err(),
            Some(Error::Revision)
        );
        assert!(matches!(
            DependencyBindings::check_forest(&parsed, &inputs, 2, &[trusted()]),
            Err(Error::Provenance(_))
        ));
        assert!(matches!(
            DependencyBindings::check_forest(&parsed, &inputs, 1, &[]),
            Err(Error::Provenance(_))
        ));

        let mut altered = encoded.as_bytes().to_vec();
        altered[8] ^= 1; // Root revision, not its selected edges or manifest.
        let parsed_altered = ParsedForest::parse(&altered).unwrap();
        assert_eq!(
            DependencyBindings::check_forest(&parsed_altered, &inputs, 1, &[trusted()]).err(),
            Some(Error::Revision)
        );
        altered = encoded.as_bytes().to_vec();
        altered[54..56].fill(255); // Structurally valid Resource selection for a RuntimeCode requirement.
        let parsed_altered = ParsedForest::parse(&altered).unwrap();
        assert!(
            DependencyBindings::check_forest(&parsed_altered, &inputs, 1, &[trusted()]).is_err()
        );

        let mut elf = source[0].objects[1].to_vec();
        let end = elf.len() - 1;
        elf[end] ^= 1;
        let mut objects = source[0].objects.to_vec();
        objects[1] = &elf;
        let tampered = [
            PackageInput {
                objects: &objects,
                ..copy_input(&source[0])
            },
            copy_input(&source[1]),
        ];
        assert!(matches!(
            DependencyBindings::check_forest(&parsed, &tampered, 1, &[trusted()]),
            Err(Error::Profile(_))
        ));
    }
}

fn graph_proof(
    input: &PackageInput<'_>,
    signing: &ed25519_dalek::SigningKey,
    sequence: u64,
) -> [u8; shared::build_provenance::BUILD_PROVENANCE_BYTES] {
    use ed25519_dalek::Signer;
    use shared::build_provenance::{
        encode_build_provenance_attestation, encode_build_provenance_signed_prefix,
        BuildProvenanceView,
    };
    let mut payload = BuildProvenanceView::parse(input.provenance)
        .unwrap()
        .payload();
    payload.build_environment_digest[..8].copy_from_slice(&sequence.to_le_bytes());
    let prefix = encode_build_provenance_signed_prefix(
        payload,
        provenance_signing_key_id(signing.verifying_key().to_bytes()),
    )
    .unwrap();
    encode_build_provenance_attestation(prefix, signing.sign(&prefix).to_bytes()).unwrap()
}

#[test]
fn complete_provenance_sets_reconstruct_actual_two_package_native_forests() {
    use ed25519_dalek::SigningKey;
    use shared::dependency_forest::DependencyForest as ParsedForest;
    let signing = SigningKey::from_bytes(&[41; 32]);
    let public = signing.verifying_key().to_bytes();
    let keys = [TrustedProvenanceKey::new(provenance_signing_key_id(public), public).unwrap()];
    for source in [&FULL, &STRIPPED] {
        let original = check(&source[..2], &[edge(0, 1)], &[]).unwrap();
        let encoded = original.dependency_forest(&[0]).unwrap();
        let parsed = ParsedForest::parse(encoded.as_bytes()).unwrap();
        let mut proofs = [
            graph_proof(&source[0], &signing, 1),
            graph_proof(&source[0], &signing, 2),
        ];
        proofs.sort_unstable();
        assert_ne!(proofs[0], proofs[1]);
        let consumer = proofs.concat();
        let provider = graph_proof(&source[1], &signing, 1);
        let inputs = [
            PackageInput {
                provenance: &consumer,
                ..copy_input(&source[0])
            },
            PackageInput {
                provenance: &provider,
                ..copy_input(&source[1])
            },
        ];
        assert!(inputs
            .iter()
            .all(|input| input.objects.iter().all(|object| !object.is_empty())));
        // Two histories from one trusted key must not be capped by roster length.
        assert_eq!(keys.len(), 1);
        let graph = DependencyBindings::check(&inputs, &[edge(0, 1)], &[], 1, &keys).unwrap();
        let restored = DependencyBindings::check_forest(&parsed, &inputs, 1, &keys).unwrap();
        assert_eq!(
            restored.dependency_forest(&[0]).unwrap().as_bytes(),
            encoded.as_bytes()
        );
        for checked in [&graph, &restored] {
            let closure = checked.native_code_closure(0, 0, 0).unwrap();
            assert_eq!(closure.members().len(), 2);
            assert_eq!(closure.edges().len(), 1);
            assert_eq!(
                closure.code_projection(),
                original
                    .native_code_closure(0, 0, 0)
                    .unwrap()
                    .code_projection()
            );
        }
    }
}

#[test]
fn complete_provenance_sets_reject_any_invalid_slot_and_noncanonical_set() {
    use ed25519_dalek::{Signer, SigningKey};
    use shared::build_provenance::{
        encode_build_provenance_attestation, encode_build_provenance_signed_prefix,
        BuildProvenanceView, BUILD_PROVENANCE_SIGNATURE_OFFSET,
    };
    use shared::dependency_forest::DependencyForest as ParsedForest;
    let signing = SigningKey::from_bytes(&[41; 32]);
    let public = signing.verifying_key().to_bytes();
    let keys = [TrustedProvenanceKey::new(provenance_signing_key_id(public), public).unwrap()];
    let original = check(&FULL[..2], &[edge(0, 1)], &[]).unwrap();
    let encoded = original.dependency_forest(&[0]).unwrap();
    let parsed = ParsedForest::parse(encoded.as_bytes()).unwrap();
    let mut proofs = [
        graph_proof(&FULL[0], &signing, 1),
        graph_proof(&FULL[0], &signing, 2),
    ];
    proofs.sort_unstable();
    let valid = proofs.concat();
    let provider = graph_proof(&FULL[1], &signing, 1);
    let reject = |blob: &[u8], epoch, roster: &[TrustedProvenanceKey], expected| {
        let inputs = [
            PackageInput {
                provenance: blob,
                ..copy_input(&FULL[0])
            },
            PackageInput {
                provenance: &provider,
                ..copy_input(&FULL[1])
            },
        ];
        let expected = Some(Error::Provenance(expected));
        for error in [
            DependencyBindings::check(&inputs, &[edge(0, 1)], &[], epoch, roster).err(),
            DependencyBindings::check_forest(&parsed, &inputs, epoch, roster).err(),
        ] {
            assert_eq!(error, expected);
        }
    };
    let attestation = ProvenanceError::Attestation;
    let mut damaged = proofs;
    damaged[1][BUILD_PROVENANCE_SIGNATURE_OFFSET] ^= 1;
    reject(
        &damaged.concat(),
        1,
        &keys,
        attestation(BuildProvenanceError::SignatureMismatch),
    );
    damaged = proofs;
    damaged[1][511] = 1;
    reject(
        &damaged.concat(),
        1,
        &keys,
        attestation(BuildProvenanceError::NonZeroReserved),
    );
    reject(
        &[proofs[0], proofs[0]].concat(),
        1,
        &keys,
        ProvenanceError::AttestationOrder,
    );
    reject(
        &[proofs[1], proofs[0]].concat(),
        1,
        &keys,
        ProvenanceError::AttestationOrder,
    );
    reject(
        &[],
        1,
        &keys,
        attestation(BuildProvenanceError::InvalidLength),
    );
    reject(
        &valid[..valid.len() - 1],
        1,
        &keys,
        attestation(BuildProvenanceError::InvalidLength),
    );
    let mut trailing = valid.clone();
    trailing.push(0);
    reject(
        &trailing,
        1,
        &keys,
        attestation(BuildProvenanceError::InvalidLength),
    );
    reject(
        &valid,
        2,
        &keys,
        attestation(BuildProvenanceError::TrustPolicyEpochMismatch),
    );
    reject(
        &valid,
        1,
        &[],
        attestation(BuildProvenanceError::InvalidTrustRoster),
    );
    reject(
        &valid,
        1,
        &[trusted()],
        attestation(BuildProvenanceError::UnknownSigningKey),
    );

    // These later slots have valid signatures; their policy/revision/key alone is wrong.
    let payload = BuildProvenanceView::parse(&proofs[1]).unwrap().payload();
    let other = SigningKey::from_bytes(&[42; 32]);
    let mut wrong_epoch = payload;
    wrong_epoch.trust_policy_epoch = 2;
    let mut wrong_revision = payload;
    wrong_revision.package_revision_digest = PackageManifest::parse(FULL[1].manifest)
        .unwrap()
        .revision_digest();
    for (payload, signer, expected) in [
        (
            wrong_epoch,
            &signing,
            BuildProvenanceError::TrustPolicyEpochMismatch,
        ),
        (
            wrong_revision,
            &signing,
            BuildProvenanceError::PackageRevisionMismatch,
        ),
        (payload, &other, BuildProvenanceError::UnknownSigningKey),
    ] {
        let prefix = encode_build_provenance_signed_prefix(
            payload,
            provenance_signing_key_id(signer.verifying_key().to_bytes()),
        )
        .unwrap();
        let invalid =
            encode_build_provenance_attestation(prefix, signer.sign(&prefix).to_bytes()).unwrap();
        let mut set = [proofs[0], invalid];
        set.sort_unstable();
        reject(&set.concat(), 1, &keys, attestation(expected));
    }
}

#[test]
fn imported_forest_preserves_shared_and_separate_equal_revision_nodes() {
    use shared::dependency_forest::DependencyForest as ParsedForest;
    let inputs = [
        copy_input(&FULL[0]),
        copy_input(&FULL[1]),
        copy_input(&FULL[0]),
        copy_input(&FULL[1]),
    ];
    for split in [false, true] {
        let graph = check(
            &inputs,
            &[edge(0, 1), edge(2, if split { 3 } else { 1 })],
            &[],
        )
        .unwrap();
        let encoded = graph.dependency_forest(&[0, 2]).unwrap();
        let parsed = ParsedForest::parse(encoded.as_bytes()).unwrap();
        let originals: Vec<_> = (0..inputs.len())
            .filter(|&i| encoded.node_ordinal(i as u16).is_some())
            .collect();
        let mut canonical = originals;
        canonical.sort_unstable_by_key(|&i| encoded.node_ordinal(i as u16).unwrap());
        let ordered: Vec<_> = canonical.iter().map(|&i| copy_input(&inputs[i])).collect();
        let restored =
            DependencyBindings::check_forest(&parsed, &ordered, 1, &[trusted()]).unwrap();
        assert_eq!(parsed.node_count(), if split { 4 } else { 3 });
        let roots: Vec<_> = (0..parsed.root_count())
            .map(|i| parsed.root(i).unwrap())
            .collect();
        assert_eq!(
            restored.dependency_forest(&roots).unwrap().as_bytes(),
            encoded.as_bytes()
        );
    }
}

#[test]
fn code_projection_import_rejects_every_changed_byte_and_wrong_checked_closure() {
    use packaging::dependency_bindings::MAX_CODE_PROJECTION_BYTES;
    for inputs in [&FULL, &STRIPPED] {
        let graph = check(inputs, &[edge(0, 1)], &[]).unwrap();
        let expected = graph.native_code_closure(0, 0, 0).unwrap();
        let bytes = expected.code_projection();
        let restored = graph.check_native_code_projection(0, &bytes).unwrap();
        assert_eq!(restored.root_entry(), 0);
        assert_eq!(restored.members(), expected.members());
        assert_eq!(restored.edges(), expected.edges());
        assert_eq!(restored.services(), expected.services());
        for length in 0..bytes.len() {
            assert!(
                graph
                    .check_native_code_projection(0, &bytes[..length])
                    .is_err(),
                "length={length}"
            );
        }
        for offset in 0..bytes.len() {
            let mut changed = bytes.clone();
            changed[offset] ^= 0x80;
            assert!(
                graph.check_native_code_projection(0, &changed).is_err(),
                "offset={offset}"
            );
        }
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert_eq!(
            graph.check_native_code_projection(0, &trailing).err(),
            Some(Error::CodeProjection)
        );
        assert_eq!(
            graph
                .check_native_code_projection(0, &vec![0; MAX_CODE_PROJECTION_BYTES + 1])
                .err(),
            Some(Error::CodeProjection)
        );
        assert_eq!(
            graph.check_native_code_projection(3, &bytes).err(),
            Some(Error::Reference)
        );
        let other = check(inputs, &[edge(0, 2)], &[]).unwrap();
        assert_eq!(
            other.check_native_code_projection(0, &bytes).err(),
            Some(Error::CodeProjection)
        );
    }
}
