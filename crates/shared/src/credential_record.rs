//! Credential-domain secret record framing. Parsing neither verifies a password nor authenticates
//! a credential, caller or Identity fact. Secret-bearing views deliberately have no Debug/Copy/Eq.

pub const BYTES: usize = 256;
pub const ARGON2_MEMORY_KIB: u32 = 65_536;
pub const ARGON2_PASSES: u32 = 3;
pub const ARGON2_LANES: u32 = 4;
pub const SALT_BYTES: usize = 16;
pub const VERIFIER_BYTES: usize = 32;
pub const MAX_PASSWORD_BYTES: usize = 1024;
pub const MIN_PASSWORD_CHARS: usize = 15;
pub const MAX_CONSECUTIVE_FAILURES: u32 = 100;
pub const MAX_CONCURRENT_KDFS: usize = 1;
pub const SESSION_LIFETIME_SECONDS: u32 = 1800;
pub const SENSITIVE_FRESHNESS_SECONDS: u32 = 300;
const MAGIC: &[u8; 8] = b"SOSCRD01";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    Prepared = 1,
    Active = 2,
    Locked = 3,
    Revoked = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FailureWindow {
    pub clock_epoch: u32,
    pub consecutive_failures: u32,
    pub last_attempt_ticks: u64,
    pub not_before_ticks: u64,
}

impl FailureWindow {
    pub const EMPTY: Self = Self {
        clock_epoch: 0,
        consecutive_failures: 0,
        last_attempt_ticks: 0,
        not_before_ticks: 0,
    };
}

pub struct RecordInput<'a> {
    pub credential_id: u64,
    pub user_id: u64,
    pub credential_generation: u64,
    pub changed_sequence: u64,
    /// Original Identity store and creation candidate. This is a reference, not read authority.
    pub identity_store: [u8; 32],
    pub user_record: [u8; 32],
    pub creation_operation: [u8; 32],
    pub state: State,
    pub failure_window: FailureWindow,
    pub salt: &'a [u8; SALT_BYTES],
    pub verifier: &'a [u8; VERIFIER_BYTES],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Profile,
    Window,
    Revision,
    Output,
    Identity,
}

pub struct CredentialRecord<'a> {
    bytes: &'a [u8],
    input: RecordInput<'a>,
}

impl<'a> CredentialRecord<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() != BYTES
            || &bytes[..8] != MAGIC
            || u16_at(bytes, 8) != 1
            || u16_at(bytes, 10) as usize != BYTES
            || bytes[12] != 1
            || bytes[240..256] != [0; 16]
        {
            return Err(Error::Format);
        }
        if u16_at(bytes, 14) != 1
            || u32_at(bytes, 144) != 2
            || u32_at(bytes, 148) != 0x13
            || u32_at(bytes, 152) != ARGON2_MEMORY_KIB
            || u32_at(bytes, 156) != ARGON2_PASSES
            || u32_at(bytes, 160) != ARGON2_LANES
            || u16_at(bytes, 164) as usize != SALT_BYTES
            || u16_at(bytes, 166) as usize != VERIFIER_BYTES
        {
            return Err(Error::Profile);
        }
        let input = RecordInput {
            credential_id: u64_at(bytes, 16),
            user_id: u64_at(bytes, 24),
            credential_generation: u64_at(bytes, 32),
            changed_sequence: u64_at(bytes, 40),
            identity_store: bytes[48..80].try_into().unwrap(),
            user_record: bytes[80..112].try_into().unwrap(),
            creation_operation: bytes[112..144].try_into().unwrap(),
            state: match bytes[13] {
                1 => State::Prepared,
                2 => State::Active,
                3 => State::Locked,
                4 => State::Revoked,
                _ => return Err(Error::Format),
            },
            failure_window: FailureWindow {
                clock_epoch: u32_at(bytes, 216),
                consecutive_failures: u32_at(bytes, 220),
                last_attempt_ticks: u64_at(bytes, 224),
                not_before_ticks: u64_at(bytes, 232),
            },
            salt: bytes[168..184].try_into().unwrap(),
            verifier: bytes[184..216].try_into().unwrap(),
        };
        validate(&input)?;
        Ok(Self { bytes, input })
    }

    /// Includes secret bytes. The buffer owner retains classification and scrub obligations.
    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }
    pub fn input(&self) -> &RecordInput<'a> {
        &self.input
    }

    /// Compare a locally derived candidate using the fixed constant-time primitive. This grants
    /// no session/current Identity authority and must follow durable attempt admission.
    #[cfg(feature="raw-store-format")]
    pub fn matches_verifier(&self, candidate:&[u8;VERIFIER_BYTES])->bool {
        constant_time_eq::constant_time_eq(self.input.verifier,candidate)
    }

    /// Check bytes supplied by the narrow Identity resolver, not Identity raw-store access.
    /// The consumer must independently authenticate that resolver and the authoritative Head.
    /// This verifies a historical creation association; it grants no session or current admission.
    #[cfg(feature = "raw-store-format")]
    pub fn check_identity_creation(
        &self,
        creation: &crate::identity_creation::CreationRecord<'_>,
        user_bytes: &[u8],
    ) -> Result<(), Error> {
        use crate::identity_creation::Phase;
        let user = creation
            .check_user_record(user_bytes)
            .map_err(|_| Error::Identity)?;
        let fact = creation.input();
        let candidate = user.input();
        if self.input.identity_store != fact.store_id
            || self.input.user_record != fact.user_record
            || self.input.user_id != candidate.user_id
            || self.input.creation_operation != candidate.creation_operation
        {
            return Err(Error::Identity);
        }
        match fact.phase {
            Phase::Created
                if self.input.credential_id == fact.credential_id
                    && self.input.credential_generation == fact.credential_generation =>
            {
                Ok(())
            }
            Phase::Prepare | Phase::Aborted
                if matches!(self.input.state, State::Prepared | State::Revoked) =>
            {
                Ok(())
            }
            _ => Err(Error::Identity),
        }
    }
}

