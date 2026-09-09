use std::collections::BTreeMap;

use packaging::package_publication::{check_candidate_binding, inspect_operation, Error};
use shared::package_manifest::PackageManifest;
use shared::package_object_storage::RootDescriptor;
use shared::package_publication::{
    check_successor, encode, journal_head_key, reconcile_head, revision_ref_key, Caller,
    JournalRecord, Phase, RecordInput, BYTES,
};
use shared::package_record::{self, PackageRecord};

const STORE: [u8; 32] = [11; 32];
const USER: Caller = Caller::User {
    workspace: 7,
    user: 9,
};

fn raw_id(bytes: &[u8]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"ScriptOS RawStore Object v1\0");
    h.update(bytes);
    *h.finalize().as_bytes()
}
fn first() -> RecordInput {
    RecordInput {
        phase: Phase::Prepare,
        sequence: 1,
        previous: [0; 32],
        store_id: STORE,
        caller: USER,
        operation_token: [21; 32],
        candidate_record: [31; 32],
        package_revision: [41; 32],
        candidate_bytes: 1024,
        observed_winner: [0; 32],
        observed_winner_sequence: 0,
        publication_sequence: 0,
    }
}
fn bytes(input: RecordInput) -> [u8; BYTES] {
    let mut out = [0; BYTES];
    assert_eq!(encode(&input, &mut out).unwrap(), BYTES);
    out
}
fn parsed(bytes: &[u8]) -> JournalRecord<'_> {
    JournalRecord::parse(bytes).unwrap()
}
fn next(previous: &[u8], phase: Phase) -> RecordInput {
    let mut input = parsed(previous).input();
    input.sequence += 1;
    input.previous = raw_id(previous);
    input.phase = phase;
    input.publication_sequence = match phase {
        Phase::Published => 77,
        Phase::Existing => input.observed_winner_sequence,
        _ => 0,
    };
    input
}

#[test]
fn full_record_golden_and_distinct_raw_ref_domains() {
    let input = first();
    let actual = bytes(input);
    let mut golden = [0u8; 256];
    golden[..8].copy_from_slice(b"SOSPPJ01");
    golden[8..10].copy_from_slice(&1u16.to_le_bytes());
    golden[10..12].copy_from_slice(&256u16.to_le_bytes());
    golden[12] = 1;
    golden[13] = 1;
    golden[16..24].copy_from_slice(&1u64.to_le_bytes());
    golden[56..88].fill(11);
    golden[88..96].copy_from_slice(&7u64.to_le_bytes());
    golden[96..104].copy_from_slice(&9u64.to_le_bytes());
    golden[104..136].fill(21);
    golden[136..168].fill(31);
    golden[168..200].fill(41);
    golden[200..208].copy_from_slice(&1024u64.to_le_bytes());
    assert_eq!(actual, golden);
    assert_eq!(parsed(&actual).input(), input);
    assert_eq!(parsed(&actual).as_bytes(), golden);
    assert_eq!(parsed(&actual).raw_id(), raw_id(&golden));
    let mut output = [0xa5; BYTES + 3];
    encode(&input, &mut output).unwrap();
    assert_eq!(&output[..BYTES], &golden);
    assert_eq!(&output[BYTES..], &[0xa5; 3]);

    let head = *blake3::hash(b"ScriptOS Package Publication Journal Head v1\0").as_bytes();
    assert_eq!(journal_head_key(), head);
    let mut reference = blake3::Hasher::new();
    reference.update(b"ScriptOS Package Revision Ref v1\0");
    reference.update(&input.package_revision);
    let reference = *reference.finalize().as_bytes();
    assert_eq!(revision_ref_key(input.package_revision), reference);
    assert_ne!(head, reference);
    assert_ne!(reference, input.package_revision);
    assert_ne!(reference, parsed(&actual).raw_id());
    assert_ne!(reference, revision_ref_key([42; 32]));
}

