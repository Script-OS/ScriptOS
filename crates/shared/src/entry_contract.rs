//! Authority-free wire codec for the ordinary EntryContract v1.

use crate::kernel_abi::{HandleType, RawHandle, KERNEL_ABI_REVISION};
use crate::package_service_requirements::ServiceRequirement;
use crate::startup_abi::{
    EntryContractId, StartupDataHeader, StartupEnvironment, STARTUP_ABI_REVISION,
};

pub const MAGIC: [u8; 8] = *b"SOSECTR1";
pub const SCHEMA_MAJOR: u16 = 1;
pub const HEADER_BYTES: usize = 64;
pub const SLOT_BYTES: usize = 64;
pub const MAX_SLOTS: usize = 32;
pub const MAX_ENVIRONMENT_KEYS: usize = 64;
pub const MAX_KEY_BYTES: usize = 64;
pub const MAX_BYTES: usize =
    HEADER_BYTES + MAX_SLOTS * SLOT_BYTES + MAX_ENVIRONMENT_KEYS * (1 + MAX_KEY_BYTES);

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvironmentMode {
    NoEnvironment = 1,
    Keys = 2,
}

impl EnvironmentMode {
    fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::NoEnvironment),
            2 => Some(Self::Keys),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    ProcessSelf = 1,
    Namespace = 2,
    StandardInput = 3,
    StandardOutput = 4,
    StandardError = 5,
    WorkingDirectory = 6,
    ServiceClient = 7,
    ServiceProvider = 8,
    EntrySpecific = 9,
}

impl Purpose {
    fn from_raw(raw: u8) -> Option<Self> {
        Some(match raw {
            1 => Self::ProcessSelf,
            2 => Self::Namespace,
            3 => Self::StandardInput,
            4 => Self::StandardOutput,
            5 => Self::StandardError,
            6 => Self::WorkingDirectory,
            7 => Self::ServiceClient,
            8 => Self::ServiceProvider,
            9 => Self::EntrySpecific,
            _ => return None,
        })
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Required = 1,
    Optional = 2,
}

impl Presence {
    fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::Required),
            2 => Some(Self::Optional),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub target_slot: u32,
    pub kind: HandleType,
    pub purpose: Purpose,
    pub presence: Presence,
    pub interface: Option<ServiceRequirement>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Input<'a> {
    pub id: EntryContractId,
    pub environment: EnvironmentMode,
    pub slots: &'a [Slot],
    pub environment_keys: &'a [&'a str],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    TooShort,
    TooManyBytes,
    BadMagic,
    UnsupportedSchema,
    BadHeader,
    LengthMismatch,
    Capacity,
    ReservedNonZero,
    InvalidId,
    InvalidAbi,
    InvalidSlot,
    InvalidPurpose,
    InvalidPresence,
    DuplicateSlot,
    UnorderedSlot,
    DuplicatePurpose,
    MissingRequired,
    InvalidInterface,
    InvalidEnvironment,
    InvalidKey,
    UnorderedKey,
    DuplicateKey,
    OutputTooSmall,
    StartupMismatch,
}

pub struct EntryContract<'a> {
    bytes: &'a [u8],
    slots: usize,
    keys: usize,
    mode: EnvironmentMode,
}