/// Writes the exact fixed profile after preflight; callers must supply secret-class storage.
pub fn encode(input: &RecordInput<'_>, output: &mut [u8]) -> Result<usize, Error> {
    validate(input)?;
    let bytes = output.get_mut(..BYTES).ok_or(Error::Output)?;
    bytes.fill(0);
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..10].copy_from_slice(&1u16.to_le_bytes());
    bytes[10..12].copy_from_slice(&(BYTES as u16).to_le_bytes());
    bytes[12] = 1;
    bytes[13] = input.state as u8;
    bytes[14..16].copy_from_slice(&1u16.to_le_bytes());
    for (at, value) in [
        (16, input.credential_id),
        (24, input.user_id),
        (32, input.credential_generation),
        (40, input.changed_sequence),
        (224, input.failure_window.last_attempt_ticks),
        (232, input.failure_window.not_before_ticks),
    ] {
        bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }
    bytes[48..80].copy_from_slice(&input.identity_store);
    bytes[80..112].copy_from_slice(&input.user_record);
    bytes[112..144].copy_from_slice(&input.creation_operation);
    for (at, value) in [
        (144, 2),
        (148, 0x13),
        (152, ARGON2_MEMORY_KIB),
        (156, ARGON2_PASSES),
        (160, ARGON2_LANES),
        (216, input.failure_window.clock_epoch),
        (220, input.failure_window.consecutive_failures),
    ] {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes[164..166].copy_from_slice(&(SALT_BYTES as u16).to_le_bytes());
    bytes[166..168].copy_from_slice(&(VERIFIER_BYTES as u16).to_le_bytes());
    bytes[168..184].copy_from_slice(input.salt);
    bytes[184..216].copy_from_slice(input.verifier);
    Ok(BYTES)
}

/// Change only a validated Prepared version's state/ordinal in its existing Secret owner.
/// This preserves salt/verifier in place and grants no publication or activation authority;
/// the Credential owner must first obtain the exact Identity Created fact and publish its Head.
pub fn activate_prepared(bytes: &mut [u8; BYTES]) -> Result<(), Error> {
    let previous = CredentialRecord::parse(bytes)?;
    if previous.input().state != State::Prepared {
        return Err(Error::Revision);
    }
    let sequence = previous
        .input()
        .changed_sequence
        .checked_add(1)
        .ok_or(Error::Revision)?;
    bytes[13] = State::Active as u8;
    bytes[40..48].copy_from_slice(&sequence.to_le_bytes());
    Ok(())
}

