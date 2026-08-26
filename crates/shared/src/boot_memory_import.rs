//! Authority-free framing for the one-shot SYSTEM MM boot registry import.
//!
//! The stream is immutable data read through an exact `BootMemoryHandoff`; it is not a receipt,
//! capability or backing authority. Every field is an explicit little-endian `u64` word. Rust
//! layout, padding and enum discriminants never cross the boundary.

use crate::{
    boot_bundle::MAX_BOOT_ROOTS, boot_root::MAX_ROOT_IMAGE_MAPPINGS, kernel_abi::HandleType,
};

pub const BOOT_MEMORY_IMPORT_STREAM_MAGIC: u64 = u64::from_le_bytes(*b"SOSMMI1\0");
pub const BOOT_MEMORY_IMPORT_STREAM_REVISION: u32 = 1;
pub const BOOT_MEMORY_IMPORT_STREAM_FLAGS: u32 = 0;
pub const BOOT_MEMORY_IMPORT_TRANSFER_DOMAIN: &[u8] =
    b"ScriptOS Boot Memory Import Semantic Stream v1\0";

pub const BOOT_MEMORY_IMPORT_HEADER_WORDS: usize = 50;
pub const BOOT_MEMORY_IMPORT_RECORD_HEADER_WORDS: usize = 3;
pub const BOOT_MEMORY_IMPORT_ROOT_PAYLOAD_WORDS: usize = 66;
pub const BOOT_MEMORY_IMPORT_OBJECT_PAYLOAD_WORDS: usize = 52;
pub const BOOT_MEMORY_IMPORT_PAGE_PAYLOAD_WORDS: usize = 24;
pub const BOOT_MEMORY_IMPORT_CHUNK_WORDS: usize = 3;

const ROOT_RECORD_TAG: u64 = 1;
const OBJECT_RECORD_TAG: u64 = 2;
const PAGE_RECORD_TAG: u64 = 3;
const TRANSFER_DIGEST_START: usize = 18;
const TRANSFER_DIGEST_END: usize = 22;

const PAGE_BYTES: u64 = 4096;
const SUBJECT_BOOT_ROOT: u64 = 2;
const PAGER_BOOT_WIRED: u64 = 1;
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
    pub generation: u64,
    pub source_lease_epoch: u64,
    pub bundle_digest: [u8; 32],
    pub registry_digest: [u8; 32],
    pub transfer_digest: [u8; 32],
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
        if high_u32(words[4]) != 0
            || root_count == 0
            || root_count as usize > MAX_BOOT_ROOTS
            || object_count == 0
            || object_count as usize
                > (root_count as usize)
                    .checked_mul(MAX_ROOT_IMAGE_MAPPINGS)
                    .ok_or(BootMemoryImportStreamError::CapacityExceeded)?
            || resident_page_count == 0
            || words[5] == 0
            || words[6] == 0
            || words[48] != 0
            || words[49] != 0
        {
            return Err(BootMemoryImportStreamError::InvalidHeader);
        }

        let expected_words = expected_stream_words(
            root_count as usize,
            object_count as usize,
            resident_page_count as usize,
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

        let header = BootMemoryImportStreamHeader {
            logical_word_count,
            root_count,
            object_count,
            resident_page_count,
            generation: words[5],
            source_lease_epoch: words[6],
            bundle_digest,
            registry_digest,
            transfer_digest,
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

    fn validate_records(self) -> Result<(), BootMemoryImportStreamError> {
        validate_root_records(self)?;
        validate_object_records(self)?;
        validate_page_records(self)
    }
}

/// Bounded, sequential collector used by the wired SYSTEM MM bootstrap path.
///
/// The caller owns storage; this type neither allocates nor accepts an address from the kernel.
pub struct BootMemoryImportCollector<'a> {
    storage: &'a mut [u64],
    logical_word_count: usize,
    next_chunk: u64,
}

