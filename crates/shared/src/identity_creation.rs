//! Immutable Identity creation journal framing and creation-chain consistency checks.
//! Only the Identity domain's recovered Head CAS makes a Created entry a UserCreatedFact.
//! Neither these bytes nor a successful check authenticate a caller, credential or membership.

#[cfg(feature = "raw-store-format")]
use crate::{
    assembly_data_grant::PrincipalRef,
    identity_membership::{MembershipRecord, State as MembershipState},
    identity_user_record::{UserRecord, UserState},
    kernel_abi::ReceivedSubjectKind,
};

pub const BYTES: usize = 176;
pub const HEAD_REF_DOMAIN: &[u8] = b"ScriptOS Identity Journal Head v1\0";
const MAGIC: &[u8; 8] = b"SOSICJ01";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Phase {
    Prepare = 1,
    Created = 2,
    Aborted = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CreationKind {
    Bootstrap = 1,
    Managed = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordInput {
    pub phase: Phase,
    pub kind: CreationKind,
    /// Journal ordinal, not the raw Ref sequence or raw operation ID.
    pub sequence: u64,
    /// Durable allocation high-water mark, retained even on abort; never a reusable slot.
    pub reserved_user_id: u64,
    pub previous: [u8; 32],
    pub store_id: [u8; 32],
    pub user_record: [u8; 32],
    /// Optional original Identity-domain membership object; zero means no initial membership.
    pub initial_membership: [u8; 32],
    /// Sanitized immutable Credential version accepted through the current Credential endpoint.
    /// Identity has no raw access to its verifier. Both fields are nonzero only in Created.
    pub credential_id: u64,
    pub credential_generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Output,
    Link,
    User,
    Head,
    Incomplete,
    ReusedOperation,
    NameConflict,
    Bootstrap,
    Creator,
    Credential,
    Membership,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CreationRecord<'a> {
    bytes: &'a [u8],
    input: RecordInput,
}

impl<'a> CreationRecord<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() != BYTES
            || &bytes[..8] != MAGIC
            || u16_at(bytes, 8) != 1
            || u16_at(bytes, 10) as usize != BYTES
            || bytes[14..16] != [0; 2]
        {
            return Err(Error::Format);
        }
        let input = RecordInput {
            phase: match bytes[12] {
                1 => Phase::Prepare,
                2 => Phase::Created,
                3 => Phase::Aborted,
                _ => return Err(Error::Format),
            },
            kind: match bytes[13] {
                1 => CreationKind::Bootstrap,
                2 => CreationKind::Managed,
                _ => return Err(Error::Format),
            },
            sequence: u64_at(bytes, 16),
            reserved_user_id: u64_at(bytes, 24),
            previous: bytes[32..64].try_into().unwrap(),
            store_id: bytes[64..96].try_into().unwrap(),
            user_record: bytes[96..128].try_into().unwrap(),
            initial_membership: bytes[128..160].try_into().unwrap(),
            credential_id: u64_at(bytes, 160),
            credential_generation: u64_at(bytes, 168),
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

    /// Check the exact prepared Active/revision-one bytes. Visibility still depends on Head.
    #[cfg(feature = "raw-store-format")]
    pub fn check_user_record<'b>(&self, bytes: &'b [u8]) -> Result<UserRecord<'b>, Error> {
        let record = UserRecord::parse(bytes).map_err(|_| Error::User)?;
        if raw_id(bytes) != self.input.user_record {
            return Err(Error::User);
        }
        let user = record.input();
        let expected_subject = match self.input.kind {
            CreationKind::Bootstrap => ReceivedSubjectKind::BootRoot,
            CreationKind::Managed => ReceivedSubjectKind::User,
        };
        if user.user_id != self.input.reserved_user_id
            || user.identity_revision != 1
            || user.state != UserState::Active
            || user.created_by.subject_kind != expected_subject
        {
            return Err(Error::User);
        }
        Ok(record)
    }
}

