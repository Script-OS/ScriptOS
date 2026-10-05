//! Canonical Identity-domain UserRecord bytes. Names never supply execution authority.
//!
//! Parsing checks one immutable record. The Identity service must independently recover its
//! authoritative head, creation commit, complete history, unique names and nonreused ID allocation.

use crate::kernel_abi::{ReceivedCallerIdentity, ReceivedSubjectKind};

pub const HEADER_BYTES: usize = 136;
pub const MAX_LOGIN_NAME_BYTES: usize = 64;
pub const MAX_DISPLAY_NAME_BYTES: usize = 256;
pub const MAX_BYTES: usize = HEADER_BYTES + MAX_LOGIN_NAME_BYTES + MAX_DISPLAY_NAME_BYTES;
const MAGIC: &[u8; 8] = b"SOSUSR01";
const _: () = assert!(MAX_BYTES as u64 <= crate::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum UserState {
    Draft = 1,
    Active = 2,
    Disabled = 3,
    Tombstoned = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Name,
    Revision,
    Output,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordInput<'a> {
    /// Original nonzero u64 UserId, never a PID, POSIX uid or reusable service slot.
    pub user_id: u64,
    pub identity_revision: u64,
    /// Historical Receive `origin`; stored bytes do not authenticate a current caller.
    pub created_by: ReceivedCallerIdentity,
    /// Durable creation retry token, not the kernel operation selector or a bearer credential.
    pub creation_operation: [u8; 32],
    pub state: UserState,
    pub login_name: &'a str,
    pub display_name: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserRecord<'a> {
    bytes: &'a [u8],
    input: RecordInput<'a>,
}

impl<'a> UserRecord<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_BYTES || bytes.len() > MAX_BYTES {
            return Err(Error::Format);
        }
        let login_len = u16_at(bytes, 128) as usize;
        let display_len = u16_at(bytes, 130) as usize;
        if &bytes[..8] != MAGIC
            || u16_at(bytes, 8) != 1
            || u16_at(bytes, 10) as usize != HEADER_BYTES
            || u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize != bytes.len()
            || bytes[121..128].iter().any(|&b| b != 0)
            || bytes[132..136].iter().any(|&b| b != 0)
            || HEADER_BYTES + login_len + display_len != bytes.len()
        {
            return Err(Error::Format);
        }
        let state = match bytes[120] {
            1 => UserState::Draft,
            2 => UserState::Active,
            3 => UserState::Disabled,
            4 => UserState::Tombstoned,
            _ => return Err(Error::Format),
        };
        let login_end = HEADER_BYTES + login_len;
        let input = RecordInput {
            user_id: u64_at(bytes, 16),
            identity_revision: u64_at(bytes, 24),
            created_by: ReceivedCallerIdentity::from_le_bytes(bytes[32..88].try_into().unwrap())
                .ok_or(Error::Format)?,
            creation_operation: bytes[88..120].try_into().unwrap(),
            state,
            login_name: core::str::from_utf8(&bytes[HEADER_BYTES..login_end])
                .map_err(|_| Error::Name)?,
            display_name: if display_len == 0 {
                None
            } else {
                Some(core::str::from_utf8(&bytes[login_end..]).map_err(|_| Error::Name)?)
            },
        };
        validate(&input)?;
        Ok(Self { bytes, input })
    }

    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    pub fn input(&self) -> RecordInput<'a> {
        self.input
    }
}

/// Encode only after full validation; failure leaves the output unchanged.
pub fn encode(input: &RecordInput<'_>, output: &mut [u8]) -> Result<usize, Error> {
    validate(input)?;
    let display = input.display_name.unwrap_or("");
    let total = HEADER_BYTES + input.login_name.len() + display.len();
    let bytes = output.get_mut(..total).ok_or(Error::Output)?;
    bytes.fill(0);
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..10].copy_from_slice(&1u16.to_le_bytes());
    bytes[10..12].copy_from_slice(&(HEADER_BYTES as u16).to_le_bytes());
    bytes[12..16].copy_from_slice(&(total as u32).to_le_bytes());
    bytes[16..24].copy_from_slice(&input.user_id.to_le_bytes());
    bytes[24..32].copy_from_slice(&input.identity_revision.to_le_bytes());
    bytes[32..88].copy_from_slice(&input.created_by.to_le_bytes());
    bytes[88..120].copy_from_slice(&input.creation_operation);
    bytes[120] = input.state as u8;
    bytes[128..130].copy_from_slice(&(input.login_name.len() as u16).to_le_bytes());
    bytes[130..132].copy_from_slice(&(display.len() as u16).to_le_bytes());
    let login_end = HEADER_BYTES + input.login_name.len();
    bytes[HEADER_BYTES..login_end].copy_from_slice(input.login_name.as_bytes());
    bytes[login_end..].copy_from_slice(display.as_bytes());
    Ok(total)
}

