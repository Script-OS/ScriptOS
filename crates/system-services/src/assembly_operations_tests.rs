extern crate std;

use super::*;
use std::{collections::BTreeMap, vec, vec::Vec};

const STORE: [u8; 32] = [1; 32];
const WORKSPACE: u64 = 7;
const A: [u8; 32] = [0xa1; 32];
const B: [u8; 32] = [0xb1; 32];
const C: [u8; 32] = [0xc1; 32];
type Head = Option<([u8; 32], u64)>;

// Synthetic original journal/Head observations, not actual publication or closure claims.
fn prepare(sequence: u64, token: u8, base: Head, candidate: [u8; 32]) -> RecordInput {
    RecordInput {
        kind: journal::Kind::Assembly,
        phase: Phase::Prepare,
        sequence,
        previous: [0; 32],
        store_id: STORE,
        workspace: WORKSPACE,
        operation_token: [token; 32],
        base,
        candidate_record: candidate,
        candidate_bytes: shared::native_assembly::HEADER_BYTES as u64,
        committed_head_sequence: 0,
    }
}

fn terminal(mut input: RecordInput, phase: Phase, committed: u64) -> RecordInput {
    input.sequence += 1;
    input.phase = phase;
    input.committed_head_sequence = committed;
    input
}

fn chain(inputs: &[RecordInput]) -> (Head, BTreeMap<[u8; 32], [u8; journal::BYTES]>) {
    let mut objects = BTreeMap::new();
    let mut previous = [0; 32];
    for input in inputs {
        let mut input = *input;
        input.previous = previous;
        let mut bytes = [0; journal::BYTES];
        journal::encode(input, &mut bytes).unwrap();
        previous = shared::raw_store::raw_store_object_id(&bytes);
        objects.insert(previous, bytes);
    }
    (Some((previous, 40)), objects)
}

fn history() -> Vec<RecordInput> {
    let first = prepare(1, 1, None, A);
    let second = prepare(3, 2, Some((A, 11)), B);
    let third = prepare(5, 3, Some((A, 11)), C);
    vec![
        first,
        terminal(first, Phase::Committed, 11),
        second,
        terminal(second, Phase::Aborted, 0),
        third,
        terminal(third, Phase::Committed, 31),
    ]
}

fn selection(sequence: u64, token: u8, base: Head, candidate: [u8; 32]) -> RecordInput {
    RecordInput {
        kind: journal::Kind::Selection,
        candidate_bytes: shared::blueprint_selection::SELECTION_BYTES as u64,
        ..prepare(sequence, token, base, candidate)
    }
}

fn restore<'a>(
    journal_head: Head,
    assembly_head: Head,
    objects: &BTreeMap<[u8; 32], [u8; journal::BYTES]>,
    scratch: &'a mut [[u8; journal::BYTES]],
) -> Result<RecoveredOperations<'a>, Error<u8>> {
    recover(
        STORE,
        WORKSPACE,
        STORE,
        50,
        Ok(journal_head),
        Ok(assembly_head),
        scratch,
        |id, output| {
            let bytes = objects.get(&id).ok_or(9)?;
            output.copy_from_slice(bytes);
            Ok((journal::BYTES as u64, journal::BYTES))
        },
    )
}

#[test]
fn full_history_keeps_original_results_after_later_head_changes() {
    let (head, objects) = chain(&history());
    let mut scratch = [[0; journal::BYTES]; 6];
    let recovered = restore(head, Some((C, 31)), &objects, &mut scratch).unwrap();
    assert_eq!(recovered.records().len(), 6);
    let latest = recovered.head().unwrap();
    assert_eq!(latest.ref_sequence, 40);
    assert_eq!(latest.observed_phase, Phase::Committed);
    assert_eq!(latest.assembly_head, Some((C, 31)));
    let first = recovered.lookup([1; 32]).unwrap().unwrap();
    assert_eq!(
        (
            first.phase,
            first.candidate_record,
            first.committed_head_sequence
        ),
        (Phase::Committed, A, 11)
    );
    let second = recovered.lookup([2; 32]).unwrap().unwrap();
    assert_eq!(
        (second.phase, second.base, second.committed_head_sequence),
        (Phase::Aborted, Some((A, 11)), 0)
    );
    assert_eq!(recovered.lookup([3; 32]).unwrap().unwrap(), latest.record);
    assert_eq!(recovered.lookup([9; 32]), Ok(None));
    assert_eq!(recovered.lookup([0; 32]), Err(Error::Input));
    for wrong in [None, Some((C, 32)), Some((A, 11))] {
        assert!(matches!(
            restore(head, wrong, &objects, &mut scratch),
            Err(Error::Journal(journal::Error::HeadMismatch))
        ));
    }
}

