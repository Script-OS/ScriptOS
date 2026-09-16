extern crate std;

use super::*;
use std::vec::Vec;

const STORE: [u8; 32] = [0x55; 32];
const REVISION: [u8; 32] = [0x22; 32];
const CANDIDATE: [u8; 32] = [0x33; 32];
const CALLER: Caller = Caller::BootServiceSet { role: 10 };
const HEAD_SEQUENCE: u64 = 1000;
const ANCHOR: u64 = 2000;

type Object = ([u8; 32], [u8; journal::BYTES]);

fn input(phase: Phase, token: u8) -> RecordInput {
    RecordInput {
        phase,
        sequence: 1,
        previous: [0; 32],
        store_id: STORE,
        caller: CALLER,
        operation_token: [token; 32],
        candidate_record: CANDIDATE,
        package_revision: REVISION,
        candidate_bytes: shared::package_record::HEADER_BYTES as u64,
        observed_winner: [0; 32],
        observed_winner_sequence: 0,
        publication_sequence: if phase == Phase::Published { 100 } else { 0 },
    }
}

fn encode(input: RecordInput) -> Object {
    let mut bytes = [0; journal::BYTES];
    journal::encode(&input, &mut bytes).unwrap();
    (JournalRecord::parse(&bytes).unwrap().raw_id(), bytes)
}

fn push(records: &mut Vec<Object>, mut input: RecordInput) {
    input.sequence = records.len() as u64 + 1;
    input.previous = records.last().map_or([0; 32], |record| record.0);
    records.push(encode(input));
}

fn read(records: &[Object], id: [u8; 32], output: &mut [u8]) -> Result<(u64, usize), &'static str> {
    let bytes = &records
        .iter()
        .find(|record| record.0 == id)
        .ok_or("missing object")?
        .1;
    output.copy_from_slice(bytes);
    Ok((bytes.len() as u64, bytes.len()))
}

fn recover(
    state: &mut RecoveredJournal,
    records: &[Object],
    refs: &[([u8; 32], ([u8; 32], u64))],
    limit: u64,
) -> Result<Option<RecoveredHead>, Error<&'static str>> {
    state.recover(
        STORE,
        ANCHOR,
        Ok(records.last().map(|record| (record.0, HEAD_SEQUENCE))),
        limit,
        |id, output| read(records, id, output),
        |key| {
            Ok(refs
                .iter()
                .find(|entry| entry.0 == key)
                .map(|entry| entry.1))
        },
    )
}

#[test]
fn empty_history_does_not_require_an_empty_package_index() {
    let mut state = RecoveredJournal::new();
    assert_eq!(state.head(), Err(Error::NotRecovered));
    assert_eq!(state.publication(REVISION), Err(Error::NotRecovered));
    assert_eq!(
        state
            .recover::<()>(
                STORE,
                ANCHOR,
                Ok(None),
                0,
                |_, _| unreachable!(),
                |_| unreachable!()
            )
            .unwrap(),
        None
    );
    assert_eq!(state.head(), Ok(None));
    assert_eq!(state.lookup(CALLER, [1; 32]), Ok(None));
    assert_eq!(state.publication(REVISION), Ok(None));
    assert_eq!(state.publication([0; 32]), Err(Error::Input));
    assert_eq!(state.lookup(CALLER, [0; 32]), Err(Error::Input));
    assert_eq!(
        state.lookup(
            Caller::User {
                workspace: 0,
                user: 1
            },
            [1; 32]
        ),
        Err(Error::Input)
    );
}

#[test]
fn prepare_observations_never_fabricate_a_terminal_record() {
    let mut records = Vec::new();
    push(&mut records, input(Phase::Prepare, 1));
    let mut state = RecoveredJournal::new();
    for (refs, phase) in [
        (Vec::new(), Phase::NotPublished),
        (
            Vec::from([(journal::revision_ref_key(REVISION), (CANDIDATE, 1100))]),
            Phase::Published,
        ),
    ] {
        let head = recover(&mut state, &records, &refs, 64).unwrap().unwrap();
        assert_eq!(head.observed_phase, phase);
        assert_eq!(head.record.phase, Phase::Prepare);
        assert_eq!(
            state.lookup(CALLER, [1; 32]).unwrap().unwrap().phase,
            Phase::Prepare
        );
        assert_eq!(
            state.lookup(Caller::BootServiceSet { role: 11 }, [1; 32]),
            Ok(None)
        );
    }
    let mut existing = input(Phase::Prepare, 1);
    existing.observed_winner = [9; 32];
    existing.observed_winner_sequence = 100;
    records[0] = encode(existing);
    let refs = [(journal::revision_ref_key(REVISION), ([9; 32], 100))];
    let head = recover(&mut state, &records, &refs, 64).unwrap().unwrap();
    assert_eq!(head.observed_phase, Phase::Existing);
    assert_eq!(head.record.phase, Phase::Prepare);
}

