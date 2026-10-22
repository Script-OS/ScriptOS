//! Durable RawStore COW image backing for the Package recovery gates. The service IPC remains the
//! existing typed `Fake`; every ReadRef and ReadObjectRange reply is re-derived from a freshly
//! mounted image and its authenticated ref/object/claim closures.

use super::*;
use packaging::raw_store_image::{build_raw_store_image, RawStoreImageBuildSpec};
use shared::raw_store::{RawStoreAdmittedGeneration, RawStoreDomainId, RawStoreSegmentPageLedger};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

#[path = "../../packaging/tests/support/raw_store_mount.rs"]
mod raw_store_mount;
#[path = "../../packaging/tests/support/raw_store_observe.rs"]
mod raw_store_observe;
#[path = "../../packaging/tests/support/raw_store_write.rs"]
mod raw_store_write;

const DURABLE_STORE: [u8; 32] = STORE;
const RAW_CAPACITY: u64 = RAW_STORE_MINIMUM_CAPACITY_BYTES;
const RAW_SEGMENTS: usize =
    ((RAW_CAPACITY - shared::raw_store::RAW_STORE_ARENA_OFFSET) / RAW_STORE_SEGMENT_BYTES) as usize;
const PROVIDER1_MANIFEST: &[u8] =
    include_bytes!("../../packaging/tests/fixtures/native-content/provider1.manifest");
const PROVIDER1_ELF: &[u8] =
    include_bytes!("../../packaging/tests/fixtures/native-content/provider1.elf");
const PROVIDER1_PROVENANCE: &[u8] =
    include_bytes!("../../packaging/tests/fixtures/native-provenance/provider1.provenance");
static NEXT_IMAGE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn package_domain() -> RawStoreDomainId {
    shared::system_boot::PACKAGE_RAW_STORE_DOMAIN
}

fn new_image() -> Vec<u8> {
    let sequence = NEXT_IMAGE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let path: PathBuf = std::env::temp_dir().join(std::format!(
        "scriptos-package-history-{}-{}-{}.raw",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        sequence,
    ));
    build_raw_store_image(RawStoreImageBuildSpec {
        output_path: &path,
        capacity_blocks: RAW_CAPACITY / 512,
        logical_block_bytes: 512,
        store_id: DURABLE_STORE,
    })
    .unwrap();
    let image = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    image
}

fn apply(image: &mut Vec<u8>, events: Vec<raw_store_write::Event>) {
    let next = raw_store_observe::complete(image, &events);
    *image = next;
}

fn current_ref(image: &[u8], key: [u8; 32]) -> Option<([u8; 32], u64)> {
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; RAW_SEGMENTS];
    let mounted = raw_store_mount::mount(image, &mut ledger).unwrap();
    raw_store_write::lookup_ref(image, &mounted, package_domain().raw(), key)
        .map(|entry| (entry.object_id(), entry.ref_sequence()))
}

fn persist_object(image: &mut Vec<u8>, bytes: &[u8]) {
    let events = raw_store_write::put(image, package_domain(), bytes);
    apply(image, events);
}

fn persist_ref(
    image: &mut Vec<u8>,
    key: [u8; 32],
    expected: Option<([u8; 32], u64)>,
    value: &[u8],
) {
    let id = raw_id(value);
    let events = raw_store_write::cas(image, package_domain(), key, expected, id);
    apply(image, events);
}

fn record_storage_from_image(
    expected: &Storage,
    image: &[u8],
    mounted: &RawStoreAdmittedGeneration<'_>,
) -> Storage {
    let mut storage = Storage::default();
    for id in expected.0.keys() {
        if raw_store_write::lookup_ref(
            image,
            mounted,
            package_domain().claim_tree_domain_raw(),
            *id,
        )
        .is_some()
        {
            let bytes = raw_store_observe::claimed_bytes(image, mounted, package_domain(), *id);
            assert_eq!(raw_id(&bytes), *id);
            storage.0.insert(*id, bytes);
        }
    }
    storage
}

