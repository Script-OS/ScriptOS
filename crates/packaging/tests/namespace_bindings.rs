//! Namespace composition over the actual signed ordinary Native package corpus.
use packaging::dependency_bindings::{
    ContentBinding, ContentProvider, DependencyBindings, PackageInput,
};
use packaging::external_views::{ExternalViews, MountTarget, ViewBinding, ViewInput};
use packaging::initial_capability_bindings::{Deployment, DeploymentRealm};
use packaging::namespace_bindings::*;
use packaging::state_bindings::{self as state, StateBindings};
use shared::assembly_data_grant::{
    self as dg, DataGrantChoice, Lifetime, ObjectKind, Owner, PrincipalRef,
};
use shared::build_provenance::{provenance_signing_key_id, TrustedProvenanceKey};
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
const PACKAGES: [PackageInput<'static>; 3] = [
    PackageInput {
        manifest: content!("consumer.manifest"),
        objects: &[
            content!("answer.contract"),
            content!("consumer.elf"),
            content!("consumer.entry-contract"),
        ],
        provenance: evidence!("consumer.provenance"),
    },
    PackageInput {
        manifest: content!("provider1.manifest"),
        objects: &[content!("answer.contract"), content!("provider1.elf")],
        provenance: evidence!("provider1.provenance"),
    },
    PackageInput {
        manifest: content!("provider2.manifest"),
        objects: &[content!("answer.contract"), content!("provider2.elf")],
        provenance: evidence!("provider2.provenance"),
    },
];
fn sources(
    order: &[usize],
    provider: usize,
    workspace: u64,
    user: Option<u64>,
) -> (DependencyBindings<'static>, StateBindings) {
    let inputs: Vec<_> = order
        .iter()
        .map(|&i| PackageInput {
            manifest: PACKAGES[i].manifest,
            objects: PACKAGES[i].objects,
            provenance: PACKAGES[i].provenance,
        })
        .collect();
    let state_inputs: Vec<_> = inputs
        .iter()
        .map(|p| state::PackageInput {
            manifest: p.manifest,
            objects: p.objects,
            workspace,
            user,
        })
        .collect();
    let public = evidence!("builder.pub").try_into().unwrap();
    let key = TrustedProvenanceKey::new(provenance_signing_key_id(public), public).unwrap();
    let consumer = order.iter().position(|&n| n == 0).unwrap() as u16;
    let provider = order.iter().position(|&n| n == provider).unwrap() as u16;
    let deps = DependencyBindings::check(
        &inputs,
        &[ContentBinding {
            consumer,
            slot: 9,
            provider: Some(ContentProvider {
                node: provider,
                export: 0,
                executable: Some(0),
            }),
        }],
        &[],
        1,
        &[key],
    )
    .unwrap();
    (deps, StateBindings::check(&state_inputs, &[]).unwrap())
}
fn input() -> NamespaceInput<'static> {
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
const OWNER: Owner = Owner::User {
    workspace: 1,
    user: 7,
};
fn grant() -> DataGrantChoice<'static> {
    DataGrantChoice {
        source_workspace: 2,
        source_deployment: "vfs",
        grant: 99,
        owner: OWNER,
        subject: PrincipalRef::User(7),
        target_workspace: 1,
        target_deployment: "app",
        object: 88,
        kind: ObjectKind::Directory,
        directory_rights: dg::directory::LOOKUP,
        file_rights: dg::file::READ,
        stream_rights: 0,
        delegation_depth: 0,
        lifetime: Lifetime::Session,
        max_lease_ticks: 100,
    }
}
fn object() -> MountTarget<'static> {
    MountTarget::Object {
        grant: grant(),
        charge: OWNER,
    }
}
fn append_text(out: &mut Vec<u8>, value: &str) {
    out.extend_from_slice(&(value.len() as u16).to_le_bytes());
    out.extend_from_slice(value.as_bytes());
}

