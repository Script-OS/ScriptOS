//! Fixed wire codecs for the SYSTEM MM page-fault receive/reply boundary.
//!
//! These values are observations and typed requests only.  In particular, decoding a
//! [`FaultReplyCapability`] does not grant authority; the kernel must resolve its opaque
//! value against the live fault table and verify the current route and epochs.

use core::fmt;

use crate::kernel_abi::{KernelStatus, ReceivedSubjectKind};

pub const RECEIVED_FAULT_ENVELOPE_REVISION: u32 = 2;
pub const RECEIVED_FAULT_ENVELOPE_BYTES: usize = 192;
pub const FAULT_REPLY_REQUEST_WORDS: usize = 6;

const FAULT_REPLY_CAPABILITY_BYTES: usize = 24;
const FAULT_OWNER_BYTES: usize = 40;
const SV39_LOW_HALF_LIMIT: u64 = 1 << 38;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FaultReplyCapability {
    bytes: [u8; FAULT_REPLY_CAPABILITY_BYTES],
}

impl FaultReplyCapability {
    pub const BYTE_LEN: usize = FAULT_REPLY_CAPABILITY_BYTES;

    /// Parse the opaque capability representation.  This checks only its wire shape; it is
    /// deliberately not an authority or a MAC verifier.
    pub fn from_bytes(bytes: [u8; Self::BYTE_LEN]) -> Result<Self, KernelStatus> {
        if u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        Ok(Self { bytes })
    }

    pub const fn as_bytes(&self) -> &[u8; Self::BYTE_LEN] {
        &self.bytes
    }

    pub const fn fault_identity(self) -> FaultIdentity {
        FaultIdentity {
            slot: u32::from_le_bytes([self.bytes[0], self.bytes[1], self.bytes[2], self.bytes[3]]),
            generation: u32::from_le_bytes([
                self.bytes[4],
                self.bytes[5],
                self.bytes[6],
                self.bytes[7],
            ]),
        }
    }
}

impl fmt::Debug for FaultReplyCapability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FaultReplyCapability")
            .field("slot", &self.fault_identity().slot)
            .field("generation", &self.fault_identity().generation)
            .field("mac", &"<redacted>")
            .finish()
    }
}

/// A generation-scoped kernel fault locator.  This is an audit selector, never a RawHandle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultIdentity {
    pub slot: u32,
    pub generation: u32,
}

impl FaultIdentity {
    pub const BYTE_LEN: usize = 8;

    pub const fn new(slot: u32, generation: u32) -> Option<Self> {
        if generation == 0 {
            None
        } else {
            Some(Self { slot, generation })
        }
    }

    pub const fn from_raw(raw: u64) -> Option<Self> {
        Self::new(raw as u32, (raw >> 32) as u32)
    }

    pub const fn raw(self) -> u64 {
        self.slot as u64 | ((self.generation as u64) << 32)
    }

    pub const fn is_well_formed(self) -> bool {
        self.generation != 0
    }
}

/// Kernel-observed owner identity carried in a fault envelope.  It is a locator/fact and does
/// not carry the authority of the referenced subject.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultOwner {
    pub subject_kind: ReceivedSubjectKind,
    /// UserId, BootRoot role, or System PackageInstanceId, according to kind.
    pub subject_id: u64,
    /// Zero for User; BootGenerationId for BootRoot; AssemblyRevision for System.
    pub subject_generation: u64,
    pub workspace: u64,
    pub package_instance: u64,
}

impl FaultOwner {
    pub const BYTE_LEN: usize = FAULT_OWNER_BYTES;

    pub fn validate(self) -> Result<(), KernelStatus> {
        if self.subject_id == 0 || self.workspace == 0 || self.package_instance == 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        match self.subject_kind {
            ReceivedSubjectKind::User if self.subject_generation == 0 => Ok(()),
            ReceivedSubjectKind::BootRoot if self.subject_generation != 0 => Ok(()),
            ReceivedSubjectKind::System
                if self.subject_generation != 0 && self.subject_id == self.package_instance =>
            {
                Ok(())
            }
            _ => Err(KernelStatus::InvalidDescriptor),
        }
    }

