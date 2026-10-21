#![cfg(feature = "package-format")]

//! Structural BP1/BP2 corpus. IDs and targets are declarations, not approved source fixtures.
use shared::blueprint_selection::{encode_configuration, ConfigurationRecord, SelectionRecord};
use shared::native_action::{DeploymentRealm, NativeActionReference, NativeTargetReference};
use shared::raw_store::{RAW_STORE_OBJECT_ID_DIGEST_DOMAIN, RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES};
use shared::resource_policy::ResourceLimits;
use shared::service_blueprint::{self, Node, ServiceBlueprint, WorkspaceKind};

fn raw_id(bytes: &[u8]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(bytes);
    *hash.finalize().as_bytes()
}

const ASSEMBLY: [u8; 32] = [0x10; 32];
const DRIFTED_ASSEMBLY: [u8; 32] = [0x11; 32];
const SOURCE: [u8; 32] = [0x20; 32];
const OTHER: [u8; 32] = [0x30; 32];

fn reference(assembly_object_id: [u8; 32], name: &'static str) -> NativeTargetReference<'static> {
    NativeTargetReference {
        assembly_object_id,
        action: NativeActionReference {
            source_object_id: SOURCE,
            realm: DeploymentRealm::System,
            name,
        },
    }
}

fn configuration(workspace: u64, revision: u64, payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES as usize];
    let length = encode_configuration(
        workspace,
        revision,
        reference(ASSEMBLY, "loader"),
        &[ASSEMBLY, SOURCE, OTHER],
        payload,
        &mut bytes,
    )
    .unwrap();
    bytes.truncate(length);
    bytes
}

fn graph(kind: WorkspaceKind, assembly_object_id: [u8; 32], name: &'static str) -> Vec<u8> {
    let node = Node {
        id: 10,
        target: reference(assembly_object_id, name),
        required_target: true,
        limits: ResourceLimits {
            period_ns: 100,
            cpu_time_ns: 10,
            io_bytes: 0,
            virtual_pages: 4,
            preserve_pages: 2,
            resident_pages: 1,
            io_queue_entries: 0,
            processes: 1,
            threads: 1,
            handle_entries: 3,
            inbound_invocations: 1,
        },
        arguments: &[],
    };
    let mut bytes = vec![0; service_blueprint::MAX_BYTES];
    let length = service_blueprint::encode_into(kind, &[node], &[], &mut bytes).unwrap();
    bytes.truncate(length);
    bytes
}

#[test]
fn selection_pins_whole_config_while_ro_payload_preserves_original_dag_targets() {
    for (workspace, kind) in [(17, WorkspaceKind::System), (29, WorkspaceKind::Normal)] {
        let old_graph = graph(kind, ASSEMBLY, "support-a");
        let new_graph = graph(kind, ASSEMBLY, "support-b");
        let old_bytes = configuration(workspace, 1, &old_graph);
        let new_bytes = configuration(workspace, 2, &new_graph);
        let old = ConfigurationRecord::parse(&old_bytes).unwrap();
        let new = ConfigurationRecord::parse(&new_bytes).unwrap();
        let selection = SelectionRecord {
            store_id: [9; 32],
            workspace_id: workspace,
            next_configuration_object_id: raw_id(new.as_bytes()),
            last_usable_object_id: Some(raw_id(old.as_bytes())),
        };
        let mut wire = [0; 128];
        assert_eq!(selection.encode_into(&mut wire).unwrap(), wire.len());
        assert_eq!(SelectionRecord::parse(&wire).unwrap(), selection);
        assert_ne!(
            selection.next_configuration_object_id,
            raw_id(new.payload())
        );
        assert_ne!(
            selection.next_configuration_object_id,
            old.loader().action.source_object_id
        );
        assert_ne!(
            selection.next_configuration_object_id,
            selection.last_usable_object_id.unwrap()
        );
        for (config, payload, name, revision) in [
            (old, &old_graph, "support-a", 1),
            (new, &new_graph, "support-b", 2),
        ] {
            assert_eq!(config.workspace_id(), workspace);
            assert_eq!(config.configuration_revision(), revision);
            assert_eq!(config.payload(), payload);
            assert_eq!(config.loader(), reference(ASSEMBLY, "loader"));
            assert_eq!(config.loader().assembly_object_id, ASSEMBLY);
            assert_eq!(config.loader().action.source_object_id, SOURCE);
            assert_eq!(config.object_at(0), Some(ASSEMBLY));
            assert_eq!(config.object_at(1), Some(SOURCE));
            assert_eq!(config.object_at(2), Some(OTHER));
            let dag = ServiceBlueprint::parse(config.payload()).unwrap();
            assert_eq!(dag.workspace(), kind);
            assert_eq!(dag.node(0).unwrap().target, reference(ASSEMBLY, name));
        }
    }
}