impl<'a> BootMemoryImportCollector<'a> {
    pub fn new(
        storage: &'a mut [u64],
        schema_revision: u32,
        logical_word_count: u64,
    ) -> Result<Self, BootMemoryImportStreamError> {
        if schema_revision != BOOT_MEMORY_IMPORT_STREAM_REVISION {
            return Err(BootMemoryImportStreamError::WrongRevision);
        }
        let logical_word_count = usize::try_from(logical_word_count)
            .map_err(|_| BootMemoryImportStreamError::CapacityExceeded)?;
        if logical_word_count < BOOT_MEMORY_IMPORT_HEADER_WORDS
            || logical_word_count > storage.len()
        {
            return Err(BootMemoryImportStreamError::CapacityExceeded);
        }
        storage[..logical_word_count].fill(0);
        Ok(Self {
            storage,
            logical_word_count,
            next_chunk: 0,
        })
    }

    pub const fn expected_chunk(self: &Self) -> u64 {
        self.next_chunk
    }

    pub fn push_chunk(
        &mut self,
        chunk_index: u64,
        words: [u64; BOOT_MEMORY_IMPORT_CHUNK_WORDS],
    ) -> Result<(), BootMemoryImportStreamError> {
        if chunk_index != self.next_chunk {
            return Err(BootMemoryImportStreamError::InvalidOrder);
        }
        let start = usize::try_from(chunk_index)
            .ok()
            .and_then(|index| index.checked_mul(BOOT_MEMORY_IMPORT_CHUNK_WORDS))
            .ok_or(BootMemoryImportStreamError::CapacityExceeded)?;
        if start >= self.logical_word_count {
            return Err(BootMemoryImportStreamError::InvalidOrder);
        }
        let remaining = self.logical_word_count - start;
        let copy = remaining.min(BOOT_MEMORY_IMPORT_CHUNK_WORDS);
        self.storage[start..start + copy].copy_from_slice(&words[..copy]);
        if words[copy..].iter().any(|word| *word != 0) {
            return Err(BootMemoryImportStreamError::NonZeroPadding);
        }
        self.next_chunk = self
            .next_chunk
            .checked_add(1)
            .ok_or(BootMemoryImportStreamError::CapacityExceeded)?;
        Ok(())
    }

    pub fn finish(self) -> Result<BootMemoryImportStreamView<'a>, BootMemoryImportStreamError> {
        let expected_chunks = self
            .logical_word_count
            .div_ceil(BOOT_MEMORY_IMPORT_CHUNK_WORDS);
        if usize::try_from(self.next_chunk).ok() != Some(expected_chunks) {
            return Err(BootMemoryImportStreamError::Truncated);
        }
        BootMemoryImportStreamView::parse(&self.storage[..self.logical_word_count])
    }
}

pub fn expected_stream_words(
    root_count: usize,
    object_count: usize,
    resident_page_count: usize,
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
    BOOT_MEMORY_IMPORT_HEADER_WORDS
        .checked_add(roots)?
        .checked_add(objects)?
        .checked_add(pages)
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

    pub fn finalize(self) -> [u8; 32] {
        *self.hasher.finalize().as_bytes()
    }
}

impl Default for BootMemoryImportTransferHasher {
    fn default() -> Self {
        Self::new()
    }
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

    validate_object_ref(words, 22, HandleType::Process)?;
    validate_object_ref(words, 24, HandleType::Thread)?;
    if words[26] == 0
        || words[27] == 0
        || digest_at(words, 28)? == [0; 32]
        || digest_at(words, 32)? == [0; 32]
        || !packed_identity_valid(words[36])
        || words[37] != generation
        || words[38] != generation
        || words[39] == 0
        || words[40] == 0
        || words[41] == 0
        || words[44] == 0
        || words[45] == 0
    {
        return Err(BootMemoryImportStreamError::InvalidIdentity);
    }
    validate_object_ref(words, 42, HandleType::Process)?;
    validate_object_ref(words, 46, HandleType::BootMemoryHandoff)?;
    if words[22..24] != words[42..44]
        || root_count == 0
        || generation == 0
        || source_lease_epoch == 0
    {
        return Err(BootMemoryImportStreamError::InvalidIdentity);
    }
    Ok(())
}