    pub fn encode(self) -> Result<[u8; Self::BYTE_LEN], KernelStatus> {
        self.validate()?;
        let mut bytes = [0; Self::BYTE_LEN];
        put_u32(&mut bytes, 0, self.subject_kind as u32);
        put_u64(&mut bytes, 8, self.subject_id);
        put_u64(&mut bytes, 16, self.subject_generation);
        put_u64(&mut bytes, 24, self.workspace);
        put_u64(&mut bytes, 32, self.package_instance);
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, KernelStatus> {
        if bytes.len() != Self::BYTE_LEN || read_u32(bytes, 4) != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let subject_kind = match read_u32(bytes, 0) {
            0 => ReceivedSubjectKind::User,
            1 => ReceivedSubjectKind::BootRoot,
            2 => ReceivedSubjectKind::System,
            _ => return Err(KernelStatus::InvalidDescriptor),
        };
        let owner = Self {
            subject_kind,
            subject_id: read_u64(bytes, 8),
            subject_generation: read_u64(bytes, 16),
            workspace: read_u64(bytes, 24),
            package_instance: read_u64(bytes, 32),
        };
        owner.validate()?;
        Ok(owner)
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultAccess {
    Execute = 0,
    Read = 1,
    Write = 2,
}

impl FaultAccess {
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Execute),
            1 => Some(Self::Read),
            2 => Some(Self::Write),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryFaultKind {
    NotPresent = 0,
    CowWrite = 1,
    Permission = 2,
    Tracking = 3,
}

impl MemoryFaultKind {
    pub const fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::NotPresent),
            1 => Some(Self::CowWrite),
            2 => Some(Self::Permission),
            3 => Some(Self::Tracking),
            _ => None,
        }
    }
}

/// Exact 192-byte fact delivered by the kernel to the pager.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceivedFaultEnvelope {
    pub fault: FaultIdentity,
    pub process: FaultIdentity,
    pub lifecycle_epoch: u64,
    pub thread: FaultIdentity,
    pub address_space: FaultIdentity,
    pub pager_epoch: u32,
    pub mapping_epoch: u32,
    pub mapping_id: u64,
    pub page_gva: u64,
    pub instruction_pc: u64,
    pub access: FaultAccess,
    pub kind: MemoryFaultKind,
    pub origin: FaultOwner,
    pub charge_owner: FaultOwner,
    pub reply: FaultReplyCapability,
}

impl ReceivedFaultEnvelope {
    pub const BYTE_LEN: usize = RECEIVED_FAULT_ENVELOPE_BYTES;
    pub const REVISION: u32 = RECEIVED_FAULT_ENVELOPE_REVISION;

    pub fn validate(self) -> Result<(), KernelStatus> {
        if !self.fault.is_well_formed()
            || !self.process.is_well_formed()
            || !self.thread.is_well_formed()
            || !self.address_space.is_well_formed()
            || self.lifecycle_epoch == 0
            || self.pager_epoch == 0
            || self.mapping_epoch == 0
            || self.mapping_id == 0
            || self.page_gva & 0xfff != 0
            || self.page_gva >= SV39_LOW_HALF_LIMIT
            || self.reply.fault_identity() != self.fault
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        self.origin.validate()?;
        self.charge_owner.validate()?;
        Ok(())
    }