#[test]
fn configuration_is_loader_format_independent_and_workspace_is_in_its_content_identity() {
    let payload = b"another loader's opaque configuration";
    assert!(ServiceBlueprint::parse(payload).is_err());
    let system_bytes = configuration(17, 1, payload);
    let normal_bytes = configuration(29, 1, payload);
    assert_ne!(raw_id(&system_bytes), raw_id(&normal_bytes));
    for bytes in [&system_bytes, &normal_bytes] {
        let config = ConfigurationRecord::parse(bytes).unwrap();
        assert_eq!(config.payload(), payload);
        assert_eq!(config.dependency_count(), 3);
        assert_eq!(config.object_at(0), Some(ASSEMBLY));
        assert_eq!(config.object_at(1), Some(SOURCE));
        assert_eq!(config.object_at(2), Some(OTHER));
        assert_eq!(config.object_at(3), None);
        let selected = SelectionRecord {
            store_id: [9; 32],
            workspace_id: config.workspace_id(),
            next_configuration_object_id: raw_id(config.as_bytes()),
            last_usable_object_id: None,
        };
        let mut wire = [0; 128];
        selected.encode_into(&mut wire).unwrap();
        assert_eq!(SelectionRecord::parse(&wire).unwrap(), selected);
    }
    // This demonstrates byte scoping only; no management, retention or launch grant is made.
}

#[test]
fn assembly_identity_drift_changes_configuration_and_dag_targets() {
    let payload = b"same immutable payload";
    let mut base = vec![0; RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES as usize];
    let length = encode_configuration(
        17,
        1,
        reference(ASSEMBLY, "loader"),
        &[ASSEMBLY, SOURCE],
        payload,
        &mut base,
    )
    .unwrap();
    base.truncate(length);
    let mut drifted = vec![0; RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES as usize];
    let length = encode_configuration(
        17,
        1,
        reference(DRIFTED_ASSEMBLY, "loader"),
        &[DRIFTED_ASSEMBLY, SOURCE],
        payload,
        &mut drifted,
    )
    .unwrap();
    drifted.truncate(length);
    let base_record = ConfigurationRecord::parse(&base).unwrap();
    let drifted_record = ConfigurationRecord::parse(&drifted).unwrap();
    assert_ne!(raw_id(&base), raw_id(&drifted));
    assert_eq!(base_record.loader().action.source_object_id, SOURCE);
    assert_eq!(drifted_record.loader().action.source_object_id, SOURCE);
    assert_eq!(base_record.loader().assembly_object_id, ASSEMBLY);
    assert_eq!(drifted_record.loader().assembly_object_id, DRIFTED_ASSEMBLY);

    let base_graph = graph(WorkspaceKind::System, ASSEMBLY, "loader");
    let drifted_graph = graph(WorkspaceKind::System, DRIFTED_ASSEMBLY, "loader");
    assert_ne!(base_graph, drifted_graph);
    assert_eq!(
        ServiceBlueprint::parse(&base_graph)
            .unwrap()
            .node(0)
            .unwrap()
            .target
            .assembly_object_id,
        ASSEMBLY
    );
    assert_eq!(
        ServiceBlueprint::parse(&drifted_graph)
            .unwrap()
            .node(0)
            .unwrap()
            .target
            .assembly_object_id,
        DRIFTED_ASSEMBLY
    );
}