fn bytes_from_words(words: [u64; 4]) -> [u8; 32] {
    core::array::from_fn(|i| words[i / 8].to_le_bytes()[i % 8])
}

fn session_from_mount(
    image: &[u8],
    mounted: &RawStoreAdmittedGeneration<'_>,
) -> RawStoreSessionObservation {
    let anchor = mounted.anchor();
    let pages = anchor.charged_bytes / RAW_STORE_PAGE_BYTES as u64;
    RawStoreSessionObservation::new(
        anchor.session_state,
        anchor.logical_block_bytes,
        anchor.store_id,
        image.len() as u64,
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
        pages,
        pages,
        anchor.remaining_allocatable_bytes().unwrap(),
    )
    .expect("mounted anchor yields a valid session observation")
}

/// Convert the existing request-exact Package script into responses read from this mounted raw
/// image. A missing physical claim is an explicit provider NotFound, never a missing script row.
fn image_backed_responses(
    image: &[u8],
    mounted: &RawStoreAdmittedGeneration<'_>,
    scripted: Vec<Response>,
) -> Vec<Response> {
    scripted
        .into_iter()
        .map(|planned| match planned.request {
            Request::DescribeSession { .. } => response(
                planned.request,
                Status::Success,
                [
                    mounted.anchor().anchor_generation,
                    RAW_STORE_SESSION_OBSERVATION_BYTES as u64,
                ],
                session_from_mount(image, mounted).to_le_bytes().to_vec(),
            ),
            Request::ReadRef { ref_key, .. } => {
                let key = bytes_from_words(ref_key);
                match raw_store_write::lookup_ref(image, mounted, package_domain().raw(), key) {
                    Some(reference) => {
                        ref_response(key, reference.object_id(), reference.ref_sequence())
                    }
                    None => response(planned.request, Status::NotFound, [0, 0], vec![]),
                }
            }
            Request::ReadObjectRange {
                object_id,
                object_offset,
                requested_bytes,
                ..
            } => {
                let id = bytes_from_words(object_id);
                let request = planned.request;
                if raw_store_write::lookup_ref(
                    image,
                    mounted,
                    package_domain().claim_tree_domain_raw(),
                    id,
                )
                .is_none()
                {
                    return response(request, Status::NotFound, [0, 0], vec![]);
                }
                let bytes = raw_store_observe::claimed_bytes(image, mounted, package_domain(), id);
                let start = usize::try_from(object_offset).unwrap();
                let copied = if start >= bytes.len() {
                    0
                } else {
                    core::cmp::min(requested_bytes as usize, bytes.len() - start)
                };
                response(
                    request,
                    Status::Success,
                    [bytes.len() as u64, copied as u64],
                    bytes[start..start + copied].to_vec(),
                )
            }
            other => panic!("unexpected scripted raw-store request: {other:?}"),
        })
        .collect()
}

fn package_read_script(
    image: &[u8],
    mounted: &RawStoreAdmittedGeneration<'_>,
    records: &[(&[u8], &Storage)],
) -> Vec<Response> {
    let mut responses = Vec::new();
    for (record, expected_storage) in records {
        let id = raw_id(record);
        let actual_root = raw_store_observe::claimed_bytes(image, mounted, package_domain(), id);
        assert_eq!(actual_root.as_slice(), *record);
        responses.extend(object_chunks(id, &actual_root));
        let parsed = PackageRecord::parse(record).unwrap();
        let storage = record_storage_from_image(expected_storage, image, mounted);
        responses.extend(record_mapping_responses(&parsed, &storage));
    }
    responses
}

