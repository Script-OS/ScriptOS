//! Machine-selected ordinary source input. This codec grants no launch authority.
//! The root image/profile authenticate its provenance; RawStore authenticates domain reads.

use crate::{
    kernel_abi::{HandleType, RawHandle},
    native_action::{DeploymentRealm, NativeActionReference, BYTES as ACTION_BYTES},
    raw_store::{RawStoreDomainId, RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES},
    resource_policy::ResourceLimits,
    startup_abi::EntryContractId,
    workspace_policy::{WorkspacePolicy, MAX_BYTES as OWNER_MAX_BYTES},
};

const OWNER_LENGTH_OFFSET: usize = 272;
const OWNER_OFFSET: usize = 280;
const OWNER_END: usize = (OWNER_OFFSET + OWNER_MAX_BYTES + 7) / 8 * 8;
const COMPOSITION_OFFSET: usize = OWNER_END;
const NAMED_GRANTS_OFFSET: usize = COMPOSITION_OFFSET + 40;
const NAMED_GRANT_HEADER_BYTES: usize = 8;
const NAMED_GRANT_BYTES: usize = 80;
pub const MAX_NAMED_GRANT_SOURCES: usize = 4;
const BULK_WINDOWS_OFFSET: usize = NAMED_GRANTS_OFFSET + NAMED_GRANT_HEADER_BYTES
    + MAX_NAMED_GRANT_SOURCES * NAMED_GRANT_BYTES;
const BULK_WINDOW_BYTES: usize = 80;
const BULK_WINDOW_HEADER_BYTES: usize = 8;
const ORDINARY_MEMORY_OFFSET: usize = BULK_WINDOWS_OFFSET + BULK_WINDOW_HEADER_BYTES
    + crate::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES * BULK_WINDOW_BYTES;
const ORDINARY_MEMORY_BYTES: usize = 56;
const ORDINARY_MEMORY_HEADER_BYTES: usize = 8;
pub const BYTES: usize = ORDINARY_MEMORY_OFFSET + ORDINARY_MEMORY_HEADER_BYTES
    + crate::boot_policy::MAX_ORDINARY_MEMORY_PROFILES * ORDINARY_MEMORY_BYTES;
pub const MAX_SOURCE_BYTES: usize = RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES as usize;
const MAGIC: &[u8; 8] = b"SOSBSRC7";
// Independent approval of the complete local SYSTEM Native window, every canonical package
// scoped to owner.workspace/user=None, and complete empty state/external declaration sets.
const LOCAL_SYSTEM_EMPTY_STATE_EXTERNAL: u16 = 1;
const ACTION_OFFSET: usize = 64;
const LIMITS_OFFSET: usize = ACTION_OFFSET + ACTION_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Scope,
    Action,
    EntryContract,
    Resources,
    OwnerPolicy,
    Composition,
    NamedGrant,
    BulkWindow,
    OrdinaryMemory,
    Source,
}

/// One finite, machine-selected handle source for an exact NamedGrant/Object binding.
/// This row identifies the source slot and contract; it does not establish a live grant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NamedGrantSource {
    pub grant: u64,
    pub object: u64,
    pub source_slot: u32,
    /// Placement projection of this same machine-approved Endpoint seed, never a route.
    pub provider_root_index: Option<u32>,
    pub kind: HandleType,
    pub interface_id: [u64; 2],
    pub interface_revision: u32,
    pub contract_digest: [u8; 32],
}

impl NamedGrantSource {
    pub fn new(
        grant: u64,
        object: u64,
        source_slot: u32,
        kind: HandleType,
        interface_id: [u64; 2],
        interface_revision: u32,
        contract_digest: [u8; 32],
    ) -> Option<Self> {
        let source = Self {
            grant, object, source_slot, provider_root_index: None, kind, interface_id, interface_revision, contract_digest,
        };
        source.is_canonical().then_some(source)
    }

    pub fn with_provider_root(mut self, root_index: u32) -> Option<Self> {
        if self.kind != HandleType::Endpoint || root_index >= crate::boot_bundle::MAX_BOOT_ROOTS as u32 {
            return None;
        }
        self.provider_root_index = Some(root_index);
        Some(self)
    }

    fn is_canonical(self) -> bool {
        if self.grant == 0 || self.object == 0
            || RawHandle::new(self.source_slot, 1, self.kind).is_none()
        {
            return false;
        }
        match self.kind {
            HandleType::Clock => self.interface_id == [0; 2]
                && self.interface_revision == 0 && self.contract_digest == [0; 32] && self.provider_root_index.is_none(),
            HandleType::Endpoint => self.interface_id != [0; 2]
                && self.interface_revision != 0 && self.contract_digest != [0; 32]
                && self.provider_root_index.is_none_or(|root| root < crate::boot_bundle::MAX_BOOT_ROOTS as u32),
            _ => false,
        }
    }

    fn encode_into(self, row: &mut [u8]) {
        row[..8].copy_from_slice(&self.grant.to_le_bytes());
        row[8..16].copy_from_slice(&self.object.to_le_bytes());
        row[16..20].copy_from_slice(&self.source_slot.to_le_bytes());
        row[20..22].copy_from_slice(&(self.kind as u16).to_le_bytes());
        row[24..32].copy_from_slice(&self.interface_id[0].to_le_bytes());
        row[32..40].copy_from_slice(&self.interface_id[1].to_le_bytes());
        row[40..44].copy_from_slice(&self.interface_revision.to_le_bytes());
        row[44..48].copy_from_slice(&self.provider_root_index.unwrap_or(u32::MAX).to_le_bytes());
        row[48..80].copy_from_slice(&self.contract_digest);
    }

    fn decode(row: &[u8]) -> Option<Self> {
        if row.len() != NAMED_GRANT_BYTES || row[22..24].iter().any(|b| *b != 0)
        {
            return None;
        }
        let source = Self {
            grant: word(row, 0),
            object: word(row, 8),
            source_slot: u32::from_le_bytes(row[16..20].try_into().ok()?),
            provider_root_index: match u32::from_le_bytes(row[44..48].try_into().ok()?) {
                u32::MAX => None, root => Some(root),
            },
            kind: match u16::from_le_bytes(row[20..22].try_into().ok()?) {
                1 => HandleType::Endpoint,
                8 => HandleType::Clock,
                _ => return None,
            },
            interface_id: [word(row, 24), word(row, 32)],
            interface_revision: u32::from_le_bytes(row[40..44].try_into().ok()?),
            contract_digest: row[48..80].try_into().ok()?,
        };
        source.is_canonical().then_some(source)
    }
}

/// Immutable data from the independently checked machine input, not an Assembly or grant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootNativeSourceSelection {
    bytes: [u8; BYTES],
    domain: RawStoreDomainId,
}

