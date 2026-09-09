use shared::dependency_forest::{DependencyForest, MAX_BYTES, MAX_NODES, MAX_ROOTS};

// Independent wire fixture: two aliases for root 0, Content and Service share
// node 1, and node 1 has a Service back-edge to root 0. Hash bytes are structural
// data here, not evidence of package self/profile or provenance validation.
fn golden() -> Vec<u8> {
    [
        &[2, 0, 0, 0, 0, 0, 2, 0][..],
        &[0x11; 32],
        &[1, 0, 1, 0],
        &[7, 0, 0, 0, 1, 0, 1, 0, 0, 0, 255, 255],
        &[
            1, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0,
        ],
        &[0x22; 32],
        &[0, 0, 1, 0],
        &[
            3, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 2, 0, 0, 0,
        ],
    ]
    .concat()
}

#[test]
fn reads_independent_golden_with_alias_roots_sharing_resource_and_cycle() {
    let bytes = golden();
    assert_eq!(bytes.len(), 140);
    let forest = DependencyForest::parse(&bytes).unwrap();
    assert_eq!(forest.as_bytes(), bytes);
    assert_eq!(forest.root_count(), 2);
    assert_eq!(forest.root(0), Some(0));
    assert_eq!(forest.root(1), Some(0));
    assert_eq!(forest.root(2), None);
    assert_eq!(forest.node_count(), 2);
    assert!(forest.node(2).is_none());
    let root = forest.node(0).unwrap();
    assert_eq!(root.revision(), [0x11; 32]);
    assert_eq!(root.content_count(), 1);
    assert_eq!(root.service_count(), 1);
    let content = root.content(0).unwrap();
    assert_eq!(content.slot, 7);
    let provider = content.provider.unwrap();
    assert_eq!(
        (provider.node, provider.export, provider.executable),
        (1, 0, None)
    );
    let service = root.service(0).unwrap();
    assert_eq!(service.interface_id, [1, 2]);
    assert_eq!(
        (
            service.provider,
            service.provided_interface,
            service.executable
        ),
        (1, 0, 0)
    );
    assert!(root.content(1).is_none());
    assert!(root.service(1).is_none());
    assert_eq!(forest.node(1).unwrap().service(0).unwrap().provider, 0);

    let mut absence = bytes;
    absence[48..56].fill(0);
    let parsed = DependencyForest::parse(&absence).unwrap();
    assert!(parsed
        .node(0)
        .unwrap()
        .content(0)
        .unwrap()
        .provider
        .is_none());
    assert_eq!(parsed.node_count(), 2); // Service still reaches node 1.
}