#[test]
fn selection_commit_and_pending_recover_without_changing_assembly_head() {
    let assembly = prepare(1, 1, None, A);
    let first_selection = selection(3, 2, Some((A, 11)), B);
    let second_selection = selection(5, 3, Some((A, 11)), C);
    let committed = [
        assembly,
        terminal(assembly, Phase::Committed, 11),
        first_selection,
        terminal(first_selection, Phase::Committed, 0),
    ];
    let (head, objects) = chain(&committed);
    let mut scratch = [[0; journal::BYTES]; 6];
    let recovered = restore(head, Some((A, 11)), &objects, &mut scratch).unwrap();
    assert_eq!(recovered.latest_selection(), Ok(Some(B)));
    assert_eq!(recovered.head().unwrap().observed_phase, Phase::Committed);

    let mut pending = committed.to_vec();
    pending.push(second_selection);
    let (head, objects) = chain(&pending);
    let recovered = restore(head, Some((A, 11)), &objects, &mut scratch).unwrap();
    assert_eq!(recovered.latest_selection(), Ok(Some(B)));
    assert_eq!(recovered.head().unwrap().observed_phase, Phase::Prepare);

    pending.push(terminal(second_selection, Phase::Committed, 0));
    let (head, objects) = chain(&pending);
    let recovered = restore(head, Some((A, 11)), &objects, &mut scratch).unwrap();
    assert_eq!(recovered.latest_selection(), Ok(Some(C)));

    assert!(matches!(
        restore(head, Some((A, 12)), &objects, &mut scratch),
        Err(Error::Journal(journal::Error::HeadMismatch))
    ));
}

#[test]
fn lost_reply_recovers_same_pending_operation_and_exact_base() {
    let input = prepare(1, 1, None, A);
    let (_, objects) = chain(&[input]);
    let id = *objects.keys().next().unwrap();
    let head = Some((id, 10));
    let mut scratch = [[0; journal::BYTES]; 1];
    let pending = restore(head, None, &objects, &mut scratch).unwrap();
    assert_eq!(pending.head().unwrap().record.operation_token, [1; 32]);
    assert_eq!(pending.head().unwrap().observed_phase, Phase::Prepare);
    let committed = restore(head, Some((A, 11)), &objects, &mut scratch).unwrap();
    assert_eq!(committed.head().unwrap().record.phase, Phase::Prepare);
    assert_eq!(committed.head().unwrap().observed_phase, Phase::Committed);
    for wrong in [Some((A, 10)), Some((B, 11))] {
        assert!(matches!(
            restore(head, wrong, &objects, &mut scratch),
            Err(Error::Journal(journal::Error::HeadMismatch))
        ));
    }
    // An unchanged nonempty base is pending too; same object with a new sequence is drift.
    let inputs = &history()[..3];
    let (head, objects) = chain(inputs);
    let mut scratch = [[0; journal::BYTES]; 3];
    assert_eq!(
        restore(head, Some((A, 11)), &objects, &mut scratch)
            .unwrap()
            .head()
            .unwrap()
            .observed_phase,
        Phase::Prepare
    );
    assert!(matches!(
        restore(head, Some((A, 12)), &objects, &mut scratch),
        Err(Error::Journal(journal::Error::HeadMismatch))
    ));
    assert_eq!(
        restore(head, Some((B, 41)), &objects, &mut scratch)
            .unwrap()
            .head()
            .unwrap()
            .observed_phase,
        Phase::Committed
    );
}