#[test]
fn seven_roots_use_the_same_checked_content_and_state_with_independent_bytes() {
    assert_eq!(
        ROOTS,
        ["/app", "/bin", "/data", "/deps", "/mnt", "/safe", "/tmp"]
    );
    let (deps, states) = sources(&[0, 1, 2], 1, 1, Some(7));
    let views = ExternalViews::check(&[]).unwrap();
    let checked = NamespaceBindings::check(&deps, &states, &views, input()).unwrap();
    let mut expected = Vec::new();
    expected.extend_from_slice(&1u16.to_le_bytes());
    expected.push(1);
    expected.extend_from_slice(&1u64.to_le_bytes());
    expected.push(1);
    expected.extend_from_slice(&7u64.to_le_bytes());
    append_text(&mut expected, "assembler");
    expected.push(2);
    expected.extend_from_slice(&0u16.to_le_bytes());
    expected.extend_from_slice(&4096u64.to_le_bytes());
    expected.extend_from_slice(&8u32.to_le_bytes());
    expected.extend_from_slice(&0u16.to_le_bytes()); // No owner display aliases.
    expected.extend_from_slice(&2u16.to_le_bytes());
    let consumer = PackageManifest::parse(PACKAGES[0].manifest).unwrap();
    let provider = PackageManifest::parse(PACKAGES[1].manifest).unwrap();
    for (path, manifest, export) in [
        ("/app".into(), &consumer, false),
        (
            format!("/deps/{}", consumer.alias(0).unwrap().name),
            &provider,
            true,
        ),
    ] {
        append_text(&mut expected, &path);
        expected.extend_from_slice(&manifest.revision_digest());
        let members: Vec<_> = (0..manifest.counts()[0])
            .filter(|&i| {
                !export || manifest.export(0).unwrap().objects[i / 64] & (1u64 << (i % 64)) != 0
            })
            .collect();
        expected.extend_from_slice(&(members.len() as u16).to_le_bytes());
        for i in members {
            let o = manifest.object(i).unwrap();
            expected.extend_from_slice(&(i as u16).to_le_bytes());
            expected.push(o.kind as u8);
            append_text(&mut expected, o.path);
            expected.extend_from_slice(&o.byte_length.to_le_bytes());
            expected.extend_from_slice(&o.hash);
        }
    }
    expected.extend_from_slice(&2u32.to_le_bytes());
    expected.extend_from_slice(&0u16.to_le_bytes()); // Empty state projection.
    expected.extend_from_slice(&[0; 4]); // Empty data and mnt; no implicit grants.
    assert_eq!(checked.namespace_projection(), expected);
    let parsed = NamespaceProjection::parse(&expected, &views).unwrap();
    let restored = parsed
        .check(&deps, &states, &views, 0, deployment())
        .unwrap();
    assert_eq!(restored.namespace_projection(), expected);
    assert_eq!(restored.related_projection(), checked.related_projection());
    let (_, wrong) = sources(&[0, 1, 2], 1, 2, Some(7));
    assert!(matches!(
        NamespaceBindings::check(&deps, &wrong, &views, input()),
        Err(Error::State(_))
    ));
    let (_, wrong) = sources(&[1, 0, 2], 1, 1, Some(7));
    assert!(matches!(
        NamespaceBindings::check(&deps, &wrong, &views, input()),
        Err(Error::State(_))
    ));
}

fn deployment() -> Deployment<'static> {
    Deployment {
        workspace: 1,
        realm: DeploymentRealm::User(7),
        key: "app",
    }
}

