use packaging::external_views::{Error, ExternalViews, MountTarget, ViewBinding, ViewInput};
use shared::assembly_data_grant::{
    self as dg, DataGrantChoice, Lifetime, ObjectKind, Owner, PrincipalRef,
};

fn owner_user(workspace: u64, user: u64) -> Owner {
    Owner::User { workspace, user }
}

fn owner_workspace(workspace: u64) -> Owner {
    Owner::Workspace { workspace }
}

fn grant(object: u64, kind: ObjectKind, workspace: u64, user: u64) -> DataGrantChoice<'static> {
    DataGrantChoice {
        source_workspace: workspace,
        source_deployment: "provider",
        grant: 3,
        owner: owner_user(workspace, user),
        subject: PrincipalRef::User(user),
        target_workspace: 7,
        target_deployment: "consumer",
        object,
        kind,
        directory_rights: if kind == ObjectKind::Directory {
            dg::directory::LOOKUP
        } else {
            0
        },
        file_rights: if kind == ObjectKind::File {
            dg::file::READ
        } else {
            0
        },
        stream_rights: 0,
        delegation_depth: 0,
        lifetime: Lifetime::Session,
        max_lease_ticks: 99,
    }
}

fn object_binding(path: &str, object: u64) -> ViewBinding<'_> {
    ViewBinding {
        path,
        target: MountTarget::Object {
            grant: grant(object, ObjectKind::File, 8, 11),
            charge: owner_workspace(8),
        },
    }
}

fn view<'a>(
    source_workspace: u64,
    source_deployment: &'a str,
    object: u64,
    owner: Owner,
    charge: Owner,
    bindings: &'a [ViewBinding<'a>],
) -> ViewInput<'a> {
    ViewInput {
        source_workspace,
        source_deployment,
        object,
        owner,
        charge,
        bindings,
    }
}

fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_owner(out: &mut Vec<u8>, owner: Owner) {
    match owner {
        Owner::User { workspace, user } => {
            out.push(1);
            put_u64(out, workspace);
            put_u64(out, user);
        }
        Owner::Workspace { workspace } => {
            out.push(2);
            put_u64(out, workspace);
            put_u64(out, 0);
        }
    }
}

fn manual_golden_grant() -> [u8; dg::BYTES] {
    let mut bytes = [0u8; dg::BYTES];
    for (offset, value) in [
        (0, 8),
        (8, 3),
        (16, 8),
        (24, 11),
        (32, 11),
        (40, 7),
        (48, 77),
        (56, 99),
    ] {
        bytes[offset..offset + 8].copy_from_slice(&(value as u64).to_le_bytes());
    }
    bytes[64..66].copy_from_slice(&8u16.to_le_bytes());
    bytes[66..68].copy_from_slice(&8u16.to_le_bytes());
    bytes[68] = 1;
    bytes[69] = 1;
    bytes[70] = 1;
    bytes[71] = 1;
    bytes[72..74].copy_from_slice(&0u16.to_le_bytes());
    bytes[74..76].copy_from_slice(&dg::file::READ.to_le_bytes());
    bytes[76] = 0;
    bytes[77] = 0;
    bytes[80..88].copy_from_slice(b"provider");
    bytes[144..152].copy_from_slice(b"consumer");
    bytes
}

fn revision(body: &[u8]) -> [u8; 32] {
    let mut preimage = Vec::new();
    preimage.extend_from_slice(b"ScriptOS External Grant View v1\0");
    put_u64(&mut preimage, body.len() as u64);
    preimage.extend_from_slice(body);
    *blake3::hash(&preimage).as_bytes()
}

fn assert_error<T>(result: Result<T, Error>, expected: Error) {
    match result {
        Err(actual) => assert_eq!(actual, expected),
        Ok(_) => panic!("expected {expected:?}"),
    }
}

fn empty_view() -> ViewInput<'static> {
    view(
        8,
        "provider",
        41,
        owner_user(8, 11),
        owner_workspace(8),
        &[],
    )
}

fn child_target(
    view: u16,
    workspace: u64,
    user: u64,
    charge: Owner,
    revision: [u8; 32],
) -> MountTarget<'static> {
    MountTarget::View {
        grant: grant(41, ObjectKind::Directory, workspace, user),
        charge,
        view,
        revision,
    }
}