#[test]
fn every_framing_error_and_failed_encoding_preserve_output() {
    let good = bytes(first());
    for len in 0..BYTES {
        assert!(JournalRecord::parse(&good[..len]).is_err(), "length {len}");
    }
    let mut tail = good.to_vec();
    tail.push(0);
    assert!(JournalRecord::parse(&tail).is_err());
    for offset in [0, 8, 10, 14, 15, 240, 255] {
        let mut bad = good;
        bad[offset] ^= 1;
        assert!(JournalRecord::parse(&bad).is_err(), "offset {offset}");
    }
    for offset in [12, 13] {
        for value in [0, 5, 255] {
            let mut bad = good;
            bad[offset] = value;
            assert!(JournalRecord::parse(&bad).is_err());
        }
    }
    let mutations: &[fn(&mut RecordInput)] = &[
        |i| i.sequence = 0,
        |i| i.sequence = u64::MAX,
        |i| i.sequence = 2,
        |i| i.sequence = 3,
        |i| i.previous = [1; 32],
        |i| i.store_id = [0; 32],
        |i| i.operation_token = [0; 32],
        |i| i.candidate_record = [0; 32],
        |i| i.package_revision = [0; 32],
        |i| i.candidate_bytes = 0,
        |i| i.candidate_bytes = package_record::HEADER_BYTES as u64 - 1,
        |i| i.candidate_bytes = package_record::MAX_BYTES as u64 + 1,
        |i| {
            i.caller = Caller::User {
                workspace: 0,
                user: 9,
            }
        },
        |i| {
            i.caller = Caller::User {
                workspace: 7,
                user: 0,
            }
        },
        |i| i.caller = Caller::BootServiceSet { role: 0 },
        |i| i.phase = Phase::Published,
        |i| i.phase = Phase::Existing,
    ];
    for change in mutations {
        let mut bad = first();
        change(&mut bad);
        let mut out = [0xa5; BYTES + 1];
        assert!(encode(&bad, &mut out).is_err());
        assert_eq!(out, [0xa5; BYTES + 1]);
    }
    let mut short = [0xa5; BYTES - 1];
    assert!(encode(&first(), &mut short).is_err());
    assert_eq!(short, [0xa5; BYTES - 1]);

    let mut boot = first();
    boot.caller = Caller::BootServiceSet { role: 23 };
    let mut boot = bytes(boot);
    assert_eq!(&boot[88..96], &[0; 8]);
    boot[88] = 1;
    assert!(JournalRecord::parse(&boot).is_err());
}

#[test]
fn terminal_must_copy_the_same_accepted_operation() {
    let prepare = bytes(first());
    let terminal = bytes(next(&prepare, Phase::Published));
    check_successor(None, &parsed(&prepare)).unwrap();
    check_successor(Some(&parsed(&prepare)), &parsed(&terminal)).unwrap();
    assert!(check_successor(None, &parsed(&terminal)).is_err());
    let mutations: &[fn(&mut RecordInput)] = &[
        |i| i.sequence = 4,
        |i| i.previous = [91; 32],
        |i| i.store_id = [92; 32],
        |i| {
            i.caller = Caller::User {
                workspace: 8,
                user: 9,
            }
        },
        |i| {
            i.caller = Caller::User {
                workspace: 7,
                user: 10,
            }
        },
        |i| i.caller = Caller::BootServiceSet { role: 9 },
        |i| i.operation_token = [22; 32],
        |i| i.candidate_record = [32; 32],
        |i| i.package_revision = [42; 32],
        |i| i.candidate_bytes += 1,
    ];
    for change in mutations {
        let mut bad = parsed(&terminal).input();
        change(&mut bad);
        let bad = bytes(bad);
        assert!(check_successor(Some(&parsed(&prepare)), &parsed(&bad)).is_err());
    }
    let mut existing = next(&prepare, Phase::Existing);
    existing.observed_winner = [31; 32];
    existing.observed_winner_sequence = 77;
    existing.publication_sequence = 77;
    assert!(check_successor(Some(&parsed(&prepare)), &parsed(&bytes(existing))).is_err());
    let mut following = next(&terminal, Phase::Prepare);
    assert!(check_successor(Some(&parsed(&terminal)), &parsed(&bytes(following))).is_err());
    following.operation_token = [22; 32];
    check_successor(Some(&parsed(&terminal)), &parsed(&bytes(following))).unwrap();
}