#[test]
fn rejects_all_truncations_trailing_bytes_and_malformed_references() {
    let bytes = golden();
    for length in 0..bytes.len() {
        assert!(
            DependencyForest::parse(&bytes[..length]).is_err(),
            "length={length}"
        );
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(DependencyForest::parse(&trailing).is_err());
    for (offset, value) in [
        (0, 65),
        (6, 65),
        (40, 65),
        (42, 65), // Capacities.
        (2, 2),
        (50, 2),
        (72, 2),
        (132, 2), // Out-of-range references.
        (44, 0),
        (48, 2),
        (49, 1),
        (78, 1),
        (138, 1),
        (52, 64),
        (54, 64),
        (74, 64),
        (76, 64),
        (134, 64),
        (136, 64),
    ] {
        let mut malformed = bytes.clone();
        malformed[offset] = value;
        assert!(
            DependencyForest::parse(&malformed).is_err(),
            "offset={offset}"
        );
    }
    let mut dirty_absence = bytes.clone();
    dirty_absence[48] = 0;
    assert!(DependencyForest::parse(&dirty_absence).is_err());
    let mut zero_interface = bytes;
    zero_interface[56..72].fill(0);
    assert!(DependencyForest::parse(&zero_interface).is_err());
}

#[test]
fn rejects_hidden_nodes_and_noncanonical_bfs_but_never_interns_hashes() {
    let bytes = golden();
    let mut root_order = bytes.clone();
    root_order[2] = 1;
    assert!(DependencyForest::parse(&root_order).is_err());
    let mut hidden = vec![0, 0, 2, 0];
    hidden.extend_from_slice(&bytes[8..]);
    assert!(DependencyForest::parse(&hidden).is_err());
    hidden[46] = 0;
    hidden[68] = 0;
    hidden[128] = 1;
    // Neither self-referencing island was reached by a root. Visiting hidden
    // nodes first and checking only the final discovery count would accept this.
    assert!(DependencyForest::parse(&hidden).is_err());
    let mut island = bytes.clone();
    island[50] = 0;
    island[72] = 0;
    island[132] = 1;
    assert!(DependencyForest::parse(&island).is_err());

    let mut skipped = bytes.clone();
    skipped[6] = 3;
    skipped[50] = 2; // Content discovers 2 before Service discovers 1.
    skipped.extend_from_slice(&[0x33; 32]);
    skipped.extend_from_slice(&[0; 4]);
    assert!(DependencyForest::parse(&skipped).is_err());
    skipped[50] = 1;
    skipped[72] = 2; // Content then Service now discover 1 then 2.
    assert_eq!(DependencyForest::parse(&skipped).unwrap().node_count(), 3);

    let mut equal_hashes = bytes;
    equal_hashes[80..112].fill(0x11);
    let parsed = DependencyForest::parse(&equal_hashes).unwrap();
    assert_eq!(parsed.node_count(), 2);
    assert_eq!(
        parsed.node(0).unwrap().revision(),
        parsed.node(1).unwrap().revision()
    );
    assert_eq!(
        parsed
            .node(0)
            .unwrap()
            .content(0)
            .unwrap()
            .provider
            .unwrap()
            .node,
        1
    );
}

#[test]
fn validates_numeric_edge_order_and_maximum_component_without_heap_in_parser() {
    // Seed every node before traversing: reverse root order is not a canonical
    // renumbering, but duplicate references to an already seeded root are valid.
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&(MAX_ROOTS as u16).to_le_bytes());
    for root in 0..MAX_ROOTS {
        bytes.extend_from_slice(&(root as u16).to_le_bytes());
    }
    bytes.extend_from_slice(&(MAX_NODES as u16).to_le_bytes());
    for _ in 0..MAX_NODES {
        bytes.extend_from_slice(&[0; 32]);
        bytes.extend_from_slice(&[64, 0, 64, 0]);
        for slot in 1..=64u32 {
            bytes.extend_from_slice(&slot.to_le_bytes());
            bytes.extend_from_slice(&[0; 8]);
        }
        for interface in 1..=64u64 {
            bytes.extend_from_slice(&interface.to_le_bytes());
            bytes.extend_from_slice(&[0; 16]);
        }
    }
    assert_eq!(bytes.len(), MAX_BYTES);
    let parsed = DependencyForest::parse(&bytes).unwrap();
    assert_eq!(parsed.node_count(), MAX_NODES);
    assert_eq!(parsed.root_count(), MAX_ROOTS);
    let node_start = 2 + MAX_ROOTS * 2 + 2;
    let mut duplicate_slot = bytes.clone();
    duplicate_slot[node_start + 36 + 12..node_start + 36 + 16].copy_from_slice(&1u32.to_le_bytes());
    assert!(DependencyForest::parse(&duplicate_slot).is_err());
    let service_start = node_start + 36 + 64 * 12;
    let mut numeric_order = bytes.clone();
    // LE byte order differs from numeric order: 255, 256, 257... is valid.
    for i in 0..64 {
        numeric_order[service_start + i * 24..service_start + i * 24 + 8]
            .copy_from_slice(&(255 + i as u64).to_le_bytes());
    }
    assert!(DependencyForest::parse(&numeric_order).is_ok());
    numeric_order[service_start + 24..service_start + 32].copy_from_slice(&254u64.to_le_bytes());
    assert!(DependencyForest::parse(&numeric_order).is_err());
    bytes.push(0);
    assert!(DependencyForest::parse(&bytes).is_err());
    assert!(DependencyForest::parse(&[0, 0, 0, 0]).is_ok());
}
