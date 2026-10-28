//! Authority-free framing for the one-shot SYSTEM MM boot registry import.
//!
//! The stream is immutable data read through an exact `BootMemoryHandoff`; it is not a receipt,
//! capability or backing authority. Every field is an explicit little-endian `u64` word. Rust
//! layout, padding and enum discriminants never cross the boundary.

use crate::{
    boot_bundle::MAX_BOOT_ROOTS,
    boot_root::{MAX_INITIAL_HANDLE_ENTRIES, MAX_ROOT_IMAGE_MAPPINGS},
    memory_security::MemorySecurityClass,
};
#[cfg(feature = "c4-memory-import")]
use crate::{boot_policy::MachineMemoryReserves, resource_policy::MemoryPageLimits};

#[cfg(not(feature = "c4-memory-import"))]
pub const BOOT_MEMORY_IMPORT_STREAM_MAGIC: u64 = u64::from_le_bytes(*b"SOSMMI5\0");
#[cfg(feature = "c4-memory-import")]
pub const BOOT_MEMORY_IMPORT_STREAM_MAGIC: u64 = u64::from_le_bytes(*b"SOSMMI6\0");
pub const C3_BOOT_MEMORY_IMPORT_STREAM_REVISION: u32 = 5;
pub const C4_BOOT_MEMORY_IMPORT_STREAM_REVISION: u32 = 6;
pub const BOOT_MEMORY_IMPORT_STREAM_REVISION: u32 = if cfg!(feature = "c4-memory-import") {
    C4_BOOT_MEMORY_IMPORT_STREAM_REVISION
} else {
    C3_BOOT_MEMORY_IMPORT_STREAM_REVISION
};
pub const BOOT_MEMORY_IMPORT_STREAM_FLAGS: u32 = 0;
#[cfg(not(feature = "c4-memory-import"))]
pub const BOOT_MEMORY_IMPORT_TRANSFER_DOMAIN: &[u8] =
    b"ScriptOS Boot Memory Import Substrate Stream v5\0";
#[cfg(feature = "c4-memory-import")]
pub const BOOT_MEMORY_IMPORT_TRANSFER_DOMAIN: &[u8] =
    b"ScriptOS Boot Memory Import Substrate Stream v6\0";

#[cfg(not(feature = "c4-memory-import"))]
pub const BOOT_MEMORY_IMPORT_HEADER_WORDS: usize = 24;
#[cfg(feature = "c4-memory-import")]
pub const BOOT_MEMORY_IMPORT_HEADER_WORDS: usize = 38;
pub const BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS: usize = 3;
#[cfg(not(feature = "c4-memory-import"))]
pub const BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS: usize = 16;
#[cfg(feature = "c4-memory-import")]
pub const BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS: usize = 19;
pub const BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS: usize = 52;
pub const BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS: usize = 24;
pub const BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS: usize = 16;
#[cfg(feature = "c4-memory-import")]
pub const BOOT_MEMORY_IMPORT_POLICY_WORDS: usize = 14;

const ROOT_RECORD_TAG: u64 = 1;
const OBJECT_RECORD_TAG: u64 = 2;
const PAGE_RECORD_TAG: u64 = 3;
const BULK_WINDOW_RECORD_TAG: u64 = 4;
const TRANSFER_DIGEST_START: usize = 18;
const TRANSFER_DIGEST_END: usize = 22;

const PAGE_BYTES: u64 = 4096;
const SUBJECT_BOOT_ROOT: u64 = 2;
const POPULATION_FULLY_MAPPED: u64 = 0;
const POPULATION_DOWNWARD_STACK: u64 = 1;
const MEMORY_SOURCE_ZERO: u64 = 0;
const MEMORY_SOURCE_ROOT_IMAGE: u64 = 1;
const RESIDENT_SOURCE_OWNED_INITIALIZED: u64 = 1;
const RESIDENT_SOURCE_VERIFIED_IMMUTABLE: u64 = 2;
const CONTENT_POLICY_ZERO_PRIVATE: u64 = 0;
const CONTENT_POLICY_COPY_PRIVATE: u64 = 1;
const CONTENT_POLICY_COPY_SEALED: u64 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootMemoryImportStreamError {
    WrongRevision,
    CapacityExceeded,
    Truncated,
    InvalidHeader,
    InvalidRecord,
    InvalidOrder,
    InvalidIdentity,
    InvalidDigest,
    NonZeroReserved,
    NonZeroPadding,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootMemoryImportStreamHeader {
    pub logical_word_count: u64,
    pub root_count: u32,
    pub object_count: u32,
    pub resident_page_count: u32,
    pub bulk_buffer_window_count: u32,
    pub generation: u64,
    pub source_lease_epoch: u64,
    pub bundle_digest: [u8; 32],
    pub next_object_slot: u32,
    pub object_generation_high_water: u32,
    pub next_mapping_id: u64,
    pub next_security_scope_id: u64,
    pub registry_digest: [u8; 32],
    pub transfer_digest: [u8; 32],
    #[cfg(feature = "c4-memory-import")]
    pub memory_policy: BootMemoryImportPolicy,
}

/// Authority-free snapshot from the exact sealed BootMemoryHandoff. The digest binds the
/// producer's verified machine policy; it is not an independently presentable approval receipt.
#[cfg(feature = "c4-memory-import")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootMemoryImportPolicy {
    pub machine_policy_epoch: u64,
    pub system_workspace_id: u64,
    pub workspace_generation: u32,
    pub boot_service_set_policy_digest: [u8; 32],
    pub workspace_limits: MemoryPageLimits,
    pub reserves: MachineMemoryReserves,
}

#[cfg(feature = "c4-memory-import")]
impl BootMemoryImportPolicy {
    pub const fn is_well_formed(self) -> bool {
        let mut digest_nonzero = false;
        let mut index = 0;
        while index < self.boot_service_set_policy_digest.len() {
            digest_nonzero |= self.boot_service_set_policy_digest[index] != 0;
            index += 1;
        }
        self.machine_policy_epoch != 0
            && self.system_workspace_id != 0
            && self.workspace_generation != 0
            && digest_nonzero
            && self.workspace_limits.is_well_formed()
            && self.reserves.total_pages().is_some()
    }

    pub fn encode(self, output: &mut [u64]) -> Result<(), BootMemoryImportStreamError> {
        if output.len() != BOOT_MEMORY_IMPORT_POLICY_WORDS || !self.is_well_formed() {
            return Err(BootMemoryImportStreamError::InvalidRecord);
        }
        output[0] = self.machine_policy_epoch;
        output[1] = self.system_workspace_id;
        output[2] = u64::from(self.workspace_generation);
        for (i, chunk) in self
            .boot_service_set_policy_digest
            .chunks_exact(8)
            .enumerate()
        {
            output[3 + i] = u64::from_le_bytes(chunk.try_into().unwrap());
        }
        output[7] = self.workspace_limits.virtual_pages;
        output[8] = self.workspace_limits.preserve_pages;
        output[9] = self.workspace_limits.resident_pages;
        output[10] = self.reserves.machine_pages;
        output[11] = self.reserves.workspace_pages;
        output[12] = self.reserves.pager_pages;
        output[13] = self.reserves.reclaim_pages;
        Ok(())
    }

    pub fn decode(words: &[u64]) -> Result<Self, BootMemoryImportStreamError> {
        if words.len() != BOOT_MEMORY_IMPORT_POLICY_WORDS || words[2] >> 32 != 0 {
            return Err(BootMemoryImportStreamError::InvalidRecord);
        }
        let mut digest = [0u8; 32];
        for i in 0..4 {
            digest[i * 8..(i + 1) * 8].copy_from_slice(&words[3 + i].to_le_bytes());
        }
        let policy = Self {
            machine_policy_epoch: words[0],
            system_workspace_id: words[1],
            workspace_generation: words[2] as u32,
            boot_service_set_policy_digest: digest,
            workspace_limits: MemoryPageLimits {
                virtual_pages: words[7],
                preserve_pages: words[8],
                resident_pages: words[9],
            },
            reserves: MachineMemoryReserves {
                machine_pages: words[10],
                workspace_pages: words[11],
                pager_pages: words[12],
                reclaim_pages: words[13],
            },
        };
        policy
            .is_well_formed()
            .then_some(policy)
            .ok_or(BootMemoryImportStreamError::InvalidRecord)
    }
}

