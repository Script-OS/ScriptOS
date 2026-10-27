//! ScriptOS EntryContract StartupData v2 authority-free wire decoder.
//!
//! StartupData carries bounded application input, an optional immutable EnvBlock reference,
//! and an optional typed BootRoot provisioning region. It never grants identity, handles,
//! namespace access, or any other authority. Magic stays `SOSSTRT1`; the revision field is 2.

use crate::boot_native_source::BootNativeSourceSelection;
use crate::bootstrap_catalog::{CatalogBinding, CATALOG_BINDING_BYTES};
use crate::build_provenance::MAX_TRUSTED_PROVENANCE_KEYS;

pub const STARTUP_DATA_MAGIC: [u8; 8] = *b"SOSSTRT1";
pub const STARTUP_ABI_REVISION: u16 = 2;
pub const STARTUP_DATA_HEADER_BYTES: usize = 128;
pub const STARTUP_ARG_RECORD_BYTES: usize = 8;
pub const STARTUP_DATA_MAX_BYTES: usize = 64 * 1024;
pub const STARTUP_ARG_MAX_COUNT: usize = 256;
pub const STARTUP_ARG_MAX_BYTES: usize = 4096;
pub const ENV_BLOCK_MAX_BYTES: u32 = 256 * 1024;
pub const STARTUP_MAPPING_ALIGNMENT: u64 = 4096;
pub const STARTUP_PROVISIONING_KIND_ABSENT: u32 = 0;
pub const STARTUP_PROVISIONING_KIND_PACKAGE: u32 = 1;
pub const STARTUP_PROVISIONING_KIND_ASSEMBLER: u32 = 2;
pub const STARTUP_PROVISIONING_KIND_MM: u32 = 3;
/// Immutable service configuration; each service validates its authority-free value schema.
pub const STARTUP_PROVISIONING_KIND_SERVICE: u32 = 4;
pub const MM_PROVISIONING_PREFIX_BYTES: usize =
    CATALOG_BINDING_BYTES + crate::boot_native_source::BYTES;
pub const ASSEMBLER_PROVISIONING_PREFIX_BYTES: usize =
    MM_PROVISIONING_PREFIX_BYTES + INITIAL_BLUEPRINT_SELECTION_OBJECT_ID_BYTES;
pub const INITIAL_BLUEPRINT_SELECTION_OBJECT_ID_BYTES: usize = 32;
pub const STARTUP_PROVENANCE_TRUST_HEADER_BYTES: usize = 16;
pub const STARTUP_PROVENANCE_TRUST_KEY_BYTES: usize = 64;
/// One loader-specific argument appended by the assembler after ordinary application arguments.
/// It binds the selected immutable record to the exact payload exposed by the Namespace view.
const LOADER_BINDING_VALUE_BYTES: usize = 32 + 8 + 4 + 32 + 8 + 4 + 8 + 11 * 8;
pub const LOADER_BINDING_ARGUMENT_BYTES: usize = 4 + 2 * LOADER_BINDING_VALUE_BYTES;
const LOADER_BINDING_PREFIX: &[u8; 4] = b"lc2:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoaderStartBinding {
    pub configuration_object_id: [u8; 32],
    pub configuration_revision: u64,
    pub payload_bytes: u32,
    pub payload_digest: [u8; 32],
    pub workspace_id: u64,
    pub workspace_generation: u32,
    pub loader_operation: u64,
    pub parent_limits: crate::resource_policy::ResourceLimits,
}

impl LoaderStartBinding {
    pub fn encode(self, output: &mut [u8; LOADER_BINDING_ARGUMENT_BYTES]) -> Option<&str> {
        if self.configuration_object_id == [0; 32]
            || self.configuration_revision == 0
            || self.payload_bytes > crate::blueprint_selection::MAX_CONFIGURATION_BYTES as u32
            || self.workspace_id == 0
            || self.workspace_generation == 0
            || self.loader_operation == 0
            || self.loader_operation == u64::MAX
            || !self.parent_limits.is_well_formed()
            || !self.parent_limits.memory_page_limits().is_well_formed()
        {
            return None;
        }
        output[..4].copy_from_slice(LOADER_BINDING_PREFIX);
        let mut cursor = 4;
        for bytes in [
            self.configuration_object_id.as_slice(),
            self.configuration_revision.to_le_bytes().as_slice(),
            self.payload_bytes.to_le_bytes().as_slice(),
            self.payload_digest.as_slice(),
            self.workspace_id.to_le_bytes().as_slice(),
            self.workspace_generation.to_le_bytes().as_slice(),
            self.loader_operation.to_le_bytes().as_slice(),
            self.parent_limits.period_ns.to_le_bytes().as_slice(),
            self.parent_limits.cpu_time_ns.to_le_bytes().as_slice(),
            self.parent_limits.io_bytes.to_le_bytes().as_slice(),
            self.parent_limits.virtual_pages.to_le_bytes().as_slice(),
            self.parent_limits.preserve_pages.to_le_bytes().as_slice(),
            self.parent_limits.resident_pages.to_le_bytes().as_slice(),
            self.parent_limits.io_queue_entries.to_le_bytes().as_slice(),
            self.parent_limits.processes.to_le_bytes().as_slice(),
            self.parent_limits.threads.to_le_bytes().as_slice(),
            self.parent_limits.handle_entries.to_le_bytes().as_slice(),
            self.parent_limits.inbound_invocations.to_le_bytes().as_slice(),
        ] {
            for &byte in bytes {
                output[cursor] = b"0123456789abcdef"[(byte >> 4) as usize];
                output[cursor + 1] = b"0123456789abcdef"[(byte & 15) as usize];
                cursor += 2;
            }
        }
        core::str::from_utf8(output).ok()
    }

    pub fn parse(argument: &str) -> Option<Self> {
        let bytes = argument.as_bytes();
        if bytes.len() != LOADER_BINDING_ARGUMENT_BYTES || &bytes[..4] != LOADER_BINDING_PREFIX {
            return None;
        }
        let mut decoded = [0u8; LOADER_BINDING_VALUE_BYTES];
        for (index, chunk) in bytes[4..].chunks_exact(2).enumerate() {
            let nibble = |byte| match byte {
                b'0'..=b'9' => Some(byte - b'0'),
                b'a'..=b'f' => Some(byte - b'a' + 10),
                _ => None,
            };
            decoded[index] = (nibble(chunk[0])? << 4) | nibble(chunk[1])?;
        }
        let mut cursor = 76;
        let next_u64 = |cursor: &mut usize| {
            let value = u64::from_le_bytes(decoded[*cursor..*cursor + 8].try_into().ok()?);
            *cursor += 8;
            Some(value)
        };
        let workspace_id = next_u64(&mut cursor)?;
        let workspace_generation = u32::from_le_bytes(decoded[cursor..cursor + 4].try_into().ok()?);
        cursor += 4;
        let loader_operation = next_u64(&mut cursor)?;
        let parent_limits = crate::resource_policy::ResourceLimits {
            period_ns: next_u64(&mut cursor)?,
            cpu_time_ns: next_u64(&mut cursor)?,
            io_bytes: next_u64(&mut cursor)?,
            virtual_pages: next_u64(&mut cursor)?,
            preserve_pages: next_u64(&mut cursor)?,
            resident_pages: next_u64(&mut cursor)?,
            io_queue_entries: next_u64(&mut cursor)?,
            processes: next_u64(&mut cursor)?,
            threads: next_u64(&mut cursor)?,
            handle_entries: next_u64(&mut cursor)?,
            inbound_invocations: next_u64(&mut cursor)?,
        };
        let result = Self {
            configuration_object_id: decoded[..32].try_into().ok()?,
            configuration_revision: u64::from_le_bytes(decoded[32..40].try_into().ok()?),
            payload_bytes: u32::from_le_bytes(decoded[40..44].try_into().ok()?),
            payload_digest: decoded[44..76].try_into().ok()?,
            workspace_id,
            workspace_generation,
            loader_operation,
            parent_limits,
        };
        (result.configuration_object_id != [0; 32]
            && result.configuration_revision != 0
            && result.payload_bytes <= crate::blueprint_selection::MAX_CONFIGURATION_BYTES as u32
            && result.workspace_id != 0
            && result.workspace_generation != 0
            && result.loader_operation != 0
            && result.loader_operation != u64::MAX
            && result.parent_limits.is_well_formed()
            && result.parent_limits.memory_page_limits().is_well_formed())
            .then_some(result)
    }
}