#[test]
fn historical_notpublished_survives_a_later_publication_of_the_same_revision() {
    let mut records = Vec::new();
    for (phase, token) in [
        (Phase::Prepare, 1),
        (Phase::NotPublished, 1),
        (Phase::Prepare, 2),
        (Phase::Published, 2),
    ] {
        push(&mut records, input(phase, token));
    }
    let refs = [(journal::revision_ref_key(REVISION), (CANDIDATE, 100))];
    let mut state = RecoveredJournal::new();
    assert_eq!(
        recover(&mut state, &records, &refs, 64)
            .unwrap()
            .unwrap()
            .observed_phase,
        Phase::Published
    );
    let old = state.lookup(CALLER, [1; 32]).unwrap().unwrap();
    assert_eq!(
        (old.phase, old.sequence, old.publication_sequence),
        (Phase::NotPublished, 2, 0)
    );
    assert_eq!(
        state.lookup(CALLER, [2; 32]).unwrap().unwrap().phase,
        Phase::Published
    );
}

#[test]
fn historical_positive_indices_are_checked_even_when_head_is_an_unrelated_revision() {
    // Exercise each historical positive phase independently, so neither can mask the other.
    for phase in [Phase::Published, Phase::Existing] {
        let mut records = Vec::new();
        let mut prepare = input(Phase::Prepare, 1);
        if phase == Phase::Existing {
            prepare.observed_winner = [9; 32];
            prepare.observed_winner_sequence = 100;
        }
        push(&mut records, prepare);
        let mut terminal = prepare;
        terminal.phase = phase;
        terminal.publication_sequence = 100;
        push(&mut records, terminal);
        let mut unrelated = input(Phase::Prepare, 2);
        unrelated.package_revision = [8; 32];
        push(&mut records, unrelated);
        let winner = if phase == Phase::Published {
            CANDIDATE
        } else {
            [9; 32]
        };
        let key = journal::revision_ref_key(REVISION);
        let mut state = RecoveredJournal::new();
        let head = recover(&mut state, &records, &[(key, (winner, 100))], 64)
            .unwrap()
            .unwrap();
        assert_eq!(head.observed_phase, Phase::NotPublished);
        assert_eq!(state.lookup(CALLER, [1; 32]).unwrap().unwrap().phase, phase);
        for refs in [
            Vec::new(),
            Vec::from([(key, ([7; 32], 100))]),
            Vec::from([(key, (winner, 101))]),
        ] {
            assert_eq!(recover(&mut state, &records, &refs, 64), Err(Error::Index));
            assert_eq!(state.lookup(CALLER, [1; 32]), Err(Error::NotRecovered));
        }
    }
}

#[test]
fn nonadjacent_caller_token_reuse_is_rejected() {
    let mut records = Vec::new();
    for (phase, token) in [
        (Phase::Prepare, 1),
        (Phase::NotPublished, 1),
        (Phase::Prepare, 2),
        (Phase::NotPublished, 2),
        (Phase::Prepare, 1),
    ] {
        push(&mut records, input(phase, token));
    }
    assert_eq!(
        recover(&mut RecoveredJournal::new(), &records, &[], 64),
        Err(Error::ReusedOperation)
    );
    // The same opaque token belongs to a different operation namespace under another caller.
    let mut last = JournalRecord::parse(&records[4].1).unwrap().input();
    last.caller = Caller::User {
        workspace: 1,
        user: 10,
    };
    records[4] = encode(last);
    assert!(recover(&mut RecoveredJournal::new(), &records, &[], 64).is_ok());
}

#[test]
fn exact_capacity_succeeds_but_budget_or_capacity_exhaustion_never_truncates_history() {
    let mut records = Vec::new();
    for operation in 1..=32 {
        push(&mut records, input(Phase::Prepare, operation));
        push(&mut records, input(Phase::NotPublished, operation));
    }
    let mut state = RecoveredJournal::new();
    assert!(recover(&mut state, &records, &[], 64).is_ok());
    assert_eq!(state.lookup(CALLER, [1; 32]).unwrap().unwrap().sequence, 2);
    assert_eq!(state.lookup(CALLER, [33; 32]), Ok(None));
    for limit in [0, 10, 63] {
        assert_eq!(
            recover(&mut state, &records, &[], limit),
            Err(Error::Incomplete)
        );
        assert_eq!(state.lookup(CALLER, [33; 32]), Err(Error::NotRecovered));
    }
    push(&mut records, input(Phase::Prepare, 33));
    assert_eq!(
        recover(&mut state, &records, &[], u64::MAX),
        Err(Error::Incomplete)
    );
}

