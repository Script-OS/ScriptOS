//! Package's owned publication journal recovery. Inputs must come from its authenticated raw
//! domain. This checks history and immutable publication indices, not candidate contents,
//! current trust, caller authorization or service Ready.

use core::convert::Infallible;
use shared::package_publication::{self as journal, Caller, JournalRecord, Phase, RecordInput};

pub const MAX_HISTORY_RECORDS: usize = shared::system_boot::PACKAGE_MAX_HISTORY_RECORDS as usize;

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E = Infallible> {
    Source(E),
    Input,
    Incomplete,
    ObjectLength,
    Identity,
    ReusedOperation,
    Index,
    Journal(journal::Error),
    NotRecovered,
}

/// Historical Head plus its current index observation. A Prepare remains pending even when
/// `observed_phase` is Published or NotPublished; this never authorizes a terminal write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecoveredHead {
    pub object_id: [u8; 32],
    pub ref_sequence: u64,
    pub record: RecordInput,
    pub index: Option<([u8; 32], u64)>,
    pub observed_phase: Phase,
}

/// Fixed root-local storage for complete original journal bytes, newest first. No heap or
/// persistent lookup index is needed. Failed reloads revoke all previous query observations.
pub struct RecoveredJournal {
    records: [[u8; journal::BYTES]; MAX_HISTORY_RECORDS],
    count: usize,
    recovered: bool,
    head: Option<RecoveredHead>,
}

impl RecoveredJournal {
    pub const fn new() -> Self {
        Self {
            records: [[0; journal::BYTES]; MAX_HISTORY_RECORDS],
            count: 0,
            recovered: false,
            head: None,
        }
    }

    pub fn invalidate(&mut self) {
        self.recovered = false;
        self.count = 0;
        self.head = None;
    }

    /// `anchor_generation` and Head are independently observed in the current raw session.
    /// This root exclusively owns the Package domain and performs no mutation during recovery;
    /// unrelated domains may advance the anchor. Ref sequences are anchor generations, not
    /// journal ordinals. Only authenticated ReadRef absence is None. Object callbacks copy the
    /// complete claimed object and return its original (total length, copied length).
    ///
    /// All history, including unrelated operations, is checked before any query succeeds.
    /// Published/Existing indices are immutable; historical NotPublished is never reconciled
    /// against today's index. Contents, claims, current trust and actual IPC custody are separate
    /// obligations of the adapter. Source failures are retained, never treated as absence.
    pub fn recover<E>(
        &mut self,
        store_id: [u8; 32],
        anchor_generation: u64,
        head: Result<Option<([u8; 32], u64)>, E>,
        max_records: u64,
        mut read_object: impl FnMut([u8; 32], &mut [u8]) -> Result<(u64, usize), E>,
        mut read_ref: impl FnMut([u8; 32]) -> Result<Option<([u8; 32], u64)>, E>,
    ) -> Result<Option<RecoveredHead>, Error<E>> {
        self.invalidate();
        let head = head.map_err(Error::Source)?;
        if store_id == [0; 32]
            || anchor_generation == 0
            || anchor_generation == u64::MAX
            || !valid_ref(head, anchor_generation)
        {
            return Err(Error::Input);
        }
        let Some((head_id, head_sequence)) = head else {
            self.recovered = true;
            return Ok(None);
        };
        let limit = max_records.min(MAX_HISTORY_RECORDS as u64) as usize;
        let mut cursor = head_id;
        loop {
            if self.count == limit {
                return Err(Error::Incomplete);
            }
            let slot = &mut self.records[self.count];
            let (total, copied) = read_object(cursor, slot).map_err(Error::Source)?;
            if total != journal::BYTES as u64 || copied != journal::BYTES {
                return Err(Error::ObjectLength);
            }
            let current = JournalRecord::parse(slot).map_err(Error::Journal)?;
            let input = current.input();
            if current.raw_id() != cursor || input.store_id != store_id {
                return Err(Error::Identity);
            }
            if input.sequence > limit as u64 {
                return Err(Error::Incomplete);
            }
            // Stored observations precede immutable journal publication and its Head CAS.
            // This is only a bound: raw anchor generations are not journal ordinals.
            if input.sequence > head_sequence
                || input.observed_winner_sequence >= head_sequence
                || input.publication_sequence >= head_sequence
            {
                return Err(Error::Index);
            }
            // End the mutable slot borrow before inspecting the already-read immutable prefix.
            if self.count != 0 {
                let current =
                    JournalRecord::parse(&self.records[self.count]).map_err(Error::Journal)?;
                let newer =
                    JournalRecord::parse(&self.records[self.count - 1]).map_err(Error::Journal)?;
                journal::check_successor(Some(&current), &newer).map_err(Error::Journal)?;
            }
            if input.phase == Phase::Prepare {
                for newer in &self.records[..self.count] {
                    let newer = JournalRecord::parse(newer).map_err(Error::Journal)?.input();
                    if newer.phase == Phase::Prepare
                        && newer.caller == input.caller
                        && newer.operation_token == input.operation_token
                    {
                        return Err(Error::ReusedOperation);
                    }
                }
            }
            self.count += 1;
            if input.sequence == 1 {
                let first =
                    JournalRecord::parse(&self.records[self.count - 1]).map_err(Error::Journal)?;
                journal::check_successor(None, &first).map_err(Error::Journal)?;
                break;
            }
            cursor = input.previous;
        }
        let mut head_index = None;
        for (position, bytes) in self.records[..self.count].iter().enumerate() {
            let record = JournalRecord::parse(bytes).map_err(Error::Journal)?;
            let input = record.input();
            if position == 0 || matches!(input.phase, Phase::Published | Phase::Existing) {
                let index = read_ref(journal::revision_ref_key(input.package_revision))
                    .map_err(Error::Source)?;
                if !valid_ref(index, anchor_generation) {
                    return Err(Error::Index);
                }
                if matches!(input.phase, Phase::Published | Phase::Existing) {
                    let winner = if input.phase == Phase::Published {
                        input.candidate_record
                    } else {
                        input.observed_winner
                    };
                    if index != Some((winner, input.publication_sequence)) {
                        return Err(Error::Index);
                    }
                }
                if position == 0 {
                    head_index = index;
                }
            }
        }
        let record = JournalRecord::parse(&self.records[0]).map_err(Error::Journal)?;
        let observed_phase =
            journal::reconcile_head(&record, head_index).map_err(Error::Journal)?;
        if record.input().phase == Phase::Prepare
            && observed_phase == Phase::Published
            && head_index.is_some_and(|(_, sequence)| sequence <= head_sequence)
        {
            // A previously absent revision can only be published after Prepare's Head CAS.
            return Err(Error::Index);
        }
        let observation = RecoveredHead {
            object_id: head_id,
            ref_sequence: head_sequence,
            record: record.input(),
            index: head_index,
            observed_phase,
        };
        self.head = Some(observation);
        self.recovered = true;
        Ok(Some(observation))
    }