impl BootNativeSourceSelection {
    /// `complete_selection_id` is the original RawStore ObjectId of complete SOSNSEL2 bytes.
    /// The independent machine approves their participant coverage and the scope/empty sets
    /// above. Parsing and equal owner SOSWSEL2 bytes cannot establish those obligations.
    pub fn new(
        owner: WorkspacePolicy<'_>,
        workspace_generation: u32,
        domain: RawStoreDomainId,
        source_bytes: u64,
        action: NativeActionReference<'_>,
        entry_contract: EntryContractId,
        limits: ResourceLimits,
        complete_selection_id: [u8; 32],
    ) -> Result<Self, Error> {
        let mut bytes = [0; BYTES];
        bytes[..8].copy_from_slice(MAGIC);
        bytes[8..10].copy_from_slice(&7u16.to_le_bytes());
        bytes[10..12].copy_from_slice(&(BYTES as u16).to_le_bytes());
        bytes[16..24].copy_from_slice(&owner.workspace.to_le_bytes());
        bytes[24..28].copy_from_slice(&workspace_generation.to_le_bytes());
        bytes[32..40].copy_from_slice(&domain.raw().to_le_bytes());
        bytes[40..48].copy_from_slice(&source_bytes.to_le_bytes());
        bytes[48..64].copy_from_slice(&entry_contract.bytes());
        action
            .encode_into(&mut bytes[ACTION_OFFSET..LIMITS_OFFSET])
            .map_err(|_| Error::Action)?;
        let words = [
            limits.period_ns,
            limits.cpu_time_ns,
            limits.io_bytes,
            limits.virtual_pages,
            limits.preserve_pages,
            limits.resident_pages,
            limits.io_queue_entries,
            limits.processes,
            limits.threads,
            limits.handle_entries,
            limits.inbound_invocations,
        ];
        for (index, word) in words.into_iter().enumerate() {
            let start = LIMITS_OFFSET + index * 8;
            bytes[start..start + 8].copy_from_slice(&word.to_le_bytes());
        }
        let owner_length = owner
            .encode_into(&mut bytes[OWNER_OFFSET..OWNER_END])
            .map_err(|_| Error::OwnerPolicy)?;
        bytes[OWNER_LENGTH_OFFSET..OWNER_LENGTH_OFFSET + 2]
            .copy_from_slice(&(owner_length as u16).to_le_bytes());
        bytes[COMPOSITION_OFFSET..COMPOSITION_OFFSET + 2]
            .copy_from_slice(&LOCAL_SYSTEM_EMPTY_STATE_EXTERNAL.to_le_bytes());
        bytes[COMPOSITION_OFFSET + 8..COMPOSITION_OFFSET + 40]
            .copy_from_slice(&complete_selection_id);
        Self::parse(&bytes)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() != BYTES
            || &bytes[..8] != MAGIC
            || bytes[8..10] != 7u16.to_le_bytes()
            || bytes[10..12] != (BYTES as u16).to_le_bytes()
            || bytes[12..16].iter().any(|b| *b != 0)
            || bytes[28..32].iter().any(|b| *b != 0)
            || bytes[264..OWNER_LENGTH_OFFSET].iter().any(|b| *b != 0)
            || bytes[OWNER_LENGTH_OFFSET + 2..OWNER_OFFSET]
                .iter()
                .any(|b| *b != 0)
            || bytes[COMPOSITION_OFFSET + 2..COMPOSITION_OFFSET + 8]
                .iter()
                .any(|b| *b != 0)
        {
            return Err(Error::Format);
        }
        let owner_length = u16::from_le_bytes(
            bytes[OWNER_LENGTH_OFFSET..OWNER_LENGTH_OFFSET + 2]
                .try_into()
                .unwrap(),
        ) as usize;
        if owner_length > OWNER_MAX_BYTES
            || bytes[OWNER_OFFSET + owner_length..OWNER_END]
                .iter()
                .any(|b| *b != 0)
        {
            return Err(Error::Format);
        }
        if bytes[COMPOSITION_OFFSET..COMPOSITION_OFFSET + 2]
            != LOCAL_SYSTEM_EMPTY_STATE_EXTERNAL.to_le_bytes()
            || bytes[COMPOSITION_OFFSET + 8..COMPOSITION_OFFSET + 40].iter().all(|b| *b == 0)
        {
            return Err(Error::Composition);
        }
        Self::validate_named_grants(bytes)?;
        let domain = RawStoreDomainId::new(word(bytes, 32)).ok_or(Error::Scope)?;
        if word(bytes, 16) == 0
            || u32::from_le_bytes(bytes[24..28].try_into().unwrap()) == 0
            || !(8..=RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES).contains(&word(bytes, 40))
        {
            return Err(Error::Scope);
        }
        let action = NativeActionReference::parse(&bytes[ACTION_OFFSET..LIMITS_OFFSET])
            .map_err(|_| Error::Action)?;
        Self::validate_bulk_windows(bytes, action.source_object_id)?;
        Self::validate_ordinary_memory_profiles(bytes, action.source_object_id)?;
        if action.realm != DeploymentRealm::System {
            return Err(Error::Action);
        }
        EntryContractId::new(bytes[48..64].try_into().unwrap()).ok_or(Error::EntryContract)?;
        let result = Self {
            bytes: bytes.try_into().unwrap(),
            domain,
        };
        let limits = result.limits();
        if !limits.is_well_formed()
            || !limits.memory_page_limits().is_well_formed()
            || limits.processes == 0
            || limits.threads == 0
        {
            return Err(Error::Resources);
        }
        let owner = WorkspacePolicy::parse(&bytes[OWNER_OFFSET..OWNER_OFFSET + owner_length])
            .map_err(|_| Error::OwnerPolicy)?;
        if owner.workspace != result.workspace()
            || !crate::native_action::valid_declaration_key(owner.assembler_deployment)
            || !owner.limits.is_well_formed()
            || !owner.limits.memory_page_limits().is_well_formed()
        {
            return Err(Error::OwnerPolicy);
        }
        if !limits.fits_within(owner.limits) {
            return Err(Error::Resources);
        }
        Ok(result)
    }

    pub const fn to_bytes(self) -> [u8; BYTES] {
        self.bytes
    }
    pub const fn domain(self) -> RawStoreDomainId {
        self.domain
    }
    pub fn workspace(self) -> u64 {
        word(&self.bytes, 16)
    }
    pub fn workspace_generation(self) -> u32 {
        u32::from_le_bytes(self.bytes[24..28].try_into().unwrap())
    }
    pub fn source_bytes(self) -> u64 {
        word(&self.bytes, 40)
    }
    pub fn complete_selection_id(self) -> [u8; 32] {
        self.bytes[COMPOSITION_OFFSET + 8..COMPOSITION_OFFSET + 40].try_into().unwrap()
    }

