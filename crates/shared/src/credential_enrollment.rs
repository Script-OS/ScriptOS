//! Credential's sole domain3 operation journal. Enrollment and charged attempts extend the
//! original Head; codecs grant no caller, password, clock or current Identity authority.

use crate::kernel_abi::ReceivedCallerIdentity;
#[cfg(feature = "raw-store-format")]
use crate::{credential_record as cr, identity_creation as ic};

pub const BYTES: usize = 320;
// The original Head is intentionally retained across the v2 hard cut.
pub const HEAD_REF_DOMAIN: &[u8] = b"ScriptOS Credential Journal Head v1\0";
const MAGIC: &[u8; 8] = b"SOSCEJ02";
pub const FIRST_FAILURE_BACKOFF_SECONDS: u64 = 1;
/// Service gate uses the security profile first-failure delay as its minimum interval.
pub const SERVICE_ATTEMPT_INTERVAL_SECONDS: u64 = FIRST_FAILURE_BACKOFF_SECONDS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Phase {
    Prepared = 1,
    Activated = 2,
    Aborted = 3,
    AttemptPending = 4,
    AttemptFailed = 5,
    AttemptSucceeded = 6,
    WindowRebased = 7,
    DummyInitialized = 8,
}
impl Phase {
    pub fn is_enrollment(self) -> bool {
        matches!(self, Self::Prepared | Self::Activated | Self::Aborted)
    }
    pub fn is_attempt(self) -> bool {
        matches!(
            self,
            Self::AttemptPending
                | Self::AttemptFailed
                | Self::AttemptSucceeded
                | Self::WindowRebased
        )
    }
}

// Original enrollment projection, also the common linked header. References are absent for an
// explicit NoAccount attempt or fixed dummy fact; no zero-id account is manufactured.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RecordInput {
    pub phase: Phase,
    pub sequence: u64,
    pub credential_id: u64,
    pub previous: [u8; 32],
    pub store_id: [u8; 32],
    pub credential_record: [u8; 32],
    pub identity_event: [u8; 32],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttemptTarget {
    NoAccount,
    Credential {
        credential_id: u64,
        credential_record: [u8; 32],
        identity_event: [u8; 32],
    },
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AttemptInput {
    pub phase: Phase,
    pub sequence: u64,
    pub previous: [u8; 32],
    pub store_id: [u8; 32],
    pub operation: [u8; 32],
    pub origin: ReceivedCallerIdentity,
    pub target: AttemptTarget,
    pub clock_epoch: u32,
    pub now_ticks: u64,
    /// Independently verified current clock frequency, not a client payload parameter.
    pub ticks_per_second: u64,
    /// Pending's prospective debit; the original CredentialRecord remains unchanged until settle.
    pub failure_window: crate::credential_record::FailureWindow,
    pub service_not_before_ticks: u64,
}
impl AttemptInput {
    pub fn header(self) -> RecordInput {
        let (credential_id, credential_record, identity_event) = match self.target {
            AttemptTarget::NoAccount => (0, [0; 32], [0; 32]),
            AttemptTarget::Credential {
                credential_id,
                credential_record,
                identity_event,
            } => (credential_id, credential_record, identity_event),
        };
        RecordInput {
            phase: self.phase,
            sequence: self.sequence,
            previous: self.previous,
            store_id: self.store_id,
            credential_id,
            credential_record,
            identity_event,
        }
    }
}
/// Secret-bearing borrowed view; no Debug, Clone or Copy. This fixed material is neither an
/// account nor a CredentialRecord and is never returned by a service query.
pub struct DummyInput<'a> {
    pub sequence: u64,
    pub previous: [u8; 32],
    pub store_id: [u8; 32],
    pub operation: [u8; 32],
    pub salt: &'a [u8; crate::credential_record::SALT_BYTES],
    pub verifier: &'a [u8; crate::credential_record::VERIFIER_BYTES],
}
impl DummyInput<'_> {
    pub fn header(&self) -> RecordInput {
        RecordInput {
            phase: Phase::DummyInitialized,
            sequence: self.sequence,
            previous: self.previous,
            store_id: self.store_id,
            credential_id: 0,
            credential_record: [0; 32],
            identity_event: [0; 32],
        }
    }
    #[cfg(feature = "raw-store-format")]
    pub fn matches_verifier(
        &self,
        candidate: &[u8; crate::credential_record::VERIFIER_BYTES],
    ) -> bool {
        constant_time_eq::constant_time_eq(self.verifier, candidate)
    }
}
pub enum OperationInput<'a> {
    Enrollment(RecordInput),
    Attempt(AttemptInput),
    Dummy(DummyInput<'a>),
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
    Attempt,
    Clock,
}