#[test]
fn same_bytes_publish_and_existing_are_distinguished_after_reply_loss() {
    let prepare = bytes(first());
    let prepare = parsed(&prepare);
    // These are observations at semantic raw anchor boundaries, not a device crash simulator.
    assert_eq!(reconcile_head(&prepare, None).unwrap(), Phase::NotPublished);
    assert_eq!(
        reconcile_head(&prepare, Some(([31; 32], 77))).unwrap(),
        Phase::Published
    );
    for index in [
        Some(([32; 32], 77)),
        Some(([31; 32], 0)),
        Some(([0; 32], 1)),
    ] {
        assert!(reconcile_head(&prepare, index).is_err());
    }
    let mut existing = first();
    existing.observed_winner = existing.candidate_record;
    existing.observed_winner_sequence = 77;
    let existing = bytes(existing);
    assert_eq!(
        reconcile_head(&parsed(&existing), Some(([31; 32], 77))).unwrap(),
        Phase::Existing
    );
    assert!(reconcile_head(&parsed(&existing), None).is_err());
    let published = bytes(next(prepare.as_bytes(), Phase::Published));
    assert!(reconcile_head(&parsed(&published), None).is_err());
    assert_eq!(
        reconcile_head(&parsed(&published), Some(([31; 32], 77))).unwrap(),
        Phase::Published
    );
    let aborted = bytes(next(prepare.as_bytes(), Phase::NotPublished));
    assert!(reconcile_head(&parsed(&aborted), Some(([31; 32], 77))).is_err());
    assert_eq!(
        reconcile_head(&parsed(&aborted), None).unwrap(),
        Phase::NotPublished
    );
}

#[test]
fn raw_ref_generations_are_preserved_independently_of_journal_ordinals() {
    use shared::raw_store_service::RawStoreRefObservation;
    let mut c = Corpus::new();
    let prepare = c.append(first());
    let terminal = c.append(next(&prepare, Phase::Published));
    let head = RawStoreRefObservation::new(raw_id(&terminal), 103).unwrap();
    let head = RawStoreRefObservation::from_le_bytes(head.to_le_bytes()).unwrap();
    c.head = Some((head.object_id(), head.ref_sequence()));
    let result = c.lookup(USER, [21; 32], 2).unwrap().unwrap();
    assert_eq!(result.sequence, 2);
    assert_eq!(result.publication_sequence, 77);
    assert_eq!(head.ref_sequence(), 103);
    assert_eq!(&terminal[248..256], &77u64.to_le_bytes());
    // Replacing the immutable revision Ref with the same object at another anchor is not replay.
    for sequence in [0, 1, 78, u64::MAX] {
        assert!(reconcile_head(&parsed(&terminal), Some(([31; 32], sequence))).is_err());
    }
    let mut existing = first();
    existing.observed_winner = [31; 32];
    existing.observed_winner_sequence = 77;
    let existing = bytes(existing);
    let existing_terminal = bytes(next(&existing, Phase::Existing));
    check_successor(Some(&parsed(&existing)), &parsed(&existing_terminal)).unwrap();
    assert_eq!(&existing_terminal[240..248], &77u64.to_le_bytes());
    assert_eq!(&existing_terminal[248..256], &77u64.to_le_bytes());
    assert!(reconcile_head(&parsed(&existing), Some(([31; 32], 78))).is_err());
    let mut drift = parsed(&existing_terminal).input();
    drift.observed_winner_sequence = 78;
    drift.publication_sequence = 78;
    assert!(check_successor(Some(&parsed(&existing)), &parsed(&bytes(drift))).is_err());
    for sequence in [0, 78, u64::MAX] {
        drift = parsed(&existing_terminal).input();
        drift.publication_sequence = sequence;
        let mut output = [0xa5; BYTES];
        assert!(encode(&drift, &mut output).is_err());
        assert_eq!(output, [0xa5; BYTES]);
    }
    let mut final_prepare = first();
    final_prepare.sequence = u64::MAX - 2;
    final_prepare.previous = [81; 32];
    let final_prepare = bytes(final_prepare);
    let final_terminal = bytes(next(&final_prepare, Phase::NotPublished));
    check_successor(Some(&parsed(&final_prepare)), &parsed(&final_terminal)).unwrap();
    let mut exhausted = parsed(&final_terminal).input();
    exhausted.sequence = u64::MAX;
    exhausted.phase = Phase::Prepare;
    exhausted.previous = raw_id(&final_terminal);
    let mut output = [0xa5; BYTES];
    assert!(encode(&exhausted, &mut output).is_err());
    assert_eq!(output, [0xa5; BYTES]);
}

