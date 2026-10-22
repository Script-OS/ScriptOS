//! Current machine input through the original producer, mount and Package Entry readers.
use super::*;
use crate::package_heap_tests::{snapshot, with_native};
use packaging::bootstrap_provision::{build_image, Package};
use packaging::raw_store_image::RawStoreImageBuildSpec;
use packaging::raw_store_mount::{mount, read_page};
use shared::raw_store::*;
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};

// Remove only this test's uniquely created directory, including on an assertion unwind.
struct ImageDirectory(std::path::PathBuf);
impl Drop for ImageDirectory {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

fn image_ref(
    file: &mut File,
    mounted: &RawStoreAdmittedGeneration<'_>,
    domain: u64,
    key: [u8; 32],
) -> Option<RawStoreWalkedRefEntry> {
    let mut lookup = match RawStoreRefLookupVerifier::new(
        mounted.current_ref_tree_closure().unwrap(),
        domain,
        key,
        mounted.anchor().committed_capacity_bytes,
    ) {
        Ok(lookup) => lookup,
        Err(RawStoreFormatError::TreeLookupNotFound) => return None,
        Err(error) => panic!("admitted Ref lookup failed: {error:?}"),
    };
    while let Some(request) = lookup.next_request().unwrap() {
        match lookup.consume(&read_page(file, request.offset()).unwrap()) {
            Ok(Some(reference)) => return Some(reference),
            Ok(None) => {}
            Err(RawStoreFormatError::TreeLookupNotFound) => return None,
            Err(error) => panic!("admitted Ref read failed: {error:?}"),
        }
    }
    panic!("Ref lookup ended without an entry or authenticated absence")
}

#[test]
fn synthetic_consumer_catalog_uses_the_real_native_heap() {
    let machine = packaging::qemu_virt_m1_c3::manifest();
    let policy = machine.provenance_policy();
    assert_eq!(policy.epoch(), 1);
    assert_eq!(policy.keys().len(), 2);
    let mut policy_bytes = vec![0; package_record::POLICY_MAX_BYTES];
    let policy_length = policy.write_preimage_component(&mut policy_bytes).unwrap();
    policy_bytes.truncate(policy_length);
    // Keep this heap-pressure case on the retained consumer/provider fixture. The real machine
    // catalog now describes loader services and has a different package coverage contract.
    let catalog = include_bytes!("../../packaging/tests/fixtures/bootstrap/m1-consumer-catalog.bin");
    let parsed_catalog = shared::bootstrap_catalog::Catalog::parse(catalog).unwrap();
    let binding = shared::bootstrap_catalog::CatalogBinding::for_catalog(
        [0x69; 32],
        &parsed_catalog,
    )
    .unwrap();
    assert_eq!(catalog.len(), 268);
    let consumer_objects = [ANSWER_CONTRACT, CONSUMER_ELF, CONSUMER_ENTRY];
    let provider_objects: [&[u8]; 2] = [
        ANSWER_CONTRACT,
        include_bytes!("../../packaging/tests/fixtures/native-content/provider1.elf"),
    ];
    let consumer_proofs = [CONSUMER_PROVENANCE];
    let provider_proofs: [&[u8]; 1] = [include_bytes!(
        "../../packaging/tests/fixtures/native-provenance/provider1.provenance"
    )];
    let packages = [
        Package {
            manifest: CONSUMER_MANIFEST,
            objects: &consumer_objects,
            attestations: &consumer_proofs,
        },
        Package {
            manifest: include_bytes!(
                "../../packaging/tests/fixtures/native-content/provider1.manifest"
            ),
            objects: &provider_objects,
            attestations: &provider_proofs,
        },
    ];
    let directory = std::env::temp_dir().join(std::format!(
        "scriptos-machine-package-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&directory).unwrap();
    let dir = ImageDirectory(directory);
    let path = dir.0.join("normal.raw");
    // Use the same Normal namespace geometry as the original whole-machine image writer.
    let logical = machine.logical_block_bytes();
    let normal_bytes = packaging::qemu_virt_m1_c3::RAW_IMAGE_BYTES
        .checked_sub(machine.normal_block_namespace_start_lba() * u64::from(logical))
        .unwrap();
    build_image(
        RawStoreImageBuildSpec {
            output_path: &path,
            capacity_blocks: normal_bytes / u64::from(logical),
            logical_block_bytes: logical,
            store_id: binding.store_id(),
        },
        catalog,
        binding,
        &packages,
        policy,
    )
    .unwrap();
    let fresh_image_digest = blake3::hash(&std::fs::read(&path).unwrap());
    let geometry =
        RawStoreGeometry::from_blocks(normal_bytes / u64::from(logical), logical).unwrap();
    let count = ((geometry.maximum_committed_capacity_bytes() - RAW_STORE_ARENA_OFFSET)
        / RAW_STORE_SEGMENT_BYTES) as usize;
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; count];
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    {
        let admitted = mount(&mut file, geometry, &mut ledger).unwrap();
        assert_eq!(admitted.anchor().session_state, RawStoreSessionState::Open);
        let mut authoring = vec![RawStoreAllocationAuthoringPage::EMPTY; count];
        let plan = admitted.plan_boot_session(&mut authoring).unwrap();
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
    // Re-admit the persisted bytes; do not promote the in-memory proposal.
    let admitted = mount(&mut file, geometry, &mut ledger).unwrap();
    let anchor = admitted.anchor();
    assert_eq!(anchor.session_state, RawStoreSessionState::RecoveredOpen);
    assert_eq!(anchor.unclean_recovery_count, 1);
    let physical = admitted.physical_closure();
    // Exact projection used by the original RawStore service's DescribeSession owner.
    let observed = RawStoreSessionObservation::new(
        anchor.session_state,
        anchor.logical_block_bytes,
        anchor.store_id,
        geometry.live_capacity_bytes(),
        anchor.committed_capacity_bytes,
        anchor.charged_bytes,
        anchor.anchor_generation,
        anchor.session_sequence,
        anchor.clean_session_sequence,
        anchor.unclean_recovery_count,
        anchor.allocation_root_digest,
        anchor.object_root_digest,
        anchor.ref_root_digest,
        anchor.receipt_root_digest,
        physical.live_pages(),
        physical.charged_pages(),
        anchor.remaining_allocatable_bytes().unwrap(),
    )
    .unwrap();
    let domain = shared::system_boot::PACKAGE_RAW_STORE_DOMAIN;
    assert!(image_ref(
        &mut file,
        &admitted,
        domain.raw(),
        journal::journal_head_key()
    )
    .is_none());
    let object_tree = admitted.current_object_tree_closure().unwrap();
    let mut walker = RawStoreTreeClosureVerifier::new();
    walker
        .begin(
            RawStoreTreeKind::Object,
            object_tree.root_offset(),
            object_tree.root_digest(),
            anchor.committed_capacity_bytes,
        )
        .unwrap();
    let mut storage = Storage::default();
    while let Some(request) = walker.next_request().unwrap() {
        let page = read_page(&mut file, request.offset()).unwrap();
        let walked = walker.consume(&page).unwrap();
        if walked.view().level() != 0 {
            continue;
        }
        for i in 0..walked.view().entry_count() as usize {
            let object = walked.object_entry(i).unwrap();
            let claim = image_ref(
                &mut file,
                &admitted,
                domain.claim_tree_domain_raw(),
                object.object_id(),
            )
            .unwrap();
            assert_eq!(claim.object_id(), object.object_id());
            assert_eq!(claim.ref_sequence(), 1);
            let page = read_page(&mut file, object.header_offset()).unwrap();
            let header =
                RawStoreObjectHeaderView::parse(&page, anchor.committed_capacity_bytes).unwrap();
            assert_eq!(header.self_offset(), object.header_offset());
            assert_eq!(header.page_digest(), object.header_digest());
            assert_eq!(header.object_id(), object.object_id());
            assert_eq!(header.payload_bytes(), object.payload_bytes());
            assert_eq!(header.record_pages(), object.record_pages());
            let mut verifier = RawStoreObjectRecordVerifier::new(header);
            let mut bytes = Vec::new();
            while let Some(request) = verifier.next_request() {
                let page = read_page(&mut file, request.offset()).unwrap();
                verifier.consume(request.offset(), &page).unwrap();
                bytes.extend_from_slice(&page);
            }
            verifier.finish().unwrap();
            bytes.truncate(object.payload_bytes() as usize);
            assert!(storage.0.insert(object.object_id(), bytes).is_none());
        }
    }
    assert_eq!(walker.finish().unwrap(), object_tree);
    let stored_catalog = storage.0.get(&binding.object_id()).unwrap();
    assert_eq!(stored_catalog.as_slice(), catalog);
    let checked_catalog = binding
        .check_catalog(anchor.store_id, stored_catalog)
        .unwrap();
    assert_eq!(checked_catalog.action_count(), 2);
    assert_eq!(checked_catalog.forest().node_count(), 2);
    let mut script = vec![
        response(
            Request::DescribeSession {
                buffer_offset: 0,
                buffer: BUFFER,
            },
            Status::Success,
            [
                observed.anchor_generation(),
                RAW_STORE_SESSION_OBSERVATION_BYTES as u64,
            ],
            observed.to_le_bytes().to_vec(),
        ),
        response(
            Request::ReadRef {
                ref_key: words(journal::journal_head_key()),
                buffer_offset: 0,
                buffer: BUFFER,
            },
            Status::NotFound,
            [0, 0],
            vec![],
        ),
        catalog_chunk(binding, 0, stored_catalog),
    ];
    let mut winners = Vec::new();
    for i in 0..checked_catalog.forest().node_count() {
        let revision = checked_catalog.forest().node(i).unwrap().revision();
        let reference = image_ref(
            &mut file,
            &admitted,
            domain.raw(),
            journal::revision_ref_key(revision),
        )
        .unwrap();
        let record_id = reference.object_id();
        let record_bytes = storage.0.get(&record_id).unwrap();
        let record = PackageRecord::parse(record_bytes).unwrap();
        assert_eq!(record.policy_component(), policy_bytes.as_slice());
        let package = packages
            .iter()
            .find(|package| {
                PackageManifest::parse(package.manifest)
                    .unwrap()
                    .revision_digest()
                    == revision
            })
            .unwrap();
        packaging::package_record::check_native_record_current(
            &record,
            revision,
            package.objects,
            package.attestations,
            policy,
            &mut vec![0; MAX_READ_BYTES],
            |r, output| {
                let bytes = storage.0.get(&r.object_id)?;
                let source = bytes.get(r.offset as usize..r.offset as usize + r.bytes)?;
                output[..source.len()].copy_from_slice(source);
                Some((bytes.len() as u64, source.len()))
            },
        )
        .unwrap();
        script.push(ref_response(
            journal::revision_ref_key(revision),
            record_id,
            reference.ref_sequence(),
        ));
        winners.push((
            revision,
            record_id,
            record_bytes.len(),
            reference.ref_sequence(),
        ));
    }
    for (_, id, _, _) in &winners {
        let bytes = storage.0.get(id).unwrap();
        script.extend(object_chunks(*id, bytes));
        script.extend(record_mapping_responses(
            &PackageRecord::parse(bytes).unwrap(),
            &storage,
        ));
    }
    let image_digest = blake3::hash(&std::fs::read(&path).unwrap());
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, script);
    let mut history = RecoveredJournal::new();
    // SAFETY: only Copy measurements escape; all Native-owned buffers drop in this scope.
    let measured = unsafe {
        with_native(|| {
            let mut catalog_destination = vec![0; catalog.len()];
            assert_eq!(recover(&mut history, owner, &mut fake), Ok(observed));
            assert_eq!(history.head(), Ok(None));
            let verified = bind_published_catalog_with(
                binding,
                observed.store_id(),
                PROCESS,
                CLOCK,
                ENDPOINT,
                BUFFER,
                owner,
                12345,
                &mut catalog_destination,
                &mut |call| fake.run(call),
            )
            .unwrap();
            let mut destination = vec![0; package_record::MAX_BYTES];
            let mut scratch = vec![0; MAX_READ_BYTES];
            let explicit = snapshot();
            assert_eq!(
                verify_history(
                    &mut history,
                    owner,
                    &mut fake,
                    &mut destination,
                    &mut scratch
                ),
                Ok(())
            );
            let historical = snapshot();
            assert_eq!(
                verify_records(
                    &policy_bytes,
                    &verified,
                    &mut destination,
                    &mut scratch,
                    owner,
                    &mut fake
                ),
                Ok(())
            );
            assert!(fake.responses.is_empty());
            let checked = snapshot();
            drop(scratch);
            drop(destination);
            let retained = snapshot();
            drop(verified);
            drop(catalog_destination);
            [explicit, historical, checked, retained, snapshot()]
        })
    };
    std::println!("PACKAGE_MACHINE_PROVISION normal_bytes={normal_bytes} fresh_image_blake3={fresh_image_digest} recovered_image_blake3={image_digest} policy_blake3={} session={observed:?}", blake3::hash(&policy_bytes));
    for (revision, id, bytes, sequence) in &winners {
        std::println!(
            "PACKAGE_MACHINE_WINNER revision={} record={} bytes={bytes} ref_sequence={sequence}",
            blake3::Hash::from(*revision),
            blake3::Hash::from(*id)
        );
    }
    for (id, bytes) in &storage.0 {
        std::println!(
            "PACKAGE_MACHINE_RAW_OBJECT id={} bytes={}",
            blake3::Hash::from(*id),
            bytes.len()
        );
    }
    std::println!("PACKAGE_MACHINE_NATIVE_HEAP explicit={:?} historical={:?} checked={:?} retained={:?} empty={:?}",
        measured[0], measured[1], measured[2], measured[3], measured[4]);
    // Check Copy results after resetting this thread's allocator context.
    let [explicit, historical, checked, retained, empty] = measured;
    assert_eq!(explicit.live, 3);
    assert_eq!(explicit.allocations, 3);
    assert_eq!(explicit.requested, 221_804);
    assert_eq!(explicit.allocated, 229_760);
    assert_eq!(explicit.committed, 8 * 32768);
    assert_eq!(historical.allocations, explicit.allocations);
    assert_eq!(historical.committed, explicit.committed);
    assert_eq!(checked.live, 3);
    assert_eq!(checked.allocations, 53);
    // Preserve the original auxiliary allowance independently of the rebuilt ELF payload.
    assert!(checked.peak_requested <= explicit.requested + CONSUMER_ELF.len() + 2527);
    // The current 31,752-byte full ELF Vec occupies NativeHeap's 32,768-byte class. Preserve this path's own
    // auxiliary occupancy residual as an exact fixture-specific peak check.
    assert_eq!(
        checked.peak_allocated,
        explicit.allocated + 32_768 + 2_688
    );
    assert_eq!(checked.committed, explicit.committed);
    assert_eq!(checked.peak_committed, 18 * 32768);
    assert_eq!(retained.live, 1);
    assert_eq!(retained.requested, catalog.len());
    assert_eq!(retained.allocated, 384);
    assert_eq!(retained.committed, 32768);
    assert_eq!(empty.live, 0);
    assert_eq!(empty.requested, 0);
    assert_eq!(empty.allocated, 0);
    assert_eq!(empty.committed, 0);
}