impl<'a> EntryContract<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_BYTES {
            return Err(Error::TooShort);
        }
        if bytes.len() > MAX_BYTES {
            return Err(Error::TooManyBytes);
        }
        if bytes[..8] != MAGIC {
            return Err(Error::BadMagic);
        }
        if read_u16(bytes, 8) != SCHEMA_MAJOR {
            return Err(Error::UnsupportedSchema);
        }
        if read_u16(bytes, 10) as usize != HEADER_BYTES {
            return Err(Error::BadHeader);
        }
        let total = read_u32(bytes, 12) as usize;
        if total != bytes.len() {
            return Err(Error::LengthMismatch);
        }
        let mut id = [0; 16];
        id.copy_from_slice(&bytes[16..32]);
        if EntryContractId::new(id).is_none() {
            return Err(Error::InvalidId);
        }
        if read_u32(bytes, 32) != KERNEL_ABI_REVISION || read_u16(bytes, 36) != STARTUP_ABI_REVISION
        {
            return Err(Error::InvalidAbi);
        }
        let slots = read_u16(bytes, 38) as usize;
        if slots > MAX_SLOTS || read_u16(bytes, 40) as usize != SLOT_BYTES {
            return Err(Error::Capacity);
        }
        let mode = EnvironmentMode::from_raw(bytes[42]).ok_or(Error::InvalidEnvironment)?;
        if bytes[43] != 0 || read_u16(bytes, 46) != 0 || bytes[52..64].iter().any(|b| *b != 0) {
            return Err(Error::ReservedNonZero);
        }
        let keys = read_u16(bytes, 44) as usize;
        if keys > MAX_ENVIRONMENT_KEYS || mode == EnvironmentMode::NoEnvironment && keys != 0 {
            return Err(Error::InvalidEnvironment);
        }
        let key_bytes = read_u32(bytes, 48) as usize;
        let slot_end = HEADER_BYTES
            .checked_add(slots.checked_mul(SLOT_BYTES).ok_or(Error::Capacity)?)
            .ok_or(Error::Capacity)?;
        if slot_end > total {
            return Err(Error::LengthMismatch);
        }
        let mut previous_slot = None;
        let mut seen_purpose = 0u16;
        let mut required = 0u16;
        for i in 0..slots {
            let raw = &bytes[HEADER_BYTES + i * SLOT_BYTES..HEADER_BYTES + (i + 1) * SLOT_BYTES];
            let slot = decode_slot(raw)?;
            if previous_slot.is_some_and(|p| slot.target_slot <= p) {
                return Err(if previous_slot == Some(slot.target_slot) {
                    Error::DuplicateSlot
                } else {
                    Error::UnorderedSlot
                });
            }
            previous_slot = Some(slot.target_slot);
            validate_slot(slot)?;
            if (1..=6).contains(&(slot.purpose as u8)) {
                let bit = 1u16 << (slot.purpose as u8 - 1);
                if seen_purpose & bit != 0 {
                    return Err(Error::DuplicatePurpose);
                }
                seen_purpose |= bit;
            }
            if slot.presence == Presence::Required {
                required |= 1u16 << (slot.purpose as u8 - 1);
            }
        }
        if required & 0b11 != 0b11 {
            return Err(Error::MissingRequired);
        }
        let key_end = slot_end.checked_add(key_bytes).ok_or(Error::Capacity)?;
        if key_end != total {
            return Err(Error::LengthMismatch);
        }
        let mut cursor = slot_end;
        let mut previous: Option<&[u8]> = None;
        for _ in 0..keys {
            if cursor >= key_end {
                return Err(Error::LengthMismatch);
            }
            let len = bytes[cursor] as usize;
            cursor += 1;
            if !(1..=MAX_KEY_BYTES).contains(&len)
                || cursor.checked_add(len).filter(|e| *e <= key_end).is_none()
            {
                return Err(Error::InvalidKey);
            }
            let key = &bytes[cursor..cursor + len];
            cursor += len;
            if !valid_key(key) {
                return Err(Error::InvalidKey);
            }
            if previous.is_some_and(|p| p >= key) {
                return Err(if previous == Some(key) {
                    Error::DuplicateKey
                } else {
                    Error::UnorderedKey
                });
            }
            previous = Some(key);
        }
        if cursor != key_end {
            return Err(Error::LengthMismatch);
        }
        Ok(Self {
            bytes,
            slots,
            keys,
            mode,
        })
    }
    pub fn id(&self) -> EntryContractId {
        EntryContractId::new(self.id_bytes()).unwrap()
    }
    fn id_bytes(&self) -> [u8; 16] {
        let mut id = [0; 16];
        id.copy_from_slice(&self.bytes[16..32]);
        id
    }
    pub const fn environment(&self) -> EnvironmentMode {
        self.mode
    }
    pub const fn slot_count(&self) -> usize {
        self.slots
    }
    pub fn slot(&self, index: usize) -> Option<Slot> {
        if index >= self.slots {
            None
        } else {
            decode_slot(
                &self.bytes
                    [HEADER_BYTES + index * SLOT_BYTES..HEADER_BYTES + (index + 1) * SLOT_BYTES],
            )
            .ok()
        }
    }
    pub const fn environment_key_count(&self) -> usize {
        self.keys
    }
    pub fn environment_key(&self, index: usize) -> Option<&'a str> {
        if index >= self.keys {
            return None;
        }
        let mut at = HEADER_BYTES + self.slots * SLOT_BYTES;
        for n in 0..=index {
            let len = *self.bytes.get(at)? as usize;
            at += 1;
            let key = self.bytes.get(at..at + len)?;
            if n == index {
                return core::str::from_utf8(key).ok();
            }
            at += len;
        }
        None
    }
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }
    /// Checks the ordinary contract ID, environment mode and absent BootRoot provisioning;
    /// this does not authorize
    /// handles, capabilities, environment contents, or memory mappings.
    pub fn check_startup_header(&self, header: &StartupDataHeader) -> Result<(), Error> {
        if header.entry_contract != self.id()
            || header.provisioning_kind != crate::startup_abi::STARTUP_PROVISIONING_KIND_ABSENT
            || header.provisioning_offset != 0
            || header.provisioning_bytes != 0
        {
            return Err(Error::StartupMismatch);
        }
        let mode = match header.environment {
            StartupEnvironment::NoEnvironment => EnvironmentMode::NoEnvironment,
            StartupEnvironment::EnvBlock { .. } => EnvironmentMode::Keys,
        };
        if mode != self.mode {
            return Err(Error::StartupMismatch);
        }
        Ok(())
    }
}