const _: () = {
    assert!(
        CATALOG_BINDING_BYTES
            + STARTUP_PROVENANCE_TRUST_HEADER_BYTES
            + STARTUP_PROVENANCE_TRUST_KEY_BYTES
            <= STARTUP_DATA_MAX_BYTES
    );
    assert!(
        ASSEMBLER_PROVISIONING_PREFIX_BYTES
            + STARTUP_PROVENANCE_TRUST_HEADER_BYTES
            + MAX_TRUSTED_PROVENANCE_KEYS * STARTUP_PROVENANCE_TRUST_KEY_BYTES
            + STARTUP_DATA_HEADER_BYTES
            <= STARTUP_DATA_MAX_BYTES
    );
};

pub const STARTUP_DATA_FLAG_NO_ENVIRONMENT: u32 = 1 << 0;
pub const STARTUP_DATA_FLAG_ENVIRONMENT_PRESENT: u32 = 1 << 1;

/// Canonical empty-argv StartupData header for the ordinary no-environment entry contract.
/// The returned fixed-size wire value is directly parseable and needs no allocator.
pub const fn encode_no_environment_header(contract: EntryContractId) -> [u8; STARTUP_DATA_HEADER_BYTES] {
    let mut bytes = [0; STARTUP_DATA_HEADER_BYTES];
    let mut i = 0;
    while i < STARTUP_DATA_MAGIC.len() {
        bytes[i] = STARTUP_DATA_MAGIC[i];
        i += 1;
    }
    put_u16(&mut bytes, 8, STARTUP_ABI_REVISION);
    put_u16(&mut bytes, 10, STARTUP_DATA_HEADER_BYTES as u16);
    put_u32(&mut bytes, 12, STARTUP_DATA_FLAG_NO_ENVIRONMENT);
    put_u32(&mut bytes, 16, STARTUP_DATA_HEADER_BYTES as u32);
    put_u32(&mut bytes, 20, 0);
    put_u16(&mut bytes, 24, STARTUP_ARG_RECORD_BYTES as u16);
    put_u32(&mut bytes, 28, STARTUP_DATA_HEADER_BYTES as u32);
    put_u32(&mut bytes, 32, STARTUP_DATA_HEADER_BYTES as u32);
    put_u32(&mut bytes, 36, 0);
    let id = contract.bytes();
    i = 0;
    while i < id.len() {
        bytes[40 + i] = id[i];
        i += 1;
    }
    bytes
}

/// Return the canonical wire size for a no-environment StartupData value with these arguments.
/// This validates the same argument constraints as the decoder and does not allocate.
pub fn no_environment_startup_bytes(arguments: &[&str]) -> Result<usize, StartupDataError> {
    if arguments.len() > STARTUP_ARG_MAX_COUNT {
        return Err(StartupDataError::CapacityExceeded);
    }
    let records_bytes = arguments
        .len()
        .checked_mul(STARTUP_ARG_RECORD_BYTES)
        .ok_or(StartupDataError::InvalidLength)?;
    let mut payload_bytes = 0usize;
    for argument in arguments {
        let bytes = argument.as_bytes();
        if bytes.len() > STARTUP_ARG_MAX_BYTES || validate_text(bytes).is_err() {
            return Err(StartupDataError::InvalidArgument);
        }
        payload_bytes = payload_bytes
            .checked_add(bytes.len())
            .ok_or(StartupDataError::InvalidLength)?;
    }
    let total_bytes = STARTUP_DATA_HEADER_BYTES
        .checked_add(records_bytes)
        .and_then(|bytes| bytes.checked_add(payload_bytes))
        .ok_or(StartupDataError::InvalidLength)?;
    if total_bytes > STARTUP_DATA_MAX_BYTES {
        return Err(StartupDataError::InvalidLength);
    }
    Ok(total_bytes)
}

/// Encode canonical no-environment StartupData with application arguments only.
/// On error, `output` is unchanged; on success, only the returned prefix is written.
pub fn encode_no_environment_arguments(
    contract: EntryContractId,
    arguments: &[&str],
    output: &mut [u8],
) -> Result<usize, StartupDataError> {
    let total_bytes = no_environment_startup_bytes(arguments)?;
    if output.len() < total_bytes {
        return Err(StartupDataError::InvalidLength);
    }

    output[..total_bytes].fill(0);
    output[..STARTUP_DATA_HEADER_BYTES].copy_from_slice(&encode_no_environment_header(contract));
    put_u32(output, 16, total_bytes as u32);
    put_u32(output, 20, arguments.len() as u32);
    let payload_offset = STARTUP_DATA_HEADER_BYTES + arguments.len() * STARTUP_ARG_RECORD_BYTES;
    put_u32(output, 32, payload_offset as u32);
    let payload_bytes = total_bytes - payload_offset;
    put_u32(output, 36, payload_bytes as u32);

    let mut payload_cursor = payload_offset;
    for (index, argument) in arguments.iter().enumerate() {
        let argument_bytes = argument.as_bytes();
        let record = STARTUP_DATA_HEADER_BYTES + index * STARTUP_ARG_RECORD_BYTES;
        put_u32(output, record, payload_cursor as u32);
        put_u32(output, record + 4, argument_bytes.len() as u32);
        let end = payload_cursor + argument_bytes.len();
        output[payload_cursor..end].copy_from_slice(argument_bytes);
        payload_cursor = end;
    }
    debug_assert_eq!(payload_cursor, total_bytes);
    Ok(total_bytes)
}

/// Encode the same argument framing with an immutable service configuration tail.
pub fn encode_no_environment_service_arguments(contract: EntryContractId, arguments: &[&str],
    configuration: &[u8], output: &mut [u8],
) -> Result<usize, StartupDataError> {
    let prefix = no_environment_startup_bytes(arguments)?;
    let total = prefix.checked_add(configuration.len()).ok_or(StartupDataError::InvalidLength)?;
    if configuration.is_empty() || total > STARTUP_DATA_MAX_BYTES || output.len() < total {
        return Err(StartupDataError::InvalidLength);
    }
    encode_no_environment_arguments(contract, arguments, &mut output[..prefix])?;
    output[prefix..total].copy_from_slice(configuration);
    put_u32(output, 16, total as u32);
    put_u32(output, 120, STARTUP_PROVISIONING_KIND_SERVICE);
    put_u16(output, 124, prefix as u16);
    put_u16(output, 126, configuration.len() as u16);
    Ok(total)
}

const fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    let raw = value.to_le_bytes();
    bytes[offset] = raw[0];
    bytes[offset + 1] = raw[1];
}

const fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    let raw = value.to_le_bytes();
    let mut i = 0;
    while i < raw.len() {
        bytes[offset + i] = raw[i];
        i += 1;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupDataError {
    Truncated,
    InvalidMagic,
    UnsupportedRevision(u16),
    InvalidHeader,
    UnknownFlags,
    NonZeroReserved,
    InvalidLength,
    CapacityExceeded,
    InvalidEntryContract,
    InvalidArgument,
    InvalidActionDisplay,
    InvalidEnvironment,
    InvalidProvisioning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntryContractId([u8; 16]);

impl EntryContractId {
    pub const fn new(bytes: [u8; 16]) -> Option<Self> {
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] != 0 {
                return Some(Self(bytes));
            }
            index += 1;
        }
        None
    }

    pub const fn bytes(self) -> [u8; 16] {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupEnvironment {
    NoEnvironment,
    EnvBlock {
        va: u64,
        bytes: u32,
        abi_revision: u16,
        env_revision: u64,
        view_digest: [u8; 32],
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartupDataHeader {
    pub total_bytes: u32,
    pub argv_count: u32,
    pub argv_records_offset: u32,
    pub argv_payload_offset: u32,
    pub argv_payload_bytes: u32,
    pub entry_contract: EntryContractId,
    pub environment: StartupEnvironment,
    pub action_display_offset: u32,
    pub action_display_bytes: u32,
    pub provisioning_kind: u32,
    pub provisioning_offset: u16,
    pub provisioning_bytes: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartupProvisioningRegion<'a> {
    pub kind: u32,
    pub bytes: &'a [u8],
}

/// RawStore ObjectId for the assembler's machine-approved initial Blueprint Selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitialBlueprintSelectionObjectId([u8; INITIAL_BLUEPRINT_SELECTION_OBJECT_ID_BYTES]);

impl InitialBlueprintSelectionObjectId {
    pub const fn new(bytes: [u8; INITIAL_BLUEPRINT_SELECTION_OBJECT_ID_BYTES]) -> Option<Self> {
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] != 0 {
                return Some(Self(bytes));
            }
            index += 1;
        }
        None
    }
    pub const fn bytes(self) -> [u8; INITIAL_BLUEPRINT_SELECTION_OBJECT_ID_BYTES] {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackageBootProvisioning<'a> {
    binding: CatalogBinding,
    trust_policy_epoch: u64,
    trust_roster: &'a [u8],
}

impl<'a> PackageBootProvisioning<'a> {
    pub const fn binding(self) -> CatalogBinding {
        self.binding
    }

    pub const fn trust_policy_epoch(self) -> u64 {
        self.trust_policy_epoch
    }

    pub const fn trust_roster(self) -> &'a [u8] {
        self.trust_roster
    }

    pub const fn key_count(self) -> usize {
        self.trust_roster.len() / STARTUP_PROVENANCE_TRUST_KEY_BYTES
    }

    /// Decode the complete approved roster into bounded caller storage. Only the
    /// first `key_count()` entries are policy keys; remaining entries are padding.
    #[cfg(feature = "boot-auth")]
    pub fn trusted_keys(
        self,
    ) -> Result<
        [crate::build_provenance::TrustedProvenanceKey; MAX_TRUSTED_PROVENANCE_KEYS],
        StartupDataError,
    > {
        let decode = |row: &[u8]| {
            crate::build_provenance::TrustedProvenanceKey::new(
                row[..32].try_into().unwrap(),
                row[32..].try_into().unwrap(),
            )
            .ok_or(StartupDataError::InvalidProvisioning)
        };
        let mut rows = self
            .trust_roster
            .chunks_exact(STARTUP_PROVENANCE_TRUST_KEY_BYTES);
        let mut keys = [decode(rows.next().ok_or(StartupDataError::InvalidProvisioning)?)?;
            MAX_TRUSTED_PROVENANCE_KEYS];
        for (index, row) in rows.enumerate() {
            keys[index + 1] = decode(row)?;
        }
        Ok(keys)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssemblerBootProvisioning<'a> {
    package: PackageBootProvisioning<'a>,
    source: Option<BootNativeSourceSelection>,
    initial_selection: Option<InitialBlueprintSelectionObjectId>,
}

impl<'a> AssemblerBootProvisioning<'a> {
    pub const fn binding(self) -> CatalogBinding {
        self.package.binding()
    }
    /// Machine-approved Package inputs. Stored records never select this policy.
    pub const fn package_inputs(self) -> PackageBootProvisioning<'a> {
        self.package
    }
    pub const fn source_selection(self) -> Option<BootNativeSourceSelection> {
        self.source
    }
    pub const fn initial_selection_object_id(self) -> Option<InitialBlueprintSelectionObjectId> {
        self.initial_selection
    }
}

/// Independent MM role approval. A role mismatch is rejected before decoding its inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmBootProvisioning<'a>{package:PackageBootProvisioning<'a>,source:Option<BootNativeSourceSelection>}
impl<'a> MmBootProvisioning<'a>{
 pub const fn binding(self)->CatalogBinding{self.package.binding()}
 pub const fn package_inputs(self)->PackageBootProvisioning<'a>{self.package}
 pub const fn source_selection(self)->Option<BootNativeSourceSelection>{self.source}
}

#[derive(Clone, Copy, Debug)]
pub struct StartupDataView<'a> {
    bytes: &'a [u8],
    header: StartupDataHeader,
}

impl<'a> StartupDataView<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, StartupDataError> {
        if bytes.len() < STARTUP_DATA_HEADER_BYTES {
            return Err(StartupDataError::Truncated);
        }
        if bytes[0..8] != STARTUP_DATA_MAGIC {
            return Err(StartupDataError::InvalidMagic);
        }
        let revision = read_u16(bytes, 8)?;
        if revision != STARTUP_ABI_REVISION {
            return Err(StartupDataError::UnsupportedRevision(revision));
        }
        if read_u16(bytes, 10)? as usize != STARTUP_DATA_HEADER_BYTES
            || read_u16(bytes, 24)? as usize != STARTUP_ARG_RECORD_BYTES
        {
            return Err(StartupDataError::InvalidHeader);
        }
        if read_u16(bytes, 26)? != 0 || read_u16(bytes, 70)? != 0 {
            return Err(StartupDataError::NonZeroReserved);
        }

        let total_bytes = read_u32(bytes, 16)? as usize;
        let argv_count = read_u32(bytes, 20)? as usize;
        if total_bytes != bytes.len() || total_bytes > STARTUP_DATA_MAX_BYTES {
            return Err(StartupDataError::InvalidLength);
        }
        if argv_count > STARTUP_ARG_MAX_COUNT {
            return Err(StartupDataError::CapacityExceeded);
        }
        let argv_records_offset = read_u32(bytes, 28)? as usize;
        let argv_payload_offset = read_u32(bytes, 32)? as usize;
        let argv_payload_bytes = read_u32(bytes, 36)? as usize;
        if argv_records_offset != STARTUP_DATA_HEADER_BYTES {
            return Err(StartupDataError::InvalidHeader);
        }
        let expected_payload_offset = argv_records_offset
            .checked_add(
                argv_count
                    .checked_mul(STARTUP_ARG_RECORD_BYTES)
                    .ok_or(StartupDataError::InvalidLength)?,
            )
            .ok_or(StartupDataError::InvalidLength)?;
        if argv_payload_offset != expected_payload_offset {
            return Err(StartupDataError::InvalidHeader);
        }
        let payload_end = argv_payload_offset
            .checked_add(argv_payload_bytes)
            .ok_or(StartupDataError::InvalidLength)?;
        if payload_end > total_bytes {
            return Err(StartupDataError::InvalidLength);
        }

        let mut entry_contract_bytes = [0u8; 16];
        entry_contract_bytes.copy_from_slice(exact_slice(bytes, 40, 16)?);
        let entry_contract = EntryContractId::new(entry_contract_bytes)
            .ok_or(StartupDataError::InvalidEntryContract)?;

        let environment = match read_u32(bytes, 12)? {
            STARTUP_DATA_FLAG_NO_ENVIRONMENT => {
                if read_u64(bytes, 56)? != 0
                    || read_u32(bytes, 64)? != 0
                    || read_u16(bytes, 68)? != 0
                    || read_u64(bytes, 72)? != 0
                    || !all_zero(exact_slice(bytes, 80, 32)?)
                {
                    return Err(StartupDataError::InvalidEnvironment);
                }
                StartupEnvironment::NoEnvironment
            }
            STARTUP_DATA_FLAG_ENVIRONMENT_PRESENT => {
                let va = read_u64(bytes, 56)?;
                let env_bytes = read_u32(bytes, 64)?;
                let abi_revision = read_u16(bytes, 68)?;
                let env_revision = read_u64(bytes, 72)?;
                let mut view_digest = [0u8; 32];
                view_digest.copy_from_slice(exact_slice(bytes, 80, 32)?);
                if va == 0
                    || va % STARTUP_MAPPING_ALIGNMENT != 0
                    || env_bytes == 0
                    || env_bytes > ENV_BLOCK_MAX_BYTES
                    || abi_revision == 0
                    || env_revision == 0
                    || digest_is_zero(&view_digest)
                {
                    return Err(StartupDataError::InvalidEnvironment);
                }
                StartupEnvironment::EnvBlock {
                    va,
                    bytes: env_bytes,
                    abi_revision,
                    env_revision,
                    view_digest,
                }
            }
            flags
                if flags
                    & !(STARTUP_DATA_FLAG_NO_ENVIRONMENT
                        | STARTUP_DATA_FLAG_ENVIRONMENT_PRESENT)
                    != 0 =>
            {
                return Err(StartupDataError::UnknownFlags)
            }
            _ => return Err(StartupDataError::InvalidEnvironment),
        };

        let mut cursor = argv_payload_offset;
        for index in 0..argv_count {
            let record = argv_records_offset + index * STARTUP_ARG_RECORD_BYTES;
            let offset = read_u32(bytes, record)? as usize;
            let length = read_u32(bytes, record + 4)? as usize;
            let end = offset
                .checked_add(length)
                .ok_or(StartupDataError::InvalidArgument)?;
            if offset != cursor || length > STARTUP_ARG_MAX_BYTES || end > payload_end {
                return Err(StartupDataError::InvalidArgument);
            }
            validate_text(exact_slice(bytes, offset, length)?)
                .map_err(|_| StartupDataError::InvalidArgument)?;
            cursor = end;
        }
        if cursor != payload_end {
            return Err(StartupDataError::InvalidArgument);
        }

        let action_display_offset = read_u32(bytes, 112)? as usize;
        let action_display_bytes = read_u32(bytes, 116)? as usize;
        let content_end = if action_display_bytes == 0 {
            if action_display_offset != 0 {
                return Err(StartupDataError::InvalidActionDisplay);
            }
            payload_end
        } else {
            let action_end = action_display_offset
                .checked_add(action_display_bytes)
                .ok_or(StartupDataError::InvalidActionDisplay)?;
            if action_display_offset != payload_end || action_end > total_bytes {
                return Err(StartupDataError::InvalidActionDisplay);
            }
            validate_text(exact_slice(
                bytes,
                action_display_offset,
                action_display_bytes,
            )?)
            .map_err(|_| StartupDataError::InvalidActionDisplay)?;
            action_end
        };

        let provisioning_kind = read_u32(bytes, 120)?;
        let provisioning_offset = read_u16(bytes, 124)? as usize;
        let provisioning_bytes = read_u16(bytes, 126)? as usize;
        match provisioning_kind {
            STARTUP_PROVISIONING_KIND_ABSENT => {
                if provisioning_offset != 0 || provisioning_bytes != 0 || content_end != total_bytes
                {
                    return Err(StartupDataError::InvalidProvisioning);
                }
            }
            STARTUP_PROVISIONING_KIND_PACKAGE | STARTUP_PROVISIONING_KIND_ASSEMBLER | STARTUP_PROVISIONING_KIND_MM
                | STARTUP_PROVISIONING_KIND_SERVICE => {
                let provisioning_end = provisioning_offset
                    .checked_add(provisioning_bytes)
                    .ok_or(StartupDataError::InvalidProvisioning)?;
                if provisioning_offset != content_end
                    || provisioning_offset < STARTUP_DATA_HEADER_BYTES
                    || provisioning_end != total_bytes
                    || provisioning_bytes == 0
                    || !provisioning_len_is_canonical(provisioning_kind, provisioning_bytes)
                {
                    return Err(StartupDataError::InvalidProvisioning);
                }
            }
            _ => return Err(StartupDataError::InvalidProvisioning),
        }

        Ok(Self {
            bytes,
            header: StartupDataHeader {
                total_bytes: total_bytes as u32,
                argv_count: argv_count as u32,
                argv_records_offset: argv_records_offset as u32,
                argv_payload_offset: argv_payload_offset as u32,
                argv_payload_bytes: argv_payload_bytes as u32,
                entry_contract,
                environment,
                action_display_offset: action_display_offset as u32,
                action_display_bytes: action_display_bytes as u32,
                provisioning_kind,
                provisioning_offset: provisioning_offset as u16,
                provisioning_bytes: provisioning_bytes as u16,
            },
        })
    }

    pub const fn header(self) -> StartupDataHeader {
        self.header
    }

    pub fn argument(self, index: usize) -> Result<&'a str, StartupDataError> {
        if index >= self.header.argv_count as usize {
            return Err(StartupDataError::InvalidArgument);
        }
        let record = self.header.argv_records_offset as usize + index * STARTUP_ARG_RECORD_BYTES;
        let offset = read_u32(self.bytes, record)? as usize;
        let length = read_u32(self.bytes, record + 4)? as usize;
        core::str::from_utf8(exact_slice(self.bytes, offset, length)?)
            .map_err(|_| StartupDataError::InvalidArgument)
    }

    pub fn action_display(self) -> Result<Option<&'a str>, StartupDataError> {
        if self.header.action_display_bytes == 0 {
            return Ok(None);
        }
        core::str::from_utf8(exact_slice(
            self.bytes,
            self.header.action_display_offset as usize,
            self.header.action_display_bytes as usize,
        )?)
        .map(Some)
        .map_err(|_| StartupDataError::InvalidActionDisplay)
    }

    /// Generic region view. Presence of bytes is not BootRoot authority.
    pub fn provisioning_region(
        self,
    ) -> Result<Option<StartupProvisioningRegion<'a>>, StartupDataError> {
        if self.header.provisioning_kind == STARTUP_PROVISIONING_KIND_ABSENT {
            return Ok(None);
        }
        Ok(Some(StartupProvisioningRegion {
            kind: self.header.provisioning_kind,
            bytes: exact_slice(
                self.bytes,
                self.header.provisioning_offset as usize,
                self.header.provisioning_bytes as usize,
            )?,
        }))
    }

    pub fn require_absent_provisioning(self) -> Result<(), StartupDataError> {
        if self.header.provisioning_kind != STARTUP_PROVISIONING_KIND_ABSENT {
            return Err(StartupDataError::InvalidProvisioning);
        }
        Ok(())
    }

    pub fn service_provisioning(self) -> Result<&'a [u8], StartupDataError> {
        let region = self.provisioning_region()?.ok_or(StartupDataError::InvalidProvisioning)?;
        if region.kind != STARTUP_PROVISIONING_KIND_SERVICE { return Err(StartupDataError::InvalidProvisioning); }
        Ok(region.bytes)
    }

    pub fn package_boot_provisioning(
        self,
    ) -> Result<PackageBootProvisioning<'a>, StartupDataError> {
        let region = self
            .provisioning_region()?
            .ok_or(StartupDataError::InvalidProvisioning)?;
        if region.kind != STARTUP_PROVISIONING_KIND_PACKAGE {
            return Err(StartupDataError::InvalidProvisioning);
        }
        let binding = CatalogBinding::from_bytes(
            region
                .bytes
                .get(..CATALOG_BINDING_BYTES)
                .ok_or(StartupDataError::InvalidProvisioning)?,
        )
        .map_err(|_| StartupDataError::InvalidProvisioning)?;
        let policy = region
            .bytes
            .get(CATALOG_BINDING_BYTES..)
            .ok_or(StartupDataError::InvalidProvisioning)?;
        let (trust_policy_epoch, trust_roster) = parse_provenance_trust_preimage(policy)?;
        Ok(PackageBootProvisioning {
            binding,
            trust_policy_epoch,
            trust_roster,
        })
    }

    pub fn assembler_boot_provisioning(
        self,
    ) -> Result<AssemblerBootProvisioning<'a>, StartupDataError> {
        let (package, source, initial_selection) =
            self.selected_boot_inputs(STARTUP_PROVISIONING_KIND_ASSEMBLER)?;
        Ok(AssemblerBootProvisioning {
            package,
            source,
            initial_selection,
        })
    }
    pub fn mm_boot_provisioning(self) -> Result<MmBootProvisioning<'a>, StartupDataError> {
        let (package, source, _) = self.selected_boot_inputs(STARTUP_PROVISIONING_KIND_MM)?;
        Ok(MmBootProvisioning { package, source })
    }
    fn selected_boot_inputs(
        self,
        kind: u32,
    ) -> Result<
        (
            PackageBootProvisioning<'a>,
            Option<BootNativeSourceSelection>,
            Option<InitialBlueprintSelectionObjectId>,
        ),
        StartupDataError,
    > {
        let region = self
            .provisioning_region()?
            .ok_or(StartupDataError::InvalidProvisioning)?;
        if region.kind != kind {
            return Err(StartupDataError::InvalidProvisioning);
        }
        let prefix_bytes = if kind == STARTUP_PROVISIONING_KIND_ASSEMBLER {
            ASSEMBLER_PROVISIONING_PREFIX_BYTES
        } else {
            MM_PROVISIONING_PREFIX_BYTES
        };
        let source_end = CATALOG_BINDING_BYTES + crate::boot_native_source::BYTES;
        let source_bytes = region
            .bytes
            .get(CATALOG_BINDING_BYTES..source_end)
            .ok_or(StartupDataError::InvalidProvisioning)?;
        let source = if source_bytes.iter().all(|b| *b == 0) {
            None
        } else {
            Some(
                BootNativeSourceSelection::parse(source_bytes)
                    .map_err(|_| StartupDataError::InvalidProvisioning)?,
            )
        };
        let initial_selection = if kind == STARTUP_PROVISIONING_KIND_ASSEMBLER {
            let id_bytes = region
                .bytes
                .get(source_end..prefix_bytes)
                .ok_or(StartupDataError::InvalidProvisioning)?;
            if id_bytes.iter().all(|b| *b == 0) {
                None
            } else {
                Some(
                    InitialBlueprintSelectionObjectId::new(
                        id_bytes
                            .try_into()
                            .map_err(|_| StartupDataError::InvalidProvisioning)?,
                    )
                    .ok_or(StartupDataError::InvalidProvisioning)?,
                )
            }
        } else {
            None
        };
        let (trust_policy_epoch, trust_roster) = parse_provenance_trust_preimage(
            region
                .bytes
                .get(prefix_bytes..)
                .ok_or(StartupDataError::InvalidProvisioning)?,
        )?;
        let package = PackageBootProvisioning {
            binding: CatalogBinding::from_bytes(
                region
                    .bytes
                    .get(..CATALOG_BINDING_BYTES)
                    .ok_or(StartupDataError::InvalidProvisioning)?,
            )
            .map_err(|_| StartupDataError::InvalidProvisioning)?,
            trust_policy_epoch,
            trust_roster,
        };
        Ok((package, source, initial_selection))
    }
}