    /// Add at most four already-selected Clock or Endpoint source rows in grant-key order.
    pub fn with_named_grants(&self, sources: &[NamedGrantSource]) -> Result<Self, Error> {
        if sources.len() > MAX_NAMED_GRANT_SOURCES
            || sources.iter().any(|source| !source.is_canonical())
            || sources.windows(2).any(|pair| pair[0].grant >= pair[1].grant)
            || sources.iter().enumerate().any(|(index, source)|
                sources[..index].iter().any(|earlier| earlier.source_slot == source.source_slot))
        {
            return Err(Error::NamedGrant);
        }
        let mut bytes = self.bytes;
        bytes[NAMED_GRANTS_OFFSET..BULK_WINDOWS_OFFSET].fill(0);
        bytes[NAMED_GRANTS_OFFSET..NAMED_GRANTS_OFFSET + 2]
            .copy_from_slice(&(sources.len() as u16).to_le_bytes());
        for (index, source) in sources.iter().copied().enumerate() {
            let start = NAMED_GRANTS_OFFSET + NAMED_GRANT_HEADER_BYTES + index * NAMED_GRANT_BYTES;
            source.encode_into(&mut bytes[start..start + NAMED_GRANT_BYTES]);
        }
        Self::parse(&bytes)
    }

    pub fn named_grants(&self) -> impl Iterator<Item = NamedGrantSource> + '_ {
        let count = u16::from_le_bytes(
            self.bytes[NAMED_GRANTS_OFFSET..NAMED_GRANTS_OFFSET + 2].try_into().unwrap(),
        ) as usize;
        (0..count).map(|index| {
            let start = NAMED_GRANTS_OFFSET + NAMED_GRANT_HEADER_BYTES + index * NAMED_GRANT_BYTES;
            NamedGrantSource::decode(&self.bytes[start..start + NAMED_GRANT_BYTES])
                .expect("selection parsing validated its named-grant rows")
        })
    }

    fn validate_named_grants(bytes: &[u8]) -> Result<(), Error> {
        let count = u16::from_le_bytes(
            bytes[NAMED_GRANTS_OFFSET..NAMED_GRANTS_OFFSET + 2].try_into().unwrap(),
        ) as usize;
        if count > MAX_NAMED_GRANT_SOURCES
            || bytes[NAMED_GRANTS_OFFSET + 2..NAMED_GRANTS_OFFSET + NAMED_GRANT_HEADER_BYTES]
                .iter().any(|b| *b != 0)
        {
            return Err(Error::NamedGrant);
        }
        let mut previous_grant = 0;
        let mut source_slots = [u32::MAX; MAX_NAMED_GRANT_SOURCES];
        for index in 0..MAX_NAMED_GRANT_SOURCES {
            let start = NAMED_GRANTS_OFFSET + NAMED_GRANT_HEADER_BYTES + index * NAMED_GRANT_BYTES;
            let row = &bytes[start..start + NAMED_GRANT_BYTES];
            if index >= count {
                if row.iter().any(|b| *b != 0) { return Err(Error::NamedGrant); }
                continue;
            }
            let source = NamedGrantSource::decode(row).ok_or(Error::NamedGrant)?;
            if source.grant <= previous_grant || source_slots[..index].contains(&source.source_slot) {
                return Err(Error::NamedGrant);
            }
            previous_grant = source.grant;
            source_slots[index] = source.source_slot;
        }
        Ok(())
    }

    pub fn with_ordinary_bulk_windows(&self, profiles: &[crate::boot_policy::MachineOrdinaryBulkWindowPolicyProfile]) -> Result<Self, Error> {
        if profiles.len() > crate::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES {
            return Err(Error::BulkWindow);
        }
        let mut bytes = self.bytes;
        bytes[BULK_WINDOWS_OFFSET..ORDINARY_MEMORY_OFFSET].fill(0);
        bytes[BULK_WINDOWS_OFFSET..BULK_WINDOWS_OFFSET + 2].copy_from_slice(&(profiles.len() as u16).to_le_bytes());
        for (index, profile) in profiles.iter().copied().enumerate() {
            let start = BULK_WINDOWS_OFFSET + BULK_WINDOW_HEADER_BYTES + index * BULK_WINDOW_BYTES;
            let row = &mut bytes[start..start + BULK_WINDOW_BYTES];
            row[..32].copy_from_slice(&profile.source_object_id);
            row[32..34].copy_from_slice(&profile.instance.to_le_bytes());
            let (kind, member, offset) = match profile.backing {
                crate::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { member, offset } => (0, member, offset),
                crate::boot_policy::MachineOrdinaryBulkWindowBacking::CommittedAnonymous => (1, 0, 0),
            };
            row[34..36].copy_from_slice(&member.to_le_bytes());
            row[62] = kind;
            row[36..40].copy_from_slice(&profile.page_count.to_le_bytes());
            row[40..48].copy_from_slice(&profile.profile_key.raw().to_le_bytes());
            row[48..56].copy_from_slice(&offset.to_le_bytes());
            row[56..60].copy_from_slice(&profile.endpoint_client_slot.to_le_bytes());
            row[60] = profile.mode as u8;
            row[61] = profile.security_class.raw();
            row[64..72].copy_from_slice(&profile.operation_budget.to_le_bytes());
            row[72..80].copy_from_slice(&profile.deadline_window_ticks.to_le_bytes());
        }
        Self::parse(&bytes)
    }

    pub fn with_ordinary_memory_profiles(
        &self,
        profiles: &[crate::boot_policy::MachineOrdinaryMemoryPolicyProfile],
    ) -> Result<Self, Error> {
        if profiles.len() > crate::boot_policy::MAX_ORDINARY_MEMORY_PROFILES
            || profiles.iter().any(|profile| !profile.is_well_formed())
            || profiles.windows(2).any(|pair| pair[0].key() >= pair[1].key())
            || profiles.iter().any(|profile| profile.source_object_id != self.action().source_object_id)
        {
            return Err(Error::OrdinaryMemory);
        }
        let mut bytes = self.bytes;
        bytes[ORDINARY_MEMORY_OFFSET..].fill(0);
        bytes[ORDINARY_MEMORY_OFFSET..ORDINARY_MEMORY_OFFSET + 2]
            .copy_from_slice(&(profiles.len() as u16).to_le_bytes());
        for (index, profile) in profiles.iter().copied().enumerate() {
            let start = ORDINARY_MEMORY_OFFSET + ORDINARY_MEMORY_HEADER_BYTES
                + index * ORDINARY_MEMORY_BYTES;
            let row = &mut bytes[start..start + ORDINARY_MEMORY_BYTES];
            row[..32].copy_from_slice(&profile.source_object_id);
            row[32..34].copy_from_slice(&profile.instance.to_le_bytes());
            row[34..36].copy_from_slice(&profile.image_member.to_le_bytes());
            row[36..40].copy_from_slice(&profile.image_page_count.to_le_bytes());
            row[40..48].copy_from_slice(&profile.image_offset.to_le_bytes());
            row[48] = profile.image_security_class.raw();
            row[49] = profile.stack_security_class.raw();
            row[50] = profile.anonymous_security_class.raw();
        }
        Self::parse(&bytes)
    }

    pub fn ordinary_memory_profiles(
        &self,
    ) -> impl Iterator<Item = crate::boot_policy::MachineOrdinaryMemoryPolicyProfile> + '_ {
        let count = u16::from_le_bytes(
            self.bytes[ORDINARY_MEMORY_OFFSET..ORDINARY_MEMORY_OFFSET + 2]
                .try_into().unwrap(),
        ) as usize;
        (0..count).map(|index| {
            Self::decode_ordinary_memory_profile(
                &self.bytes[ORDINARY_MEMORY_OFFSET + ORDINARY_MEMORY_HEADER_BYTES
                    + index * ORDINARY_MEMORY_BYTES
                    ..ORDINARY_MEMORY_OFFSET + ORDINARY_MEMORY_HEADER_BYTES
                        + (index + 1) * ORDINARY_MEMORY_BYTES],
            ).expect("selection parsing validated its ordinary memory profiles")
        })
    }

    fn decode_ordinary_memory_profile(
        row: &[u8],
    ) -> Option<crate::boot_policy::MachineOrdinaryMemoryPolicyProfile> {
        use crate::{boot_policy::MachineOrdinaryMemoryPolicyProfile, memory_security::MemorySecurityClass};
        if row.len() != ORDINARY_MEMORY_BYTES || row[51..56].iter().any(|byte| *byte != 0) {
            return None;
        }
        let profile = MachineOrdinaryMemoryPolicyProfile {
            source_object_id: row[..32].try_into().ok()?,
            instance: u16::from_le_bytes(row[32..34].try_into().ok()?),
            image_member: u16::from_le_bytes(row[34..36].try_into().ok()?),
            image_page_count: u32::from_le_bytes(row[36..40].try_into().ok()?),
            image_offset: word(row, 40),
            image_security_class: MemorySecurityClass::from_raw(u64::from(row[48]))?,
            stack_security_class: MemorySecurityClass::from_raw(u64::from(row[49]))?,
            anonymous_security_class: MemorySecurityClass::from_raw(u64::from(row[50]))?,
        };
        profile.is_well_formed().then_some(profile)
    }

    fn validate_ordinary_memory_profiles(bytes: &[u8], source: [u8; 32]) -> Result<(), Error> {
        let count = u16::from_le_bytes(
            bytes[ORDINARY_MEMORY_OFFSET..ORDINARY_MEMORY_OFFSET + 2]
                .try_into().unwrap(),
        ) as usize;
        if count > crate::boot_policy::MAX_ORDINARY_MEMORY_PROFILES
            || bytes[ORDINARY_MEMORY_OFFSET + 2
                ..ORDINARY_MEMORY_OFFSET + ORDINARY_MEMORY_HEADER_BYTES]
                .iter().any(|byte| *byte != 0)
        {
            return Err(Error::OrdinaryMemory);
        }
        let mut previous = None;
        for index in 0..crate::boot_policy::MAX_ORDINARY_MEMORY_PROFILES {
            let start = ORDINARY_MEMORY_OFFSET + ORDINARY_MEMORY_HEADER_BYTES
                + index * ORDINARY_MEMORY_BYTES;
            let row = &bytes[start..start + ORDINARY_MEMORY_BYTES];
            if index >= count {
                if row.iter().any(|byte| *byte != 0) {
                    return Err(Error::OrdinaryMemory);
                }
                continue;
            }
            let profile = Self::decode_ordinary_memory_profile(row)
                .ok_or(Error::OrdinaryMemory)?;
            if profile.source_object_id != source
                || previous.is_some_and(|key| key >= profile.key())
            {
                return Err(Error::OrdinaryMemory);
            }
            previous = Some(profile.key());
        }
        Ok(())
    }

    pub fn ordinary_bulk_windows(&self) -> impl Iterator<Item = crate::boot_policy::MachineOrdinaryBulkWindowPolicyProfile> + '_ {
        let count = u16::from_le_bytes(self.bytes[BULK_WINDOWS_OFFSET..BULK_WINDOWS_OFFSET + 2].try_into().unwrap()) as usize;
        (0..count).map(|index| {
            let start = BULK_WINDOWS_OFFSET + BULK_WINDOW_HEADER_BYTES + index * BULK_WINDOW_BYTES;
            Self::decode_bulk_window(&self.bytes[start..start + BULK_WINDOW_BYTES]).expect("validated bulk profile")
        })
    }

    fn decode_bulk_window(row: &[u8]) -> Option<crate::boot_policy::MachineOrdinaryBulkWindowPolicyProfile> {
        use crate::boot_policy::{MachineBulkBufferMode, MachineOrdinaryBulkWindowPolicyProfile};
        if row[63] != 0 { return None; }
        let profile = MachineOrdinaryBulkWindowPolicyProfile {
            source_object_id: row[..32].try_into().ok()?,
            instance: u16::from_le_bytes(row[32..34].try_into().ok()?),
            backing: match row[62] {
                0 => crate::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage {
                    member: u16::from_le_bytes(row[34..36].try_into().ok()?), offset: word(row, 48),
                },
                1 if word(row, 48) == 0 && row[34..36] == [0; 2] =>
                    crate::boot_policy::MachineOrdinaryBulkWindowBacking::CommittedAnonymous,
                _ => return None,
            },
            page_count: u32::from_le_bytes(row[36..40].try_into().ok()?),
            profile_key: crate::kernel_abi::BulkBufferProfileKey::new(word(row, 40))?,
            endpoint_client_slot: u32::from_le_bytes(row[56..60].try_into().ok()?),
            mode: match row[60] { 1 => MachineBulkBufferMode::ReadBorrowed, 2 => MachineBulkBufferMode::WriteTransferred, _ => return None },
            security_class: crate::memory_security::MemorySecurityClass::from_raw(row[61] as u64)?,
            operation_budget: word(row, 64), deadline_window_ticks: word(row, 72),
        };
        profile.is_well_formed().then_some(profile)
    }

    fn validate_bulk_windows(bytes: &[u8], source: [u8; 32]) -> Result<(), Error> {
        let count = u16::from_le_bytes(bytes[BULK_WINDOWS_OFFSET..BULK_WINDOWS_OFFSET + 2].try_into().unwrap()) as usize;
        if count > crate::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES
            || bytes[BULK_WINDOWS_OFFSET + 2..BULK_WINDOWS_OFFSET + BULK_WINDOW_HEADER_BYTES].iter().any(|b| *b != 0) {
            return Err(Error::BulkWindow);
        }
        let mut previous = None;
        for index in 0..crate::boot_policy::MAX_ORDINARY_BULK_WINDOW_PROFILES {
            let start = BULK_WINDOWS_OFFSET + BULK_WINDOW_HEADER_BYTES + index * BULK_WINDOW_BYTES;
            let row = &bytes[start..start + BULK_WINDOW_BYTES];
            if index >= count { if row.iter().any(|b| *b != 0) { return Err(Error::BulkWindow); } continue; }
            let profile = Self::decode_bulk_window(row).ok_or(Error::BulkWindow)?;
            if profile.source_object_id != source || previous.is_some_and(|key| key >= profile.key()) { return Err(Error::BulkWindow); }
            previous = Some(profile.key());
        }
        Ok(())
    }

    /// Compare a complete window reconstructed by the original joint checkers. Coverage and
    /// scoped empty-set approval come from the independent machine input, not this digest.
    #[cfg(feature = "package-format")]
    pub fn check_complete_selection(&self, bytes: &[u8]) -> Result<(), Error> {
        if !bytes.starts_with(b"SOSNSEL2")
            || crate::raw_store::raw_store_object_id(bytes) != self.complete_selection_id()
        {
            return Err(Error::Composition);
        }
        Ok(())
    }
    pub fn action(&self) -> NativeActionReference<'_> {
        NativeActionReference::parse(&self.bytes[ACTION_OFFSET..LIMITS_OFFSET])
            .expect("selection construction validated its sole Action codec")
    }
    pub fn entry_contract(self) -> EntryContractId {
        EntryContractId::new(self.bytes[48..64].try_into().unwrap())
            .expect("selection construction validated its EntryContract")
    }
    pub fn limits(self) -> ResourceLimits {
        let w = |index: usize| word(&self.bytes, LIMITS_OFFSET + index * 8);
        ResourceLimits {
            period_ns: w(0),
            cpu_time_ns: w(1),
            io_bytes: w(2),
            virtual_pages: w(3),
            preserve_pages: w(4),
            resident_pages: w(5),
            io_queue_entries: w(6),
            processes: w(7),
            threads: w(8),
            handle_entries: w(9),
            inbound_invocations: w(10),
        }
    }

    /// Complete workspace policy, separate from selected instance limits. Approval comes from
    /// the caller's independent machine/Profile/RootImage binding, never from parsing alone.
    pub fn owner_policy(&self) -> WorkspacePolicy<'_> {
        let length = u16::from_le_bytes(
            self.bytes[OWNER_LENGTH_OFFSET..OWNER_LENGTH_OFFSET + 2]
                .try_into()
                .unwrap(),
        ) as usize;
        WorkspacePolicy::parse(&self.bytes[OWNER_OFFSET..OWNER_OFFSET + length])
            .expect("selection construction validated its original owner codec")
    }

    /// Compare actual bytes and their complete owner row with independent machine inputs.
    /// The owner uses the same canonical codec as the original selection checker, without
    /// allocating. This does not reconstruct the composition or authorize the named Action.
    #[cfg(feature = "package-format")]
    pub fn check_source(&self, source: &[u8]) -> Result<(), Error> {
        if source.len() as u64 != self.source_bytes() || !source.starts_with(b"SOSWSEL2") {
            return Err(Error::Source);
        }
        let mut hash = blake3::Hasher::new();
        hash.update(crate::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        hash.update(source);
        if hash.finalize().as_bytes() != &self.action().source_object_id {
            return Err(Error::Source);
        }
        let (owner, _) = WorkspacePolicy::parse_prefix(&source[8..]).map_err(|_| Error::Source)?;
        if owner != self.owner_policy() {
            return Err(Error::Source);
        }
        Ok(())
    }

    /// One direct immutable input retention root in the original assembler business domain.
    /// This key does not retain the package closure recursively or become an AssemblyHead.
    #[cfg(feature = "package-format")]
    pub fn retention_ref_key(&self) -> [u8; 32] {
        let mut hash = blake3::Hasher::new();
        hash.update(b"ScriptOS Boot Native Source Retention v1\0");
        hash.update(&self.action().source_object_id);
        *hash.finalize().as_bytes()
    }
}