/// Storage-level `(slot, generation)` identity copied out of the import window. It is immutable
/// registry data, not a capability and not a constructor for a kernel object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootMemoryImportIdentity {
    pub slot: u32,
    pub generation: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootMemoryImportRootRecord {
    pub root_index: u32,
    pub role: u64,
    pub address_space: BootMemoryImportIdentity,
    pub layout_generation: u32,
    pub layout_window_start: u64,
    pub layout_window_end: u64,
    pub placement_digest: [u8; 32],
    pub security_scope: u64,
    pub first_object_slot: u32,
    pub object_count: u32,
    pub object_set_digest: [u8; 32],
    #[cfg(feature = "c4-memory-import")]
    pub memory_limits: MemoryPageLimits,
}

/// One compact owned MemoryObject + MappingRecord projection. Duplicate fields in the wire are
/// equality-checked by the parser and stored only once here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootMemoryImportObjectRecord {
    pub generation: u64,
    pub root_index: u32,
    pub mapping_index: u32,
    pub object: BootMemoryImportIdentity,
    pub mapping_id: u64,
    pub mapping_generation: u32,
    pub security_scope: u64,
    pub security_class: MemorySecurityClass,
    pub workspace: u64,
    pub package_instance: u64,
    pub kind: u8,
    pub share: u8,
    pub permissions: u8,
    pub page_count: u64,
    pub base: u64,
    pub size: u64,
    pub alignment: u64,
    pub guard_low_size: u64,
    pub guard_high_size: u64,
    pub source_kind: u8,
    pub source_digest: [u8; 32],
    pub source_offset: u64,
    pub source_bytes: u64,
    pub object_page_base: u64,
    pub content_sealed: bool,
    pub population: u8,
    pub committed_size: u64,
    pub address_space: BootMemoryImportIdentity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootMemoryImportPageRecord {
    pub root_index: u32,
    pub mapping_index: u32,
    pub page_index: u32,
    pub gva: u64,
    pub generation: u64,
    pub source_lease_epoch: u64,
    pub resident: BootMemoryImportIdentity,
    pub backing_operation: u64,
    pub content_operation: u64,
    pub content_digest: [u8; 32],
    pub resident_source: u8,
    pub seal_epoch: u64,
    pub content_policy: u8,
    pub source_digest: [u8; 32],
    pub source_offset: u64,
    pub source_bytes: u32,
}

/// Generation-bound projection of one verified machine bulk profile into SYSTEM MM's sealed
/// import registry. It is not a capability: owner/provider identities remain exact selectors
/// that MemoryControl revalidates against the active generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootMemoryImportBulkWindowRecord {
    pub owner_root_index: u32,
    pub provider_root_index: u32,
    pub profile_key: u64,
    pub owner_mapping_index: u32,
    pub endpoint_client_slot: u32,
    pub page_count: u32,
    pub mode: u8,
    pub buffer_operation_budget: u64,
    pub buffer_deadline_window_ticks: u64,
    pub owner_mapping_id: u64,
    pub owner_object: BootMemoryImportIdentity,
    pub provider_address_space: BootMemoryImportIdentity,
    pub provider_layout_generation: u32,
    pub provider_layout_window_start: u64,
    pub provider_layout_window_end: u64,
    pub policy_set_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug)]
pub struct BootMemoryImportStreamView<'a> {
    words: &'a [u64],
    header: BootMemoryImportStreamHeader,
}

impl PartialEq for BootMemoryImportStreamView<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.words == other.words && self.header == other.header
    }
}

impl Eq for BootMemoryImportStreamView<'_> {}

impl<'a> BootMemoryImportStreamView<'a> {
    pub fn parse(words: &'a [u64]) -> Result<Self, BootMemoryImportStreamError> {
        if words.len() < BOOT_MEMORY_IMPORT_HEADER_WORDS {
            return Err(BootMemoryImportStreamError::Truncated);
        }
        if words[0] != BOOT_MEMORY_IMPORT_STREAM_MAGIC {
            return Err(BootMemoryImportStreamError::InvalidHeader);
        }
        if low_u32(words[1]) != BOOT_MEMORY_IMPORT_STREAM_REVISION {
            return Err(BootMemoryImportStreamError::WrongRevision);
        }
        if high_u32(words[1]) != BOOT_MEMORY_IMPORT_STREAM_FLAGS {
            return Err(BootMemoryImportStreamError::InvalidHeader);
        }

        let logical_word_count = words[2];
        if logical_word_count == 0 || usize::try_from(logical_word_count).ok() != Some(words.len())
        {
            return Err(BootMemoryImportStreamError::InvalidHeader);
        }
        let root_count = low_u32(words[3]);
        let object_count = high_u32(words[3]);
        let resident_page_count = low_u32(words[4]);
        let bulk_buffer_window_count = high_u32(words[4]);
        if root_count == 0
            || root_count as usize > MAX_BOOT_ROOTS
            || object_count == 0
            || object_count as usize
                > (root_count as usize)
                    .checked_mul(MAX_ROOT_IMAGE_MAPPINGS)
                    .ok_or(BootMemoryImportStreamError::CapacityExceeded)?
            || resident_page_count == 0
            || bulk_buffer_window_count > object_count
            || words[5] == 0
            || words[6] == 0
            || words[22] != 0
            || words[23] != 0
        {
            return Err(BootMemoryImportStreamError::InvalidHeader);
        }

        let expected_words = expected_stream_words(
            root_count as usize,
            object_count as usize,
            resident_page_count as usize,
            bulk_buffer_window_count as usize,
        )
        .ok_or(BootMemoryImportStreamError::CapacityExceeded)?;
        if expected_words != words.len() {
            return Err(BootMemoryImportStreamError::InvalidHeader);
        }

        let bundle_digest = digest_at(words, 7)?;
        let registry_digest = digest_at(words, 14)?;
        let transfer_digest = digest_at(words, TRANSFER_DIGEST_START)?;
        if [bundle_digest, registry_digest, transfer_digest].contains(&[0; 32]) {
            return Err(BootMemoryImportStreamError::InvalidDigest);
        }

        validate_header_identities(words)?;
        if compute_transfer_digest(words) != transfer_digest {
            return Err(BootMemoryImportStreamError::InvalidDigest);
        }

        #[cfg(feature = "c4-memory-import")]
        let memory_policy = BootMemoryImportPolicy::decode(&words[24..38])?;
        let header = BootMemoryImportStreamHeader {
            logical_word_count,
            root_count,
            object_count,
            resident_page_count,
            bulk_buffer_window_count,
            generation: words[5],
            source_lease_epoch: words[6],
            bundle_digest,
            next_object_slot: low_u32(words[11]),
            object_generation_high_water: high_u32(words[11]),
            next_mapping_id: words[12],
            next_security_scope_id: words[13],
            registry_digest,
            transfer_digest,
            #[cfg(feature = "c4-memory-import")]
            memory_policy,
        };
        let view = Self { words, header };
        view.validate_records()?;
        Ok(view)
    }

    pub const fn header(self) -> BootMemoryImportStreamHeader {
        self.header
    }

    pub const fn words(self) -> &'a [u64] {
        self.words
    }

    pub fn root_payload(self, index: usize) -> Option<&'a [u64]> {
        if index >= self.header.root_count as usize {
            return None;
        }
        let start = BOOT_MEMORY_IMPORT_HEADER_WORDS
            + index
                * (BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS);
        payload_at(
            self.words,
            start,
            ROOT_RECORD_TAG,
            index,
            BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS,
        )
        .ok()
    }

    pub fn root_record(self, index: usize) -> Option<BootMemoryImportRootRecord> {
        decode_root_record(self.root_payload(index)?).ok()
    }

    pub fn object_payload(self, index: usize) -> Option<&'a [u64]> {
        if index >= self.header.object_count as usize {
            return None;
        }
        let start = self.objects_start()
            + index
                * (BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                    + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS);
        payload_at(
            self.words,
            start,
            OBJECT_RECORD_TAG,
            index,
            BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS,
        )
        .ok()
    }

    pub fn object_record(self, index: usize) -> Option<BootMemoryImportObjectRecord> {
        decode_object_record(self.object_payload(index)?).ok()
    }

    pub fn page_payload(self, index: usize) -> Option<&'a [u64]> {
        if index >= self.header.resident_page_count as usize {
            return None;
        }
        let start = self.pages_start()
            + index
                * (BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS);
        payload_at(
            self.words,
            start,
            PAGE_RECORD_TAG,
            index,
            BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS,
        )
        .ok()
    }

    pub fn page_record(self, index: usize) -> Option<BootMemoryImportPageRecord> {
        decode_page_record(self.page_payload(index)?).ok()
    }

    pub fn bulk_window_payload(self, index: usize) -> Option<&'a [u64]> {
        if index >= self.header.bulk_buffer_window_count as usize {
            return None;
        }
        let start = self.bulk_windows_start()
            + index
                * (BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                    + BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS);
        payload_at(
            self.words,
            start,
            BULK_WINDOW_RECORD_TAG,
            index,
            BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS,
        )
        .ok()
    }

    pub fn bulk_window_record(self, index: usize) -> Option<BootMemoryImportBulkWindowRecord> {
        decode_bulk_window_record(self.bulk_window_payload(index)?).ok()
    }

    fn objects_start(self) -> usize {
        BOOT_MEMORY_IMPORT_HEADER_WORDS
            + self.header.root_count as usize
                * (BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS)
    }

    fn pages_start(self) -> usize {
        self.objects_start()
            + self.header.object_count as usize
                * (BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS)
    }

    fn bulk_windows_start(self) -> usize {
        self.pages_start()
            + self.header.resident_page_count as usize
                * (BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS)
    }

    fn validate_records(self) -> Result<(), BootMemoryImportStreamError> {
        validate_root_records(self)?;
        validate_object_records(self)?;
        validate_page_records(self)?;
        validate_bulk_window_records(self)
    }
}