pub struct JournalRecord<'a> {
    bytes: &'a [u8],
    operation: OperationInput<'a>,
}
impl<'a> JournalRecord<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() != BYTES
            || &bytes[..8] != MAGIC
            || u16_at(bytes, 8) != 2
            || u16_at(bytes, 10) as usize != BYTES
            || bytes[14..16] != [0; 2]
        {
            return Err(Error::Format);
        }
        let phase = match bytes[12] {
            1 => Phase::Prepared,
            2 => Phase::Activated,
            3 => Phase::Aborted,
            4 => Phase::AttemptPending,
            5 => Phase::AttemptFailed,
            6 => Phase::AttemptSucceeded,
            7 => Phase::WindowRebased,
            8 => Phase::DummyInitialized,
            _ => return Err(Error::Format),
        };
        let header = RecordInput {
            phase,
            sequence: u64_at(bytes, 16),
            credential_id: u64_at(bytes, 24),
            previous: bytes[32..64].try_into().unwrap(),
            store_id: bytes[64..96].try_into().unwrap(),
            credential_record: bytes[96..128].try_into().unwrap(),
            identity_event: bytes[128..160].try_into().unwrap(),
        };
        let operation = if phase == Phase::DummyInitialized {
            if bytes[13] != 0
                || header.credential_id != 0
                || header.credential_record != [0; 32]
                || header.identity_event != [0; 32]
                || bytes[264..] != [0; BYTES - 264]
                || u32_at(bytes, 240) != 2
                || u32_at(bytes, 244) != 0x13
                || u32_at(bytes, 248) != crate::credential_record::ARGON2_MEMORY_KIB
                || u32_at(bytes, 252) != crate::credential_record::ARGON2_PASSES
                || u32_at(bytes, 256) != crate::credential_record::ARGON2_LANES
                || u16_at(bytes, 260) as usize != crate::credential_record::SALT_BYTES
                || u16_at(bytes, 262) as usize != crate::credential_record::VERIFIER_BYTES
            {
                return Err(Error::Format);
            }
            let dummy = DummyInput {
                sequence: header.sequence,
                previous: header.previous,
                store_id: header.store_id,
                operation: bytes[160..192].try_into().unwrap(),
                salt: bytes[192..208].try_into().unwrap(),
                verifier: bytes[208..240].try_into().unwrap(),
            };
            validate_dummy(&dummy)?;
            OperationInput::Dummy(dummy)
        } else if phase.is_attempt() {
            if bytes[276..280] != [0; 4] || bytes[304..320] != [0; 16] {
                return Err(Error::Format);
            }
            let target = match bytes[13] {
                0 if header.credential_id == 0
                    && header.credential_record == [0; 32]
                    && header.identity_event == [0; 32] =>
                {
                    AttemptTarget::NoAccount
                }
                1 if header.credential_id != 0
                    && header.credential_record != [0; 32]
                    && header.identity_event != [0; 32] =>
                {
                    AttemptTarget::Credential {
                        credential_id: header.credential_id,
                        credential_record: header.credential_record,
                        identity_event: header.identity_event,
                    }
                }
                _ => return Err(Error::Format),
            };
            let attempt = AttemptInput {
                phase,
                sequence: header.sequence,
                previous: header.previous,
                store_id: header.store_id,
                target,
                operation: bytes[160..192].try_into().unwrap(),
                origin: ReceivedCallerIdentity::from_le_bytes(bytes[192..248].try_into().unwrap())
                    .ok_or(Error::Attempt)?,
                clock_epoch: u32_at(bytes, 248),
                now_ticks: u64_at(bytes, 256),
                ticks_per_second: u64_at(bytes, 264),
                failure_window: crate::credential_record::FailureWindow {
                    clock_epoch: u32_at(bytes, 272),
                    consecutive_failures: u32_at(bytes, 252),
                    last_attempt_ticks: u64_at(bytes, 280),
                    not_before_ticks: u64_at(bytes, 288),
                },
                service_not_before_ticks: u64_at(bytes, 296),
            };
            validate_attempt(&attempt)?;
            OperationInput::Attempt(attempt)
        } else {
            if bytes[13] != 0 || bytes[160..] != [0; BYTES - 160] {
                return Err(Error::Format);
            }
            validate_enrollment(&header)?;
            OperationInput::Enrollment(header)
        };
        Ok(Self { bytes, operation })
    }
    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }
    pub fn operation(&self) -> &OperationInput<'a> {
        &self.operation
    }
    pub fn input(&self) -> RecordInput {
        match &self.operation {
            OperationInput::Enrollment(x) => *x,
            OperationInput::Attempt(x) => x.header(),
            OperationInput::Dummy(x) => x.header(),
        }
    }
    pub fn attempt(&self) -> Option<AttemptInput> {
        match &self.operation {
            OperationInput::Attempt(x) => Some(*x),
            _ => None,
        }
    }
    pub fn dummy(&self) -> Option<&DummyInput<'a>> {
        match &self.operation {
            OperationInput::Dummy(x) => Some(x),
            _ => None,
        }
    }
    #[cfg(feature = "raw-store-format")]
    pub fn raw_object_id(&self) -> [u8; 32] {
        raw_id(self.bytes)
    }
}
pub fn encode(input: &RecordInput, output: &mut [u8]) -> Result<usize, Error> {
    validate_enrollment(input)?;
    let bytes = output.get_mut(..BYTES).ok_or(Error::Output)?;
    encode_header(input, bytes);
    Ok(BYTES)
}
pub fn encode_attempt(input: &AttemptInput, output: &mut [u8]) -> Result<usize, Error> {
    validate_attempt(input)?;
    let bytes = output.get_mut(..BYTES).ok_or(Error::Output)?;
    encode_header(&input.header(), bytes);
    bytes[13] = matches!(input.target, AttemptTarget::Credential { .. }) as u8;
    bytes[160..192].copy_from_slice(&input.operation);
    bytes[192..248].copy_from_slice(&input.origin.to_le_bytes());
    for (at, value) in [
        (248, input.clock_epoch),
        (252, input.failure_window.consecutive_failures),
        (272, input.failure_window.clock_epoch),
    ] {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    for (at, value) in [
        (256, input.now_ticks),
        (264, input.ticks_per_second),
        (280, input.failure_window.last_attempt_ticks),
        (288, input.failure_window.not_before_ticks),
        (296, input.service_not_before_ticks),
    ] {
        bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }
    Ok(BYTES)
}
pub fn encode_dummy(input: &DummyInput<'_>, output: &mut [u8]) -> Result<usize, Error> {
    validate_dummy(input)?;
    let b = output.get_mut(..BYTES).ok_or(Error::Output)?;
    encode_header(&input.header(), b);
    b[160..192].copy_from_slice(&input.operation);
    b[192..208].copy_from_slice(input.salt);
    b[208..240].copy_from_slice(input.verifier);
    for (at, value) in [
        (240, 2u32),
        (244, 0x13),
        (248, crate::credential_record::ARGON2_MEMORY_KIB),
        (252, crate::credential_record::ARGON2_PASSES),
        (256, crate::credential_record::ARGON2_LANES),
    ] {
        b[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    b[260..262].copy_from_slice(&(crate::credential_record::SALT_BYTES as u16).to_le_bytes());
    b[262..264].copy_from_slice(&(crate::credential_record::VERIFIER_BYTES as u16).to_le_bytes());
    Ok(BYTES)
}
fn validate_dummy(input: &DummyInput<'_>) -> Result<(), Error> {
    validate_header(&input.header())?;
    if input.operation == [0; 32] {
        Err(Error::Format)
    } else {
        Ok(())
    }
}
fn encode_header(input: &RecordInput, b: &mut [u8]) {
    b.fill(0);
    b[..8].copy_from_slice(MAGIC);
    b[8..10].copy_from_slice(&2u16.to_le_bytes());
    b[10..12].copy_from_slice(&(BYTES as u16).to_le_bytes());
    b[12] = input.phase as u8;
    b[16..24].copy_from_slice(&input.sequence.to_le_bytes());
    b[24..32].copy_from_slice(&input.credential_id.to_le_bytes());
    b[32..64].copy_from_slice(&input.previous);
    b[64..96].copy_from_slice(&input.store_id);
    b[96..128].copy_from_slice(&input.credential_record);
    b[128..160].copy_from_slice(&input.identity_event);
}
fn validate_header(h: &RecordInput) -> Result<(), Error> {
    if h.sequence == 0 || h.store_id == [0; 32] || (h.sequence == 1) != (h.previous == [0; 32]) {
        Err(Error::Format)
    } else {
        Ok(())
    }
}
fn validate_enrollment(h: &RecordInput) -> Result<(), Error> {
    validate_header(h)?;
    if !h.phase.is_enrollment()
        || h.credential_id == 0
        || h.credential_record == [0; 32]
        || h.identity_event == [0; 32]
        || (h.phase == Phase::Prepared && h.sequence == u64::MAX)
        || (h.sequence == 1 && (h.phase != Phase::Prepared || h.credential_id != 1))
    {
        Err(Error::Format)
    } else {
        Ok(())
    }
}
fn validate_attempt(a: &AttemptInput) -> Result<(), Error> {
    validate_header(&a.header())?;
    if !a.phase.is_attempt()
        || a.operation == [0; 32]
        || !a.origin.is_well_formed()
        || a.origin.subject_kind == crate::kernel_abi::ReceivedSubjectKind::BootRoot
    {
        return Err(Error::Attempt);
    }
    if a.clock_epoch == 0
        || a.ticks_per_second == 0
        || a.now_ticks.checked_add(
            a.ticks_per_second
                .checked_mul(SERVICE_ATTEMPT_INTERVAL_SECONDS)
                .ok_or(Error::Clock)?,
        ) != Some(a.service_not_before_ticks)
    {
        return Err(Error::Clock);
    }
    match a.target {
        AttemptTarget::NoAccount
            if a.phase != Phase::AttemptSucceeded
                && a.failure_window == crate::credential_record::FailureWindow::EMPTY => {}
        AttemptTarget::Credential {
            credential_id,
            credential_record,
            identity_event,
        } if credential_id != 0 && credential_record != [0; 32] && identity_event != [0; 32] => {
            let w = a.failure_window;
            if a.phase != Phase::WindowRebased
                && (w.clock_epoch != a.clock_epoch
                    || w.last_attempt_ticks != a.now_ticks
                    || w.consecutive_failures == 0)
            {
                return Err(Error::Attempt);
            }
            if w.consecutive_failures > crate::credential_record::MAX_CONSECUTIVE_FAILURES
                || (w.consecutive_failures == 0
                    && w != crate::credential_record::FailureWindow::EMPTY)
                || (w.consecutive_failures != 0
                    && (w.clock_epoch == 0 || w.not_before_ticks <= w.last_attempt_ticks))
            {
                return Err(Error::Attempt);
            }
            if w.consecutive_failures != 0
                && w.not_before_ticks
                    != w.last_attempt_ticks
                        .checked_add(
                            a.ticks_per_second
                                .checked_mul(backoff_seconds(w.consecutive_failures)?)
                                .ok_or(Error::Clock)?,
                        )
                        .ok_or(Error::Clock)?
            {
                return Err(Error::Attempt);
            }
        }
        _ => return Err(Error::Attempt),
    }
    Ok(())
}
pub fn backoff_seconds(failures: u32) -> Result<u64, Error> {
    if failures == 0 || failures > crate::credential_record::MAX_CONSECUTIVE_FAILURES {
        return Err(Error::Attempt);
    }
    Ok(if failures <= 5 {
        FIRST_FAILURE_BACKOFF_SECONDS << (failures - 1)
    } else {
        30
    })
}
pub fn debit_window(
    old: crate::credential_record::FailureWindow,
    epoch: u32,
    now: u64,
    hz: u64,
) -> Result<crate::credential_record::FailureWindow, Error> {
    let count = old
        .consecutive_failures
        .checked_add(1)
        .ok_or(Error::Attempt)?;
    window(count, epoch, now, hz)
}
pub fn window(
    count: u32,
    epoch: u32,
    now: u64,
    hz: u64,
) -> Result<crate::credential_record::FailureWindow, Error> {
    if epoch == 0 || hz == 0 {
        return Err(Error::Clock);
    }
    Ok(crate::credential_record::FailureWindow {
        clock_epoch: epoch,
        consecutive_failures: count,
        last_attempt_ticks: now,
        not_before_ticks: now
            .checked_add(
                hz.checked_mul(backoff_seconds(count)?)
                    .ok_or(Error::Clock)?,
            )
            .ok_or(Error::Clock)?,
    })
}
#[cfg(feature = "raw-store-format")]
pub fn head_ref_key() -> [u8; 32] {
    *blake3::hash(HEAD_REF_DOMAIN).as_bytes()
}

/// An explicit NoAccount entry has no credential/user/Identity record. Known entries retain
/// the original authenticated historical association; no fake zero-id account enters recovery.
#[cfg(feature = "raw-store-format")]
pub struct HistoryEntry<'a> {
    journal: JournalRecord<'a>,
    credential: Option<cr::CredentialRecord<'a>>,
    identity: Option<ic::CreationRecord<'a>>,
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
        if journal.dummy().is_some()
            || journal
                .attempt()
                .is_some_and(|a| a.target == AttemptTarget::NoAccount)
        {
            if !credential.is_empty() || !identity_event.is_empty() || !user.is_empty() {
                return Err(Error::Record);
            }
            return Ok(Self {
                journal,
                credential: None,
                identity: None,
            });
        }
        let credential = cr::CredentialRecord::parse(credential).map_err(|_| Error::Record)?;
        let identity = ic::CreationRecord::parse(identity_event).map_err(|_| Error::Identity)?;
        let fields = credential.input();
        let h = journal.input();
        if raw_id(credential.as_bytes()) != h.credential_record
            || fields.credential_id != h.credential_id
        {
            return Err(Error::Record);
        }
        if identity.raw_object_id() != h.identity_event {
            return Err(Error::Identity);
        }
        if h.phase.is_attempt() {
            if identity.input().phase != ic::Phase::Created
                || !matches!(fields.state, cr::State::Active | cr::State::Locked)
            {
                return Err(Error::Record);
            }
        } else {
            let (state, identity_phase, changed_sequence) = match h.phase {
                Phase::Prepared => (cr::State::Prepared, ic::Phase::Prepare, 1),
                Phase::Activated => (cr::State::Active, ic::Phase::Created, 2),
                Phase::Aborted => (cr::State::Revoked, ic::Phase::Aborted, 2),
                _ => unreachable!(),
            };
            if fields.credential_generation != 1
                || fields.changed_sequence != changed_sequence
                || fields.state != state
                || fields.failure_window != cr::FailureWindow::EMPTY
            {
                return Err(Error::Record);
            }
            if identity.input().phase != identity_phase {
                return Err(Error::Identity);
            }
        }
        credential
            .check_identity_creation(&identity, user)
            .map_err(|_| Error::Identity)?;
        Ok(Self {
            journal,
            credential: Some(credential),
            identity: Some(identity),
        })
    }
    pub fn journal(&self) -> &JournalRecord<'a> {
        &self.journal
    }
    pub fn credential(&self) -> Option<&cr::CredentialRecord<'a>> {
        self.credential.as_ref()
    }
    pub fn identity(&self) -> Option<&ic::CreationRecord<'a>> {
        self.identity.as_ref()
    }
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct HistorySummary {
    pub latest: Option<RecordInput>,
    pub active_credentials: u64,
    pub sequence: u64,
    pub pending: Option<AttemptInput>,
    pub service_gate: Option<AttemptInput>,
    pub dummy: Option<[u8; 32]>,
}