fn word(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::native_action::NativeActionReference;

    fn limits() -> ResourceLimits {
        ResourceLimits {
            period_ns: 1,
            cpu_time_ns: 1,
            io_bytes: 0,
            virtual_pages: 1,
            preserve_pages: 1,
            resident_pages: 1,
            io_queue_entries: 0,
            processes: 1,
            threads: 1,
            handle_entries: 0,
            inbound_invocations: 0,
        }
    }

    fn action(source_object_id: [u8; 32]) -> NativeActionReference<'static> {
        NativeActionReference {
            source_object_id,
            realm: DeploymentRealm::System,
            name: "run",
        }
    }

    fn owner() -> WorkspacePolicy<'static> {
        WorkspacePolicy {
            workspace: 1,
            isolation: crate::workspace_policy::WorkspaceIsolation::VirtualMachine,
            assembler_deployment: "assembler",
            limits: ResourceLimits {
                virtual_pages: 16,
                preserve_pages: 16,
                resident_pages: 16,
                ..limits()
            },
        }
    }

    fn selection() -> BootNativeSourceSelection {
        BootNativeSourceSelection::new(
            owner(),
            1,
            RawStoreDomainId::new(4).unwrap(),
            8,
            action([0x5a; 32]),
            EntryContractId::new([0x61; 16]).unwrap(),
            limits(),
            [0x66; 32],
        )
        .unwrap()
    }

    #[test]
    fn canonical_codec_roundtrips_and_rejects_bad_framing_and_scope() {
        let expected = selection();
        let bytes = expected.to_bytes();
        assert_eq!(BootNativeSourceSelection::parse(&bytes), Ok(expected));
        assert_eq!(
            BootNativeSourceSelection::parse(&bytes[..BYTES - 1]),
            Err(Error::Format)
        );
        let mut extra = bytes.to_vec();
        extra.push(0);
        assert_eq!(BootNativeSourceSelection::parse(&extra), Err(Error::Format));

        for (offset, value) in [(0, b'X'), (12, 1), (28, 1), (264, 1)] {
            let mut malformed = bytes;
            malformed[offset] = value;
            assert_eq!(
                BootNativeSourceSelection::parse(&malformed),
                Err(Error::Format)
            );
        }
        let mut zero_workspace = bytes;
        zero_workspace[16..24].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&zero_workspace),
            Err(Error::Scope)
        );
        let mut zero_generation = bytes;
        zero_generation[24..28].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&zero_generation),
            Err(Error::Scope)
        );
        let mut zero_domain = bytes;
        zero_domain[32..40].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&zero_domain),
            Err(Error::Scope)
        );
        let mut internal_domain = bytes;
        internal_domain[32..40].copy_from_slice(
            &(crate::raw_store::RAW_STORE_INTERNAL_CLAIM_DOMAIN_BIT).to_le_bytes(),
        );
        assert_eq!(
            BootNativeSourceSelection::parse(&internal_domain),
            Err(Error::Scope)
        );
        let mut short_source = bytes;
        short_source[40..48].copy_from_slice(&7u64.to_le_bytes());
        assert_eq!(
            BootNativeSourceSelection::parse(&short_source),
            Err(Error::Scope)
        );
        assert_eq!(
            BootNativeSourceSelection::new(
                owner(),
                1,
                RawStoreDomainId::new(4).unwrap(),
                MAX_SOURCE_BYTES as u64 + 1,
                action([0x5a; 32]),
                EntryContractId::new([0x61; 16]).unwrap(),
                limits(),
                [0x66; 32],
            ),
            Err(Error::Scope)
        );
    }

    #[test]
    fn canonical_codec_rejects_non_system_action_empty_entry_and_resource_overflow() {
        let bytes = selection().to_bytes();
        let mut wrong_realm = bytes;
        wrong_realm[ACTION_OFFSET + 32] = 2;
        wrong_realm[ACTION_OFFSET + 40..ACTION_OFFSET + 48].copy_from_slice(&11u64.to_le_bytes());
        assert_eq!(
            BootNativeSourceSelection::parse(&wrong_realm),
            Err(Error::Action)
        );
        let mut bad_action = bytes;
        bad_action[ACTION_OFFSET + 32] = 9;
        assert_eq!(
            BootNativeSourceSelection::parse(&bad_action),
            Err(Error::Action)
        );
        let mut reserved_action = bytes;
        reserved_action[ACTION_OFFSET + 34] = 1;
        assert_eq!(
            BootNativeSourceSelection::parse(&reserved_action),
            Err(Error::Action)
        );

        let mut empty_entry = bytes;
        empty_entry[48..64].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&empty_entry),
            Err(Error::EntryContract)
        );

        let mut page_overflow = bytes;
        let virtual_pages_at = LIMITS_OFFSET + 3 * 8;
        page_overflow[virtual_pages_at..virtual_pages_at + 8]
            .copy_from_slice(&u64::MAX.to_le_bytes());
        assert_eq!(
            BootNativeSourceSelection::parse(&page_overflow),
            Err(Error::Resources)
        );
        let mut no_process = bytes;
        let processes_at = LIMITS_OFFSET + 7 * 8;
        no_process[processes_at..processes_at + 8].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&no_process),
            Err(Error::Resources)
        );
        let mut no_threads = bytes;
        let threads_at = LIMITS_OFFSET + 8 * 8;
        no_threads[threads_at..threads_at + 8].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&no_threads),
            Err(Error::Resources)
        );
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn source_check_requires_exact_length_magic_and_content_identity() {
        let mut source = std::vec![0; 8 + OWNER_MAX_BYTES];
        source[..8].copy_from_slice(b"SOSWSEL2");
        let length = owner().encode_into(&mut source[8..]).unwrap();
        source.truncate(8 + length);
        let mut hash = blake3::Hasher::new();
        hash.update(crate::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        hash.update(&source);
        let selection = BootNativeSourceSelection::new(
            owner(),
            1,
            RawStoreDomainId::new(4).unwrap(),
            source.len() as u64,
            action(*hash.finalize().as_bytes()),
            EntryContractId::new([0x61; 16]).unwrap(),
            limits(),
            [0x66; 32],
        )
        .unwrap();
        selection.check_source(&source).unwrap();

        source[7] ^= 1;
        assert_eq!(selection.check_source(&source), Err(Error::Source));
        source[7] ^= 1;
        assert_eq!(selection.check_source(&source[..7]), Err(Error::Source));
        source[0] ^= 1;
        assert_eq!(selection.check_source(&source), Err(Error::Source));
    }

    #[test]
    fn complete_owner_roundtrips_separately_and_old_or_malformed_selector_is_rejected() {
        let selection = selection();
        assert_eq!(BYTES, 1056);
        assert_eq!(selection.owner_policy(), owner());
        assert_eq!(selection.complete_selection_id(), [0x66; 32]);
        assert_ne!(selection.owner_policy().limits, selection.limits());
        let bytes = selection.to_bytes();
        assert_eq!(
            BootNativeSourceSelection::parse(&bytes[..OWNER_END]),
            Err(Error::Format)
        );
        let mut old = bytes;
        old[..8].copy_from_slice(b"SOSBSRC3");
        old[8..10].copy_from_slice(&3u16.to_le_bytes());
        assert_eq!(BootNativeSourceSelection::parse(&old), Err(Error::Format));
        assert_eq!(
            BootNativeSourceSelection::parse(&bytes[..272]),
            Err(Error::Format)
        );
        for offset in [274, 279, OWNER_END - 1] {
            let mut invalid = bytes;
            invalid[offset] = 1;
            assert_eq!(
                BootNativeSourceSelection::parse(&invalid),
                Err(Error::Format)
            );
        }
        let mut wrong_workspace = bytes;
        wrong_workspace[OWNER_OFFSET..OWNER_OFFSET + 8].copy_from_slice(&2u64.to_le_bytes());
        assert_eq!(
            BootNativeSourceSelection::parse(&wrong_workspace),
            Err(Error::OwnerPolicy)
        );
        let mut excess = bytes;
        excess[OWNER_LENGTH_OFFSET..OWNER_LENGTH_OFFSET + 2]
            .copy_from_slice(&((OWNER_MAX_BYTES + 1) as u16).to_le_bytes());
        assert_eq!(
            BootNativeSourceSelection::parse(&excess),
            Err(Error::Format)
        );
        let mut missing = bytes;
        missing[OWNER_LENGTH_OFFSET..OWNER_END].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&missing),
            Err(Error::OwnerPolicy)
        );
    }

    #[test]
    fn complete_composition_kind_pin_and_reserved_bytes_are_required() {
        let bytes = selection().to_bytes();
        for kind in [0u16, 2, u16::MAX] {
            let mut invalid = bytes;
            invalid[COMPOSITION_OFFSET..COMPOSITION_OFFSET + 2]
                .copy_from_slice(&kind.to_le_bytes());
            assert_eq!(
                BootNativeSourceSelection::parse(&invalid),
                Err(Error::Composition)
            );
        }
        for offset in COMPOSITION_OFFSET + 2..COMPOSITION_OFFSET + 8 {
            let mut invalid = bytes;
            invalid[offset] = 1;
            assert_eq!(
                BootNativeSourceSelection::parse(&invalid),
                Err(Error::Format)
            );
        }
        let mut invalid = bytes;
        invalid[COMPOSITION_OFFSET + 8..].fill(0);
        assert_eq!(
            BootNativeSourceSelection::parse(&invalid),
            Err(Error::Composition)
        );
    }

    #[test]
    fn named_grant_rows_roundtrip_and_reject_duplicates_or_nonzero_tail() {
        let clock = NamedGrantSource::new(1, 9, 2, HandleType::Clock,
            [0; 2], 0, [0; 32]).unwrap();
        let endpoint = NamedGrantSource::new(2, 10, 3, HandleType::Endpoint,
            [0x11, 0x22], 4, [0x33; 32]).unwrap();
        let expected = [clock, endpoint];
        let selection = selection().with_named_grants(&expected).unwrap();
        let bytes = selection.to_bytes();
        assert_eq!(BootNativeSourceSelection::parse(&bytes), Ok(selection));
        assert_eq!(selection.named_grants().collect::<std::vec::Vec<_>>(), expected);
        assert_eq!(selection.complete_selection_id(), [0x66; 32]);

        assert_eq!(selection.with_named_grants(&[clock, NamedGrantSource { grant: 1, ..endpoint }]),
            Err(Error::NamedGrant));
        assert_eq!(selection.with_named_grants(&[clock, NamedGrantSource { source_slot: 2, ..endpoint }]),
            Err(Error::NamedGrant));

        let mut nonzero_tail = bytes;
        let tail = NAMED_GRANTS_OFFSET + NAMED_GRANT_HEADER_BYTES + expected.len() * NAMED_GRANT_BYTES;
        nonzero_tail[tail] = 1;
        assert!(matches!(BootNativeSourceSelection::parse(&nonzero_tail), Err(Error::NamedGrant)));
        let mut malformed_endpoint = bytes;
        let endpoint_start = NAMED_GRANTS_OFFSET + NAMED_GRANT_HEADER_BYTES + NAMED_GRANT_BYTES;
        malformed_endpoint[endpoint_start + 48..endpoint_start + NAMED_GRANT_BYTES].fill(0);
        assert!(matches!(BootNativeSourceSelection::parse(&malformed_endpoint), Err(Error::NamedGrant)));
    }

    #[test]
    fn ordinary_bulk_row_roundtrips_with_named_sources_and_binds_the_source() {
        use crate::boot_policy::{MachineBulkBufferMode, MachineOrdinaryBulkWindowPolicyProfile};
        let clock = NamedGrantSource::new(1, 9, 2, HandleType::Clock,
            [0; 2], 0, [0; 32]).unwrap();
        let profile = MachineOrdinaryBulkWindowPolicyProfile {
            source_object_id: selection().action().source_object_id,
            instance: 2,
            profile_key: crate::kernel_abi::BulkBufferProfileKey::new(1).unwrap(),
            backing: crate::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { member: 0, offset: 0x22000 },
            page_count: 1,
            endpoint_client_slot: 4,
            mode: MachineBulkBufferMode::WriteTransferred,
            security_class: crate::memory_security::MemorySecurityClass::Ordinary,
            operation_budget: 1,
            deadline_window_ticks: 100,
        };
        let selected = selection().with_named_grants(&[clock]).unwrap()
            .with_ordinary_bulk_windows(&[profile]).unwrap();
        assert_eq!(BootNativeSourceSelection::parse(&selected.to_bytes()), Ok(selected));
        assert_eq!(selected.ordinary_bulk_windows().collect::<std::vec::Vec<_>>(), [profile]);
        assert_eq!(selected.with_named_grants(&[clock]).unwrap(), selected);
        assert_eq!(selected.named_grants().collect::<std::vec::Vec<_>>(), [clock]);
        let mut wrong_source = profile;
        wrong_source.source_object_id[0] ^= 1;
        assert_eq!(selected.with_ordinary_bulk_windows(&[wrong_source]), Err(Error::BulkWindow));
        let anonymous = MachineOrdinaryBulkWindowPolicyProfile {
            backing: crate::boot_policy::MachineOrdinaryBulkWindowBacking::CommittedAnonymous,
            security_class: crate::memory_security::MemorySecurityClass::SystemSecret,
            ..profile
        };
        let fresh = selection().with_ordinary_bulk_windows(&[anonymous]).unwrap();
        assert_eq!(fresh.ordinary_bulk_windows().collect::<std::vec::Vec<_>>(), [anonymous]);
        assert_eq!(BootNativeSourceSelection::parse(&fresh.to_bytes()), Ok(fresh));
        #[cfg(feature = "boot-handoff")]
        assert_ne!(anonymous.policy_digest(), profile.policy_digest());
        let seed = NamedGrantSource::new(2, 10, 3, HandleType::Endpoint,
            [4, 5], 1, [0x22; 32]).unwrap().with_provider_root(5).unwrap();
        let with_seed = fresh.with_named_grants(&[clock, seed]).unwrap();
        assert_eq!(with_seed.named_grants().collect::<std::vec::Vec<_>>(), [clock, seed]);
        assert_eq!(BootNativeSourceSelection::parse(&with_seed.to_bytes()), Ok(with_seed));
    }

    #[test]
    fn ordinary_memory_row_roundtrips_and_empty_updates_preserve_other_profiles() {
        use crate::{
            boot_policy::{MachineBulkBufferMode, MachineOrdinaryBulkWindowPolicyProfile,
                MachineOrdinaryMemoryPolicyProfile},
            memory_security::MemorySecurityClass,
        };
        let base = selection();
        let source = base.action().source_object_id;
        let memory = MachineOrdinaryMemoryPolicyProfile {
            source_object_id: source,
            instance: 3,
            image_member: 1,
            image_offset: 0x4000,
            image_page_count: 25,
            image_security_class: MemorySecurityClass::SystemSecret,
            stack_security_class: MemorySecurityClass::Ordinary,
            anonymous_security_class: MemorySecurityClass::SystemSecret,
        };
        let bulk = MachineOrdinaryBulkWindowPolicyProfile {
            source_object_id: source,
            instance: 2,
            profile_key: crate::kernel_abi::BulkBufferProfileKey::new(1).unwrap(),
            backing: crate::boot_policy::MachineOrdinaryBulkWindowBacking::InitialImage { member: 0, offset: 0x22000 },
            page_count: 1,
            endpoint_client_slot: 4,
            mode: MachineBulkBufferMode::WriteTransferred,
            security_class: MemorySecurityClass::Ordinary,
            operation_budget: 1,
            deadline_window_ticks: 100,
        };
        let selected = base
            .with_ordinary_memory_profiles(&[memory]).unwrap()
            .with_ordinary_bulk_windows(&[bulk]).unwrap()
            .with_ordinary_memory_profiles(&[memory]).unwrap();
        assert_eq!(BootNativeSourceSelection::parse(&selected.to_bytes()), Ok(selected));
        assert_eq!(selected.ordinary_memory_profiles().collect::<std::vec::Vec<_>>(), [memory]);
        assert_eq!(selected.ordinary_bulk_windows().collect::<std::vec::Vec<_>>(), [bulk]);
        assert_eq!(selected.with_ordinary_memory_profiles(&[]).unwrap().ordinary_bulk_windows().collect::<std::vec::Vec<_>>(), [bulk]);
        assert_eq!(selected.with_ordinary_bulk_windows(&[]).unwrap().ordinary_memory_profiles().collect::<std::vec::Vec<_>>(), [memory]);
        let mut wrong_source = memory;
        wrong_source.source_object_id[0] ^= 1;
        assert_eq!(base.with_ordinary_memory_profiles(&[wrong_source]), Err(Error::OrdinaryMemory));
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn complete_window_pin_is_separate_from_owner_source_object_id() {
        let window = b"SOSNSEL2complete checked window";
        let base = selection();
        let selected = BootNativeSourceSelection::new(
            base.owner_policy(),
            base.workspace_generation(),
            base.domain(),
            base.source_bytes(),
            base.action(),
            base.entry_contract(),
            base.limits(),
            crate::raw_store::raw_store_object_id(window),
        )
        .unwrap();
        assert_eq!(selected.check_complete_selection(window), Ok(()));
        assert_eq!(
            selected.action().source_object_id,
            base.action().source_object_id
        );
        assert_eq!(
            selected.check_complete_selection(b"SOSWSEL2complete checked window"),
            Err(Error::Composition)
        );
        assert_eq!(
            selected.check_complete_selection(b"SOSNSEL2different complete window"),
            Err(Error::Composition)
        );
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn source_owner_mismatch_is_rejected_even_with_exact_machine_object_pin() {
        use crate::workspace_policy::WorkspaceIsolation;
        let expected = owner();
        let mut variants = std::vec![
            WorkspacePolicy {
                workspace: 2,
                ..expected
            },
            WorkspacePolicy {
                isolation: WorkspaceIsolation::TrustedSandbox,
                ..expected
            },
            WorkspacePolicy {
                assembler_deployment: "other-assembler",
                ..expected
            },
        ];
        for index in 0..11 {
            let mut limits = expected.limits;
            match index {
                0 => limits.period_ns += 1,
                1 => limits.cpu_time_ns += 1,
                2 => limits.io_bytes += 1,
                3 => limits.virtual_pages += 1,
                4 => limits.preserve_pages += 1,
                5 => limits.resident_pages += 1,
                6 => limits.io_queue_entries += 1,
                7 => limits.processes += 1,
                8 => limits.threads += 1,
                9 => limits.handle_entries += 1,
                10 => limits.inbound_invocations += 1,
                _ => unreachable!(),
            }
            variants.push(WorkspacePolicy { limits, ..expected });
        }
        for actual in variants {
            let mut source = std::vec![0; 8 + OWNER_MAX_BYTES];
            source[..8].copy_from_slice(b"SOSWSEL2");
            let length = actual.encode_into(&mut source[8..]).unwrap();
            source.truncate(8 + length);
            let mut hash = blake3::Hasher::new();
            hash.update(crate::raw_store::RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
            hash.update(&source);
            let selection = BootNativeSourceSelection::new(
                expected,
                1,
                RawStoreDomainId::new(4).unwrap(),
                source.len() as u64,
                action(*hash.finalize().as_bytes()),
                EntryContractId::new([0x61; 16]).unwrap(),
                limits(),
                [0x66; 32],
            )
            .unwrap();
            assert_eq!(
                selection.check_source(&source),
                Err(Error::Source),
                "{actual:?}"
            );
            // Matching the independent owner accepts the same bytes and pin; this remains
            // only an owner-prefix check, not a complete composition check.
            let matching = BootNativeSourceSelection::new(
                actual,
                1,
                selection.domain(),
                selection.source_bytes(),
                selection.action(),
                selection.entry_contract(),
                ResourceLimits {
                    period_ns: actual.limits.period_ns,
                    ..selection.limits()
                },
                [0x66; 32],
            )
            .unwrap();
            matching.check_source(&source).unwrap();
        }
    }

    #[test]
    fn selector_rejects_invalid_owner_and_selected_resources_outside_owner() {
        let source = selection();
        for key in ["", ".", "..", "bad/key", "bad\\key"] {
            assert_eq!(
                BootNativeSourceSelection::new(
                    WorkspacePolicy {
                        assembler_deployment: key,
                        ..owner()
                    },
                    1,
                    source.domain(),
                    source.source_bytes(),
                    source.action(),
                    source.entry_contract(),
                    source.limits(),
                    [0x66; 32],
                ),
                Err(Error::OwnerPolicy)
            );
        }
        for owner_limits in [
            ResourceLimits {
                period_ns: 0,
                ..owner().limits
            },
            ResourceLimits {
                virtual_pages: u64::MAX,
                ..owner().limits
            },
        ] {
            assert_eq!(
                BootNativeSourceSelection::new(
                    WorkspacePolicy {
                        limits: owner_limits,
                        ..owner()
                    },
                    1,
                    source.domain(),
                    source.source_bytes(),
                    source.action(),
                    source.entry_contract(),
                    source.limits(),
                    [0x66; 32],
                ),
                Err(Error::OwnerPolicy)
            );
        }
        for limits in [
            ResourceLimits {
                period_ns: 2,
                ..source.limits()
            },
            ResourceLimits {
                virtual_pages: 17,
                ..source.limits()
            },
        ] {
            assert_eq!(
                BootNativeSourceSelection::new(
                    owner(),
                    1,
                    source.domain(),
                    source.source_bytes(),
                    source.action(),
                    source.entry_contract(),
                    limits,
                    [0x66; 32],
                ),
                Err(Error::Resources)
            );
        }
    }
}