#[test]
fn namespace_projection_rebuilds_content_and_checks_outer_domain() {
    let (deps, states) = sources(&[0, 1, 2], 1, 1, Some(7));
    let views = ExternalViews::check(&[]).unwrap();
    let checked = NamespaceBindings::check(&deps, &states, &views, input()).unwrap();
    let bytes = checked.namespace_projection();
    for length in 0..bytes.len() {
        assert!(
            NamespaceProjection::parse(&bytes[..length], &views).is_err(),
            "length={length}"
        );
    }
    // This fixture's header is 48 bytes; the complete content table is followed
    // by a 4-byte state length, 2-byte empty state and two empty binding counts.
    for offset in 48..bytes.len() - 10 {
        let mut forged = bytes.clone();
        forged[offset] ^= 0x80;
        let result = NamespaceProjection::parse(&forged, &views);
        if let Ok(parsed) = result {
            assert!(
                parsed
                    .check(&deps, &states, &views, 0, deployment())
                    .is_err(),
                "offset={offset}"
            );
        }
    }
    let parsed = NamespaceProjection::parse(&bytes, &views).unwrap();
    for wrong in [
        Deployment {
            workspace: 2,
            ..deployment()
        },
        Deployment {
            realm: DeploymentRealm::User(8),
            ..deployment()
        },
    ] {
        assert!(matches!(
            parsed.check(&deps, &states, &views, 0, wrong),
            Err(Error::Domain)
        ));
    }
    assert!(parsed
        .check(&deps, &states, &views, 1, deployment())
        .is_err());
    let (other, other_states) = sources(&[0, 1, 2], 2, 1, Some(7));
    assert!(matches!(
        parsed.check(&other, &other_states, &views, 0, deployment()),
        Err(Error::Projection)
    ));
    let (reordered, reordered_states) = sources(&[2, 1, 0], 1, 1, Some(7));
    let restored = parsed
        .check(&reordered, &reordered_states, &views, 2, deployment())
        .unwrap();
    assert_eq!(restored.namespace_projection(), bytes);
    assert!(NamespaceProjection::parse(&checked.related_projection(), &views).is_err());

    for (offset, value) in [
        (0, 2),
        (2, 0),
        (11, 2),
        (31, 3),
        (32, 65),
        (46, 65),
        (48, 66),
        (89, 2),
    ] {
        let mut changed = bytes.clone();
        changed[offset] = value;
        assert!(
            NamespaceProjection::parse(&changed, &views).is_err(),
            "offset={offset}"
        );
    }
    let mut long_state = bytes.clone();
    let at = bytes.len() - 10;
    long_state[at..at + 4].copy_from_slice(&195u32.to_le_bytes());
    assert!(NamespaceProjection::parse(&long_state, &views).is_err());
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(NamespaceProjection::parse(&trailing, &views).is_err());
    assert!(NamespaceProjection::parse(&vec![0; MAX_PROJECTION_BYTES + 1], &views).is_err());
}

#[test]
fn namespace_projection_rebinds_external_views_by_exact_source_and_revision() {
    let (deps, states) = sources(&[0, 1, 2], 1, 1, Some(7));
    let leaf = ViewInput {
        source_workspace: 2,
        source_deployment: "vfs",
        object: 89,
        owner: OWNER,
        charge: OWNER,
        bindings: &[],
    };
    let leaf_views = ExternalViews::check(&[leaf]).unwrap();
    let nested = [ViewBinding {
        path: "/child",
        target: MountTarget::View {
            grant: DataGrantChoice {
                object: 89,
                ..grant()
            },
            charge: OWNER,
            view: 1,
            revision: leaf_views.revision(0).unwrap(),
        },
    }];
    let root = ViewInput {
        object: 88,
        bindings: &nested,
        ..leaf
    };
    let unrelated = ViewInput { object: 90, ..leaf };
    let views = ExternalViews::check(&[root, leaf, unrelated]).unwrap();
    let aliases = [OwnerAlias {
        owner: OWNER,
        alias: "alice",
    }];
    let data = [DataBinding {
        owner: OWNER,
        path: "document",
        target: MountTarget::Object {
            grant: DataGrantChoice {
                kind: ObjectKind::File,
                directory_rights: 0,
                ..grant()
            },
            charge: OWNER,
        },
    }];
    let mounts = [MountBinding {
        name: "shared",
        target: MountTarget::View {
            grant: grant(),
            charge: OWNER,
            view: 0,
            revision: views.revision(0).unwrap(),
        },
    }];
    let original = NamespaceBindings::check(
        &deps,
        &states,
        &views,
        NamespaceInput {
            actions: ActionView {
                visibility: ActionVisibility::Named(&["edit", "run"]),
                ..input().actions
            },
            aliases: &aliases,
            data: &data,
            mounts: &mounts,
            ..input()
        },
    )
    .unwrap();
    let bytes = original.namespace_projection();
    let reordered = ExternalViews::check(&[unrelated, leaf, root]).unwrap();
    let parsed = NamespaceProjection::parse(&bytes, &reordered).unwrap();
    let restored = parsed
        .check(&deps, &states, &reordered, 0, deployment())
        .unwrap();
    assert_eq!(restored.namespace_projection(), bytes);
    assert_eq!(restored.related_projection(), original.related_projection());
    assert!(matches!(
        parsed.check(
            &deps,
            &states,
            &reordered,
            0,
            Deployment {
                key: "other",
                ..deployment()
            }
        ),
        Err(Error::Grant)
    ));
    let missing = ExternalViews::check(&[]).unwrap();
    assert!(matches!(
        NamespaceProjection::parse(&bytes, &missing),
        Err(Error::External(_))
    ));
    let wrong_body = ExternalViews::check(&[ViewInput {
        bindings: &[],
        ..root
    }])
    .unwrap();
    assert!(matches!(
        NamespaceProjection::parse(&bytes, &wrong_body),
        Err(Error::External(_))
    ));
    let wrong_charge = ExternalViews::check(&[
        ViewInput {
            charge: Owner::Workspace { workspace: 2 },
            ..root
        },
        leaf,
    ])
    .unwrap();
    assert!(matches!(
        NamespaceProjection::parse(&bytes, &wrong_charge),
        Err(Error::External(_))
    ));
    for length in 0..bytes.len() {
        assert!(
            NamespaceProjection::parse(&bytes[..length], &views).is_err(),
            "length={length}"
        );
    }
}