pub fn encode(input: &RecordInput, output: &mut [u8]) -> Result<usize, Error> {
    validate(input)?;
    let bytes = output.get_mut(..BYTES).ok_or(Error::Output)?;
    bytes.fill(0);
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..10].copy_from_slice(&1u16.to_le_bytes());
    bytes[10..12].copy_from_slice(&(BYTES as u16).to_le_bytes());
    bytes[12] = input.phase as u8;
    bytes[13] = input.kind as u8;
    bytes[16..24].copy_from_slice(&input.sequence.to_le_bytes());
    bytes[24..32].copy_from_slice(&input.reserved_user_id.to_le_bytes());
    bytes[32..64].copy_from_slice(&input.previous);
    bytes[64..96].copy_from_slice(&input.store_id);
    bytes[96..128].copy_from_slice(&input.user_record);
    bytes[128..160].copy_from_slice(&input.initial_membership);
    bytes[160..168].copy_from_slice(&input.credential_id.to_le_bytes());
    bytes[168..176].copy_from_slice(&input.credential_generation.to_le_bytes());
    Ok(BYTES)
}

/// Check adjacent records, not complete history, operation reuse, names or current authority.
#[cfg(feature = "raw-store-format")]
pub fn check_successor(
    previous: &CreationRecord<'_>,
    next: &CreationRecord<'_>,
) -> Result<(), Error> {
    let old = previous.input;
    let new = next.input;
    if new.previous != previous.raw_object_id()
        || old.store_id != new.store_id
        || old.sequence.checked_add(1) != Some(new.sequence)
    {
        return Err(Error::Link);
    }
    if old.phase == Phase::Prepare {
        if new.phase == Phase::Prepare
            || new.kind != old.kind
            || new.reserved_user_id != old.reserved_user_id
            || new.user_record != old.user_record
            || new.initial_membership != old.initial_membership
        {
            return Err(Error::Link);
        }
    } else if new.phase != Phase::Prepare
        || old.reserved_user_id.checked_add(1) != Some(new.reserved_user_id)
        || (old.phase == Phase::Created && new.kind == CreationKind::Bootstrap)
    {
        return Err(Error::Link);
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
pub fn head_ref_key() -> [u8; 32] {
    *blake3::hash(HEAD_REF_DOMAIN).as_bytes()
}

/// Exact journal/UserRecord/optional initial membership bytes. Credential source is not checked.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug)]
pub struct HistoryEntry<'a> {
    record: CreationRecord<'a>,
    user: UserRecord<'a>,
    membership: Option<MembershipRecord<'a>>,
}

#[cfg(feature = "raw-store-format")]
impl<'a> HistoryEntry<'a> {
    pub fn parse(
        journal: &'a [u8],
        user: &'a [u8],
        membership: Option<&'a [u8]>,
    ) -> Result<Self, Error> {
        let record = CreationRecord::parse(journal)?;
        let user = record.check_user_record(user)?;
        let membership = match (record.input.initial_membership, membership) {
            (id, None) if id == [0; 32] => None,
            (id, Some(bytes)) if id != [0; 32] => {
                // Parse the fixed-size record before hashing untrusted material.
                let member = MembershipRecord::parse(bytes).map_err(|_| Error::Membership)?;
                let fields = member.input();
                let user_fields = user.input();
                if raw_id(bytes) != id
                    || fields.subject != PrincipalRef::User(user_fields.user_id)
                    || fields.membership_epoch != 1
                    || fields.state != MembershipState::Prepared
                    || fields.granted_by != user_fields.created_by
                    || fields.operation != user_fields.creation_operation
                {
                    return Err(Error::Membership);
                }
                Some(member)
            }
            _ => return Err(Error::Membership),
        };
        Ok(Self {
            record,
            user,
            membership,
        })
    }

    pub fn record(&self) -> &CreationRecord<'a> {
        &self.record
    }
    pub fn user(&self) -> &UserRecord<'a> {
        &self.user
    }
    pub fn membership(&self) -> Option<&MembershipRecord<'a>> {
        self.membership.as_ref()
    }
}

/// Intrinsic creation-history facts, not service Ready, store-empty permission or admission.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HistorySummary {
    pub latest: Option<RecordInput>,
    pub created_users: u64,
}