fn validate_root_records(
    view: BootMemoryImportStreamView<'_>,
) -> Result<(), BootMemoryImportStreamError> {
    let mut next_object_slot = 0u32;
    let mm_process = &view.words[22..24];
    let mm_thread = &view.words[24..26];
    let mm_lifecycle = view.words[27];
    let mm_as = view.words[36];
    let mut found_mm_start = false;
    for index in 0..view.header.root_count as usize {
        let record = view
            .root_payload(index)
            .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
        if low_u32(record[0]) != index as u32 || high_u32(record[0]) != 0 || record[1] == 0 {
            return Err(BootMemoryImportStreamError::InvalidOrder);
        }
        validate_object_ref(record, 2, HandleType::Process)?;
        validate_object_ref(record, 4, HandleType::Thread)?;
        if !packed_identity_valid(record[6])
            || record[7] == 0
            || record[8] != view.header.generation
            || record[9] != record[1]
            || record[10] == 0
            || record[11] == 0
        {
            return Err(BootMemoryImportStreamError::InvalidIdentity);
        }
        validate_object_ref(record, 12, HandleType::Process)?;
        if record[2..4] != record[12..14]
            || digest_at(record, 14)? == [0; 32]
            || record[18] != view.header.generation
            || record[19] == 0
            || record[20] == 0
            || digest_at(record, 21)? == [0; 32]
            || record[25] != PAGER_BOOT_WIRED
            || record[26] != view.header.generation
            || record[27] != record[1]
            || high_u32(record[28]) != 0
            || low_u32(record[28]) == 0
            || low_u32(record[32]) == 0
            || digest_at(record, 33)? == [0; 32]
            || digest_at(record, 37)? == [0; 32]
            || record[41] == 0
            || record[49] != record[19]
            || record[56] == 0
            || record[57] == 0
            || record[62..].iter().any(|word| *word != 0)
        {
            return Err(BootMemoryImportStreamError::InvalidRecord);
        }
        validate_object_ref(record, 47, HandleType::LaunchAuthority)?;
        validate_object_ref(record, 50, HandleType::StartPermit)?;
        if digest_at(record, 52)? == [0; 32] || digest_at(record, 58)? == [0; 32] {
            return Err(BootMemoryImportStreamError::InvalidDigest);
        }
        let first_object_slot = low_u32(record[42]);
        let object_count = high_u32(record[42]);
        if object_count == 0
            || object_count as usize > MAX_ROOT_IMAGE_MAPPINGS
            || first_object_slot != next_object_slot
            || digest_at(record, 43)? == [0; 32]
        {
            return Err(BootMemoryImportStreamError::InvalidOrder);
        }
        next_object_slot = next_object_slot
            .checked_add(object_count)
            .ok_or(BootMemoryImportStreamError::CapacityExceeded)?;

        if record[2..4] == *mm_process
            && record[4..6] == *mm_thread
            && record[6] == mm_as
            && record[7] == mm_lifecycle
        {
            if found_mm_start {
                return Err(BootMemoryImportStreamError::InvalidIdentity);
            }
            found_mm_start = true;
        }
    }
    if next_object_slot != view.header.object_count || !found_mm_start {
        return Err(BootMemoryImportStreamError::InvalidOrder);
    }
    Ok(())
}