#[test]
fn node_reordering_and_unreferenced_external_views_do_not_change_projection() {
    let (deps, states) = sources(&[0, 1, 2], 1, 1, Some(7));
    let (reordered, reordered_states) = sources(&[2, 1, 0], 1, 1, Some(7));
    let empty = ExternalViews::check(&[]).unwrap();
    let unrelated = ExternalViews::check(&[ViewInput {
        source_workspace: 2,
        source_deployment: "vfs",
        object: 88,
        owner: OWNER,
        charge: OWNER,
        bindings: &[],
    }])
    .unwrap();
    let a = NamespaceBindings::check(&deps, &states, &empty, input()).unwrap();
    let b = NamespaceBindings::check(
        &reordered,
        &reordered_states,
        &unrelated,
        NamespaceInput { node: 2, ..input() },
    )
    .unwrap();
    assert_eq!(a.namespace_projection(), b.namespace_projection());
    assert_eq!(a.related_projection(), b.related_projection());
    let renamed = NamespaceBindings::check(
        &deps,
        &states,
        &empty,
        NamespaceInput {
            deployment: "renamed",
            ..input()
        },
    )
    .unwrap();
    assert_eq!(a.related_projection(), renamed.related_projection()); // A declaration name is not an execution realm.
    let (other, other_states) = sources(&[0, 1, 2], 2, 1, Some(7));
    let changed = NamespaceBindings::check(&other, &other_states, &empty, input()).unwrap();
    assert_ne!(a.related_projection(), changed.related_projection());
}

#[test]
fn explicit_display_alias_changes_only_full_namespace_but_grant_and_path_changes_both() {
    let (deps, states) = sources(&[0, 1, 2], 1, 1, Some(7));
    let views = ExternalViews::check(&[]).unwrap();
    let aliases = [OwnerAlias {
        owner: OWNER,
        alias: "alice",
    }];
    let renamed = [OwnerAlias {
        owner: OWNER,
        alias: "bob",
    }];
    let data = [DataBinding {
        owner: OWNER,
        path: "project",
        target: object(),
    }];
    let a = NamespaceBindings::check(
        &deps,
        &states,
        &views,
        NamespaceInput {
            aliases: &aliases,
            data: &data,
            ..input()
        },
    )
    .unwrap();
    let b = NamespaceBindings::check(
        &deps,
        &states,
        &views,
        NamespaceInput {
            aliases: &renamed,
            data: &data,
            ..input()
        },
    )
    .unwrap();
    assert_ne!(a.namespace_projection(), b.namespace_projection());
    assert_eq!(a.related_projection(), b.related_projection());
    let changed_grant = DataGrantChoice {
        grant: 100,
        ..grant()
    };
    let changed = [DataBinding {
        target: MountTarget::Object {
            grant: changed_grant,
            charge: OWNER,
        },
        ..data[0]
    }];
    let c = NamespaceBindings::check(
        &deps,
        &states,
        &views,
        NamespaceInput {
            aliases: &aliases,
            data: &changed,
            ..input()
        },
    )
    .unwrap();
    assert_ne!(a.related_projection(), c.related_projection());
    let changed = [DataBinding {
        path: "project/child",
        ..data[0]
    }];
    let c = NamespaceBindings::check(
        &deps,
        &states,
        &views,
        NamespaceInput {
            aliases: &aliases,
            data: &changed,
            ..input()
        },
    )
    .unwrap();
    assert_ne!(a.related_projection(), c.related_projection());
}

