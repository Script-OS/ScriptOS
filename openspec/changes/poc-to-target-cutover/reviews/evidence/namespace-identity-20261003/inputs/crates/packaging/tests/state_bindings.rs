//! Static state deployment inputs, not authenticated branch or write-lease facts.
use packaging::state_bindings::{
    Access, BranchRef, Error, PackageInput, StateBinding, StateBindings,
};
use shared::package_manifest::{
    self as manifest, ManifestInput, Object, ObjectKind, PackageManifest, State, StateScope,
};
use shared::package_requirements::{
    self as requirements, PackageContentRequirements, PackageVersion,
};
use shared::package_service_requirements::{self as services, PackageServiceRequirements};
use shared::state_schema::StateSchema;
const SCHEMA: &[u8] = include_bytes!("../../shared/tests/fixtures/state-schema-v1.bin");
const CM: &[u8] = include_bytes!("fixtures/native-content/consumer.manifest");
const ELF: &[u8] = include_bytes!("fixtures/native-content/consumer.elf");
const ENTRY: &[u8] = include_bytes!("fixtures/native-content/consumer.entry-contract");
const ABI: &[u8] = include_bytes!("fixtures/native-content/answer.contract");
struct Package {
    manifest: Vec<u8>,
    objects: Vec<Vec<u8>>,
}
fn encode(input: ManifestInput<'_>, objects: Vec<Vec<u8>>) -> Package {
    let mut bytes = vec![0; manifest::MAX_BYTES];
    let n = manifest::encode(&input, &mut bytes).unwrap();
    bytes.truncate(n);
    PackageManifest::parse(&bytes)
        .unwrap()
        .check_objects(|i| objects.get(i as usize).map(Vec::as_slice))
        .unwrap();
    Package {
        manifest: bytes,
        objects,
    }
}
fn package(id: [u8; 32], scopes: &[StateScope]) -> Package {
    let objects = [Object {
        path: "state/schema",
        kind: ObjectKind::StateSchema,
        byte_length: SCHEMA.len() as u64,
        hash: manifest::object_hash(SCHEMA),
    }];
    let states: Vec<_> = scopes
        .iter()
        .map(|&scope| State {
            scope,
            schema_object: 0,
            migration_entry: None,
        })
        .collect();
    let mut cr = [0; requirements::HEADER_BYTES];
    requirements::encode(&[], &mut cr).unwrap();
    let mut sr = [0; services::HEADER_BYTES];
    services::encode(&[], &mut sr).unwrap();
    encode(
        ManifestInput {
            package_id: id,
            version: PackageVersion::new(1, 0, 0),
            objects: &objects,
            executables: &[],
            entries: &[],
            exports: &[],
            interfaces: &[],
            states: &states,
            aliases: &[],
            content: &PackageContentRequirements::parse(&cr).unwrap(),
            services: &PackageServiceRequirements::parse(&sr).unwrap(),
        },
        vec![SCHEMA.to_vec()],
    )
}
fn native(migration_entry: Option<u32>) -> Package {
    let base = PackageManifest::parse(CM).unwrap();
    let objects = [
        base.object(0).unwrap(),
        base.object(1).unwrap(),
        Object {
            path: "program/other",
            ..base.object(1).unwrap()
        },
        Object {
            path: "state/schema",
            kind: ObjectKind::StateSchema,
            byte_length: SCHEMA.len() as u64,
            hash: manifest::object_hash(SCHEMA),
        },
        base.object(2).unwrap(),
    ];
    let exec = base.executable(0).unwrap();
    let entry = manifest::Entry {
        contract_object: 4,
        ..base.entry(0).unwrap()
    };
    let result = encode(
        ManifestInput {
            package_id: base.package_id(),
            version: base.version(),
            objects: &objects,
            executables: &[exec, manifest::Executable { object: 2, ..exec }],
            entries: &[
                entry,
                manifest::Entry {
                    name: "other",
                    variants: 2,
                    ..entry
                },
            ],
            exports: &[],
            interfaces: &[],
            states: &[State {
                scope: StateScope::User,
                schema_object: 3,
                migration_entry,
            }],
            aliases: &[base.alias(0).unwrap()],
            content: base.content(),
            services: base.services(),
        },
        vec![
            ABI.to_vec(),
            ELF.to_vec(),
            ELF.to_vec(),
            SCHEMA.to_vec(),
            ENTRY.to_vec(),
        ],
    );
    let raw: Vec<_> = result.objects.iter().map(Vec::as_slice).collect();
    packaging::native_profile::check_package(
        &PackageManifest::parse(&result.manifest).unwrap(),
        &raw,
    )
    .unwrap();
    result
}
fn check(
    packages: &[&Package],
    domains: &[(u64, u64)],
    bindings: &[StateBinding],
) -> Result<StateBindings, Error> {
    assert_eq!(packages.len(), domains.len());
    let objects: Vec<Vec<&[u8]>> = packages
        .iter()
        .map(|p| p.objects.iter().map(Vec::as_slice).collect())
        .collect();
    let inputs: Vec<_> = packages
        .iter()
        .zip(&objects)
        .zip(domains)
        .map(|((p, objects), &(workspace, user))| PackageInput {
            manifest: &p.manifest,
            objects,
            workspace,
            user: Some(user),
        })
        .collect();
    StateBindings::check(&inputs, bindings)
}
fn binding(node: u16, id: [u8; 32], user: Option<u64>) -> StateBinding {
    StateBinding {
        node,
        target: BranchRef {
            workspace: 10,
            user,
            package_id: id,
            branch: 7,
        },
        schema_digest: StateSchema::parse(SCHEMA).unwrap().digest(),
        access: Access::ReadWrite,
        migration_executable: None,
    }
}
#[test]
fn both_scopes_have_distinct_exact_owner_domains_and_total_coverage() {
    let p = package([1; 32], &[StateScope::User, StateScope::Workspace]);
    let user = binding(0, [1; 32], Some(20));
    let workspace = binding(0, [1; 32], None);
    let graph = check(&[&p], &[(10, 20)], &[user, workspace]).unwrap();
    let bytes = graph.projection(0).unwrap();
    assert_eq!(&bytes[..2], &2u16.to_le_bytes());
    assert_eq!(bytes.len(), 194);
    assert_eq!(&bytes[2..6], &[1, 2, 0, 0]);
    assert_eq!(&bytes[6..14], &10u64.to_le_bytes());
    assert_eq!(&bytes[14..22], &20u64.to_le_bytes());
    assert_eq!(&bytes[22..54], &[1; 32]);
    assert_eq!(&bytes[54..62], &7u64.to_le_bytes());
    assert_eq!(&bytes[62..94], &user.schema_digest);
    assert_eq!(&bytes[94..98], &[0; 4]);
    assert_eq!(&bytes[98..102], &[2, 2, 0, 0]);
    assert_eq!(&bytes[110..118], &0u64.to_le_bytes());
    for bindings in [vec![], vec![user], vec![workspace]] {
        assert_eq!(
            check(&[&p], &[(10, 20)], &bindings).err(),
            Some(Error::Coverage)
        );
    }
    assert_eq!(
        check(&[&p], &[(10, 20)], &[workspace, user]).err(),
        Some(Error::Order)
    );
    assert_eq!(
        check(&[&p], &[(10, 20)], &[user, user]).err(),
        Some(Error::Order)
    );
    assert_eq!(graph.projection(1), Err(Error::Reference));
}