fn validate_object_records(
    view: BootMemoryImportStreamView<'_>,
) -> Result<(), BootMemoryImportStreamError> {
    let mut previous = None;
    for index in 0..view.header.object_count as usize {
        let record = view
            .object_payload(index)
            .ok_or(BootMemoryImportStreamError::InvalidRecord)?;
        let root_index = low_u32(record[1]);
        let mapping_index = high_u32(record[1]);
        if record[0] != view.header.generation
            || root_index >= view.header.root_count
            || mapping_index as usize >= MAX_ROOT_IMAGE_MAPPINGS
            || previous.is_some_and(|pair| pair >= (root_index, mapping_index))
            || !packed_identity_valid(record[2])
            || record[3] == 0
            || record[4] == 0
            || record[5] == 0
            || record[6] == 0
        {
            return Err(BootMemoryImportStreamError::InvalidOrder);
        }
        previous = Some((root_index, mapping_index));
        let role = root_role(view, root_index as usize)?;
        validate_charge_owner(record, 7, view.header.generation, role, record[6])?;

        let kind = record[12] & 0xff;
        let share = (record[12] >> 8) & 0xff;
        let permissions = (record[12] >> 16) & 0x7;
        if record[12] >> 19 != 0
            || kind > 3
            || share > 2
            || permissions == 0
            || permissions & 0b110 == 0b110
            || record[13] == 0
            || record[14] == 0
            || record[15] == 0
            || record[14] & (PAGE_BYTES - 1) != 0
            || record[15] & (PAGE_BYTES - 1) != 0
            || record[13] != record[15] / PAGE_BYTES
            || record[16] != 0 && !record[16].is_power_of_two()
            || record[17] & (PAGE_BYTES - 1) != 0
            || record[18] & (PAGE_BYTES - 1) != 0
        {
            return Err(BootMemoryImportStreamError::InvalidRecord);
        }
        validate_memory_source(record)?;

        if record[26] != record[3]
            || record[27] != record[4]
            || record[28] != record[2]
            || record[29] != 0
            || record[30] != (kind | (share << 8))
            || record[31] != record[5]
            || record[32] != record[6]
        {
            return Err(BootMemoryImportStreamError::InvalidRecord);
        }
        validate_charge_owner(record, 33, view.header.generation, role, record[6])?;
        let mapping_permissions = record[38] & 0xf;
        let population = (record[38] >> 8) & 0xff;
        if record[38] >> 16 != 0
            || mapping_permissions & 0x7 != permissions
            || population > POPULATION_DOWNWARD_STACK
            || (population == POPULATION_FULLY_MAPPED && record[41] != 0)
            || (population == POPULATION_DOWNWARD_STACK
                && (record[41] == 0
                    || record[41] > record[40]
                    || record[41] & (PAGE_BYTES - 1) != 0))
            || record[39] != record[14]
            || record[40] != record[15]
            || record[42] != record[16]
            || record[43] != record[17]
            || record[44] != record[18]
            || !packed_identity_valid(record[45])
            || record[46..].iter().any(|word| *word != 0)
        {
            return Err(BootMemoryImportStreamError::InvalidRecord);
        }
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
        if root_index >= view.header.root_count
            || mapping_index as usize >= MAX_ROOT_IMAGE_MAPPINGS
            || previous.is_some_and(|prior| prior >= key)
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
    }
    Ok(())
}