#[test]
fn data_mounts_reject_wrong_recipient_alias_and_nonadjacent_shadow() {
    let (deps, states) = sources(&[0, 1, 2], 1, 1, Some(7));
    let views = ExternalViews::check(&[]).unwrap();
    let aliases = [OwnerAlias {
        owner: OWNER,
        alias: "alice",
    }];
    let data = [
        DataBinding {
            owner: OWNER,
            path: "a",
            target: object(),
        },
        DataBinding {
            owner: OWNER,
            path: "a-",
            target: object(),
        },
        DataBinding {
            owner: OWNER,
            path: "a/b",
            target: object(),
        },
    ];
    assert!(matches!(
        NamespaceBindings::check(
            &deps,
            &states,
            &views,
            NamespaceInput {
                aliases: &aliases,
                data: &data,
                ..input()
            }
        ),
        Err(Error::Overlap)
    ));
    for g in [
        DataGrantChoice {
            subject: PrincipalRef::User(8),
            ..grant()
        },
        DataGrantChoice {
            subject: PrincipalRef::Group(7),
            ..grant()
        },
        DataGrantChoice {
            target_workspace: 2,
            ..grant()
        },
        DataGrantChoice {
            target_deployment: "other",
            ..grant()
        },
    ] {
        let data = [DataBinding {
            owner: OWNER,
            path: "project",
            target: MountTarget::Object {
                grant: g,
                charge: OWNER,
            },
        }];
        assert!(matches!(
            NamespaceBindings::check(
                &deps,
                &states,
                &views,
                NamespaceInput {
                    aliases: &aliases,
                    data: &data,
                    ..input()
                }
            ),
            Err(Error::Grant)
        ));
    }
    for alias in ["@workspace", ".", "a/b", ""] {
        let bad = [OwnerAlias {
            owner: OWNER,
            alias,
        }];
        assert!(matches!(
            NamespaceBindings::check(
                &deps,
                &states,
                &views,
                NamespaceInput {
                    aliases: &bad,
                    data: &data[..1],
                    ..input()
                }
            ),
            Err(Error::Alias)
        ));
    }
    assert!(matches!(
        NamespaceBindings::check(
            &deps,
            &states,
            &views,
            NamespaceInput {
                data: &data[..1],
                ..input()
            }
        ),
        Err(Error::Alias)
    ));
    let file = DataGrantChoice {
        kind: ObjectKind::File,
        directory_rights: 0,
        ..grant()
    };
    let file_binding = [DataBinding {
        owner: OWNER,
        path: "document",
        target: MountTarget::Object {
            grant: file,
            charge: OWNER,
        },
    }];
    assert!(NamespaceBindings::check(
        &deps,
        &states,
        &views,
        NamespaceInput {
            aliases: &aliases,
            data: &file_binding,
            ..input()
        }
    )
    .is_ok());
}

#[test]
fn bin_visibility_tmp_limits_and_charge_are_identity_inputs() {
    let (deps, states) = sources(&[0, 1, 2], 1, 1, Some(7));
    let views = ExternalViews::check(&[]).unwrap();
    let base = NamespaceBindings::check(&deps, &states, &views, input())
        .unwrap()
        .related_projection();
    for selected in [
        NamespaceInput {
            actions: ActionView {
                visibility: ActionVisibility::AllAuthorized,
                ..input().actions
            },
            ..input()
        },
        NamespaceInput {
            actions: ActionView {
                visibility: ActionVisibility::Named(&["edit"]),
                ..input().actions
            },
            ..input()
        },
        NamespaceInput {
            tmp: TmpPolicy {
                max_bytes: 8192,
                max_entries: 8,
            },
            ..input()
        },
        NamespaceInput {
            tmp: TmpPolicy {
                max_bytes: 0,
                max_entries: 0,
            },
            ..input()
        },
    ] {
        let original = NamespaceBindings::check(&deps, &states, &views, selected).unwrap();
        let bytes = original.namespace_projection();
        let parsed = NamespaceProjection::parse(&bytes, &views).unwrap();
        let imported = parsed
            .check(&deps, &states, &views, 0, deployment())
            .unwrap();
        assert_eq!(imported.namespace_projection(), bytes);
        assert_eq!(imported.related_projection(), original.related_projection());
        assert_ne!(base, imported.related_projection());
    }
    assert!(matches!(
        NamespaceBindings::check(
            &deps,
            &states,
            &views,
            NamespaceInput {
                tmp: TmpPolicy {
                    max_bytes: 0,
                    max_entries: 8
                },
                ..input()
            }
        ),
        Err(Error::Tmp)
    ));
    assert!(matches!(
        NamespaceBindings::check(
            &deps,
            &states,
            &views,
            NamespaceInput {
                actions: ActionView {
                    visibility: ActionVisibility::Named(&["z", "a"]),
                    ..input().actions
                },
                ..input()
            }
        ),
        Err(Error::Order)
    ));
    let mounts = [MountBinding {
        name: "share",
        target: object(),
    }];
    let a = NamespaceBindings::check(
        &deps,
        &states,
        &views,
        NamespaceInput {
            mounts: &mounts,
            ..input()
        },
    )
    .unwrap();
    let mounts = [MountBinding {
        name: "share",
        target: MountTarget::Object {
            grant: grant(),
            charge: Owner::Workspace { workspace: 2 },
        },
    }];
    let b = NamespaceBindings::check(
        &deps,
        &states,
        &views,
        NamespaceInput {
            mounts: &mounts,
            ..input()
        },
    )
    .unwrap();
    assert_ne!(a.related_projection(), b.related_projection());
}

