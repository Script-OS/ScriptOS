//! Raw page/anchor recovery corpus. This uses the original raw COW plans and mount verifiers;
//! it does not run the target Endpoint service or claim a C4 root/admission has been installed.
use std::collections::BTreeMap;

use packaging::package_publication::{check_candidate_binding, inspect_operation};
use packaging::package_record::{
    check_native_candidate, check_native_record_current, Error as RecordError,
};
use packaging::raw_store_image::{build_raw_store_image, RawStoreImageBuildSpec};
use shared::build_provenance::{provenance_signing_key_id, TrustedProvenanceKey};
use shared::machine_generation::{MachineGenerationManifest, ProvenanceTrustPolicy};
use shared::package_manifest::{object_hash, PackageManifest};
use shared::package_object_storage::{encode_index_page, RootDescriptor, INDEX_BYTES};
use shared::package_publication::{
    self as journal, journal_head_key, reconcile_head, revision_ref_key, Caller, JournalRecord,
    Phase, RecordInput,
};
use shared::package_record::{self, PackageRecord};
use shared::raw_store::*;

#[path = "support/raw_store_mount.rs"]
mod raw_store_mount;
#[path = "support/raw_store_observe.rs"]
mod raw_store_observe;
#[path = "support/raw_store_write.rs"]
mod raw_store_write;
use raw_store_mount::{mount, read_page};
use raw_store_observe::{complete, snapshot};
use raw_store_write::{boot, cas, lookup_object, lookup_ref, put, try_put, Event};

const STORE: [u8; 32] = [0x53; 32];
const CAPACITY: u64 = RAW_STORE_MINIMUM_CAPACITY_BYTES;
const SEGMENTS: usize = ((CAPACITY - RAW_STORE_ARENA_OFFSET) / RAW_STORE_SEGMENT_BYTES) as usize;
const CALLER: Caller = Caller::User {
    workspace: 7,
    user: 9,
};
const TOKEN: [u8; 32] = [0x31; 32];
const MANIFEST: &[u8] = include_bytes!("fixtures/native-content/consumer.manifest");
const OBJECTS: [&[u8]; 3] = [
    include_bytes!("fixtures/native-content/answer.contract"),
    include_bytes!("fixtures/native-content/consumer.elf"),
    include_bytes!("fixtures/native-content/consumer.entry-contract"),
];
const PROOF: &[u8] = include_bytes!("fixtures/native-provenance/consumer.provenance");