/// Check two successive immutable revisions after their order was independently established.
/// This does not establish a history link, authenticate a mutation, or implement replay lookup.
pub fn check_successor(previous: &UserRecord<'_>, next: &UserRecord<'_>) -> Result<(), Error> {
    let previous = previous.input;
    let next = next.input;
    if previous.user_id != next.user_id
        || previous.created_by != next.created_by
        || previous.creation_operation != next.creation_operation
        || previous.identity_revision.checked_add(1) != Some(next.identity_revision)
    {
        return Err(Error::Revision);
    }
    use UserState::*;
    if !matches!(
        (previous.state, next.state),
        (Draft, Draft | Active)
            | (Active, Active | Disabled | Tombstoned)
            | (Disabled, Disabled | Active | Tombstoned)
    ) {
        return Err(Error::Revision);
    }
    Ok(())
}

fn validate(input: &RecordInput<'_>) -> Result<(), Error> {
    if input.user_id == 0
        || input.identity_revision == 0
        || !input.created_by.is_well_formed()
        || matches!(input.created_by.subject_kind, ReceivedSubjectKind::System)
        || input.creation_operation == [0; 32]
    {
        return Err(Error::Format);
    }
    let login = input.login_name;
    if login.is_empty()
        || login.len() > MAX_LOGIN_NAME_BYTES
        || login == "."
        || login == ".."
        || login.chars().any(|c| control(c) || login_separator(c))
        || input.display_name.is_some_and(|name| {
            name.is_empty() || name.len() > MAX_DISPLAY_NAME_BYTES || name.chars().any(control)
        })
    {
        return Err(Error::Name);
    }
    Ok(())
}

// Fixed v1 code-point rules, independent of the toolchain's Unicode property tables.
fn control(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}')
}

fn login_separator(c: char) -> bool {
    matches!(
        c,
        '/' | '\\' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_abi::ReceivedIssuerKind;

    fn caller(kind: ReceivedSubjectKind) -> ReceivedCallerIdentity {
        match kind {
            ReceivedSubjectKind::User => ReceivedCallerIdentity {
                process_slot: 1,
                process_generation: 2,
                subject_kind: ReceivedSubjectKind::User,
                issuer_kind: ReceivedIssuerKind::Assembler,
                workspace_generation: 3,
                subject_primary: 4,
                subject_role: 0,
                workspace_id: 5,
                package_instance_id: 6,
                issuer_revision: 7,
            },
            ReceivedSubjectKind::System => ReceivedCallerIdentity {
                process_slot: 1,
                process_generation: 2,
                subject_kind: ReceivedSubjectKind::System,
                issuer_kind: ReceivedIssuerKind::Assembler,
                workspace_generation: 3,
                subject_primary: 0xf123_4567_89ab_cdef,
                subject_role: 0xe234_5678_9abc_def1,
                workspace_id: 5,
                package_instance_id: 0xe234_5678_9abc_def1,
                issuer_revision: 0xf123_4567_89ab_cdef,
            },
            ReceivedSubjectKind::BootRoot => unreachable!(),
        }
    }

    fn record(created_by: ReceivedCallerIdentity) -> RecordInput<'static> {
        RecordInput {
            user_id: 11,
            identity_revision: 1,
            created_by,
            creation_operation: [0x5a; 32],
            state: UserState::Draft,
            login_name: "member",
            display_name: Some("Member"),
        }
    }

    #[test]
    fn schema_one_rejects_system_creator_without_writing_or_parsing_it() {
        let system = caller(ReceivedSubjectKind::System);
        assert!(system.is_well_formed());
        let mut output = [0xa5; MAX_BYTES];
        assert_eq!(encode(&record(system), &mut output), Err(Error::Format));
        assert_eq!(output, [0xa5; MAX_BYTES]);

        let mut bytes = [0; MAX_BYTES];
        let len = encode(&record(caller(ReceivedSubjectKind::User)), &mut bytes).unwrap();
        bytes[32..88].copy_from_slice(&system.to_le_bytes());
        assert_eq!(UserRecord::parse(&bytes[..len]).unwrap_err(), Error::Format);
    }
}