#[test]
fn empty_view_and_object_projection_match_independent_golden() {
    let empty = empty_view();
    let checked = ExternalViews::check(&[empty]).unwrap();
    let mut body = Vec::new();
    put_u64(&mut body, 8);
    put_u16(&mut body, 8);
    body.extend_from_slice(b"provider");
    put_u64(&mut body, 41);
    put_owner(&mut body, owner_user(8, 11));
    put_owner(&mut body, owner_workspace(8));
    put_u16(&mut body, 0);
    assert_eq!(checked.revision(0).unwrap(), revision(&body));

    let target = MountTarget::Object {
        grant: grant(77, ObjectKind::File, 8, 11),
        charge: owner_workspace(8),
    };
    let projection = checked.target_projection(&target).unwrap();
    let mut expected = Vec::new();
    expected.push(1);
    expected.extend_from_slice(&manual_golden_grant());
    put_owner(&mut expected, owner_workspace(8));
    assert_eq!(projection, expected);
}

#[test]
fn target_projection_rechecks_child_identity_and_revision() {
    let child = empty_view();
    let checked = ExternalViews::check(&[child]).unwrap();
    let digest = checked.revision(0).unwrap();
    let valid = child_target(0, 8, 11, owner_workspace(8), digest);
    assert!(checked.target_projection(&valid).is_ok());

    let wrong_source = child_target(0, 9, 11, owner_workspace(8), digest);
    assert_eq!(checked.target_projection(&wrong_source), Err(Error::Source));

    let wrong_owner = child_target(0, 8, 12, owner_workspace(8), digest);
    assert_eq!(checked.target_projection(&wrong_owner), Err(Error::Source));

    let wrong_charge = child_target(0, 8, 11, owner_workspace(9), digest);
    assert_eq!(checked.target_projection(&wrong_charge), Err(Error::Source));

    let wrong_digest = child_target(0, 8, 11, owner_workspace(8), [0; 32]);
    assert_eq!(
        checked.target_projection(&wrong_digest),
        Err(Error::Revision)
    );

    let missing = child_target(1, 8, 11, owner_workspace(8), digest);
    assert_eq!(checked.target_projection(&missing), Err(Error::Reference));
}

#[test]
fn changed_child_with_old_expected_revision_is_rejected() {
    let original = empty_view();
    let original_revision = ExternalViews::check(&[original])
        .unwrap()
        .revision(0)
        .unwrap();
    let changed_bindings = [object_binding("/changed", 99)];
    let changed = view(
        8,
        "provider",
        41,
        owner_user(8, 11),
        owner_workspace(8),
        &changed_bindings,
    );
    let changed_views = ExternalViews::check(&[changed]).unwrap();
    assert_ne!(changed_views.revision(0).unwrap(), original_revision);
    let stale = MountTarget::View {
        grant: grant(41, ObjectKind::Directory, 8, 11),
        charge: owner_workspace(8),
        view: 0,
        revision: original_revision,
    };
    assert_eq!(
        changed_views.target_projection(&stale),
        Err(Error::Revision)
    );
}

#[test]
fn revision_changes_when_object_content_changes() {
    let a = [ViewBinding {
        path: "/file",
        target: MountTarget::Object {
            grant: grant(1, ObjectKind::File, 8, 11),
            charge: owner_workspace(8),
        },
    }];
    let b = [ViewBinding {
        path: "/file",
        target: MountTarget::Object {
            grant: grant(2, ObjectKind::File, 8, 11),
            charge: owner_workspace(8),
        },
    }];
    let va = ExternalViews::check(&[view(
        8,
        "provider",
        41,
        owner_user(8, 11),
        owner_workspace(8),
        &a,
    )])
    .unwrap();
    let vb = ExternalViews::check(&[view(
        8,
        "provider",
        41,
        owner_user(8, 11),
        owner_workspace(8),
        &b,
    )])
    .unwrap();
    assert_ne!(va.revision(0).unwrap(), vb.revision(0).unwrap());
}

#[test]
fn child_revision_is_exact_and_reindexing_preserves_source_graph_identity() {
    let leaf_bindings = [object_binding("/leaf", 9)];
    let leaf = view(
        8,
        "provider",
        42,
        owner_user(8, 11),
        owner_workspace(8),
        &leaf_bindings,
    );
    let child_revision = ExternalViews::check(&[leaf]).unwrap().revision(0).unwrap();
    let root_bindings = [ViewBinding {
        path: "/child",
        target: MountTarget::View {
            grant: grant(42, ObjectKind::Directory, 8, 11),
            charge: owner_workspace(8),
            view: 1,
            revision: child_revision,
        },
    }];
    let root = view(
        8,
        "provider",
        41,
        owner_user(8, 11),
        owner_workspace(8),
        &root_bindings,
    );
    let ordered = ExternalViews::check(&[root, leaf]).unwrap();

    let root_bindings_reindexed = [ViewBinding {
        path: "/child",
        target: MountTarget::View {
            grant: grant(42, ObjectKind::Directory, 8, 11),
            charge: owner_workspace(8),
            view: 0,
            revision: child_revision,
        },
    }];
    let root_reindexed = view(
        8,
        "provider",
        41,
        owner_user(8, 11),
        owner_workspace(8),
        &root_bindings_reindexed,
    );
    let reordered = ExternalViews::check(&[leaf, root_reindexed]).unwrap();
    assert_eq!(ordered.revision(0).unwrap(), reordered.revision(1).unwrap());
    assert_eq!(ordered.revision(1).unwrap(), reordered.revision(0).unwrap());
}