fn domain() -> RawStoreDomainId {
    shared::system_boot::PACKAGE_RAW_STORE_DOMAIN
}
fn raw_id(bytes: &[u8]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(bytes);
    *hash.finalize().as_bytes()
}
fn formatter() -> Vec<u8> {
    let path = std::env::temp_dir().join(format!(
        "scriptos-publication-{}-{}.raw",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    build_raw_store_image(RawStoreImageBuildSpec {
        output_path: &path,
        capacity_blocks: CAPACITY / 512,
        logical_block_bytes: 512,
        store_id: STORE,
    })
    .unwrap();
    let image = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    image
}

fn machine<'a>(
    epoch: u64,
    keys: &'a [TrustedProvenanceKey],
) -> MachineGenerationManifest<'a, 'static> {
    let base = packaging::qemu_virt_m1_c3::manifest();
    MachineGenerationManifest::new(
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
        epoch,
        keys,
        base.boot_service_set_policy()
            .expect("the canonical machine manifest has a single-kernel C4 profile"),
        packaging::qemu_virt_m1_c3::bootstrap_catalog_binding(),
    )
    .unwrap()
}
fn keys() -> [TrustedProvenanceKey; 1] {
    let public = *include_bytes!("fixtures/native-provenance/builder.pub");
    [TrustedProvenanceKey::new(provenance_signing_key_id(public), public).unwrap()]
}
struct Candidate {
    root: Vec<u8>,
    children: BTreeMap<[u8; 32], Vec<u8>>,
    revision: [u8; 32],
    proof: &'static [u8],
}
impl Candidate {
    fn new(policy: ProvenanceTrustPolicy<'_>, proof: &'static [u8]) -> Self {
        let mut children = BTreeMap::new();
        let mut mapping = |bytes: &[u8]| {
            assert!(bytes.len() as u64 <= RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES);
            let id = raw_id(bytes);
            children.insert(id, bytes.to_vec());
            let mut index = [0; INDEX_BYTES];
            encode_index_page(0, [0; 32], &[id], &mut index).unwrap();
            let head = raw_id(&index);
            children.insert(head, index.to_vec());
            RootDescriptor::new(bytes.len() as u64, object_hash(bytes), head).unwrap()
        };
        let maps: Vec<_> = OBJECTS.iter().map(|bytes| mapping(bytes)).collect();
        let evidence = mapping(proof);
        let mut policy_bytes = [0; package_record::POLICY_MAX_BYTES];
        let policy_len = policy.write_preimage_component(&mut policy_bytes).unwrap();
        let mut root = vec![0; package_record::MAX_BYTES];
        let len = package_record::encode(
            &package_record::RecordInput {
                manifest: MANIFEST,
                objects: &maps,
                policy_component: &policy_bytes[..policy_len],
                attestation_count: 1,
                provenance: evidence,
            },
            &mut root,
        )
        .unwrap();
        root.truncate(len);
        let revision = PackageManifest::parse(MANIFEST).unwrap().revision_digest();
        check_native_candidate(
            &PackageRecord::parse(&root).unwrap(),
            revision,
            &OBJECTS,
            &[proof],
            policy,
            &mut vec![0; shared::package_object_storage::MAX_READ_BYTES],
            |r, output| {
                let bytes = children.get(&r.object_id)?;
                let source = bytes.get(r.offset as usize..r.offset as usize + r.bytes)?;
                output[..source.len()].copy_from_slice(source);
                Some((bytes.len() as u64, source.len()))
            },
        )
        .unwrap();
        Self {
            root,
            children,
            revision,
            proof,
        }
    }
    fn prepare(&self) -> RecordInput {
        RecordInput {
            phase: Phase::Prepare,
            sequence: 1,
            previous: [0; 32],
            store_id: STORE,
            caller: CALLER,
            operation_token: TOKEN,
            candidate_record: raw_id(&self.root),
            package_revision: self.revision,
            candidate_bytes: self.root.len() as u64,
            observed_winner: [0; 32],
            observed_winner_sequence: 0,
            publication_sequence: 0,
        }
    }
}
fn journal_bytes(input: RecordInput) -> Vec<u8> {
    let mut bytes = vec![0; journal::BYTES];
    journal::encode(&input, &mut bytes).unwrap();
    bytes
}

fn claimed_bytes(image: &[u8], mounted: &RawStoreAdmittedGeneration<'_>, id: [u8; 32]) -> Vec<u8> {
    raw_store_observe::claimed_bytes(image, mounted, domain(), id)
}

fn observe(
    image: &[u8],
    expected_winner: &Candidate,
    policy: ProvenanceTrustPolicy<'_>,
) -> Option<Phase> {
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
    let mounted = mount(image, &mut ledger).unwrap();
    let head_ref = lookup_ref(image, &mounted, domain().raw(), journal_head_key());
    let index_ref = lookup_ref(
        image,
        &mounted,
        domain().raw(),
        revision_ref_key(expected_winner.revision),
    );
    // Both observations came through the actual closed current Ref tree, not local counters.
    let head_ref = head_ref.map(|reference| {
        let bound = mounted
            .ref_relation_closure()
            .bind_business_ref(domain(), reference)
            .unwrap();
        (bound.object_id(), bound.ref_sequence())
    });
    let index = index_ref.map(|reference| {
        let bound = mounted
            .ref_relation_closure()
            .bind_business_ref(domain(), reference)
            .unwrap();
        (bound.object_id(), bound.ref_sequence())
    });
    let mut recovered = scriptos_system_services::package_recovery::RecoveredJournal::new();
    let head = recovered
        .recover(
            STORE,
            mounted.anchor().anchor_generation,
            Ok::<_, ()>(head_ref),
            16,
            |id, output| {
                let bytes = claimed_bytes(image, &mounted, id);
                if bytes.len() != output.len() {
                    return Err(());
                }
                output.copy_from_slice(&bytes);
                Ok((bytes.len() as u64, bytes.len()))
            },
            |key| {
                Ok::<_, ()>(
                    lookup_ref(image, &mounted, domain().raw(), key).map(|reference| {
                        let bound = mounted
                            .ref_relation_closure()
                            .bind_business_ref(domain(), reference)
                            .unwrap();
                        (bound.object_id(), bound.ref_sequence())
                    }),
                )
            },
        )
        .unwrap();
    let Some(head) = head else {
        assert!(index.is_none());
        return None;
    };
    let head_bytes = claimed_bytes(image, &mounted, head.object_id);
    let head_record = JournalRecord::parse(&head_bytes).unwrap();
    let input = recovered
        .lookup(CALLER, head.record.operation_token)
        .unwrap()
        .unwrap();
    assert_eq!(head_record.input(), input);
    assert_ne!(head.ref_sequence, input.sequence);
    if input.sequence > 2 {
        let original = recovered.lookup(CALLER, TOKEN).unwrap().unwrap();
        assert_eq!(original.phase, Phase::NotPublished);
        assert_eq!(original.sequence, 2);
    }
    // The current operation candidate comes from the persisted Head, independently of the
    // expected winner fixture. In operation four this root is later.root, not the index root.
    let root = claimed_bytes(image, &mounted, input.candidate_record);
    check_candidate_binding(&head_record, &PackageRecord::parse(&root).unwrap()).unwrap();
    assert_eq!(head.index, index);
    let phase = head.observed_phase;
    assert_eq!(phase, reconcile_head(&head_record, index).unwrap());
    if matches!(phase, Phase::Published | Phase::Existing) {
        // Existing must check the actual index winner, which may differ from the candidate.
        let winner = index.unwrap().0;
        let winner_root = claimed_bytes(image, &mounted, winner);
        let winner_record = PackageRecord::parse(&winner_root).unwrap();
        if input.sequence >= 7 {
            assert_ne!(input.candidate_record, winner);
            assert!(
                check_candidate_binding(&head_record, &winner_record).is_err(),
                "an Existing winner cannot be substituted for the operation's exact candidate"
            );
        }
        assert_eq!(
            winner_record.manifest_bytes(),
            PackageRecord::parse(&root).unwrap().manifest_bytes()
        );
        assert_eq!(
            winner_record.manifest().revision_digest(),
            input.package_revision
        );
        check_winner(image, expected_winner, policy).unwrap();
    }
    Some(phase)
}

fn check_winner(
    image: &[u8],
    winner: &Candidate,
    policy: ProvenanceTrustPolicy<'_>,
) -> Result<(), RecordError> {
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
    let mounted = mount(image, &mut ledger).unwrap();
    let index = lookup_ref(
        image,
        &mounted,
        domain().raw(),
        revision_ref_key(winner.revision),
    )
    .unwrap();
    let index = mounted
        .ref_relation_closure()
        .bind_business_ref(domain(), index)
        .unwrap();
    assert!(index.ref_sequence() <= mounted.anchor().anchor_generation);
    assert_eq!(
        index.object_id(),
        raw_id(&winner.root),
        "first-published record must remain the winner"
    );
    let root = claimed_bytes(image, &mounted, index.object_id());
    let children: BTreeMap<_, _> = winner
        .children
        .keys()
        .map(|id| (*id, claimed_bytes(image, &mounted, *id)))
        .collect();
    check_native_record_current(
        &PackageRecord::parse(&root).unwrap(),
        winner.revision,
        &OBJECTS,
        &[winner.proof],
        policy,
        &mut vec![0; shared::package_object_storage::MAX_READ_BYTES],
        |r, output| {
            let bytes = children.get(&r.object_id)?;
            let source = bytes.get(r.offset as usize..r.offset as usize + r.bytes)?;
            output[..source.len()].copy_from_slice(source);
            Some((bytes.len() as u64, source.len()))
        },
    )
}

#[test]
fn publication_survives_every_raw_write_flush_cut_and_lost_terminal_reply() {
    let keys = keys();
    let initial_machine = machine(1, &keys);
    let policy = initial_machine.provenance_policy();
    let candidate = Candidate::new(policy, PROOF);
    let later = Candidate::new(
        policy,
        include_bytes!("fixtures/native-provenance/second-consumer.provenance"),
    );
    assert_eq!(later.revision, candidate.revision);
    assert_ne!(raw_id(&later.root), raw_id(&candidate.root));
    assert_ne!(later.proof, candidate.proof);
    let initial = formatter();
    let mut image = complete(&initial, &boot(&initial));
    let mut cuts = 0;
    let mut run = |image: &mut Vec<u8>, events: Vec<Event>, label: &str| {
        eprintln!(
            "publication raw cut corpus: {label}, {} events",
            events.len()
        );
        for cut in 0..=events.len() {
            for persist_pending in [false, true] {
                let crash = snapshot(image, &events, cut, persist_pending);
                let before = observe(&crash, &candidate, policy);
                let mut scratch = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
                let old_anchor = mount(&crash, &mut scratch).unwrap().anchor();
                let recovery = boot(&crash);
                let recovered = complete(&crash, &recovery);
                let new_anchor = mount(&recovered, &mut scratch).unwrap().anchor();
                assert_eq!(
                    new_anchor.anchor_generation,
                    old_anchor.anchor_generation + 1
                );
                assert_eq!(new_anchor.session_sequence, old_anchor.session_sequence + 1);
                assert_eq!(
                    new_anchor.unclean_recovery_count,
                    old_anchor.unclean_recovery_count + 1
                );
                assert_eq!(
                    new_anchor.session_state,
                    RawStoreSessionState::RecoveredOpen
                );
                let tx = read_page(&recovered, new_anchor.last_transaction_offset).unwrap();
                assert_eq!(
                    RawStoreTransactionPageView::parse(&tx, CAPACITY)
                        .unwrap()
                        .operation(),
                    RawStoreTransactionOperation::RecoverOpen
                );
                assert_eq!(
                    observe(&recovered, &candidate, policy),
                    before,
                    "{label} cut {cut}"
                );
                cuts += 1;
            }
        }
        *image = complete(image, &events);
    };
    let events = put(&image, domain(), &candidate.root);
    run(&mut image, events, "candidate root metadata");
    let prepare = journal_bytes(candidate.prepare());
    let events = put(&image, domain(), &prepare);
    run(&mut image, events, "Prepare bytes");
    let events = cas(&image, domain(), journal_head_key(), None, raw_id(&prepare));
    run(&mut image, events, "Prepare Head CAS");
    // Accepted metadata with no child objects can be terminated without inventing progress.
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
    let mounted = mount(&image, &mut ledger).unwrap();
    let head = lookup_ref(&image, &mounted, domain().raw(), journal_head_key()).unwrap();
    drop(mounted);
    let mut cancelled = candidate.prepare();
    cancelled.phase = Phase::NotPublished;
    cancelled.sequence = 2;
    cancelled.previous = raw_id(&prepare);
    let cancelled = journal_bytes(cancelled);
    let events = put(&image, domain(), &cancelled);
    run(
        &mut image,
        events,
        "NotPublished Terminal before content is available",
    );
    let events = cas(
        &image,
        domain(),
        journal_head_key(),
        Some((head.object_id(), head.ref_sequence())),
        raw_id(&cancelled),
    );
    run(&mut image, events, "NotPublished Head CAS");
    let mounted = mount(&image, &mut ledger).unwrap();
    let head = lookup_ref(&image, &mounted, domain().raw(), journal_head_key()).unwrap();
    drop(mounted);
    let mut retry = candidate.prepare();
    retry.sequence = 3;
    retry.previous = raw_id(&cancelled);
    retry.operation_token = [0x32; 32];
    let prepare = journal_bytes(retry);
    let events = put(&image, domain(), &prepare);
    run(
        &mut image,
        events,
        "same candidate reaccepted under a new token",
    );
    let events = cas(
        &image,
        domain(),
        journal_head_key(),
        Some((head.object_id(), head.ref_sequence())),
        raw_id(&prepare),
    );
    run(&mut image, events, "new Prepare Head CAS");
    for bytes in candidate.children.values() {
        let events = put(&image, domain(), bytes);
        run(&mut image, events, "original content or index");
    }
    let events = cas(
        &image,
        domain(),
        revision_ref_key(candidate.revision),
        None,
        raw_id(&candidate.root),
    );
    run(&mut image, events, "publication CAS; reply may be lost");
    assert_eq!(observe(&image, &candidate, policy), Some(Phase::Published));
    // Mount again: no old raw receipt or in-memory progress is used to form the terminal.
    let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
    let mounted = mount(&image, &mut ledger).unwrap();
    let head = lookup_ref(&image, &mounted, domain().raw(), journal_head_key()).unwrap();
    let index = lookup_ref(
        &image,
        &mounted,
        domain().raw(),
        revision_ref_key(candidate.revision),
    )
    .unwrap();
    drop(mounted);
    let mut terminal = retry;
    terminal.phase = Phase::Published;
    terminal.sequence = 4;
    terminal.previous = raw_id(&prepare);
    terminal.publication_sequence = index.ref_sequence();
    assert_ne!(terminal.sequence, terminal.publication_sequence);
    let terminal = journal_bytes(terminal);
    let events = put(&image, domain(), &terminal);
    run(
        &mut image,
        events,
        "Terminal bytes replace latest raw receipt",
    );
    let events = cas(
        &image,
        domain(),
        journal_head_key(),
        Some((head.object_id(), head.ref_sequence())),
        raw_id(&terminal),
    );
    run(&mut image, events, "Terminal Head CAS; reply may be lost");
    assert_eq!(observe(&image, &candidate, policy), Some(Phase::Published));
    // A third operation using exactly the same root is Existing, not another publication.
    let mounted = mount(&image, &mut ledger).unwrap();
    let head = lookup_ref(&image, &mounted, domain().raw(), journal_head_key()).unwrap();
    drop(mounted);
    let mut existing = candidate.prepare();
    existing.sequence = 5;
    existing.previous = raw_id(&terminal);
    existing.operation_token = [0x33; 32];
    existing.observed_winner = index.object_id();
    existing.observed_winner_sequence = index.ref_sequence();
    let existing_prepare = journal_bytes(existing);
    let events = put(&image, domain(), &existing_prepare);
    run(
        &mut image,
        events,
        "Existing Prepare for identical candidate bytes",
    );
    let events = cas(
        &image,
        domain(),
        journal_head_key(),
        Some((head.object_id(), head.ref_sequence())),
        raw_id(&existing_prepare),
    );
    run(&mut image, events, "Existing Prepare Head CAS");
    let mounted = mount(&image, &mut ledger).unwrap();
    let head = lookup_ref(&image, &mounted, domain().raw(), journal_head_key()).unwrap();
    drop(mounted);
    existing.phase = Phase::Existing;
    existing.sequence = 6;
    existing.previous = raw_id(&existing_prepare);
    existing.publication_sequence = index.ref_sequence();
    let existing_terminal = journal_bytes(existing);
    let events = put(&image, domain(), &existing_terminal);
    run(
        &mut image,
        events,
        "Existing terminal replaces latest raw receipt",
    );
    let events = cas(
        &image,
        domain(),
        journal_head_key(),
        Some((head.object_id(), head.ref_sequence())),
        raw_id(&existing_terminal),
    );
    run(&mut image, events, "Existing terminal Head CAS");
    assert_eq!(observe(&image, &candidate, policy), Some(Phase::Existing));
    // A different, fully valid build history has the same PackageRevision. Persist its own
    // exact record and proof closure, then recover Existing against the original winner.
    for (id, bytes) in &later.children {
        if !candidate.children.contains_key(id) {
            let events = put(&image, domain(), bytes);
            run(&mut image, events, "later candidate provenance closure");
        }
    }
    let events = put(&image, domain(), &later.root);
    run(
        &mut image,
        events,
        "different candidate root for same revision",
    );
    let mounted = mount(&image, &mut ledger).unwrap();
    let head = lookup_ref(&image, &mounted, domain().raw(), journal_head_key()).unwrap();
    drop(mounted);
    let mut different = later.prepare();
    different.sequence = 7;
    different.previous = raw_id(&existing_terminal);
    different.operation_token = [0x34; 32];
    different.observed_winner = index.object_id();
    different.observed_winner_sequence = index.ref_sequence();
    let different_prepare = journal_bytes(different);
    let events = put(&image, domain(), &different_prepare);
    run(&mut image, events, "different candidate Existing Prepare");
    let events = cas(
        &image,
        domain(),
        journal_head_key(),
        Some((head.object_id(), head.ref_sequence())),
        raw_id(&different_prepare),
    );
    run(
        &mut image,
        events,
        "different candidate Existing Prepare Head CAS",
    );
    let mounted = mount(&image, &mut ledger).unwrap();
    let head = lookup_ref(&image, &mounted, domain().raw(), journal_head_key()).unwrap();
    drop(mounted);
    different.phase = Phase::Existing;
    different.sequence = 8;
    different.previous = raw_id(&different_prepare);
    different.publication_sequence = index.ref_sequence();
    let different_terminal = journal_bytes(different);
    let events = put(&image, domain(), &different_terminal);
    run(&mut image, events, "different candidate Existing Terminal");
    let events = cas(
        &image,
        domain(),
        journal_head_key(),
        Some((head.object_id(), head.ref_sequence())),
        raw_id(&different_terminal),
    );
    run(
        &mut image,
        events,
        "different candidate Existing Terminal Head CAS",
    );
    assert_eq!(observe(&image, &candidate, policy), Some(Phase::Existing));
    // A losing missing-index CAS commits a Conflict receipt, never a different publication.
    let mut scratch = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
    let before = mount(&image, &mut scratch).unwrap().anchor();
    let events = cas(
        &image,
        domain(),
        revision_ref_key(candidate.revision),
        None,
        raw_id(&later.root),
    );
    run(
        &mut image,
        events,
        "Conflict receipt preserves first publication",
    );
    let mounted = mount(&image, &mut scratch).unwrap();
    let preserved = lookup_ref(
        &image,
        &mounted,
        domain().raw(),
        revision_ref_key(candidate.revision),
    )
    .unwrap();
    assert_eq!(preserved.object_id(), index.object_id());
    assert_eq!(preserved.ref_sequence(), index.ref_sequence());
    let replay_intent = RawStoreRefCasIntent::new(
        STORE,
        domain(),
        before.anchor_generation + 1,
        revision_ref_key(candidate.revision),
        [0; 32],
        0,
        raw_id(&later.root),
    )
    .unwrap();
    let mut path = [[0; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
    let mut admission = mounted
        .begin_mutation_admission(replay_intent.mutation_intent(), &mut path)
        .unwrap();
    while let Some(request) = admission.next_request().unwrap() {
        admission
            .consume(&read_page(&image, request.offset()).unwrap())
            .unwrap();
    }
    match admission.finish().unwrap() {
        RawStoreMutationAdmission::Replay(receipt) => {
            assert_eq!(receipt.provider_status(), 4); // Original raw Conflict status.
            assert_eq!(
                receipt.anchor_generation(),
                mounted.anchor().anchor_generation
            );
        }
        other => panic!("lost Conflict reply must replay its exact durable receipt: {other:?}"),
    }
    drop(mounted);
    assert!(cuts > 450);
    eprintln!("verified {cuts} raw write/flush crash snapshots plus RecoverOpen remounts");
    // Roster growth preserves current support for the original evidence even though the
    // immutable publication snapshot differs. Revocation/epoch change must not erase history.
    let extra_public = ed25519_dalek::SigningKey::from_bytes(&[0x6a; 32])
        .verifying_key()
        .to_bytes();
    let extra =
        TrustedProvenanceKey::new(provenance_signing_key_id(extra_public), extra_public).unwrap();
    let mut expanded_keys = vec![keys[0], extra];
    expanded_keys.sort_by_key(|key| key.key_id());
    let expanded = machine(1, &expanded_keys);
    assert_eq!(
        observe(&image, &candidate, expanded.provenance_policy()),
        Some(Phase::Existing)
    );
    let revoked_keys = [extra];
    let revoked = machine(1, &revoked_keys);
    let next_epoch = machine(2, &keys);
    let recovered = complete(&image, &boot(&image));
    let mounted = mount(&recovered, &mut ledger).unwrap();
    let head = lookup_ref(&recovered, &mounted, domain().raw(), journal_head_key()).unwrap();
    let published = lookup_ref(
        &recovered,
        &mounted,
        domain().raw(),
        revision_ref_key(candidate.revision),
    )
    .unwrap();
    assert_eq!(
        (published.object_id(), published.ref_sequence()),
        (index.object_id(), index.ref_sequence())
    );
    let mut history = BTreeMap::new();
    let mut id = head.object_id();
    while id != [0; 32] {
        assert!(history.len() < 16);
        let bytes = claimed_bytes(&recovered, &mounted, id);
        let previous = JournalRecord::parse(&bytes).unwrap().input().previous;
        assert!(history.insert(id, bytes).is_none());
        id = previous;
    }
    for current in [revoked.provenance_policy(), next_epoch.provenance_policy()] {
        assert!(matches!(
            check_winner(&recovered, &candidate, current),
            Err(RecordError::Provenance(_))
        ));
        for (token, phase, sequence, record) in [
            (TOKEN, Phase::NotPublished, 2, raw_id(&candidate.root)),
            ([0x32; 32], Phase::Published, 4, raw_id(&candidate.root)),
            ([0x33; 32], Phase::Existing, 6, raw_id(&candidate.root)),
            ([0x34; 32], Phase::Existing, 8, raw_id(&later.root)),
        ] {
            let result = inspect_operation(
                STORE,
                Some((head.object_id(), head.ref_sequence())),
                CALLER,
                token,
                16,
                |id| {
                    history
                        .get(&id)
                        .map(|bytes| (bytes.len() as u64, bytes.as_slice()))
                },
            )
            .unwrap()
            .unwrap();
            assert_eq!(
                (result.phase, result.sequence, result.candidate_record),
                (phase, sequence, record)
            );
            assert_eq!(
                result.publication_sequence,
                if phase == Phase::NotPublished {
                    0
                } else {
                    index.ref_sequence()
                }
            );
        }
        assert_eq!(
            reconcile_head(
                &JournalRecord::parse(&history[&head.object_id()]).unwrap(),
                Some((published.object_id(), published.ref_sequence()))
            ),
            Ok(Phase::Existing)
        );
    }
    drop(mounted);
    let mounted = mount(&image, &mut ledger).unwrap();
    let root = lookup_object(&image, &mounted, raw_id(&candidate.root)).unwrap();
    drop(mounted);
    let mut corrupt = image.clone();
    corrupt[root.header_offset() as usize + RAW_STORE_PAGE_BYTES] ^= 1;
    assert!(
        mount(&corrupt, &mut ledger).is_err(),
        "damaged content must fail the complete raw mount"
    );
    // Even a valid raw CAS cannot rewrite immutable Package publication history silently.
    let events = cas(
        &image,
        domain(),
        revision_ref_key(candidate.revision),
        Some((index.object_id(), index.ref_sequence())),
        index.object_id(),
    );
    let replaced = complete(&image, &events);
    let mounted = mount(&replaced, &mut ledger).unwrap();
    let changed = lookup_ref(
        &replaced,
        &mounted,
        domain().raw(),
        revision_ref_key(candidate.revision),
    )
    .unwrap();
    assert_ne!(changed.ref_sequence(), index.ref_sequence());
    assert!(reconcile_head(
        &JournalRecord::parse(&different_terminal).unwrap(),
        Some((changed.object_id(), changed.ref_sequence()))
    )
    .is_err());
}

#[test]
fn raw_object_put_reports_real_allocator_capacity_exhaustion_without_commit() {
    const PAYLOAD_BYTES: usize = 256 * 1024;
    const REF_KEY: [u8; 32] = [0x71; 32];
    const MAX_ATTEMPTS: u64 = 512;

    fn payload(sequence: u64) -> Vec<u8> {
        let mut bytes = vec![0xA5; PAYLOAD_BYTES];
        bytes[..8].copy_from_slice(&sequence.to_le_bytes());
        bytes
    }

    fn admit_same_put(image: &[u8], bytes: &[u8]) {
        let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mounted = mount(image, &mut ledger).unwrap();
        let intent = RawStoreObjectPutIntent::new(
            STORE,
            domain(),
            mounted.anchor().anchor_generation + 1,
            raw_id(bytes),
            bytes.len() as u64,
        )
        .unwrap();
        let mut path = [[0; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut admission = mounted
            .begin_mutation_admission(intent.mutation_intent(), &mut path)
            .unwrap();
        while let Some(request) = admission.next_request().unwrap() {
            admission
                .consume(&read_page(image, request.offset()).unwrap())
                .unwrap();
        }
        match admission.finish().unwrap() {
            RawStoreMutationAdmission::Fresh(_) => {}
            other => panic!("failed ObjectPut must have no success receipt: {other:?}"),
        }
    }

    let initial = formatter();
    let mut image = complete(&initial, &boot(&initial));
    let first = payload(0);
    let first_events = try_put(&image, domain(), &first)
        .expect("a valid 256 KiB ObjectPut must fit in the formatted store");
    let first_cursor = {
        let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mounted = mount(&image, &mut ledger).unwrap();
        mounted.anchor().allocation_cursor
    };
    eprintln!("capacity corpus: valid payload succeeded before exhaustion; cursor={first_cursor}");
    image = complete(&image, &first_events);
    let first_id = raw_id(&first);
    let ref_events = cas(&image, domain(), REF_KEY, None, first_id);
    image = complete(&image, &ref_events);
    let published_ref = {
        let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mounted = mount(&image, &mut ledger).unwrap();
        let reference = lookup_ref(&image, &mounted, domain().raw(), REF_KEY).unwrap();
        (reference.object_id(), reference.ref_sequence())
    };

    let mut successes = 1u64;
    let mut exhausted = false;
    for sequence in 1..MAX_ATTEMPTS {
        let bytes = payload(sequence);
        let before = image.clone();
        let mut before_ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let before_anchor = mount(&before, &mut before_ledger).unwrap().anchor();
        let result = try_put(&image, domain(), &bytes);
        match result {
            Ok(events) => {
                image = complete(&image, &events);
                let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
                let anchor = mount(&image, &mut ledger).unwrap().anchor();
                eprintln!(
                    "capacity corpus: committed Put #{sequence}; anchor_generation={}, allocation_cursor={}",
                    anchor.anchor_generation, anchor.allocation_cursor
                );
                successes += 1;
            }
            Err(error) => {
                assert_eq!(error, RawStoreFormatError::InvalidAllocationCursor);
                assert_eq!(
                    image, before,
                    "failed planning must not mutate the durable image"
                );
                admit_same_put(&image, &bytes);

                let mut ledger = vec![RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
                let mounted = mount(&image, &mut ledger).unwrap();
                assert_eq!(mounted.anchor(), before_anchor);
                let reference = lookup_ref(&image, &mounted, domain().raw(), REF_KEY).unwrap();
                assert_eq!(
                    (reference.object_id(), reference.ref_sequence()),
                    published_ref
                );
                eprintln!(
                    "capacity corpus: allocator returned {error:?} at anchor_generation={}, allocation_cursor={}, committed_capacity_bytes={}; successful_puts={successes}",
                    mounted.anchor().anchor_generation,
                    mounted.anchor().allocation_cursor,
                    mounted.anchor().committed_capacity_bytes
                );
                exhausted = true;
                break;
            }
        }
    }
    assert!(
        exhausted,
        "bounded corpus did not reach allocator capacity exhaustion"
    );
    assert!(
        successes > 1,
        "the test must commit multiple valid unique-prefix payloads"
    );
}