#[test]
fn source_errors_at_head_object_or_index_revoke_previous_queries() {
    let mut records = Vec::new();
    push(&mut records, input(Phase::Prepare, 1));
    let mut state = RecoveredJournal::new();
    for source in 0..3 {
        recover(&mut state, &records, &[], 64).unwrap();
        assert!(state.lookup(CALLER, [1; 32]).unwrap().is_some());
        let head = if source == 0 {
            Err("head")
        } else {
            Ok(Some((records[0].0, HEAD_SEQUENCE)))
        };
        let result = state.recover(
            STORE,
            ANCHOR,
            head,
            64,
            |id, output| {
                if source == 1 {
                    Err("object")
                } else {
                    read(&records, id, output)
                }
            },
            |_| if source == 2 { Err("index") } else { Ok(None) },
        );
        assert_eq!(
            result,
            Err(Error::Source(["head", "object", "index"][source]))
        );
        assert_eq!(state.head(), Err(Error::NotRecovered));
        assert_eq!(state.lookup(CALLER, [1; 32]), Err(Error::NotRecovered));
    }
}

#[test]
fn complete_length_hash_store_and_continuous_chain_are_required() {
    let first = encode(input(Phase::Prepare, 1));
    let mut state = RecoveredJournal::new();
    for (total, copied) in [(255, 256), (257, 256), (256, 255), (256, 257)] {
        assert_eq!(
            state.recover::<()>(
                STORE,
                ANCHOR,
                Ok(Some((first.0, HEAD_SEQUENCE))),
                64,
                |_, output| {
                    output.copy_from_slice(&first.1);
                    Ok((total, copied))
                },
                |_| unreachable!()
            ),
            Err(Error::ObjectLength)
        );
    }
    let mut wrong_hash = first;
    wrong_hash.0 = [7; 32];
    assert_eq!(
        recover(&mut state, &[wrong_hash], &[], 64),
        Err(Error::Identity)
    );
    let mut wrong_store = input(Phase::Prepare, 1);
    wrong_store.store_id = [7; 32];
    assert_eq!(
        recover(&mut state, &[encode(wrong_store)], &[], 64),
        Err(Error::Identity)
    );
    let mut gap = input(Phase::Prepare, 2);
    gap.sequence = 3;
    gap.previous = first.0;
    assert_eq!(
        recover(&mut state, &[first, encode(gap)], &[], 64),
        Err(Error::Journal(journal::Error::Successor))
    );
    gap.previous = [8; 32];
    assert_eq!(
        recover(&mut state, &[first, encode(gap)], &[], 64),
        Err(Error::Source("missing object"))
    );
    assert_eq!(state.head(), Err(Error::NotRecovered));
}

#[test]
fn ref_anchor_bounds_and_persistent_publication_order_are_enforced() {
    let mut records = Vec::new();
    push(&mut records, input(Phase::Prepare, 1));
    let mut state = RecoveredJournal::new();
    for index_sequence in [0, 999, 1000, 2001, u64::MAX] {
        let refs = [(
            journal::revision_ref_key(REVISION),
            (CANDIDATE, index_sequence),
        )];
        assert_eq!(recover(&mut state, &records, &refs, 64), Err(Error::Index));
    }
    for observed_sequence in [1000, 1001] {
        let mut existing = input(Phase::Prepare, 1);
        existing.observed_winner = CANDIDATE;
        existing.observed_winner_sequence = observed_sequence;
        let refs = [(
            journal::revision_ref_key(REVISION),
            (CANDIDATE, observed_sequence),
        )];
        assert_eq!(
            recover(&mut state, &[encode(existing)], &refs, 64),
            Err(Error::Index)
        );
    }
    for publication_sequence in [1000, 1001] {
        let mut published = input(Phase::Published, 1);
        published.publication_sequence = publication_sequence;
        let mut chain = records.clone();
        push(&mut chain, published);
        let refs = [(
            journal::revision_ref_key(REVISION),
            (CANDIDATE, publication_sequence),
        )];
        assert_eq!(recover(&mut state, &chain, &refs, 64), Err(Error::Index));
    }
    push(&mut records, input(Phase::NotPublished, 1));
    assert_eq!(
        state.recover::<()>(
            STORE,
            ANCHOR,
            Ok(Some((records[1].0, 1))),
            64,
            |_, output| {
                output.copy_from_slice(&records[1].1);
                Ok((256, 256))
            },
            |_| unreachable!()
        ),
        Err(Error::Index)
    );
    for head in [
        ([0; 32], 1),
        (records[1].0, 0),
        (records[1].0, ANCHOR + 1),
        (records[1].0, u64::MAX),
    ] {
        assert_eq!(
            state.recover::<()>(
                STORE,
                ANCHOR,
                Ok(Some(head)),
                64,
                |_, _| unreachable!(),
                |_| unreachable!()
            ),
            Err(Error::Input)
        );
    }
    for (store, anchor) in [([0; 32], ANCHOR), (STORE, 0), (STORE, u64::MAX)] {
        assert_eq!(
            state.recover::<()>(
                store,
                anchor,
                Ok(None),
                64,
                |_, _| unreachable!(),
                |_| unreachable!()
            ),
            Err(Error::Input)
        );
    }
}