#[test]
fn absence_scope_and_head_errors_do_not_read_or_touch_scratch() {
    let mut scratch = [[0xa5; journal::BYTES]; 2];
    let recovered = recover::<u8>(
        STORE,
        WORKSPACE,
        STORE,
        50,
        Ok(None),
        Ok(None),
        &mut scratch,
        |_, _| panic!("no object read"),
    )
    .unwrap();
    assert!(recovered.head().is_none() && recovered.records().is_empty());
    assert_eq!(scratch, [[0xa5; journal::BYTES]; 2]);
    for (store, workspace, anchor, jhead, ahead) in [
        ([0; 32], WORKSPACE, 50, None, None),
        ([2; 32], WORKSPACE, 50, None, None),
        (STORE, 0, 50, None, None),
        (STORE, WORKSPACE, 0, None, None),
        (STORE, WORKSPACE, u64::MAX, None, None),
        (STORE, WORKSPACE, 50, Some(([0; 32], 1)), None),
        (STORE, WORKSPACE, 50, Some((A, 0)), None),
        (STORE, WORKSPACE, 50, Some((A, 51)), None),
        (STORE, WORKSPACE, 50, None, Some((A, u64::MAX))),
    ] {
        assert!(matches!(
            recover::<u8>(
                STORE,
                workspace,
                store,
                anchor,
                Ok(jhead),
                Ok(ahead),
                &mut scratch,
                |_, _| panic!("invalid input read")
            ),
            Err(Error::Input)
        ));
    }
    assert!(matches!(
        recover::<u8>(
            STORE,
            WORKSPACE,
            STORE,
            50,
            Ok(None),
            Ok(Some((A, 11))),
            &mut scratch,
            |_, _| panic!("missing journal read")
        ),
        Err(Error::HeadMismatch)
    ));
    for (jhead, ahead) in [(Err(3), Ok(None)), (Ok(None), Err(4))] {
        assert!(matches!(
            recover(
                STORE,
                WORKSPACE,
                STORE,
                50,
                jhead,
                ahead,
                &mut scratch,
                |_, _| panic!("head error read")
            ),
            Err(Error::Read(3 | 4))
        ));
    }
    assert_eq!(scratch, [[0xa5; journal::BYTES]; 2]);
}

#[test]
fn rejects_missing_short_corrupt_and_rehashed_wrong_scope_history() {
    let inputs = history();
    let (head, mut objects) = chain(&inputs);
    let mut scratch = [[0; journal::BYTES]; 6];
    for (total, copied) in [(223, 224), (224, 223), (225, 224)] {
        assert!(matches!(
            recover::<u8>(
                STORE,
                WORKSPACE,
                STORE,
                50,
                Ok(head),
                Ok(Some((C, 31))),
                &mut scratch,
                |_, _| Ok((total, copied))
            ),
            Err(Error::Length)
        ));
    }
    assert!(matches!(
        recover(
            STORE,
            WORKSPACE,
            STORE,
            50,
            Ok(head),
            Ok(Some((C, 31))),
            &mut scratch,
            |_, _| Err(8u8)
        ),
        Err(Error::Read(8))
    ));
    let older = shared::raw_store::raw_store_object_id(
        &objects
            .values()
            .find(|bytes| JournalRecord::parse(*bytes).unwrap().input().sequence == 1)
            .unwrap()[..],
    );
    objects.remove(&older);
    assert!(matches!(
        restore(head, Some((C, 31)), &objects, &mut scratch),
        Err(Error::Read(9))
    ));
    let (head, mut objects) = chain(&inputs);
    objects.get_mut(&head.unwrap().0).unwrap()[96] ^= 1;
    assert!(matches!(
        restore(head, Some((C, 31)), &objects, &mut scratch),
        Err(Error::Identity)
    ));
    for field in 0..2 {
        let mut wrong = prepare(1, 1, None, A);
        if field == 0 {
            wrong.store_id = [2; 32];
        } else {
            wrong.workspace += 1;
        }
        let (head, objects) = chain(&[wrong]);
        assert!(matches!(
            restore(head, None, &objects, &mut scratch),
            Err(Error::Identity)
        ));
    }
}

#[test]
fn rejects_full_history_operation_reuse_bad_base_and_budget_exhaustion() {
    let mut inputs = history();
    inputs[4].operation_token = [1; 32];
    inputs[5].operation_token = [1; 32];
    let (head, objects) = chain(&inputs);
    let mut scratch = [[0; journal::BYTES]; 6];
    assert!(matches!(
        restore(head, Some((C, 31)), &objects, &mut scratch),
        Err(Error::ReusedOperation)
    ));
    let mut inputs = history();
    inputs[2].base = Some((A, 12));
    inputs[3].base = Some((A, 12));
    let (head, objects) = chain(&inputs);
    assert!(matches!(
        restore(head, Some((C, 31)), &objects, &mut scratch),
        Err(Error::Journal(journal::Error::Successor))
    ));
    let (head, objects) = chain(&history());
    assert!(matches!(
        restore(head, Some((C, 31)), &objects, &mut []),
        Err(Error::Incomplete)
    ));
    assert!(matches!(
        restore(head, Some((C, 31)), &objects, &mut scratch[..5]),
        Err(Error::Incomplete)
    ));
    // Actual Head observations and every persisted sequence stay inside the session boundary.
    assert!(matches!(
        restore(head, Some((C, 51)), &objects, &mut scratch),
        Err(Error::Input)
    ));
    assert!(matches!(
        restore(
            head.map(|(id, _)| (id, 31)),
            Some((C, 31)),
            &objects,
            &mut scratch
        ),
        Err(Error::HeadMismatch)
    ));
}