/// Check the complete v1 creation chain in oldest-to-newest order against an independent Head.
/// `None` must mean verified Head absence, never a read failure. Callers bound acquisition before
/// constructing this slice; a missing prefix/tail or insufficient budget cannot prove absence.
/// This allocation-free check is quadratic in the bounded entry count. It introduces no second
/// index or persisted cache. Raw claims, current authority, exact workspace/rights authorization
/// and Credential facts still require their respective source checks before service recovery.
#[cfg(feature = "raw-store-format")]
pub fn check_history(
    store_id: [u8; 32],
    head: Option<[u8; 32]>,
    entries: &[HistoryEntry<'_>],
    max_records: u64,
) -> Result<HistorySummary, Error> {
    if store_id == [0; 32] || head == Some([0; 32]) {
        return Err(Error::Head);
    }
    if entries.len() as u64 > max_records {
        return Err(Error::Incomplete);
    }
    let Some(head) = head else {
        if !entries.is_empty() {
            return Err(Error::Head);
        }
        return Ok(HistorySummary {
            latest: None,
            created_users: 0,
        });
    };
    let first = entries.first().ok_or(Error::Incomplete)?;
    if first.record.input.sequence != 1 {
        return Err(Error::Incomplete);
    }
    let last = entries.last().ok_or(Error::Incomplete)?;
    if last.record.raw_object_id() != head {
        return Err(Error::Head);
    }
    let mut created_users = 0;
    for (index, entry) in entries.iter().enumerate() {
        let input = entry.record.input;
        let user = entry.user.input();
        if input.store_id != store_id {
            return Err(Error::Link);
        }
        if index != 0 {
            check_successor(&entries[index - 1].record, &entry.record)?;
        }
        if input.phase == Phase::Prepare {
            if input.kind == CreationKind::Bootstrap && created_users != 0 {
                return Err(Error::Bootstrap);
            }
            let mut known_creator = input.kind == CreationKind::Bootstrap;
            for old in &entries[..index] {
                let prior = old.record.input;
                let prior_user = old.user.input();
                if prior.phase == Phase::Prepare
                    && prior.kind == input.kind
                    && prior_user.creation_operation == user.creation_operation
                    && (input.kind == CreationKind::Bootstrap
                        || prior_user.created_by.subject_primary == user.created_by.subject_primary)
                {
                    return Err(Error::ReusedOperation);
                }
                if prior.phase == Phase::Created {
                    if prior_user.login_name == user.login_name {
                        return Err(Error::NameConflict);
                    }
                    if prior.reserved_user_id == user.created_by.subject_primary {
                        known_creator = true;
                    }
                }
            }
            if !known_creator {
                return Err(Error::Creator);
            }
        } else if input.phase == Phase::Created {
            // One immutable verifier version cannot be bound to two newly created users.
            for old in &entries[..index] {
                let prior = old.record.input;
                if prior.phase == Phase::Created
                    && prior.credential_id == input.credential_id
                    && prior.credential_generation == input.credential_generation
                {
                    return Err(Error::Credential);
                }
            }
            created_users += 1;
        }
    }
    Ok(HistorySummary {
        latest: Some(last.record.input),
        created_users,
    })
}

fn validate(input: &RecordInput) -> Result<(), Error> {
    if input.sequence == 0
        || input.reserved_user_id == 0
        || input.store_id == [0; 32]
        || input.user_record == [0; 32]
        || (input.phase == Phase::Prepare) != (input.sequence % 2 == 1)
        || (input.phase == Phase::Prepare && input.sequence.checked_add(1).is_none())
        || (input.sequence == 1) != (input.previous == [0; 32])
        || (input.sequence == 1
            && (input.kind != CreationKind::Bootstrap || input.reserved_user_id != 1))
        || (input.phase == Phase::Created
            && (input.credential_id == 0 || input.credential_generation == 0))
        || (input.phase != Phase::Created
            && (input.credential_id != 0 || input.credential_generation != 0))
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

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}
fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}