fn catalog_b_record(policy: &[u8]) -> (Vec<u8>, Storage) {
    let manifest = PackageManifest::parse(PROVIDER1_MANIFEST).unwrap();
    let objects = native_content_objects(&manifest, Some(PROVIDER1_ELF));
    assert_eq!(objects.len(), manifest.counts()[0]);
    native_record_with(
        policy,
        PROVIDER1_MANIFEST,
        &objects,
        PROVIDER1_PROVENANCE,
        1,
    )
}

fn set_up_durable_state(
    missing_history_fragment: bool,
) -> (Vec<u8>, Vec<Vec<u8>>, Vec<u8>, [u8; 32]) {
    let policy = fixture_policy_preimage();
    let (historical_a, storage_a) = native_record(&policy, 1);
    let (existing_candidate, storage_existing) = native_record(&alternate_policy_preimage(), 1);
    let (current_b, storage_b) = catalog_b_record(&policy);
    let historical_id = raw_id(&historical_a);
    let existing_id = raw_id(&existing_candidate);
    let current_b_id = raw_id(&current_b);
    let revision_a = PackageRecord::parse(&historical_a)
        .unwrap()
        .manifest()
        .revision_digest();
    let revision_b = PackageRecord::parse(&current_b)
        .unwrap()
        .manifest()
        .revision_digest();
    assert_ne!(revision_a, revision_b);
    let catalog_b = catalog_with_revision(revision_b);
    let catalog_binding =
        CatalogBinding::for_catalog(DURABLE_STORE, &Catalog::parse(&catalog_b).unwrap()).unwrap();

    let mut image = new_image();
    let boot_events = raw_store_write::boot(&image);
    apply(&mut image, boot_events);
    let mut objects = BTreeMap::<[u8; 32], Vec<u8>>::new();
    for (record, storage) in [
        (&historical_a, &storage_a),
        (&existing_candidate, &storage_existing),
        (&current_b, &storage_b),
    ] {
        objects.insert(raw_id(record), record.clone());
        objects.extend(storage.0.iter().map(|(id, bytes)| (*id, bytes.clone())));
    }
    objects.insert(catalog_binding.object_id(), catalog_b.clone());
    let absent_history_fragment = raw_id(CONSUMER_ELF);
    for (id, bytes) in objects {
        if missing_history_fragment && id == absent_history_fragment {
            continue;
        }
        persist_object(&mut image, &bytes);
    }

    // Current Catalog B is independently complete and points at a different package revision.
    persist_ref(&mut image, revision_ref_key(revision_b), None, &current_b);
    let revision_a_key = revision_ref_key(revision_a);
    persist_ref(&mut image, revision_a_key, None, &historical_a);
    let index_a = current_ref(&image, revision_a_key).unwrap();

    // Publish historical A, then an Existing result for a distinct immutable candidate at the
    // same revision. Head and revision sequence values come from the actual mounted Ref entries.
    let prepare_a = current_prepare(historical_id, revision_a, historical_a.len() as u64)
        .into_iter()
        .next()
        .unwrap();
    persist_object(&mut image, &prepare_a);
    persist_ref(&mut image, journal::journal_head_key(), None, &prepare_a);
    let published_a = journal_bytes(&journal::RecordInput {
        phase: journal::Phase::Published,
        sequence: 2,
        previous: raw_id(&prepare_a),
        store_id: DURABLE_STORE,
        caller: journal::Caller::BootServiceSet { role: 10 },
        operation_token: [0x72; 32],
        candidate_record: historical_id,
        package_revision: revision_a,
        candidate_bytes: historical_a.len() as u64,
        observed_winner: [0; 32],
        observed_winner_sequence: 0,
        publication_sequence: index_a.1,
    });
    persist_object(&mut image, &published_a);
    let head_a = current_ref(&image, journal::journal_head_key()).unwrap();
    let published_head_events = raw_store_write::cas(
        &image,
        package_domain(),
        journal::journal_head_key(),
        Some(head_a),
        raw_id(&published_a),
    );
    apply(&mut image, published_head_events);

    let prepare_existing = journal_bytes(&journal::RecordInput {
        phase: journal::Phase::Prepare,
        sequence: 3,
        previous: raw_id(&published_a),
        store_id: DURABLE_STORE,
        caller: journal::Caller::BootServiceSet { role: 10 },
        operation_token: [0x73; 32],
        candidate_record: existing_id,
        package_revision: revision_a,
        candidate_bytes: existing_candidate.len() as u64,
        observed_winner: historical_id,
        observed_winner_sequence: index_a.1,
        publication_sequence: 0,
    });
    persist_object(&mut image, &prepare_existing);
    let old_head = current_ref(&image, journal::journal_head_key()).unwrap();
    persist_ref(
        &mut image,
        journal::journal_head_key(),
        Some(old_head),
        &prepare_existing,
    );
    let terminal_existing = journal_bytes(&journal::RecordInput {
        phase: journal::Phase::Existing,
        sequence: 4,
        previous: raw_id(&prepare_existing),
        store_id: DURABLE_STORE,
        caller: journal::Caller::BootServiceSet { role: 10 },
        operation_token: [0x73; 32],
        candidate_record: existing_id,
        package_revision: revision_a,
        candidate_bytes: existing_candidate.len() as u64,
        observed_winner: historical_id,
        observed_winner_sequence: index_a.1,
        publication_sequence: index_a.1,
    });
    persist_object(&mut image, &terminal_existing);
    let old_head = current_ref(&image, journal::journal_head_key()).unwrap();
    persist_ref(
        &mut image,
        journal::journal_head_key(),
        Some(old_head),
        &terminal_existing,
    );

    let rows = vec![prepare_a, published_a, prepare_existing, terminal_existing];
    (image, rows, catalog_b, current_b_id)
}