struct Corpus {
    objects: BTreeMap<[u8; 32], Vec<u8>>,
    head: Option<([u8; 32], u64)>,
}
impl Corpus {
    fn new() -> Self {
        Self {
            objects: BTreeMap::new(),
            head: None,
        }
    }
    fn append(&mut self, input: RecordInput) -> [u8; BYTES] {
        let raw = bytes(input);
        let id = raw_id(&raw);
        self.objects.insert(id, raw.to_vec());
        self.head = Some((id, 100 + input.sequence * 3));
        raw
    }
    fn lookup(
        &self,
        caller: Caller,
        token: [u8; 32],
        budget: u64,
    ) -> Result<Option<RecordInput>, Error> {
        inspect_operation(STORE, self.head, caller, token, budget, |id| {
            self.objects
                .get(&id)
                .map(|bytes| (bytes.len() as u64, bytes.as_slice()))
        })
    }
}

#[test]
fn complete_history_lookup_never_turns_budget_or_read_failure_into_absence() {
    let mut c = Corpus::new();
    assert_eq!(c.lookup(USER, [21; 32], 0).unwrap(), None);
    let p1 = c.append(first());
    assert_eq!(
        c.lookup(USER, [21; 32], 1).unwrap().unwrap().phase,
        Phase::Prepare
    );
    let t1 = c.append(next(&p1, Phase::NotPublished));
    let mut p2 = next(&t1, Phase::Prepare);
    p2.operation_token = [22; 32];
    let p2 = c.append(p2);
    let t2 = c.append(next(&p2, Phase::Published));
    let mut p3 = next(&t2, Phase::Prepare);
    p3.operation_token = [23; 32];
    p3.observed_winner = [31; 32];
    p3.observed_winner_sequence = 77;
    let p3 = c.append(p3);
    c.append(next(&p3, Phase::Existing));
    // Raw's latest receipt could now describe any later mutation; the query needs only this chain.
    assert_eq!(
        c.lookup(USER, [21; 32], 6).unwrap().unwrap().phase,
        Phase::NotPublished
    );
    assert_eq!(
        c.lookup(USER, [22; 32], 6).unwrap().unwrap().phase,
        Phase::Published
    );
    assert_eq!(
        c.lookup(USER, [23; 32], 6).unwrap().unwrap().phase,
        Phase::Existing
    );
    for token in [[21; 32], [23; 32], [99; 32]] {
        for budget in 0..6 {
            assert_eq!(c.lookup(USER, token, budget), Err(Error::Incomplete));
        }
    }
    assert_eq!(c.lookup(USER, [99; 32], 6).unwrap(), None);
    assert_eq!(
        c.lookup(
            Caller::User {
                workspace: 8,
                user: 9
            },
            [21; 32],
            6
        )
        .unwrap(),
        None
    );
    c.objects.remove(&raw_id(&p1));
    assert_eq!(c.lookup(USER, [23; 32], 6), Err(Error::Read));
}