#[test]
fn mount_requires_the_complete_selected_external_view() {
    let (deps, states) = sources(&[0, 1, 2], 1, 1, Some(7));
    let child_bindings = [ViewBinding {
        path: "/data",
        target: object(),
    }];
    let child = ViewInput {
        source_workspace: 2,
        source_deployment: "vfs",
        object: 88,
        owner: OWNER,
        charge: OWNER,
        bindings: &child_bindings,
    };
    let views = ExternalViews::check(&[child]).unwrap();
    let target = MountTarget::View {
        grant: grant(),
        charge: OWNER,
        view: 0,
        revision: views.revision(0).unwrap(),
    };
    let mounts = [MountBinding {
        name: "share",
        target,
    }];
    assert!(NamespaceBindings::check(
        &deps,
        &states,
        &views,
        NamespaceInput {
            mounts: &mounts,
            ..input()
        }
    )
    .is_ok());
    let empty = ExternalViews::check(&[]).unwrap();
    assert!(matches!(
        NamespaceBindings::check(
            &deps,
            &states,
            &empty,
            NamespaceInput {
                mounts: &mounts,
                ..input()
            }
        ),
        Err(Error::External(packaging::external_views::Error::Reference))
    ));
    let changed = ExternalViews::check(&[ViewInput {
        bindings: &[],
        ..child
    }])
    .unwrap();
    assert!(matches!(
        NamespaceBindings::check(
            &deps,
            &states,
            &changed,
            NamespaceInput {
                mounts: &mounts,
                ..input()
            }
        ),
        Err(Error::External(packaging::external_views::Error::Revision))
    ));
}