fn validate_memory_source(record: &[u64]) -> Result<(), BootMemoryImportStreamError> {
    match record[19] {
        MEMORY_SOURCE_ZERO => {
            if record[20..26].iter().any(|word| *word != 0) {
                return Err(BootMemoryImportStreamError::NonZeroReserved);
            }
        }
        MEMORY_SOURCE_ROOT_IMAGE => {
            if digest_at(record, 20)? == [0; 32] || record[25] == 0 {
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

fn validate_object_ref(
    words: &[u64],
    start: usize,
    expected: HandleType,
) -> Result<(), BootMemoryImportStreamError> {
    if words.get(start).copied() != Some(expected as u64)
        || !words
            .get(start + 1)
            .copied()
            .is_some_and(packed_identity_valid)
    {
        return Err(BootMemoryImportStreamError::InvalidIdentity);
    }
    Ok(())
}

const fn packed_identity_valid(word: u64) -> bool {
    low_u32(word) != u32::MAX && high_u32(word) != 0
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

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    fn fixture() -> std::vec::Vec<u64> {
        let logical_words = expected_stream_words(1, 1, 1).unwrap();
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
        put_object_ref(&mut words, 22, HandleType::Process, 1, 1);
        put_object_ref(&mut words, 24, HandleType::Thread, 2, 1);
        words[26] = 41;
        words[27] = 42;
        put_digest(&mut words, 28, [0x44; 32]);
        put_digest(&mut words, 32, [0x45; 32]);
        words[36] = pack(3, 1);
        words[37] = 7;
        words[38] = 7;
        words[39] = 2;
        words[40] = 3;
        words[41] = 4;
        put_object_ref(&mut words, 42, HandleType::Process, 1, 1);
        words[44] = 3;
        words[45] = 5;
        put_object_ref(&mut words, 46, HandleType::BootMemoryHandoff, 6, 1);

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
        put_object_ref(root, 2, HandleType::Process, 1, 1);
        put_object_ref(root, 4, HandleType::Thread, 2, 1);
        root[6] = pack(3, 1);
        root[7] = 42;
        root[8] = 7;
        root[9] = 2;
        root[10] = 3;
        root[11] = 4;
        put_object_ref(root, 12, HandleType::Process, 1, 1);
        put_digest(root, 14, [0x61; 32]);
        root[18] = 7;
        root[19] = 41;
        root[20] = 8;
        put_digest(root, 21, [0x62; 32]);
        root[25] = PAGER_BOOT_WIRED;
        root[26] = 7;
        root[27] = 2;
        root[28] = 1;
        root[29] = 1;
        root[30] = pack(0, 128);
        root[31] = 0;
        root[32] = pack(1, 1);
        put_digest(root, 33, [0x63; 32]);
        put_digest(root, 37, [0x64; 32]);
        root[41] = 1;
        root[42] = pack(0, 1);
        put_digest(root, 43, [0x65; 32]);
        put_object_ref(root, 47, HandleType::LaunchAuthority, 7, 1);
        root[49] = 41;
        put_object_ref(root, 50, HandleType::StartPermit, 8, 1);
        put_digest(root, 52, [0x66; 32]);
        root[56] = 1;
        root[57] = 1;
        put_digest(root, 58, [0x67; 32]);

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

    fn put_object_ref(
        words: &mut [u64],
        start: usize,
        kind: HandleType,
        slot: u32,
        generation: u32,
    ) {
        words[start] = kind as u64;
        words[start + 1] = pack(slot, generation);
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
    fn canonical_stream_is_exact_and_indexable() {
        let words = fixture();
        let view = BootMemoryImportStreamView::parse(&words).unwrap();
        assert_eq!(view.header().root_count, 1);
        assert_eq!(view.header().object_count, 1);
        assert_eq!(view.header().resident_page_count, 1);
        assert_eq!(view.root_payload(0).unwrap()[1], 2);
        assert_eq!(view.object_payload(0).unwrap()[14], 0x4000);
        assert_eq!(view.page_payload(0).unwrap()[2], 0x4000);
        assert_eq!(view.root_payload(1), None);
    }

    #[test]
    fn collector_is_sequential_bounded_and_checks_tail_padding() {
        let words = fixture();
        let mut storage = std::vec![0u64; words.len() + 3];
        let mut collector = BootMemoryImportCollector::new(
            &mut storage,
            BOOT_MEMORY_IMPORT_STREAM_REVISION,
            words.len() as u64,
        )
        .unwrap();
        for (index, chunk) in words.chunks(BOOT_MEMORY_IMPORT_CHUNK_WORDS).enumerate() {
            let mut exact = [0u64; BOOT_MEMORY_IMPORT_CHUNK_WORDS];
            exact[..chunk.len()].copy_from_slice(chunk);
            collector.push_chunk(index as u64, exact).unwrap();
        }
        assert_eq!(collector.finish().unwrap().words(), words);

        let padding_logical_words = BOOT_MEMORY_IMPORT_HEADER_WORDS + 8;
        let mut storage = std::vec![0u64; padding_logical_words];
        let mut collector = BootMemoryImportCollector::new(
            &mut storage,
            BOOT_MEMORY_IMPORT_STREAM_REVISION,
            padding_logical_words as u64,
        )
        .unwrap();
        assert_eq!(
            collector.push_chunk(1, [0; 3]),
            Err(BootMemoryImportStreamError::InvalidOrder)
        );
        let final_chunk = (padding_logical_words - 1) / BOOT_MEMORY_IMPORT_CHUNK_WORDS;
        for index in 0..final_chunk {
            collector.push_chunk(index as u64, [0; 3]).unwrap();
        }
        let mut tail = [0u64; 3];
        tail[2] = 9;
        assert_eq!(
            collector.push_chunk(final_chunk as u64, tail),
            Err(BootMemoryImportStreamError::NonZeroPadding)
        );
    }

    #[test]
    fn digest_reserved_order_and_semantics_fail_closed() {
        let baseline = fixture();
        for mutate in [
            |words: &mut [u64]| words[48] = 1,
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
}