fn provisioning_len_is_canonical(kind: u32, len: usize) -> bool {
    match kind {
        STARTUP_PROVISIONING_KIND_SERVICE => len != 0,
        STARTUP_PROVISIONING_KIND_PACKAGE
        | STARTUP_PROVISIONING_KIND_ASSEMBLER
        | STARTUP_PROVISIONING_KIND_MM => {
            let prefix = match kind {
                STARTUP_PROVISIONING_KIND_PACKAGE => CATALOG_BINDING_BYTES,
                STARTUP_PROVISIONING_KIND_ASSEMBLER => ASSEMBLER_PROVISIONING_PREFIX_BYTES,
                STARTUP_PROVISIONING_KIND_MM => MM_PROVISIONING_PREFIX_BYTES,
                _ => return false,
            };
            if len < prefix + STARTUP_PROVENANCE_TRUST_HEADER_BYTES {
                return false;
            }
            let roster = len - prefix - STARTUP_PROVENANCE_TRUST_HEADER_BYTES;
            roster % STARTUP_PROVENANCE_TRUST_KEY_BYTES == 0 && {
                let count = roster / STARTUP_PROVENANCE_TRUST_KEY_BYTES;
                count >= 1 && count <= MAX_TRUSTED_PROVENANCE_KEYS
            }
        }
        _ => false,
    }
}

