use shared::native_action::{DeploymentRealm, NativeActionReference, NativeTargetReference};
use shared::resource_policy::ResourceLimits;
use shared::service_blueprint::{
    encode_arguments, encode_into, AdmissionError, Dependency, DependencyKind, Error, Node, NodeRejection,
    ServiceBlueprint, WorkspaceKind, EDGE_BYTES, HEADER_BYTES, MAX_BYTES, NODE_BYTES,
};

#[test]
fn signed_node_argv_roundtrips_and_rejects_noncanonical_bytes() {
    let mut argv = [0; 32];
    let argv_len = encode_arguments(&["native-content", ""], &mut argv).unwrap();
    let mut node = nodes()[2];
    node.arguments = &argv[..argv_len];
    let mut bytes = vec![0; MAX_BYTES];
    let length = encode_into(WorkspaceKind::System, &[node], &[], &mut bytes).unwrap();
    bytes.truncate(length);
    let parsed = ServiceBlueprint::parse(&bytes).unwrap();
    let decoded = parsed.node(0).unwrap().decoded_arguments().unwrap();
    assert_eq!(decoded.len(), 2);
    assert_eq!(decoded.get(0), Some("native-content"));
    assert_eq!(decoded.get(1), Some(""));
    assert_eq!(decoded.get(2), None);

    let mut changed = bytes.clone();
    changed[HEADER_BYTES + 240] = 1;
    assert!(matches!(ServiceBlueprint::parse(&changed), Err(Error::Arguments)));
    changed = bytes.clone();
    changed[HEADER_BYTES + NODE_BYTES + 4] = 0;
    assert!(matches!(ServiceBlueprint::parse(&changed), Err(Error::Arguments)));
    changed = bytes.clone();
    changed[HEADER_BYTES + NODE_BYTES] = 0;
    assert!(matches!(ServiceBlueprint::parse(&changed), Err(Error::Arguments)));
    assert_eq!(encode_arguments(&["a\0b"], &mut argv), Err(Error::Arguments));

    let too_many = vec![""; shared::startup_abi::STARTUP_ARG_MAX_COUNT + 1];
    let mut large = vec![0; MAX_BYTES];
    assert_eq!(encode_arguments(&too_many, &mut large), Err(Error::Capacity));
    let too_long = "x".repeat(shared::startup_abi::STARTUP_ARG_MAX_BYTES + 1);
    assert_eq!(encode_arguments(&[&too_long], &mut large), Err(Error::Arguments));
    // This fits the Blueprint argv blob, but exceeds the StartupData record budget.
    let overflowing_startup = vec!["x".repeat(250); shared::startup_abi::STARTUP_ARG_MAX_COUNT];
    let references: Vec<_> = overflowing_startup.iter().map(String::as_str).collect();
    assert_eq!(encode_arguments(&references, &mut large), Err(Error::Capacity));
}

fn limits(cpu_time_ns: u64) -> ResourceLimits {
    ResourceLimits {
        period_ns: 100,
        cpu_time_ns,
        io_bytes: 10,
        virtual_pages: 4,
        preserve_pages: 2,
        resident_pages: 1,
        io_queue_entries: 1,
        processes: 1,
        threads: 1,
        handle_entries: 3,
        inbound_invocations: 1,
    }
}

fn target(
    assembly: u8,
    source: u8,
    realm: DeploymentRealm,
    name: &'static str,
) -> NativeTargetReference<'static> {
    NativeTargetReference {
        assembly_object_id: [assembly; 32],
        action: NativeActionReference {
            source_object_id: [source; 32],
            realm,
            name,
        },
    }
}

fn nodes() -> [Node<'static>; 3] {
    [
        Node {
            id: 10,
            target: target(0xa1, 1, DeploymentRealm::System, "loader"),
            required_target: false,
            limits: limits(10),
            arguments: &[],
        },
        Node {
            id: 20,
            target: target(0xb2, 2, DeploymentRealm::User(7), "shell"),
            required_target: false,
            limits: limits(10),
            arguments: &[],
        },
        Node {
            id: 30,
            target: target(0xa1, 1, DeploymentRealm::System, "loader"),
            required_target: true,
            limits: limits(10),
            arguments: &[],
        },
    ]
}