/// Update a live version after its original operation journal proves failure settlement,
/// successful verification, or a clock-epoch rebase. This codec grants none of those causes.
pub fn set_failure_window(bytes: &mut [u8; BYTES], window: FailureWindow) -> Result<(), Error> {
    let old = CredentialRecord::parse(bytes)?;
    if old.input().state != State::Active {
        return Err(Error::Revision);
    }
    let sequence = old
        .input()
        .changed_sequence
        .checked_add(1)
        .ok_or(Error::Revision)?;
    let state = if window.consecutive_failures == MAX_CONSECUTIVE_FAILURES {
        State::Locked
    } else {
        State::Active
    };
    let candidate = RecordInput {
        credential_id: old.input().credential_id,
        user_id: old.input().user_id,
        credential_generation: old.input().credential_generation,
        changed_sequence: sequence,
        identity_store: old.input().identity_store,
        user_record: old.input().user_record,
        creation_operation: old.input().creation_operation,
        state,
        failure_window: window,
        salt: old.input().salt,
        verifier: old.input().verifier,
    };
    validate(&candidate)?;
    bytes[13] = state as u8;
    bytes[40..48].copy_from_slice(&sequence.to_le_bytes());
    bytes[216..220].copy_from_slice(&window.clock_epoch.to_le_bytes());
    bytes[220..224].copy_from_slice(&window.consecutive_failures.to_le_bytes());
    bytes[224..232].copy_from_slice(&window.last_attempt_ticks.to_le_bytes());
    bytes[232..240].copy_from_slice(&window.not_before_ticks.to_le_bytes());
    Ok(())
}

/// Adjacent changes to one immutable verifier version, not an authorized mutation or rotation.
/// The operation journal must additionally prove initial publication, exact replay and the cause
/// of each window change. A successful check never authorizes resetting the attempt counter.
#[cfg(feature = "raw-store-format")]
pub fn check_same_version_successor(
    previous: &CredentialRecord<'_>,
    next: &CredentialRecord<'_>,
) -> Result<(), Error> {
    let old = previous.input();
    let new = next.input();
    let same_secret = constant_time_eq::constant_time_eq(old.salt, new.salt)
        & constant_time_eq::constant_time_eq(old.verifier, new.verifier);
    if old.credential_id != new.credential_id
        || old.user_id != new.user_id
        || old.credential_generation != new.credential_generation
        || old.identity_store != new.identity_store
        || old.user_record != new.user_record
        || old.creation_operation != new.creation_operation
        || old.changed_sequence.checked_add(1) != Some(new.changed_sequence)
        || !same_secret
    {
        return Err(Error::Revision);
    }
    use State::*;
    if !matches!(
        (old.state, new.state),
        (Prepared, Active | Revoked) | (Active, Active | Locked | Revoked) | (Locked, Revoked)
    ) {
        return Err(Error::Revision);
    }
    Ok(())
}

fn validate(input: &RecordInput<'_>) -> Result<(), Error> {
    if input.credential_id == 0
        || input.user_id == 0
        || input.credential_generation == 0
        || input.changed_sequence == 0
        || input.identity_store == [0; 32]
        || input.user_record == [0; 32]
        || input.creation_operation == [0; 32]
    {
        return Err(Error::Format);
    }
    let w = input.failure_window;
    if w.consecutive_failures > MAX_CONSECUTIVE_FAILURES
        || (w.consecutive_failures == 0 && w != FailureWindow::EMPTY)
        || (w.consecutive_failures != 0
            && (w.clock_epoch == 0 || w.not_before_ticks <= w.last_attempt_ticks))
        || (input.state == State::Prepared && w != FailureWindow::EMPTY)
        || (input.state == State::Active && w.consecutive_failures == MAX_CONSECUTIVE_FAILURES)
        || (input.state == State::Locked && w.consecutive_failures != MAX_CONSECUTIVE_FAILURES)
    {
        return Err(Error::Window);
    }
    Ok(())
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