#[test]
fn dag_sharing_is_allowed_but_missing_self_and_cycle_are_rejected() {
    let leaf_bindings = [object_binding("/leaf", 9)];
    let leaf = view(
        8,
        "provider",
        42,
        owner_user(8, 11),
        owner_workspace(8),
        &leaf_bindings,
    );
    let leaf_revision = ExternalViews::check(&[leaf]).unwrap().revision(0).unwrap();
    let shared = |path: &'static str| ViewBinding {
        path,
        target: MountTarget::View {
            grant: grant(42, ObjectKind::Directory, 8, 11),
            charge: owner_workspace(8),
            view: 0,
            revision: leaf_revision,
        },
    };
    let parents = [shared("/one"), shared("/two")];
    assert!(ExternalViews::check(&[
        leaf,
        view(
            8,
            "provider",
            43,
            owner_user(8, 11),
            owner_workspace(8),
            &parents
        ),
        view(
            8,
            "provider",
            44,
            owner_user(8, 11),
            owner_workspace(8),
            &parents
        ),
    ])
    .is_ok());

    let self_binding = [ViewBinding {
        path: "/self",
        target: MountTarget::View {
            grant: grant(41, ObjectKind::Directory, 8, 11),
            charge: owner_workspace(8),
            view: 0,
            revision: [0; 32],
        },
    }];
    assert!(ExternalViews::check(&[view(
        8,
        "provider",
        41,
        owner_user(8, 11),
        owner_workspace(8),
        &self_binding,
    )])
    .is_err());

    let missing_binding = [ViewBinding {
        path: "/missing",
        target: MountTarget::View {
            grant: grant(42, ObjectKind::Directory, 8, 11),
            charge: owner_workspace(8),
            view: 9,
            revision: [0; 32],
        },
    }];
    assert!(ExternalViews::check(&[view(
        8,
        "provider",
        41,
        owner_user(8, 11),
        owner_workspace(8),
        &missing_binding,
    )])
    .is_err());
}

#[test]
fn source_owner_charge_mismatch_and_wrong_revision_are_rejected() {
    let child_bindings = [object_binding("/leaf", 9)];
    let child = view(
        8,
        "provider",
        42,
        owner_user(8, 11),
        owner_workspace(8),
        &child_bindings,
    );
    let child_revision = ExternalViews::check(&[child]).unwrap().revision(0).unwrap();
    let cases = [
        ViewInput {
            source_workspace: 9,
            source_deployment: "provider",
            object: 42,
            owner: owner_user(8, 11),
            charge: owner_workspace(8),
            bindings: &child_bindings,
        },
        ViewInput {
            source_workspace: 8,
            source_deployment: "other",
            object: 42,
            owner: owner_user(8, 11),
            charge: owner_workspace(8),
            bindings: &child_bindings,
        },
        ViewInput {
            source_workspace: 8,
            source_deployment: "provider",
            object: 42,
            owner: owner_user(8, 12),
            charge: owner_workspace(8),
            bindings: &child_bindings,
        },
        ViewInput {
            source_workspace: 8,
            source_deployment: "provider",
            object: 42,
            owner: owner_user(8, 11),
            charge: owner_workspace(9),
            bindings: &child_bindings,
        },
    ];
    for child_bad in cases {
        let binding = [ViewBinding {
            path: "/child",
            target: MountTarget::View {
                grant: grant(42, ObjectKind::Directory, 8, 11),
                charge: owner_workspace(8),
                view: 1,
                revision: child_revision,
            },
        }];
        assert!(ExternalViews::check(&[
            view(
                8,
                "provider",
                41,
                owner_user(8, 11),
                owner_workspace(8),
                &binding
            ),
            child_bad,
        ])
        .is_err());
    }

    let wrong_revision = [ViewBinding {
        path: "/child",
        target: MountTarget::View {
            grant: grant(42, ObjectKind::Directory, 8, 11),
            charge: owner_workspace(8),
            view: 1,
            revision: [0; 32],
        },
    }];
    assert!(ExternalViews::check(&[
        view(
            8,
            "provider",
            41,
            owner_user(8, 11),
            owner_workspace(8),
            &wrong_revision
        ),
        child,
    ])
    .is_err());
}