    pub fn encode(self) -> Result<[u8; Self::BYTE_LEN], KernelStatus> {
        self.validate()?;
        let mut bytes = [0; Self::BYTE_LEN];
        put_u32(&mut bytes, 0, Self::REVISION);
        put_u32(&mut bytes, 4, Self::BYTE_LEN as u32);
        bytes[8] = self.access as u8;
        bytes[9] = self.kind as u8;
        put_u64(&mut bytes, 16, self.fault.raw());
        put_u64(&mut bytes, 24, self.process.raw());
        put_u64(&mut bytes, 32, self.lifecycle_epoch);
        put_u64(&mut bytes, 40, self.thread.raw());
        put_u64(&mut bytes, 48, self.address_space.raw());
        put_u32(&mut bytes, 56, self.pager_epoch);
        put_u32(&mut bytes, 60, self.mapping_epoch);
        put_u64(&mut bytes, 64, self.mapping_id);
        put_u64(&mut bytes, 72, self.page_gva);
        put_u64(&mut bytes, 80, self.instruction_pc);
        bytes[88..128].copy_from_slice(&self.origin.encode()?);
        bytes[128..168].copy_from_slice(&self.charge_owner.encode()?);
        bytes[168..192].copy_from_slice(self.reply.as_bytes());
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, KernelStatus> {
        if bytes.len() != Self::BYTE_LEN
            || read_u32(bytes, 0) != Self::REVISION
            || read_u32(bytes, 4) != Self::BYTE_LEN as u32
            || bytes[10..16].iter().any(|&byte| byte != 0)
        {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let access = FaultAccess::from_raw(bytes[8]).ok_or(KernelStatus::InvalidDescriptor)?;
        let kind = MemoryFaultKind::from_raw(bytes[9]).ok_or(KernelStatus::InvalidDescriptor)?;
        let fault =
            FaultIdentity::from_raw(read_u64(bytes, 16)).ok_or(KernelStatus::InvalidDescriptor)?;
        let process =
            FaultIdentity::from_raw(read_u64(bytes, 24)).ok_or(KernelStatus::InvalidDescriptor)?;
        let thread =
            FaultIdentity::from_raw(read_u64(bytes, 40)).ok_or(KernelStatus::InvalidDescriptor)?;
        let address_space =
            FaultIdentity::from_raw(read_u64(bytes, 48)).ok_or(KernelStatus::InvalidDescriptor)?;
        let mut reply_bytes = [0; FaultReplyCapability::BYTE_LEN];
        reply_bytes.copy_from_slice(&bytes[168..192]);
        let envelope = Self {
            fault,
            process,
            lifecycle_epoch: read_u64(bytes, 32),
            thread,
            address_space,
            pager_epoch: read_u32(bytes, 56),
            mapping_epoch: read_u32(bytes, 60),
            mapping_id: read_u64(bytes, 64),
            page_gva: read_u64(bytes, 72),
            instruction_pc: read_u64(bytes, 80),
            access,
            kind,
            origin: FaultOwner::decode(&bytes[88..128])?,
            charge_owner: FaultOwner::decode(&bytes[128..168])?,
            reply: FaultReplyCapability::from_bytes(reply_bytes)?,
        };
        envelope.validate()?;
        Ok(envelope)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultReplyFailure {
    BackingUnavailable,
    IntegrityViolation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultReplyAction {
    InstallAnonymous,
    Reject,
    Fail(FaultReplyFailure),
    Cancel,
}

impl FaultReplyAction {
    const fn descriptor(self) -> (u32, u32) {
        match self {
            Self::InstallAnonymous => (1, 0),
            Self::Reject => (2, 0),
            Self::Fail(FaultReplyFailure::BackingUnavailable) => (3, 1),
            Self::Fail(FaultReplyFailure::IntegrityViolation) => (3, 2),
            Self::Cancel => (4, 0),
        }
    }

    const fn from_descriptor(action: u32, detail: u32) -> Option<Self> {
        match (action, detail) {
            (1, 0) => Some(Self::InstallAnonymous),
            (2, 0) => Some(Self::Reject),
            (3, 1) => Some(Self::Fail(FaultReplyFailure::BackingUnavailable)),
            (3, 2) => Some(Self::Fail(FaultReplyFailure::IntegrityViolation)),
            (4, 0) => Some(Self::Cancel),
            _ => None,
        }
    }
}

/// Exact six-word pager reply request.  The capability's first eight bytes identify the fault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaultReplyRequest {
    pub reply: FaultReplyCapability,
    pub expected_mapping_epoch: u32,
    pub action: FaultReplyAction,
}

impl FaultReplyRequest {
    pub const WORDS: usize = FAULT_REPLY_REQUEST_WORDS;

    pub fn validate(self) -> Result<(), KernelStatus> {
        if self.expected_mapping_epoch == 0 {
            Err(KernelStatus::InvalidDescriptor)
        } else {
            Ok(())
        }
    }

    pub fn to_words(self) -> Result<[u64; Self::WORDS], KernelStatus> {
        self.validate()?;
        let (action, detail) = self.action.descriptor();
        let mut words = [0; Self::WORDS];
        words[0] = Self::REVISION as u64 | ((action as u64) << 32);
        for index in 0..3 {
            let start = index * 8;
            words[index + 1] = u64::from_le_bytes(
                self.reply.as_bytes()[start..start + 8]
                    .try_into()
                    .expect("capability word is exactly eight bytes"),
            );
        }
        words[4] = self.expected_mapping_epoch as u64 | ((detail as u64) << 32);
        Ok(words)
    }

    pub fn from_words(words: [u64; Self::WORDS]) -> Result<Self, KernelStatus> {
        if words[0] as u32 != Self::REVISION || words[0] >> 40 != 0 || words[5] != 0 {
            return Err(KernelStatus::InvalidDescriptor);
        }
        let action =
            FaultReplyAction::from_descriptor((words[0] >> 32) as u32, (words[4] >> 32) as u32)
                .ok_or(KernelStatus::InvalidDescriptor)?;
        let mut reply_bytes = [0; FaultReplyCapability::BYTE_LEN];
        for index in 0..3 {
            reply_bytes[index * 8..index * 8 + 8].copy_from_slice(&words[index + 1].to_le_bytes());
        }
        let request = Self {
            reply: FaultReplyCapability::from_bytes(reply_bytes)?,
            expected_mapping_epoch: words[4] as u32,
            action,
        };
        request.validate()?;
        Ok(request)
    }

    const REVISION: u32 = RECEIVED_FAULT_ENVELOPE_REVISION;
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    fn cap(fault: FaultIdentity) -> FaultReplyCapability {
        let mut bytes = [0; FaultReplyCapability::BYTE_LEN];
        bytes[..8].copy_from_slice(&fault.raw().to_le_bytes());
        bytes[8..].copy_from_slice(&[0xa5; 16]);
        FaultReplyCapability::from_bytes(bytes).unwrap()
    }

    fn owner(kind: ReceivedSubjectKind) -> FaultOwner {
        let (subject_id, subject_generation) = match kind {
            ReceivedSubjectKind::User => (2, 0),
            ReceivedSubjectKind::BootRoot => (2, 3),
            ReceivedSubjectKind::System => (5, 7),
        };
        FaultOwner {
            subject_kind: kind,
            subject_id,
            subject_generation,
            workspace: 4,
            package_instance: 5,
        }
    }

    fn envelope() -> ReceivedFaultEnvelope {
        let fault = FaultIdentity::new(7, 8).unwrap();
        ReceivedFaultEnvelope {
            fault,
            process: FaultIdentity::new(9, 10).unwrap(),
            lifecycle_epoch: 11,
            thread: FaultIdentity::new(12, 13).unwrap(),
            address_space: FaultIdentity::new(14, 15).unwrap(),
            pager_epoch: 16,
            mapping_epoch: 17,
            mapping_id: 18,
            page_gva: 0x4000,
            instruction_pc: 0,
            access: FaultAccess::Write,
            kind: MemoryFaultKind::CowWrite,
            origin: owner(ReceivedSubjectKind::User),
            charge_owner: owner(ReceivedSubjectKind::BootRoot),
            reply: cap(fault),
        }
    }

    #[test]
    fn envelope_roundtrips_and_preserves_zero_pc() {
        let expected = envelope();
        let bytes = expected.encode().unwrap();
        assert_eq!(ReceivedFaultEnvelope::decode(&bytes), Ok(expected));
        assert_eq!(
            u32::from_le_bytes(bytes[0..4].try_into().unwrap()),
            2,
            "fault envelope revision is an independent wire value"
        );
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 192);
    }

    #[test]
    fn envelope_rejects_length_revision_reserved_enum_generation_and_ranges() {
        let bytes = envelope().encode().unwrap();
        assert_eq!(
            ReceivedFaultEnvelope::decode(&bytes[..0]),
            Err(KernelStatus::InvalidDescriptor)
        );
        assert_eq!(
            ReceivedFaultEnvelope::decode(&bytes[..191]),
            Err(KernelStatus::InvalidDescriptor)
        );
        let mut extra = [0; 193];
        extra[..192].copy_from_slice(&bytes);
        assert_eq!(
            ReceivedFaultEnvelope::decode(&extra),
            Err(KernelStatus::InvalidDescriptor)
        );
        for (offset, value) in [(0, 1u32), (4, 191), (10, 1)] {
            let mut bad = bytes;
            bad[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            assert_eq!(
                ReceivedFaultEnvelope::decode(&bad),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        for offset in [8, 9] {
            let mut bad = bytes;
            bad[offset] = 0xff;
            assert_eq!(
                ReceivedFaultEnvelope::decode(&bad),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        for offset in [20, 28, 44, 52] {
            let mut bad = bytes;
            bad[offset..offset + 4].fill(0);
            assert_eq!(
                ReceivedFaultEnvelope::decode(&bad),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
        for (offset, value) in [(72, 1u64), (72, 1 << 38)] {
            let mut bad = bytes;
            bad[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
            assert_eq!(
                ReceivedFaultEnvelope::decode(&bad),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn envelope_reply_capability_is_bound_to_fault_id() {
        let mut bytes = envelope().encode().unwrap();
        bytes[168..176].copy_from_slice(&FaultIdentity::new(99, 100).unwrap().raw().to_le_bytes());
        assert_eq!(
            ReceivedFaultEnvelope::decode(&bytes),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn owner_reserved_kind_and_generation_rules_are_exact() {
        let mut bytes = owner(ReceivedSubjectKind::User).encode().unwrap();
        bytes[4] = 1;
        assert_eq!(
            FaultOwner::decode(&bytes),
            Err(KernelStatus::InvalidDescriptor)
        );
        bytes = owner(ReceivedSubjectKind::User).encode().unwrap();
        bytes[16] = 1;
        assert_eq!(
            FaultOwner::decode(&bytes),
            Err(KernelStatus::InvalidDescriptor)
        );
        bytes = owner(ReceivedSubjectKind::BootRoot).encode().unwrap();
        bytes[16..24].fill(0);
        assert_eq!(
            FaultOwner::decode(&bytes),
            Err(KernelStatus::InvalidDescriptor)
        );
        bytes = owner(ReceivedSubjectKind::BootRoot).encode().unwrap();
        bytes[0..4].copy_from_slice(&9u32.to_le_bytes());
        assert_eq!(
            FaultOwner::decode(&bytes),
            Err(KernelStatus::InvalidDescriptor)
        );

        let mut system = owner(ReceivedSubjectKind::System);
        assert_eq!(system.subject_id, system.package_instance);
        assert_ne!(system.subject_generation, 0);
        let mut system_bytes = [0u8; FaultOwner::BYTE_LEN];
        system_bytes[0..4].copy_from_slice(&2u32.to_le_bytes());
        system_bytes[8..16].copy_from_slice(&5u64.to_le_bytes());
        system_bytes[16..24].copy_from_slice(&7u64.to_le_bytes());
        system_bytes[24..32].copy_from_slice(&4u64.to_le_bytes());
        system_bytes[32..40].copy_from_slice(&5u64.to_le_bytes());
        assert_eq!(FaultOwner::decode(&system_bytes), Ok(system));
        assert_eq!(system.encode().unwrap(), system_bytes);
        system.subject_id += 1;
        assert_eq!(
            system.encode(),
            Err(KernelStatus::InvalidDescriptor),
            "SYSTEM subject_id must equal its common package_instance"
        );
        system.subject_id = system.package_instance;
        system.subject_generation = 0;
        assert_eq!(system.validate(), Err(KernelStatus::InvalidDescriptor));

        let mut malformed_system = system_bytes;
        malformed_system[0..4].copy_from_slice(&3u32.to_le_bytes());
        assert_eq!(
            FaultOwner::decode(&malformed_system),
            Err(KernelStatus::InvalidDescriptor)
        );
        malformed_system = system_bytes;
        malformed_system[8..16].copy_from_slice(&6u64.to_le_bytes());
        assert_eq!(
            FaultOwner::decode(&malformed_system),
            Err(KernelStatus::InvalidDescriptor)
        );
        malformed_system = system_bytes;
        malformed_system[16..24].fill(0);
        assert_eq!(
            FaultOwner::decode(&malformed_system),
            Err(KernelStatus::InvalidDescriptor)
        );
    }

    #[test]
    fn system_owners_roundtrip_at_both_fault_envelope_boundaries() {
        let mut origin = owner(ReceivedSubjectKind::System);
        let mut charge_owner = origin;
        charge_owner.subject_id = 11;
        charge_owner.package_instance = 11;
        charge_owner.subject_generation = 13;
        let expected = ReceivedFaultEnvelope {
            origin,
            charge_owner,
            ..envelope()
        };
        let bytes = expected.encode().unwrap();
        assert_eq!(ReceivedFaultEnvelope::decode(&bytes), Ok(expected));

        let mut old_revision = bytes;
        old_revision[0..4].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(
            ReceivedFaultEnvelope::decode(&old_revision),
            Err(KernelStatus::InvalidDescriptor)
        );

        origin.subject_id += 1;
        let malformed = ReceivedFaultEnvelope { origin, ..expected };
        assert_eq!(malformed.encode(), Err(KernelStatus::InvalidDescriptor));
        charge_owner.package_instance += 1;
        let malformed = ReceivedFaultEnvelope {
            charge_owner,
            ..expected
        };
        assert_eq!(malformed.encode(), Err(KernelStatus::InvalidDescriptor));
    }

    #[test]
    fn reply_request_roundtrips_all_actions_and_rejects_bad_descriptors() {
        let reply = cap(FaultIdentity::new(7, 8).unwrap());
        for action in [
            FaultReplyAction::InstallAnonymous,
            FaultReplyAction::Reject,
            FaultReplyAction::Fail(FaultReplyFailure::BackingUnavailable),
            FaultReplyAction::Fail(FaultReplyFailure::IntegrityViolation),
            FaultReplyAction::Cancel,
        ] {
            let request = FaultReplyRequest {
                reply,
                expected_mapping_epoch: 17,
                action,
            };
            assert_eq!(
                FaultReplyRequest::from_words(request.to_words().unwrap()),
                Ok(request)
            );
        }
        let request = FaultReplyRequest {
            reply,
            expected_mapping_epoch: 17,
            action: FaultReplyAction::Reject,
        };
        let words = request.to_words().unwrap();
        for (index, value) in [
            (0, 2u64),
            (0, 1u64 | (9u64 << 32)),
            (4, 0),
            (4, 1u64 | (1u64 << 32)),
            (5, 1),
        ] {
            let mut bad = words;
            bad[index] = value;
            assert_eq!(
                FaultReplyRequest::from_words(bad),
                Err(KernelStatus::InvalidDescriptor)
            );
        }
    }

    #[test]
    fn capability_debug_redacts_mac() {
        let debug = std::format!("{:?}", cap(FaultIdentity::new(7, 8).unwrap()));
        assert!(debug.contains("redacted"));
        assert!(!debug.contains("a5"));
    }
}
