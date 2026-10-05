//! Real namespace composition with non-empty User/Workspace state choices.
//! The schema bytes are static metadata only; this test does not claim migration/runtime effects.
use ed25519_dalek::{Signer, SigningKey};
use packaging::dependency_bindings::{
    ContentBinding, ContentProvider, DependencyBindings, PackageInput,
};
use packaging::initial_capability_bindings::DeploymentRealm;
use packaging::namespace_bindings::{
    ActionView, ActionVisibility, Error as NamespaceError, NamespaceBindings, NamespaceInput,
    NamespaceProjection, TmpPolicy,
};
use packaging::state_bindings::{self as state, Access, BranchRef, StateBinding, StateBindings};
use shared::build_provenance::{
    encode_build_provenance_attestation, encode_build_provenance_signed_prefix,
    provenance_signing_key_id, BuildProvenancePayload, TrustedProvenanceKey,
};
use shared::package_manifest::{
    self as manifest, ManifestInput, Object, ObjectKind, PackageManifest, State, StateScope,
};
use shared::package_requirements::PackageVersion;
use shared::state_schema::StateSchema;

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

const SCHEMA: &[u8] = include_bytes!("../../shared/tests/fixtures/state-schema-v1.bin");
const CONTRACT: &[u8] = content!("answer.contract");
const ENTRY: &[u8] = content!("consumer.entry-contract");
const ELF: &[u8] = content!("consumer.elf");
const CONSUMER: &[u8] = content!("consumer.manifest");
const PROVIDER1: &[u8] = content!("provider1.manifest");
const PROVIDER1_ELF: &[u8] = content!("provider1.elf");
const PROVIDER2: &[u8] = content!("provider2.manifest");
const PROVIDER2_ELF: &[u8] = content!("provider2.elf");

struct Package {
    manifest: Vec<u8>,
    objects: Vec<Vec<u8>>,
    provenance: Vec<u8>,
}

fn signed_provenance(manifest: &PackageManifest<'_>) -> Vec<u8> {
    let signing = SigningKey::from_bytes(&[0x53; 32]);
    let public = signing.verifying_key().to_bytes();
    let key_id = provenance_signing_key_id(public);
    let payload = BuildProvenancePayload {
        trust_policy_epoch: 1,
        package_revision_digest: manifest.revision_digest(),
        source_revision_digest: [1; 32],
        source_content_digest: [2; 32],
        compiler_identity_digest: [3; 32],
        target_spec_digest: [4; 32],
        cargo_invocation_digest: [5; 32],
        codegen_flags_digest: [6; 32],
        linker_script_digest: [7; 32],
        build_environment_digest: [8; 32],
        builder_identity: [9; 32],
    };
    let prefix = encode_build_provenance_signed_prefix(payload, key_id).unwrap();
    encode_build_provenance_attestation(prefix, signing.sign(&prefix).to_bytes())
        .unwrap()
        .to_vec()
}

fn consumer_with_states() -> Package {
    let base = PackageManifest::parse(CONSUMER).unwrap();
    let objects = [
        base.object(0).unwrap(),
        base.object(1).unwrap(),
        Object {
            path: "state/schema",
            kind: ObjectKind::StateSchema,
            byte_length: SCHEMA.len() as u64,
            hash: manifest::object_hash(SCHEMA),
        },
        base.object(2).unwrap(),
    ];
    let executable = [base.executable(0).unwrap()];
    let entries = [manifest::Entry {
        contract_object: 3,
        ..base.entry(0).unwrap()
    }];
    let aliases = [base.alias(0).unwrap()];
    let states = [
        State {
            scope: StateScope::User,
            schema_object: 2,
            migration_entry: None,
        },
        State {
            scope: StateScope::Workspace,
            schema_object: 2,
            migration_entry: None,
        },
    ];
    let input = ManifestInput {
        package_id: base.package_id(),
        version: PackageVersion::new(1, 0, 0),
        objects: &objects,
        executables: &executable,
        entries: &entries,
        exports: &[],
        interfaces: &[],
        states: &states,
        aliases: &aliases,
        content: base.content(),
        services: base.services(),
    };
    let mut bytes = vec![0; manifest::MAX_BYTES];
    let length = manifest::encode(&input, &mut bytes).unwrap();
    bytes.truncate(length);
    let parsed = PackageManifest::parse(&bytes).unwrap();
    let owned_objects = vec![
        CONTRACT.to_vec(),
        ELF.to_vec(),
        SCHEMA.to_vec(),
        ENTRY.to_vec(),
    ];
    parsed
        .check_objects(|index| owned_objects.get(index as usize).map(Vec::as_slice))
        .unwrap();
    let provenance = signed_provenance(&parsed);
    Package {
        manifest: bytes,
        objects: owned_objects,
        provenance,
    }
}

