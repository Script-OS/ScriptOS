//! Canonical Package Store publication journal v1 codec.
//!
//! This module is an authority-free byte codec.  It does not read or write a raw store, prove
//! durability, authenticate a caller, or grant publication authority.

use crate::package_record::{HEADER_BYTES as RECORD_HEADER_BYTES, MAX_BYTES as RECORD_MAX_BYTES};

pub const BYTES: usize = 256;
pub const HEAD_REF_DOMAIN: &[u8] = b"ScriptOS Package Publication Journal Head v1\0";

const MAGIC: [u8; 8] = *b"SOSPPJ01";
const REVISION: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    User { workspace: u64, user: u64 },
    BootServiceSet { role: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Prepare,
    Published,
    Existing,
    NotPublished,
}

impl Phase {
    fn is_terminal(self) -> bool {
        !matches!(self, Self::Prepare)
    }

    pub const fn byte(self) -> u8 {
        match self {
            Self::Prepare => 1,
            Self::Published => 2,
            Self::Existing => 3,
            Self::NotPublished => 4,
        }
    }

    pub fn parse(byte: u8) -> Result<Self, Error> {
        match byte {
            1 => Ok(Self::Prepare),
            2 => Ok(Self::Published),
            3 => Ok(Self::Existing),
            4 => Ok(Self::NotPublished),
            _ => Err(Error::InvalidPhase),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordInput {
    pub phase: Phase,
    pub sequence: u64,
    pub previous: [u8; 32],
    pub store_id: [u8; 32],
    pub caller: Caller,
    pub operation_token: [u8; 32],
    pub candidate_record: [u8; 32],
    pub package_revision: [u8; 32],
    pub candidate_bytes: u64,
    pub observed_winner: [u8; 32],
    pub observed_winner_sequence: u64,
    /// Original successful revision Ref sequence; zero in Prepare and NotPublished.
    pub publication_sequence: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    InvalidRevision,
    InvalidPhase,
    InvalidCaller,
    InvalidNamespace,
    InvalidSequence,
    InvalidField,
    InvalidCandidateLength,
    NonZeroReserved,
    Output,
    Successor,
    HashMismatch,
    OperationReuse,
    Index,
    HeadMismatch,
}

pub struct JournalRecord<'a> {
    bytes: &'a [u8],
    input: RecordInput,
}

impl<'a> JournalRecord<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() != BYTES {
            return Err(Error::Format);
        }
        if bytes[..8] != MAGIC {
            return Err(Error::Format);
        }
        if read_u16(bytes, 8) != REVISION || read_u16(bytes, 10) != BYTES as u16 {
            return Err(Error::InvalidRevision);
        }
        if !all_zero(&bytes[14..16]) {
            return Err(Error::NonZeroReserved);
        }

        let phase = Phase::parse(bytes[12])?;
        let caller = parse_caller(bytes[13], read_u64(bytes, 88), read_u64(bytes, 96))?;
        let input = RecordInput {
            phase,
            sequence: read_u64(bytes, 16),
            previous: array32(bytes, 24),
            store_id: array32(bytes, 56),
            caller,
            operation_token: array32(bytes, 104),
            candidate_record: array32(bytes, 136),
            package_revision: array32(bytes, 168),
            candidate_bytes: read_u64(bytes, 200),
            observed_winner: array32(bytes, 208),
            observed_winner_sequence: read_u64(bytes, 240),
            publication_sequence: read_u64(bytes, 248),
        };
        validate_input(&input)?;
        Ok(Self { bytes, input })
    }

    pub fn input(&self) -> RecordInput {
        self.input
    }

    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    #[cfg(feature = "package-format")]
    pub fn raw_id(&self) -> [u8; 32] {
        raw_id(self.bytes)
    }
}