#[test]
fn root_input_bounds_and_workspace_owner_rules_are_explicit() {
    let (deps, states) = sources(&[0, 1, 2], 1, 1, Some(7));
    let views = ExternalViews::check(&[]).unwrap();
    let names: Vec<_> = (0..256).map(|i| format!("binding{i:03}")).collect();
    let mounts: Vec<_> = names
        .iter()
        .map(|name| MountBinding {
            name,
            target: object(),
        })
        .collect();
    assert!(NamespaceBindings::check(
        &deps,
        &states,
        &views,
        NamespaceInput {
            mounts: &mounts,
            ..input()
        }
    )
    .is_ok());
    let mut too_many = mounts.clone();
    too_many.push(mounts[0]);
    assert!(matches!(
        NamespaceBindings::check(
            &deps,
            &states,
            &views,
            NamespaceInput {
                mounts: &too_many,
                ..input()
            }
        ),
        Err(Error::Capacity)
    ));
    let action_names: Vec<_> = names[..64].iter().map(String::as_str).collect();
    let maximum = NamespaceBindings::check(
        &deps,
        &states,
        &views,
        NamespaceInput {
            mounts: &mounts,
            actions: ActionView {
                visibility: ActionVisibility::Named(&action_names),
                ..input().actions
            },
            ..input()
        },
    )
    .unwrap();
    let maximum_bytes = maximum.namespace_projection();
    let parsed = NamespaceProjection::parse(&maximum_bytes, &views).unwrap();
    assert_eq!(
        parsed
            .check(&deps, &states, &views, 0, deployment())
            .unwrap()
            .namespace_projection(),
        maximum_bytes
    );
    assert!(NamespaceBindings::check(
        &deps,
        &states,
        &views,
        NamespaceInput {
            actions: ActionView {
                visibility: ActionVisibility::Named(&action_names),
                ..input().actions
            },
            ..input()
        }
    )
    .is_ok());
    let too_many: Vec<_> = names[..65].iter().map(String::as_str).collect();
    assert!(matches!(
        NamespaceBindings::check(
            &deps,
            &states,
            &views,
            NamespaceInput {
                actions: ActionView {
                    visibility: ActionVisibility::Named(&too_many),
                    ..input().actions
                },
                ..input()
            }
        ),
        Err(Error::Capacity)
    ));
    let workspace_owner = Owner::Workspace { workspace: 1 };
    let workspace_grant = DataGrantChoice {
        owner: workspace_owner,
        ..grant()
    };
    let data = [DataBinding {
        owner: workspace_owner,
        path: "",
        target: MountTarget::Object {
            grant: workspace_grant,
            charge: workspace_owner,
        },
    }];
    assert!(NamespaceBindings::check(
        &deps,
        &states,
        &views,
        NamespaceInput {
            data: &data,
            ..input()
        }
    )
    .is_ok());
    let invalid = [DataBinding {
        owner: Owner::Workspace { workspace: 2 },
        ..data[0]
    }];
    assert!(matches!(
        NamespaceBindings::check(
            &deps,
            &states,
            &views,
            NamespaceInput {
                data: &invalid,
                ..input()
            }
        ),
        Err(Error::Alias)
    ));
    let aliases = [OwnerAlias {
        owner: OWNER,
        alias: "alice",
    }];
    for path in ["/absolute", "a//b", "a/", "a/../b", "a/./b", "a\\b", "a\0b"] {
        let data = [DataBinding {
            owner: OWNER,
            path,
            target: object(),
        }];
        assert!(
            matches!(
                NamespaceBindings::check(
                    &deps,
                    &states,
                    &views,
                    NamespaceInput {
                        data: &data,
                        aliases: &aliases,
                        ..input()
                    }
                ),
                Err(Error::Name)
            ),
            "{path:?}"
        );
    }
    let (_, without_user) = sources(&[0, 1, 2], 1, 1, None);
    assert!(NamespaceBindings::check(
        &deps,
        &without_user,
        &views,
        NamespaceInput {
            user: None,
            ..input()
        }
    )
    .is_ok());
    assert!(matches!(
        NamespaceBindings::check(
            &deps,
            &without_user,
            &views,
            NamespaceInput {
                user: None,
                data: &data,
                ..input()
            }
        ),
        Err(Error::Grant)
    ));
}

mod initial_capability_join {
    use super::*;
    use packaging::initial_capability_bindings::{
        Deployment, Error as InitialError, GrantChoice, GrantLimits, InitialCapabilityBindings,
        SlotChoice, Source,
    };
    use shared::kernel_abi::PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER;