fn checked_graph<'a>(
    package_inputs: &[PackageInput<'a>],
    user_branch: u64,
    workspace_branch: u64,
    user_access: Access,
    workspace_access: Access,
) -> (DependencyBindings<'a>, StateBindings) {
    let signing = SigningKey::from_bytes(&[0x53; 32]);
    let public = signing.verifying_key().to_bytes();
    let trusted = TrustedProvenanceKey::new(provenance_signing_key_id(public), public).unwrap();
    let fixture_public: [u8; 32] = evidence!("builder.pub").try_into().unwrap();
    let fixture_trusted =
        TrustedProvenanceKey::new(provenance_signing_key_id(fixture_public), fixture_public)
            .unwrap();
    let deps = DependencyBindings::check(
        package_inputs,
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
        &[trusted, fixture_trusted],
    )
    .unwrap();

    let schema_digest = StateSchema::parse(SCHEMA).unwrap().digest();
    let state_inputs: Vec<_> = package_inputs
        .iter()
        .map(|input| state::PackageInput {
            manifest: input.manifest,
            objects: input.objects,
            workspace: 1,
            user: Some(7),
        })
        .collect();
    let package_id = PackageManifest::parse(package_inputs[0].manifest)
        .unwrap()
        .package_id();
    let states = StateBindings::check(
        &state_inputs,
        &[
            StateBinding {
                node: 0,
                target: BranchRef {
                    workspace: 1,
                    user: Some(7),
                    package_id,
                    branch: user_branch,
                },
                schema_digest,
                access: user_access,
                migration_executable: None,
            },
            StateBinding {
                node: 0,
                target: BranchRef {
                    workspace: 1,
                    user: None,
                    package_id,
                    branch: workspace_branch,
                },
                schema_digest,
                access: workspace_access,
                migration_executable: None,
            },
        ],
    )
    .unwrap();
    (deps, states)
}

fn namespace_input() -> NamespaceInput<'static> {
    NamespaceInput {
        node: 0,
        workspace: 1,
        user: Some(7),
        deployment: "app",
        actions: ActionView {
            assembler_deployment: "assembler",
            visibility: ActionVisibility::Named(&[]),
        },
        tmp: TmpPolicy {
            max_bytes: 4096,
            max_entries: 8,
        },
        aliases: &[],
        data: &[],
        mounts: &[],
    }
}

#[test]
fn real_user_and_workspace_state_choices_change_namespace_and_related_projection() {
    let consumer = consumer_with_states();
    let objects: Vec<_> = consumer.objects.iter().map(Vec::as_slice).collect();
    let inputs = [
        PackageInput {
            manifest: &consumer.manifest,
            objects: &objects,
            provenance: &consumer.provenance,
        },
        PackageInput {
            manifest: PROVIDER1,
            objects: &[CONTRACT, PROVIDER1_ELF],
            provenance: evidence!("provider1.provenance"),
        },
        PackageInput {
            manifest: PROVIDER2,
            objects: &[CONTRACT, PROVIDER2_ELF],
            provenance: evidence!("provider2.provenance"),
        },
    ];
    let (deps, states) = checked_graph(&inputs, 7, 8, Access::ReadWrite, Access::ReadWrite);
    let views = packaging::external_views::ExternalViews::check(&[]).unwrap();
    let base = NamespaceBindings::check(&deps, &states, &views, namespace_input()).unwrap();
    let bytes = base.namespace_projection();
    let parsed = NamespaceProjection::parse(&bytes, &views).unwrap();
    let state_inputs: Vec<_> = inputs
        .iter()
        .map(|input| state::PackageInput {
            manifest: input.manifest,
            objects: input.objects,
            workspace: 1,
            user: Some(7),
        })
        .collect();
    let mut projections: Vec<_> = (0..inputs.len())
        .map(|node| states.projection(node as u16).unwrap())
        .collect();
    projections[0] = parsed.state_projection().to_vec();
    let projections: Vec<_> = projections.iter().map(Vec::as_slice).collect();
    let imported_states = StateBindings::check_projections(&state_inputs, &projections).unwrap();
    let deployment = packaging::initial_capability_bindings::Deployment {
        workspace: 1,
        realm: DeploymentRealm::User(7),
        key: "app",
    };
    let imported = parsed
        .check(&deps, &imported_states, &views, 0, deployment)
        .unwrap();
    assert_eq!(imported.namespace_projection(), bytes);
    assert_eq!(imported.related_projection(), base.related_projection());
    // Same package bytes, provenance, schema and owner; change each branch and
    // access choice independently, including Workspace-scoped state.
    for (user_branch, workspace_branch, user_access, workspace_access) in [
        (9, 8, Access::ReadWrite, Access::ReadWrite),
        (7, 9, Access::ReadWrite, Access::ReadWrite),
        (7, 8, Access::ReadOnly, Access::ReadWrite),
        (7, 8, Access::ReadWrite, Access::ReadOnly),
    ] {
        let (changed_deps, changed_states) = checked_graph(
            &inputs,
            user_branch,
            workspace_branch,
            user_access,
            workspace_access,
        );
        assert_ne!(
            states.projection(0).unwrap(),
            changed_states.projection(0).unwrap()
        );
        let changed =
            NamespaceBindings::check(&changed_deps, &changed_states, &views, namespace_input())
                .unwrap();
        assert_ne!(base.namespace_projection(), changed.namespace_projection());
        assert_ne!(base.related_projection(), changed.related_projection());
        assert!(matches!(
            parsed.check(&changed_deps, &changed_states, &views, 0, deployment),
            Err(NamespaceError::Projection)
        ));
    }

    let wrong_source = NamespaceBindings::check(
        &deps,
        &states,
        &views,
        NamespaceInput {
            workspace: 2,
            ..namespace_input()
        },
    );
    assert!(matches!(
        wrong_source,
        Err(NamespaceError::State(state::Error::Reference))
    ));
}