pub fn encode(input: &RecordInput, output: &mut [u8]) -> Result<usize, Error> {
    validate_input(input)?;
    if output.len() < BYTES {
        return Err(Error::Output);
    }

    let mut bytes = [0u8; BYTES];
    bytes[..8].copy_from_slice(&MAGIC);
    bytes[8..10].copy_from_slice(&REVISION.to_le_bytes());
    bytes[10..12].copy_from_slice(&(BYTES as u16).to_le_bytes());
    bytes[12] = input.phase.byte();
    bytes[13] = match input.caller {
        Caller::User { .. } => 1,
        Caller::BootServiceSet { .. } => 2,
    };
    bytes[16..24].copy_from_slice(&input.sequence.to_le_bytes());
    bytes[24..56].copy_from_slice(&input.previous);
    bytes[56..88].copy_from_slice(&input.store_id);
    match input.caller {
        Caller::User { workspace, user } => {
            bytes[88..96].copy_from_slice(&workspace.to_le_bytes());
            bytes[96..104].copy_from_slice(&user.to_le_bytes());
        }
        Caller::BootServiceSet { role } => {
            bytes[96..104].copy_from_slice(&role.to_le_bytes());
        }
    }
    bytes[104..136].copy_from_slice(&input.operation_token);
    bytes[136..168].copy_from_slice(&input.candidate_record);
    bytes[168..200].copy_from_slice(&input.package_revision);
    bytes[200..208].copy_from_slice(&input.candidate_bytes.to_le_bytes());
    bytes[208..240].copy_from_slice(&input.observed_winner);
    bytes[240..248].copy_from_slice(&input.observed_winner_sequence.to_le_bytes());
    bytes[248..256].copy_from_slice(&input.publication_sequence.to_le_bytes());
    output[..BYTES].copy_from_slice(&bytes);
    Ok(BYTES)
}

/// Check one adjacent journal link.  The first record must be the canonical genesis Prepare.
#[cfg(feature = "package-format")]
pub fn check_successor(
    previous: Option<&JournalRecord<'_>>,
    next: &JournalRecord<'_>,
) -> Result<(), Error> {
    let next_input = next.input;
    let Some(previous) = previous else {
        if next_input.phase != Phase::Prepare
            || next_input.sequence != 1
            || !all_zero(&next_input.previous)
        {
            return Err(Error::Successor);
        }
        return Ok(());
    };

    let previous_input = previous.input;
    if previous_input.store_id != next_input.store_id
        || previous_input.sequence == u64::MAX - 1
        || next_input.sequence != previous_input.sequence + 1
        || next_input.phase.is_terminal() == previous_input.phase.is_terminal()
    {
        return Err(Error::Successor);
    }

    if next_input.previous != previous.raw_id() {
        return Err(Error::HashMismatch);
    }

    if previous_input.phase == Phase::Prepare {
        if previous_input.caller != next_input.caller
            || previous_input.operation_token != next_input.operation_token
            || previous_input.candidate_record != next_input.candidate_record
            || previous_input.package_revision != next_input.package_revision
            || previous_input.candidate_bytes != next_input.candidate_bytes
            || previous_input.observed_winner != next_input.observed_winner
            || previous_input.observed_winner_sequence != next_input.observed_winner_sequence
        {
            return Err(Error::Successor);
        }
    } else if previous_input.caller == next_input.caller
        && previous_input.operation_token == next_input.operation_token
    {
        return Err(Error::OperationReuse);
    }
    Ok(())
}