pub fn expected_stream_words(
    root_count: usize,
    object_count: usize,
    resident_page_count: usize,
    bulk_buffer_window_count: usize,
) -> Option<usize> {
    let roots = root_count.checked_mul(
        BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS,
    )?;
    let objects = object_count.checked_mul(
        BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS,
    )?;
    let pages = resident_page_count.checked_mul(
        BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS,
    )?;
    let bulk_windows = bulk_buffer_window_count.checked_mul(
        BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS,
    )?;
    BOOT_MEMORY_IMPORT_HEADER_WORDS
        .checked_add(roots)?
        .checked_add(objects)?
        .checked_add(pages)?
        .checked_add(bulk_windows)
}

pub fn compute_transfer_digest(words: &[u64]) -> [u8; 32] {
    let mut hasher = BootMemoryImportTransferHasher::new();
    for (index, word) in words.iter().copied().enumerate() {
        hasher.update_word(index, word);
    }
    hasher.finalize()
}

pub struct BootMemoryImportTransferHasher {
    hasher: blake3::Hasher,
}

impl BootMemoryImportTransferHasher {
    pub fn new() -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(BOOT_MEMORY_IMPORT_TRANSFER_DOMAIN);
        Self { hasher }
    }

    pub fn update_word(&mut self, index: usize, word: u64) {
        if !(TRANSFER_DIGEST_START..TRANSFER_DIGEST_END).contains(&index) {
            self.hasher.update(&word.to_le_bytes());
        }
    }

    pub fn update_words(&mut self, first_index: usize, words: &[u64]) {
        let mut bytes = [0u8; 256];
        let mut used = 0;
        for (offset, word) in words.iter().copied().enumerate() {
            let index = first_index + offset;
            if (TRANSFER_DIGEST_START..TRANSFER_DIGEST_END).contains(&index) {
                continue;
            }
            if used + core::mem::size_of::<u64>() > bytes.len() {
                self.hasher.update(&bytes[..used]);
                used = 0;
            }
            bytes[used..used + core::mem::size_of::<u64>()]
                .copy_from_slice(&word.to_le_bytes());
            used += core::mem::size_of::<u64>();
        }
        if used != 0 {
            self.hasher.update(&bytes[..used]);
        }
    }

    pub fn finalize(self) -> [u8; 32] {
        *self.hasher.finalize().as_bytes()
    }
}

impl Default for BootMemoryImportTransferHasher {
    fn default() -> Self {
        Self::new()
    }
}

fn decode_root_record(
    record: &[u64],
) -> Result<BootMemoryImportRootRecord, BootMemoryImportStreamError> {
    Ok(BootMemoryImportRootRecord {
        root_index: low_u32(record[0]),
        role: record[1],
        address_space: unpack_identity(record[2]),
        layout_generation: u32::try_from(record[3])
            .map_err(|_| BootMemoryImportStreamError::InvalidRecord)?,
        layout_window_start: record[4],
        layout_window_end: record[5],
        placement_digest: digest_at(record, 6)?,
        security_scope: record[10],
        first_object_slot: low_u32(record[11]),
        object_count: high_u32(record[11]),
        object_set_digest: digest_at(record, 12)?,
        #[cfg(feature = "c4-memory-import")]
        memory_limits: MemoryPageLimits {
            virtual_pages: record[16],
            preserve_pages: record[17],
            resident_pages: record[18],
        },
    })
}

fn decode_object_record(
    record: &[u64],
) -> Result<BootMemoryImportObjectRecord, BootMemoryImportStreamError> {
    let flags = record[12];
    let mapping_flags = record[38];
    let source_kind =
        u8::try_from(record[19]).map_err(|_| BootMemoryImportStreamError::InvalidRecord)?;
    let (source_digest, source_offset, source_bytes) = if source_kind == MEMORY_SOURCE_ZERO as u8 {
        ([0; 32], 0, 0)
    } else {
        (digest_at(record, 20)?, record[24], record[25])
    };
    Ok(BootMemoryImportObjectRecord {
        generation: record[0],
        root_index: low_u32(record[1]),
        mapping_index: high_u32(record[1]),
        object: unpack_identity(record[2]),
        mapping_id: record[3],
        mapping_generation: u32::try_from(record[4])
            .map_err(|_| BootMemoryImportStreamError::InvalidRecord)?,
        security_scope: record[5],
        workspace: record[6],
        package_instance: record[11],
        kind: (flags & 0xff) as u8,
        share: ((flags >> 8) & 0xff) as u8,
        permissions: ((flags >> 16) & 0x7) as u8,
        page_count: record[13],
        base: record[14],
        size: record[15],
        alignment: record[16],
        guard_low_size: record[17],
        guard_high_size: record[18],
        source_kind,
        security_class: MemorySecurityClass::from_raw(record[46])
            .ok_or(BootMemoryImportStreamError::InvalidRecord)?,
        source_digest,
        source_offset,
        source_bytes,
        object_page_base: record[29],
        content_sealed: mapping_flags & (1 << 3) != 0,
        population: ((mapping_flags >> 8) & 0xff) as u8,
        committed_size: record[41],
        address_space: unpack_identity(record[45]),
    })
}

fn decode_page_record(
    record: &[u64],
) -> Result<BootMemoryImportPageRecord, BootMemoryImportStreamError> {
    let content_policy =
        u8::try_from(record[16]).map_err(|_| BootMemoryImportStreamError::InvalidRecord)?;
    let (source_digest, source_offset, source_bytes) =
        if content_policy == CONTENT_POLICY_ZERO_PRIVATE as u8 {
            ([0; 32], 0, 0)
        } else {
            (digest_at(record, 17)?, record[21], low_u32(record[22]))
        };
    Ok(BootMemoryImportPageRecord {
        root_index: low_u32(record[0]),
        mapping_index: high_u32(record[0]),
        page_index: u32::try_from(record[1])
            .map_err(|_| BootMemoryImportStreamError::InvalidRecord)?,
        gva: record[2],
        generation: record[3],
        source_lease_epoch: record[4],
        resident: unpack_identity(record[7]),
        backing_operation: record[8],
        content_operation: record[9],
        content_digest: digest_at(record, 10)?,
        resident_source: u8::try_from(record[14])
            .map_err(|_| BootMemoryImportStreamError::InvalidRecord)?,
        seal_epoch: record[15],
        content_policy,
        source_digest,
        source_offset,
        source_bytes,
    })
}

fn decode_bulk_window_record(
    record: &[u64],
) -> Result<BootMemoryImportBulkWindowRecord, BootMemoryImportStreamError> {
    Ok(BootMemoryImportBulkWindowRecord {
        owner_root_index: low_u32(record[0]),
        provider_root_index: high_u32(record[0]),
        profile_key: record[1],
        owner_mapping_index: low_u32(record[2]),
        endpoint_client_slot: high_u32(record[2]),
        page_count: low_u32(record[3]),
        mode: ((record[3] >> 32) & 0xff) as u8,
        buffer_operation_budget: record[4],
        buffer_deadline_window_ticks: record[5],
        owner_mapping_id: record[6],
        owner_object: unpack_identity(record[7]),
        provider_address_space: unpack_identity(record[8]),
        provider_layout_generation: u32::try_from(record[9])
            .map_err(|_| BootMemoryImportStreamError::InvalidRecord)?,
        provider_layout_window_start: record[10],
        provider_layout_window_end: record[11],
        policy_set_digest: digest_at(record, 12)?,
    })
}

fn validate_header_identities(words: &[u64]) -> Result<(), BootMemoryImportStreamError> {
    let generation = words[5];
    let source_lease_epoch = words[6];
    let object_count = high_u32(words[3]);
    let root_count = low_u32(words[3]);
    let next_object_slot = low_u32(words[11]);
    let object_generation_high_water = high_u32(words[11]);
    if next_object_slot < object_count
        || object_generation_high_water == 0
        || words[12] == 0
        || words[13] == 0
    {
        return Err(BootMemoryImportStreamError::InvalidIdentity);
    }

    if root_count == 0 || generation == 0 || source_lease_epoch == 0 {
        return Err(BootMemoryImportStreamError::InvalidIdentity);
    }
    Ok(())
}