#[test]
fn two_node_cycle_is_rejected_as_cycle() {
    let a_bindings = [ViewBinding {
        path: "/b",
        target: MountTarget::View {
            grant: grant(42, ObjectKind::Directory, 8, 11),
            charge: owner_workspace(8),
            view: 1,
            revision: [0; 32],
        },
    }];
    let b_bindings = [ViewBinding {
        path: "/a",
        target: MountTarget::View {
            grant: grant(41, ObjectKind::Directory, 8, 11),
            charge: owner_workspace(8),
            view: 0,
            revision: [0; 32],
        },
    }];
    assert_error(
        ExternalViews::check(&[
            view(
                8,
                "provider",
                41,
                owner_user(8, 11),
                owner_workspace(8),
                &a_bindings,
            ),
            view(
                8,
                "provider",
                42,
                owner_user(8, 11),
                owner_workspace(8),
                &b_bindings,
            ),
        ]),
        Error::Cycle,
    );
}

#[test]
fn all_pair_prefix_shadow_and_path_boundaries_are_checked() {
    let shadowed = [
        object_binding("/a", 1),
        object_binding("/a-", 2),
        object_binding("/a/b", 3),
    ];
    assert_error(
        ExternalViews::check(&[view(
            8,
            "provider",
            41,
            owner_user(8, 11),
            owner_workspace(8),
            &shadowed,
        )]),
        Error::Overlap,
    );

    let long_segment = format!("/{}", "x".repeat(65));
    let too_many_segments = format!("/{}", (0..33).map(|_| "x").collect::<Vec<_>>().join("/"));
    let invalid = [
        long_segment,
        too_many_segments,
        "relative".to_owned(),
        "/".to_owned(),
        "/a/..".to_owned(),
        "/a//b".to_owned(),
        "/a\\b".to_owned(),
        "/a\u{7f}".to_owned(),
    ];
    for path in invalid {
        let bindings = [object_binding(&path, 1)];
        assert!(ExternalViews::check(&[view(
            8,
            "provider",
            41,
            owner_user(8, 11),
            owner_workspace(8),
            &bindings,
        )])
        .is_err());
    }

    let exact_bytes = format!(
        "{}{}",
        "/".to_owned() + &vec!["x".repeat(64); 15].join("/") + "/",
        "x".repeat(48)
    );
    assert_eq!(exact_bytes.len(), 1024);
    let exact_segments = format!("/{}", vec!["x"; 32].join("/"));
    for valid in [exact_bytes.as_str(), exact_segments.as_str()] {
        let bindings = [object_binding(valid, 1)];
        assert!(ExternalViews::check(&[ViewInput {
            bindings: &bindings,
            ..empty_view()
        }])
        .is_ok());
    }
    let over_bytes = exact_bytes + "x";
    let bindings = [object_binding(&over_bytes, 1)];
    assert_error(
        ExternalViews::check(&[ViewInput {
            bindings: &bindings,
            ..empty_view()
        }]),
        Error::Name,
    );
}

#[test]
fn capacity_is_bounded_and_empty_view_is_valid() {
    assert!(ExternalViews::check(&[empty_view()]).is_ok());

    let mut views = Vec::new();
    for object in 0..65 {
        views.push(ViewInput {
            source_workspace: 8,
            source_deployment: "provider",
            object: object + 1,
            owner: owner_user(8, 11),
            charge: owner_workspace(8),
            bindings: &[],
        });
    }
    assert!(ExternalViews::check(&views[..64]).is_ok());
    assert_error(ExternalViews::check(&views), Error::Capacity);

    let duplicate = [empty_view(), empty_view()];
    assert_error(ExternalViews::check(&duplicate), Error::Source);

    let names: Vec<_> = (0..257).map(|index| format!("/x{index:03}")).collect();
    let bindings: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(index, path)| object_binding(path, index as u64 + 1))
        .collect();
    assert!(ExternalViews::check(&[ViewInput {
        bindings: &bindings[..256],
        ..empty_view()
    }])
    .is_ok());
    assert_error(
        ExternalViews::check(&[ViewInput {
            bindings: &bindings,
            ..empty_view()
        }]),
        Error::Capacity,
    );
    // The edge limit applies across the entire supplied closure, not per view.
    assert_error(
        ExternalViews::check(&[
            ViewInput {
                bindings: &bindings[..128],
                ..empty_view()
            },
            ViewInput {
                object: 42,
                bindings: &bindings[128..],
                ..empty_view()
            },
        ]),
        Error::Capacity,
    );
}