#[cfg(feature = "raw-store-format")]
/// Check the common Head link. Attempt causes also require the complete original history.
pub fn check_successor(previous: &HistoryEntry<'_>, next: &HistoryEntry<'_>) -> Result<(), Error> {
    let old = previous.journal.input();
    let new = next.journal.input();
    if old.store_id != new.store_id
        || new.previous != previous.journal.raw_object_id()
        || old.sequence.checked_add(1) != Some(new.sequence)
    {
        return Err(Error::Link);
    }
    Ok(())
}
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
    let mut summary = HistorySummary {
        latest: None,
        active_credentials: 0,
        sequence: 0,
        pending: None,
        service_gate: None,
        dummy: None,
    };
    let Some(head) = head else {
        return if entries.is_empty() {
            Ok(summary)
        } else {
            Err(Error::Head)
        };
    };
    if entries
        .first()
        .ok_or(Error::Incomplete)?
        .journal
        .input()
        .sequence
        != 1
    {
        return Err(Error::Incomplete);
    }
    if entries
        .last()
        .ok_or(Error::Incomplete)?
        .journal
        .raw_object_id()
        != head
    {
        return Err(Error::Head);
    }
    for (index, entry) in entries.iter().enumerate() {
        let h = entry.journal.input();
        if h.store_id != store {
            return Err(Error::Link);
        }
        if index != 0 {
            check_successor(&entries[index - 1], entry)?;
        }
        if let Some(dummy) = entry.journal.dummy() {
            if summary.dummy.is_some()
                || summary.pending.is_some()
                || summary.latest.is_some_and(|h| h.phase == Phase::Prepared)
            {
                return Err(Error::Attempt);
            }
            if entries[..index].iter().any(|e| {
                e.journal
                    .attempt()
                    .is_some_and(|a| a.operation == dummy.operation)
                    || e.credential
                        .as_ref()
                        .is_some_and(|r| r.input().creation_operation == dummy.operation)
            }) {
                return Err(Error::ReusedCreation);
            }
            summary.dummy = Some(entry.journal.raw_object_id());
        } else if let Some(a) = entry.journal.attempt() {
            if a.target == AttemptTarget::NoAccount && summary.dummy.is_none() {
                return Err(Error::Attempt);
            }
            if summary.latest.is_some_and(|h| h.phase == Phase::Prepared) {
                return Err(Error::Attempt);
            }
            check_attempt(
                &entries[..index],
                entry,
                a,
                summary.pending,
                summary.service_gate,
            )?;
            match a.phase {
                Phase::AttemptPending => summary.pending = Some(a),
                Phase::AttemptFailed | Phase::AttemptSucceeded => summary.pending = None,
                Phase::WindowRebased => {}
                _ => unreachable!(),
            }
            summary.service_gate = Some(a);
        } else {
            if summary.pending.is_some() {
                return Err(Error::Attempt);
            }
            let previous = entries[..index]
                .iter()
                .rev()
                .find(|e| e.journal.input().phase.is_enrollment());
            check_enrollment(previous, entry)?;
            if h.phase == Phase::Prepared {
                let candidate = entry.credential.as_ref().ok_or(Error::Record)?.input();
                for earlier in &entries[..index] {
                    if earlier
                        .journal
                        .attempt()
                        .is_some_and(|a| a.operation == candidate.creation_operation)
                        || earlier
                            .journal
                            .dummy()
                            .is_some_and(|d| d.operation == candidate.creation_operation)
                    {
                        return Err(Error::ReusedCreation);
                    }
                    if earlier.journal.input().phase == Phase::Prepared
                        && earlier.credential.as_ref().is_some_and(|r| {
                            r.input().identity_store == candidate.identity_store
                                && r.input().user_id == candidate.user_id
                        })
                    {
                        return Err(Error::ReusedCreation);
                    }
                }
            } else if h.phase == Phase::Activated {
                summary.active_credentials += 1;
            }
            summary.latest = Some(h);
        }
        summary.sequence = h.sequence;
    }
    Ok(summary)
}
#[cfg(feature = "raw-store-format")]
fn check_enrollment(
    previous: Option<&HistoryEntry<'_>>,
    next: &HistoryEntry<'_>,
) -> Result<(), Error> {
    let new = next.journal.input();
    match previous {
        None if new.phase == Phase::Prepared && new.credential_id == 1 => Ok(()),
        Some(previous) => {
            let old = previous.journal.input();
            if old.phase == Phase::Prepared {
                if !matches!(new.phase, Phase::Activated | Phase::Aborted)
                    || old.credential_id != new.credential_id
                {
                    return Err(Error::Link);
                }
                cr::check_same_version_successor(
                    previous.credential.as_ref().ok_or(Error::Record)?,
                    next.credential.as_ref().ok_or(Error::Record)?,
                )
                .map_err(|_| Error::Record)?;
                ic::check_successor(
                    previous.identity.as_ref().ok_or(Error::Identity)?,
                    next.identity.as_ref().ok_or(Error::Identity)?,
                )
                .map_err(|_| Error::Identity)
            } else if new.phase == Phase::Prepared
                && old.credential_id.checked_add(1) == Some(new.credential_id)
            {
                Ok(())
            } else {
                Err(Error::Link)
            }
        }
        _ => Err(Error::Link),
    }
}
#[cfg(feature = "raw-store-format")]
fn same_attempt(old: AttemptInput, new: AttemptInput) -> bool {
    old.operation == new.operation
        && old.origin == new.origin
        && old.clock_epoch == new.clock_epoch
        && old.now_ticks == new.now_ticks
        && old.ticks_per_second == new.ticks_per_second
        && old.failure_window == new.failure_window
        && old.service_not_before_ticks == new.service_not_before_ticks
        && match (old.target, new.target) {
            (AttemptTarget::NoAccount, AttemptTarget::NoAccount) => true,
            (
                AttemptTarget::Credential {
                    credential_id: a,
                    identity_event: x,
                    ..
                },
                AttemptTarget::Credential {
                    credential_id: b,
                    identity_event: y,
                    ..
                },
            ) => a == b && x == y,
            _ => false,
        }
}
#[cfg(feature = "raw-store-format")]
fn check_attempt(
    previous: &[HistoryEntry<'_>],
    entry: &HistoryEntry<'_>,
    a: AttemptInput,
    pending: Option<AttemptInput>,
    gate: Option<AttemptInput>,
) -> Result<(), Error> {
    use cr::{FailureWindow, State};
    if matches!(a.phase, Phase::AttemptFailed | Phase::AttemptSucceeded) {
        let old = pending.ok_or(Error::Attempt)?;
        if !same_attempt(old, a) {
            return Err(Error::Attempt);
        }
        match a.target {
            AttemptTarget::NoAccount if a.phase == Phase::AttemptFailed => return Ok(()),
            AttemptTarget::Credential { credential_id, .. } => {
                let prior = previous
                    .iter()
                    .rev()
                    .find_map(|e| {
                        e.credential
                            .as_ref()
                            .filter(|r| r.input().credential_id == credential_id)
                    })
                    .ok_or(Error::Record)?;
                let current = entry.credential.as_ref().ok_or(Error::Record)?;
                cr::check_same_version_successor(prior, current).map_err(|_| Error::Record)?;
                let (window, state) = if a.phase == Phase::AttemptSucceeded {
                    (FailureWindow::EMPTY, State::Active)
                } else {
                    (
                        a.failure_window,
                        if a.failure_window.consecutive_failures == cr::MAX_CONSECUTIVE_FAILURES {
                            State::Locked
                        } else {
                            State::Active
                        },
                    )
                };
                if current.input().failure_window != window || current.input().state != state {
                    return Err(Error::Attempt);
                }
                return Ok(());
            }
            _ => return Err(Error::Attempt),
        }
    }
    if pending.is_some() {
        return Err(Error::Attempt);
    }
    if previous.iter().any(|e| {
        e.journal
            .dummy()
            .is_some_and(|d| d.operation == a.operation)
            || (e.journal.input().phase.is_enrollment()
                && e.credential
                    .as_ref()
                    .is_some_and(|r| r.input().creation_operation == a.operation))
    }) {
        return Err(Error::ReusedCreation);
    }
    if let Some(old) = previous
        .iter()
        .filter_map(|e| e.journal.attempt())
        .rev()
        .find(|old| old.operation == a.operation)
    {
        if old.phase != Phase::WindowRebased
            || old.origin != a.origin
            || target_key(old.target) != target_key(a.target)
        {
            return Err(Error::Attempt);
        }
    }
    let mut rebase = false;
    if let Some(gate) = gate {
        if gate.clock_epoch == a.clock_epoch {
            if gate.ticks_per_second != a.ticks_per_second || a.now_ticks < gate.now_ticks {
                return Err(Error::Clock);
            }
            if a.now_ticks < gate.service_not_before_ticks {
                return Err(Error::Attempt);
            }
        } else {
            rebase = true;
        }
    }
    match a.target {
        AttemptTarget::NoAccount => {}
        AttemptTarget::Credential { credential_id, .. } => {
            let old = previous
                .iter()
                .rev()
                .find_map(|e| {
                    e.credential
                        .as_ref()
                        .filter(|r| r.input().credential_id == credential_id)
                })
                .ok_or(Error::Record)?;
            let current = entry.credential.as_ref().ok_or(Error::Record)?;
            if old.input().state != State::Active {
                return Err(Error::Attempt);
            }
            let w = old.input().failure_window;
            if w.consecutive_failures != 0 && w.clock_epoch != a.clock_epoch {
                rebase = true;
            }
            if w.clock_epoch == a.clock_epoch && a.now_ticks < w.last_attempt_ticks {
                return Err(Error::Clock);
            }
            if a.phase == Phase::AttemptPending {
                if raw_id(old.as_bytes()) != raw_id(current.as_bytes())
                    || (w.consecutive_failures != 0
                        && (w.clock_epoch != a.clock_epoch || a.now_ticks < w.not_before_ticks))
                    || a.failure_window
                        != debit_window(w, a.clock_epoch, a.now_ticks, a.ticks_per_second)?
                {
                    return Err(Error::Attempt);
                }
            } else if a.phase == Phase::WindowRebased {
                let expected = if w.consecutive_failures != 0 && w.clock_epoch != a.clock_epoch {
                    window(
                        w.consecutive_failures,
                        a.clock_epoch,
                        a.now_ticks,
                        a.ticks_per_second,
                    )?
                } else {
                    w
                };
                if a.failure_window != expected {
                    return Err(Error::Attempt);
                }
                if expected == w {
                    if raw_id(old.as_bytes()) != raw_id(current.as_bytes()) {
                        return Err(Error::Attempt);
                    }
                } else {
                    cr::check_same_version_successor(old, current).map_err(|_| Error::Record)?;
                    if current.input().failure_window != expected
                        || current.input().state != State::Active
                    {
                        return Err(Error::Attempt);
                    }
                }
            }
        }
    }
    if (a.phase == Phase::WindowRebased) != rebase {
        return Err(Error::Attempt);
    }
    Ok(())
}
pub fn target_key(target: AttemptTarget) -> Option<u64> {
    match target {
        AttemptTarget::NoAccount => None,
        AttemptTarget::Credential { credential_id, .. } => Some(credential_id),
    }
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
fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