pub fn encode(input: &Input<'_>, output: &mut [u8]) -> Result<usize, Error> {
    if input.slots.len() > MAX_SLOTS || input.environment_keys.len() > MAX_ENVIRONMENT_KEYS {
        return Err(Error::Capacity);
    }
    if EntryContractId::new(input.id.bytes()).is_none() {
        return Err(Error::InvalidId);
    }
    if input.environment == EnvironmentMode::NoEnvironment && !input.environment_keys.is_empty() {
        return Err(Error::InvalidEnvironment);
    }
    let mut key_bytes = 0usize;
    let mut previous_key = None;
    for key in input.environment_keys.iter().copied() {
        let raw = key.as_bytes();
        if !valid_key(raw) {
            return Err(Error::InvalidKey);
        }
        if previous_key.is_some_and(|p: &[u8]| p >= raw) {
            return Err(if previous_key == Some(raw) {
                Error::DuplicateKey
            } else {
                Error::UnorderedKey
            });
        }
        previous_key = Some(raw);
        key_bytes = key_bytes
            .checked_add(1 + raw.len())
            .ok_or(Error::Capacity)?;
    }
    let total = HEADER_BYTES
        .checked_add(
            input
                .slots
                .len()
                .checked_mul(SLOT_BYTES)
                .ok_or(Error::Capacity)?,
        )
        .and_then(|n| n.checked_add(key_bytes))
        .ok_or(Error::Capacity)?;
    if total > MAX_BYTES {
        return Err(Error::Capacity);
    }
    if output.len() < total {
        return Err(Error::OutputTooSmall);
    }
    let mut seen_slot = None;
    let mut seen_purpose = 0u16;
    let mut required = 0u16;
    for slot in input.slots.iter().copied() {
        if seen_slot.is_some_and(|p| slot.target_slot <= p) {
            return Err(if seen_slot == Some(slot.target_slot) {
                Error::DuplicateSlot
            } else {
                Error::UnorderedSlot
            });
        }
        seen_slot = Some(slot.target_slot);
        validate_slot(slot)?;
        if (1..=6).contains(&(slot.purpose as u8)) {
            let bit = 1u16 << (slot.purpose as u8 - 1);
            if seen_purpose & bit != 0 {
                return Err(Error::DuplicatePurpose);
            }
            seen_purpose |= bit;
        }
        if slot.presence == Presence::Required {
            required |= 1u16 << (slot.purpose as u8 - 1);
        }
    }
    if required & 0b11 != 0b11 {
        return Err(Error::MissingRequired);
    }
    let mut header = [0u8; HEADER_BYTES];
    header[..8].copy_from_slice(&MAGIC);
    put_u16(&mut header, 8, SCHEMA_MAJOR);
    put_u16(&mut header, 10, HEADER_BYTES as u16);
    put_u32(&mut header, 12, total as u32);
    header[16..32].copy_from_slice(&input.id.bytes());
    put_u32(&mut header, 32, KERNEL_ABI_REVISION);
    put_u16(&mut header, 36, STARTUP_ABI_REVISION);
    put_u16(&mut header, 38, input.slots.len() as u16);
    put_u16(&mut header, 40, SLOT_BYTES as u16);
    header[42] = input.environment as u8;
    put_u16(&mut header, 44, input.environment_keys.len() as u16);
    put_u32(&mut header, 48, key_bytes as u32);
    output[..HEADER_BYTES].copy_from_slice(&header);
    for (i, slot) in input.slots.iter().copied().enumerate() {
        encode_slot(
            &mut output[HEADER_BYTES + i * SLOT_BYTES..HEADER_BYTES + (i + 1) * SLOT_BYTES],
            slot,
        );
    }
    let mut at = HEADER_BYTES + input.slots.len() * SLOT_BYTES;
    for key in input.environment_keys.iter().copied() {
        output[at] = key.len() as u8;
        at += 1;
        output[at..at + key.len()].copy_from_slice(key.as_bytes());
        at += key.len();
    }
    Ok(total)
}

