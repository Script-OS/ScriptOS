use shared::resource_policy::ResourceLimits;
use shared::service_blueprint::{
    encode_into, AdmissionError, Dependency, DependencyKind, Error, Node, NodeRejection,
    ServiceBlueprint, WorkspaceKind, EDGE_BYTES, HEADER_BYTES, MAX_BYTES, NODE_BYTES,
};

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

fn nodes() -> [Node; 3] {
    [
        Node {
            id: 10,
            action_entry: 0,
            package_revision: [1; 32],
            required_target: false,
            limits: limits(10),
        },
        Node {
            id: 20,
            action_entry: 1,
            package_revision: [2; 32],
            required_target: false,
            limits: limits(10),
        },
        Node {
            id: 30,
            action_entry: 2,
            package_revision: [3; 32],
            required_target: true,
            limits: limits(10),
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
    assert_eq!(&bytes[..8], b"SOSDAG01");
    assert_eq!(&bytes[8..12], &[1, 0, 32, 0]);
    assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 476);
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
    changed[8] = 2;
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Version)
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
    changed[node2 + 40] = 0;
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
    changed[HEADER_BYTES + 48..HEADER_BYTES + 56].fill(0);
    assert!(matches!(
        ServiceBlueprint::parse(&changed),
        Err(Error::Node)
    ));
    changed = baseline.clone();
    changed[HEADER_BYTES + 72..HEADER_BYTES + 80].copy_from_slice(&u64::MAX.to_le_bytes());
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
}