    pub fn head(&self) -> Result<Option<RecoveredHead>, Error> {
        if !self.recovered {
            return Err(Error::NotRecovered);
        }
        Ok(self.head)
    }

    /// Original recovered bytes for the adapter's remaining record/claim/closure checks.
    /// This exposes no publication or current-trust authority; a failed adapter must invalidate.
    pub(crate) fn records(&self) -> Option<&[[u8; journal::BYTES]]> {
        self.recovered.then_some(&self.records[..self.count])
    }

    /// Returns original historical metadata only. The caller must separately authorize the
    /// current request and recheck package contents/trust before returning any admission result.
    pub fn lookup(&self, caller: Caller, token: [u8; 32]) -> Result<Option<RecordInput>, Error> {
        if !self.recovered {
            return Err(Error::NotRecovered);
        }
        if token == [0; 32]
            || matches!(
                caller,
                Caller::User { workspace: 0, .. }
                    | Caller::User { user: 0, .. }
                    | Caller::BootServiceSet { role: 0 }
            )
        {
            return Err(Error::Input);
        }
        for bytes in &self.records[..self.count] {
            let input = JournalRecord::parse(bytes).map_err(Error::Journal)?.input();
            if input.caller == caller && input.operation_token == token {
                return Ok(Some(input));
            }
        }
        Ok(None)
    }

    /// Newest Published or Existing terminal for this exact revision. Prepare and NotPublished
    /// are not publication. Contents, current trust and assembler admission stay separate.
    pub fn publication(&self, package_revision: [u8; 32]) -> Result<Option<RecordInput>, Error> {
        if !self.recovered {
            return Err(Error::NotRecovered);
        }
        if package_revision == [0; 32] {
            return Err(Error::Input);
        }
        for bytes in &self.records[..self.count] {
            let input = JournalRecord::parse(bytes).map_err(Error::Journal)?.input();
            if matches!(input.phase, Phase::Published | Phase::Existing)
                && input.package_revision == package_revision
            {
                return Ok(Some(input));
            }
        }
        Ok(None)
    }
}

fn valid_ref(value: Option<([u8; 32], u64)>, anchor: u64) -> bool {
    value.is_none_or(|(id, sequence)| {
        id != [0; 32] && sequence != 0 && sequence != u64::MAX && sequence <= anchor
    })
}

#[cfg(test)]
#[path = "package_recovery_tests.rs"]
mod tests;