fn dependencies() -> [Dependency; 3] {
    [
        Dependency {
            dependent: 20,
            prerequisite: 10,
            kind: DependencyKind::StartAfter,
        },
        Dependency {
            dependent: 30,
            prerequisite: 10,
            kind: DependencyKind::Requires,
        },
        Dependency {
            dependent: 30,
            prerequisite: 20,
            kind: DependencyKind::StartAfter,
        },
    ]
}

fn encoded() -> Vec<u8> {
    let mut output = vec![0; MAX_BYTES];
    let length = encode_into(
        WorkspaceKind::System,
        &nodes(),
        &dependencies(),
        &mut output,
    )
    .unwrap();
    output.truncate(length);
    output
}

#[test]
fn canonical_roundtrip_preserves_exact_action_targets_and_two_edge_kinds() {
    let bytes = encoded();
    assert_eq!(bytes.len(), HEADER_BYTES + 3 * NODE_BYTES + 3 * EDGE_BYTES);
    assert_eq!(&bytes[..8], b"SOSDAG04");
    assert_eq!(&bytes[8..12], &[4, 0, 32, 0]);
    assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 812);
    assert_eq!(&bytes[16..21], &[3, 0, 3, 0, 1]);
    let view = ServiceBlueprint::parse(&bytes).unwrap();
    assert_eq!(view.workspace(), WorkspaceKind::System);
    assert_eq!(view.node_count(), 3);
    assert_eq!(view.dependency_count(), 3);
    assert_eq!(view.node(0), Some(nodes()[0]));
    assert_eq!(view.node(2), Some(nodes()[2]));
    assert_eq!(view.node(3), None);
    assert_eq!(view.dependency(0).unwrap().kind, DependencyKind::StartAfter);
    assert_eq!(view.dependency(1).unwrap().kind, DependencyKind::Requires);
    assert_eq!(view.dependency(2).unwrap().kind, DependencyKind::StartAfter);
    assert_eq!(MAX_BYTES, 105_632);
    let system_ref = HEADER_BYTES + 8;
    assert_eq!(&bytes[system_ref..system_ref + 32], &[0xa1; 32]);
    assert_eq!(&bytes[system_ref + 32..system_ref + 64], &[1; 32]);
    assert_eq!(&bytes[system_ref + 64..system_ref + 66], &[1, 6]);
    assert_eq!(&bytes[system_ref + 72..system_ref + 80], &[0; 8]);
    let user_ref = HEADER_BYTES + NODE_BYTES + 8;
    assert_eq!(&bytes[user_ref..user_ref + 32], &[0xb2; 32]);
    assert_eq!(&bytes[user_ref + 32..user_ref + 64], &[2; 32]);
    assert_eq!(&bytes[user_ref + 64..user_ref + 66], &[2, 5]);
    assert_eq!(
        u64::from_le_bytes(bytes[user_ref + 72..user_ref + 80].try_into().unwrap()),
        7
    );
    let first_target = view.node(0).unwrap().target;
    assert_eq!(first_target.assembly_object_id, [0xa1; 32]);
    assert_eq!(first_target.action.source_object_id, [1; 32]);
    assert_eq!(first_target.action.realm, DeploymentRealm::System);
    assert_eq!(first_target.action.name, "loader");
    let user_target = view.node(1).unwrap().target;
    assert_eq!(user_target.assembly_object_id, [0xb2; 32]);
    assert_eq!(user_target.action.source_object_id, [2; 32]);
    assert_eq!(user_target.action.realm, DeploymentRealm::User(7));
    assert_eq!(user_target.action.name, "shell");
    // The declaration name is pinned inside the immutable source reference, not a separate
    // authority or permission in the DAG.
    assert_eq!(
        &bytes[HEADER_BYTES + 8 + 80..HEADER_BYTES + 8 + 86],
        b"loader"
    );

    let decoded_nodes: Vec<_> = (0..view.node_count())
        .map(|index| view.node(index).unwrap())
        .collect();
    let decoded_edges: Vec<_> = (0..view.dependency_count())
        .map(|index| view.dependency(index).unwrap())
        .collect();
    let mut second = vec![0; bytes.len()];
    assert_eq!(
        encode_into(
            view.workspace(),
            &decoded_nodes,
            &decoded_edges,
            &mut second
        ),
        Ok(bytes.len())
    );
    assert_eq!(second, bytes);

    let mut assembly_drift = nodes();
    assembly_drift[0].target.assembly_object_id = [0xa2; 32];
    let mut drifted = vec![0; MAX_BYTES];
    let drifted_len = encode_into(
        WorkspaceKind::System,
        &assembly_drift,
        &dependencies(),
        &mut drifted,
    )
    .unwrap();
    assert_ne!(&drifted[..drifted_len], bytes);
}