fn verify_catalog_b_from_image(
    image: &[u8],
    catalog_bytes: &[u8],
    current_b_id: [u8; 32],
    current_b: &[u8],
    storage_b: &Storage,
    policy: &[u8],
) -> [u8; 32] {
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; RAW_SEGMENTS];
    let mounted = raw_store_mount::mount(image, &mut ledger).unwrap();
    let catalog = Catalog::parse(catalog_bytes).unwrap();
    let revision_b = catalog.forest().node(0).unwrap().revision();
    let expected = CatalogBinding::for_catalog(DURABLE_STORE, &catalog).unwrap();
    let index_b = raw_store_write::lookup_ref(
        image,
        &mounted,
        package_domain().raw(),
        revision_ref_key(revision_b),
    )
    .unwrap();
    assert_eq!(index_b.object_id(), current_b_id);
    let mut scripted = vec![catalog_chunk(expected, 0, catalog_bytes)];
    scripted.push(ref_response(
        revision_ref_key(revision_b),
        index_b.object_id(),
        index_b.ref_sequence(),
    ));
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, image_backed_responses(image, &mounted, scripted));
    let mut catalog_destination = vec![0; catalog_bytes.len()];
    let verified_catalog =
        bind_catalog(expected, &mut catalog_destination, owner, &mut fake).unwrap();
    let current_reads = package_read_script(image, &mounted, &[(current_b, storage_b)]);
    fake.responses = image_backed_responses(image, &mounted, current_reads).into();
    let mut destination = vec![0; package_record::MAX_BYTES];
    let mut scratch = vec![0; MAX_READ_BYTES];
    assert_eq!(
        unsafe {
            verify_winner_records_with(
                policy,
                &verified_catalog,
                PROCESS,
                CLOCK,
                ENDPOINT,
                BUFFER,
                owner,
                12345,
                &mut destination,
                &mut scratch,
                &mut |call| fake.run(call),
            )
        },
        Ok(())
    );
    assert!(
        fake.responses.is_empty(),
        "unconsumed durable service request: {:?}",
        fake.responses.front().map(|response| response.request)
    );
    assert!(verified_catalog
        .publications()
        .iter()
        .any(|p| p.revision == revision_b));
    revision_b
}