fn validate_root_records(
    view: BootMemoryImportStreamView<'_>,
) -> Result<(), BootMemoryImportStreamError> {
    let mut next_object_slot = 0u32;
    for index in 0..view.header.root_count as usize {
        let record = view
            .root_payload(index)
            .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
        if low_u32(record[0]) != index as u32 || high_u32(record[0]) != 0 || record[1] == 0 {
            return Err(BootMemoryImportStreamError::InvalidOrder);
        }
        if !packed_identity_valid(record[2])
            || record[3] == 0
            || u32::try_from(record[3]).is_err()
            || !valid_sv39_page_window(record[4], record[5])
            || digest_at(record, 6)? == [0; 32]
            || record[10] == 0
            || digest_at(record, 12)? == [0; 32]
        {
            return Err(BootMemoryImportStreamError::InvalidRecord);
        }
        #[cfg(feature = "c4-memory-import")]
        if !root_memory_limits(record).fits_within(view.header.memory_policy.workspace_limits)
            || record[16] > (record[5] - record[4]) / PAGE_BYTES
        {
            return Err(BootMemoryImportStreamError::InvalidRecord);
        }
        for previous_index in 0..index {
            if view.root_payload(previous_index).is_some_and(|previous| {
                previous[1] == record[1] || previous[2] == record[2] || previous[10] == record[10]
            }) {
                return Err(BootMemoryImportStreamError::InvalidIdentity);
            }
        }
        let first_object_slot = low_u32(record[11]);
        let object_count = high_u32(record[11]);
        if object_count == 0
            || object_count as usize > MAX_ROOT_IMAGE_MAPPINGS
            || first_object_slot != next_object_slot
            || digest_at(record, 12)? == [0; 32]
        {
            return Err(BootMemoryImportStreamError::InvalidOrder);
        }
        next_object_slot = next_object_slot
            .checked_add(object_count)
            .ok_or(BootMemoryImportStreamError::CapacityExceeded)?;
    }
    if next_object_slot != view.header.object_count {
        return Err(BootMemoryImportStreamError::InvalidOrder);
    }
    Ok(())
}

#[cfg(feature = "c4-memory-import")]
fn root_memory_limits(record: &[u64]) -> MemoryPageLimits {
    MemoryPageLimits {
        virtual_pages: record[16],
        preserve_pages: record[17],
        resident_pages: record[18],
    }
}

fn validate_object_records(
    view: BootMemoryImportStreamView<'_>,
) -> Result<(), BootMemoryImportStreamError> {
    let mut previous = None;
    let mut total_pages = 0u64;
    for index in 0..view.header.object_count as usize {
        let record = view
            .object_payload(index)
            .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
        let root_index = low_u32(record[1]);
        let mapping_index = high_u32(record[1]);
        let root = view
            .root_record(root_index as usize)
            .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
        if record[0] != view.header.generation
            || root_index >= view.header.root_count
            || mapping_index as usize >= MAX_ROOT_IMAGE_MAPPINGS
            || mapping_index >= root.object_count
            || root.first_object_slot.checked_add(mapping_index) != Some(index as u32)
            || previous.is_some_and(|pair| pair >= (root_index, mapping_index))
            || !packed_identity_valid(record[2])
            || record[3] == 0
            || record[4] == 0
            || u32::try_from(record[4]).is_err()
            || record[5] == 0
            || record[6] == 0
            || record[3] >= view.header.next_mapping_id
            || record[5] >= view.header.next_security_scope_id
            || unpack_identity(record[2]).slot >= view.header.next_object_slot
            || unpack_identity(record[2]).generation > view.header.object_generation_high_water
        {
            return Err(BootMemoryImportStreamError::InvalidOrder);
        }
        previous = Some((root_index, mapping_index));
        let role = root_role(view, root_index as usize)?;
        validate_charge_owner(record, 7, view.header.generation, role, record[6])?;
        #[cfg(feature = "c4-memory-import")]
        if record[6] != view.header.memory_policy.system_workspace_id {
            return Err(BootMemoryImportStreamError::InvalidIdentity);
        }

        let kind = record[12] & 0xff;
        let share = (record[12] >> 8) & 0xff;
        let permissions = (record[12] >> 16) & 0x7;
        let security_class = MemorySecurityClass::from_raw(record[46]);
        if record[12] >> 19 != 0
            || kind > 3
            || share > 2
            || (kind <= 1 && share != 0)
            || permissions == 0
            || permissions & 0b110 == 0b110
            || (share == 1 && permissions & 0b010 != 0)
            || record[13] == 0
            || record[14] == 0
            || record[15] == 0
            || record[14] & (PAGE_BYTES - 1) != 0
            || record[15] & (PAGE_BYTES - 1) != 0
            || record[13] != record[15] / PAGE_BYTES
            || record[16] < PAGE_BYTES
            || !record[16].is_power_of_two()
            || record[14] & (record[16] - 1) != 0
            || record[17] & (PAGE_BYTES - 1) != 0
            || record[18] & (PAGE_BYTES - 1) != 0
            || security_class.is_none()
            || (security_class == Some(MemorySecurityClass::SystemSecret)
                && (kind > 1
                    || share != 0
                    || permissions != 0b011
                    || record[19] != MEMORY_SOURCE_ZERO))
        {
            return Err(BootMemoryImportStreamError::InvalidRecord);
        }
        validate_memory_source(record)?;
        let (reserved_start, reserved_end) = mapping_reserved_range(record)?;
        if record[4] != u64::from(root.layout_generation)
            || reserved_start < root.layout_window_start
            || reserved_end > root.layout_window_end
        {
            return Err(BootMemoryImportStreamError::InvalidRecord);
        }
        for previous_index in 0..index {
            let previous_record = view
                .object_payload(previous_index)
                .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
            if previous_record[2] == record[2] || previous_record[3] == record[3] {
                return Err(BootMemoryImportStreamError::InvalidIdentity);
            }
            if low_u32(previous_record[1]) == root_index {
                let (previous_start, previous_end) = mapping_reserved_range(previous_record)?;
                if reserved_start < previous_end && previous_start < reserved_end {
                    return Err(BootMemoryImportStreamError::InvalidRecord);
                }
            }
        }
        total_pages = total_pages
            .checked_add(record[13])
            .ok_or(BootMemoryImportStreamError::CapacityExceeded)?;

        if record[26] != record[3]
            || record[27] != record[4]
            || u32::try_from(record[27]).is_err()
            || record[28] != record[2]
            || record[29] != 0
            || record[30] != (kind | (share << 8))
            || record[31] != record[5]
            || record[32] != record[6]
            || record[7..12] != record[33..38]
            || record[5] != root.security_scope
            || unpack_identity(record[45]) != root.address_space
        {
            return Err(BootMemoryImportStreamError::InvalidRecord);
        }
        validate_charge_owner(record, 33, view.header.generation, role, record[6])?;
        let mapping_permissions = record[38] & 0xf;
        let population = (record[38] >> 8) & 0xff;
        let content_sealed = mapping_permissions & 0b1000 != 0;
        if record[38] >> 16 != 0
            || mapping_permissions & 0x7 != permissions
            || (content_sealed && (kind != 2 || permissions & 0b010 != 0))
            || (permissions & 0b100 != 0 && (kind != 2 || !content_sealed))
            || population > POPULATION_DOWNWARD_STACK
            || (population == POPULATION_FULLY_MAPPED && record[41] != 0)
            || (population == POPULATION_DOWNWARD_STACK
                && (record[41] == 0
                    || record[41] > record[40]
                    || record[41] & (PAGE_BYTES - 1) != 0))
            || (kind == 1
                && (permissions != 0b011
                    || content_sealed
                    || record[17] < PAGE_BYTES
                    || record[18] < PAGE_BYTES))
            || record[39] != record[14]
            || record[40] != record[15]
            || record[42] != record[16]
            || record[43] != record[17]
            || record[44] != record[18]
            || !packed_identity_valid(record[45])
            || MemorySecurityClass::from_raw(record[46]).is_none()
            || record[47..].iter().any(|word| *word != 0)
        {
            return Err(BootMemoryImportStreamError::InvalidRecord);
        }
    }
    if total_pages != u64::from(view.header.resident_page_count) {
        return Err(BootMemoryImportStreamError::InvalidRecord);
    }
    Ok(())
}