#[test]
fn state_projections_round_trip_and_reject_noncanonical_bytes() {
    let p = package([1; 32], &[StateScope::User, StateScope::Workspace]);
    let user = binding(0, [1; 32], Some(20));
    let workspace = binding(0, [1; 32], None);
    let graph = check(&[&p], &[(10, 20)], &[user, workspace]).unwrap();
    let projection = graph.projection(0).unwrap();
    let objects: Vec<&[u8]> = p.objects.iter().map(Vec::as_slice).collect();
    let inputs = [PackageInput {
        manifest: &p.manifest,
        objects: &objects,
        workspace: 10,
        user: Some(20),
    }];
    let restored = StateBindings::check_projections(&inputs, &[&projection]).unwrap();
    assert_eq!(restored.projection(0).unwrap(), projection);

    let mut truncated = projection.clone();
    truncated.pop();
    assert_eq!(
        StateBindings::check_projections(&inputs, &[&truncated]).err(),
        Some(Error::Projection)
    );
    let mut trailing = projection.clone();
    trailing.push(0);
    assert_eq!(
        StateBindings::check_projections(&inputs, &[&trailing]).err(),
        Some(Error::Projection)
    );
    let mut reserved = projection.clone();
    reserved[5] = 1;
    assert_eq!(
        StateBindings::check_projections(&inputs, &[&reserved]).err(),
        Some(Error::Projection)
    );
    let mut invalid_access = projection.clone();
    invalid_access[3] = 0;
    assert_eq!(
        StateBindings::check_projections(&inputs, &[&invalid_access]).err(),
        Some(Error::Projection)
    );

    for length in 0..projection.len() {
        assert_eq!(
            StateBindings::check_projections(&inputs, &[&projection[..length]]).err(),
            Some(Error::Projection)
        );
    }
    let mut too_many = projection.clone();
    too_many[0] = 3;
    assert_eq!(
        StateBindings::check_projections(&inputs, &[&too_many]).err(),
        Some(Error::Projection)
    );
    assert_eq!(
        StateBindings::check_projections(&inputs, &[]).err(),
        Some(Error::Projection)
    );

    let native_package = native(Some(1));
    let native_id = PackageManifest::parse(&native_package.manifest)
        .unwrap()
        .package_id();
    let native_binding = StateBinding {
        migration_executable: Some(1),
        ..binding(0, native_id, Some(20))
    };
    let native_graph = check(&[&native_package], &[(10, 20)], &[native_binding]).unwrap();
    let native_projection = native_graph.projection(0).unwrap();
    let native_objects: Vec<&[u8]> = native_package.objects.iter().map(Vec::as_slice).collect();
    let native_inputs = [PackageInput {
        manifest: &native_package.manifest,
        objects: &native_objects,
        workspace: 10,
        user: Some(20),
    }];
    StateBindings::check_projections(&native_inputs, &[&native_projection]).unwrap();
    let mut changed_entry = native_projection.clone();
    changed_entry[94] = 0;
    assert_eq!(
        StateBindings::check_projections(&native_inputs, &[&changed_entry]).err(),
        Some(Error::Projection)
    );
    let mut absent_with_executable = native_projection.clone();
    absent_with_executable[4] = 0;
    absent_with_executable[94..96].fill(0);
    absent_with_executable[96] = 1;
    assert_eq!(
        StateBindings::check_projections(&native_inputs, &[&absent_with_executable]).err(),
        Some(Error::Projection)
    );

    let mut wrong_owner = projection.clone();
    wrong_owner[6] = 11;
    assert_eq!(
        StateBindings::check_projections(&inputs, &[&wrong_owner]).err(),
        Some(Error::Owner)
    );
    let mut wrong_schema = projection.clone();
    wrong_schema[62] ^= 1;
    assert_eq!(
        StateBindings::check_projections(&inputs, &[&wrong_schema]).err(),
        Some(Error::Schema)
    );

    let p_objects: Vec<&[u8]> = p.objects.iter().map(Vec::as_slice).collect();
    let duplicate_inputs = [
        PackageInput {
            manifest: &p.manifest,
            objects: &p_objects,
            workspace: 10,
            user: Some(20),
        },
        PackageInput {
            manifest: &p.manifest,
            objects: &p_objects,
            workspace: 10,
            user: Some(20),
        },
    ];
    assert_eq!(
        StateBindings::check_projections(&duplicate_inputs, &[&projection, &projection]).err(),
        Some(Error::DuplicateWriter)
    );
    let mut read_only = projection.clone();
    read_only[3] = Access::ReadOnly as u8;
    read_only[99] = Access::ReadOnly as u8;
    let shared =
        StateBindings::check_projections(&duplicate_inputs, &[&read_only, &read_only]).unwrap();
    assert_eq!(shared.projection(0).unwrap(), read_only);
    assert_eq!(shared.projection(1).unwrap(), read_only);

    let q = package([2; 32], &[StateScope::User]);
    let q_binding = StateBinding {
        target: BranchRef {
            workspace: 11,
            ..binding(0, [2; 32], Some(21)).target
        },
        ..binding(0, [2; 32], Some(21))
    };
    let q_graph = check(&[&q], &[(11, 21)], &[q_binding]).unwrap();
    let q_projection = q_graph.projection(0).unwrap();
    let q_objects: Vec<&[u8]> = q.objects.iter().map(Vec::as_slice).collect();
    let reordered_inputs = [
        PackageInput {
            manifest: &q.manifest,
            objects: &q_objects,
            workspace: 11,
            user: Some(21),
        },
        PackageInput {
            manifest: &p.manifest,
            objects: &p_objects,
            workspace: 10,
            user: Some(20),
        },
    ];
    let reordered =
        StateBindings::check_projections(&reordered_inputs, &[&q_projection, &projection]).unwrap();
    assert_eq!(reordered.projection(0).unwrap(), q_projection);
    assert_eq!(reordered.projection(1).unwrap(), projection);
}
#[test]
fn private_owner_mismatch_is_rejected_even_for_read_only_access() {
    let p = package([1; 32], &[StateScope::User]);
    let good = binding(0, [1; 32], Some(20));
    for target in [
        BranchRef {
            workspace: 11,
            ..good.target
        },
        BranchRef {
            user: Some(21),
            ..good.target
        },
        BranchRef {
            user: Some(0),
            ..good.target
        },
        BranchRef {
            package_id: [2; 32],
            ..good.target
        },
        BranchRef {
            branch: 0,
            ..good.target
        },
    ] {
        assert_eq!(
            check(
                &[&p],
                &[(10, 20)],
                &[StateBinding {
                    target,
                    access: Access::ReadOnly,
                    ..good
                }]
            )
            .err(),
            Some(Error::Owner)
        );
    }
    assert_eq!(
        check(
            &[&p],
            &[(10, 20)],
            &[StateBinding {
                target: BranchRef {
                    user: None,
                    ..good.target
                },
                ..good
            }]
        )
        .err(),
        Some(Error::Coverage)
    );
    for domain in [(0, 20), (10, 0)] {
        assert_eq!(check(&[&p], &[domain], &[good]).err(), Some(Error::Domain));
    }
    assert_eq!(
        check(
            &[&p],
            &[(10, 20)],
            &[StateBinding {
                schema_digest: [42; 32],
                ..good
            }]
        )
        .err(),
        Some(Error::Schema)
    );
}
#[test]
fn workspace_only_state_does_not_require_a_user_subject() {
    let workspace = package([1; 32], &[StateScope::Workspace]);
    let user = package([1; 32], &[StateScope::User]);
    let empty = package([1; 32], &[]);
    for p in [&workspace, &user, &empty] {
        let raw: Vec<_> = p.objects.iter().map(Vec::as_slice).collect();
        let inputs = [PackageInput {
            manifest: &p.manifest,
            objects: &raw,
            workspace: 10,
            user: None,
        }];
        let scope = PackageManifest::parse(&p.manifest).unwrap().state(0);
        let bindings: Vec<_> = scope
            .map(|s| binding(0, [1; 32], (s.scope == StateScope::User).then_some(20)))
            .into_iter()
            .collect();
        let result = StateBindings::check(&inputs, &bindings);
        if scope.is_some_and(|s| s.scope == StateScope::User) {
            assert_eq!(result.err(), Some(Error::Domain));
        } else {
            assert_eq!(
                result.unwrap().projection(0),
                check(&[p], &[(10, 20)], &bindings).unwrap().projection(0)
            );
        }
    }
}
#[test]
fn a_branch_has_one_candidate_writer_and_explicit_read_only_views() {
    let p = package([1; 32], &[StateScope::User]);
    let first = binding(0, [1; 32], Some(20));
    let second = StateBinding { node: 1, ..first };
    assert_eq!(
        check(&[&p, &p], &[(10, 20); 2], &[first, second]).err(),
        Some(Error::DuplicateWriter)
    );
    for pair in [
        [
            StateBinding {
                access: Access::ReadOnly,
                ..first
            },
            second,
        ],
        [
            first,
            StateBinding {
                access: Access::ReadOnly,
                ..second
            },
        ],
        [
            StateBinding {
                access: Access::ReadOnly,
                ..first
            },
            StateBinding {
                access: Access::ReadOnly,
                ..second
            },
        ],
    ] {
        check(&[&p, &p], &[(10, 20); 2], &pair).unwrap();
    }
    // Same branch number in different complete owner domains denotes different
    // branches, not a permission to share another user's package-private data.
    let other_user = StateBinding {
        target: BranchRef {
            user: Some(21),
            ..second.target
        },
        ..second
    };
    check(&[&p, &p], &[(10, 20), (10, 21)], &[first, other_user]).unwrap();
    let q = package([2; 32], &[StateScope::User]);
    check(
        &[&p, &q],
        &[(10, 20); 2],
        &[first, binding(1, [2; 32], Some(20))],
    )
    .unwrap();
    let other_branch = StateBinding {
        target: BranchRef {
            branch: 8,
            ..second.target
        },
        ..second
    };
    check(&[&p, &p], &[(10, 20); 2], &[first, other_branch]).unwrap();
}
#[test]
fn migration_selection_uses_the_manifest_entry_and_exact_variant() {
    let p = native(Some(1));
    let id = PackageManifest::parse(&p.manifest).unwrap().package_id();
    let good = StateBinding {
        migration_executable: Some(1),
        ..binding(0, id, Some(20))
    };
    let selected = check(&[&p], &[(10, 20)], &[good])
        .unwrap()
        .projection(0)
        .unwrap();
    assert_eq!(&selected[2..6], &[1, 2, 1, 0]);
    assert_eq!(&selected[94..98], &[1, 0, 1, 0]);
    for executable in [0, 64, u16::MAX] {
        assert_eq!(
            check(
                &[&p],
                &[(10, 20)],
                &[StateBinding {
                    migration_executable: Some(executable),
                    ..good
                }]
            )
            .err(),
            Some(Error::Migration)
        );
    }
    let absent = StateBinding {
        migration_executable: None,
        ..good
    };
    let without = check(&[&p], &[(10, 20)], &[absent])
        .unwrap()
        .projection(0)
        .unwrap();
    assert_ne!(selected, without);
    let no_entry = native(None);
    assert_eq!(
        check(&[&no_entry], &[(10, 20)], &[good]).err(),
        Some(Error::Migration)
    );
    let zero_entry = native(Some(0));
    let zero = StateBinding {
        migration_executable: Some(0),
        ..good
    };
    let zero_bytes = check(&[&zero_entry], &[(10, 20)], &[zero])
        .unwrap()
        .projection(0)
        .unwrap();
    assert_eq!(&zero_bytes[94..98], &[0; 4]);
    assert_eq!(zero_bytes[4], 1); // present flag distinguishes Some(0) from None
}
#[test]
fn state_projection_ignores_node_ordinals_and_unrelated_nodes_but_keeps_choices() {
    let p = package([1; 32], &[StateScope::User]);
    let q = package([2; 32], &[]);
    let edge = binding(0, [1; 32], Some(20));
    let base = check(&[&p], &[(10, 20)], &[edge])
        .unwrap()
        .projection(0)
        .unwrap();
    let extra = check(
        &[&q, &p],
        &[(10, 20); 2],
        &[StateBinding { node: 1, ..edge }],
    )
    .unwrap();
    assert_eq!(extra.projection(1), Ok(base.clone()));
    assert_eq!(extra.projection(0), Ok(vec![0, 0]));
    for changed in [
        StateBinding {
            target: BranchRef {
                branch: 8,
                ..edge.target
            },
            ..edge
        },
        StateBinding {
            access: Access::ReadOnly,
            ..edge
        },
    ] {
        assert_ne!(
            check(&[&p], &[(10, 20)], &[changed])
                .unwrap()
                .projection(0)
                .unwrap(),
            base
        );
    }
    assert_eq!(
        check(&[&q], &[(10, 20)], &[edge]).err(),
        Some(Error::Coverage)
    );
}
#[test]
fn limits_and_all_self_objects_are_checked_before_success() {
    let p = package([1; 32], &[]);
    assert_eq!(check(&[], &[], &[]).err(), Some(Error::Capacity));
    assert_eq!(
        check(&vec![&p; 65], &vec![(10, 20); 65], &[]).err(),
        Some(Error::Capacity)
    );
    assert_eq!(
        check(
            &[&p],
            &[(10, 20)],
            &vec![binding(0, [1; 32], Some(20)); 129]
        )
        .err(),
        Some(Error::Capacity)
    );
    let mut broken = package([1; 32], &[]);
    broken.objects[0][22] = 1;
    assert_eq!(
        check(&[&broken], &[(10, 20)], &[]).err(),
        Some(Error::Contents)
    );
    let at = manifest::HEADER_BYTES + 16;
    broken.manifest[at..at + 32].copy_from_slice(&manifest::object_hash(&broken.objects[0]));
    assert_eq!(
        check(&[&broken], &[(10, 20)], &[]).err(),
        Some(Error::Contents)
    );
    let full = package([1; 32], &[StateScope::User, StateScope::Workspace]);
    let mut bindings = Vec::new();
    for node in 0..64 {
        for user in [Some(20), None] {
            let mut b = binding(node, [1; 32], user);
            b.target.branch = node as u64 + 1;
            bindings.push(b);
        }
    }
    let graph = check(&vec![&full; 64], &vec![(10, 20); 64], &bindings).unwrap();
    assert_eq!(graph.projection(63).unwrap().len(), 194);
}