fn verify_history_from_image(
    image: &[u8],
    rows: &[Vec<u8>],
    historical_a: &[u8],
    storage_a: &Storage,
    existing_candidate: &[u8],
) -> (
    Result<(), WinnerRecordError>,
    Result<RawStoreSessionObservation, Error<ReadError>>,
) {
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; RAW_SEGMENTS];
    let mounted = raw_store_mount::mount(image, &mut ledger).unwrap();
    let revision = PackageRecord::parse(historical_a)
        .unwrap()
        .manifest()
        .revision_digest();
    let current_index = raw_store_write::lookup_ref(
        image,
        &mounted,
        package_domain().raw(),
        revision_ref_key(revision),
    )
    .unwrap();
    assert_eq!(current_index.object_id(), raw_id(historical_a));
    let historical_id = raw_id(historical_a);
    let historical_bytes =
        raw_store_observe::claimed_bytes(image, &mounted, package_domain(), historical_id);
    assert_eq!(historical_bytes, historical_a);
    let historical_record = PackageRecord::parse(historical_a).unwrap();
    let actual_storage_a = record_storage_from_image(storage_a, image, &mounted);
    let existing_id = raw_id(existing_candidate);
    let existing_bytes =
        raw_store_observe::claimed_bytes(image, &mounted, package_domain(), existing_id);
    assert_eq!(existing_bytes, existing_candidate);
    // Recovery stores history newest-first. The current Existing result reads its exact
    // candidate and then A's winner closure; the older Published A result follows it.
    let mut later = object_chunks(existing_id, &existing_bytes);
    later.extend(object_chunks(historical_id, &historical_bytes));
    later.extend(record_mapping_responses(
        &historical_record,
        &actual_storage_a,
    ));
    later.extend(object_chunks(historical_id, &historical_bytes));
    later.extend(record_mapping_responses(
        &historical_record,
        &actual_storage_a,
    ));
    let planned = history_script(
        rows,
        current_ref(image, journal::journal_head_key()).unwrap().1,
        Some((current_index.object_id(), current_index.ref_sequence())),
        later,
    );
    let responses = image_backed_responses(image, &mounted, planned);
    let mut page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
    let owner = page.0.as_mut_ptr();
    let mut fake = Fake::new(owner, responses);
    let mut history = RecoveredJournal::new();
    let recovered = recover(&mut history, owner, &mut fake);
    if recovered.is_err() {
        return (Err(WinnerRecordError::Read(Error::NotRecovered)), recovered);
    }
    let mut destination = vec![0; package_record::MAX_BYTES];
    let mut scratch = vec![0; MAX_READ_BYTES];
    let verified = unsafe {
        verify_history(
            &mut history,
            owner,
            &mut fake,
            &mut destination,
            &mut scratch,
        )
    };
    if verified.is_err() {
        assert_eq!(history.head(), Err(Error::NotRecovered));
    }
    if verified.is_ok() {
        assert!(fake.responses.is_empty());
    }
    (verified, recovered)
}

fn durable_history_later_reads(
    image: &[u8],
    mounted: &RawStoreAdmittedGeneration<'_>,
    historical_a: &[u8],
    storage_a: &Storage,
    existing_candidate: &[u8],
) -> Vec<Response> {
    let historical_id = raw_id(historical_a);
    let historical_bytes =
        raw_store_observe::claimed_bytes(image, mounted, package_domain(), historical_id);
    let historical_record = PackageRecord::parse(historical_a).unwrap();
    let actual_storage_a = record_storage_from_image(storage_a, image, mounted);
    let existing_id = raw_id(existing_candidate);
    let existing_bytes =
        raw_store_observe::claimed_bytes(image, mounted, package_domain(), existing_id);

    // Current Existing candidate, its actual A winner closure, then older Published A.
    let mut later = object_chunks(existing_id, &existing_bytes);
    later.extend(object_chunks(historical_id, &historical_bytes));
    later.extend(record_mapping_responses(
        &historical_record,
        &actual_storage_a,
    ));
    later.extend(object_chunks(historical_id, &historical_bytes));
    later.extend(record_mapping_responses(
        &historical_record,
        &actual_storage_a,
    ));
    later
}

