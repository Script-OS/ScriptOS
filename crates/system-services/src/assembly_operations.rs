//! The local assembler's original operation history and exact AssemblyHead recovery facts.
//!
//! The authenticated domain adapter must copy complete claimed objects into private scratch.
//! This core does not publish either Head, acquire closures, authorize an operation or choose
//! cancellation. In particular, an unchanged base while Prepare is current remains pending.

use core::convert::Infallible;
use shared::native_assembly_operation::{self as journal, JournalRecord, Kind, Phase, RecordInput};

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E = Infallible> {
    Input,
    Read(E),
    Incomplete,
    Length,
    Identity,
    ReusedOperation,
    HeadMismatch,
    Journal(journal::Error),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecoveredOperationHead {
    pub object_id: [u8; 32],
    pub ref_sequence: u64,
    pub record: RecordInput,
    pub assembly_head: Option<([u8; 32], u64)>,
    /// A Prepare observed as Committed still needs its original journal terminal.
    pub observed_phase: Phase,
}

/// Complete checked history, newest first, borrowing the adapter's bounded private scratch.
/// Historical results remain original journal facts when a later operation changes Head.
pub struct RecoveredOperations<'a> {
    records: &'a [[u8; journal::BYTES]],
    head: Option<RecoveredOperationHead>,
}

impl RecoveredOperations<'_> {
    pub fn head(&self) -> Option<RecoveredOperationHead> {
        self.head
    }

    /// The last committed selection remains effective while a later Prepare is pending.
    /// The caller must still validate the selected object and its complete retained closure.
    pub fn latest_selection(&self) -> Result<Option<[u8; 32]>, Error> {
        for bytes in self.records {
            let input = JournalRecord::parse(bytes).map_err(Error::Journal)?.input();
            if input.kind == Kind::Selection && input.phase == Phase::Committed {
                return Ok(Some(input.candidate_record));
            }
        }
        Ok(None)
    }

    /// No authorization follows from knowing a token. The original owner must independently
    /// authorize query/activation and check its complete candidate before exposing any result.
    pub fn lookup(&self, token: [u8; 32]) -> Result<Option<RecordInput>, Error> {
        if token == [0; 32] {
            return Err(Error::Input);
        }
        for bytes in self.records {
            let record = JournalRecord::parse(bytes).map_err(Error::Journal)?.input();
            if record.operation_token == token {
                return Ok(Some(record));
            }
        }
        Ok(None)
    }

    /// The Native adapter still checks every record/candidate/source claim and full closure.
    pub(crate) fn records(&self) -> &[[u8; journal::BYTES]] {
        self.records
    }
}

/// Recover both independently observed Heads and the full operation chain. `expected_store`
/// and workspace come from the authorized local context; store/anchor/Heads are authenticated
/// RawStore observations. The sole assembler performs no concurrent domain mutation.
///
/// Scratch length is the caller's independent finite history budget, not a journal field.
/// Missing history, malformed reads, unknown Head effects and reused operations are failures.
/// A failed return never creates a recovered owner or permits use of partially filled scratch.
#[allow(clippy::too_many_arguments)]
pub fn recover<'a, E>(
    expected_store: [u8; 32],
    workspace: u64,
    store: [u8; 32],
    anchor: u64,
    journal_head: Result<Option<([u8; 32], u64)>, E>,
    assembly_head: Result<Option<([u8; 32], u64)>, E>,
    history: &'a mut [[u8; journal::BYTES]],
    mut read_object: impl FnMut([u8; 32], &mut [u8]) -> Result<(u64, usize), E>,
) -> Result<RecoveredOperations<'a>, Error<E>> {
    let journal_head = journal_head.map_err(Error::Read)?;
    let assembly_head = assembly_head.map_err(Error::Read)?;
    if expected_store == [0; 32]
        || expected_store != store
        || workspace == 0
        || anchor == 0
        || anchor == u64::MAX
        || !crate::assembler_preparation::valid_ref(journal_head, anchor)
        || !crate::assembler_preparation::valid_ref(assembly_head, anchor)
    {
        return Err(Error::Input);
    }
    let Some((object_id, ref_sequence)) = journal_head else {
        if assembly_head.is_some() {
            return Err(Error::HeadMismatch);
        }
        return Ok(RecoveredOperations {
            records: &history[..0],
            head: None,
        });
    };
    let (mut cursor, mut count) = (object_id, 0);
    loop {
        if count == history.len() {
            return Err(Error::Incomplete);
        }
        let (total, copied) = read_object(cursor, &mut history[count]).map_err(Error::Read)?;
        if total != journal::BYTES as u64 || copied != journal::BYTES {
            return Err(Error::Length);
        }
        let record = JournalRecord::parse(&history[count]).map_err(Error::Journal)?;
        let input = record.input();
        if record.raw_object_id() != cursor
            || input.store_id != store
            || input.workspace != workspace
        {
            return Err(Error::Identity);
        }
        if input.sequence > history.len() as u64 {
            return Err(Error::Incomplete);
        }
        if input.sequence > ref_sequence
            || input
                .base
                .is_some_and(|(_, sequence)| sequence >= ref_sequence)
            || input.committed_head_sequence >= ref_sequence
        {
            return Err(Error::HeadMismatch);
        }
        if count != 0 {
            let newer = JournalRecord::parse(&history[count - 1]).map_err(Error::Journal)?;
            journal::check_successor(Some(&record), &newer).map_err(Error::Journal)?;
        }
        if input.phase == Phase::Prepare {
            for bytes in &history[..count] {
                let newer = JournalRecord::parse(bytes).map_err(Error::Journal)?.input();
                if newer.phase == Phase::Prepare && newer.operation_token == input.operation_token {
                    return Err(Error::ReusedOperation);
                }
            }
        }
        count += 1;
        if input.sequence == 1 {
            journal::check_successor(None, &record).map_err(Error::Journal)?;
            break;
        }
        cursor = input.previous;
    }
    let record = JournalRecord::parse(&history[0]).map_err(Error::Journal)?;
    let observed_phase =
        journal::reconcile_head(&record, assembly_head, ref_sequence).map_err(Error::Journal)?;
    Ok(RecoveredOperations {
        records: &history[..count],
        head: Some(RecoveredOperationHead {
            object_id,
            ref_sequence,
            record: record.input(),
            assembly_head,
            observed_phase,
        }),
    })
}

#[cfg(test)]
#[path = "assembly_operations_tests.rs"]
mod tests;
