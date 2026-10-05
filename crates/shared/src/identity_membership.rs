//! Identity-domain membership bytes. A parsed record grants no admission or workspace authority.
//! Initial Prepared membership becomes effective only through the exact creation commit fact.

use crate::{
    assembly_data_grant::PrincipalRef,
    kernel_abi::{ReceivedCallerIdentity, ReceivedSubjectKind},
};

pub const BYTES: usize = 144;
const MAGIC: &[u8; 8] = b"SOSWMR01";

/// Permission to request Identity's workspace admission evaluation.
pub mod admission {
    pub const ENTER: u8 = 1;
}
/// Identity membership control permissions, independent of workspace lifecycle control.
pub mod membership {
    pub const INSPECT: u8 = 1;
    pub const MANAGE: u8 = 2;
}
/// Permission to request workspace management through its authorized control path.
/// This does not encode a HiveBase operation or grant resource ownership.
pub mod workspace {
    pub const MANAGE: u8 = 1;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rights {
    pub admission: u8,
    pub membership: u8,
    pub workspace: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    Prepared = 1,
    Active = 2,
    Suspended = 3,
    Revoked = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordInput {
    pub workspace_id: u64,
    pub workspace_generation: u32,
    /// Reuses the existing typed principal; Group is schema shape only in M1.
    pub subject: PrincipalRef,
    pub rights: Rights,
    pub membership_epoch: u64,
    pub state: State,
    /// Historical Receive origin, not proof of a current authorized sender.
    pub granted_by: ReceivedCallerIdentity,
    pub operation: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Rights,
    Output,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MembershipRecord<'a> {
    bytes: &'a [u8],
    input: RecordInput,
}

impl<'a> MembershipRecord<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() != BYTES
            || &bytes[..8] != MAGIC
            || u16::from_le_bytes(bytes[8..10].try_into().unwrap()) != 1
            || u16::from_le_bytes(bytes[10..12].try_into().unwrap()) as usize != BYTES
            || bytes[17..24] != [0; 7]
            || bytes[36..40] != [0; 4]
        {
            return Err(Error::Format);
        }
        let input = RecordInput {
            workspace_id: u64_at(bytes, 24),
            workspace_generation: u32::from_le_bytes(bytes[32..36].try_into().unwrap()),
            subject: match bytes[13] {
                1 => PrincipalRef::User(u64_at(bytes, 40)),
                2 => PrincipalRef::Group(u64_at(bytes, 40)),
                _ => return Err(Error::Format),
            },
            rights: Rights {
                admission: bytes[14],
                membership: bytes[15],
                workspace: bytes[16],
            },
            membership_epoch: u64_at(bytes, 48),
            state: match bytes[12] {
                1 => State::Prepared,
                2 => State::Active,
                3 => State::Suspended,
                4 => State::Revoked,
                _ => return Err(Error::Format),
            },
            granted_by: ReceivedCallerIdentity::from_le_bytes(bytes[56..112].try_into().unwrap())
                .ok_or(Error::Format)?,
            operation: bytes[112..144].try_into().unwrap(),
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
}

/// Full validation precedes writes; successful encoding preserves the unused output tail.
pub fn encode(input: &RecordInput, output: &mut [u8]) -> Result<usize, Error> {
    validate(input)?;
    let bytes = output.get_mut(..BYTES).ok_or(Error::Output)?;
    bytes.fill(0);
    bytes[..8].copy_from_slice(MAGIC);
    bytes[8..10].copy_from_slice(&1u16.to_le_bytes());
    bytes[10..12].copy_from_slice(&(BYTES as u16).to_le_bytes());
    bytes[12] = input.state as u8;
    let (tag, subject) = match input.subject {
        PrincipalRef::User(id) => (1, id),
        PrincipalRef::Group(id) => (2, id),
    };
    bytes[13] = tag;
    bytes[14] = input.rights.admission;
    bytes[15] = input.rights.membership;
    bytes[16] = input.rights.workspace;
    bytes[24..32].copy_from_slice(&input.workspace_id.to_le_bytes());
    bytes[32..36].copy_from_slice(&input.workspace_generation.to_le_bytes());
    bytes[40..48].copy_from_slice(&subject.to_le_bytes());
    bytes[48..56].copy_from_slice(&input.membership_epoch.to_le_bytes());
    bytes[56..112].copy_from_slice(&input.granted_by.to_le_bytes());
    bytes[112..144].copy_from_slice(&input.operation);
    Ok(BYTES)
}

fn validate(input: &RecordInput) -> Result<(), Error> {
    let subject = match input.subject {
        PrincipalRef::User(id) | PrincipalRef::Group(id) => id,
    };
    if input.workspace_id == 0
        || input.workspace_generation == 0
        || subject == 0
        || input.membership_epoch == 0
        || !input.granted_by.is_well_formed()
        // Schema 1 predates ordinary SYSTEM creation policy; a new observation tag is not
        // permission to add a new durable issuer class to this immutable record format.
        || matches!(input.granted_by.subject_kind, ReceivedSubjectKind::System)
        || input.operation == [0; 32]
    {
        return Err(Error::Format);
    }
    let rights = input.rights;
    if rights.admission & !admission::ENTER != 0
        || rights.membership & !(membership::INSPECT | membership::MANAGE) != 0
        || rights.workspace & !workspace::MANAGE != 0
        || (rights.admission | rights.membership | rights.workspace) == 0
    {
        return Err(Error::Rights);
    }
    Ok(())
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel_abi::ReceivedIssuerKind;

    fn caller(system: bool) -> ReceivedCallerIdentity {
        if system {
            ReceivedCallerIdentity {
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
            }
        } else {
            ReceivedCallerIdentity {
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
            }
        }
    }

    fn record(granted_by: ReceivedCallerIdentity) -> RecordInput {
        RecordInput {
            workspace_id: 11,
            workspace_generation: 12,
            subject: PrincipalRef::User(13),
            rights: Rights {
                admission: admission::ENTER,
                membership: 0,
                workspace: 0,
            },
            membership_epoch: 14,
            state: State::Prepared,
            granted_by,
            operation: [0x5a; 32],
        }
    }

    #[test]
    fn schema_one_rejects_system_grantor_without_writing_or_parsing_it() {
        let system = caller(true);
        assert!(system.is_well_formed());
        let mut output = [0xa5; BYTES];
        assert_eq!(encode(&record(system), &mut output), Err(Error::Format));
        assert_eq!(output, [0xa5; BYTES]);

        let mut bytes = [0; BYTES];
        encode(&record(caller(false)), &mut bytes).unwrap();
        bytes[56..112].copy_from_slice(&system.to_le_bytes());
        assert_eq!(MembershipRecord::parse(&bytes), Err(Error::Format));
    }
}