fn validate_page_records(
    view: BootMemoryImportStreamView<'_>,
) -> Result<(), BootMemoryImportStreamError> {
    let mut previous = None;
    for index in 0..view.header.resident_page_count as usize {
        let record = view
            .page_payload(index)
            .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
        let root_index = low_u32(record[0]);
        let mapping_index = high_u32(record[0]);
        let page_index = record[1];
        let key = (root_index, mapping_index, page_index);
        let root = view
            .root_record(root_index as usize)
            .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
        let object_slot = root
            .first_object_slot
            .checked_add(mapping_index)
            .ok_or(BootMemoryImportStreamError::CapacityExceeded)?;
        let object = view
            .object_record(object_slot as usize)
            .filter(|object| {
                object.root_index == root_index && object.mapping_index == mapping_index
            })
            .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
        let page_index_u32 =
            u32::try_from(page_index).map_err(|_| BootMemoryImportStreamError::InvalidRecord)?;
        let expected_gva = object
            .base
            .checked_add(
                u64::from(page_index_u32)
                    .checked_mul(PAGE_BYTES)
                    .ok_or(BootMemoryImportStreamError::CapacityExceeded)?,
            )
            .ok_or(BootMemoryImportStreamError::CapacityExceeded)?;
        if root_index >= view.header.root_count
            || mapping_index as usize >= MAX_ROOT_IMAGE_MAPPINGS
            || mapping_index >= root.object_count
            || previous.is_some_and(|prior| prior >= key)
            || page_index >= object.page_count
            || record[2] != expected_gva
            || record[2] == 0
            || record[2] & (PAGE_BYTES - 1) != 0
            || record[3] != view.header.generation
            || record[4] != view.header.source_lease_epoch
            || record[5] != record[0]
            || record[6] != page_index
            || !packed_identity_valid(record[7])
            || record[8] == 0
            || record[9] == 0
            || digest_at(record, 10)? == [0; 32]
            || record[23] != 0
        {
            return Err(BootMemoryImportStreamError::InvalidRecord);
        }
        previous = Some(key);
        let resident_source = record[14];
        let policy = record[16];
        match (resident_source, policy) {
            (RESIDENT_SOURCE_OWNED_INITIALIZED, CONTENT_POLICY_ZERO_PRIVATE) => {
                if record[15] != 0 || record[17..23].iter().any(|word| *word != 0) {
                    return Err(BootMemoryImportStreamError::NonZeroReserved);
                }
            }
            (RESIDENT_SOURCE_OWNED_INITIALIZED, CONTENT_POLICY_COPY_PRIVATE) => {
                if record[15] != 0
                    || digest_at(record, 17)? == [0; 32]
                    || low_u32(record[22]) == 0
                    || low_u32(record[22]) as u64 > PAGE_BYTES
                    || high_u32(record[22]) != 0
                {
                    return Err(BootMemoryImportStreamError::InvalidRecord);
                }
            }
            (RESIDENT_SOURCE_VERIFIED_IMMUTABLE, CONTENT_POLICY_COPY_SEALED) => {
                if digest_at(record, 17)? == [0; 32]
                    || record[15] == 0
                    || low_u32(record[22]) == 0
                    || low_u32(record[22]) as u64 > PAGE_BYTES
                    || high_u32(record[22]) != 0
                {
                    return Err(BootMemoryImportStreamError::InvalidRecord);
                }
            }
            _ => return Err(BootMemoryImportStreamError::InvalidRecord),
        }

        match u64::from(object.source_kind) {
            MEMORY_SOURCE_ZERO => {
                if resident_source != RESIDENT_SOURCE_OWNED_INITIALIZED
                    || policy != CONTENT_POLICY_ZERO_PRIVATE
                    || record[15] != 0
                {
                    return Err(BootMemoryImportStreamError::InvalidRecord);
                }
            }
            MEMORY_SOURCE_ROOT_IMAGE => {
                let page_delta = u64::from(page_index_u32)
                    .checked_mul(PAGE_BYTES)
                    .ok_or(BootMemoryImportStreamError::CapacityExceeded)?;
                let expected_offset = object
                    .source_offset
                    .checked_add(page_delta)
                    .ok_or(BootMemoryImportStreamError::CapacityExceeded)?;
                let remaining = object
                    .source_bytes
                    .checked_sub(page_delta)
                    .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
                let expected_bytes = remaining.min(PAGE_BYTES) as u32;
                let expected_policy = if object.kind == 2 {
                    CONTENT_POLICY_COPY_SEALED
                } else {
                    CONTENT_POLICY_COPY_PRIVATE
                };
                let expected_resident_source = if object.kind == 2 {
                    RESIDENT_SOURCE_VERIFIED_IMMUTABLE
                } else {
                    RESIDENT_SOURCE_OWNED_INITIALIZED
                };
                if expected_bytes == 0
                    || resident_source != expected_resident_source
                    || policy != expected_policy
                    || digest_at(record, 17)? != object.source_digest
                    || record[21] != expected_offset
                    || low_u32(record[22]) != expected_bytes
                    || (object.kind == 2) != (record[15] != 0)
                {
                    return Err(BootMemoryImportStreamError::InvalidRecord);
                }
            }
            _ => return Err(BootMemoryImportStreamError::InvalidRecord),
        }

        for previous_index in 0..index {
            if view.page_record(previous_index).is_some_and(|previous| {
                previous.resident == unpack_identity(record[7])
                    || previous.backing_operation == record[8]
                    || previous.content_operation == record[9]
            }) {
                return Err(BootMemoryImportStreamError::InvalidIdentity);
            }
        }
    }
    Ok(())
}

fn validate_bulk_window_records(
    view: BootMemoryImportStreamView<'_>,
) -> Result<(), BootMemoryImportStreamError> {
    let mut previous_key = None;
    for index in 0..view.header.bulk_buffer_window_count as usize {
        let record = view
            .bulk_window_payload(index)
            .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
        let owner_root_index = low_u32(record[0]);
        let provider_root_index = high_u32(record[0]);
        let profile_key = record[1];
        let owner_mapping_index = low_u32(record[2]);
        let endpoint_client_slot = high_u32(record[2]);
        let page_count = low_u32(record[3]);
        let mode = (record[3] >> 32) & 0xff;
        let key = (owner_root_index, profile_key);
        if owner_root_index >= view.header.root_count
            || provider_root_index >= view.header.root_count
            || owner_root_index == provider_root_index
            || profile_key == 0
            || owner_mapping_index as usize >= MAX_ROOT_IMAGE_MAPPINGS
            || endpoint_client_slot as usize >= MAX_INITIAL_HANDLE_ENTRIES
            || page_count == 0
            || !matches!(mode, 1 | 2)
            || record[3] >> 40 != 0
            || record[4] == 0
            || record[5] == 0
            || record[6] == 0
            || !packed_identity_valid(record[7])
            || !packed_identity_valid(record[8])
            || record[9] == 0
            || u32::try_from(record[9]).is_err()
            || !valid_sv39_page_window(record[10], record[11])
            || digest_at(record, 12)? == [0; 32]
            || previous_key.is_some_and(|previous| previous >= key)
        {
            return Err(BootMemoryImportStreamError::InvalidRecord);
        }
        previous_key = Some(key);

        let owner_root = view
            .root_record(owner_root_index as usize)
            .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
        let provider_root = view
            .root_record(provider_root_index as usize)
            .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
        let object_slot = owner_root
            .first_object_slot
            .checked_add(owner_mapping_index)
            .ok_or(BootMemoryImportStreamError::CapacityExceeded)?;
        let owner_object = view
            .object_record(object_slot as usize)
            .filter(|object| {
                object.root_index == owner_root_index && object.mapping_index == owner_mapping_index
            })
            .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
        if owner_object.mapping_id != record[6]
            || owner_object.object != unpack_identity(record[7])
            || owner_object.page_count != u64::from(page_count)
            || owner_object.kind != 0
            || owner_object.share != 0
            || owner_object.permissions != 0b011
            || owner_object.source_kind != MEMORY_SOURCE_ZERO as u8
            || owner_object.guard_low_size != 0
            || owner_object.guard_high_size != 0
            || provider_root.address_space != unpack_identity(record[8])
            || u64::from(provider_root.layout_generation) != record[9]
            || provider_root.layout_window_start != record[10]
            || provider_root.layout_window_end != record[11]
        {
            return Err(BootMemoryImportStreamError::InvalidRecord);
        }

        for previous_index in 0..index {
            let previous = view
                .bulk_window_record(previous_index)
                .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
            if previous.owner_root_index == owner_root_index
                && (previous.owner_mapping_index == owner_mapping_index
                    || previous.profile_key == profile_key
                    || previous.policy_set_digest != digest_at(record, 12)?)
            {
                return Err(BootMemoryImportStreamError::InvalidIdentity);
            }
        }
    }
    Ok(())
}

