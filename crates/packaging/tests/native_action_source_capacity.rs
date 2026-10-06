//! The complete checked workspace-selection source is rejected at the RawStore
//! payload boundary; no local or truncated action source is published.
use packaging::dependency_bindings::{
    ContentBinding, ContentProvider, DependencyBindings, PackageInput,
};
use packaging::external_views::ExternalViews;
use packaging::initial_capability_bindings::{
    Deployment, DeploymentRealm, GrantChoice, GrantLimits, SlotChoice, Source,
};
use packaging::namespace_bindings::{
    ActionView, ActionVisibility, DataBinding, NamespaceBindings, NamespaceInput, OwnerAlias,
    TmpPolicy,
};
use packaging::native_capability_bindings::{InstanceInput, NativeCapabilityBindings};
use packaging::native_deployment_bindings::{
    NativeAction, NativeDeploymentBindings, UserLimits, WorkspaceIsolation, WorkspacePolicy,
};
use packaging::state_bindings::{self, StateBindings};
use shared::assembly_data_grant as dg;
use shared::build_provenance::{provenance_signing_key_id, TrustedProvenanceKey};
use shared::environment_policy::EnvironmentPolicy;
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

#[test]
fn action_reference_rejects_complete_checked_source_over_raw_store_limit() {
    const WORKSPACE: u64 = 7;
    const USER: u64 = 11;
    const DEPLOYMENT: &str = "app";

    let graph = DependencyBindings::check(
        &PACKAGES,
        &[ContentBinding {
            consumer: 0,
            slot: 9,
            provider: Some(ContentProvider {
                node: 1,
                export: 0,
                executable: Some(0),
            }),
        }],
        &[],
        1,
        &[trusted()],
    )
    .unwrap();
    let state_inputs: Vec<_> = PACKAGES
        .iter()
        .map(|package| state_bindings::PackageInput {
            manifest: package.manifest,
            objects: package.objects,
            workspace: WORKSPACE,
            user: Some(USER),
        })
        .collect();
    let states = StateBindings::check(&state_inputs, &[]).unwrap();
    let external = ExternalViews::check(&[]).unwrap();

    let owner = dg::Owner::User {
        workspace: WORKSPACE,
        user: USER,
    };
    let alias = "owner-eleven";
    let aliases = [OwnerAlias { owner, alias }];
    let long_component = |index: usize| {
        let mut value = format!("entry-{index:03}");
        value.push_str(&"x".repeat(64 - value.len()));
        value
    };
    // Fourteen legal 64-byte components make each path 909 bytes. A unique
    // first component makes every binding ordered and non-overlapping.
    let paths: Vec<String> = (0..256)
        .map(|index| {
            let first = long_component(index);
            let rest = vec!["x".repeat(64); 13];
            std::iter::once(first)
                .chain(rest)
                .collect::<Vec<_>>()
                .join("/")
        })
        .collect();
    assert_eq!(paths[0].len(), 909);
    assert!(paths.windows(2).all(|pair| pair[0] < pair[1]));

    let grant = dg::DataGrantChoice {
        source_workspace: 2,
        source_deployment: "vfs",
        grant: 99,
        owner,
        subject: dg::PrincipalRef::User(USER),
        target_workspace: WORKSPACE,
        target_deployment: DEPLOYMENT,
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
    let data: Vec<_> = paths
        .iter()
        .map(|path| DataBinding {
            owner,
            path,
            target,
        })
        .collect();
    let namespace = NamespaceBindings::check(
        &graph,
        &states,
        &external,
        NamespaceInput {
            node: 0,
            workspace: WORKSPACE,
            user: Some(USER),
            deployment: DEPLOYMENT,
            actions: ActionView {
                assembler_deployment: "assembler",
                visibility: ActionVisibility::AllAuthorized,
            },
            tmp: TmpPolicy {
                max_bytes: 0,
                max_entries: 0,
            },
            aliases: &aliases,
            data: &data,
            mounts: &[],
        },
    )
    .unwrap();
    assert!(
        namespace.namespace_projection().len()
            <= packaging::namespace_bindings::MAX_PROJECTION_BYTES
    );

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
    let uses = [];
    let policies = [];
    let capabilities = NativeCapabilityBindings::check(
        &graph,
        &[InstanceInput {
            root: 0,
            entry: 0,
            executable: 0,
            deployment: Deployment {
                workspace: WORKSPACE,
                realm: DeploymentRealm::User(USER),
                key: DEPLOYMENT,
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
        workspace: WORKSPACE,
        isolation: WorkspaceIsolation::VirtualMachine,
        assembler_deployment: "assembler",
        limits: limits(),
    };
    let deployment = NativeDeploymentBindings::check(
        &capabilities,
        &[workspace],
        &[UserLimits {
            workspace: WORKSPACE,
            user: USER,
            limits: limits(),
        }],
        &[limits()],
        &[NativeAction {
            name: "run",
            instance: 0,
        }],
        &[],
    )
    .unwrap();

    let complete_source = deployment
        .workspace_selection_projection(workspace)
        .unwrap();
    let raw_limit = shared::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES as usize;
    assert_eq!(&complete_source[..8], b"SOSWSEL2");
    assert!(complete_source.len() > raw_limit);
    let final_path = paths.last().unwrap();
    assert!(complete_source
        .windows(final_path.len())
        .any(|window| window == final_path.as_bytes()));
    assert_eq!(
        deployment.action_reference(workspace, DeploymentRealm::User(USER), "run"),
        Err(packaging::native_deployment_bindings::Error::ActionSourceCapacity)
    );
}