#[test]
fn malformed_frames_references_and_cycles_are_rejected() {
    let baseline = encoded();
    let node1 = HEADER_BYTES + NODE_BYTES;
    let node2 = node1 + NODE_BYTES;
    let edge0 = HEADER_BYTES + 3 * NODE_BYTES;
    let edge1 = edge0 + EDGE_BYTES;

    let mut changed = baseline.clone();
    changed[0] = b'X';
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Magic)
    ));
    changed = baseline.clone();
    changed[8] = 1;
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Version)
    ));
    changed = baseline.clone();
    changed[..8].copy_from_slice(b"SOSDAG01");
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Magic)
    ));
    changed = baseline.clone();
    changed[..8].copy_from_slice(b"SOSDAG02");
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Magic)
    ));
    changed = baseline.clone();
    changed[16..18].copy_from_slice(&65u16.to_le_bytes());
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Capacity)
    ));
    changed = baseline.clone();
    changed[18..20].copy_from_slice(&2017u16.to_le_bytes());
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Capacity)
    ));
    changed = baseline.clone();
    changed[21] = 1;
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Reserved)
    ));
    changed = baseline.clone();
    changed[20] = 3;
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Workspace)
    ));
    changed = baseline.clone();
    changed[12] = 0;
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Length)
    ));
    changed = baseline.clone();
    changed.push(0);
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Length)
    ));
    changed = baseline.clone();
    changed[node1..node1 + 4].copy_from_slice(&10u32.to_le_bytes());
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Order)
    ));
    changed = baseline.clone();
    changed[node2 + 4] = 0;
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Node)
    ));
    changed = baseline.clone();
    changed[HEADER_BYTES + 8..HEADER_BYTES + 40].fill(0);
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Node)
    ));
    changed = baseline.clone();
    changed[HEADER_BYTES + 8 + 32..HEADER_BYTES + 8 + 64].fill(0);
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Node)
    ));
    // Invalid reference realm, zero User realm, malformed name and noncanonical reference
    // padding are rejected before the parser constructs a node view.
    changed = baseline.clone();
    changed[HEADER_BYTES + 8 + 64] = 3;
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Node)
    ));
    changed = baseline.clone();
    let user_ref = HEADER_BYTES + NODE_BYTES + 8;
    changed[user_ref + 72..user_ref + 80].fill(0);
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Node)
    ));
    changed = baseline.clone();
    changed[HEADER_BYTES + 8 + 65] = 0;
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Node)
    ));
    changed = baseline.clone();
    changed[HEADER_BYTES + 8 + 80] = b'/';
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Node)
    ));
    changed = baseline.clone();
    changed[HEADER_BYTES + 8 + 66] = 1;
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Node)
    ));
    changed = baseline.clone();
    changed[HEADER_BYTES + 8 + 80 + 6] = 1;
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Node)
    ));
    changed = baseline.clone();
    changed[HEADER_BYTES + 152..HEADER_BYTES + 160].fill(0);
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Node)
    ));
    changed = baseline.clone();
    changed[HEADER_BYTES + 152 + 24..HEADER_BYTES + 152 + 32]
        .copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Node)
    ));
    changed = baseline.clone();
    changed[edge0 + 4..edge0 + 8].copy_from_slice(&11u32.to_le_bytes());
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::MissingNode)
    ));
    changed = baseline.clone();
    let first_edge = changed[edge0..edge0 + 8].to_vec();
    changed[edge1..edge1 + 8].copy_from_slice(&first_edge);
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Order)
    ));
    changed = baseline.clone();
    changed[edge0 + 8] = 3;
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Dependency)
    ));
    changed = baseline.clone();
    changed[edge0 + 9] = 1;
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Reserved)
    ));
    changed = baseline.clone();
    changed[edge0..edge0 + 4].copy_from_slice(&10u32.to_le_bytes());
    changed[edge0 + 4..edge0 + 8].copy_from_slice(&30u32.to_le_bytes());
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Cycle)
    ));
}