fn mapping_reserved_range(record: &[u64]) -> Result<(u64, u64), BootMemoryImportStreamError> {
    let start = record[14]
        .checked_sub(record[17])
        .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
    let end = record[14]
        .checked_add(record[15])
        .and_then(|end| end.checked_add(record[18]))
        .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
    if start >= end {
        return Err(BootMemoryImportStreamError::InvalidRecord);
    }
    Ok((start, end))
}

fn validate_memory_source(record: &[u64]) -> Result<(), BootMemoryImportStreamError> {
    let kind = record[12] & 0xff;
    match record[19] {
        MEMORY_SOURCE_ZERO => {
            if kind > 1 || record[20..26].iter().any(|word| *word != 0) {
                return Err(BootMemoryImportStreamError::NonZeroReserved);
            }
        }
        MEMORY_SOURCE_ROOT_IMAGE => {
            if !matches!(kind, 0 | 2)
                || digest_at(record, 20)? == [0; 32]
                || record[25] == 0
                || record[25] > record[15]
                || record[25] <= record[15] - PAGE_BYTES
                || record[24].checked_add(record[25]).is_none()
            {
                return Err(BootMemoryImportStreamError::InvalidRecord);
            }
        }
        _ => return Err(BootMemoryImportStreamError::InvalidRecord),
    }
    Ok(())
}

fn validate_charge_owner(
    record: &[u64],
    start: usize,
    generation: u64,
    role: u64,
    workspace: u64,
) -> Result<(), BootMemoryImportStreamError> {
    if record[start] != SUBJECT_BOOT_ROOT
        || record[start + 1] != generation
        || record[start + 2] != role
        || record[start + 3] != workspace
        || record[start + 4] == 0
    {
        return Err(BootMemoryImportStreamError::InvalidIdentity);
    }
    Ok(())
}

fn root_role(
    view: BootMemoryImportStreamView<'_>,
    index: usize,
) -> Result<u64, BootMemoryImportStreamError> {
    view.root_payload(index)
        .map(|record| record[1])
        .filter(|role| *role != 0)
        .ok_or(BootMemoryImportStreamError::InvalidRecord)
}

fn payload_at(
    words: &[u64],
    start: usize,
    tag: u64,
    ordinal: usize,
    payload_words: usize,
) -> Result<&[u64], BootMemoryImportStreamError> {
    let header_end = start
        .checked_add(BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS)
        .ok_or(BootMemoryImportStreamError::CapacityExceeded)?;
    let end = header_end
        .checked_add(payload_words)
        .ok_or(BootMemoryImportStreamError::CapacityExceeded)?;
    let header = words
        .get(start..header_end)
        .ok_or(BootMemoryImportStreamError::Truncated)?;
    if header[0] != tag || header[1] != ordinal as u64 || header[2] != payload_words as u64 {
        return Err(BootMemoryImportStreamError::InvalidRecord);
    }
    words
        .get(header_end..end)
        .ok_or(BootMemoryImportStreamError::Truncated)
}

const fn packed_identity_valid(word: u64) -> bool {
    low_u32(word) != u32::MAX && high_u32(word) != 0
}

const fn unpack_identity(word: u64) -> BootMemoryImportIdentity {
    BootMemoryImportIdentity {
        slot: low_u32(word),
        generation: high_u32(word),
    }
}

fn digest_at(words: &[u64], start: usize) -> Result<[u8; 32], BootMemoryImportStreamError> {
    let digest_words = words
        .get(start..start + 4)
        .ok_or(BootMemoryImportStreamError::Truncated)?;
    let mut digest = [0u8; 32];
    for (index, word) in digest_words.iter().copied().enumerate() {
        digest[index * 8..index * 8 + 8].copy_from_slice(&word.to_le_bytes());
    }
    Ok(digest)
}

const fn low_u32(word: u64) -> u32 {
    word as u32
}

const fn high_u32(word: u64) -> u32 {
    (word >> 32) as u32
}

