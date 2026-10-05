//! BootstrapPackageCatalog v1 over the real signed Native content corpus.
//!
//! These tests deliberately stay at the host boundary: the catalog is a checked dependency
//! projection and action seed, never a user identity, capability, AssemblyRevision, or launch
//! authority.

use packaging::bootstrap_catalog::{self, ActionSeed};
use packaging::dependency_bindings::{
    ContentBinding, ContentProvider, DependencyBindings, PackageInput,
};
use shared::bootstrap_catalog::{Catalog, CatalogBinding};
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

#[test]
fn provisioned_catalog_and_full_records_survive_actual_file_recovery() {
    use packaging::bootstrap_provision::{build_image, Package};
    use packaging::raw_store_image::RawStoreImageBuildSpec;
    use packaging::raw_store_mount::{mount, read_page};
    use shared::package_manifest::PackageManifest;
    use shared::package_record::PackageRecord;
    use shared::raw_store::*;
    use std::collections::BTreeMap;
    use std::io::{Seek, SeekFrom, Write};

    let dir = std::env::temp_dir().join(format!(
        "scriptos-catalog-provision-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("store.raw");
    let spec = || RawStoreImageBuildSpec {
        output_path: &path,
        capacity_blocks: RAW_STORE_MINIMUM_CAPACITY_BYTES / 512,
        logical_block_bytes: 512,
        store_id: [0x69; 32],
    };
    let catalog_bytes = build_catalog(1);
    let catalog = Catalog::parse(&catalog_bytes).unwrap();
    let binding = CatalogBinding::for_catalog([0x69; 32], &catalog).unwrap();
    let mut consumer_proofs = vec![FULL[0].provenance, evidence!("second-consumer.provenance")];
    consumer_proofs.sort();
    let provider_proofs = [FULL[1].provenance];
    let packages = [
        Package {
            manifest: FULL[0].manifest,
            objects: FULL[0].objects,
            attestations: &consumer_proofs,
        },
        Package {
            manifest: FULL[1].manifest,
            objects: FULL[1].objects,
            attestations: &provider_proofs,
        },
    ];
    let base = packaging::qemu_virt_m1_c3::manifest();
    let keys = [trusted()];
    let machine = shared::machine_generation::MachineGenerationManifest::new(
        base.machine_policy_epoch(),
        base.boot_resource(),
        base.block_resource_digest(),
        base.logical_block_bytes(),
        base.control_pages(),
        base.slots(),
        base.kernel_bootstrap_profile()
            .expect("the canonical machine manifest has a single-kernel placement"),
        base.kernel_device_aperture(),
        base.candidate_attempt_ceiling(),
        base.trusted_keys(),
        1,
        &keys,
        base.boot_service_set_policy()
            .expect("the canonical machine manifest has a single-kernel C4 profile"),
        packaging::qemu_virt_m1_c3::bootstrap_catalog_binding(),
    )
    .unwrap();
    let policy = machine.provenance_policy();
    let revoked_keys: Vec<_> = base
        .provenance_policy()
        .keys()
        .iter()
        .copied()
        .filter(|key| key.key_id() != trusted().key_id())
        .collect();
    let revoked = shared::machine_generation::MachineGenerationManifest::new(
        base.machine_policy_epoch(),
        base.boot_resource(),
        base.block_resource_digest(),
        base.logical_block_bytes(),
        base.control_pages(),
        base.slots(),
        base.kernel_bootstrap_profile()
            .expect("the canonical machine manifest has a single-kernel placement"),
        base.kernel_device_aperture(),
        base.candidate_attempt_ceiling(),
        base.trusted_keys(),
        1,
        &revoked_keys,
        base.boot_service_set_policy()
            .expect("the canonical machine manifest has a single-kernel C4 profile"),
        binding,
    )
    .unwrap();
    assert!(build_image(
        spec(),
        &catalog_bytes,
        binding,
        &packages,
        revoked.provenance_policy()
    )
    .is_err());
    assert!(!path.exists());
    let mut wrong_store = binding.store_id();
    wrong_store[0] ^= 1;
    let wrong_store = CatalogBinding::new(
        wrong_store,
        binding.object_id(),
        binding.byte_length(),
        binding.commitment(),
    )
    .unwrap();
    assert!(matches!(
        build_image(spec(), &catalog_bytes, wrong_store, &packages, policy),
        Err(packaging::bootstrap_provision::Error::Catalog(
            packaging::bootstrap_catalog::Error::Wire(shared::bootstrap_catalog::Error::Binding)
        ))
    ));
    assert!(!path.exists());

    let mut wrong_object = binding.object_id();
    wrong_object[0] ^= 1;
    let wrong_object = CatalogBinding::new(
        binding.store_id(),
        wrong_object,
        binding.byte_length(),
        binding.commitment(),
    )
    .unwrap();
    assert!(matches!(
        build_image(spec(), &catalog_bytes, wrong_object, &packages, policy),
        Err(packaging::bootstrap_provision::Error::Catalog(
            packaging::bootstrap_catalog::Error::Wire(shared::bootstrap_catalog::Error::Binding)
        ))
    ));
    assert!(!path.exists());

    let wrong_length = CatalogBinding::new(
        binding.store_id(),
        binding.object_id(),
        binding.byte_length() + 1,
        binding.commitment(),
    )
    .unwrap();
    assert!(matches!(
        build_image(spec(), &catalog_bytes, wrong_length, &packages, policy),
        Err(packaging::bootstrap_provision::Error::Catalog(
            packaging::bootstrap_catalog::Error::Wire(shared::bootstrap_catalog::Error::Binding)
        ))
    ));
    assert!(!path.exists());

    let mut wrong_commitment = binding.commitment();
    wrong_commitment[0] ^= 1;
    let wrong_commitment = CatalogBinding::new(
        binding.store_id(),
        binding.object_id(),
        binding.byte_length(),
        wrong_commitment,
    )
    .unwrap();
    assert!(matches!(
        build_image(spec(), &catalog_bytes, wrong_commitment, &packages, policy),
        Err(packaging::bootstrap_provision::Error::Catalog(
            packaging::bootstrap_catalog::Error::Wire(shared::bootstrap_catalog::Error::Binding)
        ))
    ));
    assert!(!path.exists());
    // Valid first proof must not hide an invalid additional attestation.
    let mut bad_proof = consumer_proofs[1].to_vec();
    let last = bad_proof.len() - 1;
    bad_proof[last] ^= 1;
    let mut bad_proofs = vec![consumer_proofs[0], bad_proof.as_slice()];
    bad_proofs.sort();
    let bad_packages = [
        Package {
            manifest: FULL[0].manifest,
            objects: FULL[0].objects,
            attestations: &bad_proofs,
        },
        Package {
            manifest: FULL[1].manifest,
            objects: FULL[1].objects,
            attestations: &provider_proofs,
        },
    ];
    assert!(build_image(spec(), &catalog_bytes, binding, &bad_packages, policy).is_err());
    assert!(!path.exists());
    // Independent equal-revision nodes are legal, but offline provisioning must not choose
    // between different complete records by traversal order.
    let repeated = [
        copy_input(&FULL[0]),
        copy_input(&FULL[0]),
        copy_input(&FULL[1]),
    ];
    let edges: Vec<_> = [0, 1]
        .into_iter()
        .map(|consumer| ContentBinding {
            consumer,
            slot: 9,
            provider: Some(ContentProvider {
                node: 2,
                export: 0,
                executable: Some(0),
            }),
        })
        .collect();
    let repeated_graph = DependencyBindings::check(&repeated, &edges, &[], 1, &keys).unwrap();
    let mut repeated_actions = actions();
    repeated_actions[1].node = 1;
    let repeated_bytes = bootstrap_catalog::build(&repeated_graph, &repeated_actions).unwrap();
    let repeated_catalog = Catalog::parse(&repeated_bytes).unwrap();
    let repeated_binding =
        CatalogBinding::for_catalog(binding.store_id(), &repeated_catalog).unwrap();
    let singleton_proof = [FULL[0].provenance];
    let conflicting = [
        Package {
            manifest: FULL[0].manifest,
            objects: FULL[0].objects,
            attestations: &consumer_proofs,
        },
        Package {
            manifest: FULL[0].manifest,
            objects: FULL[0].objects,
            attestations: &singleton_proof,
        },
        Package {
            manifest: FULL[1].manifest,
            objects: FULL[1].objects,
            attestations: &provider_proofs,
        },
    ];
    assert!(matches!(
        build_image(
            spec(),
            &repeated_bytes,
            repeated_binding,
            &conflicting,
            policy
        ),
        Err(packaging::bootstrap_provision::Error::ConflictingRecord)
    ));
    assert!(!path.exists());
    build_image(spec(), &catalog_bytes, binding, &packages, policy).unwrap();
    assert_ne!(binding.object_id(), binding.commitment());
    let geometry = RawStoreGeometry::from_blocks(spec().capacity_blocks, 512).unwrap();
    let count = ((geometry.maximum_committed_capacity_bytes() - RAW_STORE_ARENA_OFFSET)
        / RAW_STORE_SEGMENT_BYTES) as usize;
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; count];
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    for recovered in [false, true] {
        let admitted = mount(&mut file, geometry, &mut ledger).unwrap();
        assert_eq!(
            admitted.anchor().session_state,
            if recovered {
                RawStoreSessionState::RecoveredOpen
            } else {
                RawStoreSessionState::Open
            }
        );
        assert_eq!(
            admitted.anchor().unclean_recovery_count,
            u64::from(recovered)
        );
        let object_tree = admitted.current_object_tree_closure().unwrap();
        let ref_tree = admitted.current_ref_tree_closure().unwrap();
        let capacity = admitted.anchor().committed_capacity_bytes;
        let mut walker = RawStoreTreeClosureVerifier::new();
        walker
            .begin(
                RawStoreTreeKind::Object,
                object_tree.root_offset(),
                object_tree.root_digest(),
                capacity,
            )
            .unwrap();
        let mut raw = BTreeMap::new();
        while let Some(request) = walker.next_request().unwrap() {
            let page = read_page(&mut file, request.offset()).unwrap();
            let walked = walker.consume(&page).unwrap();
            if walked.view().level() != 0 {
                continue;
            }
            for i in 0..walked.view().entry_count() as usize {
                let object = walked.object_entry(i).unwrap();
                let mut claim = RawStoreRefLookupVerifier::new(
                    ref_tree,
                    shared::system_boot::PACKAGE_RAW_STORE_DOMAIN.claim_tree_domain_raw(),
                    object.object_id(),
                    capacity,
                )
                .unwrap();
                let mut found = false;
                while let Some(request) = claim.next_request().unwrap() {
                    if let Some(entry) = claim
                        .consume(&read_page(&mut file, request.offset()).unwrap())
                        .unwrap()
                    {
                        assert_eq!(entry.object_id(), object.object_id());
                        assert_eq!(entry.ref_sequence(), 1);
                        assert!(!found);
                        found = true;
                    }
                }
                assert!(found);
                let page = read_page(&mut file, object.header_offset()).unwrap();
                let header = RawStoreObjectHeaderView::parse(&page, capacity).unwrap();
                assert_eq!(header.page_digest(), object.header_digest());
                assert_eq!(header.object_id(), object.object_id());
                let mut verifier = RawStoreObjectRecordVerifier::new(header);
                let mut bytes = Vec::new();
                while let Some(request) = verifier.next_request() {
                    let page = read_page(&mut file, request.offset()).unwrap();
                    verifier.consume(request.offset(), &page).unwrap();
                    bytes.extend_from_slice(&page);
                }
                verifier.finish().unwrap();
                bytes.truncate(object.payload_bytes() as usize);
                assert!(raw.insert(object.object_id(), bytes).is_none());
            }
        }
        assert_eq!(walker.finish().unwrap(), object_tree);
        let stored_catalog = raw.get(&binding.object_id()).unwrap();
        assert_eq!(stored_catalog, &catalog_bytes);
        let checked_catalog = binding
            .check_catalog(admitted.anchor().store_id, stored_catalog)
            .unwrap();
        let imported = bootstrap_catalog::import(
            checked_catalog.as_bytes(),
            binding.commitment(),
            &full_provider1(),
            policy.epoch(),
            policy.keys(),
        )
        .unwrap();
        assert_eq!(
            imported
                .native_code_closure(0, 0, 0)
                .unwrap()
                .members()
                .len(),
            2
        );
        for package in &packages {
            let revision = PackageManifest::parse(package.manifest)
                .unwrap()
                .revision_digest();
            let mut lookup = RawStoreRefLookupVerifier::new(
                ref_tree,
                1,
                shared::package_publication::revision_ref_key(revision),
                capacity,
            )
            .unwrap();
            let mut record_id = None;
            while let Some(request) = lookup.next_request().unwrap() {
                if let Some(reference) = lookup
                    .consume(&read_page(&mut file, request.offset()).unwrap())
                    .unwrap()
                {
                    assert!(reference.ref_sequence() > 1);
                    record_id = Some(reference.object_id());
                }
            }
            let record = PackageRecord::parse(raw.get(&record_id.unwrap()).unwrap()).unwrap();
            assert_eq!(
                record.attestation_count() as usize,
                package.attestations.len()
            );
            packaging::package_record::check_native_record_current(
                &record,
                revision,
                package.objects,
                package.attestations,
                policy,
                &mut vec![0; shared::package_object_storage::MAX_READ_BYTES],
                |r, output| {
                    let bytes = raw.get(&r.object_id)?;
                    let source = bytes.get(r.offset as usize..r.offset as usize + r.bytes)?;
                    output[..source.len()].copy_from_slice(source);
                    Some((bytes.len() as u64, source.len()))
                },
            )
            .unwrap();
        }
        if !recovered {
            let mut scratch = vec![RawStoreAllocationAuthoringPage::EMPTY; count];
            let plan = admitted.plan_boot_session(&mut scratch).unwrap();
            assert_eq!(plan.operation(), RawStoreTransactionOperation::RecoverOpen);
            let mut page = [0; RAW_STORE_PAGE_BYTES];
            for i in 0..plan.write_set_page_count() {
                let authored = plan.render_write_set_page(i, &mut page).unwrap();
                file.seek(SeekFrom::Start(authored.offset())).unwrap();
                file.write_all(&page).unwrap();
            }
            plan.render_transaction_page(&mut page).unwrap();
            file.seek(SeekFrom::Start(plan.transaction_offset()))
                .unwrap();
            file.write_all(&page).unwrap();
            file.sync_all().unwrap();
            plan.render_inactive_anchor_page(&mut page).unwrap();
            file.seek(SeekFrom::Start(plan.inactive_anchor_offset()))
                .unwrap();
            file.write_all(&page).unwrap();
            file.sync_all().unwrap();
        }
    }
    drop(file);
    std::fs::remove_dir_all(dir).unwrap();
}