#[test]
fn durable_history_midstream_timeout_custody_and_budget_failures_revoke_observations() {
    let policy = fixture_policy_preimage();
    let (historical_a, storage_a) = native_record(&policy, 1);
    let (existing_candidate, _) = native_record(&alternate_policy_preimage(), 1);
    let (image, rows, _, _) = set_up_durable_state(false);
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; RAW_SEGMENTS];
    let mounted = raw_store_mount::mount(&image, &mut ledger).unwrap();
    let revision = PackageRecord::parse(&historical_a)
        .unwrap()
        .manifest()
        .revision_digest();
    let index = raw_store_write::lookup_ref(
        &image,
        &mounted,
        package_domain().raw(),
        revision_ref_key(revision),
    )
    .unwrap();
    let head_sequence = current_ref(&image, journal::journal_head_key()).unwrap().1;
    for failure in [
        HistoryFailure::Timeout,
        HistoryFailure::Custody,
        HistoryFailure::Budget,
    ] {
        // Recover first from the same remounted, authenticated durable corpus. Then use a fresh
        // exact history-read script so injected faults apply only after successful recovery.
        let mut recovery_page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
        let recovery_owner = recovery_page.0.as_mut_ptr();
        let mut recovery_fake = Fake::new(
            recovery_owner,
            image_backed_responses(
                &image,
                &mounted,
                history_script(
                    &rows,
                    head_sequence,
                    Some((index.object_id(), index.ref_sequence())),
                    vec![],
                ),
            ),
        );
        let mut history = RecoveredJournal::new();
        assert!(recover(&mut history, recovery_owner, &mut recovery_fake).is_ok());

        let mut verify_page = Page([0; PACKAGE_RAW_READ_WINDOW_BYTES]);
        let verify_owner = verify_page.0.as_mut_ptr();
        let later = durable_history_later_reads(
            &image,
            &mounted,
            &historical_a,
            &storage_a,
            &existing_candidate,
        );
        let mut fake = Fake::new(
            verify_owner,
            image_backed_responses(&image, &mounted, later),
        );
        match failure {
            HistoryFailure::Timeout | HistoryFailure::Custody => {}
            HistoryFailure::Budget => {
                // Candidate root is the first read; exhaust the provider budget while fetching
                // the independent actual winner, after the candidate has already succeeded.
                let request = fake.responses[1].request;
                fake.responses[1] = response(request, Status::ResourceExhausted, [0, 0], vec![]);
            }
        }
        let mut destination = vec![0; package_record::MAX_BYTES];
        let mut scratch = vec![0; MAX_READ_BYTES];
        let mut starts = 0;
        let mut execute = |call| {
            // Inject lifecycle failures on the second raw IPC request so the exact candidate
            // read has succeeded and history verification is demonstrably in progress.
            let result = unsafe { fake.run(call) };
            if fake.events.last() == Some(&Start) {
                starts += 1;
                if starts == 2 {
                    match failure {
                        HistoryFailure::Timeout => fake.fail(Wait, KernelStatus::DeadlineExceeded),
                        HistoryFailure::Custody => fake.fail(Take, KernelStatus::WrongState),
                        HistoryFailure::Budget => {}
                    }
                }
            }
            result
        };
        let result = unsafe {
            verify_history_records_with(
                &mut history,
                PROCESS,
                CLOCK,
                ENDPOINT,
                BUFFER,
                verify_owner,
                12345,
                &mut destination,
                &mut scratch,
                &mut execute,
            )
        };
        drop(execute);
        assert!(
            result.is_err(),
            "{failure:?} must stop historical admission"
        );
        assert_eq!(starts, 2, "{failure:?} must fail on the second raw request");
        assert_eq!(history.head(), Err(Error::NotRecovered));
        assert!(
            !fake.responses.is_empty(),
            "{failure:?} must not advance to the remaining historical reads"
        );
        assert_eq!(fake.events.last(), Some(&Close));
        match failure {
            HistoryFailure::Timeout => {
                assert_eq!(
                    result,
                    Err(WinnerRecordError::Read(Error::Source(ReadError::Kernel(
                        KernelCallError::Kernel(KernelStatus::DeadlineExceeded)
                    ))))
                );
                assert!(fake.events.ends_with(&[
                    Clock,
                    Snapshot,
                    Start,
                    SnapshotClose,
                    Wait,
                    Cancel,
                    Clock,
                    Wait,
                    Take,
                    Close,
                ]));
            }
            HistoryFailure::Custody => {
                assert_eq!(
                    result,
                    Err(WinnerRecordError::Read(Error::Source(ReadError::Kernel(
                        KernelCallError::NonCanonicalSuccess
                    ))))
                );
                assert!(fake.events.ends_with(&[Wait, Take, Close]));
            }
            HistoryFailure::Budget => {
                assert_eq!(
                    result,
                    Err(WinnerRecordError::Read(Error::Source(ReadError::Provider(
                        Status::ResourceExhausted
                    ))))
                );
                assert!(fake.events.ends_with(&[Wait, Take, Close]));
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistoryFailure {
    Timeout,
    Custody,
    Budget,
}

#[test]
fn durable_non_catalog_published_existing_and_missing_claim_recovery() {
    let policy = fixture_policy_preimage();
    let (historical_a, storage_a) = native_record(&policy, 1);
    let (existing_candidate, _) = native_record(&alternate_policy_preimage(), 1);
    let (current_b, storage_b) = catalog_b_record(&policy);

    // Positive corpus: independent current Catalog B is durably bound and its complete Native
    // winner passes current trust/profile, while historical A is outside B and Published A plus
    // Existing(A2 -> A) still recover from authenticated raw refs and claimed record closures.
    let (image, rows, catalog_b, current_b_id) = set_up_durable_state(false);
    let revision_b = verify_catalog_b_from_image(
        &image,
        &catalog_b,
        current_b_id,
        &current_b,
        &storage_b,
        &policy,
    );
    let revision_a = PackageRecord::parse(&historical_a)
        .unwrap()
        .manifest()
        .revision_digest();
    assert_ne!(revision_a, revision_b);
    let (verified, recovered) = verify_history_from_image(
        &image,
        &rows,
        &historical_a,
        &storage_a,
        &existing_candidate,
    );
    assert_eq!(recovered, Ok(session_from_completed_image(&image)));
    assert_eq!(verified, Ok(()));
    drop(image);

    // Negative corpus: retain the same complete independent B while omitting A's Native ELF
    // claim. Recovery itself remains honest, but the original A history closure fails NotFound
    // and invalidates both the first and a subsequent recovered observation.
    let (image, rows, catalog_b, current_b_id) = set_up_durable_state(true);
    verify_catalog_b_from_image(
        &image,
        &catalog_b,
        current_b_id,
        &current_b,
        &storage_b,
        &policy,
    );
    for _ in 0..2 {
        let (verified, recovered) = verify_history_from_image(
            &image,
            &rows,
            &historical_a,
            &storage_a,
            &existing_candidate,
        );
        assert!(recovered.is_ok());
        assert_eq!(
            verified,
            Err(WinnerRecordError::Read(Error::Source(ReadError::Provider(
                Status::NotFound
            ))))
        );
    }
}

fn session_from_completed_image(image: &[u8]) -> RawStoreSessionObservation {
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; RAW_SEGMENTS];
    let mounted = raw_store_mount::mount(image, &mut ledger).unwrap();
    session_from_mount(image, &mounted)
}