/// Derive the current-head publication fact from one authenticated current record and the
/// revision-index observation. Raw Ref sequences are actual commit anchor generations, NOT
/// journal ordinals. The caller must authenticate the current Head and the exact revision Ref,
/// including their current-anchor bounds. A Prepare yielding NotPublished is still pending:
/// this does not select cancellation or authorize a terminal write. Never pass a historical
/// record here. This performs no I/O and returns no capability.
pub fn reconcile_head(
    record: &JournalRecord<'_>,
    index: Option<([u8; 32], u64)>,
) -> Result<Phase, Error> {
    if let Some((id, sequence)) = index {
        if id == [0; 32] || sequence == 0 || sequence == u64::MAX {
            return Err(Error::Index);
        }
    }

    let input = record.input;
    let derived = match (input.observed_winner == [0; 32], index) {
        (true, None) => Phase::NotPublished,
        (true, Some((id, _))) if id == input.candidate_record => Phase::Published,
        (false, Some((id, sequence)))
            if id == input.observed_winner && sequence == input.observed_winner_sequence =>
        {
            Phase::Existing
        }
        _ => return Err(Error::HeadMismatch),
    };

    if input.phase.is_terminal() && input.phase != derived {
        return Err(Error::HeadMismatch);
    }
    if input.phase.is_terminal()
        && index.map_or(0, |(_, sequence)| sequence) != input.publication_sequence
    {
        return Err(Error::HeadMismatch);
    }
    Ok(derived)
}

#[cfg(feature = "package-format")]
fn raw_id(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(crate::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hasher.update(bytes);
    *hasher.finalize().as_bytes()
}

#[cfg(feature = "package-format")]
pub fn journal_head_key() -> [u8; 32] {
    *blake3::hash(HEAD_REF_DOMAIN).as_bytes()
}

#[cfg(feature = "package-format")]
pub fn revision_ref_key(revision: [u8; 32]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS Package Revision Ref v1\0");
    hasher.update(&revision);
    *hasher.finalize().as_bytes()
}

fn validate_input(input: &RecordInput) -> Result<(), Error> {
    if input.sequence == 0 || input.sequence == u64::MAX {
        return Err(Error::InvalidSequence);
    }
    if (input.sequence & 1 == 1) != (input.phase == Phase::Prepare) {
        return Err(Error::InvalidSequence);
    }
    match input.caller {
        Caller::User { workspace, user } if workspace != 0 && user != 0 => {}
        Caller::BootServiceSet { role } if role != 0 => {}
        Caller::User { .. } | Caller::BootServiceSet { .. } => return Err(Error::InvalidNamespace),
    }
    if (input.sequence == 1) != all_zero(&input.previous)
        || input.store_id == [0; 32]
        || input.operation_token == [0; 32]
        || input.candidate_record == [0; 32]
        || input.package_revision == [0; 32]
    {
        return Err(Error::InvalidField);
    }
    if input.candidate_bytes < RECORD_HEADER_BYTES as u64
        || input.candidate_bytes > RECORD_MAX_BYTES as u64
    {
        return Err(Error::InvalidCandidateLength);
    }
    if (input.observed_winner == [0; 32]) != (input.observed_winner_sequence == 0)
        || input.observed_winner_sequence == u64::MAX
        || input.publication_sequence == u64::MAX
    {
        return Err(Error::InvalidField);
    }
    match input.phase {
        Phase::Prepare if input.publication_sequence == 0 => {}
        Phase::Published if input.observed_winner == [0; 32] && input.publication_sequence != 0 => {
        }
        Phase::NotPublished
            if input.observed_winner == [0; 32] && input.publication_sequence == 0 => {}
        Phase::Existing
            if input.observed_winner != [0; 32]
                && input.publication_sequence == input.observed_winner_sequence => {}
        _ => return Err(Error::InvalidField),
    }
    Ok(())
}

fn parse_caller(kind: u8, workspace: u64, user_or_role: u64) -> Result<Caller, Error> {
    match kind {
        1 => {
            if workspace == 0 || user_or_role == 0 {
                Err(Error::InvalidNamespace)
            } else {
                Ok(Caller::User {
                    workspace,
                    user: user_or_role,
                })
            }
        }
        2 => {
            if workspace != 0 || user_or_role == 0 {
                Err(Error::InvalidNamespace)
            } else {
                Ok(Caller::BootServiceSet { role: user_or_role })
            }
        }
        _ => Err(Error::InvalidCaller),
    }
}

fn array32(bytes: &[u8], offset: usize) -> [u8; 32] {
    bytes[offset..offset + 32].try_into().unwrap()
}

fn all_zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}