fn parse_provenance_trust_preimage(bytes: &[u8]) -> Result<(u64, &[u8]), StartupDataError> {
    if bytes.len() < STARTUP_PROVENANCE_TRUST_HEADER_BYTES {
        return Err(StartupDataError::InvalidProvisioning);
    }
    let epoch = u64::from_le_bytes(
        bytes[..8]
            .try_into()
            .map_err(|_| StartupDataError::InvalidProvisioning)?,
    );
    let count = u32::from_le_bytes(
        bytes[8..12]
            .try_into()
            .map_err(|_| StartupDataError::InvalidProvisioning)?,
    ) as usize;
    let reserved = u32::from_le_bytes(
        bytes[12..16]
            .try_into()
            .map_err(|_| StartupDataError::InvalidProvisioning)?,
    );
    let roster = bytes
        .get(STARTUP_PROVENANCE_TRUST_HEADER_BYTES..)
        .ok_or(StartupDataError::InvalidProvisioning)?;
    if epoch == 0
        || reserved != 0
        || count == 0
        || count > MAX_TRUSTED_PROVENANCE_KEYS
        || roster.len() != count * STARTUP_PROVENANCE_TRUST_KEY_BYTES
    {
        return Err(StartupDataError::InvalidProvisioning);
    }
    let mut previous: Option<&[u8]> = None;
    for index in 0..count {
        let row = &roster[index * STARTUP_PROVENANCE_TRUST_KEY_BYTES
            ..(index + 1) * STARTUP_PROVENANCE_TRUST_KEY_BYTES];
        let key_id = &row[..32];
        let public_key = &row[32..];
        if all_zero(key_id) || all_zero(public_key) {
            return Err(StartupDataError::InvalidProvisioning);
        }
        if previous.is_some_and(|prior| key_id <= prior) {
            return Err(StartupDataError::InvalidProvisioning);
        }
        previous = Some(key_id);
    }
    Ok((epoch, roster))
}