#[test]
fn nonadjacent_operation_reuse_and_hash_link_corruption_are_rejected() {
    let mut c = Corpus::new();
    let p1 = c.append(first());
    let t1 = c.append(next(&p1, Phase::NotPublished));
    let mut p2 = next(&t1, Phase::Prepare);
    p2.operation_token = [22; 32];
    let p2 = c.append(p2);
    let t2 = c.append(next(&p2, Phase::NotPublished));
    let mut p3 = next(&t2, Phase::Prepare);
    p3.operation_token = [21; 32];
    c.append(p3);
    assert_eq!(c.lookup(USER, [21; 32], 5), Err(Error::ReusedOperation));

    c.head = Some((raw_id(&t2), 112));
    c.objects.get_mut(&raw_id(&p1)).unwrap()[104] ^= 1;
    assert_eq!(c.lookup(USER, [22; 32], 4), Err(Error::Identity));
    c.objects.insert(raw_id(&p1), p1.to_vec());
    c.head = Some((raw_id(&t2), 0));
    assert_eq!(c.lookup(USER, [22; 32], 4), Err(Error::Input));
    c.head = Some((raw_id(&t2), 112));
    c.objects.get_mut(&raw_id(&p2)).unwrap().push(0);
    assert_eq!(c.lookup(USER, [22; 32], 4), Err(Error::Read));
}

#[test]
fn current_head_reconciliation_is_not_applied_to_historical_not_published() {
    let mut c = Corpus::new();
    let p1 = c.append(first());
    let t1 = c.append(next(&p1, Phase::NotPublished));
    let mut p2 = next(&t1, Phase::Prepare);
    p2.operation_token = [22; 32];
    let p2 = c.append(p2);
    let t2 = c.append(next(&p2, Phase::Published));
    assert_eq!(
        reconcile_head(&parsed(&t2), Some(([31; 32], 77))).unwrap(),
        Phase::Published
    );
    let old = c.lookup(USER, [21; 32], 4).unwrap().unwrap();
    assert_eq!(old.phase, Phase::NotPublished);
    // An arbitrary old record is not a current Head; applying that rule here must not pass.
    assert!(reconcile_head(&parsed(&bytes(old)), Some(([31; 32], 77))).is_err());
}

#[test]
fn actual_manifest_record_identity_binds_length_revision_policy_and_mapping() {
    let manifest_bytes = include_bytes!("fixtures/native-content/consumer.manifest");
    let manifest = PackageManifest::parse(manifest_bytes).unwrap();
    let mappings: Vec<_> = (0..manifest.counts()[0])
        .map(|index| {
            let object = manifest.object(index).unwrap();
            RootDescriptor::new(object.byte_length, object.hash, [index as u8 + 1; 32]).unwrap()
        })
        .collect();
    let mut policy = [0; 80];
    policy[0] = 1;
    policy[8] = 1;
    policy[16..].fill(3);
    let mut root_bytes = [0; package_record::MAX_BYTES];
    let len = package_record::encode(
        &package_record::RecordInput {
            manifest: manifest_bytes,
            objects: &mappings,
            policy_component: &policy,
            attestation_count: 1,
            provenance: RootDescriptor::new(512, [8; 32], [9; 32]).unwrap(),
        },
        &mut root_bytes,
    )
    .unwrap();
    let root = PackageRecord::parse(&root_bytes[..len]).unwrap();
    let mut input = first();
    input.candidate_record = raw_id(root.as_bytes());
    input.candidate_bytes = len as u64;
    input.package_revision = manifest.revision_digest();
    check_candidate_binding(&parsed(&bytes(input)), &root).unwrap();
    let mutations: &[fn(&mut RecordInput)] = &[
        |i| i.candidate_record[0] ^= 1,
        |i| i.candidate_bytes += 1,
        |i| i.package_revision[0] ^= 1,
    ];
    for change in mutations {
        let mut bad = input;
        change(&mut bad);
        assert_eq!(
            check_candidate_binding(&parsed(&bytes(bad)), &root),
            Err(Error::Candidate)
        );
    }
    // This is metadata identity only: no proof or raw child content was verified by this check.
    // A new policy snapshot leaves PackageRevision intact but changes this operation's candidate.
    let policy_start = 32 + manifest_bytes.len() + mappings.len() * 96;
    root_bytes[policy_start] = 2;
    let other = PackageRecord::parse(&root_bytes[..len]).unwrap();
    assert_eq!(other.manifest().revision_digest(), input.package_revision);
    assert_eq!(
        check_candidate_binding(&parsed(&bytes(input)), &other),
        Err(Error::Candidate)
    );
}
