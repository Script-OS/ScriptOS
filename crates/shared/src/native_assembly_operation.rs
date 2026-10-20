//! Authority-free codec for the assembler's Assembly and Selection operation journal.
//!
//! This module represents canonical journal facts only. It performs no I/O, retains no objects,
//! authenticates no history, and grants no Assembly or publication authority.

pub const BYTES: usize = 224;
pub const HEAD_REF_DOMAIN: &[u8] = b"ScriptOS Assembly Operation Head v1\0";

const MAGIC: [u8; 8] = *b"SOSAOJ02";
const REVISION: u16 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Assembly,
    Selection,
}

impl Kind {
    const fn byte(self) -> u8 {
        match self {
            Self::Assembly => 1,
            Self::Selection => 2,
        }
    }

    fn parse(byte: u8) -> Result<Self, Error> {
        match byte {
            1 => Ok(Self::Assembly),
            2 => Ok(Self::Selection),
            _ => Err(Error::InvalidField),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Prepare,
    Committed,
    Aborted,
}

impl Phase {
    pub const fn byte(self) -> u8 {
        match self {
            Self::Prepare => 1,
            Self::Committed => 2,
            Self::Aborted => 3,
        }
    }

    fn parse(byte: u8) -> Result<Self, Error> {
        match byte {
            1 => Ok(Self::Prepare),
            2 => Ok(Self::Committed),
            3 => Ok(Self::Aborted),
            _ => Err(Error::InvalidPhase),
        }
    }

    const fn is_terminal(self) -> bool {
        !matches!(self, Self::Prepare)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    InvalidPhase,
    InvalidSequence,
    InvalidField,
    InvalidBase,
    InvalidCandidateLength,
    NonZeroReserved,
    Output,
    Successor,
    HashMismatch,
    OperationReuse,
    HeadMismatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordInput {
    pub kind: Kind,
    pub phase: Phase,
    pub sequence: u64,
    pub previous: [u8; 32],
    pub store_id: [u8; 32],
    pub workspace: u64,
    pub operation_token: [u8; 32],
    pub base: Option<([u8; 32], u64)>,
    pub candidate_record: [u8; 32],
    pub candidate_bytes: u64,
    pub committed_head_sequence: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JournalRecord<'a> {
    bytes: &'a [u8],
    input: RecordInput,
}

impl<'a> JournalRecord<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() != BYTES
            || bytes[..8] != MAGIC
            || read_u16(bytes, 8) != REVISION
            || read_u16(bytes, 10) as usize != BYTES
        {
            return Err(Error::Format);
        }
        if bytes[14..16].iter().any(|byte| *byte != 0)
            || bytes[216..224].iter().any(|byte| *byte != 0)
        {
            return Err(Error::NonZeroReserved);
        }
        let base_id = array32(bytes, 128);
        let base_sequence = read_u64(bytes, 160);
        let base = match (base_id == [0; 32], base_sequence == 0) {
            (true, true) => None,
            (false, false) => Some((base_id, base_sequence)),
            _ => return Err(Error::InvalidBase),
        };
        let input = RecordInput {
            kind: Kind::parse(bytes[13])?,
            phase: Phase::parse(bytes[12])?,
            sequence: read_u64(bytes, 16),
            previous: array32(bytes, 24),
            store_id: array32(bytes, 56),
            workspace: read_u64(bytes, 88),
            operation_token: array32(bytes, 96),
            base,
            candidate_record: array32(bytes, 168),
            candidate_bytes: read_u64(bytes, 200),
            committed_head_sequence: read_u64(bytes, 208),
        };
        validate_input(&input)?;
        Ok(Self { bytes, input })
    }

    pub const fn input(self) -> RecordInput {
        self.input
    }

    pub const fn as_bytes(self) -> &'a [u8] {
        self.bytes
    }

    #[cfg(feature = "package-format")]
    pub fn raw_object_id(self) -> [u8; 32] {
        crate::raw_store::raw_store_object_id(self.bytes)
    }
}

/// Validate every field and output capacity before writing any bytes.
pub fn encode(input: RecordInput, output: &mut [u8]) -> Result<usize, Error> {
    validate_input(&input)?;
    if output.len() < BYTES {
        return Err(Error::Output);
    }

    let mut bytes = [0u8; BYTES];
    bytes[..8].copy_from_slice(&MAGIC);
    bytes[8..10].copy_from_slice(&REVISION.to_le_bytes());
    bytes[10..12].copy_from_slice(&(BYTES as u16).to_le_bytes());
    bytes[12] = input.phase.byte();
    bytes[13] = input.kind.byte();
    bytes[16..24].copy_from_slice(&input.sequence.to_le_bytes());
    bytes[24..56].copy_from_slice(&input.previous);
    bytes[56..88].copy_from_slice(&input.store_id);
    bytes[88..96].copy_from_slice(&input.workspace.to_le_bytes());
    bytes[96..128].copy_from_slice(&input.operation_token);
    if let Some((base_id, base_sequence)) = input.base {
        bytes[128..160].copy_from_slice(&base_id);
        bytes[160..168].copy_from_slice(&base_sequence.to_le_bytes());
    }
    bytes[168..200].copy_from_slice(&input.candidate_record);
    bytes[200..208].copy_from_slice(&input.candidate_bytes.to_le_bytes());
    bytes[208..216].copy_from_slice(&input.committed_head_sequence.to_le_bytes());
    output[..BYTES].copy_from_slice(&bytes);
    Ok(BYTES)
}

/// Validate the shape and adjacent transition of two authenticated journal records.
#[cfg(feature = "package-format")]
pub fn check_successor(
    previous: Option<&JournalRecord<'_>>,
    next: &JournalRecord<'_>,
) -> Result<(), Error> {
    let next_input = next.input;
    let Some(previous) = previous else {
        if next_input.kind != Kind::Assembly
            || next_input.phase != Phase::Prepare
            || next_input.sequence != 1
            || next_input.base.is_some()
            || next_input.previous != [0; 32]
        {
            return Err(Error::Successor);
        }
        return Ok(());
    };

    let previous_input = previous.input;
    if previous_input.store_id != next_input.store_id
        || previous_input.workspace != next_input.workspace
        || previous_input.sequence.checked_add(1) != Some(next_input.sequence)
        || previous_input.phase.is_terminal() == next_input.phase.is_terminal()
    {
        return Err(Error::Successor);
    }
    if next_input.previous != previous.raw_object_id() {
        return Err(Error::HashMismatch);
    }

    if previous_input.phase == Phase::Prepare {
        if next_input.kind != previous_input.kind
            || next_input.operation_token != previous_input.operation_token
            || next_input.base != previous_input.base
            || next_input.candidate_record != previous_input.candidate_record
            || next_input.candidate_bytes != previous_input.candidate_bytes
        {
            return Err(Error::Successor);
        }
    } else {
        if next_input.operation_token == previous_input.operation_token {
            return Err(Error::OperationReuse);
        }
        let result =
            if previous_input.phase == Phase::Committed && previous_input.kind == Kind::Assembly {
                Some((
                    previous_input.candidate_record,
                    previous_input.committed_head_sequence,
                ))
            } else {
                previous_input.base
            };
        if next_input.base != result {
            return Err(Error::Successor);
        }
    }
    Ok(())
}

/// Reconcile a journal record with a supplied current-head fact and authenticated journal Ref.
/// This derives a phase only; a Prepare matching its base remains pending, not aborted.
pub fn reconcile_head(
    record: &JournalRecord<'_>,
    actual_head: Option<([u8; 32], u64)>,
    journal_head_ref_sequence: u64,
) -> Result<Phase, Error> {
    if journal_head_ref_sequence == 0 || journal_head_ref_sequence == u64::MAX {
        return Err(Error::HeadMismatch);
    }
    if let Some((id, sequence)) = actual_head {
        if id == [0; 32] || sequence == 0 || sequence == u64::MAX {
            return Err(Error::HeadMismatch);
        }
    }
    let input = record.input;
    let base_sequence = input.base.map_or(0, |(_, sequence)| sequence);
    if base_sequence >= journal_head_ref_sequence {
        return Err(Error::HeadMismatch);
    }
    match (input.kind, input.phase) {
        (Kind::Selection, Phase::Prepare | Phase::Committed | Phase::Aborted)
            if actual_head == input.base =>
        {
            Ok(input.phase)
        }
        (Kind::Assembly, Phase::Prepare) if actual_head == input.base => Ok(Phase::Prepare),
        (Kind::Assembly, Phase::Prepare)
            if actual_head.is_some_and(|(id, sequence)| {
                id == input.candidate_record && sequence > journal_head_ref_sequence
            }) =>
        {
            Ok(Phase::Committed)
        }
        (Kind::Assembly, Phase::Committed)
            if actual_head == Some((input.candidate_record, input.committed_head_sequence))
                && input.committed_head_sequence < journal_head_ref_sequence =>
        {
            Ok(Phase::Committed)
        }
        (Kind::Assembly, Phase::Aborted) if actual_head == input.base => Ok(Phase::Aborted),
        _ => Err(Error::HeadMismatch),
    }
}

#[cfg(feature = "package-format")]
pub fn journal_head_key() -> [u8; 32] {
    *blake3::hash(HEAD_REF_DOMAIN).as_bytes()
}

fn validate_input(input: &RecordInput) -> Result<(), Error> {
    if input.sequence == 0
        || input.sequence == u64::MAX
        || (input.sequence & 1 == 1) != (input.phase == Phase::Prepare)
        || (input.sequence == 1) != (input.previous == [0; 32])
    {
        return Err(Error::InvalidSequence);
    }
    if input.store_id == [0; 32]
        || input.workspace == 0
        || input.operation_token == [0; 32]
        || input.candidate_record == [0; 32]
    {
        return Err(Error::InvalidField);
    }
    if let Some((base_id, base_sequence)) = input.base {
        if base_id == [0; 32]
            || base_sequence == 0
            || base_sequence == u64::MAX
            || base_id == input.candidate_record
        {
            return Err(Error::InvalidBase);
        }
    }
    if input.sequence == 1 && input.base.is_some() {
        return Err(Error::InvalidBase);
    }
    if match input.kind {
        Kind::Assembly => {
            input.candidate_bytes < crate::native_assembly::HEADER_BYTES as u64
                || input.candidate_bytes > crate::native_assembly::MAX_BYTES as u64
        }
        Kind::Selection => {
            input.candidate_bytes != crate::blueprint_selection::SELECTION_BYTES as u64
                || input.base.is_none()
        }
    } {
        return Err(Error::InvalidCandidateLength);
    }
    match (input.kind, input.phase) {
        (_, Phase::Prepare | Phase::Aborted) if input.committed_head_sequence == 0 => Ok(()),
        (Kind::Selection, Phase::Committed) if input.committed_head_sequence == 0 => Ok(()),
        (Kind::Assembly, Phase::Committed)
            if input.committed_head_sequence != 0
                && input.committed_head_sequence != u64::MAX
                && input.committed_head_sequence
                    > input.base.map_or(0, |(_, sequence)| sequence) =>
        {
            Ok(())
        }
        _ => Err(Error::InvalidField),
    }
}

fn array32(bytes: &[u8], offset: usize) -> [u8; 32] {
    bytes[offset..offset + 32].try_into().unwrap()
}
fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}
fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    // Synthetic journal/Head facts only; these tests do not prove durable publication.

    fn record(
        phase: Phase,
        sequence: u64,
        previous: [u8; 32],
        base: Option<([u8; 32], u64)>,
    ) -> RecordInput {
        RecordInput {
            kind: Kind::Assembly,
            phase,
            sequence,
            previous,
            store_id: [1; 32],
            workspace: 7,
            operation_token: [2; 32],
            base,
            candidate_record: [3; 32],
            candidate_bytes: crate::native_assembly::HEADER_BYTES as u64,
            committed_head_sequence: if phase == Phase::Committed { 2 } else { 0 },
        }
    }

    fn encode_record(input: RecordInput) -> [u8; BYTES] {
        let mut bytes = [0u8; BYTES];
        assert_eq!(encode(input, &mut bytes), Ok(BYTES));
        bytes
    }

    #[test]
    fn layout_round_trip_and_strict_length() {
        let input = record(Phase::Prepare, 1, [0; 32], None);
        let bytes = encode_record(input);
        assert_eq!(&bytes[..8], b"SOSAOJ02");
        assert_eq!(JournalRecord::parse(&bytes).unwrap().input(), input);
        let mut old = bytes;
        old[..8].copy_from_slice(b"SOSAOJ01");
        old[8..10].copy_from_slice(&1u16.to_le_bytes());
        assert_eq!(JournalRecord::parse(&old), Err(Error::Format));
        assert_eq!(
            JournalRecord::parse(&bytes[..BYTES - 1]),
            Err(Error::Format)
        );
        let mut trailing = bytes.to_vec();
        trailing.push(0);
        assert_eq!(JournalRecord::parse(&trailing), Err(Error::Format));
    }

    #[test]
    fn parse_rejects_reserved_and_unknown_phase() {
        let mut bytes = encode_record(record(Phase::Prepare, 1, [0; 32], None));
        bytes[14] = 1;
        assert_eq!(JournalRecord::parse(&bytes), Err(Error::NonZeroReserved));
        bytes[14] = 0;
        bytes[13] = 9;
        assert_eq!(JournalRecord::parse(&bytes), Err(Error::InvalidField));
        bytes[13] = Kind::Assembly.byte();
        bytes[12] = 9;
        assert_eq!(JournalRecord::parse(&bytes), Err(Error::InvalidPhase));
    }

    #[test]
    fn encode_failure_does_not_modify_output() {
        let mut output = [0xa5; BYTES];
        let mut invalid = record(Phase::Prepare, 1, [0; 32], None);
        invalid.workspace = 0;
        assert_eq!(encode(invalid, &mut output), Err(Error::InvalidField));
        assert!(output.iter().all(|byte| *byte == 0xa5));
        assert_eq!(
            encode(
                record(Phase::Prepare, 1, [0; 32], None),
                &mut output[..BYTES - 1]
            ),
            Err(Error::Output)
        );
        assert!(output.iter().all(|byte| *byte == 0xa5));
    }

    #[test]
    fn rejects_invalid_sequence_base_and_no_change() {
        let mut input = record(Phase::Prepare, 3, [4; 32], Some(([3; 32], 1)));
        assert_eq!(encode(input, &mut [0; BYTES]), Err(Error::InvalidBase));
        input.base = Some(([4; 32], u64::MAX));
        input.candidate_record = [3; 32];
        assert_eq!(encode(input, &mut [0; BYTES]), Err(Error::InvalidBase));
        input.base = Some(([4; 32], 1));
        input.candidate_record = [5; 32];
        input.sequence = 2;
        assert_eq!(encode(input, &mut [0; BYTES]), Err(Error::InvalidSequence));
    }

    #[test]
    fn selection_requires_committed_assembly_base_and_exact_length() {
        let mut input = record(Phase::Prepare, 3, [4; 32], Some(([6; 32], 2)));
        input.kind = Kind::Selection;
        input.candidate_bytes = crate::blueprint_selection::SELECTION_BYTES as u64;
        assert_eq!(encode(input, &mut [0; BYTES]), Ok(BYTES));
        input.base = None;
        assert_eq!(
            encode(input, &mut [0; BYTES]),
            Err(Error::InvalidCandidateLength)
        );
        input.base = Some(([6; 32], 2));
        input.candidate_bytes += 1;
        assert_eq!(
            encode(input, &mut [0; BYTES]),
            Err(Error::InvalidCandidateLength)
        );
        input.candidate_bytes -= 1;
        input.phase = Phase::Committed;
        input.sequence = 4;
        input.committed_head_sequence = 3;
        assert_eq!(encode(input, &mut [0; BYTES]), Err(Error::InvalidField));
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn successor_checks_link_and_preserves_operation_facts() {
        let prep_bytes = encode_record(record(Phase::Prepare, 1, [0; 32], None));
        let prep = JournalRecord::parse(&prep_bytes).unwrap();
        let mut terminal_input = record(Phase::Committed, 2, prep.raw_object_id(), None);
        terminal_input.committed_head_sequence = 2;
        let terminal_bytes = encode_record(terminal_input);
        let terminal = JournalRecord::parse(&terminal_bytes).unwrap();
        assert_eq!(check_successor(None, &prep), Ok(()));
        assert_eq!(check_successor(Some(&prep), &terminal), Ok(()));
        let mut bad = terminal_input;
        bad.operation_token = [8; 32];
        let bad_bytes = encode_record(bad);
        let bad_record = JournalRecord::parse(&bad_bytes).unwrap();
        assert_eq!(
            check_successor(Some(&prep), &bad_record),
            Err(Error::Successor)
        );
        bad = terminal_input;
        bad.previous = [9; 32];
        let bad_bytes = encode_record(bad);
        let bad_record = JournalRecord::parse(&bad_bytes).unwrap();
        assert_eq!(
            check_successor(Some(&prep), &bad_record),
            Err(Error::HashMismatch)
        );
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn selection_terminal_keeps_assembly_head_and_rejects_kind_switch() {
        let first = encode_record(record(Phase::Prepare, 1, [0; 32], None));
        let first = JournalRecord::parse(&first).unwrap();
        let assembly_end = encode_record(record(Phase::Committed, 2, first.raw_object_id(), None));
        let assembly_end = JournalRecord::parse(&assembly_end).unwrap();
        let mut selection = record(
            Phase::Prepare,
            3,
            assembly_end.raw_object_id(),
            Some(([3; 32], 2)),
        );
        selection.kind = Kind::Selection;
        selection.operation_token = [4; 32];
        selection.candidate_record = [5; 32];
        selection.candidate_bytes = crate::blueprint_selection::SELECTION_BYTES as u64;
        selection.committed_head_sequence = 0;
        let selection_bytes = encode_record(selection);
        let selection_record = JournalRecord::parse(&selection_bytes).unwrap();
        assert_eq!(
            check_successor(Some(&assembly_end), &selection_record),
            Ok(())
        );
        let terminal = RecordInput {
            phase: Phase::Committed,
            sequence: 4,
            previous: selection_record.raw_object_id(),
            ..selection
        };
        let terminal_bytes = encode_record(terminal);
        let terminal_record = JournalRecord::parse(&terminal_bytes).unwrap();
        assert_eq!(
            check_successor(Some(&selection_record), &terminal_record),
            Ok(())
        );
        assert_eq!(
            reconcile_head(&terminal_record, Some(([3; 32], 2)), 5),
            Ok(Phase::Committed)
        );
        assert_eq!(
            reconcile_head(&terminal_record, Some(([3; 32], 3)), 5),
            Err(Error::HeadMismatch)
        );

        let wrong_kind = RecordInput {
            kind: Kind::Assembly,
            candidate_bytes: crate::native_assembly::HEADER_BYTES as u64,
            committed_head_sequence: 3,
            ..terminal
        };
        let wrong_bytes = encode_record(wrong_kind);
        let wrong_record = JournalRecord::parse(&wrong_bytes).unwrap();
        assert_eq!(
            check_successor(Some(&selection_record), &wrong_record),
            Err(Error::Successor)
        );
    }

    #[test]
    fn prepare_matching_base_remains_pending() {
        let input = record(Phase::Prepare, 3, [4; 32], Some(([6; 32], 2)));
        let bytes = encode_record(input);
        let parsed = JournalRecord::parse(&bytes).unwrap();
        assert_eq!(reconcile_head(&parsed, input.base, 4), Ok(Phase::Prepare));
        assert_eq!(
            reconcile_head(&parsed, Some(([3; 32], 5)), 4),
            Ok(Phase::Committed)
        );
    }

    #[test]
    fn terminal_reconciliation_requires_exact_head_sequence() {
        let mut input = record(Phase::Committed, 4, [5; 32], Some(([6; 32], 2)));
        input.committed_head_sequence = 3;
        let bytes = encode_record(input);
        let parsed = JournalRecord::parse(&bytes).unwrap();
        assert_eq!(
            reconcile_head(&parsed, Some(([3; 32], 3)), 6),
            Ok(Phase::Committed)
        );
        assert_eq!(
            reconcile_head(&parsed, Some(([3; 32], 4)), 6),
            Err(Error::HeadMismatch)
        );
    }
}