fn validate_text(bytes: &[u8]) -> Result<(), ()> {
    if bytes.contains(&0) || core::str::from_utf8(bytes).is_err() {
        Err(())
    } else {
        Ok(())
    }
}

fn exact_slice(bytes: &[u8], offset: usize, len: usize) -> Result<&[u8], StartupDataError> {
    bytes
        .get(
            offset
                ..offset
                    .checked_add(len)
                    .ok_or(StartupDataError::InvalidLength)?,
        )
        .ok_or(StartupDataError::InvalidLength)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, StartupDataError> {
    Ok(u16::from_le_bytes(
        exact_slice(bytes, offset, 2)?
            .try_into()
            .map_err(|_| StartupDataError::InvalidLength)?,
    ))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, StartupDataError> {
    Ok(u32::from_le_bytes(
        exact_slice(bytes, offset, 4)?
            .try_into()
            .map_err(|_| StartupDataError::InvalidLength)?,
    ))
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, StartupDataError> {
    Ok(u64::from_le_bytes(
        exact_slice(bytes, offset, 8)?
            .try_into()
            .map_err(|_| StartupDataError::InvalidLength)?,
    ))
}

fn all_zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}

fn digest_is_zero(digest: &[u8; 32]) -> bool {
    digest.iter().fold(0u8, |acc, byte| acc | *byte) == 0
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec;

    #[test]
    fn loader_binding_argument_is_canonical_and_round_trips() {
        let binding = LoaderStartBinding {
            configuration_object_id: [0x51; 32],
            configuration_revision: 7,
            payload_bytes: 4096,
            payload_digest: [0xa9; 32],
            workspace_id: 11,
            workspace_generation: 2,
            loader_operation: 19,
            parent_limits: crate::resource_policy::ResourceLimits {
                period_ns: 1000,
                cpu_time_ns: 500,
                io_bytes: 4096,
                virtual_pages: 64,
                preserve_pages: 32,
                resident_pages: 16,
                io_queue_entries: 8,
                processes: 4,
                threads: 8,
                handle_entries: 32,
                inbound_invocations: 16,
            },
        };
        let mut bytes = [0; LOADER_BINDING_ARGUMENT_BYTES];
        let encoded = binding.encode(&mut bytes).unwrap();
        assert_eq!(LoaderStartBinding::parse(encoded), Some(binding));
        let mut uppercase = encoded.as_bytes().to_vec();
        uppercase[4] = b'F';
        assert_eq!(
            LoaderStartBinding::parse(core::str::from_utf8(&uppercase).unwrap()),
            None
        );
        assert_eq!(LoaderStartBinding::parse(&encoded[..encoded.len() - 1]), None);
        let mut old_prefix = encoded.as_bytes().to_vec();
        old_prefix[2] = b'1';
        assert_eq!(LoaderStartBinding::parse(core::str::from_utf8(&old_prefix).unwrap()), None);
        let mut zero_period = encoded.as_bytes().to_vec();
        zero_period[4 + 2 * 96..4 + 2 * 104].fill(b'0');
        assert_eq!(LoaderStartBinding::parse(core::str::from_utf8(&zero_period).unwrap()), None);
        assert_eq!(
            LoaderStartBinding {
                configuration_revision: 0,
                ..binding
            }
            .encode(&mut bytes),
            None
        );
        assert_eq!(LoaderStartBinding { workspace_id: 0, ..binding }.encode(&mut bytes), None);
        assert_eq!(LoaderStartBinding { loader_operation: 0, ..binding }.encode(&mut bytes), None);
    }

    #[test]
    fn canonical_no_environment_header_round_trips_without_allocation() {
        let id = EntryContractId::new([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16])
            .unwrap();
        let bytes = encode_no_environment_header(id);
        let parsed = StartupDataView::parse(&bytes).unwrap();
        assert_eq!(parsed.header().entry_contract, id);
        assert_eq!(parsed.header().total_bytes as usize, STARTUP_DATA_HEADER_BYTES);
        assert_eq!(parsed.header().argv_count, 0);
        assert_eq!(parsed.header().environment, StartupEnvironment::NoEnvironment);
        assert_eq!(parsed.header().provisioning_kind, STARTUP_PROVISIONING_KIND_ABSENT);
    }

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn valid_no_environment() -> std::vec::Vec<u8> {
        let mut bytes = vec![0u8; STARTUP_DATA_HEADER_BYTES];
        bytes[0..8].copy_from_slice(&STARTUP_DATA_MAGIC);
        put_u16(&mut bytes, 8, STARTUP_ABI_REVISION);
        put_u16(&mut bytes, 10, STARTUP_DATA_HEADER_BYTES as u16);
        put_u32(&mut bytes, 12, STARTUP_DATA_FLAG_NO_ENVIRONMENT);
        put_u32(&mut bytes, 16, STARTUP_DATA_HEADER_BYTES as u32);
        put_u16(&mut bytes, 24, STARTUP_ARG_RECORD_BYTES as u16);
        put_u32(&mut bytes, 28, STARTUP_DATA_HEADER_BYTES as u32);
        put_u32(&mut bytes, 32, STARTUP_DATA_HEADER_BYTES as u32);
        bytes[40..56].fill(0xA5);
        bytes
    }

    #[test]
    fn no_environment_arguments_round_trip_and_preserve_unused_output() {
        let id = EntryContractId::new([0x31; 16]).unwrap();
        let arguments = ["程序", "", "--mode"];
        let bytes = no_environment_startup_bytes(&arguments).unwrap();
        let mut output = vec![0xA5; bytes + 3];
        let written = encode_no_environment_arguments(id, &arguments, &mut output).unwrap();
        assert_eq!(written, bytes);
        assert_eq!(&output[bytes..], &[0xA5; 3]);
        let parsed = StartupDataView::parse(&output[..written]).unwrap();
        assert_eq!(parsed.header().entry_contract, id);
        assert_eq!(parsed.header().environment, StartupEnvironment::NoEnvironment);
        assert_eq!(parsed.argument(0).unwrap(), "程序");
        assert_eq!(parsed.argument(1).unwrap(), "");
        assert_eq!(parsed.argument(2).unwrap(), "--mode");
        parsed.require_absent_provisioning().unwrap();

        let mut empty = [0xA5; STARTUP_DATA_HEADER_BYTES];
        assert_eq!(encode_no_environment_arguments(id, &[], &mut empty), Ok(empty.len()));
        assert_eq!(empty, encode_no_environment_header(id));
    }

    #[test]
    fn no_environment_argument_errors_leave_output_unchanged() {
        let id = EntryContractId::new([0x42; 16]).unwrap();
        let mut short = [0xA5; STARTUP_DATA_HEADER_BYTES];
        assert_eq!(
            encode_no_environment_arguments(id, &["arg"], &mut short),
            Err(StartupDataError::InvalidLength),
        );
        assert_eq!(short, [0xA5; STARTUP_DATA_HEADER_BYTES]);

        let invalid_text = ["bad\0argument"];
        assert_eq!(
            encode_no_environment_arguments(id, &invalid_text, &mut short),
            Err(StartupDataError::InvalidArgument),
        );
        assert_eq!(short, [0xA5; STARTUP_DATA_HEADER_BYTES]);
    }

    #[test]
    fn no_environment_argument_bounds_include_exact_maximum() {
        let id = EntryContractId::new([0x53; 16]).unwrap();
        let many_empty = vec![""; STARTUP_ARG_MAX_COUNT];
        assert_eq!(
            no_environment_startup_bytes(&many_empty).unwrap(),
            STARTUP_DATA_HEADER_BYTES + STARTUP_ARG_MAX_COUNT * STARTUP_ARG_RECORD_BYTES,
        );
        let mut many_output = vec![0; no_environment_startup_bytes(&many_empty).unwrap()];
        encode_no_environment_arguments(id, &many_empty, &mut many_output).unwrap();
        let many_view = StartupDataView::parse(&many_output).unwrap();
        assert_eq!(many_view.header().argv_count, STARTUP_ARG_MAX_COUNT as u32);
        assert_eq!(many_view.argument(STARTUP_ARG_MAX_COUNT - 1), Ok(""));
        let too_many = vec![""; STARTUP_ARG_MAX_COUNT + 1];
        assert_eq!(
            no_environment_startup_bytes(&too_many),
            Err(StartupDataError::CapacityExceeded),
        );
        let largest_argument = "x".repeat(STARTUP_ARG_MAX_BYTES);
        assert_eq!(
            no_environment_startup_bytes(&[largest_argument.as_str()]),
            Ok(STARTUP_DATA_HEADER_BYTES + STARTUP_ARG_RECORD_BYTES + STARTUP_ARG_MAX_BYTES),
        );
        let oversized_argument = "x".repeat(STARTUP_ARG_MAX_BYTES + 1);
        assert_eq!(
            no_environment_startup_bytes(&[oversized_argument.as_str()]),
            Err(StartupDataError::InvalidArgument),
        );

        let arguments = vec!["x".repeat(STARTUP_ARG_MAX_BYTES); 15];
        let last_len = STARTUP_DATA_MAX_BYTES
            - STARTUP_DATA_HEADER_BYTES
            - 16 * STARTUP_ARG_RECORD_BYTES
            - 15 * STARTUP_ARG_MAX_BYTES;
        let last = "y".repeat(last_len);
        let references: std::vec::Vec<&str> = arguments
            .iter()
            .map(|argument| argument.as_str())
            .chain(std::iter::once(last.as_str()))
            .collect();
        assert_eq!(
            no_environment_startup_bytes(&references).unwrap(),
            STARTUP_DATA_MAX_BYTES,
        );
        let mut output = vec![0; STARTUP_DATA_MAX_BYTES];
        let written = encode_no_environment_arguments(id, &references, &mut output).unwrap();
        assert_eq!(written, STARTUP_DATA_MAX_BYTES);
        let parsed = StartupDataView::parse(&output).unwrap();
        let page_boundary = STARTUP_MAPPING_ALIGNMENT as usize;
        assert_eq!(&output[page_boundary - 2..page_boundary + 2], b"xxxx");
        assert_eq!(parsed.header().argv_count, 16);
        assert_eq!(parsed.argument(15).unwrap().len(), last_len);

        let overflow = vec!["x".repeat(STARTUP_ARG_MAX_BYTES); 16];
        let overflow_refs: std::vec::Vec<&str> = overflow.iter().map(|argument| argument.as_str()).collect();
        assert_eq!(
            no_environment_startup_bytes(&overflow_refs),
            Err(StartupDataError::InvalidLength),
        );
    }

    #[test]
    fn no_environment_header_round_trips() {
        let bytes = valid_no_environment();
        let view = StartupDataView::parse(&bytes).unwrap();
        assert_eq!(
            view.header().total_bytes as usize,
            STARTUP_DATA_HEADER_BYTES
        );
        assert_eq!(view.header().argv_count, 0);
        assert_eq!(view.header().entry_contract.bytes(), [0xA5; 16]);
        assert_eq!(view.header().environment, StartupEnvironment::NoEnvironment);
        assert_eq!(view.action_display().unwrap(), None);
        assert_eq!(
            view.header().provisioning_kind,
            STARTUP_PROVISIONING_KIND_ABSENT
        );
        assert_eq!(view.provisioning_region().unwrap(), None);
        view.require_absent_provisioning().unwrap();
        assert_eq!(
            StartupDataView::parse(&{
                let mut v1 = bytes.clone();
                put_u16(&mut v1, 8, 1);
                v1
            })
            .unwrap_err(),
            StartupDataError::UnsupportedRevision(1)
        );
    }

    #[test]
    fn canonical_arguments_and_action_display_are_bounded() {
        let first = b"root";
        let second = b"--headless";
        let action = b"Package Store";
        let records_end = STARTUP_DATA_HEADER_BYTES + 2 * STARTUP_ARG_RECORD_BYTES;
        let payload_end = records_end + first.len() + second.len();
        let mut bytes = vec![0u8; payload_end + action.len()];
        bytes[..STARTUP_DATA_HEADER_BYTES].copy_from_slice(&valid_no_environment());
        let total_bytes = bytes.len() as u32;
        put_u32(&mut bytes, 16, total_bytes);
        put_u32(&mut bytes, 20, 2);
        put_u32(&mut bytes, 32, records_end as u32);
        put_u32(&mut bytes, 36, (first.len() + second.len()) as u32);
        put_u32(&mut bytes, STARTUP_DATA_HEADER_BYTES, records_end as u32);
        put_u32(
            &mut bytes,
            STARTUP_DATA_HEADER_BYTES + 4,
            first.len() as u32,
        );
        put_u32(
            &mut bytes,
            STARTUP_DATA_HEADER_BYTES + STARTUP_ARG_RECORD_BYTES,
            (records_end + first.len()) as u32,
        );
        put_u32(
            &mut bytes,
            STARTUP_DATA_HEADER_BYTES + STARTUP_ARG_RECORD_BYTES + 4,
            second.len() as u32,
        );
        bytes[records_end..records_end + first.len()].copy_from_slice(first);
        bytes[records_end + first.len()..payload_end].copy_from_slice(second);
        put_u32(&mut bytes, 112, payload_end as u32);
        put_u32(&mut bytes, 116, action.len() as u32);
        bytes[payload_end..].copy_from_slice(action);

        let view = StartupDataView::parse(&bytes).unwrap();
        assert_eq!(view.argument(0).unwrap(), "root");
        assert_eq!(view.argument(1).unwrap(), "--headless");
        assert_eq!(view.action_display().unwrap(), Some("Package Store"));
    }

    #[test]
    fn reserved_ambiguous_and_environment_fields_fail_closed() {
        let mut reserved = valid_no_environment();
        reserved[26] = 1;
        assert_eq!(
            StartupDataView::parse(&reserved).unwrap_err(),
            StartupDataError::NonZeroReserved
        );

        let mut kind_without_region = valid_no_environment();
        kind_without_region[120] = 1;
        assert_eq!(
            StartupDataView::parse(&kind_without_region).unwrap_err(),
            StartupDataError::InvalidProvisioning
        );

        let mut both_flags = valid_no_environment();
        put_u32(
            &mut both_flags,
            12,
            STARTUP_DATA_FLAG_NO_ENVIRONMENT | STARTUP_DATA_FLAG_ENVIRONMENT_PRESENT,
        );
        assert_eq!(
            StartupDataView::parse(&both_flags).unwrap_err(),
            StartupDataError::InvalidEnvironment
        );

        let mut hidden_env = valid_no_environment();
        put_u32(&mut hidden_env, 64, 4096);
        assert_eq!(
            StartupDataView::parse(&hidden_env).unwrap_err(),
            StartupDataError::InvalidEnvironment
        );
    }

    fn binding() -> CatalogBinding {
        CatalogBinding::new([1; 32], [2; 32], 146, [3; 32]).unwrap()
    }

    fn provenance_preimage() -> std::vec::Vec<u8> {
        let mut bytes =
            vec![0u8; STARTUP_PROVENANCE_TRUST_HEADER_BYTES + STARTUP_PROVENANCE_TRUST_KEY_BYTES];
        bytes[..8].copy_from_slice(&7u64.to_le_bytes());
        bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
        bytes[16..48].fill(0x11);
        bytes[48..80].fill(0x22);
        bytes
    }

    fn with_provisioning(kind: u32, payload: &[u8]) -> std::vec::Vec<u8> {
        let mut bytes = valid_no_environment();
        let total = STARTUP_DATA_HEADER_BYTES + payload.len();
        bytes.resize(total, 0);
        put_u32(&mut bytes, 16, total as u32);
        put_u32(&mut bytes, 120, kind);
        put_u16(&mut bytes, 124, STARTUP_DATA_HEADER_BYTES as u16);
        put_u16(&mut bytes, 126, payload.len() as u16);
        bytes[STARTUP_DATA_HEADER_BYTES..].copy_from_slice(payload);
        bytes
    }

    #[test]
    fn package_and_assembler_provisioning_round_trip_and_reject_cross_kind() {
        let binding = binding();
        let mut package_payload = binding.to_bytes().to_vec();
        package_payload.extend_from_slice(&provenance_preimage());
        let package = with_provisioning(STARTUP_PROVISIONING_KIND_PACKAGE, &package_payload);
        let view = StartupDataView::parse(&package).unwrap();
        let provisioned = view.package_boot_provisioning().unwrap();
        assert_eq!(provisioned.binding(), binding);
        assert_eq!(provisioned.trust_policy_epoch(), 7);
        assert_eq!(provisioned.key_count(), 1);
        assert_eq!(
            view.assembler_boot_provisioning().unwrap_err(),
            StartupDataError::InvalidProvisioning
        );
        assert_eq!(
            view.require_absent_provisioning().unwrap_err(),
            StartupDataError::InvalidProvisioning
        );

        let mut assembler_payload = binding.to_bytes().to_vec();
        assembler_payload.resize(ASSEMBLER_PROVISIONING_PREFIX_BYTES, 0);
        assert_eq!(
            StartupDataView::parse(&with_provisioning(
                STARTUP_PROVISIONING_KIND_ASSEMBLER,
                &assembler_payload,
            ))
            .unwrap_err(),
            StartupDataError::InvalidProvisioning,
        );
        assembler_payload.extend_from_slice(&provenance_preimage());
        let assembler = with_provisioning(STARTUP_PROVISIONING_KIND_ASSEMBLER, &assembler_payload);
        let mut old_assembler_prefix = binding.to_bytes().to_vec();
        old_assembler_prefix.resize(MM_PROVISIONING_PREFIX_BYTES, 0);
        old_assembler_prefix.extend_from_slice(&provenance_preimage());
        assert_eq!(
            StartupDataView::parse(&with_provisioning(
                STARTUP_PROVISIONING_KIND_ASSEMBLER,
                &old_assembler_prefix,
            ))
            .unwrap_err(),
            StartupDataError::InvalidProvisioning
        );
        let mut old_absent = binding.to_bytes().to_vec();
        old_absent.resize(CATALOG_BINDING_BYTES + 272, 0);
        old_absent.extend_from_slice(&provenance_preimage());
        assert_eq!(
            StartupDataView::parse(&with_provisioning(
                STARTUP_PROVISIONING_KIND_ASSEMBLER,
                &old_absent,
            ))
            .unwrap_err(),
            StartupDataError::InvalidProvisioning
        );
        let mut residual_owner = assembler_payload.clone();
        residual_owner[CATALOG_BINDING_BYTES + 280] = 1;
        assert_eq!(
            StartupDataView::parse(&with_provisioning(
                STARTUP_PROVISIONING_KIND_ASSEMBLER,
                &residual_owner,
            ))
            .unwrap()
            .assembler_boot_provisioning()
            .unwrap_err(),
            StartupDataError::InvalidProvisioning
        );
        assert_eq!(
            StartupDataView::parse(&with_provisioning(
                STARTUP_PROVISIONING_KIND_ASSEMBLER,
                &binding.to_bytes()
            ))
            .unwrap_err(),
            StartupDataError::InvalidProvisioning
        );
        let view = StartupDataView::parse(&assembler).unwrap();
        assert_eq!(
            view.assembler_boot_provisioning().unwrap().binding(),
            binding
        );
        let inputs = view.assembler_boot_provisioning().unwrap().package_inputs();
        assert_eq!(inputs.trust_policy_epoch(), 7);
        assert_eq!(inputs.trust_roster(), &provenance_preimage()[16..]);
        let selection_id = InitialBlueprintSelectionObjectId::new([0x4c; 32]).unwrap();
        let source_end = CATALOG_BINDING_BYTES + crate::boot_native_source::BYTES;
        let mut selected_payload = binding.to_bytes().to_vec();
        selected_payload.resize(source_end, 0);
        selected_payload.extend_from_slice(&selection_id.bytes());
        selected_payload.extend_from_slice(&provenance_preimage());
        let selected_bytes =
            with_provisioning(STARTUP_PROVISIONING_KIND_ASSEMBLER, &selected_payload);
        let selected = StartupDataView::parse(&selected_bytes)
            .unwrap()
            .assembler_boot_provisioning()
            .unwrap();
        assert_eq!(selected.source_selection(), None);
        assert_eq!(selected.initial_selection_object_id(), Some(selection_id));
        let mm = with_provisioning(STARTUP_PROVISIONING_KIND_MM, &old_assembler_prefix);
        let mm = StartupDataView::parse(&mm).unwrap();
        assert_eq!(mm.mm_boot_provisioning().unwrap().binding(), binding);
        assert_eq!(
            mm.assembler_boot_provisioning().unwrap_err(),
            StartupDataError::InvalidProvisioning
        );
        assert_eq!(
            view.package_boot_provisioning().unwrap_err(),
            StartupDataError::InvalidProvisioning
        );
        assert_eq!(
            StartupDataView::parse(&with_provisioning(3, &binding.to_bytes())).unwrap_err(),
            StartupDataError::InvalidProvisioning
        );
    }

    #[test]
    fn truncated_policy_zero_epoch_and_gap_fail_closed() {
        let binding = binding();
        let mut short = binding.to_bytes().to_vec();
        short.extend_from_slice(&provenance_preimage()[..15]);
        assert_eq!(
            StartupDataView::parse(&with_provisioning(
                STARTUP_PROVISIONING_KIND_PACKAGE,
                &short
            ))
            .unwrap_err(),
            StartupDataError::InvalidProvisioning
        );

        let mut zero_epoch = binding.to_bytes().to_vec();
        let mut policy = provenance_preimage();
        policy[..8].fill(0);
        zero_epoch.extend_from_slice(&policy);
        let bytes = with_provisioning(STARTUP_PROVISIONING_KIND_PACKAGE, &zero_epoch);
        let view = StartupDataView::parse(&bytes).unwrap();
        assert_eq!(
            view.package_boot_provisioning().unwrap_err(),
            StartupDataError::InvalidProvisioning
        );

        let mut gap = with_provisioning(STARTUP_PROVISIONING_KIND_ASSEMBLER, &binding.to_bytes());
        put_u16(&mut gap, 124, (STARTUP_DATA_HEADER_BYTES + 1) as u16);
        put_u32(
            &mut gap,
            16,
            (STARTUP_DATA_HEADER_BYTES + 1 + CATALOG_BINDING_BYTES) as u32,
        );
        gap.push(0);
        assert_eq!(
            StartupDataView::parse(&gap).unwrap_err(),
            StartupDataError::InvalidProvisioning
        );
    }
}