#[test]
fn checked_source_identity_covers_revision_domain_and_empty_state_nodes() {
    let state = package([1; 32], &[StateScope::User]);
    let empty = package([2; 32], &[]);
    let edge = binding(0, [1; 32], Some(20));
    let graph = check(&[&state, &empty], &[(10, 20), (11, 21)], &[edge]).unwrap();
    let state_manifest = PackageManifest::parse(&state.manifest).unwrap();
    let empty_manifest = PackageManifest::parse(&empty.manifest).unwrap();
    assert_eq!(
        graph.check_binding_source(0, state_manifest.revision_digest(), 10, Some(20)),
        Ok(())
    );
    assert_eq!(
        graph.check_binding_source(1, empty_manifest.revision_digest(), 11, Some(21)),
        Ok(())
    );
    assert_eq!(graph.bindings_for(0).unwrap().count(), 1);
    assert_eq!(graph.bindings_for(1).unwrap().count(), 0);
    assert_eq!(graph.bindings_for(2).err(), Some(Error::Reference));

    let mut changed_version = package([1; 32], &[StateScope::User]);
    changed_version.manifest[52..56].copy_from_slice(&2u32.to_le_bytes());
    let changed_revision = PackageManifest::parse(&changed_version.manifest)
        .unwrap()
        .revision_digest();
    assert_ne!(changed_revision, state_manifest.revision_digest());
    assert_eq!(
        graph.check_binding_source(0, changed_revision, 10, Some(20)),
        Err(Error::Reference)
    );
    for wrong in [
        (state_manifest.revision_digest(), 11, Some(20)),
        (state_manifest.revision_digest(), 10, Some(21)),
        ([9; 32], 10, Some(20)),
    ] {
        assert_eq!(
            graph.check_binding_source(0, wrong.0, wrong.1, wrong.2),
            Err(Error::Reference)
        );
    }
    assert_eq!(
        graph.check_binding_source(2, state_manifest.revision_digest(), 10, Some(20)),
        Err(Error::Reference)
    );
}

#[test]
fn source_check_rejects_same_count_node_renumbering() {
    let first = package([1; 32], &[StateScope::User]);
    let second = package([2; 32], &[StateScope::User]);
    let first_manifest = PackageManifest::parse(&first.manifest).unwrap();
    let second_manifest = PackageManifest::parse(&second.manifest).unwrap();
    let graph = check(
        &[&first, &second],
        &[(10, 20), (10, 20)],
        &[binding(0, [1; 32], Some(20)), binding(1, [2; 32], Some(20))],
    )
    .unwrap();
    assert_eq!(
        graph.check_binding_source(0, first_manifest.revision_digest(), 10, Some(20)),
        Ok(())
    );
    assert_eq!(
        graph.check_binding_source(1, second_manifest.revision_digest(), 10, Some(20)),
        Ok(())
    );
    assert_eq!(
        graph.check_binding_source(1, first_manifest.revision_digest(), 10, Some(20)),
        Err(Error::Reference)
    );
    assert_eq!(
        graph.check_binding_source(0, second_manifest.revision_digest(), 10, Some(20)),
        Err(Error::Reference)
    );
}
