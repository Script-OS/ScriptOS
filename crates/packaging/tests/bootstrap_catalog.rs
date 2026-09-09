//! BootstrapPackageCatalog v1 over the real signed Native content corpus.
//!
//! These tests deliberately stay at the host boundary: the catalog is a checked dependency
//! projection and action seed, never a user identity, capability, AssemblyRevision, or launch
//! authority.

use packaging::bootstrap_catalog::{self, ActionSeed};
use packaging::dependency_bindings::{
    ContentBinding, ContentProvider, DependencyBindings, PackageInput,
};
use shared::bootstrap_catalog::Catalog;
use shared::build_provenance::{provenance_signing_key_id, TrustedProvenanceKey};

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

const FULL: [PackageInput<'static>; 3] = [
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

const STRIPPED: [PackageInput<'static>; 3] = [
    PackageInput {
        manifest: content!("consumer-no-sections.manifest"),
        objects: &[
            content!("answer.contract"),
            content!("consumer-no-sections.elf"),
            content!("consumer.entry-contract"),
        ],
        provenance: evidence!("consumer-no-sections.provenance"),
    },
    PackageInput {
        manifest: content!("provider1-no-sections.manifest"),
        objects: &[
            content!("answer.contract"),
            content!("provider1-no-sections.elf"),
        ],
        provenance: evidence!("provider1-no-sections.provenance"),
    },
    PackageInput {
        manifest: content!("provider2-no-sections.manifest"),
        objects: &[
            content!("answer.contract"),
            content!("provider2-no-sections.elf"),
        ],
        provenance: evidence!("provider2-no-sections.provenance"),
    },
];

fn copy_input(input: &PackageInput<'static>) -> PackageInput<'static> {
    PackageInput {
        manifest: input.manifest,
        objects: input.objects,
        provenance: input.provenance,
    }
}

fn full_provider1() -> [PackageInput<'static>; 2] {
    [copy_input(&FULL[0]), copy_input(&FULL[1])]
}

fn reordered_inputs() -> [PackageInput<'static>; 2] {
    [copy_input(&FULL[1]), copy_input(&FULL[0])]
}

fn trusted() -> TrustedProvenanceKey {
    let public = evidence!("builder.pub").try_into().unwrap();
    TrustedProvenanceKey::new(provenance_signing_key_id(public), public).unwrap()
}

fn graph(inputs: &[PackageInput<'static>], provider: u16) -> DependencyBindings<'static> {
    DependencyBindings::check(
        inputs,
        &[ContentBinding {
            consumer: 0,
            slot: 9,
            provider: Some(ContentProvider {
                node: provider,
                export: 0,
                executable: Some(0),
            }),
        }],
        &[],
        1,
        &[trusted()],
    )
    .unwrap()
}

fn actions() -> [ActionSeed<'static>; 2] {
    [
        ActionSeed {
            name: "consumer",
            node: 0,
            entry: 0,
            executable: 0,
        },
        ActionSeed {
            name: "consumer-alias",
            node: 0,
            entry: 0,
            executable: 0,
        },
    ]
}

fn build_catalog(provider: u16) -> Vec<u8> {
    let deps = graph(&FULL, provider);
    bootstrap_catalog::build(&deps, &actions()).unwrap()
}

fn import_catalog(
    bytes: &[u8],
    inputs: &[PackageInput<'static>],
    epoch: u64,
    keys: &[TrustedProvenanceKey],
) -> Result<DependencyBindings<'static>, bootstrap_catalog::Error> {
    let catalog = Catalog::parse(bytes).unwrap();
    bootstrap_catalog::import(bytes, catalog.commitment(), inputs, epoch, keys)
}

#[test]
fn two_legal_provider_choices_change_catalog_commitment_and_native_closure() {
    for source in [&FULL, &STRIPPED] {
        let mut commitments = Vec::new();
        for provider in [1, 2] {
            let graph = graph(source, provider);
            let bytes = bootstrap_catalog::build(&graph, &actions()).unwrap();
            let catalog = Catalog::parse(&bytes).unwrap();
            commitments.push(catalog.commitment());
            assert_eq!(catalog.action_count(), 2);
            assert_eq!(catalog.action(0).unwrap().name, "consumer");
            assert_eq!(catalog.action(1).unwrap().name, "consumer-alias");
            assert_eq!(catalog.forest().root(0), catalog.forest().root(1));
            let ordered = [
                copy_input(&source[0]),
                copy_input(&source[provider as usize]),
            ];
            let imported = import_catalog(&bytes, &ordered, 1, &[trusted()]).unwrap();
            imported.entry_contract(0, 0).unwrap();
            let closure = imported.native_code_closure(0, 0, 0).unwrap();
            assert_eq!(closure.members().len(), 2);
            let expected = shared::package_manifest::PackageManifest::parse(ordered[1].manifest)
                .unwrap()
                .revision_digest();
            assert_eq!(closure.members()[1].package_revision, expected);
            assert_eq!(closure.members()[1].node, 1);
            assert_eq!(
                imported.dependency_forest(&[0, 0]).unwrap().as_bytes(),
                catalog.forest().as_bytes()
            );
            // Recheck the other completely valid provider, not merely corrupted input.
            let mixed = [
                copy_input(&source[0]),
                copy_input(&source[3 - provider as usize]),
            ];
            assert!(import_catalog(&bytes, &mixed, 1, &[trusted()]).is_err());
        }
        assert_ne!(commitments[0], commitments[1]);
    }
}

#[test]
fn canonical_catalog_survives_package_input_reordering_and_action_aliases() {
    let deps = graph(&FULL, 1);
    let mut reordered = actions();
    reordered.swap(0, 1);
    let first = bootstrap_catalog::build(&deps, &actions()).unwrap();
    assert!(bootstrap_catalog::build(&deps, &reordered).is_err());

    let catalog = Catalog::parse(&first).unwrap();
    assert_eq!(catalog.action(0).unwrap().entry, 0);
    assert_eq!(catalog.action(0).unwrap().executable, 0);
    assert_eq!(catalog.action(1).unwrap().entry, 0);
    assert_eq!(catalog.action(1).unwrap().executable, 0);

    let full_provider1 = full_provider1();
    let imported = import_catalog(&first, &full_provider1, 1, &[trusted()]).unwrap();
    assert!(!imported
        .native_code_closure(0, 0, 0)
        .unwrap()
        .edges()
        .is_empty());

    let reordered_inputs = reordered_inputs();
    let reordered = DependencyBindings::check(
        &reordered_inputs,
        &[ContentBinding {
            consumer: 1,
            slot: 9,
            provider: Some(ContentProvider {
                node: 0,
                export: 0,
                executable: Some(0),
            }),
        }],
        &[],
        1,
        &[trusted()],
    )
    .unwrap();
    let renumbered_actions = [
        ActionSeed {
            name: "consumer",
            node: 1,
            entry: 0,
            executable: 0,
        },
        ActionSeed {
            name: "consumer-alias",
            node: 1,
            entry: 0,
            executable: 0,
        },
    ];
    let renumbered = bootstrap_catalog::build(&reordered, &renumbered_actions).unwrap();
    assert_eq!(
        first, renumbered,
        "original node numbers must not enter canonical bytes"
    );
}

#[test]
fn import_rejects_expected_digest_provider_mix_bad_objects_signature_epoch_and_missing_key() {
    let bytes = build_catalog(1);
    let catalog = Catalog::parse(&bytes).unwrap();
    let mut wrong_expected = catalog.commitment();
    wrong_expected[0] ^= 1;
    let full_provider1 = full_provider1();
    assert!(
        bootstrap_catalog::import(&bytes, wrong_expected, &full_provider1, 1, &[trusted()])
            .is_err()
    );

    let legal_provider_mix = [copy_input(&FULL[0]), copy_input(&FULL[2])];
    assert!(import_catalog(&bytes, &legal_provider_mix, 1, &[trusted()]).is_err());

    let mixed = [copy_input(&FULL[0]), copy_input(&STRIPPED[1])];
    assert!(import_catalog(&bytes, &mixed, 1, &[trusted()]).is_err());

    let mut bad_elf = FULL[1].objects[1].to_vec();
    let last = bad_elf.len() - 1;
    bad_elf[last] ^= 1;
    let objects = [FULL[1].objects[0], bad_elf.as_slice()];
    let bad_objects = [
        copy_input(&FULL[0]),
        PackageInput {
            manifest: FULL[1].manifest,
            objects: &objects,
            provenance: FULL[1].provenance,
        },
    ];
    assert!(
        bootstrap_catalog::import(&bytes, catalog.commitment(), &bad_objects, 1, &[trusted()])
            .is_err()
    );

    let mut bad_provenance = FULL[1].provenance.to_vec();
    let last = bad_provenance.len() - 1;
    bad_provenance[last] ^= 1;
    let bad_signature = [
        copy_input(&FULL[0]),
        PackageInput {
            manifest: FULL[1].manifest,
            objects: FULL[1].objects,
            provenance: &bad_provenance,
        },
    ];
    assert!(bootstrap_catalog::import(
        &bytes,
        catalog.commitment(),
        &bad_signature,
        1,
        &[trusted()],
    )
    .is_err());
    assert!(bootstrap_catalog::import(
        &bytes,
        catalog.commitment(),
        &full_provider1,
        2,
        &[trusted()]
    )
    .is_err());
    assert!(
        bootstrap_catalog::import(&bytes, catalog.commitment(), &full_provider1, 1, &[]).is_err()
    );

    // Structurally legal choices and a matching commitment still require the real entry/variant.
    for at in [32, 34] {
        let mut wrong = bytes.clone();
        wrong[at] = 1;
        let parsed = Catalog::parse(&wrong).unwrap();
        assert!(bootstrap_catalog::import(
            &wrong,
            parsed.commitment(),
            &full_provider1,
            1,
            &[trusted()]
        )
        .is_err());
    }

    let mut bad = bytes.clone();
    let last = bad.len() - 1;
    bad[last] ^= 1;
    assert!(
        Catalog::parse(&bad).is_err()
            || import_catalog(&bad, &full_provider1, 1, &[trusted()]).is_err()
    );
}

#[test]
fn build_rejects_invalid_action_entry_executable_and_name_order() {
    let deps = graph(&FULL, 1);

    let invalid_entry = [ActionSeed {
        name: "bad-entry",
        node: 0,
        entry: u16::MAX,
        executable: 0,
    }];
    assert!(bootstrap_catalog::build(&deps, &invalid_entry).is_err());

    let invalid_executable = [ActionSeed {
        name: "bad-executable",
        node: 0,
        entry: 0,
        executable: u16::MAX,
    }];
    assert!(bootstrap_catalog::build(&deps, &invalid_executable).is_err());

    let unsorted = [
        ActionSeed {
            name: "zeta",
            node: 0,
            entry: 0,
            executable: 0,
        },
        ActionSeed {
            name: "alpha",
            node: 0,
            entry: 0,
            executable: 0,
        },
    ];
    assert!(bootstrap_catalog::build(&deps, &unsorted).is_err());
}
