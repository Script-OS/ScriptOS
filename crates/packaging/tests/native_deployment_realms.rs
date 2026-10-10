//! Typed System/User static deployment identity over the existing signed ELF fixture.
//! These checks establish static projections only; they do not authorize launch.
use packaging::dependency_bindings::{
    ContentBinding, ContentProvider, DependencyBindings, PackageInput,
};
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
use packaging::native_load_plan::{NativeLoadPlan, NativeLoadPlanProjection};
use packaging::native_service_bindings::{ServiceSlotPolicy, ServiceUseBinding};
use packaging::state_bindings::{self, StateBindings};
use shared::build_provenance::{provenance_signing_key_id, TrustedProvenanceKey};
use shared::environment_policy::EnvironmentPolicy;
use shared::native_action::{NativeActionReference, NativeTargetReference};
use shared::native_assembly::{self, NativeAssemblyRecord, RecordInput};
use shared::resource_policy::ResourceLimits;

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
const PACKAGES: [PackageInput<'static>; 3] = [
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

fn trusted() -> TrustedProvenanceKey {
    let public = evidence!("builder.pub").try_into().unwrap();
    TrustedProvenanceKey::new(provenance_signing_key_id(public), public).unwrap()
}
fn limits() -> ResourceLimits {
    ResourceLimits {
        period_ns: 1_000,
        cpu_time_ns: 1_000,
        io_bytes: 0,
        virtual_pages: 8,
        preserve_pages: 8,
        resident_pages: 8,
        io_queue_entries: 0,
        processes: 1,
        threads: 1,
        handle_entries: 2,
        inbound_invocations: 0,
    }
}

// Structurally valid publication facts for this signed, independently checked corpus.
// These bytes deliberately supply no committed Head, current publication or launch grant.
fn assembly_bytes(source: &[u8], store: [u8; 32], workspace: u64, winner: u8) -> Vec<u8> {
    let view = WorkspaceSelectionProjection::parse(source).unwrap();
    let mut revisions: Vec<_> = (0..view.forest().node_count())
        .map(|index| view.forest().node(index).unwrap().revision())
        .collect();
    revisions.sort_unstable();
    revisions.dedup();
    let publications: Vec<_> = revisions
        .into_iter()
        .map(|revision| {
            let mut preimage = vec![winner];
            preimage.extend_from_slice(&revision);
            shared::package_catalog_service::NodePublication {
                revision,
                winner_record_id: shared::raw_store::raw_store_object_id(&preimage),
                ref_sequence: 1,
            }
        })
        .collect();
    let mut bytes = vec![0; native_assembly::MAX_BYTES];
    let len = native_assembly::encode(
        RecordInput {
            store_id: store,
            workspace,
            source_object_id: shared::raw_store::raw_store_object_id(source),
            source_bytes: source.len() as u64,
            publications: &publications,
        },
        &mut bytes,
    )
    .unwrap();
    bytes.truncate(len);
    bytes
}
fn build(realm: DeploymentRealm) -> (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>) {
    let deployment_key = "app";
    let edge = ContentBinding {
        consumer: 0,
        slot: 9,
        provider: Some(ContentProvider {
            node: 1,
            export: 0,
            executable: Some(0),
        }),
    };
    let graph = DependencyBindings::check(&PACKAGES, &[edge], &[], 1, &[trusted()]).unwrap();
    let user = realm.user();
    let state_inputs: Vec<_> = PACKAGES
        .iter()
        .map(|p| state_bindings::PackageInput {
            manifest: p.manifest,
            objects: p.objects,
            workspace: 7,
            user,
        })
        .collect();
    let states = StateBindings::check(&state_inputs, &[]).unwrap();
    let external = ExternalViews::check(&[]).unwrap();
    let namespace_input = NamespaceInput {
        node: 0,
        workspace: 7,
        user,
        deployment: deployment_key,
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
    };
    let namespace = NamespaceBindings::check(&graph, &states, &external, namespace_input).unwrap();
    // The existing DataGrant profile names User/Group principals, not SYSTEM.
    // A workspace-owned object still needs the exact User recipient; a SYSTEM
    // declaration cannot turn that storage owner into execution authority.
    use shared::assembly_data_grant as dg;
    let owner = dg::Owner::Workspace { workspace: 7 };
    let grant = dg::DataGrantChoice {
        source_workspace: 7,
        source_deployment: "vfs",
        grant: 99,
        owner,
        subject: dg::PrincipalRef::User(11),
        target_workspace: 7,
        target_deployment: deployment_key,
        object: 88,
        kind: dg::ObjectKind::Directory,
        directory_rights: dg::directory::LOOKUP,
        file_rights: dg::file::READ,
        stream_rights: 0,
        delegation_depth: 0,
        lifetime: dg::Lifetime::Session,
        max_lease_ticks: 100,
    };
    grant.validate().unwrap();
    let target = packaging::external_views::MountTarget::Object {
        grant,
        charge: owner,
    };
    let data = [packaging::namespace_bindings::DataBinding {
        owner,
        path: "",
        target,
    }];
    let mounts = [packaging::namespace_bindings::MountBinding {
        name: "user-data",
        target,
    }];
    for input in [
        NamespaceInput {
            data: &data,
            ..namespace_input
        },
        NamespaceInput {
            mounts: &mounts,
            ..namespace_input
        },
    ] {
        let result = NamespaceBindings::check(&graph, &states, &external, input);
        match realm {
            DeploymentRealm::System => assert!(matches!(
                result,
                Err(packaging::namespace_bindings::Error::Grant)
            )),
            DeploymentRealm::User(11) => {
                result.unwrap();
            }
            _ => unreachable!(),
        }
    }
    let choices = [
        SlotChoice {
            target_slot: 0,
            grant: Some(GrantChoice {
                source: Source::ProcessSelf,
                limits: GrantLimits {
                    rights: shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
                    operation_budget: 1,
                    max_lease_ticks: 1,
                    delegation_depth: 0,
                },
            }),
        },
        SlotChoice {
            target_slot: 1,
            grant: Some(GrantChoice {
                source: Source::Namespace,
                limits: GrantLimits {
                    rights: 0,
                    operation_budget: 1,
                    max_lease_ticks: 1,
                    delegation_depth: 0,
                },
            }),
        },
    ];
    let uses: [ServiceUseBinding; 0] = [];
    let policies: [ServiceSlotPolicy<'_>; 0] = [];
    let capabilities = NativeCapabilityBindings::check(
        &graph,
        &[InstanceInput {
            root: 0,
            entry: 0,
            executable: 0,
            deployment: Deployment {
                workspace: 7,
                realm,
                key: deployment_key,
            },
            namespace: &namespace,
            uses: &uses,
            policies: &policies,
            choices: &choices,
            environment: EnvironmentPolicy::NoEnvironment,
        }],
        &[],
    )
    .unwrap();
    let workspace = WorkspacePolicy {
        workspace: 7,
        isolation: WorkspaceIsolation::VirtualMachine,
        assembler_deployment: "assembler",
        limits: limits(),
    };
    let users: Vec<_> = user
        .into_iter()
        .map(|user| UserLimits {
            workspace: 7,
            user,
            limits: limits(),
        })
        .collect();
    let actions = [NativeAction {
        name: "run",
        instance: 0,
    }];
    let deployment = NativeDeploymentBindings::check(
        &capabilities,
        &[workspace],
        &users,
        &[limits()],
        &actions,
        &[],
    )
    .unwrap();
    if realm == DeploymentRealm::System {
        assert!(matches!(
            NativeDeploymentBindings::check(
                &capabilities,
                &[workspace],
                &[UserLimits {
                    workspace: 7,
                    user: 0,
                    limits: limits()
                }],
                &[limits()],
                &actions,
                &[]
            ),
            Err(packaging::native_deployment_bindings::Error::Coverage)
        ));
    }

    let selection = deployment.selection_projection();
    assert_eq!(&selection[..8], b"SOSNSEL2");
    NativeSelectionProjection::parse(&selection)
        .unwrap()
        .with_checked(&graph, &[&namespace], |imported| {
            assert_eq!(imported.capabilities().instances().len(), 1);
            assert_eq!(
                imported.capabilities().instances()[0]
                    .initial()
                    .deployment()
                    .realm,
                realm
            );
        })
        .unwrap();
    let workspace_bytes = deployment
        .workspace_selection_projection(workspace)
        .unwrap();
    let workspace_view = WorkspaceSelectionProjection::parse(&workspace_bytes).unwrap();
    workspace_view.check(workspace, &deployment).unwrap();
    assert_eq!(workspace_view.local_instances().len(), 1);
    assert!(workspace_view.remote_instances().is_empty());
    workspace_view
        .with_checked_local(workspace, &graph, &[&namespace], |imported| {
            assert_eq!(imported.selection_projection(), selection);
            let reference = imported.action_reference(workspace, realm, "run").unwrap();
            let plan = NativeLoadPlan::check_action_reference(
                imported,
                workspace,
                &workspace_bytes,
                reference,
            )
            .unwrap();
            assert_eq!(plan.target().realm, realm);
        })
        .unwrap();
    let mut changed_limits = workspace.limits;
    changed_limits.resident_pages += 1;
    for wrong_owner in [
        WorkspacePolicy {
            workspace: 8,
            ..workspace
        },
        WorkspacePolicy {
            isolation: WorkspaceIsolation::TrustedSandbox,
            ..workspace
        },
        WorkspacePolicy {
            assembler_deployment: "other",
            ..workspace
        },
        WorkspacePolicy {
            limits: changed_limits,
            ..workspace
        },
    ] {
        assert_eq!(
            workspace_view.with_checked_local(wrong_owner, &graph, &[&namespace], |_| {
                panic!("wrong owner reached callback")
            }),
            Err(packaging::native_deployment_bindings::ImportError::Mismatch)
        );
    }
    assert_eq!(
        workspace_view.with_checked_local(workspace, &graph, &[], |_| {
            panic!("missing namespace reached callback")
        }),
        Err(packaging::native_deployment_bindings::ImportError::Mismatch)
    );
    let different_namespace = NamespaceBindings::check(
        &graph,
        &states,
        &external,
        NamespaceInput {
            tmp: TmpPolicy {
                max_bytes: 1,
                max_entries: 1,
            },
            ..namespace_input
        },
    )
    .unwrap();
    assert_eq!(
        workspace_view.with_checked_local(workspace, &graph, &[&different_namespace], |_| {
            panic!("different namespace reached callback")
        }),
        Err(packaging::native_deployment_bindings::ImportError::Mismatch)
    );
    let reference = deployment
        .action_reference(workspace, realm, "run")
        .unwrap();
    // Independently compute the original physical object key, not the Assembly digest.
    let mut raw_hash = blake3::Hasher::new();
    raw_hash.update(shared::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    raw_hash.update(&workspace_bytes);
    assert_eq!(reference.source_object_id, *raw_hash.finalize().as_bytes());
    assert_ne!(
        reference.source_object_id,
        deployment.assembly_content_digest(workspace).unwrap()
    );
    let mut reference_bytes = vec![0; shared::native_action::BYTES];
    reference.encode_into(&mut reference_bytes).unwrap();
    let persisted = NativeActionReference::parse(&reference_bytes).unwrap();
    assert_eq!(
        deployment
            .resolve_action_reference(workspace, &workspace_bytes, persisted)
            .unwrap()
            .instance,
        0
    );
    for wrong in [
        NativeActionReference {
            realm: match realm {
                DeploymentRealm::System => DeploymentRealm::User(11),
                _ => DeploymentRealm::System,
            },
            ..persisted
        },
        NativeActionReference {
            name: "missing",
            ..persisted
        },
    ] {
        assert_eq!(
            deployment.resolve_action_reference(workspace, &workspace_bytes, wrong),
            Err(packaging::native_deployment_bindings::Error::ActionTarget)
        );
    }
    assert!(deployment
        .resolve_action_reference(
            WorkspacePolicy {
                workspace: 8,
                ..workspace
            },
            &workspace_bytes,
            persisted
        )
        .is_err());
    assert_eq!(
        deployment.resolve_action_reference(
            workspace,
            &vec![0; shared::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES as usize + 1],
            persisted
        ),
        Err(packaging::native_deployment_bindings::Error::ActionSourceCapacity)
    );
    let mut changed = workspace_bytes.clone();
    changed[0] ^= 1;
    assert_eq!(
        deployment.resolve_action_reference(workspace, &changed, persisted),
        Err(packaging::native_deployment_bindings::Error::ActionSource)
    );

    let namespace_bytes = namespace.namespace_projection();
    let parsed_namespace =
        packaging::namespace_bindings::NamespaceProjection::parse(&namespace_bytes, &external)
            .unwrap();
    parsed_namespace
        .check(
            &graph,
            &states,
            &external,
            0,
            Deployment {
                workspace: 7,
                realm,
                key: deployment_key,
            },
        )
        .unwrap();
    let wrong_realm = Deployment {
        workspace: 7,
        realm: match realm {
            DeploymentRealm::System => DeploymentRealm::User(11),
            DeploymentRealm::User(_) => DeploymentRealm::System,
        },
        key: deployment_key,
    };
    assert!(parsed_namespace
        .check(&graph, &states, &external, 0, wrong_realm)
        .is_err());

    let plan = NativeLoadPlan::check(&deployment, workspace, 0).unwrap();
    let referenced_plan =
        NativeLoadPlan::check_action_reference(&deployment, workspace, &workspace_bytes, persisted)
            .unwrap();
    assert_eq!(referenced_plan.projection(), plan.projection());
    let store = [0x51; 32];
    let assembly_bytes = assembly_bytes(&workspace_bytes, store, workspace.workspace, 1);
    let assembly = NativeAssemblyRecord::parse(&assembly_bytes).unwrap();
    let target = assembly.target_reference(persisted).unwrap();
    let mut target_bytes = [0; shared::native_action::TARGET_BYTES];
    target.encode_into(&mut target_bytes).unwrap();
    let target = NativeTargetReference::parse(&target_bytes).unwrap();
    assert_eq!(
        NativeLoadPlan::check_target_reference(
            &deployment,
            workspace,
            store,
            assembly,
            &workspace_bytes,
            target,
        )
        .unwrap()
        .projection(),
        plan.projection()
    );
    for (owner, expected_store) in [
        (workspace, [0; 32]),
        (workspace, [0x52; 32]),
        (
            WorkspacePolicy {
                workspace: 8,
                ..workspace
            },
            store,
        ),
        (
            WorkspacePolicy {
                isolation: WorkspaceIsolation::TrustedSandbox,
                ..workspace
            },
            store,
        ),
    ] {
        assert!(NativeLoadPlan::check_target_reference(
            &deployment,
            owner,
            expected_store,
            assembly,
            &workspace_bytes,
            target,
        )
        .is_err());
    }
    for wrong in [
        NativeTargetReference {
            assembly_object_id: [0x53; 32],
            ..target
        },
        NativeTargetReference {
            action: NativeActionReference {
                source_object_id: [0x54; 32],
                ..persisted
            },
            ..target
        },
        NativeTargetReference {
            action: NativeActionReference {
                name: "missing",
                ..persisted
            },
            ..target
        },
        NativeTargetReference {
            action: NativeActionReference {
                realm: match realm {
                    DeploymentRealm::System => DeploymentRealm::User(11),
                    _ => DeploymentRealm::System,
                },
                ..persisted
            },
            ..target
        },
    ] {
        assert!(NativeLoadPlan::check_target_reference(
            &deployment,
            workspace,
            store,
            assembly,
            &workspace_bytes,
            wrong,
        )
        .is_err());
    }
    assert!(NativeLoadPlan::check_target_reference(
        &deployment,
        workspace,
        store,
        assembly,
        &changed,
        target,
    )
    .is_err());
    // Another valid record for the same exact source is still a different target. A later
    // publication winner cannot reinterpret an already persisted reference.
    let later_bytes = self::assembly_bytes(&workspace_bytes, store, workspace.workspace, 2);
    let later = NativeAssemblyRecord::parse(&later_bytes).unwrap();
    assert_ne!(later.raw_object_id(), assembly.raw_object_id());
    assert_eq!(later.source_object_id(), assembly.source_object_id());
    assert!(NativeLoadPlan::check_target_reference(
        &deployment,
        workspace,
        store,
        later,
        &workspace_bytes,
        target,
    )
    .is_err());
    let plan_bytes = plan.projection();
    NativeLoadPlanProjection::parse(&plan_bytes)
        .unwrap()
        .check(&plan)
        .unwrap();
    let placement = plan
        .place(&[0x20_0000, 0x40_0000][..plan.members().len()])
        .unwrap();
    assert_eq!(placement.bases().len(), plan.members().len());
    let mut output = vec![0; usize::try_from(plan.members()[0].recipe().image_bytes()).unwrap()];
    assert!(placement.materialize(0, &mut output).unwrap() > 0);
    let related = deployment.related_projection(0).unwrap();
    let action = deployment
        .action_binding_projection(workspace, realm, "run")
        .unwrap();

    // Realm byte framing rejects unsupported tags, missing User ids, and trailing data.
    let mut bad_magic = selection.clone();
    bad_magic[..8].copy_from_slice(b"SOSNSEL1");
    assert!(NativeSelectionProjection::parse(&bad_magic).is_err());
    assert!(NativeSelectionProjection::parse(&selection[..selection.len() - 1]).is_err());
    let mut trailing = selection.clone();
    trailing.push(0);
    assert!(NativeSelectionProjection::parse(&trailing).is_err());
    let mut instance_prefix = 7u64.to_le_bytes().to_vec();
    instance_prefix.push(match realm {
        DeploymentRealm::System => 1,
        DeploymentRealm::User(_) => 2,
    });
    if let DeploymentRealm::User(user) = realm {
        instance_prefix.extend_from_slice(&user.to_le_bytes());
    }
    instance_prefix.extend_from_slice(&(deployment_key.len() as u64).to_le_bytes());
    instance_prefix.extend_from_slice(deployment_key.as_bytes());
    instance_prefix.extend_from_slice(&1_000u64.to_le_bytes());
    let at = selection
        .windows(instance_prefix.len())
        .position(|window| window == instance_prefix)
        .unwrap();
    let realm_at = at + 8;
    let mut unknown_realm = selection.clone();
    unknown_realm[realm_at] = 9;
    assert!(NativeSelectionProjection::parse(&unknown_realm).is_err());
    if realm == DeploymentRealm::User(11) {
        let mut zero_user = selection.clone();
        zero_user[realm_at + 1..realm_at + 9].fill(0);
        assert!(NativeSelectionProjection::parse(&zero_user).is_err());
        let mut short_user = selection.clone();
        short_user.drain(realm_at + 1..realm_at + 9);
        assert!(NativeSelectionProjection::parse(&short_user).is_err());
    }
    if realm == DeploymentRealm::System {
        let mut valid_but_wrong_domain = selection.clone();
        valid_but_wrong_domain.splice(
            realm_at..realm_at + 1,
            [2].into_iter().chain(11u64.to_le_bytes()),
        );
        let parsed = NativeSelectionProjection::parse(&valid_but_wrong_domain).unwrap();
        let called = std::cell::Cell::new(false);
        assert!(parsed
            .with_checked(&graph, &[&namespace], |_| called.set(true))
            .is_err());
        assert!(!called.get());
    }
    let mut bad_plan = plan_bytes;
    bad_plan[..8].copy_from_slice(b"SOSNLDP1");
    assert!(NativeLoadPlanProjection::parse(&bad_plan).is_err());
    let mut bad_plan = plan.projection();
    bad_plan.push(0);
    assert!(NativeLoadPlanProjection::parse(&bad_plan).is_err());
    let mut old_workspace = workspace_bytes.clone();
    old_workspace[..8].copy_from_slice(b"SOSWSEL1");
    assert!(WorkspaceSelectionProjection::parse(&old_workspace).is_err());

    let other_edge = ContentBinding {
        consumer: 0,
        slot: 9,
        provider: Some(ContentProvider {
            node: 2,
            export: 0,
            executable: Some(0),
        }),
    };
    let other_graph =
        DependencyBindings::check(&PACKAGES, &[other_edge], &[], 1, &[trusted()]).unwrap();
    let other_namespace = NamespaceBindings::check(
        &other_graph,
        &states,
        &external,
        NamespaceInput {
            node: 0,
            workspace: 7,
            user,
            deployment: deployment_key,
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
    assert!(
        NativeSelectionProjection::parse(&deployment.selection_projection())
            .unwrap()
            .with_checked(&other_graph, &[&other_namespace], |_| ())
            .is_err()
    );
    let other_capabilities = NativeCapabilityBindings::check(
        &other_graph,
        &[InstanceInput {
            root: 0,
            entry: 0,
            executable: 0,
            deployment: Deployment {
                workspace: 7,
                realm,
                key: deployment_key,
            },
            namespace: &other_namespace,
            uses: &uses,
            policies: &policies,
            choices: &choices,
            environment: EnvironmentPolicy::NoEnvironment,
        }],
        &[],
    )
    .unwrap();
    let other_deployment = NativeDeploymentBindings::check(
        &other_capabilities,
        &[workspace],
        &users,
        &[limits()],
        &actions,
        &[],
    )
    .unwrap();
    let other_plan = NativeLoadPlan::check(&other_deployment, workspace, 0).unwrap();
    let other_source = other_deployment
        .workspace_selection_projection(workspace)
        .unwrap();
    let other_reference = other_deployment
        .action_reference(workspace, realm, "run")
        .unwrap();
    assert_ne!(other_reference.source_object_id, persisted.source_object_id);
    // Same package, Entry and Action spelling cannot silently select a different provider.
    assert_eq!(
        deployment.resolve_action_reference(workspace, &other_source, persisted),
        Err(packaging::native_deployment_bindings::Error::ActionSource)
    );
    assert_eq!(
        deployment.resolve_action_reference(workspace, &other_source, other_reference),
        Err(packaging::native_deployment_bindings::Error::WorkspaceSelection)
    );
    assert_eq!(
        other_deployment.resolve_action_reference(workspace, &workspace_bytes, persisted),
        Err(packaging::native_deployment_bindings::Error::WorkspaceSelection)
    );
    assert!(NativeLoadPlan::check_action_reference(
        &other_deployment,
        workspace,
        &workspace_bytes,
        persisted
    )
    .is_err());
    assert!(NativeLoadPlan::check_target_reference(
        &other_deployment,
        workspace,
        store,
        assembly,
        &workspace_bytes,
        target,
    )
    .is_err());
    assert!(NativeLoadPlan::check_target_reference(
        &deployment,
        workspace,
        store,
        assembly,
        &other_source,
        target,
    )
    .is_err());
    assert!(NativeLoadPlanProjection::parse(&plan.projection())
        .unwrap()
        .check(&other_plan)
        .is_err());
    (
        workspace_bytes,
        related,
        action,
        plan.projection(),
        reference_bytes,
    )
}

fn mixed(reversed: bool) -> (Vec<u8>, [u8; 32], Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>) {
    let original = [0usize, 1, 0, 2];
    let order = if reversed {
        [3usize, 2, 1, 0]
    } else {
        [0usize, 1, 2, 3]
    };
    let node = |old: usize| order.iter().position(|&item| item == old).unwrap() as u16;
    let inputs: Vec<_> = order
        .iter()
        .map(|&old| {
            let p = &PACKAGES[original[old]];
            PackageInput {
                manifest: p.manifest,
                objects: p.objects,
                provenance: p.provenance,
            }
        })
        .collect();
    let mut edges = [
        ContentBinding {
            consumer: node(0),
            slot: 9,
            provider: Some(ContentProvider {
                node: node(1),
                export: 0,
                executable: Some(0),
            }),
        },
        ContentBinding {
            consumer: node(2),
            slot: 9,
            provider: Some(ContentProvider {
                node: node(1),
                export: 0,
                executable: Some(0),
            }),
        },
    ];
    edges.sort_by_key(|edge| (edge.consumer, edge.slot));
    let graph = DependencyBindings::check(&inputs, &edges, &[], 1, &[trusted()]).unwrap();
    let state_inputs: Vec<_> = order
        .iter()
        .enumerate()
        .map(|(index, &old)| state_bindings::PackageInput {
            manifest: inputs[index].manifest,
            objects: inputs[index].objects,
            workspace: 7,
            user: (old == 2).then_some(11),
        })
        .collect();
    let states = StateBindings::check(&state_inputs, &[]).unwrap();
    let external = ExternalViews::check(&[]).unwrap();
    let make_namespace = |root, realm: DeploymentRealm, key| {
        NamespaceBindings::check(
            &graph,
            &states,
            &external,
            NamespaceInput {
                node: root,
                workspace: 7,
                user: realm.user(),
                deployment: key,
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
        .unwrap()
    };
    let system_node = node(0);
    let user_node = node(2);
    let system_namespace = make_namespace(system_node, DeploymentRealm::System, "system-app");
    let user_namespace = make_namespace(user_node, DeploymentRealm::User(11), "user-app");
    let choices = [
        SlotChoice {
            target_slot: 0,
            grant: Some(GrantChoice {
                source: Source::ProcessSelf,
                limits: GrantLimits {
                    rights: shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
                    operation_budget: 1,
                    max_lease_ticks: 1,
                    delegation_depth: 0,
                },
            }),
        },
        SlotChoice {
            target_slot: 1,
            grant: Some(GrantChoice {
                source: Source::Namespace,
                limits: GrantLimits {
                    rights: 0,
                    operation_budget: 1,
                    max_lease_ticks: 1,
                    delegation_depth: 0,
                },
            }),
        },
    ];
    let uses: [ServiceUseBinding; 0] = [];
    let policies: [ServiceSlotPolicy<'_>; 0] = [];
    let deployments = [
        Deployment {
            workspace: 7,
            realm: DeploymentRealm::System,
            key: "system-app",
        },
        Deployment {
            workspace: 7,
            realm: DeploymentRealm::User(11),
            key: "user-app",
        },
    ];
    let mut native_inputs = [
        InstanceInput {
            root: system_node,
            entry: 0,
            executable: 0,
            deployment: deployments[0],
            namespace: &system_namespace,
            uses: &uses,
            policies: &policies,
            choices: &choices,
            environment: EnvironmentPolicy::NoEnvironment,
        },
        InstanceInput {
            root: user_node,
            entry: 0,
            executable: 0,
            deployment: deployments[1],
            namespace: &user_namespace,
            uses: &uses,
            policies: &policies,
            choices: &choices,
            environment: EnvironmentPolicy::NoEnvironment,
        },
    ];
    if reversed {
        native_inputs.swap(0, 1);
    }
    let system_instance = if reversed { 1 } else { 0 };
    let user_instance = 1 - system_instance;
    let capabilities = NativeCapabilityBindings::check(&graph, &native_inputs, &[]).unwrap();
    let duplicate_user_namespace =
        make_namespace(user_node, DeploymentRealm::User(11), "system-app");
    assert!(matches!(
        NativeCapabilityBindings::check(
            &graph,
            &[
                InstanceInput {
                    root: system_node,
                    entry: 0,
                    executable: 0,
                    deployment: deployments[0],
                    namespace: &system_namespace,
                    uses: &uses,
                    policies: &policies,
                    choices: &choices,
                    environment: EnvironmentPolicy::NoEnvironment
                },
                InstanceInput {
                    root: user_node,
                    entry: 0,
                    executable: 0,
                    deployment: Deployment {
                        key: "system-app",
                        ..deployments[1]
                    },
                    namespace: &duplicate_user_namespace,
                    uses: &uses,
                    policies: &policies,
                    choices: &choices,
                    environment: EnvironmentPolicy::NoEnvironment
                },
            ],
            &[]
        ),
        Err(packaging::native_capability_bindings::Error::DuplicateDeployment)
    ));
    let workspace = WorkspacePolicy {
        workspace: 7,
        isolation: WorkspaceIsolation::VirtualMachine,
        assembler_deployment: "assembler",
        limits: limits(),
    };
    let user_limits = UserLimits {
        workspace: 7,
        user: 11,
        limits: limits(),
    };
    let actions = [
        NativeAction {
            name: "run",
            instance: system_instance,
        },
        NativeAction {
            name: "run",
            instance: user_instance,
        },
    ];
    let deployment = NativeDeploymentBindings::check(
        &capabilities,
        &[workspace],
        &[user_limits],
        &[limits(), limits()],
        &actions,
        &[],
    )
    .unwrap();
    assert_eq!(deployment.users().len(), 1);
    let source = deployment
        .workspace_selection_projection(workspace)
        .unwrap();
    let references = [
        deployment
            .action_reference(workspace, DeploymentRealm::System, "run")
            .unwrap(),
        deployment
            .action_reference(workspace, DeploymentRealm::User(11), "run")
            .unwrap(),
    ];
    assert_eq!(
        references[0].source_object_id,
        references[1].source_object_id
    );
    let mut reference_bytes = vec![0; shared::native_action::BYTES * 2];
    let record_bytes = assembly_bytes(&source, [0x51; 32], workspace.workspace, 1);
    let record = NativeAssemblyRecord::parse(&record_bytes).unwrap();
    let mut target_bytes = vec![0; shared::native_action::TARGET_BYTES * 2];
    for (index, reference) in references.into_iter().enumerate() {
        reference
            .encode_into(&mut reference_bytes[index * shared::native_action::BYTES..])
            .unwrap();
        record
            .target_reference(reference)
            .unwrap()
            .encode_into(&mut target_bytes[index * shared::native_action::TARGET_BYTES..])
            .unwrap();
    }
    let selection = deployment.selection_projection();
    let parsed = NativeSelectionProjection::parse(&selection).unwrap();
    // Parsed roots are canonical forest ordinals, not the original host node
    // indices. Rebuild that graph from independently verified signed packages.
    let original_forest = capabilities.dependency_forest();
    let ordered: Vec<_> = (0..parsed.forest().node_count())
        .map(|ordinal| {
            let original = (0..inputs.len())
                .find(|&original| {
                    original_forest.node_ordinal(original as u16) == Some(ordinal as u16)
                })
                .unwrap();
            let package = &inputs[original];
            PackageInput {
                manifest: package.manifest,
                objects: package.objects,
                provenance: package.provenance,
            }
        })
        .collect();
    let imported_graph =
        DependencyBindings::check_forest(parsed.forest(), &ordered, 1, &[trusted()]).unwrap();
    let state_inputs: Vec<_> = ordered
        .iter()
        .enumerate()
        .map(|(node, package)| {
            let user = parsed
                .instances()
                .iter()
                .find(|instance| usize::from(instance.root) == node)
                .and_then(|instance| instance.deployment.realm.user());
            state_bindings::PackageInput {
                manifest: package.manifest,
                objects: package.objects,
                workspace: 7,
                user,
            }
        })
        .collect();
    let imported_states = StateBindings::check(&state_inputs, &[]).unwrap();
    let namespace_projections: Vec<_> = parsed
        .instances()
        .iter()
        .map(|instance| {
            packaging::namespace_bindings::NamespaceProjection::parse(instance.namespace, &external)
                .unwrap()
        })
        .collect();
    let imported_namespaces: Vec<_> = parsed
        .instances()
        .iter()
        .zip(&namespace_projections)
        .map(|(instance, namespace)| {
            namespace
                .check(
                    &imported_graph,
                    &imported_states,
                    &external,
                    instance.root,
                    instance.deployment,
                )
                .unwrap()
        })
        .collect();
    let imported_namespaces: Vec<_> = imported_namespaces.iter().collect();
    parsed
        .with_checked(&imported_graph, &imported_namespaces, |checked| {
            assert_eq!(checked.users().len(), 1);
            assert_eq!(checked.capabilities().instances().len(), 2);
            let system_plan = NativeLoadPlan::check(checked, workspace, 0).unwrap();
            let user_plan = NativeLoadPlan::check(checked, workspace, 1).unwrap();
            // Reload fixed reference bytes and independently rebuild the composition.
            for (index, expected) in [&system_plan, &user_plan].into_iter().enumerate() {
                let offset = index * shared::native_action::BYTES;
                let persisted = NativeActionReference::parse(
                    &reference_bytes[offset..offset + shared::native_action::BYTES],
                )
                .unwrap();
                let plan =
                    NativeLoadPlan::check_action_reference(checked, workspace, &source, persisted)
                        .unwrap();
                assert_eq!(plan.projection(), expected.projection());
                let offset = index * shared::native_action::TARGET_BYTES;
                let pinned = NativeTargetReference::parse(
                    &target_bytes[offset..offset + shared::native_action::TARGET_BYTES],
                )
                .unwrap();
                let pinned_plan = NativeLoadPlan::check_target_reference(
                    checked, workspace, [0x51; 32], record, &source, pinned,
                )
                .unwrap();
                assert_eq!(pinned_plan.projection(), expected.projection());
            }
            assert_ne!(system_plan.projection(), user_plan.projection());
            assert!(NativeLoadPlanProjection::parse(&system_plan.projection())
                .unwrap()
                .check(&user_plan)
                .is_err());
        })
        .unwrap();
    let workspace_bytes = deployment
        .workspace_selection_projection(workspace)
        .unwrap();
    let owner = WorkspaceSelectionProjection::parse(&workspace_bytes).unwrap();
    owner.check(workspace, &deployment).unwrap();
    assert_eq!(owner.local_instances().len(), 2);
    assert!(owner.remote_instances().is_empty());

    let mut too_large = limits();
    too_large.cpu_time_ns += 1;
    let mut excessive = [limits(), limits()];
    excessive[usize::from(system_instance)] = too_large;
    assert!(matches!(
        NativeDeploymentBindings::check(
            &capabilities,
            &[workspace],
            &[user_limits],
            &excessive,
            &actions,
            &[]
        ),
        Err(packaging::native_deployment_bindings::Error::Limits)
    ));
    let mut no_floor = limits();
    no_floor.processes = 0;
    let mut below_floor = [limits(), limits()];
    below_floor[usize::from(system_instance)] = no_floor;
    assert!(matches!(
        NativeDeploymentBindings::check(
            &capabilities,
            &[workspace],
            &[user_limits],
            &below_floor,
            &actions,
            &[]
        ),
        Err(packaging::native_deployment_bindings::Error::Minimum)
    ));
    let mut smaller_user_parent = limits();
    smaller_user_parent.cpu_time_ns -= 1;
    let smaller_user = UserLimits {
        limits: smaller_user_parent,
        ..user_limits
    };
    assert!(matches!(
        NativeDeploymentBindings::check(
            &capabilities,
            &[workspace],
            &[smaller_user],
            &[limits(), limits()],
            &actions,
            &[]
        ),
        Err(packaging::native_deployment_bindings::Error::Limits)
    ));
    assert!(matches!(
        NativeDeploymentBindings::check(
            &capabilities,
            &[workspace],
            &[],
            &[limits(), limits()],
            &actions,
            &[]
        ),
        Err(packaging::native_deployment_bindings::Error::Coverage)
    ));

    let related = deployment.related_projection(system_instance).unwrap();
    let digest = deployment.assembly_content_digest(workspace).unwrap();
    let action = deployment
        .action_binding_projection(workspace, DeploymentRealm::System, "run")
        .unwrap();
    (
        selection,
        digest,
        related,
        action,
        reference_bytes,
        target_bytes,
    )
}

#[test]
fn signed_native_static_selection_roundtrips_in_both_typed_realms() {
    let system = build(DeploymentRealm::System);
    let user = build(DeploymentRealm::User(11));
    assert_ne!(system.0, user.0);
    assert_ne!(system.1, user.1);
    assert_ne!(system.2, user.2);
    assert_ne!(system.3, user.3);
}

#[test]
fn mixed_system_user_reconstruction_budget_and_input_order_are_checked() {
    let forward = mixed(false);
    let reversed = mixed(true);
    assert_eq!(forward, reversed);
    assert_eq!(forward.2, build(DeploymentRealm::System).1);
    assert_ne!(forward.3, build(DeploymentRealm::System).2);
}