const fn valid_sv39_page_window(start: u64, end: u64) -> bool {
    if start >= end || start & (PAGE_BYTES - 1) != 0 || end & (PAGE_BYTES - 1) != 0 {
        return false;
    }
    let first_top = start >> 39;
    let last = end - PAGE_BYTES;
    let last_top = last >> 39;
    let first_canonical = if (start >> 38) & 1 == 1 {
        first_top == (1 << 25) - 1
    } else {
        first_top == 0
    };
    let last_canonical = if (last >> 38) & 1 == 1 {
        last_top == (1 << 25) - 1
    } else {
        last_top == 0
    };
    first_canonical && last_canonical && ((start >> 38) & 1) == ((last >> 38) & 1)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    fn fixture() -> std::vec::Vec<u64> {
        let logical_words = expected_stream_words(1, 1, 1, 0).unwrap();
        let mut words = std::vec![0u64; logical_words];
        words[0] = BOOT_MEMORY_IMPORT_STREAM_MAGIC;
        words[1] = BOOT_MEMORY_IMPORT_STREAM_REVISION as u64;
        words[2] = logical_words as u64;
        words[3] = pack(1, 1);
        words[4] = pack(1, 0);
        words[5] = 7;
        words[6] = 9;
        put_digest(&mut words, 7, [0x11; 32]);
        words[11] = pack(1, 1);
        words[12] = 2;
        words[13] = 2;
        put_digest(&mut words, 14, [0x22; 32]);
        #[cfg(feature = "c4-memory-import")]
        BootMemoryImportPolicy {
            machine_policy_epoch: 1,
            system_workspace_id: 3,
            workspace_generation: 1,
            boot_service_set_policy_digest: [0x23; 32],
            workspace_limits: MemoryPageLimits {
                virtual_pages: 4,
                preserve_pages: 4,
                resident_pages: 4,
            },
            reserves: MachineMemoryReserves {
                machine_pages: 1,
                workspace_pages: 1,
                pager_pages: 1,
                reclaim_pages: 1,
            },
        }
        .encode(&mut words[24..38])
        .unwrap();

        let root_start = BOOT_MEMORY_IMPORT_HEADER_WORDS;
        put_record_header(
            &mut words,
            root_start,
            ROOT_RECORD_TAG,
            0,
            BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS,
        );
        let root = &mut words[root_start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
            ..root_start
                + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS];
        root[0] = pack(0, 0);
        root[1] = 2;
        root[2] = pack(3, 1);
        root[3] = 1;
        root[4] = 0x4000;
        root[5] = 0x8000;
        put_digest(root, 6, [0x61; 32]);
        root[10] = 1;
        root[11] = pack(0, 1);
        put_digest(root, 12, [0x62; 32]);
        #[cfg(feature = "c4-memory-import")]
        {
            root[16] = 4;
            root[17] = 4;
            root[18] = 4;
        }

        let object_start = root_start
            + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
            + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS;
        put_record_header(
            &mut words,
            object_start,
            OBJECT_RECORD_TAG,
            0,
            BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS,
        );
        let object = &mut words[object_start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
            ..object_start
                + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS];
        object[0] = 7;
        object[1] = pack(0, 0);
        object[2] = pack(0, 1);
        object[3] = 1;
        object[4] = 1;
        object[5] = 1;
        object[6] = 3;
        put_charge_owner(object, 7);
        object[12] = 0b11 << 16;
        object[13] = 1;
        object[14] = 0x4000;
        object[15] = PAGE_BYTES;
        object[16] = PAGE_BYTES;
        object[19] = MEMORY_SOURCE_ZERO;
        object[26] = 1;
        object[27] = 1;
        object[28] = pack(0, 1);
        object[29] = 0;
        object[30] = 0;
        object[31] = 1;
        object[32] = 3;
        put_charge_owner(object, 33);
        object[38] = 0b11;
        object[39] = 0x4000;
        object[40] = PAGE_BYTES;
        object[42] = PAGE_BYTES;
        object[45] = pack(3, 1);

        let page_start = object_start
            + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
            + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS;
        put_record_header(
            &mut words,
            page_start,
            PAGE_RECORD_TAG,
            0,
            BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS,
        );
        let page = &mut words[page_start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS..];
        page[0] = pack(0, 0);
        page[1] = 0;
        page[2] = 0x4000;
        page[3] = 7;
        page[4] = 9;
        page[5] = pack(0, 0);
        page[6] = 0;
        page[7] = pack(0, 1);
        page[8] = 71;
        page[9] = 72;
        put_digest(page, 10, [0x73; 32]);
        page[14] = RESIDENT_SOURCE_OWNED_INITIALIZED;
        page[15] = 0;
        page[16] = CONTENT_POLICY_ZERO_PRIVATE;

        let transfer = compute_transfer_digest(&words);
        put_digest(&mut words, TRANSFER_DIGEST_START, transfer);
        words
    }

    fn bulk_fixture() -> std::vec::Vec<u64> {
        let baseline = fixture();
        let baseline_view = BootMemoryImportStreamView::parse(&baseline).unwrap();
        let mut root_template = [0u64; BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS];
        root_template.copy_from_slice(baseline_view.root_payload(0).unwrap());
        let mut object_template = [0u64; BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS];
        object_template.copy_from_slice(baseline_view.object_payload(0).unwrap());
        let mut page_template = [0u64; BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS];
        page_template.copy_from_slice(baseline_view.page_payload(0).unwrap());

        let logical_words = expected_stream_words(2, 2, 2, 1).unwrap();
        let mut words = std::vec![0u64; logical_words];
        words[0] = BOOT_MEMORY_IMPORT_STREAM_MAGIC;
        words[1] = BOOT_MEMORY_IMPORT_STREAM_REVISION as u64;
        words[2] = logical_words as u64;
        words[3] = pack(2, 2);
        words[4] = pack(2, 1);
        words[5] = 7;
        words[6] = 9;
        put_digest(&mut words, 7, [0x11; 32]);
        words[11] = pack(2, 1);
        words[12] = 3;
        words[13] = 3;
        put_digest(&mut words, 14, [0x22; 32]);
        #[cfg(feature = "c4-memory-import")]
        BootMemoryImportPolicy {
            machine_policy_epoch: 1,
            system_workspace_id: 3,
            workspace_generation: 1,
            boot_service_set_policy_digest: [0x23; 32],
            workspace_limits: MemoryPageLimits {
                virtual_pages: 4,
                preserve_pages: 4,
                resident_pages: 4,
            },
            reserves: MachineMemoryReserves {
                machine_pages: 1,
                workspace_pages: 1,
                pager_pages: 1,
                reclaim_pages: 1,
            },
        }
        .encode(&mut words[24..38])
        .unwrap();

        let root_record_words =
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS;
        for root_index in 0..2 {
            let start = BOOT_MEMORY_IMPORT_HEADER_WORDS + root_index * root_record_words;
            put_record_header(
                &mut words,
                start,
                ROOT_RECORD_TAG,
                root_index,
                BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS,
            );
            let payload = &mut words
                [start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS..start + root_record_words];
            payload.copy_from_slice(&root_template);
            if root_index == 1 {
                payload[0] = pack(1, 0);
                payload[1] = 3;
                payload[2] = pack(4, 1);
                payload[4] = 0x1_0000;
                payload[5] = 0x1_4000;
                put_digest(payload, 6, [0x63; 32]);
                payload[10] = 2;
                payload[11] = pack(1, 1);
                put_digest(payload, 12, [0x64; 32]);
                #[cfg(feature = "c4-memory-import")]
                {
                    payload[16] = 4;
                    payload[17] = 4;
                    payload[18] = 4;
                }
            }
        }

        let object_record_words =
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS;
        let objects_start = BOOT_MEMORY_IMPORT_HEADER_WORDS + 2 * root_record_words;
        for object_index in 0..2 {
            let start = objects_start + object_index * object_record_words;
            put_record_header(
                &mut words,
                start,
                OBJECT_RECORD_TAG,
                object_index,
                BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS,
            );
            let payload = &mut words
                [start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS..start + object_record_words];
            payload.copy_from_slice(&object_template);
            if object_index == 1 {
                payload[1] = pack(1, 0);
                payload[2] = pack(1, 1);
                payload[3] = 2;
                payload[5] = 2;
                payload[9] = 3;
                payload[14] = 0x1_0000;
                payload[26] = 2;
                payload[28] = pack(1, 1);
                payload[31] = 2;
                payload[35] = 3;
                payload[39] = 0x1_0000;
                payload[45] = pack(4, 1);
            }
        }

        let page_record_words =
            BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS;
        let pages_start = objects_start + 2 * object_record_words;
        for page_index in 0..2 {
            let start = pages_start + page_index * page_record_words;
            put_record_header(
                &mut words,
                start,
                PAGE_RECORD_TAG,
                page_index,
                BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS,
            );
            let payload = &mut words
                [start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS..start + page_record_words];
            payload.copy_from_slice(&page_template);
            if page_index == 1 {
                payload[0] = pack(1, 0);
                payload[2] = 0x1_0000;
                payload[5] = pack(1, 0);
                payload[7] = pack(1, 1);
                payload[8] = 73;
                payload[9] = 74;
                put_digest(payload, 10, [0x75; 32]);
            }
        }

        let bulk_start = pages_start + 2 * page_record_words;
        put_record_header(
            &mut words,
            bulk_start,
            BULK_WINDOW_RECORD_TAG,
            0,
            BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS,
        );
        let bulk = &mut words[bulk_start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS..];
        bulk[0] = pack(1, 0);
        bulk[1] = 17;
        bulk[2] = pack(0, 1);
        bulk[3] = 1 | (1 << 32);
        bulk[4] = 8;
        bulk[5] = 100;
        bulk[6] = 2;
        bulk[7] = pack(1, 1);
        bulk[8] = pack(3, 1);
        bulk[9] = 1;
        bulk[10] = 0x4000;
        bulk[11] = 0x8000;
        put_digest(bulk, 12, [0x81; 32]);

        let transfer = compute_transfer_digest(&words);
        put_digest(&mut words, TRANSFER_DIGEST_START, transfer);
        words
    }

    fn put_charge_owner(words: &mut [u64], start: usize) {
        words[start] = SUBJECT_BOOT_ROOT;
        words[start + 1] = 7;
        words[start + 2] = 2;
        words[start + 3] = 3;
        words[start + 4] = 4;
    }

    fn put_record_header(
        words: &mut [u64],
        start: usize,
        tag: u64,
        ordinal: usize,
        payload_words: usize,
    ) {
        words[start] = tag;
        words[start + 1] = ordinal as u64;
        words[start + 2] = payload_words as u64;
    }

    fn put_digest(words: &mut [u64], start: usize, digest: [u8; 32]) {
        for (index, chunk) in digest.chunks_exact(8).enumerate() {
            words[start + index] = u64::from_le_bytes(chunk.try_into().unwrap());
        }
    }

    const fn pack(low: u32, high: u32) -> u64 {
        low as u64 | ((high as u64) << 32)
    }

    #[test]
    fn batched_transfer_digest_matches_word_updates_across_excluded_and_chunk_boundaries() {
        let first_index = TRANSFER_DIGEST_START - 5;
        let words: std::vec::Vec<u64> = (0..101)
            .map(|index| 0x1020_3040_5060_7080u64 ^ index as u64)
            .collect();

        let mut wordwise = BootMemoryImportTransferHasher::new();
        for (offset, word) in words.iter().copied().enumerate() {
            wordwise.update_word(first_index + offset, word);
        }

        let mut batched = BootMemoryImportTransferHasher::new();
        batched.update_words(first_index, &words[..37]);
        batched.update_words(first_index + 37, &words[37..]);

        assert_eq!(batched.finalize(), wordwise.finalize());
    }

    #[test]
    fn canonical_stream_is_exact_and_indexable() {
        let words = fixture();
        let view = BootMemoryImportStreamView::parse(&words).unwrap();
        assert_eq!(view.header().root_count, 1);
        assert_eq!(view.header().object_count, 1);
        assert_eq!(view.header().resident_page_count, 1);
        assert_eq!(view.header().next_object_slot, 1);
        assert_eq!(view.header().object_generation_high_water, 1);
        assert_eq!(view.root_payload(0).unwrap()[1], 2);
        assert_eq!(view.object_payload(0).unwrap()[14], 0x4000);
        assert_eq!(view.page_payload(0).unwrap()[2], 0x4000);
        let root = view.root_record(0).unwrap();
        assert_eq!(root.layout_generation, 1);
        assert_eq!(
            (root.layout_window_start, root.layout_window_end),
            (0x4000, 0x8000)
        );
        assert_eq!(
            root.address_space,
            BootMemoryImportIdentity {
                slot: 3,
                generation: 1
            }
        );
        let object = view.object_record(0).unwrap();
        assert_eq!(object.mapping_id, 1);
        assert_eq!(object.package_instance, 4);
        assert_eq!(object.address_space, root.address_space);
        let page = view.page_record(0).unwrap();
        assert_eq!(
            page.resident,
            BootMemoryImportIdentity {
                slot: 0,
                generation: 1
            }
        );
        assert_eq!(page.gva, object.base);
        assert_eq!(view.root_payload(1), None);
    }

    #[test]
    fn bulk_window_projection_binds_owner_object_and_provider_layout() {
        let words = bulk_fixture();
        let view = BootMemoryImportStreamView::parse(&words).unwrap();
        assert_eq!(view.header().bulk_buffer_window_count, 1);
        let record = view.bulk_window_record(0).unwrap();
        assert_eq!(
            (record.owner_root_index, record.provider_root_index),
            (1, 0)
        );
        assert_eq!(record.profile_key, 17);
        assert_eq!(record.endpoint_client_slot, 1);
        assert_eq!(record.owner_mapping_id, 2);
        assert_eq!(record.owner_object, view.object_record(1).unwrap().object);
        assert_eq!(
            record.provider_address_space,
            view.root_record(0).unwrap().address_space
        );

        let bulk_start = words.len()
            - (BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
                + BOOT_MEMORY_IMPORT_BULK_WINDOW_PAYLOAD_WORDS);
        for (field, replacement) in [(6, 1), (7, pack(0, 1)), (8, pack(4, 1))] {
            let mut malformed = words.clone();
            malformed[bulk_start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + field] = replacement;
            let digest = compute_transfer_digest(&malformed);
            put_digest(&mut malformed, TRANSFER_DIGEST_START, digest);
            assert!(BootMemoryImportStreamView::parse(&malformed).is_err());
        }
    }

    #[test]
    fn digest_reserved_order_and_semantics_fail_closed() {
        let baseline = fixture();
        for mutate in [
            |words: &mut [u64]| words[22] = 1,
            |words: &mut [u64]| words[18] ^= 1,
            |words: &mut [u64]| words[BOOT_MEMORY_IMPORT_HEADER_WORDS + 1] = 1,
            |words: &mut [u64]| {
                let page = words.len() - BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS;
                words[page + 16] = CONTENT_POLICY_COPY_SEALED;
            },
        ] {
            let mut words = baseline.clone();
            mutate(&mut words);
            assert!(BootMemoryImportStreamView::parse(&words).is_err());
        }
    }

    #[test]
    fn cross_record_drift_fails_even_with_a_recomputed_transfer_digest() {
        let object_start = BOOT_MEMORY_IMPORT_HEADER_WORDS
            + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
            + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS
            + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS;
        let page_start = object_start
            + BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS
            + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS;
        for (word_index, replacement) in [
            (
                BOOT_MEMORY_IMPORT_HEADER_WORDS + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + 5,
                0x4000,
            ),
            (object_start + 45, pack(4, 1)),
            (page_start + 2, 0x5000),
            (object_start + 37, 5),
            (object_start + 14, u64::MAX - (PAGE_BYTES - 1)),
        ] {
            let mut words = fixture();
            words[word_index] = replacement;
            let digest = compute_transfer_digest(&words);
            put_digest(&mut words, TRANSFER_DIGEST_START, digest);
            assert_eq!(
                BootMemoryImportStreamView::parse(&words),
                Err(BootMemoryImportStreamError::InvalidRecord)
            );
        }

        let mut outside_window = fixture();
        outside_window[object_start + 14] = 0x8000;
        outside_window[object_start + 39] = 0x8000;
        outside_window[page_start + 2] = 0x8000;
        let digest = compute_transfer_digest(&outside_window);
        put_digest(&mut outside_window, TRANSFER_DIGEST_START, digest);
        assert_eq!(
            BootMemoryImportStreamView::parse(&outside_window),
            Err(BootMemoryImportStreamError::InvalidRecord)
        );

        let mut zero_alignment = fixture();
        zero_alignment[object_start + 16] = 0;
        zero_alignment[object_start + 42] = 0;
        let digest = compute_transfer_digest(&zero_alignment);
        put_digest(&mut zero_alignment, TRANSFER_DIGEST_START, digest);
        assert_eq!(
            BootMemoryImportStreamView::parse(&zero_alignment),
            Err(BootMemoryImportStreamError::InvalidRecord)
        );

        let mut misaligned_base = fixture();
        misaligned_base[object_start + 14] = 0x5000;
        misaligned_base[object_start + 39] = 0x5000;
        misaligned_base[object_start + 16] = 0x2000;
        misaligned_base[object_start + 42] = 0x2000;
        misaligned_base[page_start + 2] = 0x5000;
        let digest = compute_transfer_digest(&misaligned_base);
        put_digest(&mut misaligned_base, TRANSFER_DIGEST_START, digest);
        assert_eq!(
            BootMemoryImportStreamView::parse(&misaligned_base),
            Err(BootMemoryImportStreamError::InvalidRecord)
        );
    }

    #[test]
    fn security_class_is_closed_and_reserved_tail_is_not_a_compatibility_area() {
        let baseline = fixture();
        let mut old_magic = baseline.clone();
        old_magic[0] = u64::from_le_bytes(*b"SOSMMI4\0");
        assert!(matches!(
            BootMemoryImportStreamView::parse(&old_magic),
            Err(BootMemoryImportStreamError::InvalidHeader)
        ));
        let object_start = BOOT_MEMORY_IMPORT_HEADER_WORDS
            + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS
            + BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS
            + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS;
        for (offset, value) in [(46, 2), (46, u64::MAX), (47, 1)] {
            let mut words = baseline.clone();
            words[object_start + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS + offset] = value;
            let digest = compute_transfer_digest(&words);
            put_digest(&mut words, TRANSFER_DIGEST_START, digest);
            assert!(BootMemoryImportStreamView::parse(&words).is_err());
        }
    }

    #[test]
    fn selected_stream_rejects_the_other_memory_import_version() {
        let mut other = fixture();
        other[0] = if BOOT_MEMORY_IMPORT_STREAM_REVISION == 5 {
            u64::from_le_bytes(*b"SOSMMI6\0")
        } else {
            u64::from_le_bytes(*b"SOSMMI5\0")
        };
        assert_eq!(
            BootMemoryImportStreamView::parse(&other),
            Err(BootMemoryImportStreamError::InvalidHeader)
        );
        let mut other = fixture();
        other[1] = if BOOT_MEMORY_IMPORT_STREAM_REVISION == 5 {
            6
        } else {
            5
        };
        assert_eq!(
            BootMemoryImportStreamView::parse(&other),
            Err(BootMemoryImportStreamError::WrongRevision)
        );
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn c4_policy_codec_is_exact() {
        let policy = BootMemoryImportPolicy {
            machine_policy_epoch: 1,
            system_workspace_id: 3,
            workspace_generation: 1,
            boot_service_set_policy_digest: [0x44; 32],
            workspace_limits: MemoryPageLimits {
                virtual_pages: 4,
                preserve_pages: 3,
                resident_pages: 2,
            },
            reserves: MachineMemoryReserves {
                machine_pages: 1,
                workspace_pages: 2,
                pager_pages: 3,
                reclaim_pages: 4,
            },
        };
        let mut encoded = [0u64; BOOT_MEMORY_IMPORT_POLICY_WORDS];
        policy.encode(&mut encoded).unwrap();
        assert_eq!(BootMemoryImportPolicy::decode(&encoded), Ok(policy));
        assert!(BootMemoryImportPolicy::decode(&encoded[..13]).is_err());
        let mut too_long = [0x99u64; BOOT_MEMORY_IMPORT_POLICY_WORDS + 1];
        let mut too_short = [0x99u64; BOOT_MEMORY_IMPORT_POLICY_WORDS - 1];
        assert!(BootMemoryImportPolicy::decode(&too_long).is_err());
        assert!(policy.encode(&mut too_short).is_err());
        assert!(policy.encode(&mut too_long).is_err());
        assert!(too_short.iter().chain(&too_long).all(|word| *word == 0x99));
        let invalid = BootMemoryImportPolicy {
            machine_policy_epoch: 0,
            ..policy
        };
        let saved = encoded;
        assert!(invalid.encode(&mut encoded).is_err());
        assert_eq!(encoded, saved);
        let mut high = encoded;
        high[2] = 1 << 32;
        assert!(BootMemoryImportPolicy::decode(&high).is_err());
    }

    #[cfg(feature = "c4-memory-import")]
    #[test]
    fn c4_policy_and_root_tampering_fail_closed() {
        let mut policy = fixture();
        policy[24] = 0;
        let digest = compute_transfer_digest(&policy);
        put_digest(&mut policy, TRANSFER_DIGEST_START, digest);
        assert_eq!(
            BootMemoryImportStreamView::parse(&policy),
            Err(BootMemoryImportStreamError::InvalidRecord)
        );

        let root_start = BOOT_MEMORY_IMPORT_HEADER_WORDS + BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS;
        let mut root = fixture();
        root[root_start + 16] = 5;
        let digest = compute_transfer_digest(&root);
        put_digest(&mut root, TRANSFER_DIGEST_START, digest);
        assert_eq!(
            BootMemoryImportStreamView::parse(&root),
            Err(BootMemoryImportStreamError::InvalidRecord)
        );
    }
}