fn validate_slot(slot: Slot) -> Result<(), Error> {
    if slot.target_slot > RawHandle::SLOT_MASK as u32 {
        return Err(Error::InvalidSlot);
    }
    if matches!(
        slot.purpose,
        Purpose::ProcessSelf
            | Purpose::Namespace
            | Purpose::ServiceClient
            | Purpose::ServiceProvider
    ) && slot.presence != Presence::Required
    {
        return Err(Error::InvalidPresence);
    }
    let expected = match slot.purpose {
        Purpose::ProcessSelf => HandleType::Process,
        Purpose::Namespace => HandleType::Namespace,
        Purpose::StandardInput => HandleType::ByteSource,
        Purpose::StandardOutput | Purpose::StandardError => HandleType::ByteSink,
        Purpose::WorkingDirectory => HandleType::Directory,
        Purpose::ServiceClient | Purpose::ServiceProvider => HandleType::Endpoint,
        Purpose::EntrySpecific => return validate_interface(slot),
    };
    if slot.kind != expected {
        return Err(Error::InvalidPurpose);
    }
    validate_interface(slot)
}
fn validate_interface(slot: Slot) -> Result<(), Error> {
    match (slot.kind == HandleType::Endpoint, slot.interface) {
        (true, Some(i))
            if i.interface_id != [0; 2]
                && i.interface_revision != 0
                && i.contract_digest != [0; 32] =>
        {
            Ok(())
        }
        (false, None) => Ok(()),
        _ => Err(Error::InvalidInterface),
    }
}
fn decode_slot(raw: &[u8]) -> Result<Slot, Error> {
    let kind = HandleType::from_tag(read_u16(raw, 4)).ok_or(Error::InvalidSlot)?;
    let purpose = Purpose::from_raw(raw[6]).ok_or(Error::InvalidPurpose)?;
    let presence = Presence::from_raw(raw[7]).ok_or(Error::InvalidPresence)?;
    if raw[28..32].iter().any(|b| *b != 0) {
        return Err(Error::ReservedNonZero);
    }
    let id = [read_u64(raw, 8), read_u64(raw, 16)];
    let revision = read_u32(raw, 24);
    let mut digest = [0; 32];
    digest.copy_from_slice(&raw[32..64]);
    let interface = if kind == HandleType::Endpoint {
        Some(ServiceRequirement {
            interface_id: id,
            interface_revision: revision,
            contract_digest: digest,
        })
    } else {
        if id != [0; 2] || revision != 0 || digest != [0; 32] {
            return Err(Error::InvalidInterface);
        }
        None
    };
    Ok(Slot {
        target_slot: read_u32(raw, 0),
        kind,
        purpose,
        presence,
        interface,
    })
}
fn encode_slot(raw: &mut [u8], slot: Slot) {
    raw.fill(0);
    put_u32(raw, 0, slot.target_slot);
    put_u16(raw, 4, slot.kind as u16);
    raw[6] = slot.purpose as u8;
    raw[7] = slot.presence as u8;
    if let Some(i) = slot.interface {
        put_u64(raw, 8, i.interface_id[0]);
        put_u64(raw, 16, i.interface_id[1]);
        put_u32(raw, 24, i.interface_revision);
        raw[32..64].copy_from_slice(&i.contract_digest);
    }
}
fn valid_key(key: &[u8]) -> bool {
    if key.is_empty()
        || key.len() > MAX_KEY_BYTES
        || !(key[0].is_ascii_alphabetic() || key[0] == b'_')
    {
        return false;
    }
    key.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_')
}
fn read_u16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn read_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
fn read_u64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
fn put_u16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes())
}
fn put_u32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes())
}
fn put_u64(b: &mut [u8], o: usize, v: u64) {
    b[o..o + 8].copy_from_slice(&v.to_le_bytes())
}
