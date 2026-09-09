//! Credential-domain enrollment journal and intrinsic history checks. The authenticated Identity
//! resolver supplies source facts; this module grants no cross-domain read or activation authority.
//! Attempts and rotations must extend the same Head before those operations can be enabled.

#[cfg(feature = "raw-store-format")]
use crate::{credential_record as cr, identity_creation as ic};

pub const BYTES: usize = 160;
pub const HEAD_REF_DOMAIN: &[u8] = b"ScriptOS Credential Journal Head v1\0";
const MAGIC: &[u8; 8] = b"SOSCEJ01";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Phase {
    Prepared = 1,
    Activated = 2,
    Aborted = 3,
}

// Contains secret-record references. Do not automatically format these into logs or replies.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RecordInput {
    pub phase: Phase,
    pub sequence: u64,
    /// Allocation high-water mark retained after abort, independent of UserId.
    pub credential_id: u64,
    pub previous: [u8; 32],
    pub store_id: [u8; 32],
    pub credential_record: [u8; 32],
    /// Original Identity journal event, obtained from its resolver, not Credential raw access.
    pub identity_event: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Output,
    Record,
    Identity,
    Link,
    Head,
    Incomplete,
    ReusedCreation,
}

pub struct JournalRecord<'a> {
    bytes: &'a [u8],
    input: RecordInput,
}

impl<'a> JournalRecord<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() != BYTES
            || &bytes[..8] != MAGIC
            || u16_at(bytes, 8) != 1
            || u16_at(bytes, 10) as usize != BYTES
            || bytes[13..16] != [0; 3]
        {
            return Err(Error::Format);
        }
        let input = RecordInput {
            phase: match bytes[12] {
                1 => Phase::Prepared,
                2 => Phase::Activated,
                3 => Phase::Aborted,
                _ => return Err(Error::Format),
            },
            sequence: u64_at(bytes, 16),
            credential_id: u64_at(bytes, 24),
            previous: bytes[32..64].try_into().unwrap(),
            store_id: bytes[64..96].try_into().unwrap(),
            credential_record: bytes[96..128].try_into().unwrap(),
            identity_event: bytes[128..160].try_into().unwrap(),
        };
        validate(&input)?;
        Ok(Self { bytes, input })
    }
    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }
    pub fn input(&self) -> RecordInput {
        self.input
    }
    #[cfg(feature = "raw-store-format")]
    pub fn raw_object_id(&self) -> [u8; 32] {
        raw_id(self.bytes)
    }
}

pub fn encode(input: &RecordInput, output: &mut [u8]) -> Result<usize, Error> {
    validate(input)?;
    let b = output.get_mut(..BYTES).ok_or(Error::Output)?;
    b.fill(0);
    b[..8].copy_from_slice(MAGIC);
    b[8..10].copy_from_slice(&1u16.to_le_bytes());
    b[10..12].copy_from_slice(&(BYTES as u16).to_le_bytes());
    b[12] = input.phase as u8;
    b[16..24].copy_from_slice(&input.sequence.to_le_bytes());
    b[24..32].copy_from_slice(&input.credential_id.to_le_bytes());
    b[32..64].copy_from_slice(&input.previous);
    b[64..96].copy_from_slice(&input.store_id);
    b[96..128].copy_from_slice(&input.credential_record);
    b[128..160].copy_from_slice(&input.identity_event);
    Ok(BYTES)
}

#[cfg(feature = "raw-store-format")]
pub fn head_ref_key() -> [u8; 32] {
    *blake3::hash(HEAD_REF_DOMAIN).as_bytes()
}

/// Borrowed secret record plus its original Identity creation association. No source authority.
#[cfg(feature = "raw-store-format")]
pub struct HistoryEntry<'a> {
    journal: JournalRecord<'a>,
    credential: cr::CredentialRecord<'a>,
    identity: ic::CreationRecord<'a>,
}

#[cfg(feature = "raw-store-format")]
impl<'a> HistoryEntry<'a> {
    pub fn parse(
        journal: &'a [u8],
        credential: &'a [u8],
        identity_event: &'a [u8],
        user: &[u8],
    ) -> Result<Self, Error> {
        let journal = JournalRecord::parse(journal)?;
        // Bound both records before any hash. Never echo record bytes in errors.
        let credential = cr::CredentialRecord::parse(credential).map_err(|_| Error::Record)?;
        let identity = ic::CreationRecord::parse(identity_event).map_err(|_| Error::Identity)?;
        let fields = credential.input();
        let (state, identity_phase, changed_sequence) = match journal.input.phase {
            Phase::Prepared => (cr::State::Prepared, ic::Phase::Prepare, 1),
            Phase::Activated => (cr::State::Active, ic::Phase::Created, 2),
            Phase::Aborted => (cr::State::Revoked, ic::Phase::Aborted, 2),
        };
        if raw_id(credential.as_bytes()) != journal.input.credential_record
            || fields.credential_id != journal.input.credential_id
            || fields.credential_generation != 1
            || fields.changed_sequence != changed_sequence
            || fields.state != state
            || fields.failure_window != cr::FailureWindow::EMPTY
        {
            return Err(Error::Record);
        }
        if identity.raw_object_id() != journal.input.identity_event
            || identity.input().phase != identity_phase
        {
            return Err(Error::Identity);
        }
        credential
            .check_identity_creation(&identity, user)
            .map_err(|_| Error::Identity)?;
        Ok(Self {
            journal,
            credential,
            identity,
        })
    }
    pub fn journal(&self) -> &JournalRecord<'a> {
        &self.journal
    }
    pub fn credential(&self) -> &cr::CredentialRecord<'a> {
        &self.credential
    }
    pub fn identity(&self) -> &ic::CreationRecord<'a> {
        &self.identity
    }
}