    fn choices() -> [SlotChoice<'static>; 2] {
        let limits = GrantLimits {
            rights: PROCESS_RIGHT_SNAPSHOT_CONTROL_BUFFER,
            operation_budget: 10,
            max_lease_ticks: 100,
            delegation_depth: 0,
        };
        [
            SlotChoice {
                target_slot: 0,
                grant: Some(GrantChoice {
                    source: Source::ProcessSelf,
                    limits,
                }),
            },
            SlotChoice {
                target_slot: 1,
                grant: Some(GrantChoice {
                    source: Source::Namespace,
                    limits,
                }),
            },
        ]
    }
    fn deployment() -> Deployment<'static> {
        Deployment {
            workspace: 1,
            realm: DeploymentRealm::User(7),
            key: "app",
        }
    }

    #[test]
    fn initial_capability_namespace_and_code_join_preserves_node_reordering() {
        let views = ExternalViews::check(&[]).unwrap();
        let choices = choices();
        let (graph, states) = sources(&[0, 1, 2], 1, 1, Some(7));
        let namespace = NamespaceBindings::check(&graph, &states, &views, input()).unwrap();
        let bound = InitialCapabilityBindings::check(
            &graph,
            0,
            0,
            0,
            deployment(),
            &namespace,
            &[],
            &[],
            &choices,
        )
        .unwrap();
        assert_eq!(bound.deployment(), deployment());
        assert_eq!(bound.choices(), choices);
        assert_eq!(
            bound.namespace_projection(),
            namespace.namespace_projection()
        );
        assert_eq!(
            bound.related_namespace_projection(),
            namespace.related_projection()
        );
        assert!(bound.services().slots().is_empty());
        assert_eq!(bound.services().code().members().len(), 2);
        for order in [[0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
            let root = order.iter().position(|&i| i == 0).unwrap() as u16;
            let (graph, states) = sources(&order, 1, 1, Some(7));
            let namespace = NamespaceBindings::check(
                &graph,
                &states,
                &views,
                NamespaceInput {
                    node: root,
                    ..input()
                },
            )
            .unwrap();
            let reordered = InitialCapabilityBindings::check(
                &graph,
                root,
                0,
                0,
                deployment(),
                &namespace,
                &[],
                &[],
                &choices,
            )
            .unwrap();
            assert_eq!(
                reordered.namespace_projection(),
                bound.namespace_projection()
            );
            assert_eq!(
                reordered.related_namespace_projection(),
                bound.related_namespace_projection()
            );
            assert_eq!(
                reordered.services().code().code_projection(),
                bound.services().code().code_projection()
            );
            assert_eq!(reordered.choices(), bound.choices());
        }
    }

    #[test]
    fn initial_capability_rejects_namespace_from_other_content_choice_or_deployment() {
        let views = ExternalViews::check(&[]).unwrap();
        let choices = choices();
        let (a, states) = sources(&[0, 1, 2], 1, 1, Some(7));
        let (b, states_b) = sources(&[0, 1, 2], 2, 1, Some(7));
        let namespace = NamespaceBindings::check(&a, &states, &views, input()).unwrap();
        let other = NamespaceBindings::check(&b, &states_b, &views, input()).unwrap();
        // Same root bytes/entry, different selected /deps and loaded provider.
        assert_eq!(
            a.entry_contract(0, 0).unwrap().as_bytes(),
            b.entry_contract(0, 0).unwrap().as_bytes()
        );
        assert_ne!(
            namespace.namespace_projection(),
            other.namespace_projection()
        );
        assert!(InitialCapabilityBindings::check(
            &b,
            0,
            0,
            0,
            deployment(),
            &other,
            &[],
            &[],
            &choices
        )
        .is_ok());
        assert_eq!(
            InitialCapabilityBindings::check(
                &b,
                0,
                0,
                0,
                deployment(),
                &namespace,
                &[],
                &[],
                &choices
            )
            .err(),
            Some(InitialError::Namespace(Error::Domain))
        );
        for domain in [
            Deployment {
                workspace: 0,
                ..deployment()
            },
            Deployment {
                realm: DeploymentRealm::User(0),
                ..deployment()
            },
            Deployment {
                key: "",
                ..deployment()
            },
            Deployment {
                key: "../app",
                ..deployment()
            },
        ] {
            assert_eq!(
                InitialCapabilityBindings::check(
                    &a,
                    0,
                    0,
                    0,
                    domain,
                    &namespace,
                    &[],
                    &[],
                    &choices
                )
                .err(),
                Some(InitialError::Domain)
            );
        }
        for domain in [
            Deployment {
                workspace: 2,
                ..deployment()
            },
            Deployment {
                realm: DeploymentRealm::User(8),
                ..deployment()
            },
            Deployment {
                key: "other",
                ..deployment()
            },
        ] {
            assert_eq!(
                InitialCapabilityBindings::check(
                    &a,
                    0,
                    0,
                    0,
                    domain,
                    &namespace,
                    &[],
                    &[],
                    &choices
                )
                .err(),
                Some(InitialError::Namespace(Error::Domain))
            );
        }
        let (anonymous, states) = sources(&[0, 1, 2], 1, 1, None);
        let anonymous_namespace = NamespaceBindings::check(
            &anonymous,
            &states,
            &views,
            NamespaceInput {
                user: None,
                ..input()
            },
        )
        .unwrap();
        assert_eq!(
            InitialCapabilityBindings::check(
                &anonymous,
                0,
                0,
                0,
                deployment(),
                &anonymous_namespace,
                &[],
                &[],
                &choices
            )
            .err(),
            Some(InitialError::Namespace(Error::Domain))
        );
    }
}