#[test]
fn admission_rejects_workspace_budget_revision_provider_and_grants_before_launch() {
    let bytes = encoded();
    let graph = ServiceBlueprint::parse(&bytes).unwrap();
    let mut budget = limits(30);
    budget.io_bytes = 30;
    budget.virtual_pages = 12;
    budget.preserve_pages = 6;
    budget.resident_pages = 3;
    budget.io_queue_entries = 3;
    budget.processes = 3;
    budget.threads = 3;
    budget.handle_entries = 9;
    budget.inbound_invocations = 3;
    assert_eq!(
        graph.check_admission(WorkspaceKind::Normal, budget, |_| Ok(())),
        Err(AdmissionError::Workspace)
    );
    let mut visits = 0;
    assert_eq!(
        graph.check_admission(
            WorkspaceKind::System,
            ResourceLimits {
                cpu_time_ns: 9,
                ..budget
            },
            |_| {
                visits += 1;
                Ok(())
            }
        ),
        Err(AdmissionError::Budget)
    );
    assert_eq!(visits, 0);
    assert_eq!(
        graph.check_admission(
            WorkspaceKind::System,
            ResourceLimits {
                virtual_pages: u64::MAX,
                ..budget
            },
            |_| Ok(())
        ),
        Err(AdmissionError::Budget)
    );
    assert_eq!(
        graph.check_admission(WorkspaceKind::System, budget, |node| {
            if node.id == 20 {
                Err(NodeRejection::Revision)
            } else {
                Ok(())
            }
        }),
        Err(AdmissionError::Node {
            id: 20,
            reason: NodeRejection::Revision
        })
    );
    for reason in [
        NodeRejection::Provider,
        NodeRejection::Unauthorized,
        NodeRejection::ExclusiveResource,
    ] {
        assert_eq!(
            graph.check_admission(WorkspaceKind::System, budget, |node| {
                if node.id == 30 {
                    Err(reason)
                } else {
                    Ok(())
                }
            }),
            Err(AdmissionError::Node { id: 30, reason })
        );
    }
    assert_eq!(
        graph.check_admission(WorkspaceKind::System, budget, |_| Ok(())),
        Ok(())
    );

    // Child ceilings may overlap; this check does not reserve their sum.
    assert_eq!(
        graph.check_admission(WorkspaceKind::System, limits(10), |_| Ok(())),
        Ok(())
    );
}

#[test]
fn encoder_uses_the_parser_as_the_single_acceptance_rule() {
    let mut output = vec![0; MAX_BYTES];
    let mut invalid = nodes();
    invalid[1].id = invalid[0].id;
    assert_eq!(
        encode_into(
            WorkspaceKind::System,
            &invalid,
            &dependencies(),
            &mut output
        ),
        Err(Error::Order)
    );
    assert_eq!(
        encode_into(
            WorkspaceKind::System,
            &nodes(),
            &dependencies(),
            &mut output[..100]
        ),
        Err(Error::Output)
    );
    invalid = nodes();
    invalid[0].target.action.source_object_id = [0; 32];
    assert_eq!(
        encode_into(
            WorkspaceKind::System,
            &invalid,
            &dependencies(),
            &mut output,
        ),
        Err(Error::Node)
    );
    invalid = nodes();
    invalid[0].target.action.realm = DeploymentRealm::User(0);
    assert_eq!(
        encode_into(
            WorkspaceKind::System,
            &invalid,
            &dependencies(),
            &mut output,
        ),
        Err(Error::Node)
    );
    invalid = nodes();
    invalid[0].target.assembly_object_id = [0; 32];
    assert_eq!(
        encode_into(
            WorkspaceKind::System,
            &invalid,
            &dependencies(),
            &mut output,
        ),
        Err(Error::Node)
    );
}