/// Adjacent enrollment steps, with both immutable credential and Identity source linkage intact.
#[cfg(feature = "raw-store-format")]
pub fn check_successor(previous: &HistoryEntry<'_>, next: &HistoryEntry<'_>) -> Result<(), Error> {
    let old = previous.journal.input;
    let new = next.journal.input;
    if old.store_id != new.store_id
        || new.previous != previous.journal.raw_object_id()
        || old.sequence.checked_add(1) != Some(new.sequence)
    {
        return Err(Error::Link);
    }
    if old.phase == Phase::Prepared {
        if new.phase == Phase::Prepared || old.credential_id != new.credential_id {
            return Err(Error::Link);
        }
        cr::check_same_version_successor(&previous.credential, &next.credential)
            .map_err(|_| Error::Record)?;
        ic::check_successor(&previous.identity, &next.identity).map_err(|_| Error::Identity)?;
    } else if new.phase != Phase::Prepared
        || old.credential_id.checked_add(1) != Some(new.credential_id)
    {
        return Err(Error::Link);
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct HistorySummary {
    pub latest: Option<RecordInput>,
    pub active_credentials: u64,
}

/// Intrinsic complete v1 enrollment history, oldest first. Caller acquisition is separately bounded.
/// Head None must be verified absence. Source Identity events must independently belong to its
/// actual recovered Head history; correctly hashed orphan events are not authority. This bounded
/// quadratic check neither reads disk nor allocates, and introduces no second persistent index.
#[cfg(feature = "raw-store-format")]
pub fn check_history(
    store: [u8; 32],
    head: Option<[u8; 32]>,
    entries: &[HistoryEntry<'_>],
    max_records: u64,
) -> Result<HistorySummary, Error> {
    if store == [0; 32] || head == Some([0; 32]) {
        return Err(Error::Head);
    }
    if entries.len() as u64 > max_records {
        return Err(Error::Incomplete);
    }
    let Some(head) = head else {
        return if entries.is_empty() {
            Ok(HistorySummary {
                latest: None,
                active_credentials: 0,
            })
        } else {
            Err(Error::Head)
        };
    };
    let first = entries.first().ok_or(Error::Incomplete)?;
    if first.journal.input.sequence != 1 {
        return Err(Error::Incomplete);
    }
    let last = entries.last().ok_or(Error::Incomplete)?;
    if last.journal.raw_object_id() != head {
        return Err(Error::Head);
    }
    let mut active_credentials = 0;
    for (index, entry) in entries.iter().enumerate() {
        if entry.journal.input.store_id != store {
            return Err(Error::Link);
        }
        if index != 0 {
            check_successor(&entries[index - 1], entry)?;
        }
        if entry.journal.input.phase == Phase::Prepared {
            let candidate = entry.credential.input();
            for old in &entries[..index] {
                let earlier = old.credential.input();
                if old.journal.input.phase == Phase::Prepared
                    && earlier.identity_store == candidate.identity_store
                    && earlier.user_id == candidate.user_id
                {
                    return Err(Error::ReusedCreation);
                }
            }
        } else if entry.journal.input.phase == Phase::Activated {
            active_credentials += 1;
        }
    }
    Ok(HistorySummary {
        latest: Some(last.journal.input),
        active_credentials,
    })
}

fn validate(input: &RecordInput) -> Result<(), Error> {
    if input.sequence == 0
        || input.credential_id == 0
        || input.store_id == [0; 32]
        || input.credential_record == [0; 32]
        || input.identity_event == [0; 32]
        || (input.phase == Phase::Prepared) != (input.sequence % 2 == 1)
        || (input.phase == Phase::Prepared && input.sequence.checked_add(1).is_none())
        || (input.sequence == 1) != (input.previous == [0; 32])
        || (input.sequence == 1 && input.credential_id != 1)
    {
        return Err(Error::Format);
    }
    Ok(())
}
#[cfg(feature = "raw-store-format")]
fn raw_id(bytes: &[u8]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(crate::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(bytes);
    *hash.finalize().as_bytes()
}
fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
