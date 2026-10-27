//! Authority-free persistent raw-store v1 mount-admission format core.
//!
//! This module validates namespace geometry, anchors, tree pages and selected transactions. It
//! performs no I/O, selects no device, authenticates no caller and publishes no mount or service
//! authority. Its final admitted-generation owner retains the exact physical ledger as input to
//! later BootSession COW authoring; neither the owner nor its copied closure is a capability.

use crate::boot_control::crc32c;

pub const RAW_STORE_FORMAT_VERSION: u16 = 1;
/// Revision of the hard operation-id/generation relation enforced by admission, authoring and
/// durable Receipt validation. This is a runtime policy revision, not an on-disk format version.
pub const RAW_STORE_OPERATION_ID_POLICY_REVISION: u32 = 1;
pub const RAW_STORE_PAGE_BYTES: usize = 4096;
pub const RAW_STORE_SEGMENT_BYTES: u64 = 1024 * 1024;
pub const RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES: u64 = 256 * 1024;
pub const RAW_STORE_MAX_TRANSFER_BYTES: u64 = 64 * 1024;
pub const RAW_STORE_INTERNAL_CLAIM_DOMAIN_BIT: u64 = 1 << 63;
/// Current authority-free physical-ledger scratch bytes per committed segment. This is a SYSTEM
/// root package mechanism value, not an on-disk field or format capacity limit.
pub const RAW_STORE_SEGMENT_PAGE_LEDGER_BYTES: usize = 312;
pub const RAW_STORE_MINIMUM_CAPACITY_BYTES: u64 = 16 * 1024 * 1024;
pub const RAW_STORE_ANCHOR_A_OFFSET: u64 = 0;
pub const RAW_STORE_ANCHOR_B_OFFSET: u64 = RAW_STORE_PAGE_BYTES as u64;
pub const RAW_STORE_RESERVED_PREFIX_OFFSET: u64 = 2 * RAW_STORE_PAGE_BYTES as u64;
pub const RAW_STORE_ARENA_OFFSET: u64 = RAW_STORE_SEGMENT_BYTES;

#[cfg(feature = "raw-store-format")]
const fn raw_store_fresh_operation_id_is_valid(operation_id: u64, anchor_generation: u64) -> bool {
    if operation_id == 0 || operation_id == u64::MAX || anchor_generation == 0 {
        return false;
    }
    match anchor_generation.checked_add(1) {
        Some(next_generation) => next_generation != u64::MAX && operation_id <= next_generation,
        None => false,
    }
}

#[cfg(feature = "raw-store-format")]
const fn raw_store_operation_id_is_classifiable(operation_id: u64, anchor_generation: u64) -> bool {
    if operation_id == 0
        || operation_id == u64::MAX
        || anchor_generation == 0
        || anchor_generation == u64::MAX
    {
        return false;
    }
    operation_id <= anchor_generation
        || raw_store_fresh_operation_id_is_valid(operation_id, anchor_generation)
}

#[cfg(feature = "raw-store-format")]
fn require_fresh_operation_id(
    operation_id: u64,
    anchor_generation: u64,
) -> Result<(), RawStoreFormatError> {
    if raw_store_fresh_operation_id_is_valid(operation_id, anchor_generation) {
        Ok(())
    } else if anchor_generation == u64::MAX - 1
        && raw_store_operation_id_is_classifiable(operation_id, anchor_generation)
    {
        Err(RawStoreFormatError::GenerationExhausted)
    } else {
        Err(RawStoreFormatError::InvalidGeneration)
    }
}

/// Persistent caller-visible store domain. The high bit is reserved for the corresponding
/// internal object-claim namespace and can never be minted as a caller domain.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RawStoreDomainId(u64);

impl RawStoreDomainId {
    pub const fn new(raw: u64) -> Option<Self> {
        if raw == 0 || raw & RAW_STORE_INTERNAL_CLAIM_DOMAIN_BIT != 0 {
            None
        } else {
            Some(Self(raw))
        }
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub const fn claim_tree_domain_raw(self) -> u64 {
        self.0 | RAW_STORE_INTERNAL_CLAIM_DOMAIN_BIT
    }

    pub const fn from_claim_tree_domain(raw: u64) -> Option<Self> {
        if raw & RAW_STORE_INTERNAL_CLAIM_DOMAIN_BIT == 0 {
            None
        } else {
            Self::new(raw & !RAW_STORE_INTERNAL_CLAIM_DOMAIN_BIT)
        }
    }
}

/// Logical charge for one distinct object claim. Physical deduplication does not change it.
pub const fn raw_store_logical_object_charge(payload_bytes: u64) -> Option<u64> {
    if payload_bytes > RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES {
        return None;
    }
    let payload_pages = if payload_bytes == 0 {
        1
    } else {
        match payload_bytes.checked_add(RAW_STORE_PAGE_BYTES as u64 - 1) {
            Some(rounded) => rounded / RAW_STORE_PAGE_BYTES as u64,
            None => return None,
        }
    };
    match payload_pages.checked_add(1) {
        Some(record_pages) => record_pages.checked_mul(RAW_STORE_PAGE_BYTES as u64),
        None => None,
    }
}

const RAW_STORE_ANCHOR_MAGIC: [u8; 8] = *b"SOSRST01";
const RAW_STORE_ANCHOR_HEADER_BYTES: u16 = 320;
const RAW_STORE_ANCHOR_CRC_OFFSET: usize = 4080;
const RAW_STORE_ANCHOR_MARKER_OFFSET: usize = 4088;
const RAW_STORE_ANCHOR_COMMIT_MARKER: [u8; 8] = *b"SOSRCM1!";
const RAW_STORE_FLAG_OPEN: u32 = 1 << 0;
const RAW_STORE_FLAG_RECOVERED_OPEN: u32 = 1 << 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreFormatError {
    InvalidLogicalBlockBytes,
    CapacityOverflow,
    LiveCapacityTooSmall,
    WrongPageLength,
    InvalidMagic,
    UnsupportedVersion(u16),
    InvalidHeader,
    UnknownFlags,
    InvalidSession,
    ZeroStoreId,
    InvalidGeneration,
    GenerationExhausted,
    InvalidCommittedCapacity,
    InvalidAllocationCursor,
    InvalidTransaction,
    InvalidRoot,
    InvalidChargedBytes,
    NonZeroReserved,
    InvalidChecksum,
    InvalidCommitMarker,
    ReservedPrefixOutOfOrder,
    ReservedPrefixRange,
    NonZeroReservedPrefix,
    IncompleteReservedPrefix,
    InvalidPageKind,
    InvalidPageLevel,
    InvalidPageEntryCount,
    InvalidPagePayload,
    InvalidPageDigest,
    InvalidEntryKey,
    InvalidEntryValue,
    TreeWalkWrongState,
    TreeWalkOutOfOrder,
    TreeWalkCapacity,
    TreeWalkRange,
    IncompleteTree,
    TreeLookupWrongState,
    TreeLookupOutOfOrder,
    TreeLookupNotFound,
    InvalidOperationKind,
    InvalidAnchorBinding,
    InvalidWriteSet,
    WriteSetOutOfOrder,
    IncompleteWriteSet,
    InvalidObjectHeader,
    InvalidObjectPayload,
    ObjectPageOutOfOrder,
    IncompleteObject,
    InvalidSegmentHeader,
    AllocationWrongState,
    AllocationIndexMismatch,
    AllocationHeaderMismatch,
    AllocationChargeMismatch,
    AllocationScratchMismatch,
    PhysicalPageClaimMismatch,
    PhysicalPageClaimDuplicate,
    IncompletePhysicalPageClaims,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreAnchorSelectionError {
    BothInvalid,
    AmbiguousGeneration,
    DivergentHistory,
    GeometryMismatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreSessionState {
    Closed,
    Open,
    RecoveredOpen,
}

impl RawStoreSessionState {
    const fn flags(self) -> u32 {
        match self {
            Self::Closed => 0,
            Self::Open => RAW_STORE_FLAG_OPEN,
            Self::RecoveredOpen => RAW_STORE_FLAG_RECOVERED_OPEN,
        }
    }

    fn from_flags(flags: u32) -> Result<Self, RawStoreFormatError> {
        match flags {
            0 => Ok(Self::Closed),
            RAW_STORE_FLAG_OPEN => Ok(Self::Open),
            RAW_STORE_FLAG_RECOVERED_OPEN => Ok(Self::RecoveredOpen),
            value if value & !(RAW_STORE_FLAG_OPEN | RAW_STORE_FLAG_RECOVERED_OPEN) != 0 => {
                Err(RawStoreFormatError::UnknownFlags)
            }
            _ => Err(RawStoreFormatError::InvalidSession),
        }
    }
}

/// Checked live normal-namespace geometry returned by the typed block provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreGeometry {
    logical_block_bytes: u32,
    live_capacity_bytes: u64,
}

impl RawStoreGeometry {
    pub fn from_blocks(
        capacity_blocks: u64,
        logical_block_bytes: u32,
    ) -> Result<Self, RawStoreFormatError> {
        if !logical_block_bytes_is_supported(logical_block_bytes) {
            return Err(RawStoreFormatError::InvalidLogicalBlockBytes);
        }
        let live_capacity_bytes = capacity_blocks
            .checked_mul(u64::from(logical_block_bytes))
            .ok_or(RawStoreFormatError::CapacityOverflow)?;
        if live_capacity_bytes < RAW_STORE_MINIMUM_CAPACITY_BYTES {
            return Err(RawStoreFormatError::LiveCapacityTooSmall);
        }
        Ok(Self {
            logical_block_bytes,
            live_capacity_bytes,
        })
    }

    pub const fn logical_block_bytes(self) -> u32 {
        self.logical_block_bytes
    }

    pub const fn live_capacity_bytes(self) -> u64 {
        self.live_capacity_bytes
    }

    /// Largest segment-aligned capacity that an anchor may commit without claiming a live tail.
    pub const fn maximum_committed_capacity_bytes(self) -> u64 {
        self.live_capacity_bytes / RAW_STORE_SEGMENT_BYTES * RAW_STORE_SEGMENT_BYTES
    }
}

/// Complete canonical contents of one valid raw-store v1 anchor page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreAnchor {
    pub logical_block_bytes: u32,
    pub session_state: RawStoreSessionState,
    pub store_id: [u8; 32],
    pub anchor_generation: u64,
    pub session_sequence: u64,
    pub clean_session_sequence: u64,
    pub unclean_recovery_count: u64,
    pub committed_capacity_bytes: u64,
    pub allocation_cursor: u64,
    pub last_transaction_offset: u64,
    pub last_transaction_digest: [u8; 32],
    pub allocation_root_offset: u64,
    pub allocation_root_digest: [u8; 32],
    pub object_root_offset: u64,
    pub object_root_digest: [u8; 32],
    pub ref_root_offset: u64,
    pub ref_root_digest: [u8; 32],
    pub receipt_root_offset: u64,
    pub receipt_root_digest: [u8; 32],
    pub charged_bytes: u64,
}

impl RawStoreAnchor {
    /// Bytes still available to the monotonic page allocator, excluding future segment headers.
    /// This is physical write capacity, not live or domain-charged space.
    pub const fn remaining_allocatable_bytes(self) -> Option<u64> {
        let capacity = self.committed_capacity_bytes;
        let cursor = self.allocation_cursor;
        if capacity < RAW_STORE_MINIMUM_CAPACITY_BYTES
            || capacity % RAW_STORE_SEGMENT_BYTES != 0
            || cursor < RAW_STORE_ARENA_OFFSET
            || cursor > capacity
            || cursor % RAW_STORE_PAGE_BYTES as u64 != 0
            || cursor < capacity && cursor % RAW_STORE_SEGMENT_BYTES == 0
        {
            return None;
        }
        if cursor == capacity {
            return Some(0);
        }
        let future_headers =
            capacity / RAW_STORE_SEGMENT_BYTES - cursor / RAW_STORE_SEGMENT_BYTES - 1;
        Some(capacity - cursor - future_headers * RAW_STORE_PAGE_BYTES as u64)
    }

    pub fn parse(page: &[u8], geometry: RawStoreGeometry) -> Result<Self, RawStoreFormatError> {
        let anchor = Self::parse_intrinsic(page)?;
        anchor.validate_geometry(geometry)?;
        Ok(anchor)
    }

    fn parse_intrinsic(page: &[u8]) -> Result<Self, RawStoreFormatError> {
        if page.len() != RAW_STORE_PAGE_BYTES {
            return Err(RawStoreFormatError::WrongPageLength);
        }
        if page[..8] != RAW_STORE_ANCHOR_MAGIC {
            return Err(RawStoreFormatError::InvalidMagic);
        }
        let version = read_u16(page, 8);
        if version != RAW_STORE_FORMAT_VERSION {
            return Err(RawStoreFormatError::UnsupportedVersion(version));
        }
        if read_u16(page, 10) != RAW_STORE_ANCHOR_HEADER_BYTES
            || read_u32(page, 12) != RAW_STORE_PAGE_BYTES as u32
        {
            return Err(RawStoreFormatError::InvalidHeader);
        }
        if page[312..RAW_STORE_ANCHOR_CRC_OFFSET]
            .iter()
            .any(|byte| *byte != 0)
            || page[4084..RAW_STORE_ANCHOR_MARKER_OFFSET]
                .iter()
                .any(|byte| *byte != 0)
        {
            return Err(RawStoreFormatError::NonZeroReserved);
        }
        if page[RAW_STORE_ANCHOR_MARKER_OFFSET..] != RAW_STORE_ANCHOR_COMMIT_MARKER {
            return Err(RawStoreFormatError::InvalidCommitMarker);
        }
        if crc32c(&page[..RAW_STORE_ANCHOR_CRC_OFFSET])
            != read_u32(page, RAW_STORE_ANCHOR_CRC_OFFSET)
        {
            return Err(RawStoreFormatError::InvalidChecksum);
        }

        let anchor = Self {
            logical_block_bytes: read_u32(page, 16),
            session_state: RawStoreSessionState::from_flags(read_u32(page, 20))?,
            store_id: read_array(page, 24),
            anchor_generation: read_u64(page, 56),
            session_sequence: read_u64(page, 64),
            clean_session_sequence: read_u64(page, 72),
            unclean_recovery_count: read_u64(page, 80),
            committed_capacity_bytes: read_u64(page, 88),
            allocation_cursor: read_u64(page, 96),
            last_transaction_offset: read_u64(page, 104),
            last_transaction_digest: read_array(page, 112),
            allocation_root_offset: read_u64(page, 144),
            allocation_root_digest: read_array(page, 152),
            object_root_offset: read_u64(page, 184),
            object_root_digest: read_array(page, 192),
            ref_root_offset: read_u64(page, 224),
            ref_root_digest: read_array(page, 232),
            receipt_root_offset: read_u64(page, 264),
            receipt_root_digest: read_array(page, 272),
            charged_bytes: read_u64(page, 304),
        };
        anchor.validate_intrinsic()?;
        Ok(anchor)
    }

    pub fn encode(self) -> Result<[u8; RAW_STORE_PAGE_BYTES], RawStoreFormatError> {
        let mut page = [0u8; RAW_STORE_PAGE_BYTES];
        self.encode_into(&mut page)?;
        Ok(page)
    }

    /// Encode into caller-owned storage; no full page is carried through the return ABI.
    pub fn encode_into(
        self,
        page: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        self.validate_intrinsic()?;
        page.fill(0);
        page[..8].copy_from_slice(&RAW_STORE_ANCHOR_MAGIC);
        put_u16(page, 8, RAW_STORE_FORMAT_VERSION);
        put_u16(page, 10, RAW_STORE_ANCHOR_HEADER_BYTES);
        put_u32(page, 12, RAW_STORE_PAGE_BYTES as u32);
        put_u32(page, 16, self.logical_block_bytes);
        put_u32(page, 20, self.session_state.flags());
        page[24..56].copy_from_slice(&self.store_id);
        put_u64(page, 56, self.anchor_generation);
        put_u64(page, 64, self.session_sequence);
        put_u64(page, 72, self.clean_session_sequence);
        put_u64(page, 80, self.unclean_recovery_count);
        put_u64(page, 88, self.committed_capacity_bytes);
        put_u64(page, 96, self.allocation_cursor);
        put_u64(page, 104, self.last_transaction_offset);
        page[112..144].copy_from_slice(&self.last_transaction_digest);
        put_u64(page, 144, self.allocation_root_offset);
        page[152..184].copy_from_slice(&self.allocation_root_digest);
        put_u64(page, 184, self.object_root_offset);
        page[192..224].copy_from_slice(&self.object_root_digest);
        put_u64(page, 224, self.ref_root_offset);
        page[232..264].copy_from_slice(&self.ref_root_digest);
        put_u64(page, 264, self.receipt_root_offset);
        page[272..304].copy_from_slice(&self.receipt_root_digest);
        put_u64(page, 304, self.charged_bytes);
        let crc = crc32c(&page[..RAW_STORE_ANCHOR_CRC_OFFSET]);
        put_u32(page, RAW_STORE_ANCHOR_CRC_OFFSET, crc);
        page[RAW_STORE_ANCHOR_MARKER_OFFSET..].copy_from_slice(&RAW_STORE_ANCHOR_COMMIT_MARKER);
        Ok(())
    }

    fn validate_intrinsic(self) -> Result<(), RawStoreFormatError> {
        if !logical_block_bytes_is_supported(self.logical_block_bytes) {
            return Err(RawStoreFormatError::InvalidLogicalBlockBytes);
        }
        if digest_is_zero(&self.store_id) {
            return Err(RawStoreFormatError::ZeroStoreId);
        }
        if self.anchor_generation == 0 || self.anchor_generation == u64::MAX {
            return Err(RawStoreFormatError::InvalidGeneration);
        }
        validate_session_facts(
            self.session_state,
            self.session_sequence,
            self.clean_session_sequence,
            self.unclean_recovery_count,
        )?;
        validate_capacity_facts(
            self.committed_capacity_bytes,
            self.allocation_cursor,
            self.charged_bytes,
        )?;
        if !offset_digest_pair_is_valid(
            self.last_transaction_offset,
            self.last_transaction_digest,
            self.committed_capacity_bytes,
            true,
        ) {
            return Err(RawStoreFormatError::InvalidTransaction);
        }
        if self.last_transaction_offset == 0
            && (self.anchor_generation != 1
                || self.session_state != RawStoreSessionState::Closed
                || self.session_sequence != 0
                || self.clean_session_sequence != 0
                || self.unclean_recovery_count != 0
                || self.object_root_offset != 0
                || self.ref_root_offset != 0
                || self.receipt_root_offset != 0)
        {
            return Err(RawStoreFormatError::InvalidTransaction);
        }
        if !offset_digest_pair_is_valid(
            self.allocation_root_offset,
            self.allocation_root_digest,
            self.committed_capacity_bytes,
            false,
        ) || !offset_digest_pair_is_valid(
            self.object_root_offset,
            self.object_root_digest,
            self.committed_capacity_bytes,
            true,
        ) || !offset_digest_pair_is_valid(
            self.ref_root_offset,
            self.ref_root_digest,
            self.committed_capacity_bytes,
            true,
        ) || !offset_digest_pair_is_valid(
            self.receipt_root_offset,
            self.receipt_root_digest,
            self.committed_capacity_bytes,
            true,
        ) {
            return Err(RawStoreFormatError::InvalidRoot);
        }
        Ok(())
    }

    fn validate_geometry(self, geometry: RawStoreGeometry) -> Result<(), RawStoreFormatError> {
        if self.logical_block_bytes != geometry.logical_block_bytes() {
            return Err(RawStoreFormatError::InvalidLogicalBlockBytes);
        }
        if self.committed_capacity_bytes > geometry.live_capacity_bytes() {
            return Err(RawStoreFormatError::InvalidCommittedCapacity);
        }
        Ok(())
    }
}

/// Result of strict A/B selection. The index is required to choose the opposite anchor for the
/// next transaction; it grants no permission to write it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreAnchorSelection {
    active_index: u8,
    anchor: RawStoreAnchor,
}

impl RawStoreAnchorSelection {
    pub const fn active_index(self) -> u8 {
        self.active_index
    }

    pub const fn inactive_index(self) -> u8 {
        self.active_index ^ 1
    }

    pub const fn anchor(self) -> RawStoreAnchor {
        self.anchor
    }
}

pub fn select_newest_anchor(
    first: &[u8],
    second: &[u8],
    geometry: RawStoreGeometry,
) -> Result<RawStoreAnchorSelection, RawStoreAnchorSelectionError> {
    let left = RawStoreAnchor::parse_intrinsic(first).ok();
    let right = RawStoreAnchor::parse_intrinsic(second).ok();
    let selection = match (left, right) {
        (None, None) => Err(RawStoreAnchorSelectionError::BothInvalid),
        (Some(anchor), None) => Ok(RawStoreAnchorSelection {
            active_index: 0,
            anchor,
        }),
        (None, Some(anchor)) => Ok(RawStoreAnchorSelection {
            active_index: 1,
            anchor,
        }),
        (Some(left), Some(right)) => {
            if left.store_id != right.store_id
                || left.logical_block_bytes != right.logical_block_bytes
            {
                return Err(RawStoreAnchorSelectionError::DivergentHistory);
            }
            let (active_index, newest, older) =
                match left.anchor_generation.cmp(&right.anchor_generation) {
                    core::cmp::Ordering::Greater => (0, left, right),
                    core::cmp::Ordering::Less => (1, right, left),
                    core::cmp::Ordering::Equal => {
                        return Err(RawStoreAnchorSelectionError::AmbiguousGeneration);
                    }
                };
            if newest.committed_capacity_bytes < older.committed_capacity_bytes
                || newest.session_sequence < older.session_sequence
                || newest.clean_session_sequence < older.clean_session_sequence
                || newest.unclean_recovery_count < older.unclean_recovery_count
            {
                return Err(RawStoreAnchorSelectionError::DivergentHistory);
            }
            Ok(RawStoreAnchorSelection {
                active_index,
                anchor: newest,
            })
        }
    }?;
    selection
        .anchor
        .validate_geometry(geometry)
        .map_err(|_| RawStoreAnchorSelectionError::GeometryMismatch)?;
    Ok(selection)
}

/// Streaming proof that the complete `[8192, 1 MiB)` reserved prefix was observed exactly once
/// in increasing absolute-offset order and contained only zero bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreReservedPrefixVerifier {
    next_offset: u64,
}

impl RawStoreReservedPrefixVerifier {
    pub const fn new() -> Self {
        Self {
            next_offset: RAW_STORE_RESERVED_PREFIX_OFFSET,
        }
    }

    pub fn observe(
        &mut self,
        absolute_offset: u64,
        bytes: &[u8],
    ) -> Result<(), RawStoreFormatError> {
        if absolute_offset != self.next_offset {
            return Err(RawStoreFormatError::ReservedPrefixOutOfOrder);
        }
        if bytes.is_empty() {
            return Err(RawStoreFormatError::ReservedPrefixRange);
        }
        let end = absolute_offset
            .checked_add(bytes.len() as u64)
            .ok_or(RawStoreFormatError::ReservedPrefixRange)?;
        if end > RAW_STORE_ARENA_OFFSET {
            return Err(RawStoreFormatError::ReservedPrefixRange);
        }
        if bytes.iter().any(|byte| *byte != 0) {
            return Err(RawStoreFormatError::NonZeroReservedPrefix);
        }
        self.next_offset = end;
        Ok(())
    }

    pub const fn finish(self) -> Result<(), RawStoreFormatError> {
        if self.next_offset == RAW_STORE_ARENA_OFFSET {
            Ok(())
        } else {
            Err(RawStoreFormatError::IncompleteReservedPrefix)
        }
    }
}

impl Default for RawStoreReservedPrefixVerifier {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "raw-store-format")]
pub const RAW_STORE_PAGE_DIGEST_DOMAIN: &[u8] = b"ScriptOS RawStore Page v1\0";
pub const RAW_STORE_TREE_HEADER_BYTES: usize = 96;
pub const RAW_STORE_PAGE_DIGEST_OFFSET: usize = RAW_STORE_PAGE_BYTES - 32;
#[cfg(feature = "raw-store-format")]
pub const RAW_STORE_TREE_WALK_MAX_PENDING: usize = 337;
#[cfg(feature = "raw-store-format")]
pub const RAW_STORE_TRANSACTION_HEADER_BYTES: usize = 624;
#[cfg(feature = "raw-store-format")]
pub const RAW_STORE_OBJECT_HEADER_BYTES: usize = 2144;
#[cfg(feature = "raw-store-format")]
pub const RAW_STORE_SEGMENT_HEADER_BYTES: usize = 96;
pub const RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES: usize =
    (RAW_STORE_PAGE_DIGEST_OFFSET - RAW_STORE_TREE_HEADER_BYTES) / 96;
pub const RAW_STORE_TREE_INTERNAL_MAX_ENTRIES: usize =
    (RAW_STORE_PAGE_DIGEST_OFFSET - RAW_STORE_TREE_HEADER_BYTES) / 80;
#[cfg(feature = "raw-store-format")]
const RAW_STORE_RECEIPT_LEAF_MAX_ENTRIES: usize =
    (RAW_STORE_PAGE_DIGEST_OFFSET - RAW_STORE_TREE_HEADER_BYTES) / 104;
#[cfg(feature = "raw-store-format")]
const RAW_STORE_REF_LEAF_MAX_ENTRIES: usize =
    (RAW_STORE_PAGE_DIGEST_OFFSET - RAW_STORE_TREE_HEADER_BYTES) / 80;
#[cfg(feature = "raw-store-format")]
const RAW_STORE_TREE_PAGE_MAGIC: [u8; 8] = *b"SOSRPG01";
#[cfg(feature = "raw-store-format")]
const RAW_STORE_TRANSACTION_PAGE_MAGIC: [u8; 8] = *b"SOSRTX01";
#[cfg(feature = "raw-store-format")]
const RAW_STORE_OBJECT_HEADER_MAGIC: [u8; 8] = *b"SOSROBJ1";
#[cfg(feature = "raw-store-format")]
const RAW_STORE_SEGMENT_HEADER_MAGIC: [u8; 8] = *b"SOSRSEG1";
#[cfg(feature = "raw-store-format")]
const RAW_STORE_MAX_TREE_LEVEL: u8 = 7;
#[cfg(feature = "raw-store-format")]
pub const RAW_STORE_TREE_PATH_MAX_PAGES: usize = RAW_STORE_MAX_TREE_LEVEL as usize + 1;
#[cfg(feature = "raw-store-format")]
pub const RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES: usize = 2 * RAW_STORE_TREE_PATH_MAX_PAGES + 1;
#[cfg(feature = "raw-store-format")]
pub const RAW_STORE_REF_COW_MAX_AUTHORED_PAGES: usize = 2 * RAW_STORE_TREE_PATH_MAX_PAGES + 1;
#[cfg(feature = "raw-store-format")]
pub const RAW_STORE_OBJECT_COW_MAX_AUTHORED_PAGES: usize = 2 * RAW_STORE_TREE_PATH_MAX_PAGES + 1;
#[cfg(feature = "raw-store-format")]
const RAW_STORE_ANCHOR_DIGEST_DOMAIN: &[u8] = b"ScriptOS RawStore Anchor v1\0";
#[cfg(feature = "raw-store-format")]
const RAW_STORE_PROPOSED_ANCHOR_DIGEST_DOMAIN: &[u8] = b"ScriptOS RawStore Proposed Anchor v1\0";
#[cfg(feature = "raw-store-format")]
const RAW_STORE_WRITE_SET_DIGEST_DOMAIN: &[u8] = b"ScriptOS RawStore WriteSet v1\0";
/// Content identity of an exact raw object payload, without a length prefix.
pub const RAW_STORE_OBJECT_ID_DIGEST_DOMAIN: &[u8] = b"ScriptOS RawStore Object v1\0";
/// Canonical content identity of exact payload bytes. This does not establish a claim,
/// business Ref, valid object length, publication source, or permission to read the object.
#[cfg(any(feature = "raw-store-format", feature = "package-format"))]
pub fn raw_store_object_id(bytes: &[u8]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
    hash.update(bytes);
    *hash.finalize().as_bytes()
}
#[cfg(feature = "raw-store-format")]
const RAW_STORE_DOMAIN_CLAIM_SET_DIGEST_DOMAIN: &[u8] = b"ScriptOS RawStore DomainClaimSet v1\0";
#[cfg(feature = "raw-store-format")]
const RAW_STORE_DOMAIN_BUSINESS_REF_SET_DIGEST_DOMAIN: &[u8] =
    b"ScriptOS RawStore DomainBusinessRefSet v1\0";
#[cfg(feature = "raw-store-format")]
const RAW_STORE_SESSION_REQUEST_DIGEST_DOMAIN: &[u8] =
    b"ScriptOS RawStore BootSession Request v1\0";
#[cfg(feature = "raw-store-format")]
const RAW_STORE_MUTATION_REQUEST_DIGEST_DOMAIN: &[u8] = b"ScriptOS RawStore Mutation Request v1\0";

/// Stable raw-store page-kind registry. Values 9..=u16::MAX remain reserved in v1.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum RawStorePageKind {
    SegmentHeader = 1,
    AllocationTree = 2,
    ObjectTree = 3,
    RefTree = 4,
    ReceiptTree = 5,
    Transaction = 6,
    ObjectHeader = 7,
    ObjectPayload = 8,
}

/// Stable page-kind values used both by the tree-page header and the page digest domain.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum RawStoreTreeKind {
    Allocation = 2,
    Object = 3,
    Ref = 4,
    Receipt = 5,
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum RawStoreSegmentState {
    Free = 1,
    Active = 2,
    Sealed = 3,
    Cleaning = 4,
    Retired = 5,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreSegmentState {
    fn from_raw(raw: u8) -> Result<Self, RawStoreFormatError> {
        match raw {
            1 => Ok(Self::Free),
            2 => Ok(Self::Active),
            3 => Ok(Self::Sealed),
            4 => Ok(Self::Cleaning),
            5 => Ok(Self::Retired),
            _ => Err(RawStoreFormatError::InvalidEntryValue),
        }
    }
}

#[cfg(feature = "raw-store-format")]
impl RawStoreTreeKind {
    fn from_raw(raw: u16) -> Result<Self, RawStoreFormatError> {
        match raw {
            2 => Ok(Self::Allocation),
            3 => Ok(Self::Object),
            4 => Ok(Self::Ref),
            5 => Ok(Self::Receipt),
            _ => Err(RawStoreFormatError::InvalidPageKind),
        }
    }

    const fn leaf_entry_bytes(self) -> usize {
        match self {
            Self::Allocation | Self::Object => 96,
            Self::Ref => 80,
            Self::Receipt => 104,
        }
    }

    const fn page_kind(self) -> RawStorePageKind {
        match self {
            Self::Allocation => RawStorePageKind::AllocationTree,
            Self::Object => RawStorePageKind::ObjectTree,
            Self::Ref => RawStorePageKind::RefTree,
            Self::Receipt => RawStorePageKind::ReceiptTree,
        }
    }
}

/// One locally complete tree-page fact. Cross-page reachability, level transitions, separator
/// ranges and alias/cycle rejection remain properties of the later anchor-rooted tree walk.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreTreePageView<'page> {
    page: &'page [u8],
    kind: RawStoreTreeKind,
    level: u8,
    entry_count: u16,
    segment_generation: u64,
    self_offset: u64,
    payload_bytes: u32,
}

/// A page consumed at the exact next position of one active anchor-rooted tree walk.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreWalkedTreePage<'page> {
    view: RawStoreTreePageView<'page>,
    root: RawStoreRootPair,
}

/// One object-leaf entry reached by an exact object-tree walk.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreWalkedObjectEntry {
    root: RawStoreRootPair,
    object_id: [u8; 32],
    header_offset: u64,
    payload_bytes: u64,
    record_pages: u32,
    header_digest: [u8; 32],
}

/// One ref-leaf entry reached by an exact ref-tree walk.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreWalkedRefEntry {
    root: RawStoreRootPair,
    domain_id: u64,
    ref_key: [u8; 32],
    object_id: [u8; 32],
    ref_sequence: u64,
}

/// One receipt-leaf entry reached by an exact receipt-tree walk.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreWalkedReceiptEntry {
    root: RawStoreRootPair,
    domain_id: u64,
    operation_id: u64,
    request_digest: [u8; 32],
    operation: RawStoreTransactionOperation,
    provider_status: u32,
    result0: u64,
    result1: u64,
    anchor_generation: u64,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreWalkedReceiptEntry {
    pub const fn root(self) -> RawStoreRootPair {
        self.root
    }

    pub const fn domain_id(self) -> u64 {
        self.domain_id
    }

    pub const fn operation_id(self) -> u64 {
        self.operation_id
    }

    pub const fn request_digest(self) -> [u8; 32] {
        self.request_digest
    }

    pub const fn operation(self) -> RawStoreTransactionOperation {
        self.operation
    }

    pub const fn provider_status(self) -> u32 {
        self.provider_status
    }

    pub const fn result0(self) -> u64 {
        self.result0
    }

    pub const fn result1(self) -> u64 {
        self.result1
    }

    pub const fn anchor_generation(self) -> u64 {
        self.anchor_generation
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        intent: RawStoreMutationIntent,
        provider_status: u32,
        result0: u64,
        result1: u64,
        anchor_generation: u64,
    ) -> Self {
        Self {
            root: RawStoreRootPair::EMPTY,
            domain_id: intent.domain().raw(),
            operation_id: intent.operation_id(),
            request_digest: intent.request_digest(),
            operation: intent.operation(),
            provider_status,
            result0,
            result1,
            anchor_generation,
        }
    }
}

#[cfg(feature = "raw-store-format")]
impl RawStoreWalkedRefEntry {
    pub const fn root(self) -> RawStoreRootPair {
        self.root
    }

    pub const fn domain_id(self) -> u64 {
        self.domain_id
    }

    pub const fn ref_key(self) -> [u8; 32] {
        self.ref_key
    }

    pub const fn object_id(self) -> [u8; 32] {
        self.object_id
    }

    pub const fn ref_sequence(self) -> u64 {
        self.ref_sequence
    }

    fn tree_key(self) -> [u8; 40] {
        let mut key = [0u8; 40];
        put_u64(&mut key, 0, self.domain_id);
        key[8..].copy_from_slice(&self.ref_key);
        key
    }
}

#[cfg(feature = "raw-store-format")]
impl RawStoreWalkedObjectEntry {
    pub const fn root(self) -> RawStoreRootPair {
        self.root
    }

    pub const fn object_id(self) -> [u8; 32] {
        self.object_id
    }

    pub const fn header_offset(self) -> u64 {
        self.header_offset
    }

    pub const fn payload_bytes(self) -> u64 {
        self.payload_bytes
    }

    pub const fn record_pages(self) -> u32 {
        self.record_pages
    }

    pub const fn header_digest(self) -> [u8; 32] {
        self.header_digest
    }
}

#[cfg(feature = "raw-store-format")]
impl<'page> RawStoreWalkedTreePage<'page> {
    pub const fn view(self) -> RawStoreTreePageView<'page> {
        self.view
    }

    pub const fn root(self) -> RawStoreRootPair {
        self.root
    }

    pub fn object_entry(self, index: usize) -> Option<RawStoreWalkedObjectEntry> {
        if self.view.kind() != RawStoreTreeKind::Object
            || self.view.level() != 0
            || index >= self.view.entry_count() as usize
        {
            return None;
        }
        let entry = self.view.entry(index);
        Some(RawStoreWalkedObjectEntry {
            root: self.root,
            object_id: read_array(entry, 8),
            header_offset: read_u64(entry, 40),
            payload_bytes: read_u64(entry, 48),
            record_pages: read_u32(entry, 56),
            header_digest: read_array(entry, 64),
        })
    }

    pub fn ref_entry(self, index: usize) -> Option<RawStoreWalkedRefEntry> {
        if self.view.kind() != RawStoreTreeKind::Ref
            || self.view.level() != 0
            || index >= self.view.entry_count() as usize
        {
            return None;
        }
        let entry = self.view.entry(index);
        Some(RawStoreWalkedRefEntry {
            root: self.root,
            domain_id: read_u64(entry, 0),
            ref_key: read_array(entry, 8),
            object_id: read_array(entry, 40),
            ref_sequence: read_u64(entry, 72),
        })
    }

    pub fn receipt_entry(self, index: usize) -> Option<RawStoreWalkedReceiptEntry> {
        if self.view.kind() != RawStoreTreeKind::Receipt
            || self.view.level() != 0
            || index >= self.view.entry_count() as usize
        {
            return None;
        }
        let entry = self.view.entry(index);
        Some(RawStoreWalkedReceiptEntry {
            root: self.root,
            domain_id: read_u64(entry, 0),
            operation_id: read_u64(entry, 8),
            request_digest: read_array(entry, 40),
            operation: RawStoreTransactionOperation::from_raw(read_u16(entry, 72)).ok()?,
            provider_status: read_u32(entry, 76),
            result0: read_u64(entry, 80),
            result1: read_u64(entry, 88),
            anchor_generation: read_u64(entry, 96),
        })
    }
}

#[cfg(feature = "raw-store-format")]
impl<'page> RawStoreTreePageView<'page> {
    pub fn parse(
        page: &'page [u8],
        committed_capacity_bytes: u64,
    ) -> Result<Self, RawStoreFormatError> {
        if page.len() != RAW_STORE_PAGE_BYTES {
            return Err(RawStoreFormatError::WrongPageLength);
        }
        if page[..8] != RAW_STORE_TREE_PAGE_MAGIC {
            return Err(RawStoreFormatError::InvalidMagic);
        }
        let version = read_u16(page, 8);
        if version != RAW_STORE_FORMAT_VERSION {
            return Err(RawStoreFormatError::UnsupportedVersion(version));
        }
        let kind = RawStoreTreeKind::from_raw(read_u16(page, 10))?;
        let level = page[12];
        if level > RAW_STORE_MAX_TREE_LEVEL {
            return Err(RawStoreFormatError::InvalidPageLevel);
        }
        let entry_count = read_u16(page, 14);
        if entry_count == 0 {
            return Err(RawStoreFormatError::InvalidPageEntryCount);
        }
        if page[13] != 0
            || read_u16(page, 16) as usize != RAW_STORE_TREE_HEADER_BYTES
            || page[18..24].iter().any(|byte| *byte != 0)
            || page[84..RAW_STORE_TREE_HEADER_BYTES]
                .iter()
                .any(|byte| *byte != 0)
        {
            return Err(RawStoreFormatError::NonZeroReserved);
        }
        let segment_generation = read_u64(page, 24);
        let self_offset = read_u64(page, 32);
        if segment_generation == 0 || !valid_data_page_offset(self_offset, committed_capacity_bytes)
        {
            return Err(RawStoreFormatError::InvalidHeader);
        }
        if page[40..80].iter().any(|byte| *byte != 0) {
            return Err(RawStoreFormatError::NonZeroReserved);
        }

        let payload_bytes = read_u32(page, 80);
        let entry_bytes = if level == 0 {
            kind.leaf_entry_bytes()
        } else {
            80
        };
        let expected_payload_bytes = usize::from(entry_count)
            .checked_mul(entry_bytes)
            .ok_or(RawStoreFormatError::InvalidPagePayload)?;
        if payload_bytes as usize != expected_payload_bytes {
            return Err(RawStoreFormatError::InvalidPagePayload);
        }
        let payload_end = RAW_STORE_TREE_HEADER_BYTES
            .checked_add(expected_payload_bytes)
            .filter(|end| *end <= RAW_STORE_PAGE_DIGEST_OFFSET)
            .ok_or(RawStoreFormatError::InvalidPagePayload)?;
        if page[payload_end..RAW_STORE_PAGE_DIGEST_OFFSET]
            .iter()
            .any(|byte| *byte != 0)
        {
            return Err(RawStoreFormatError::NonZeroReserved);
        }

        let expected_digest = raw_store_tree_page_digest(kind, page)?;
        let actual_digest = read_array(page, RAW_STORE_PAGE_DIGEST_OFFSET);
        if !constant_time_eq::constant_time_eq_32(&expected_digest, &actual_digest) {
            return Err(RawStoreFormatError::InvalidPageDigest);
        }

        let payload = &page[RAW_STORE_TREE_HEADER_BYTES..payload_end];
        validate_tree_entries(
            kind,
            level,
            payload,
            entry_bytes,
            self_offset,
            committed_capacity_bytes,
        )?;
        Ok(Self {
            page,
            kind,
            level,
            entry_count,
            segment_generation,
            self_offset,
            payload_bytes,
        })
    }

    pub const fn kind(self) -> RawStoreTreeKind {
        self.kind
    }

    pub const fn level(self) -> u8 {
        self.level
    }

    pub const fn entry_count(self) -> u16 {
        self.entry_count
    }

    pub const fn segment_generation(self) -> u64 {
        self.segment_generation
    }

    pub const fn self_offset(self) -> u64 {
        self.self_offset
    }

    pub fn payload(self) -> &'page [u8] {
        &self.page
            [RAW_STORE_TREE_HEADER_BYTES..RAW_STORE_TREE_HEADER_BYTES + self.payload_bytes as usize]
    }

    pub fn page_digest(self) -> [u8; 32] {
        read_array(self.page, RAW_STORE_PAGE_DIGEST_OFFSET)
    }

    fn entry_bytes(self) -> usize {
        if self.level == 0 {
            self.kind.leaf_entry_bytes()
        } else {
            80
        }
    }

    fn entry(self, index: usize) -> &'page [u8] {
        let bytes = self.entry_bytes();
        let start = RAW_STORE_TREE_HEADER_BYTES + index * bytes;
        &self.page[start..start + bytes]
    }
}

#[cfg(feature = "raw-store-format")]
pub fn raw_store_tree_page_digest(
    kind: RawStoreTreeKind,
    page: &[u8],
) -> Result<[u8; 32], RawStoreFormatError> {
    if page.len() != RAW_STORE_PAGE_BYTES {
        return Err(RawStoreFormatError::WrongPageLength);
    }
    if read_u16(page, 10) != kind as u16 {
        return Err(RawStoreFormatError::InvalidPageKind);
    }
    raw_store_page_digest(kind.page_kind(), page)
}

#[cfg(feature = "raw-store-format")]
pub fn raw_store_page_digest(
    kind: RawStorePageKind,
    page: &[u8],
) -> Result<[u8; 32], RawStoreFormatError> {
    if page.len() != RAW_STORE_PAGE_BYTES {
        return Err(RawStoreFormatError::WrongPageLength);
    }
    let mut hasher = blake3::Hasher::new();
    hasher.update(RAW_STORE_PAGE_DIGEST_DOMAIN);
    hasher.update(&(kind as u16).to_le_bytes());
    if kind == RawStorePageKind::ObjectPayload {
        hasher.update(page);
    } else {
        hasher.update(&page[..RAW_STORE_PAGE_DIGEST_OFFSET]);
        hasher.update(&[0; 32]);
    }
    Ok(*hasher.finalize().as_bytes())
}

#[cfg(feature = "raw-store-format")]
fn validate_tree_entries(
    kind: RawStoreTreeKind,
    level: u8,
    payload: &[u8],
    entry_bytes: usize,
    self_offset: u64,
    capacity: u64,
) -> Result<(), RawStoreFormatError> {
    let mut previous_key: Option<&[u8]> = None;
    for entry in payload.chunks_exact(entry_bytes) {
        let key = &entry[..40];
        if previous_key.is_some_and(|previous| {
            compare_tree_keys(kind, previous, key) != core::cmp::Ordering::Less
                || (kind == RawStoreTreeKind::Receipt
                    && level == 0
                    && read_u64(previous, 0) == read_u64(key, 0))
        }) {
            return Err(RawStoreFormatError::InvalidEntryKey);
        }
        validate_tree_key(kind, key)?;
        if level == 0 {
            validate_leaf_value(kind, entry, capacity)?;
        } else {
            let child_offset = read_u64(entry, 40);
            let child_digest = read_array(entry, 48);
            if !offset_digest_pair_is_valid(child_offset, child_digest, capacity, false)
                || child_offset == self_offset
            {
                return Err(RawStoreFormatError::InvalidEntryValue);
            }
        }
        previous_key = Some(key);
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn compare_tree_keys(kind: RawStoreTreeKind, left: &[u8], right: &[u8]) -> core::cmp::Ordering {
    let first = read_u64(left, 0).cmp(&read_u64(right, 0));
    match kind {
        RawStoreTreeKind::Allocation => first,
        RawStoreTreeKind::Object => left[8..40].cmp(&right[8..40]),
        RawStoreTreeKind::Ref => first.then_with(|| left[8..40].cmp(&right[8..40])),
        RawStoreTreeKind::Receipt => first.then_with(|| read_u64(left, 8).cmp(&read_u64(right, 8))),
    }
}

#[cfg(feature = "raw-store-format")]
fn validate_tree_key(kind: RawStoreTreeKind, key: &[u8]) -> Result<(), RawStoreFormatError> {
    let first = read_u64(key, 0);
    match kind {
        RawStoreTreeKind::Allocation => {
            if key[8..].iter().any(|byte| *byte != 0) {
                return Err(RawStoreFormatError::InvalidEntryKey);
            }
        }
        RawStoreTreeKind::Object => {
            if first != 0 || key[8..].iter().all(|byte| *byte == 0) {
                return Err(RawStoreFormatError::InvalidEntryKey);
            }
        }
        RawStoreTreeKind::Ref => {
            if (RawStoreDomainId::new(first).is_none()
                && RawStoreDomainId::from_claim_tree_domain(first).is_none())
                || key[8..].iter().all(|byte| *byte == 0)
            {
                return Err(RawStoreFormatError::InvalidEntryKey);
            }
        }
        RawStoreTreeKind::Receipt => {
            if RawStoreDomainId::new(first).is_none()
                || read_u64(key, 8) == 0
                || key[16..].iter().any(|byte| *byte != 0)
            {
                return Err(RawStoreFormatError::InvalidEntryKey);
            }
        }
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn validate_leaf_value(
    kind: RawStoreTreeKind,
    entry: &[u8],
    capacity: u64,
) -> Result<(), RawStoreFormatError> {
    match kind {
        RawStoreTreeKind::Allocation => {
            let segment_generation = read_u64(entry, 40);
            let state = RawStoreSegmentState::from_raw(entry[48])?;
            let live_pages = read_u32(entry, 56);
            let charged_pages = read_u32(entry, 60);
            let header_digest = read_array(entry, 64);
            let valid_counts = match state {
                RawStoreSegmentState::Free | RawStoreSegmentState::Retired => {
                    live_pages == 0 && charged_pages == 1
                }
                RawStoreSegmentState::Active
                | RawStoreSegmentState::Sealed
                | RawStoreSegmentState::Cleaning => live_pages
                    .checked_add(1)
                    .is_some_and(|minimum| charged_pages >= minimum),
            };
            if segment_generation == 0
                || entry[49..56].iter().any(|byte| *byte != 0)
                || live_pages > 255
                || charged_pages > 256
                || !valid_counts
                || digest_is_zero(&header_digest)
            {
                return Err(RawStoreFormatError::InvalidEntryValue);
            }
        }
        RawStoreTreeKind::Object => {
            let header_offset = read_u64(entry, 40);
            let payload_bytes = read_u64(entry, 48);
            let record_pages = read_u32(entry, 56);
            let header_digest = read_array(entry, 64);
            let payload_pages = if payload_bytes == 0 {
                1
            } else {
                payload_bytes
                    .checked_add(RAW_STORE_PAGE_BYTES as u64 - 1)
                    .ok_or(RawStoreFormatError::InvalidEntryValue)?
                    / RAW_STORE_PAGE_BYTES as u64
            };
            let expected_record_pages = payload_pages
                .checked_add(1)
                .ok_or(RawStoreFormatError::InvalidEntryValue)?;
            let record_bytes = expected_record_pages
                .checked_mul(RAW_STORE_PAGE_BYTES as u64)
                .ok_or(RawStoreFormatError::InvalidEntryValue)?;
            let segment_end = (header_offset / RAW_STORE_SEGMENT_BYTES * RAW_STORE_SEGMENT_BYTES)
                .checked_add(RAW_STORE_SEGMENT_BYTES)
                .ok_or(RawStoreFormatError::InvalidEntryValue)?;
            if payload_bytes > RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES
                || u64::from(record_pages) != expected_record_pages
                || read_u32(entry, 60) != 0
                || !offset_digest_pair_is_valid(header_offset, header_digest, capacity, false)
                || header_offset
                    .checked_add(record_bytes)
                    .is_none_or(|end| end > capacity || end > segment_end)
            {
                return Err(RawStoreFormatError::InvalidEntryValue);
            }
        }
        RawStoreTreeKind::Ref => {
            let object_id = &entry[40..72];
            let tree_domain = read_u64(entry, 0);
            let sequence_or_marker = read_u64(entry, 72);
            let invalid_claim = RawStoreDomainId::from_claim_tree_domain(tree_domain).is_some()
                && (entry[8..40] != entry[40..72] || sequence_or_marker != 1);
            if object_id.iter().all(|byte| *byte == 0) || sequence_or_marker == 0 || invalid_claim {
                return Err(RawStoreFormatError::InvalidEntryValue);
            }
        }
        RawStoreTreeKind::Receipt => {
            let operation = read_u16(entry, 72);
            let provider_status = read_u32(entry, 76);
            let result0 = read_u64(entry, 80);
            let result1 = read_u64(entry, 88);
            let anchor_generation = read_u64(entry, 96);
            if entry[40..72].iter().all(|byte| *byte == 0)
                || !matches!(operation, 1 | 2 | 9)
                || read_u16(entry, 74) != 0
                || anchor_generation == 0
                || anchor_generation == u64::MAX
                || read_u64(entry, 8) > anchor_generation
                || !raw_store_receipt_result_is_canonical(
                    operation,
                    provider_status,
                    result0,
                    result1,
                    anchor_generation,
                    capacity,
                )
            {
                return Err(RawStoreFormatError::InvalidEntryValue);
            }
        }
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
const fn raw_store_receipt_result_is_canonical(
    operation: u16,
    provider_status: u32,
    result0: u64,
    result1: u64,
    anchor_generation: u64,
    committed_capacity_bytes: u64,
) -> bool {
    if !matches!(provider_status, 0 | 3 | 4) {
        return false;
    }
    if provider_status != 0 {
        return operation != RawStoreTransactionOperation::ObjectPut as u16
            && result0 == 0
            && result1 == 0;
    }
    if result0 != anchor_generation {
        return false;
    }
    match operation {
        1 => matches!(result1, 1 | 2),
        2 => result1 == anchor_generation,
        9 => result1 <= committed_capacity_bytes && result1 % RAW_STORE_PAGE_BYTES as u64 == 0,
        _ => false,
    }
}

/// Stable semantic operation written into transaction and external receipt records.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum RawStoreTransactionOperation {
    ObjectPut = 1,
    RefCompareExchange = 2,
    Open = 3,
    RecoverOpen = 4,
    Close = 5,
    Grow = 6,
    CleanSegment = 7,
    ReclaimSegment = 8,
    ObjectRelease = 9,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreTransactionOperation {
    fn from_raw(raw: u16) -> Result<Self, RawStoreFormatError> {
        match raw {
            1 => Ok(Self::ObjectPut),
            2 => Ok(Self::RefCompareExchange),
            3 => Ok(Self::Open),
            4 => Ok(Self::RecoverOpen),
            5 => Ok(Self::Close),
            6 => Ok(Self::Grow),
            7 => Ok(Self::CleanSegment),
            8 => Ok(Self::ReclaimSegment),
            9 => Ok(Self::ObjectRelease),
            _ => Err(RawStoreFormatError::InvalidOperationKind),
        }
    }
}

/// Canonical durable identity of one caller-visible business mutation.
///
/// The digest contains no Buffer handle or ObjectPut chunk boundary. It is a data fact used to
/// compare one request with the current Receipt tree; it grants neither mutation nor I/O authority.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreMutationIntent {
    store_id: [u8; 32],
    domain: RawStoreDomainId,
    operation: RawStoreTransactionOperation,
    operation_id: u64,
    request_digest: [u8; 32],
}

#[cfg(feature = "raw-store-format")]
impl RawStoreMutationIntent {
    fn object_put(
        store_id: [u8; 32],
        domain: RawStoreDomainId,
        operation_id: u64,
        expected_object_id: [u8; 32],
        total_bytes: u64,
    ) -> Option<Self> {
        if digest_is_zero(&store_id)
            || matches!(operation_id, 0 | u64::MAX)
            || digest_is_zero(&expected_object_id)
            || total_bytes > RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES
        {
            return None;
        }
        let mut hasher = raw_store_mutation_request_hasher(
            store_id,
            domain,
            RawStoreTransactionOperation::ObjectPut,
            operation_id,
        );
        hasher.update(&expected_object_id);
        hasher.update(&total_bytes.to_le_bytes());
        Self::finish(
            store_id,
            domain,
            RawStoreTransactionOperation::ObjectPut,
            operation_id,
            hasher,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ref_compare_exchange(
        store_id: [u8; 32],
        domain: RawStoreDomainId,
        operation_id: u64,
        ref_key: [u8; 32],
        expected_object_id: [u8; 32],
        expected_ref_sequence: u64,
        desired_object_id: [u8; 32],
    ) -> Option<Self> {
        if digest_is_zero(&store_id)
            || matches!(operation_id, 0 | u64::MAX)
            || digest_is_zero(&ref_key)
            || digest_is_zero(&expected_object_id) != (expected_ref_sequence == 0)
            || expected_ref_sequence == u64::MAX
            || digest_is_zero(&expected_object_id) && digest_is_zero(&desired_object_id)
        {
            return None;
        }
        let mut hasher = raw_store_mutation_request_hasher(
            store_id,
            domain,
            RawStoreTransactionOperation::RefCompareExchange,
            operation_id,
        );
        hasher.update(&ref_key);
        hasher.update(&expected_object_id);
        hasher.update(&expected_ref_sequence.to_le_bytes());
        hasher.update(&desired_object_id);
        Self::finish(
            store_id,
            domain,
            RawStoreTransactionOperation::RefCompareExchange,
            operation_id,
            hasher,
        )
    }

    pub fn object_release(
        store_id: [u8; 32],
        domain: RawStoreDomainId,
        operation_id: u64,
        object_id: [u8; 32],
    ) -> Option<Self> {
        if digest_is_zero(&store_id)
            || matches!(operation_id, 0 | u64::MAX)
            || digest_is_zero(&object_id)
        {
            return None;
        }
        let mut hasher = raw_store_mutation_request_hasher(
            store_id,
            domain,
            RawStoreTransactionOperation::ObjectRelease,
            operation_id,
        );
        hasher.update(&object_id);
        Self::finish(
            store_id,
            domain,
            RawStoreTransactionOperation::ObjectRelease,
            operation_id,
            hasher,
        )
    }

    fn finish(
        store_id: [u8; 32],
        domain: RawStoreDomainId,
        operation: RawStoreTransactionOperation,
        operation_id: u64,
        hasher: blake3::Hasher,
    ) -> Option<Self> {
        let request_digest = *hasher.finalize().as_bytes();
        (!digest_is_zero(&request_digest)).then_some(Self {
            store_id,
            domain,
            operation,
            operation_id,
            request_digest,
        })
    }

    pub const fn store_id(self) -> [u8; 32] {
        self.store_id
    }

    pub const fn domain(self) -> RawStoreDomainId {
        self.domain
    }

    pub const fn operation(self) -> RawStoreTransactionOperation {
        self.operation
    }

    pub const fn operation_id(self) -> u64 {
        self.operation_id
    }

    pub const fn request_digest(self) -> [u8; 32] {
        self.request_digest
    }
}

/// Canonical semantic input for one immutable ObjectPut.
///
/// The expected content identity and exact payload length remain attached to the durable Receipt
/// identity. A commit verifier must never reconstruct either value from an active-stream table or
/// a second descriptor copy after admission.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreObjectPutIntent {
    mutation: RawStoreMutationIntent,
    expected_object_id: [u8; 32],
    total_bytes: u64,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectPutIntent {
    pub fn new(
        store_id: [u8; 32],
        domain: RawStoreDomainId,
        operation_id: u64,
        expected_object_id: [u8; 32],
        total_bytes: u64,
    ) -> Option<Self> {
        Some(Self {
            mutation: RawStoreMutationIntent::object_put(
                store_id,
                domain,
                operation_id,
                expected_object_id,
                total_bytes,
            )?,
            expected_object_id,
            total_bytes,
        })
    }

    pub const fn mutation_intent(self) -> RawStoreMutationIntent {
        self.mutation
    }

    pub const fn domain(self) -> RawStoreDomainId {
        self.mutation.domain()
    }

    pub const fn expected_object_id(self) -> [u8; 32] {
        self.expected_object_id
    }

    pub const fn total_bytes(self) -> u64 {
        self.total_bytes
    }

    fn claim_tree_key(self) -> [u8; 40] {
        let mut key = [0u8; 40];
        put_u64(&mut key, 0, self.domain().claim_tree_domain_raw());
        key[8..].copy_from_slice(&self.expected_object_id);
        key
    }

    pub fn verify_staged_payload<'pages>(
        self,
        pages: &'pages [[u8; RAW_STORE_PAGE_BYTES]],
    ) -> Result<RawStoreVerifiedObjectPutPayload<'pages>, RawStoreFormatError> {
        RawStoreVerifiedObjectPutPayload::verify(self, pages)
    }
}

/// Fully verified, immutable ObjectPut staging fact.
///
/// The fact borrows every exact payload page, including the mandatory all-zero page for an empty
/// object. It carries no allocation or write authority. Keeping the pages behind the same shared
/// borrow prevents a later object-record author from pairing the verified identity with different
/// bytes.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
pub struct RawStoreVerifiedObjectPutPayload<'pages> {
    intent: RawStoreObjectPutIntent,
    pages: &'pages [[u8; RAW_STORE_PAGE_BYTES]],
}

#[cfg(feature = "raw-store-format")]
impl<'pages> RawStoreVerifiedObjectPutPayload<'pages> {
    fn verify(
        intent: RawStoreObjectPutIntent,
        pages: &'pages [[u8; RAW_STORE_PAGE_BYTES]],
    ) -> Result<Self, RawStoreFormatError> {
        let payload_page_count = if intent.total_bytes == 0 {
            1usize
        } else {
            usize::try_from(intent.total_bytes.div_ceil(RAW_STORE_PAGE_BYTES as u64))
                .map_err(|_| RawStoreFormatError::InvalidObjectPayload)?
        };
        if pages.len() != payload_page_count || !(1..=64).contains(&pages.len()) {
            return Err(RawStoreFormatError::InvalidObjectPayload);
        }

        let mut object_hasher = blake3::Hasher::new();
        object_hasher.update(RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        let mut remaining = intent.total_bytes;
        for page in pages {
            let used_bytes = core::cmp::min(remaining, RAW_STORE_PAGE_BYTES as u64) as usize;
            if page[used_bytes..].iter().any(|byte| *byte != 0) {
                return Err(RawStoreFormatError::InvalidObjectPayload);
            }
            raw_store_object_payload_page_digest(page)?;
            object_hasher.update(&page[..used_bytes]);
            remaining -= used_bytes as u64;
        }
        let object_id = *object_hasher.finalize().as_bytes();
        if remaining != 0
            || !constant_time_eq::constant_time_eq_32(&object_id, &intent.expected_object_id)
        {
            return Err(RawStoreFormatError::InvalidObjectPayload);
        }
        Ok(Self { intent, pages })
    }

    pub const fn intent(&self) -> RawStoreObjectPutIntent {
        self.intent
    }

    pub const fn object_id(&self) -> [u8; 32] {
        self.intent.expected_object_id
    }

    pub const fn payload_bytes(&self) -> u64 {
        self.intent.total_bytes
    }

    pub const fn payload_page_count(&self) -> usize {
        self.pages.len()
    }

    pub const fn record_page_count(&self) -> usize {
        self.pages.len() + 1
    }

    pub fn payload_page(&self, index: usize) -> Option<&[u8; RAW_STORE_PAGE_BYTES]> {
        self.pages.get(index)
    }

    pub fn payload_page_digest(&self, index: usize) -> Option<[u8; 32]> {
        raw_store_object_payload_page_digest(self.pages.get(index)?).ok()
    }

    /// Authorize the no-tree-change ObjectPut disposition: the exact object and this domain's
    /// direct claim already exist in the current generation.
    pub fn authorize_existing_claim(
        self,
        relation: RawStoreRefRelationClosure,
        claim: RawStoreWalkedRefEntry,
        object: RawStoreWalkedObjectEntry,
        record: RawStoreObjectClosure,
    ) -> Result<RawStoreAuthorizedObjectPutDeduplicated<'pages>, RawStoreFormatError> {
        let intent = self.intent;
        let record_charge = u64::try_from(self.record_page_count())
            .ok()
            .and_then(|pages| pages.checked_mul(RAW_STORE_PAGE_BYTES as u64))
            .ok_or(RawStoreFormatError::InvalidChargedBytes)?;
        raw_store_validate_object_put_deduplicated_binding(
            intent,
            relation,
            claim,
            object,
            record,
            record_charge,
        )?;
        Ok(RawStoreAuthorizedObjectPutDeduplicated {
            payload: self,
            relation,
            claim,
            object,
            record,
            record_charge,
        })
    }

    /// Authorize the ObjectPut disposition where the immutable object already exists but this
    /// domain's direct claim is authentically absent from the current Ref generation.
    pub fn authorize_claim_insert<'path>(
        self,
        path: RawStoreObjectPutClaimInsertPath<'path>,
        object: RawStoreWalkedObjectEntry,
        record: RawStoreObjectClosure,
    ) -> Result<RawStoreAuthorizedObjectPutClaimInsert<'path>, RawStoreFormatError> {
        let intent = self.intent;
        let relation = path.relation;
        let record_charge = u64::try_from(self.record_page_count())
            .ok()
            .and_then(|pages| pages.checked_mul(RAW_STORE_PAGE_BYTES as u64))
            .ok_or(RawStoreFormatError::InvalidChargedBytes)?;
        raw_store_validate_existing_object_put_binding(
            intent,
            relation,
            object,
            record,
            record_charge,
        )?;
        if path.intent != intent || relation.object_claim_count().checked_add(1).is_none() {
            return Err(RawStoreFormatError::InvalidEntryValue);
        }
        let new_global_charged_bytes = relation
            .logical_charged_bytes()
            .checked_add(record_charge)
            .ok_or(RawStoreFormatError::InvalidChargedBytes)?;
        Ok(RawStoreAuthorizedObjectPutClaimInsert {
            path,
            object,
            record,
            record_charge,
            new_global_charged_bytes,
        })
    }

    /// Authorize a genuinely new immutable Object only after both the Object key and this
    /// domain's direct claim have been proven absent in the same admitted generation.
    pub fn authorize_new<'object_path, 'claim_path>(
        self,
        object_path: RawStoreObjectPutObjectInsertPath<'object_path>,
        claim_path: RawStoreObjectPutClaimInsertPath<'claim_path>,
    ) -> Result<
        RawStoreAuthorizedObjectPutNew<'pages, 'object_path, 'claim_path>,
        RawStoreFormatError,
    > {
        let intent = self.intent;
        let relation = object_path.relation;
        let record_charge = u64::try_from(self.record_page_count())
            .ok()
            .and_then(|pages| pages.checked_mul(RAW_STORE_PAGE_BYTES as u64))
            .ok_or(RawStoreFormatError::InvalidChargedBytes)?;
        if object_path.intent != intent
            || claim_path.intent != intent
            || claim_path.relation != relation
            || relation.object_claim_count().checked_add(1).is_none()
        {
            return Err(RawStoreFormatError::InvalidEntryValue);
        }
        let new_global_charged_bytes = relation
            .logical_charged_bytes()
            .checked_add(record_charge)
            .ok_or(RawStoreFormatError::InvalidChargedBytes)?;
        Ok(RawStoreAuthorizedObjectPutNew {
            payload: self,
            object_path,
            claim_path,
            record_charge,
            new_global_charged_bytes,
        })
    }
}

#[cfg(feature = "raw-store-format")]
fn raw_store_validate_existing_object_put_binding(
    intent: RawStoreObjectPutIntent,
    relation: RawStoreRefRelationClosure,
    object: RawStoreWalkedObjectEntry,
    record: RawStoreObjectClosure,
    record_charge: u64,
) -> Result<(), RawStoreFormatError> {
    let object_id = intent.expected_object_id();
    let payload_page_count = if intent.total_bytes() == 0 {
        1u64
    } else {
        intent.total_bytes().div_ceil(RAW_STORE_PAGE_BYTES as u64)
    };
    let record_page_count = payload_page_count
        .checked_add(1)
        .ok_or(RawStoreFormatError::InvalidEntryValue)?;
    let record_end = record
        .header_offset()
        .checked_add(record_charge)
        .ok_or(RawStoreFormatError::InvalidEntryValue)?;
    let record_segment_end = (record.header_offset() / RAW_STORE_SEGMENT_BYTES
        * RAW_STORE_SEGMENT_BYTES)
        .checked_add(RAW_STORE_SEGMENT_BYTES)
        .ok_or(RawStoreFormatError::InvalidEntryValue)?;
    if relation.store_id() != intent.mutation_intent().store_id()
        || relation.object_root().is_empty()
        || object.root() != relation.object_root()
        || object.object_id() != object_id
        || object.payload_bytes() != intent.total_bytes()
        || u64::from(object.record_pages()) != record_page_count
        || object.header_offset() != record.header_offset()
        || !constant_time_eq::constant_time_eq_32(&object.header_digest(), &record.header_digest())
        || record.object_id() != object_id
        || record.payload_bytes() != intent.total_bytes()
        || u64::from(record.payload_page_count()) != payload_page_count
        || record.created_anchor_generation() > relation.anchor_generation()
        || record_end > relation.committed_capacity_bytes()
        || record_end > record_segment_end
        || raw_store_logical_object_charge(intent.total_bytes()) != Some(record_charge)
    {
        return Err(RawStoreFormatError::InvalidEntryValue);
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_validate_object_put_deduplicated_binding(
    intent: RawStoreObjectPutIntent,
    relation: RawStoreRefRelationClosure,
    claim: RawStoreWalkedRefEntry,
    object: RawStoreWalkedObjectEntry,
    record: RawStoreObjectClosure,
    record_charge: u64,
) -> Result<(), RawStoreFormatError> {
    raw_store_validate_existing_object_put_binding(
        intent,
        relation,
        object,
        record,
        record_charge,
    )?;
    let object_id = intent.expected_object_id();
    if relation.ref_root().is_empty()
        || relation.object_claim_count() == 0
        || relation.logical_charged_bytes() < record_charge
        || claim.root() != relation.ref_root()
        || claim.domain_id() != intent.domain().claim_tree_domain_raw()
        || claim.ref_key() != object_id
        || claim.object_id() != object_id
        || claim.ref_sequence() != 1
    {
        return Err(RawStoreFormatError::InvalidEntryValue);
    }
    Ok(())
}

/// Exact ObjectPut `Deduplicated` authority when both the immutable object and the caller
/// domain's direct claim already exist.
///
/// This state changes only Receipt/Allocation/transaction/anchor. It cannot authorize a new claim,
/// change logical charge or substitute for the separate "object exists, claim absent" path.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
pub struct RawStoreAuthorizedObjectPutDeduplicated<'pages> {
    payload: RawStoreVerifiedObjectPutPayload<'pages>,
    relation: RawStoreRefRelationClosure,
    claim: RawStoreWalkedRefEntry,
    object: RawStoreWalkedObjectEntry,
    record: RawStoreObjectClosure,
    record_charge: u64,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreAuthorizedObjectPutDeduplicated<'_> {
    pub const fn intent(&self) -> RawStoreObjectPutIntent {
        self.payload.intent
    }

    pub const fn relation(&self) -> RawStoreRefRelationClosure {
        self.relation
    }

    pub const fn claim(&self) -> RawStoreWalkedRefEntry {
        self.claim
    }

    pub const fn object(&self) -> RawStoreWalkedObjectEntry {
        self.object
    }

    pub const fn record(&self) -> RawStoreObjectClosure {
        self.record
    }

    pub const fn record_charge(&self) -> u64 {
        self.record_charge
    }
}

/// Canonical semantic input for one Ref compare-exchange.
///
/// The embedded mutation intent is the durable Receipt identity. The remaining fields are kept
/// with it because an authenticated Ref lookup and later COW author must never recover request
/// semantics from an unbound descriptor copy.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreRefCasIntent {
    mutation: RawStoreMutationIntent,
    ref_key: [u8; 32],
    expected_object_id: [u8; 32],
    expected_ref_sequence: u64,
    desired_object_id: [u8; 32],
}

#[cfg(feature = "raw-store-format")]
impl RawStoreRefCasIntent {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        store_id: [u8; 32],
        domain: RawStoreDomainId,
        operation_id: u64,
        ref_key: [u8; 32],
        expected_object_id: [u8; 32],
        expected_ref_sequence: u64,
        desired_object_id: [u8; 32],
    ) -> Option<Self> {
        Some(Self {
            mutation: RawStoreMutationIntent::ref_compare_exchange(
                store_id,
                domain,
                operation_id,
                ref_key,
                expected_object_id,
                expected_ref_sequence,
                desired_object_id,
            )?,
            ref_key,
            expected_object_id,
            expected_ref_sequence,
            desired_object_id,
        })
    }

    pub const fn mutation_intent(self) -> RawStoreMutationIntent {
        self.mutation
    }

    pub const fn domain(self) -> RawStoreDomainId {
        self.mutation.domain()
    }

    pub const fn ref_key(self) -> [u8; 32] {
        self.ref_key
    }

    pub const fn expected_object_id(self) -> [u8; 32] {
        self.expected_object_id
    }

    pub const fn expected_ref_sequence(self) -> u64 {
        self.expected_ref_sequence
    }

    pub const fn desired_object_id(self) -> [u8; 32] {
        self.desired_object_id
    }

    fn tree_key(self) -> [u8; 40] {
        let mut key = [0u8; 40];
        put_u64(&mut key, 0, self.domain().raw());
        key[8..].copy_from_slice(&self.ref_key);
        key
    }
}

/// Canonical semantic input for releasing one domain-local direct object claim.
///
/// The target ObjectId stays bound to the durable Receipt identity so the claim path, reverse
/// business-Ref scan and charge closure cannot be assembled around different descriptor copies.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreObjectReleaseIntent {
    mutation: RawStoreMutationIntent,
    object_id: [u8; 32],
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectReleaseIntent {
    pub fn new(
        store_id: [u8; 32],
        domain: RawStoreDomainId,
        operation_id: u64,
        object_id: [u8; 32],
    ) -> Option<Self> {
        Some(Self {
            mutation: RawStoreMutationIntent::object_release(
                store_id,
                domain,
                operation_id,
                object_id,
            )?,
            object_id,
        })
    }

    pub const fn mutation_intent(self) -> RawStoreMutationIntent {
        self.mutation
    }

    pub const fn domain(self) -> RawStoreDomainId {
        self.mutation.domain()
    }

    pub const fn object_id(self) -> [u8; 32] {
        self.object_id
    }

    fn claim_tree_key(self) -> [u8; 40] {
        let mut key = [0u8; 40];
        put_u64(&mut key, 0, self.domain().claim_tree_domain_raw());
        key[8..].copy_from_slice(&self.object_id);
        key
    }
}

#[cfg(feature = "raw-store-format")]
fn raw_store_mutation_request_hasher(
    store_id: [u8; 32],
    domain: RawStoreDomainId,
    operation: RawStoreTransactionOperation,
    operation_id: u64,
) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    hasher.update(RAW_STORE_MUTATION_REQUEST_DIGEST_DOMAIN);
    hasher.update(&store_id);
    hasher.update(&domain.raw().to_le_bytes());
    hasher.update(&(operation as u16).to_le_bytes());
    hasher.update(&operation_id.to_le_bytes());
    hasher
}

/// Canonical offset/digest pair embedded in anchors, tree entries and transaction snapshots.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreRootPair {
    offset: u64,
    digest: [u8; 32],
}

#[cfg(feature = "raw-store-format")]
impl RawStoreRootPair {
    pub const EMPTY: Self = Self {
        offset: 0,
        digest: [0; 32],
    };

    fn read(page: &[u8], offset: usize) -> Self {
        Self {
            offset: read_u64(page, offset),
            digest: read_array(page, offset + 8),
        }
    }

    pub const fn offset(self) -> u64 {
        self.offset
    }

    pub const fn digest(self) -> [u8; 32] {
        self.digest
    }

    pub const fn is_empty(self) -> bool {
        self.offset == 0
    }
}

/// Locally complete transaction-page fact. It is not committed until bound to the selected anchor.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug)]
pub struct RawStoreTransactionPageView<'page> {
    page: &'page [u8],
    operation: RawStoreTransactionOperation,
    proposed_anchor_index: u8,
    base_session_state: RawStoreSessionState,
    proposed_session_state: RawStoreSessionState,
}

#[cfg(feature = "raw-store-format")]
impl<'page> RawStoreTransactionPageView<'page> {
    pub fn parse(
        page: &'page [u8],
        committed_capacity_bytes: u64,
    ) -> Result<Self, RawStoreFormatError> {
        if page.len() != RAW_STORE_PAGE_BYTES {
            return Err(RawStoreFormatError::WrongPageLength);
        }
        if page[..8] != RAW_STORE_TRANSACTION_PAGE_MAGIC {
            return Err(RawStoreFormatError::InvalidMagic);
        }
        let version = read_u16(page, 8);
        if version != RAW_STORE_FORMAT_VERSION {
            return Err(RawStoreFormatError::UnsupportedVersion(version));
        }
        if read_u16(page, 10) as usize != RAW_STORE_TRANSACTION_HEADER_BYTES
            || read_u16(page, 12) != RawStorePageKind::Transaction as u16
        {
            return Err(RawStoreFormatError::InvalidHeader);
        }
        let operation = RawStoreTransactionOperation::from_raw(read_u16(page, 14))?;
        let proposed_anchor_index = page[20];
        if read_u32(page, 16) != 0
            || proposed_anchor_index > 1
            || page[23] != 0
            || page[RAW_STORE_TRANSACTION_HEADER_BYTES..RAW_STORE_PAGE_DIGEST_OFFSET]
                .iter()
                .any(|byte| *byte != 0)
        {
            return Err(RawStoreFormatError::NonZeroReserved);
        }
        let base_session_state = RawStoreSessionState::from_flags(u32::from(page[21]))?;
        let proposed_session_state = RawStoreSessionState::from_flags(u32::from(page[22]))?;

        let segment_generation = read_u64(page, 24);
        let self_offset = read_u64(page, 32);
        if segment_generation == 0 || !valid_data_page_offset(self_offset, committed_capacity_bytes)
        {
            return Err(RawStoreFormatError::InvalidHeader);
        }
        let base_generation = read_u64(page, 40);
        let proposed_generation = read_u64(page, 128);
        if base_generation == 0
            || base_generation
                .checked_add(1)
                .is_none_or(|next| next != proposed_generation)
            || proposed_generation == u64::MAX
        {
            return Err(RawStoreFormatError::InvalidGeneration);
        }
        if digest_is_zero(&read_array(page, 48))
            || read_u64(page, 192) == 0
            || digest_is_zero(&read_array(page, 200))
            || digest_is_zero(&read_array(page, 560))
            || digest_is_zero(&read_array(page, 592))
        {
            return Err(RawStoreFormatError::InvalidTransaction);
        }
        if matches!(
            operation,
            RawStoreTransactionOperation::ObjectPut
                | RawStoreTransactionOperation::RefCompareExchange
                | RawStoreTransactionOperation::ObjectRelease
        ) && read_u64(page, 192) > proposed_generation
        {
            return Err(RawStoreFormatError::InvalidTransaction);
        }

        validate_session_facts(
            base_session_state,
            read_u64(page, 80),
            read_u64(page, 88),
            read_u64(page, 96),
        )?;
        validate_session_facts(
            proposed_session_state,
            read_u64(page, 136),
            read_u64(page, 144),
            read_u64(page, 152),
        )?;
        validate_capacity_facts(
            read_u64(page, 104),
            read_u64(page, 112),
            read_u64(page, 120),
        )?;
        let proposed_capacity = read_u64(page, 160);
        validate_capacity_facts(proposed_capacity, read_u64(page, 168), read_u64(page, 176))?;
        if proposed_capacity != committed_capacity_bytes {
            return Err(RawStoreFormatError::InvalidCommittedCapacity);
        }

        let domain = read_u64(page, 184);
        match operation {
            RawStoreTransactionOperation::ObjectPut
            | RawStoreTransactionOperation::RefCompareExchange
            | RawStoreTransactionOperation::ObjectRelease
                if RawStoreDomainId::new(domain).is_none() =>
            {
                return Err(RawStoreFormatError::InvalidTransaction);
            }
            RawStoreTransactionOperation::Open
            | RawStoreTransactionOperation::RecoverOpen
            | RawStoreTransactionOperation::Close
            | RawStoreTransactionOperation::Grow
            | RawStoreTransactionOperation::CleanSegment
            | RawStoreTransactionOperation::ReclaimSegment
                if domain != 0 =>
            {
                return Err(RawStoreFormatError::InvalidTransaction);
            }
            _ => {}
        }

        for (offset, required) in [
            (232, true),
            (272, true),
            (312, false),
            (352, false),
            (392, false),
            (432, false),
            (472, false),
            (512, false),
        ] {
            let pair = RawStoreRootPair::read(page, offset);
            let capacity = if matches!(offset, 232 | 312 | 392 | 472) {
                read_u64(page, 104)
            } else {
                proposed_capacity
            };
            if !offset_digest_pair_is_valid(pair.offset, pair.digest, capacity, !required) {
                return Err(RawStoreFormatError::InvalidRoot);
            }
        }

        let write_set_page_count = read_u64(page, 552);
        let maximum_write_set_pages =
            (proposed_capacity - RAW_STORE_ARENA_OFFSET) / RAW_STORE_PAGE_BYTES as u64 - 1;
        if write_set_page_count == 0 || write_set_page_count > maximum_write_set_pages {
            return Err(RawStoreFormatError::InvalidWriteSet);
        }
        let view = Self {
            page,
            operation,
            proposed_anchor_index,
            base_session_state,
            proposed_session_state,
        };
        view.validate_transition()?;

        let expected_digest = raw_store_page_digest(RawStorePageKind::Transaction, page)?;
        if !constant_time_eq::constant_time_eq_32(
            &expected_digest,
            &read_array(page, RAW_STORE_PAGE_DIGEST_OFFSET),
        ) {
            return Err(RawStoreFormatError::InvalidPageDigest);
        }
        Ok(view)
    }

    fn validate_transition(self) -> Result<(), RawStoreFormatError> {
        let base_session = self.base_session_sequence();
        let proposed_session = self.proposed_session_sequence();
        let base_clean = self.base_clean_session_sequence();
        let proposed_clean = self.proposed_clean_session_sequence();
        let base_unclean = self.base_unclean_recovery_count();
        let proposed_unclean = self.proposed_unclean_recovery_count();
        let base_capacity = self.base_committed_capacity_bytes();
        let proposed_capacity = self.proposed_committed_capacity_bytes();
        let same_open_session = matches!(
            self.base_session_state,
            RawStoreSessionState::Open | RawStoreSessionState::RecoveredOpen
        ) && self.base_session_state == self.proposed_session_state
            && base_session == proposed_session
            && base_clean == proposed_clean
            && base_unclean == proposed_unclean;

        let valid = match self.operation {
            RawStoreTransactionOperation::ObjectPut
            | RawStoreTransactionOperation::RefCompareExchange
            | RawStoreTransactionOperation::ObjectRelease
            | RawStoreTransactionOperation::CleanSegment
            | RawStoreTransactionOperation::ReclaimSegment => {
                same_open_session && base_capacity == proposed_capacity
            }
            RawStoreTransactionOperation::Open => {
                self.base_session_state == RawStoreSessionState::Closed
                    && self.proposed_session_state == RawStoreSessionState::Open
                    && base_session.checked_add(1) == Some(proposed_session)
                    && base_clean == proposed_clean
                    && base_unclean == proposed_unclean
                    && base_capacity == proposed_capacity
            }
            RawStoreTransactionOperation::RecoverOpen => {
                matches!(
                    self.base_session_state,
                    RawStoreSessionState::Open | RawStoreSessionState::RecoveredOpen
                ) && self.proposed_session_state == RawStoreSessionState::RecoveredOpen
                    && base_session.checked_add(1) == Some(proposed_session)
                    && base_clean == proposed_clean
                    && base_unclean.checked_add(1) == Some(proposed_unclean)
                    && base_capacity == proposed_capacity
            }
            RawStoreTransactionOperation::Close => {
                matches!(
                    self.base_session_state,
                    RawStoreSessionState::Open | RawStoreSessionState::RecoveredOpen
                ) && self.proposed_session_state == RawStoreSessionState::Closed
                    && base_session == proposed_session
                    && proposed_clean == proposed_session
                    && base_unclean == proposed_unclean
                    && base_capacity == proposed_capacity
            }
            RawStoreTransactionOperation::Grow => {
                same_open_session && proposed_capacity > base_capacity
            }
        };
        if valid {
            Ok(())
        } else {
            Err(RawStoreFormatError::InvalidSession)
        }
    }

    pub const fn operation(self) -> RawStoreTransactionOperation {
        self.operation
    }

    pub const fn proposed_anchor_index(self) -> u8 {
        self.proposed_anchor_index
    }

    pub fn segment_generation(self) -> u64 {
        read_u64(self.page, 24)
    }

    pub fn self_offset(self) -> u64 {
        read_u64(self.page, 32)
    }

    pub fn base_anchor_generation(self) -> u64 {
        read_u64(self.page, 40)
    }

    pub fn base_anchor_digest(self) -> [u8; 32] {
        read_array(self.page, 48)
    }

    pub const fn base_session_state(self) -> RawStoreSessionState {
        self.base_session_state
    }

    pub fn base_session_sequence(self) -> u64 {
        read_u64(self.page, 80)
    }

    pub fn base_clean_session_sequence(self) -> u64 {
        read_u64(self.page, 88)
    }

    pub fn base_unclean_recovery_count(self) -> u64 {
        read_u64(self.page, 96)
    }

    pub fn base_committed_capacity_bytes(self) -> u64 {
        read_u64(self.page, 104)
    }

    pub fn base_allocation_cursor(self) -> u64 {
        read_u64(self.page, 112)
    }

    pub fn base_charged_bytes(self) -> u64 {
        read_u64(self.page, 120)
    }

    pub fn proposed_anchor_generation(self) -> u64 {
        read_u64(self.page, 128)
    }

    pub const fn proposed_session_state(self) -> RawStoreSessionState {
        self.proposed_session_state
    }

    pub fn proposed_session_sequence(self) -> u64 {
        read_u64(self.page, 136)
    }

    pub fn proposed_clean_session_sequence(self) -> u64 {
        read_u64(self.page, 144)
    }

    pub fn proposed_unclean_recovery_count(self) -> u64 {
        read_u64(self.page, 152)
    }

    pub fn proposed_committed_capacity_bytes(self) -> u64 {
        read_u64(self.page, 160)
    }

    pub fn proposed_allocation_cursor(self) -> u64 {
        read_u64(self.page, 168)
    }

    pub fn proposed_charged_bytes(self) -> u64 {
        read_u64(self.page, 176)
    }

    pub fn store_domain_id(self) -> u64 {
        read_u64(self.page, 184)
    }

    pub fn operation_id(self) -> u64 {
        read_u64(self.page, 192)
    }

    pub fn request_digest(self) -> [u8; 32] {
        read_array(self.page, 200)
    }

    pub fn base_root(self, kind: RawStoreTreeKind) -> RawStoreRootPair {
        RawStoreRootPair::read(self.page, transaction_root_offset(kind, false))
    }

    pub fn proposed_root(self, kind: RawStoreTreeKind) -> RawStoreRootPair {
        RawStoreRootPair::read(self.page, transaction_root_offset(kind, true))
    }

    pub fn write_set_page_count(self) -> u64 {
        read_u64(self.page, 552)
    }

    pub fn write_set_digest(self) -> [u8; 32] {
        read_array(self.page, 560)
    }

    pub fn proposed_anchor_intent_digest(self) -> [u8; 32] {
        read_array(self.page, 592)
    }

    pub fn page_digest(self) -> [u8; 32] {
        read_array(self.page, RAW_STORE_PAGE_DIGEST_OFFSET)
    }
}

#[cfg(feature = "raw-store-format")]
const fn transaction_root_offset(kind: RawStoreTreeKind, proposed: bool) -> usize {
    let base = match kind {
        RawStoreTreeKind::Allocation => 232,
        RawStoreTreeKind::Object => 312,
        RawStoreTreeKind::Ref => 392,
        RawStoreTreeKind::Receipt => 472,
    };
    if proposed {
        base + 40
    } else {
        base
    }
}

/// Complete data fact that the selected anchor and its last transaction bind each other exactly.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug)]
pub struct RawStoreSelectedTransaction<'page> {
    anchor: RawStoreAnchor,
    transaction: RawStoreTransactionPageView<'page>,
}

#[cfg(feature = "raw-store-format")]
impl<'page> RawStoreSelectedTransaction<'page> {
    pub const fn anchor(self) -> RawStoreAnchor {
        self.anchor
    }

    pub const fn transaction(self) -> RawStoreTransactionPageView<'page> {
        self.transaction
    }
}

#[cfg(feature = "raw-store-format")]
pub fn bind_selected_raw_store_transaction<'page>(
    selection: RawStoreAnchorSelection,
    selected_anchor_page: &[u8],
    transaction_page: &'page [u8],
) -> Result<RawStoreSelectedTransaction<'page>, RawStoreFormatError> {
    let anchor = RawStoreAnchor::parse_intrinsic(selected_anchor_page)?;
    if anchor != selection.anchor() {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }
    let transaction =
        RawStoreTransactionPageView::parse(transaction_page, anchor.committed_capacity_bytes)?;
    if transaction.proposed_anchor_index() != selection.active_index()
        || transaction.self_offset() != anchor.last_transaction_offset
        || !constant_time_eq::constant_time_eq_32(
            &transaction.page_digest(),
            &anchor.last_transaction_digest,
        )
        || transaction.proposed_anchor_generation() != anchor.anchor_generation
        || transaction.proposed_session_state() != anchor.session_state
        || transaction.proposed_session_sequence() != anchor.session_sequence
        || transaction.proposed_clean_session_sequence() != anchor.clean_session_sequence
        || transaction.proposed_unclean_recovery_count() != anchor.unclean_recovery_count
        || transaction.proposed_committed_capacity_bytes() != anchor.committed_capacity_bytes
        || transaction.proposed_allocation_cursor() != anchor.allocation_cursor
        || transaction.proposed_charged_bytes() != anchor.charged_bytes
        || transaction.proposed_root(RawStoreTreeKind::Allocation)
            != (RawStoreRootPair {
                offset: anchor.allocation_root_offset,
                digest: anchor.allocation_root_digest,
            })
        || transaction.proposed_root(RawStoreTreeKind::Object)
            != (RawStoreRootPair {
                offset: anchor.object_root_offset,
                digest: anchor.object_root_digest,
            })
        || transaction.proposed_root(RawStoreTreeKind::Ref)
            != (RawStoreRootPair {
                offset: anchor.ref_root_offset,
                digest: anchor.ref_root_digest,
            })
        || transaction.proposed_root(RawStoreTreeKind::Receipt)
            != (RawStoreRootPair {
                offset: anchor.receipt_root_offset,
                digest: anchor.receipt_root_digest,
            })
    {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }
    let intent =
        raw_store_proposed_anchor_intent_digest(selection.active_index(), selected_anchor_page)?;
    if !constant_time_eq::constant_time_eq_32(&intent, &transaction.proposed_anchor_intent_digest())
    {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }
    Ok(RawStoreSelectedTransaction {
        anchor,
        transaction,
    })
}

#[cfg(feature = "raw-store-format")]
const RAW_STORE_OBJECT_LEAF_MAX_ENTRIES: usize =
    (RAW_STORE_PAGE_DIGEST_OFFSET - RAW_STORE_TREE_HEADER_BYTES) / 96;

/// One current object entry classified by an exact current/base ordered merge.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreMergedObjectEntry {
    current_root: RawStoreRootPair,
    base_root: RawStoreRootPair,
    entry: RawStoreWalkedObjectEntry,
    existed_in_base: bool,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreMergedObjectEntry {
    pub const fn entry(self) -> RawStoreWalkedObjectEntry {
        self.entry
    }

    pub const fn existed_in_base(self) -> bool {
        self.existed_in_base
    }
}

/// Complete linear merge of the selected transaction's current/base object entries.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreObjectMergeClosure {
    current_root: RawStoreRootPair,
    base_root: RawStoreRootPair,
    current_records: u64,
    existing_records: u64,
    new_records: u64,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectMergeClosure {
    pub const fn current_records(self) -> u64 {
        self.current_records
    }

    pub const fn existing_records(self) -> u64 {
        self.existing_records
    }

    pub const fn new_records(self) -> u64 {
        self.new_records
    }
}

/// Fixed two-leaf journal for a linear current/base object-entry merge.
///
/// Distinct nonempty roots require two tree walkers to be advanced in key order. The verifier
/// copies at most one leaf from each side; it never retains page buffers or capacity-sized state.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreObjectMergeVerifier {
    current_root: RawStoreRootPair,
    base_root: RawStoreRootPair,
    current: [Option<RawStoreWalkedObjectEntry>; RAW_STORE_OBJECT_LEAF_MAX_ENTRIES],
    current_next: usize,
    current_count: usize,
    base: [Option<RawStoreWalkedObjectEntry>; RAW_STORE_OBJECT_LEAF_MAX_ENTRIES],
    base_next: usize,
    base_count: usize,
    current_leaf_count: u64,
    base_leaf_count: u64,
    current_first: [u8; 32],
    current_last: [u8; 32],
    base_first: [u8; 32],
    base_last: [u8; 32],
    has_current_key: bool,
    has_base_key: bool,
    current_closed: bool,
    base_closed: bool,
    emitted_records: u64,
    existing_records: u64,
    new_records: u64,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectMergeVerifier {
    pub fn new(selected: RawStoreSelectedTransaction<'_>) -> Self {
        let transaction = selected.transaction();
        let current_root = transaction.proposed_root(RawStoreTreeKind::Object);
        let base_root = transaction.base_root(RawStoreTreeKind::Object);
        Self {
            current_root,
            base_root,
            current: [None; RAW_STORE_OBJECT_LEAF_MAX_ENTRIES],
            current_next: 0,
            current_count: 0,
            base: [None; RAW_STORE_OBJECT_LEAF_MAX_ENTRIES],
            base_next: 0,
            base_count: 0,
            current_leaf_count: 0,
            base_leaf_count: 0,
            current_first: [0; 32],
            current_last: [0; 32],
            base_first: [0; 32],
            base_last: [0; 32],
            has_current_key: false,
            has_base_key: false,
            current_closed: current_root.is_empty(),
            base_closed: base_root.is_empty(),
            emitted_records: 0,
            existing_records: 0,
            new_records: 0,
        }
    }

    pub fn observe_current_leaf(
        &mut self,
        walked: RawStoreWalkedTreePage<'_>,
    ) -> Result<(), RawStoreFormatError> {
        if self.current_next != self.current_count || self.current_closed {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let (first, last) = raw_store_object_leaf_bounds(walked, self.current_root)?;
        if self.has_current_key && self.current_last >= first {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let next_leaf_count = self
            .current_leaf_count
            .checked_add(1)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        if !self.has_current_key {
            self.current_first = first;
        }
        // All rejection paths above leave the existing leaf journal untouched.
        self.current.fill(None);
        for (index, slot) in self
            .current
            .iter_mut()
            .enumerate()
            .take(walked.view().entry_count() as usize)
        {
            *slot = walked.object_entry(index);
        }
        self.current_next = 0;
        self.current_count = walked.view().entry_count() as usize;
        self.current_leaf_count = next_leaf_count;
        self.current_last = last;
        self.has_current_key = true;
        Ok(())
    }

    pub fn observe_base_leaf(
        &mut self,
        walked: RawStoreWalkedTreePage<'_>,
    ) -> Result<(), RawStoreFormatError> {
        if self.current_root == self.base_root
            || self.base_closed
            || self.base_next != self.base_count
                && !(self.current_closed && self.current_next == self.current_count)
        {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let (first, last) = raw_store_object_leaf_bounds(walked, self.base_root)?;
        if self.has_base_key && self.base_last >= first {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let next_leaf_count = self
            .base_leaf_count
            .checked_add(1)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        if !self.has_base_key {
            self.base_first = first;
        }
        // All rejection paths above leave the existing leaf journal untouched.
        self.base.fill(None);
        for (index, slot) in self
            .base
            .iter_mut()
            .enumerate()
            .take(walked.view().entry_count() as usize)
        {
            *slot = walked.object_entry(index);
        }
        self.base_next = 0;
        self.base_count = walked.view().entry_count() as usize;
        self.base_leaf_count = next_leaf_count;
        self.base_last = last;
        self.has_base_key = true;
        Ok(())
    }

    pub fn next_record(
        &mut self,
    ) -> Result<Option<RawStoreMergedObjectEntry>, RawStoreFormatError> {
        if self.current_next == self.current_count {
            return Ok(None);
        }
        let current = self.current[self.current_next]
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        let existed_in_base = if self.current_root == self.base_root {
            true
        } else {
            loop {
                if self.base_next == self.base_count {
                    if self.base_closed {
                        break false;
                    }
                    return Ok(None);
                }
                let base = self.base[self.base_next]
                    .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
                match base.object_id().cmp(&current.object_id()) {
                    core::cmp::Ordering::Less => self.base_next += 1,
                    core::cmp::Ordering::Equal => {
                        self.base_next += 1;
                        break raw_store_object_entries_equal(current, base);
                    }
                    core::cmp::Ordering::Greater => break false,
                }
            }
        };
        let next_emitted = self
            .emitted_records
            .checked_add(1)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        let next_classified = if existed_in_base {
            self.existing_records.checked_add(1)
        } else {
            self.new_records.checked_add(1)
        }
        .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        self.current_next += 1;
        self.emitted_records = next_emitted;
        if existed_in_base {
            self.existing_records = next_classified;
        } else {
            self.new_records = next_classified;
        }
        Ok(Some(RawStoreMergedObjectEntry {
            current_root: self.current_root,
            base_root: self.base_root,
            entry: current,
            existed_in_base,
        }))
    }

    pub fn close_current(&mut self, tree: RawStoreTreeClosure) -> Result<(), RawStoreFormatError> {
        if self.current_closed {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        raw_store_close_object_merge_side(
            self.current_root,
            tree,
            self.current_leaf_count,
            self.has_current_key,
            self.current_first,
            self.current_last,
        )?;
        self.current_closed = true;
        if self.current_root == self.base_root {
            self.base_closed = true;
        }
        Ok(())
    }

    pub fn close_base(&mut self, tree: RawStoreTreeClosure) -> Result<(), RawStoreFormatError> {
        if self.current_root == self.base_root || self.base_closed {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        raw_store_close_object_merge_side(
            self.base_root,
            tree,
            self.base_leaf_count,
            self.has_base_key,
            self.base_first,
            self.base_last,
        )?;
        self.base_closed = true;
        Ok(())
    }

    pub fn finish(&self) -> Result<RawStoreObjectMergeClosure, RawStoreFormatError> {
        if !self.current_closed
            || !self.base_closed
            || self.current_next != self.current_count
            || self.emitted_records != self.existing_records + self.new_records
        {
            return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
        }
        Ok(RawStoreObjectMergeClosure {
            current_root: self.current_root,
            base_root: self.base_root,
            current_records: self.emitted_records,
            existing_records: self.existing_records,
            new_records: self.new_records,
        })
    }
}

#[cfg(feature = "raw-store-format")]
fn raw_store_object_leaf_bounds(
    walked: RawStoreWalkedTreePage<'_>,
    root: RawStoreRootPair,
) -> Result<([u8; 32], [u8; 32]), RawStoreFormatError> {
    let page = walked.view();
    if walked.root() != root
        || page.kind() != RawStoreTreeKind::Object
        || page.level() != 0
        || page.entry_count() == 0
        || page.entry_count() as usize > RAW_STORE_OBJECT_LEAF_MAX_ENTRIES
    {
        return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
    }
    let first = walked
        .object_entry(0)
        .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?
        .object_id();
    let last = walked
        .object_entry(page.entry_count() as usize - 1)
        .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?
        .object_id();
    Ok((first, last))
}

#[cfg(feature = "raw-store-format")]
fn raw_store_object_entries_equal(
    current: RawStoreWalkedObjectEntry,
    base: RawStoreWalkedObjectEntry,
) -> bool {
    current.object_id() == base.object_id()
        && current.header_offset() == base.header_offset()
        && current.payload_bytes() == base.payload_bytes()
        && current.record_pages() == base.record_pages()
        && constant_time_eq::constant_time_eq_32(&current.header_digest(), &base.header_digest())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_close_object_merge_side(
    root: RawStoreRootPair,
    tree: RawStoreTreeClosure,
    leaf_count: u64,
    has_key: bool,
    first: [u8; 32],
    last: [u8; 32],
) -> Result<(), RawStoreFormatError> {
    let mut expected_first = [0u8; 40];
    expected_first[8..].copy_from_slice(&first);
    let mut expected_last = [0u8; 40];
    expected_last[8..].copy_from_slice(&last);
    if root.is_empty()
        || tree.kind() != RawStoreTreeKind::Object
        || tree.root_offset() != root.offset()
        || !constant_time_eq::constant_time_eq_32(&tree.root_digest(), &root.digest())
        || leaf_count != tree.leaf_count()
        || !has_key
        || tree.first_key() != expected_first
        || tree.last_key() != expected_last
    {
        return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
pub fn raw_store_anchor_page_digest(
    anchor_index: u8,
    page: &[u8],
) -> Result<[u8; 32], RawStoreFormatError> {
    if anchor_index > 1 {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }
    RawStoreAnchor::parse_intrinsic(page)?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(RAW_STORE_ANCHOR_DIGEST_DOMAIN);
    hasher.update(&[anchor_index]);
    hasher.update(page);
    Ok(*hasher.finalize().as_bytes())
}

#[cfg(feature = "raw-store-format")]
pub fn raw_store_proposed_anchor_intent_digest(
    anchor_index: u8,
    page: &[u8],
) -> Result<[u8; 32], RawStoreFormatError> {
    if anchor_index > 1 {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }
    RawStoreAnchor::parse_intrinsic(page)?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(RAW_STORE_PROPOSED_ANCHOR_DIGEST_DOMAIN);
    hasher.update(&[anchor_index]);
    hasher.update(&page[..112]);
    hasher.update(&[0; 32]);
    hasher.update(&page[144..RAW_STORE_ANCHOR_CRC_OFFSET]);
    hasher.update(&[0; 4]);
    hasher.update(&page[RAW_STORE_ANCHOR_CRC_OFFSET + 4..]);
    Ok(*hasher.finalize().as_bytes())
}

/// Streaming verifier for the exact ordered write-set committed by a transaction page.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreWriteSetVerifier {
    hasher: blake3::Hasher,
    expected_count: u64,
    observed_count: u64,
    expected_digest: [u8; 32],
    committed_capacity_bytes: u64,
    transaction_offset: u64,
    last_offset: Option<u64>,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreWriteSetVerifier {
    pub fn new(transaction: RawStoreTransactionPageView<'_>) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(RAW_STORE_WRITE_SET_DIGEST_DOMAIN);
        hasher.update(&transaction.write_set_page_count().to_le_bytes());
        Self {
            hasher,
            expected_count: transaction.write_set_page_count(),
            observed_count: 0,
            expected_digest: transaction.write_set_digest(),
            committed_capacity_bytes: transaction.proposed_committed_capacity_bytes(),
            transaction_offset: transaction.self_offset(),
            last_offset: None,
        }
    }

    pub fn observe(&mut self, offset: u64, digest: [u8; 32]) -> Result<(), RawStoreFormatError> {
        self.preflight_observe(self.observed_count, self.last_offset, offset, digest)?;
        self.commit_observe(offset, digest);
        Ok(())
    }

    fn preflight_observe(
        &self,
        observed_count: u64,
        last_offset: Option<u64>,
        offset: u64,
        digest: [u8; 32],
    ) -> Result<(), RawStoreFormatError> {
        if observed_count >= self.expected_count
            || !valid_arena_page_offset(offset, self.committed_capacity_bytes)
            || offset == self.transaction_offset
            || digest_is_zero(&digest)
        {
            return Err(RawStoreFormatError::InvalidWriteSet);
        }
        if last_offset.is_some_and(|previous| offset <= previous) {
            return Err(RawStoreFormatError::WriteSetOutOfOrder);
        }
        Ok(())
    }

    fn commit_observe(&mut self, offset: u64, digest: [u8; 32]) {
        self.hasher.update(&offset.to_le_bytes());
        self.hasher.update(&digest);
        self.observed_count += 1;
        self.last_offset = Some(offset);
    }

    pub fn finish(&self) -> Result<[u8; 32], RawStoreFormatError> {
        if self.observed_count != self.expected_count {
            return Err(RawStoreFormatError::IncompleteWriteSet);
        }
        let actual = *self.hasher.finalize().as_bytes();
        if !constant_time_eq::constant_time_eq_32(&actual, &self.expected_digest) {
            return Err(RawStoreFormatError::InvalidWriteSet);
        }
        Ok(actual)
    }
}

/// Immutable identity of one physical segment generation.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreSegmentHeaderView {
    store_id: [u8; 32],
    segment_index: u64,
    self_offset: u64,
    segment_generation: u64,
    previous_segment_generation: u64,
    activated_anchor_generation: u64,
    page_digest: [u8; 32],
}

#[cfg(feature = "raw-store-format")]
impl RawStoreSegmentHeaderView {
    pub fn parse(page: &[u8], committed_capacity_bytes: u64) -> Result<Self, RawStoreFormatError> {
        if page.len() != RAW_STORE_PAGE_BYTES {
            return Err(RawStoreFormatError::WrongPageLength);
        }
        if page[..8] != RAW_STORE_SEGMENT_HEADER_MAGIC {
            return Err(RawStoreFormatError::InvalidMagic);
        }
        let version = read_u16(page, 8);
        if version != RAW_STORE_FORMAT_VERSION {
            return Err(RawStoreFormatError::UnsupportedVersion(version));
        }
        if read_u16(page, 10) as usize != RAW_STORE_SEGMENT_HEADER_BYTES
            || read_u16(page, 12) != RawStorePageKind::SegmentHeader as u16
            || read_u16(page, 14) != 0
        {
            return Err(RawStoreFormatError::InvalidSegmentHeader);
        }
        if read_u64(page, 88) != 0
            || page[RAW_STORE_SEGMENT_HEADER_BYTES..RAW_STORE_PAGE_DIGEST_OFFSET]
                .iter()
                .any(|byte| *byte != 0)
        {
            return Err(RawStoreFormatError::NonZeroReserved);
        }
        if committed_capacity_bytes < RAW_STORE_MINIMUM_CAPACITY_BYTES
            || committed_capacity_bytes % RAW_STORE_SEGMENT_BYTES != 0
        {
            return Err(RawStoreFormatError::InvalidCommittedCapacity);
        }
        let store_id = read_array(page, 16);
        let segment_index = read_u64(page, 48);
        let self_offset = read_u64(page, 56);
        let segment_generation = read_u64(page, 64);
        let previous_segment_generation = read_u64(page, 72);
        let activated_anchor_generation = read_u64(page, 80);
        let segment_count =
            (committed_capacity_bytes - RAW_STORE_ARENA_OFFSET) / RAW_STORE_SEGMENT_BYTES;
        let expected_offset = segment_index
            .checked_mul(RAW_STORE_SEGMENT_BYTES)
            .and_then(|relative| RAW_STORE_ARENA_OFFSET.checked_add(relative));
        let valid_predecessor = if segment_generation == 1 {
            previous_segment_generation == 0
        } else {
            segment_generation != 0
                && previous_segment_generation.checked_add(1) == Some(segment_generation)
        };
        if digest_is_zero(&store_id)
            || segment_index >= segment_count
            || expected_offset != Some(self_offset)
            || !valid_arena_page_offset(self_offset, committed_capacity_bytes)
            || self_offset % RAW_STORE_SEGMENT_BYTES != 0
            || !valid_predecessor
            || activated_anchor_generation == 0
            || activated_anchor_generation == u64::MAX
        {
            return Err(RawStoreFormatError::InvalidSegmentHeader);
        }
        let expected_digest = raw_store_page_digest(RawStorePageKind::SegmentHeader, page)?;
        let page_digest = read_array(page, RAW_STORE_PAGE_DIGEST_OFFSET);
        if !constant_time_eq::constant_time_eq_32(&expected_digest, &page_digest) {
            return Err(RawStoreFormatError::InvalidPageDigest);
        }
        Ok(Self {
            store_id,
            segment_index,
            self_offset,
            segment_generation,
            previous_segment_generation,
            activated_anchor_generation,
            page_digest,
        })
    }

    pub const fn store_id(self) -> [u8; 32] {
        self.store_id
    }

    pub const fn segment_index(self) -> u64 {
        self.segment_index
    }

    pub const fn self_offset(self) -> u64 {
        self.self_offset
    }

    pub const fn segment_generation(self) -> u64 {
        self.segment_generation
    }

    pub const fn previous_segment_generation(self) -> u64 {
        self.previous_segment_generation
    }

    pub const fn activated_anchor_generation(self) -> u64 {
        self.activated_anchor_generation
    }

    pub const fn page_digest(self) -> [u8; 32] {
        self.page_digest
    }
}

#[cfg(feature = "raw-store-format")]
const RAW_STORE_SEGMENT_DATA_PAGE_COUNT: usize =
    RAW_STORE_SEGMENT_BYTES as usize / RAW_STORE_PAGE_BYTES - 1;
#[cfg(feature = "raw-store-format")]
const RAW_STORE_PAGE_CLAIM_ROLE_MASK: u8 = 0x07;
#[cfg(feature = "raw-store-format")]
const RAW_STORE_PAGE_CLAIM_CURRENT: u8 = 0x08;
#[cfg(feature = "raw-store-format")]
const RAW_STORE_PAGE_CLAIM_BASE: u8 = 0x10;
#[cfg(feature = "raw-store-format")]
const RAW_STORE_PAGE_CLAIM_MERGED: u8 = 0x20;
#[cfg(feature = "raw-store-format")]
const RAW_STORE_PAGE_ROLE_ALLOCATION_TREE: u8 = 1;
#[cfg(feature = "raw-store-format")]
const RAW_STORE_PAGE_ROLE_OBJECT_TREE: u8 = 2;
#[cfg(feature = "raw-store-format")]
const RAW_STORE_PAGE_ROLE_REF_TREE: u8 = 3;
#[cfg(feature = "raw-store-format")]
const RAW_STORE_PAGE_ROLE_RECEIPT_TREE: u8 = 4;
#[cfg(feature = "raw-store-format")]
const RAW_STORE_PAGE_ROLE_TRANSACTION: u8 = 5;
#[cfg(feature = "raw-store-format")]
const RAW_STORE_PAGE_ROLE_OBJECT_RECORD: u8 = 6;

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawStoreTreeClaimProgress {
    kind: RawStoreTreeKind,
    root: RawStoreRootPair,
    observed_pages: u64,
    observed_leaves: u64,
    closed: bool,
    closure: Option<RawStoreTreeClosure>,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreTreeClaimProgress {
    const fn new(kind: RawStoreTreeKind, root: RawStoreRootPair) -> Self {
        Self {
            kind,
            root,
            observed_pages: 0,
            observed_leaves: 0,
            closed: root.is_empty(),
            closure: None,
        }
    }

    fn observe(&mut self, leaf: bool) -> Result<(), RawStoreFormatError> {
        self.observed_pages = self
            .observed_pages
            .checked_add(1)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        if leaf {
            self.observed_leaves = self
                .observed_leaves
                .checked_add(1)
                .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        }
        Ok(())
    }

    fn matches(self, kind: RawStoreTreeKind, root: RawStoreRootPair) -> bool {
        !self.closed && self.kind == kind && self.root == root
    }

    fn close(&mut self, tree: RawStoreTreeClosure) -> Result<(), RawStoreFormatError> {
        if !self.matches(
            tree.kind(),
            RawStoreRootPair {
                offset: tree.root_offset(),
                digest: tree.root_digest(),
            },
        ) || self.observed_pages != tree.page_count()
            || self.observed_leaves != tree.leaf_count()
        {
            return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
        }
        self.closed = true;
        self.closure = Some(tree);
        Ok(())
    }
}

#[cfg(feature = "raw-store-format")]
fn raw_store_anchor_root(anchor: RawStoreAnchor, kind: RawStoreTreeKind) -> RawStoreRootPair {
    match kind {
        RawStoreTreeKind::Allocation => RawStoreRootPair {
            offset: anchor.allocation_root_offset,
            digest: anchor.allocation_root_digest,
        },
        RawStoreTreeKind::Object => RawStoreRootPair {
            offset: anchor.object_root_offset,
            digest: anchor.object_root_digest,
        },
        RawStoreTreeKind::Ref => RawStoreRootPair {
            offset: anchor.ref_root_offset,
            digest: anchor.ref_root_digest,
        },
        RawStoreTreeKind::Receipt => RawStoreRootPair {
            offset: anchor.receipt_root_offset,
            digest: anchor.receipt_root_digest,
        },
    }
}

#[cfg(feature = "raw-store-format")]
const fn raw_store_tree_index(kind: RawStoreTreeKind) -> usize {
    match kind {
        RawStoreTreeKind::Allocation => 0,
        RawStoreTreeKind::Object => 1,
        RawStoreTreeKind::Ref => 2,
        RawStoreTreeKind::Receipt => 3,
    }
}

#[cfg(feature = "raw-store-format")]
const fn raw_store_tree_page_role(kind: RawStoreTreeKind) -> u8 {
    match kind {
        RawStoreTreeKind::Allocation => RAW_STORE_PAGE_ROLE_ALLOCATION_TREE,
        RawStoreTreeKind::Object => RAW_STORE_PAGE_ROLE_OBJECT_TREE,
        RawStoreTreeKind::Ref => RAW_STORE_PAGE_ROLE_REF_TREE,
        RawStoreTreeKind::Receipt => RAW_STORE_PAGE_ROLE_RECEIPT_TREE,
    }
}

#[cfg(feature = "raw-store-format")]
fn raw_store_receipt_relation_initially_closed(
    operation: RawStoreTransactionOperation,
    current: RawStoreRootPair,
    base: RawStoreRootPair,
) -> bool {
    !matches!(
        operation,
        RawStoreTransactionOperation::ObjectPut
            | RawStoreTransactionOperation::RefCompareExchange
            | RawStoreTransactionOperation::ObjectRelease
    ) && current == base
}

/// Caller-owned, authority-free scratch for one committed physical segment.
///
/// This is an implementation type, not a stable wire layout. Callers may only initialize it with
/// `EMPTY`; the verifier overwrites every entry before admitting a mount generation.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreSegmentPageLedger {
    segment_generation: u64,
    activated_anchor_generation: u64,
    header_digest: [u8; 32],
    expected_live_pages: u16,
    expected_charged_pages: u16,
    observed_live_pages: u16,
    state: u8,
    inventory_present: bool,
    claims: [u8; RAW_STORE_SEGMENT_DATA_PAGE_COUNT],
}

#[cfg(feature = "raw-store-format")]
impl RawStoreSegmentPageLedger {
    pub const EMPTY: Self = Self {
        segment_generation: 0,
        activated_anchor_generation: 0,
        header_digest: [0; 32],
        expected_live_pages: 0,
        expected_charged_pages: 0,
        observed_live_pages: 0,
        state: 0,
        inventory_present: false,
        claims: [0; RAW_STORE_SEGMENT_DATA_PAGE_COUNT],
    };

    pub const fn segment_generation(&self) -> u64 {
        self.segment_generation
    }

    pub const fn expected_live_pages(&self) -> u16 {
        self.expected_live_pages
    }

    pub const fn observed_live_pages(&self) -> u16 {
        self.observed_live_pages
    }
}

#[cfg(feature = "raw-store-format")]
const _: () = assert!(
    core::mem::size_of::<RawStoreSegmentPageLedger>() == RAW_STORE_SEGMENT_PAGE_LEDGER_BYTES
        && RAW_STORE_SEGMENT_PAGE_LEDGER_BYTES <= 512
);

/// Exact physical-page union for one admitted raw-store generation.
///
/// This authority-free fact binds either the formatter generation (zero transaction/write-set
/// pair) or one ordinary generation's exact selected transaction and reconstructed write-set. It
/// is still not a mount endpoint or Ready authority.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStorePhysicalPageClosure {
    store_id: [u8; 32],
    anchor_generation: u64,
    transaction_offset: u64,
    transaction_digest: [u8; 32],
    write_set_page_count: u64,
    write_set_digest: [u8; 32],
    segment_count: u64,
    live_pages: u64,
    charged_pages: u64,
}

/// Complete current Ref/Object relation for one admitted generation.
///
/// The two authenticated roots remain the authority for per-domain membership and charge. The
/// aggregate counts are reconstruction facts, not a mutable charge index or service capability.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreRefRelationClosure {
    store_id: [u8; 32],
    anchor_generation: u64,
    committed_capacity_bytes: u64,
    object_root: RawStoreRootPair,
    ref_root: RawStoreRootPair,
    business_ref_count: u64,
    object_claim_count: u64,
    logical_charged_bytes: u64,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreRefRelationClosure {
    pub const fn store_id(self) -> [u8; 32] {
        self.store_id
    }

    pub const fn anchor_generation(self) -> u64 {
        self.anchor_generation
    }

    pub const fn committed_capacity_bytes(self) -> u64 {
        self.committed_capacity_bytes
    }

    pub const fn object_root(self) -> RawStoreRootPair {
        self.object_root
    }

    pub const fn ref_root(self) -> RawStoreRootPair {
        self.ref_root
    }

    pub const fn business_ref_count(self) -> u64 {
        self.business_ref_count
    }

    pub const fn object_claim_count(self) -> u64 {
        self.object_claim_count
    }

    pub const fn logical_charged_bytes(self) -> u64 {
        self.logical_charged_bytes
    }

    pub fn bind_business_ref(
        self,
        domain: RawStoreDomainId,
        reference: RawStoreWalkedRefEntry,
    ) -> Result<RawStoreVerifiedRefRead, RawStoreFormatError> {
        if reference.root() != self.ref_root
            || reference.domain_id() != domain.raw()
            || reference.ref_key() == [0; 32]
            || reference.object_id() == [0; 32]
            || reference.ref_sequence() == 0
        {
            return Err(RawStoreFormatError::InvalidEntryValue);
        }
        Ok(RawStoreVerifiedRefRead {
            store_id: self.store_id,
            anchor_generation: self.anchor_generation,
            ref_root: self.ref_root,
            domain,
            ref_key: reference.ref_key(),
            object_id: reference.object_id(),
            ref_sequence: reference.ref_sequence(),
        })
    }
}

/// One current-generation business Ref proven against the exact mounted Ref root.
///
/// It is an authority-free observation. In particular, it cannot authorize access to the
/// referenced object without the separate same-domain internal claim lookup.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreVerifiedRefRead {
    store_id: [u8; 32],
    anchor_generation: u64,
    ref_root: RawStoreRootPair,
    domain: RawStoreDomainId,
    ref_key: [u8; 32],
    object_id: [u8; 32],
    ref_sequence: u64,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreVerifiedRefRead {
    pub const fn store_id(self) -> [u8; 32] {
        self.store_id
    }

    pub const fn anchor_generation(self) -> u64 {
        self.anchor_generation
    }

    pub const fn ref_root(self) -> RawStoreRootPair {
        self.ref_root
    }

    pub const fn domain(self) -> RawStoreDomainId {
        self.domain
    }

    pub const fn ref_key(self) -> [u8; 32] {
        self.ref_key
    }

    pub const fn object_id(self) -> [u8; 32] {
        self.object_id
    }

    pub const fn ref_sequence(self) -> u64 {
        self.ref_sequence
    }
}

#[cfg(feature = "raw-store-format")]
impl RawStorePhysicalPageClosure {
    pub const fn store_id(self) -> [u8; 32] {
        self.store_id
    }

    pub const fn anchor_generation(self) -> u64 {
        self.anchor_generation
    }

    pub const fn transaction_offset(self) -> u64 {
        self.transaction_offset
    }

    pub const fn transaction_digest(self) -> [u8; 32] {
        self.transaction_digest
    }

    pub const fn write_set_page_count(self) -> u64 {
        self.write_set_page_count
    }

    pub const fn write_set_digest(self) -> [u8; 32] {
        self.write_set_digest
    }

    pub const fn segment_count(self) -> u64 {
        self.segment_count
    }

    pub const fn live_pages(self) -> u64 {
        self.live_pages
    }

    pub const fn charged_pages(self) -> u64 {
        self.charged_pages
    }
}

/// Fully admitted generation-local mount facts together with the exact physical ledger that
/// proved them.
///
/// This owner deliberately retains the caller's ledger scratch for the mounted generation. The
/// closure is still authority-free, but later COW authoring must consume these exact per-segment
/// generation, charge and current/base page facts instead of reconstructing a second inventory.
/// Dropping the owner scrubs the borrowed ledger through `RawStorePhysicalPageLedger::drop`.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreAdmittedGeneration<'scratch> {
    physical: RawStorePhysicalPageLedger<'scratch>,
    closure: RawStorePhysicalPageClosure,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreAdmittedGeneration<'_> {
    pub const fn physical_closure(&self) -> RawStorePhysicalPageClosure {
        self.closure
    }

    pub const fn anchor(&self) -> RawStoreAnchor {
        self.physical.anchor
    }

    pub const fn ref_relation_closure(&self) -> RawStoreRefRelationClosure {
        RawStoreRefRelationClosure {
            store_id: self.physical.anchor.store_id,
            anchor_generation: self.physical.anchor.anchor_generation,
            committed_capacity_bytes: self.physical.anchor.committed_capacity_bytes,
            object_root: self.physical.current_trees
                [raw_store_tree_index(RawStoreTreeKind::Object)]
            .root,
            ref_root: self.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Ref)].root,
            business_ref_count: self.physical.observed_current_business_refs,
            object_claim_count: self.physical.observed_current_object_claims,
            logical_charged_bytes: self.physical.logical_claimed_bytes,
        }
    }

    pub const fn current_object_tree_closure(&self) -> Option<RawStoreTreeClosure> {
        self.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Object)].closure
    }

    pub const fn current_ref_tree_closure(&self) -> Option<RawStoreTreeClosure> {
        self.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Ref)].closure
    }

    pub const fn current_receipt_tree_closure(&self) -> Option<RawStoreTreeClosure> {
        self.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Receipt)].closure
    }

    pub fn begin_mutation_admission<'path>(
        &self,
        intent: RawStoreMutationIntent,
        path_scratch: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    ) -> Result<RawStoreMutationAdmissionVerifier<'path>, RawStoreFormatError> {
        RawStoreMutationAdmissionVerifier::new(
            self.anchor(),
            self.current_receipt_tree_closure(),
            intent,
            path_scratch,
        )
    }

    pub fn begin_ref_cas_match<'path>(
        &self,
        intent: RawStoreRefCasIntent,
        path_scratch: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    ) -> Result<RawStoreRefCasVerifier<'path>, RawStoreFormatError> {
        RawStoreRefCasVerifier::new(
            self.anchor(),
            self.current_ref_tree_closure(),
            self.ref_relation_closure(),
            intent,
            path_scratch,
        )
    }

    pub fn begin_object_release_claim_match<'path>(
        &self,
        intent: RawStoreObjectReleaseIntent,
        path_scratch: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    ) -> Result<RawStoreObjectReleaseClaimVerifier<'path>, RawStoreFormatError> {
        RawStoreObjectReleaseClaimVerifier::new(
            self.anchor(),
            self.current_ref_tree_closure(),
            self.ref_relation_closure(),
            intent,
            path_scratch,
        )
    }

    pub fn begin_object_put_claim_match<'path>(
        &self,
        intent: RawStoreObjectPutIntent,
        path_scratch: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    ) -> Result<RawStoreObjectPutClaimVerifier<'path>, RawStoreFormatError> {
        RawStoreObjectPutClaimVerifier::new(
            self.anchor(),
            self.current_ref_tree_closure(),
            self.ref_relation_closure(),
            intent,
            path_scratch,
        )
    }

    pub fn begin_object_put_object_match<'path>(
        &self,
        intent: RawStoreObjectPutIntent,
        path_scratch: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    ) -> Result<RawStoreObjectPutObjectVerifier<'path>, RawStoreFormatError> {
        RawStoreObjectPutObjectVerifier::new(
            self.anchor(),
            self.current_object_tree_closure(),
            self.ref_relation_closure(),
            self.physical.expected_current_object_records,
            intent,
            path_scratch,
        )
    }
}

/// Caller-owned metadata scratch for one COW Allocation-tree page authored by a BootSession
/// transition. It contains no page bytes and grants no write authority.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreAllocationAuthoringPage {
    offset: u64,
    digest: [u8; 32],
    maximum_key: [u8; 40],
    source_start: u32,
    source_count: u32,
    level: u8,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreAllocationAuthoringPage {
    pub const EMPTY: Self = Self {
        offset: 0,
        digest: [0; 32],
        maximum_key: [0; 40],
        source_start: 0,
        source_count: 0,
        level: 0,
    };
}

/// Caller-owned metadata for one deterministically placed Receipt path-copy page.
///
/// This is an authority-free implementation fact, not an on-disk structure. Public callers may
/// only provide `EMPTY` scratch; offsets, segment generations, source slices and digests are
/// derived from the admitted generation and its authenticated Receipt path.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreReceiptAuthoringPage {
    offset: u64,
    segment_generation: u64,
    digest: [u8; 32],
    maximum_key: [u8; 40],
    entry_start: u16,
    entry_count: u16,
    replacement_index: u16,
    source_path_index: u8,
    child_start: u8,
    child_count: u8,
    level: u8,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreReceiptAuthoringPage {
    pub const EMPTY: Self = Self {
        offset: 0,
        segment_generation: 0,
        digest: [0; 32],
        maximum_key: [0; 40],
        entry_start: 0,
        entry_count: 0,
        replacement_index: 0,
        source_path_index: u8::MAX,
        child_start: 0,
        child_count: 0,
        level: 0,
    };
}

/// Caller-owned metadata for one deterministically placed Object insertion path-copy page.
///
/// This is an authority-free layout scratch record. The admitted generation and the proposed
/// immutable record derive every field; callers cannot use it to request Object replacement.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreObjectAuthoringPage {
    offset: u64,
    segment_generation: u64,
    digest: [u8; 32],
    minimum_key: [u8; 40],
    maximum_key: [u8; 40],
    entry_start: u16,
    entry_count: u16,
    replacement_index: u16,
    source_path_index: u8,
    child_start: u8,
    child_count: u8,
    level: u8,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectAuthoringPage {
    pub const EMPTY: Self = Self {
        offset: 0,
        segment_generation: 0,
        digest: [0; 32],
        minimum_key: [0; 40],
        maximum_key: [0; 40],
        entry_start: 0,
        entry_count: 0,
        replacement_index: 0,
        source_path_index: u8::MAX,
        child_start: 0,
        child_count: 0,
        level: 0,
    };
}

/// Caller-owned metadata for one deterministically placed Ref path-copy page.
///
/// Like Receipt authoring metadata, this is not an on-disk structure and carries no reservation
/// or write authority. The admitted generation derives every field after the Receipt layout has
/// fixed the canonical prefix of the same generation.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreRefAuthoringPage {
    offset: u64,
    segment_generation: u64,
    digest: [u8; 32],
    minimum_key: [u8; 40],
    maximum_key: [u8; 40],
    entry_start: u16,
    entry_count: u16,
    replacement_index: u16,
    source_path_index: u8,
    child_start: u8,
    child_count: u8,
    level: u8,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreRefAuthoringPage {
    pub const EMPTY: Self = Self {
        offset: 0,
        segment_generation: 0,
        digest: [0; 32],
        minimum_key: [0; 40],
        maximum_key: [0; 40],
        entry_start: 0,
        entry_count: 0,
        replacement_index: 0,
        source_path_index: u8::MAX,
        child_start: 0,
        child_count: 0,
        level: 0,
    };
}

/// One fully rendered write-set page that must be written before the transaction page.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreAuthoredPage {
    offset: u64,
    kind: RawStorePageKind,
    digest: [u8; 32],
}

#[cfg(feature = "raw-store-format")]
impl RawStoreAuthoredPage {
    pub const fn offset(self) -> u64 {
        self.offset
    }

    pub const fn kind(self) -> RawStorePageKind {
        self.kind
    }

    pub const fn digest(self) -> [u8; 32] {
        self.digest
    }
}

/// Common authority-free persistence surface of one complete raw-store generation plan.
///
/// Implementations expose three distinct durability shapes: the canonical write set, the
/// transaction page, and the inactive anchor. This trait grants no Block endpoint or Flush
/// authority; the trusted raw-store runtime is the only component allowed to interpret it as the
/// two-Flush protocol.
#[cfg(feature = "raw-store-format")]
pub trait RawStoreDurableGenerationPlan {
    fn proposed_anchor(&self) -> RawStoreAnchor;

    fn write_set_page_count(&self) -> usize;

    fn render_write_set_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError>;

    fn transaction_offset(&self) -> u64;

    fn render_transaction_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError>;

    fn inactive_anchor_offset(&self) -> u64;

    fn render_inactive_anchor_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError>;
}

/// Authority-free COW plan for the mandatory boot-time session transition.
///
/// The plan is derived only from one admitted generation. It chooses `Open` for a Closed base and
/// `RecoverOpen` for an Open/RecoveredOpen base, derives the internal operation id and request
/// digest, renders the exact write-set pages in ascending physical-offset order, and exposes the
/// transaction and inactive-anchor pages as separate durability phases. It performs no I/O and
/// cannot publish the proposed anchor.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreBootSessionPlan<'scratch, 'plan> {
    admitted: RawStoreAdmittedGeneration<'scratch>,
    tree_pages: &'plan [RawStoreAllocationAuthoringPage],
    operation: RawStoreTransactionOperation,
    proposed_anchor: RawStoreAnchor,
    // The canonical transaction tail is zero; its digest is already bound by proposed_anchor.
    transaction_header: [u8; RAW_STORE_TRANSACTION_HEADER_BYTES],
    transaction_offset: u64,
    activated_segment_count: usize,
}

#[cfg(feature = "raw-store-format")]
impl<'scratch> RawStoreAdmittedGeneration<'scratch> {
    pub fn plan_boot_session<'plan>(
        self,
        page_scratch: &'plan mut [RawStoreAllocationAuthoringPage],
    ) -> Result<RawStoreBootSessionPlan<'scratch, 'plan>, RawStoreFormatError> {
        build_raw_store_boot_session_plan(self, page_scratch)
    }
}

#[cfg(feature = "raw-store-format")]
impl<'scratch, 'plan> RawStoreBootSessionPlan<'scratch, 'plan> {
    pub const fn operation(&self) -> RawStoreTransactionOperation {
        self.operation
    }

    pub const fn proposed_anchor(&self) -> RawStoreAnchor {
        self.proposed_anchor
    }

    pub const fn transaction_offset(&self) -> u64 {
        self.transaction_offset
    }

    pub const fn write_set_page_count(&self) -> usize {
        self.tree_pages.len() + self.activated_segment_count
    }

    pub const fn inactive_anchor_offset(&self) -> u64 {
        if self.admitted.physical.active_anchor_index == 0 {
            RAW_STORE_ANCHOR_B_OFFSET
        } else {
            RAW_STORE_ANCHOR_A_OFFSET
        }
    }

    pub fn render_inactive_anchor_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        self.proposed_anchor.encode_into(output)
    }

    pub fn render_transaction_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        render_raw_store_transaction(&self.transaction_header, self.proposed_anchor, output)
    }

    /// Promote the linearly owned base ledger to the authored generation after the trusted caller
    /// has made this plan's inactive anchor durable.
    ///
    /// This method is still authority-free: it neither performs nor proves I/O. The raw-store
    /// root must keep it behind its private second-Flush success edge. Consuming `self` prevents
    /// the base owner from being reused beside the proposed owner; any validation failure drops
    /// and scrubs the single borrowed physical ledger. The caller-owned page is overwritten with
    /// canonical transaction bytes; its prior contents are never evidence of durability.
    pub fn promote_after_durable(
        mut self,
        page_scratch: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAdmittedGeneration<'scratch>, RawStoreFormatError> {
        promote_raw_store_boot_session(
            &mut self.admitted,
            self.tree_pages,
            self.transaction_offset,
            self.proposed_anchor,
            &self.transaction_header,
            page_scratch,
        )?;
        Ok(self.admitted)
    }

    pub fn render_write_set_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        let pages =
            RawStoreGenerationPagePlan::boot_session(self.tree_pages, self.transaction_offset);
        let source = self
            .write_set_source(ordinal)
            .ok_or(RawStoreFormatError::InvalidWriteSet)?;
        let (offset, kind, expected_digest) = match source {
            RawStoreBootSessionPageSource::SegmentHeader(segment_index) => {
                let fact = raw_store_proposed_segment_fact(
                    &self.admitted.physical,
                    pages,
                    self.proposed_anchor.anchor_generation,
                    segment_index,
                )?;
                encode_raw_store_segment_header(
                    self.proposed_anchor.store_id,
                    segment_index as u64,
                    fact.segment_generation,
                    fact.activated_anchor_generation,
                    output,
                )?;
                (
                    raw_store_segment_offset(segment_index)?,
                    RawStorePageKind::SegmentHeader,
                    fact.header_digest,
                )
            }
            RawStoreBootSessionPageSource::AllocationTree(page_index) => {
                encode_raw_store_allocation_page(
                    &self.admitted.physical,
                    pages,
                    self.proposed_anchor.anchor_generation,
                    page_index,
                    output,
                )?;
                (
                    self.tree_pages[page_index].offset,
                    RawStorePageKind::AllocationTree,
                    self.tree_pages[page_index].digest,
                )
            }
        };
        let actual_digest = raw_store_page_digest(kind, output)?;
        if !constant_time_eq::constant_time_eq_32(&actual_digest, &expected_digest) {
            return Err(RawStoreFormatError::InvalidPageDigest);
        }
        Ok(RawStoreAuthoredPage {
            offset,
            kind,
            digest: expected_digest,
        })
    }

    fn write_set_source(&self, ordinal: usize) -> Option<RawStoreBootSessionPageSource> {
        let pages =
            RawStoreGenerationPagePlan::boot_session(self.tree_pages, self.transaction_offset);
        let mut lower_offset = None;
        let mut source = None;
        for _ in 0..=ordinal {
            let mut next: Option<(u64, RawStoreBootSessionPageSource)> = None;
            for segment_index in 0..self.admitted.physical.segments.len() {
                if raw_store_segment_is_activated(&self.admitted.physical, pages, segment_index) {
                    raw_store_choose_next_source(
                        &mut next,
                        lower_offset,
                        raw_store_segment_offset(segment_index).ok()?,
                        RawStoreBootSessionPageSource::SegmentHeader(segment_index),
                    );
                }
            }
            for (page_index, page) in self.tree_pages.iter().enumerate() {
                raw_store_choose_next_source(
                    &mut next,
                    lower_offset,
                    page.offset,
                    RawStoreBootSessionPageSource::AllocationTree(page_index),
                );
            }
            let (offset, next_source) = next?;
            lower_offset = Some(offset);
            source = Some(next_source);
        }
        source
    }
}

#[cfg(feature = "raw-store-format")]
impl RawStoreDurableGenerationPlan for RawStoreBootSessionPlan<'_, '_> {
    fn proposed_anchor(&self) -> RawStoreAnchor {
        RawStoreBootSessionPlan::proposed_anchor(self)
    }

    fn write_set_page_count(&self) -> usize {
        RawStoreBootSessionPlan::write_set_page_count(self)
    }

    fn render_write_set_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        RawStoreBootSessionPlan::render_write_set_page(self, ordinal, output)
    }

    fn transaction_offset(&self) -> u64 {
        RawStoreBootSessionPlan::transaction_offset(self)
    }

    fn render_transaction_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        RawStoreBootSessionPlan::render_transaction_page(self, output)
    }

    fn inactive_anchor_offset(&self) -> u64 {
        RawStoreBootSessionPlan::inactive_anchor_offset(self)
    }

    fn render_inactive_anchor_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        RawStoreBootSessionPlan::render_inactive_anchor_page(self, output)
    }
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy)]
enum RawStoreBootSessionPageSource {
    SegmentHeader(usize),
    AllocationTree(usize),
}

/// Generation-local physical page ledger. It owns no I/O, memory or mount authority.
#[cfg(feature = "raw-store-format")]
pub struct RawStorePhysicalPageLedger<'scratch> {
    active_anchor_index: u8,
    anchor: RawStoreAnchor,
    segments: &'scratch mut [RawStoreSegmentPageLedger],
    observed_live_pages: u64,
    selected_transaction_offset: u64,
    selected_transaction_digest: [u8; 32],
    current_trees: [RawStoreTreeClaimProgress; 4],
    base_trees: [RawStoreTreeClaimProgress; 4],
    expected_current_object_records: u64,
    observed_current_object_records: u64,
    current_object_records_closed: bool,
    selected_base_anchor_generation: u64,
    observed_object_merge_records: u64,
    observed_existing_object_records: u64,
    observed_new_object_records: u64,
    object_merge_closed: bool,
    expected_current_ref_entries: u64,
    observed_current_ref_bindings: u64,
    observed_current_business_refs: u64,
    observed_current_object_claims: u64,
    logical_claimed_bytes: u64,
    current_ref_bindings_closed: bool,
    last_ref_key: [u8; 40],
    has_ref_key: bool,
    transaction_receipt_closed: bool,
}

#[cfg(feature = "raw-store-format")]
impl<'scratch> RawStorePhysicalPageLedger<'scratch> {
    fn new(
        active_anchor_index: u8,
        anchor: RawStoreAnchor,
        segments: &'scratch mut [RawStoreSegmentPageLedger],
    ) -> Result<Self, RawStoreFormatError> {
        let segment_count =
            (anchor.committed_capacity_bytes - RAW_STORE_ARENA_OFFSET) / RAW_STORE_SEGMENT_BYTES;
        if active_anchor_index > 1 || usize::try_from(segment_count).ok() != Some(segments.len()) {
            return Err(RawStoreFormatError::AllocationScratchMismatch);
        }
        segments.fill(RawStoreSegmentPageLedger::EMPTY);
        let current_trees = [
            RawStoreTreeClaimProgress::new(
                RawStoreTreeKind::Allocation,
                raw_store_anchor_root(anchor, RawStoreTreeKind::Allocation),
            ),
            RawStoreTreeClaimProgress::new(
                RawStoreTreeKind::Object,
                raw_store_anchor_root(anchor, RawStoreTreeKind::Object),
            ),
            RawStoreTreeClaimProgress::new(
                RawStoreTreeKind::Ref,
                raw_store_anchor_root(anchor, RawStoreTreeKind::Ref),
            ),
            RawStoreTreeClaimProgress::new(
                RawStoreTreeKind::Receipt,
                raw_store_anchor_root(anchor, RawStoreTreeKind::Receipt),
            ),
        ];
        Ok(Self {
            active_anchor_index,
            anchor,
            segments,
            observed_live_pages: 0,
            selected_transaction_offset: 0,
            selected_transaction_digest: [0; 32],
            current_trees,
            base_trees: [
                RawStoreTreeClaimProgress::new(
                    RawStoreTreeKind::Allocation,
                    RawStoreRootPair {
                        offset: 0,
                        digest: [0; 32],
                    },
                ),
                RawStoreTreeClaimProgress::new(
                    RawStoreTreeKind::Object,
                    RawStoreRootPair {
                        offset: 0,
                        digest: [0; 32],
                    },
                ),
                RawStoreTreeClaimProgress::new(
                    RawStoreTreeKind::Ref,
                    RawStoreRootPair {
                        offset: 0,
                        digest: [0; 32],
                    },
                ),
                RawStoreTreeClaimProgress::new(
                    RawStoreTreeKind::Receipt,
                    RawStoreRootPair {
                        offset: 0,
                        digest: [0; 32],
                    },
                ),
            ],
            expected_current_object_records: 0,
            observed_current_object_records: 0,
            current_object_records_closed: current_trees
                [raw_store_tree_index(RawStoreTreeKind::Object)]
            .closed,
            selected_base_anchor_generation: 0,
            observed_object_merge_records: 0,
            observed_existing_object_records: 0,
            observed_new_object_records: 0,
            object_merge_closed: anchor.anchor_generation == 1,
            expected_current_ref_entries: 0,
            observed_current_ref_bindings: 0,
            observed_current_business_refs: 0,
            observed_current_object_claims: 0,
            logical_claimed_bytes: 0,
            current_ref_bindings_closed: current_trees[raw_store_tree_index(RawStoreTreeKind::Ref)]
                .closed,
            last_ref_key: [0; 40],
            has_ref_key: false,
            transaction_receipt_closed: anchor.anchor_generation == 1,
        })
    }

    fn selected_transaction_is_absent(&self) -> bool {
        self.selected_transaction_offset == 0 && digest_is_zero(&self.selected_transaction_digest)
    }

    fn selected_transaction_is_present(&self) -> bool {
        self.selected_transaction_offset != 0 && !digest_is_zero(&self.selected_transaction_digest)
    }

    fn selected_transaction_matches(&self, selected: RawStoreSelectedTransaction<'_>) -> bool {
        let transaction = selected.transaction();
        self.selected_transaction_is_present()
            && selected.anchor() == self.anchor
            && transaction.self_offset() == self.selected_transaction_offset
            && constant_time_eq::constant_time_eq_32(
                &transaction.page_digest(),
                &self.selected_transaction_digest,
            )
    }

    fn claim_page(
        &mut self,
        offset: u64,
        segment_generation: u64,
        role: u8,
        scope: u8,
    ) -> Result<(), RawStoreFormatError> {
        if !(1..=RAW_STORE_PAGE_ROLE_OBJECT_RECORD).contains(&role)
            || scope == 0
            || scope & !(RAW_STORE_PAGE_CLAIM_CURRENT | RAW_STORE_PAGE_CLAIM_BASE) != 0
        {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let relative = offset
            .checked_sub(RAW_STORE_ARENA_OFFSET)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        let segment_index = relative / RAW_STORE_SEGMENT_BYTES;
        let page_index = (relative % RAW_STORE_SEGMENT_BYTES) / RAW_STORE_PAGE_BYTES as u64;
        if relative % RAW_STORE_PAGE_BYTES as u64 != 0
            || page_index == 0
            || page_index as usize > RAW_STORE_SEGMENT_DATA_PAGE_COUNT
        {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let segment = self
            .segments
            .get_mut(segment_index as usize)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        if segment.segment_generation != 0 && segment.segment_generation != segment_generation {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let claim = &mut segment.claims[page_index as usize - 1];
        if *claim & RAW_STORE_PAGE_CLAIM_ROLE_MASK != 0 {
            if *claim & RAW_STORE_PAGE_CLAIM_ROLE_MASK != role {
                return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
            }
            if *claim & scope == scope {
                return Err(RawStoreFormatError::PhysicalPageClaimDuplicate);
            }
            *claim |= scope;
            return Ok(());
        }
        let next_segment_live = segment
            .observed_live_pages
            .checked_add(1)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        if segment.inventory_present && next_segment_live > segment.expected_live_pages {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let next_total_live = self
            .observed_live_pages
            .checked_add(1)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;

        segment.segment_generation = segment_generation;
        segment.observed_live_pages = next_segment_live;
        *claim = role | scope;
        self.observed_live_pages = next_total_live;
        Ok(())
    }

    fn page_claim(&self, offset: u64) -> Result<u8, RawStoreFormatError> {
        let relative = offset
            .checked_sub(RAW_STORE_ARENA_OFFSET)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        let segment_index = relative / RAW_STORE_SEGMENT_BYTES;
        let page_index = (relative % RAW_STORE_SEGMENT_BYTES) / RAW_STORE_PAGE_BYTES as u64;
        if relative % RAW_STORE_PAGE_BYTES as u64 != 0
            || page_index == 0
            || page_index as usize > RAW_STORE_SEGMENT_DATA_PAGE_COUNT
        {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        self.segments
            .get(segment_index as usize)
            .map(|segment| segment.claims[page_index as usize - 1])
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)
    }

    fn claim_current_allocation_tree(
        &mut self,
        page: RawStoreTreePageView<'_>,
    ) -> Result<(), RawStoreFormatError> {
        self.claim_page(
            page.self_offset(),
            page.segment_generation(),
            RAW_STORE_PAGE_ROLE_ALLOCATION_TREE,
            RAW_STORE_PAGE_CLAIM_CURRENT,
        )?;
        self.current_trees[raw_store_tree_index(RawStoreTreeKind::Allocation)]
            .observe(page.level() == 0)
    }

    fn close_current_allocation_tree(
        &mut self,
        tree: RawStoreTreeClosure,
    ) -> Result<(), RawStoreFormatError> {
        self.current_trees[raw_store_tree_index(RawStoreTreeKind::Allocation)].close(tree)
    }

    pub fn observe_selected_transaction(
        &mut self,
        selected: RawStoreSelectedTransaction<'_>,
    ) -> Result<(), RawStoreFormatError> {
        let allocation_index = raw_store_tree_index(RawStoreTreeKind::Allocation);
        if !self.selected_transaction_is_absent()
            || selected.anchor() != self.anchor
            || !self.current_trees[allocation_index].closed
        {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let transaction = selected.transaction();
        self.claim_page(
            transaction.self_offset(),
            transaction.segment_generation(),
            RAW_STORE_PAGE_ROLE_TRANSACTION,
            RAW_STORE_PAGE_CLAIM_CURRENT,
        )?;

        self.base_trees = [
            RawStoreTreeClaimProgress::new(
                RawStoreTreeKind::Allocation,
                transaction.base_root(RawStoreTreeKind::Allocation),
            ),
            RawStoreTreeClaimProgress::new(
                RawStoreTreeKind::Object,
                transaction.base_root(RawStoreTreeKind::Object),
            ),
            RawStoreTreeClaimProgress::new(
                RawStoreTreeKind::Ref,
                transaction.base_root(RawStoreTreeKind::Ref),
            ),
            RawStoreTreeClaimProgress::new(
                RawStoreTreeKind::Receipt,
                transaction.base_root(RawStoreTreeKind::Receipt),
            ),
        ];
        if self.base_trees[allocation_index].root == self.current_trees[allocation_index].root {
            for segment in self.segments.iter_mut() {
                for claim in segment.claims.iter_mut() {
                    if *claim & RAW_STORE_PAGE_CLAIM_ROLE_MASK
                        == RAW_STORE_PAGE_ROLE_ALLOCATION_TREE
                        && *claim & RAW_STORE_PAGE_CLAIM_CURRENT != 0
                    {
                        *claim |= RAW_STORE_PAGE_CLAIM_BASE;
                    }
                }
            }
            self.base_trees[allocation_index] = self.current_trees[allocation_index];
        }
        self.selected_base_anchor_generation = transaction.base_anchor_generation();
        self.object_merge_closed = false;
        let receipt_index = raw_store_tree_index(RawStoreTreeKind::Receipt);
        self.transaction_receipt_closed = raw_store_receipt_relation_initially_closed(
            transaction.operation(),
            self.current_trees[receipt_index].root,
            self.base_trees[receipt_index].root,
        );
        self.selected_transaction_offset = transaction.self_offset();
        self.selected_transaction_digest = transaction.page_digest();
        Ok(())
    }

    pub fn observe_tree_page(
        &mut self,
        walked: RawStoreWalkedTreePage<'_>,
    ) -> Result<(), RawStoreFormatError> {
        if !self.selected_transaction_is_present() {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let page = walked.view();
        let index = raw_store_tree_index(page.kind());
        let current = self.current_trees[index].matches(page.kind(), walked.root());
        let base = self.base_trees[index].matches(page.kind(), walked.root());
        if !current && !base {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let prior_claim = self.page_claim(page.self_offset())?;
        if page.kind() == RawStoreTreeKind::Receipt
            && current
            && !base
            && !self.base_trees[index].closed
        {
            // Distinct Receipt roots must be walked base-first. Otherwise a shared descendant
            // could be mistaken for a current-only page before its older provenance is known.
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        if page.kind() == RawStoreTreeKind::Receipt && page.level() == 0 {
            // A page reachable from both roots is constrained by the older base generation. This
            // derives provenance from authenticated root membership rather than from the caller.
            let receipt_generation_ceiling = if base || prior_claim & RAW_STORE_PAGE_CLAIM_BASE != 0
            {
                self.selected_base_anchor_generation
            } else {
                self.anchor.anchor_generation
            };
            if receipt_generation_ceiling == 0 {
                return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
            }
            for entry_index in 0..usize::from(page.entry_count()) {
                let receipt = walked
                    .receipt_entry(entry_index)
                    .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
                if receipt.anchor_generation() > receipt_generation_ceiling {
                    return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
                }
            }
        }
        let scope = if current {
            RAW_STORE_PAGE_CLAIM_CURRENT
        } else {
            0
        } | if base { RAW_STORE_PAGE_CLAIM_BASE } else { 0 };
        let next_expected_current_object_records =
            if current && page.kind() == RawStoreTreeKind::Object && page.level() == 0 {
                Some(
                    self.expected_current_object_records
                        .checked_add(u64::from(page.entry_count()))
                        .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?,
                )
            } else {
                None
            };
        let next_expected_current_ref_entries =
            if current && page.kind() == RawStoreTreeKind::Ref && page.level() == 0 {
                Some(
                    self.expected_current_ref_entries
                        .checked_add(u64::from(page.entry_count()))
                        .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?,
                )
            } else {
                None
            };
        self.claim_page(
            page.self_offset(),
            page.segment_generation(),
            raw_store_tree_page_role(page.kind()),
            scope,
        )?;
        if current {
            self.current_trees[index].observe(page.level() == 0)?;
        }
        if base {
            self.base_trees[index].observe(page.level() == 0)?;
        }
        if let Some(next) = next_expected_current_object_records {
            self.expected_current_object_records = next;
        }
        if let Some(next) = next_expected_current_ref_entries {
            self.expected_current_ref_entries = next;
        }
        Ok(())
    }

    pub fn close_tree(&mut self, tree: RawStoreTreeClosure) -> Result<(), RawStoreFormatError> {
        if !self.selected_transaction_is_present() {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let index = raw_store_tree_index(tree.kind());
        let root = RawStoreRootPair {
            offset: tree.root_offset(),
            digest: tree.root_digest(),
        };
        let current = self.current_trees[index].matches(tree.kind(), root);
        let base = self.base_trees[index].matches(tree.kind(), root);
        if !current && !base {
            return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
        }
        if current {
            self.current_trees[index].close(tree)?;
        }
        if base {
            self.base_trees[index].close(tree)?;
        }
        Ok(())
    }

    pub fn observe_current_object_record(
        &mut self,
        entry: RawStoreWalkedObjectEntry,
        header: RawStoreObjectHeaderView<'_>,
    ) -> Result<(), RawStoreFormatError> {
        let object_index = raw_store_tree_index(RawStoreTreeKind::Object);
        let next_observed = self
            .observed_current_object_records
            .checked_add(1)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        if !self.selected_transaction_is_present()
            || self.current_object_records_closed
            || entry.root() != self.current_trees[object_index].root
            || entry.header_offset() != header.self_offset()
            || entry.object_id() != header.object_id()
            || entry.payload_bytes() != header.payload_bytes()
            || entry.record_pages() != header.record_pages()
            || !constant_time_eq::constant_time_eq_32(&entry.header_digest(), &header.page_digest())
            || header.created_anchor_generation() > self.anchor.anchor_generation
        {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        self.claim_current_object_record(header)?;
        self.observed_current_object_records = next_observed;
        Ok(())
    }

    pub fn close_current_object_records(&mut self) -> Result<(), RawStoreFormatError> {
        let object_index = raw_store_tree_index(RawStoreTreeKind::Object);
        if !self.selected_transaction_is_present()
            || self.current_object_records_closed
            || !self.current_trees[object_index].closed
            || self.observed_current_object_records != self.expected_current_object_records
        {
            return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
        }
        self.current_object_records_closed = true;
        Ok(())
    }

    fn claim_current_object_record(
        &mut self,
        header: RawStoreObjectHeaderView<'_>,
    ) -> Result<(), RawStoreFormatError> {
        let relative = header
            .self_offset()
            .checked_sub(RAW_STORE_ARENA_OFFSET)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        let segment_index = relative / RAW_STORE_SEGMENT_BYTES;
        let first_page_index = (relative % RAW_STORE_SEGMENT_BYTES) / RAW_STORE_PAGE_BYTES as u64;
        let record_pages = u64::from(header.record_pages());
        let final_page_index = first_page_index
            .checked_add(record_pages)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        if relative % RAW_STORE_PAGE_BYTES as u64 != 0
            || first_page_index == 0
            || final_page_index > RAW_STORE_SEGMENT_DATA_PAGE_COUNT as u64 + 1
        {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let segment = self
            .segments
            .get_mut(segment_index as usize)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        if segment.segment_generation != 0
            && segment.segment_generation != header.segment_generation()
        {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        for page_index in first_page_index..final_page_index {
            let claim = segment.claims[page_index as usize - 1];
            if claim & RAW_STORE_PAGE_CLAIM_ROLE_MASK != 0 {
                return Err(
                    if claim & RAW_STORE_PAGE_CLAIM_ROLE_MASK == RAW_STORE_PAGE_ROLE_OBJECT_RECORD {
                        RawStoreFormatError::PhysicalPageClaimDuplicate
                    } else {
                        RawStoreFormatError::PhysicalPageClaimMismatch
                    },
                );
            }
        }
        let record_pages = u16::try_from(record_pages)
            .map_err(|_| RawStoreFormatError::PhysicalPageClaimMismatch)?;
        let next_segment_live = segment
            .observed_live_pages
            .checked_add(record_pages)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        if segment.inventory_present && next_segment_live > segment.expected_live_pages {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let next_total_live = self
            .observed_live_pages
            .checked_add(u64::from(record_pages))
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;

        segment.segment_generation = header.segment_generation();
        segment.observed_live_pages = next_segment_live;
        for page_index in first_page_index..final_page_index {
            segment.claims[page_index as usize - 1] =
                RAW_STORE_PAGE_ROLE_OBJECT_RECORD | RAW_STORE_PAGE_CLAIM_CURRENT;
        }
        self.observed_live_pages = next_total_live;
        Ok(())
    }

    pub fn observe_object_merge_record(
        &mut self,
        merged: RawStoreMergedObjectEntry,
        header: RawStoreObjectHeaderView<'_>,
    ) -> Result<(), RawStoreFormatError> {
        let object_index = raw_store_tree_index(RawStoreTreeKind::Object);
        let entry = merged.entry();
        let next_records = self
            .observed_object_merge_records
            .checked_add(1)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        let next_classified = if merged.existed_in_base() {
            self.observed_existing_object_records.checked_add(1)
        } else {
            self.observed_new_object_records.checked_add(1)
        }
        .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        if !self.selected_transaction_is_present()
            || self.object_merge_closed
            || merged.current_root != self.current_trees[object_index].root
            || merged.base_root != self.base_trees[object_index].root
            || entry.header_offset() != header.self_offset()
            || entry.object_id() != header.object_id()
            || entry.payload_bytes() != header.payload_bytes()
            || entry.record_pages() != header.record_pages()
            || !constant_time_eq::constant_time_eq_32(&entry.header_digest(), &header.page_digest())
            || merged.existed_in_base()
                && header.created_anchor_generation() > self.selected_base_anchor_generation
        {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        self.mark_object_record_merged(header, merged.existed_in_base())?;
        self.observed_object_merge_records = next_records;
        if merged.existed_in_base() {
            self.observed_existing_object_records = next_classified;
        } else {
            self.observed_new_object_records = next_classified;
        }
        Ok(())
    }

    pub fn close_object_merge(
        &mut self,
        closure: RawStoreObjectMergeClosure,
    ) -> Result<(), RawStoreFormatError> {
        let object_index = raw_store_tree_index(RawStoreTreeKind::Object);
        if self.object_merge_closed
            || !self.current_object_records_closed
            || !self.current_trees[object_index].closed
            || !self.base_trees[object_index].closed
            || closure.current_root != self.current_trees[object_index].root
            || closure.base_root != self.base_trees[object_index].root
            || closure.current_records != self.expected_current_object_records
            || closure.current_records != self.observed_object_merge_records
            || closure.existing_records != self.observed_existing_object_records
            || closure.new_records != self.observed_new_object_records
        {
            return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
        }
        self.object_merge_closed = true;
        Ok(())
    }

    pub fn observe_current_ref_relation(
        &mut self,
        reference: RawStoreWalkedRefEntry,
        object: RawStoreWalkedObjectEntry,
        supporting_claim: Option<RawStoreWalkedRefEntry>,
    ) -> Result<(), RawStoreFormatError> {
        let ref_index = raw_store_tree_index(RawStoreTreeKind::Ref);
        let object_index = raw_store_tree_index(RawStoreTreeKind::Object);
        let key = reference.tree_key();
        let next_observed = self
            .observed_current_ref_bindings
            .checked_add(1)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        if !self.selected_transaction_is_present()
            || self.current_ref_bindings_closed
            || !self.current_trees[ref_index].closed
            || !self.current_trees[object_index].closed
            || !self.current_object_records_closed
            || !self.object_merge_closed
            || next_observed > self.expected_current_ref_entries
            || reference.root() != self.current_trees[ref_index].root
            || object.root() != self.current_trees[object_index].root
            || reference.object_id() != object.object_id()
            || self.has_ref_key
                && compare_tree_keys(RawStoreTreeKind::Ref, &self.last_ref_key, &key)
                    != core::cmp::Ordering::Less
        {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let business_domain = RawStoreDomainId::new(reference.domain_id());
        let claim_domain = RawStoreDomainId::from_claim_tree_domain(reference.domain_id());
        let (next_business_refs, next_object_claims, next_logical_charge) =
            match (business_domain, claim_domain, supporting_claim) {
                (Some(domain), None, Some(claim))
                    if reference.ref_sequence() <= self.anchor.anchor_generation
                        && claim.root() == self.current_trees[ref_index].root
                        && claim.domain_id() == domain.claim_tree_domain_raw()
                        && claim.ref_key() == reference.object_id()
                        && claim.object_id() == reference.object_id()
                        && claim.ref_sequence() == 1 =>
                {
                    (
                        self.observed_current_business_refs
                            .checked_add(1)
                            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?,
                        self.observed_current_object_claims,
                        self.logical_claimed_bytes,
                    )
                }
                (None, Some(_), None)
                    if reference.ref_key() == reference.object_id()
                        && reference.ref_sequence() == 1 =>
                {
                    let charge = u64::from(object.record_pages())
                        .checked_mul(RAW_STORE_PAGE_BYTES as u64)
                        .ok_or(RawStoreFormatError::AllocationChargeMismatch)?;
                    (
                        self.observed_current_business_refs,
                        self.observed_current_object_claims
                            .checked_add(1)
                            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?,
                        self.logical_claimed_bytes
                            .checked_add(charge)
                            .ok_or(RawStoreFormatError::AllocationChargeMismatch)?,
                    )
                }
                _ => return Err(RawStoreFormatError::PhysicalPageClaimMismatch),
            };
        self.observed_current_ref_bindings = next_observed;
        self.observed_current_business_refs = next_business_refs;
        self.observed_current_object_claims = next_object_claims;
        self.logical_claimed_bytes = next_logical_charge;
        self.last_ref_key = key;
        self.has_ref_key = true;
        Ok(())
    }

    pub fn close_current_ref_bindings(&mut self) -> Result<(), RawStoreFormatError> {
        let ref_index = raw_store_tree_index(RawStoreTreeKind::Ref);
        let object_index = raw_store_tree_index(RawStoreTreeKind::Object);
        let classified = self
            .observed_current_business_refs
            .checked_add(self.observed_current_object_claims)
            .ok_or(RawStoreFormatError::IncompletePhysicalPageClaims)?;
        if self.current_ref_bindings_closed
            || !self.current_trees[ref_index].closed
            || !self.current_trees[object_index].closed
            || !self.current_object_records_closed
            || !self.object_merge_closed
            || self.observed_current_ref_bindings != self.expected_current_ref_entries
            || classified != self.observed_current_ref_bindings
            || (self.observed_current_object_claims == 0) != (self.logical_claimed_bytes == 0)
            || self.logical_claimed_bytes % RAW_STORE_PAGE_BYTES as u64 != 0
        {
            return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
        }
        self.current_ref_bindings_closed = true;
        Ok(())
    }

    pub fn observe_transaction_receipt(
        &mut self,
        selected: RawStoreSelectedTransaction<'_>,
        receipt: RawStoreWalkedReceiptEntry,
    ) -> Result<(), RawStoreFormatError> {
        let receipt_index = raw_store_tree_index(RawStoreTreeKind::Receipt);
        let transaction = selected.transaction();
        if !self.selected_transaction_matches(selected)
            || self.transaction_receipt_closed
            || !matches!(
                transaction.operation(),
                RawStoreTransactionOperation::ObjectPut
                    | RawStoreTransactionOperation::RefCompareExchange
                    | RawStoreTransactionOperation::ObjectRelease
            )
            || !self.current_trees[receipt_index].closed
            || self.current_trees[receipt_index].root == self.base_trees[receipt_index].root
            || receipt.root() != self.current_trees[receipt_index].root
            || receipt.domain_id() != transaction.store_domain_id()
            || receipt.operation_id() != transaction.operation_id()
            || !constant_time_eq::constant_time_eq_32(
                &receipt.request_digest(),
                &transaction.request_digest(),
            )
            || receipt.operation() != transaction.operation()
            || receipt.anchor_generation() != self.anchor.anchor_generation
            || receipt.operation_id() > receipt.anchor_generation()
        {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        self.transaction_receipt_closed = true;
        Ok(())
    }

    fn mark_object_record_merged(
        &mut self,
        header: RawStoreObjectHeaderView<'_>,
        existed_in_base: bool,
    ) -> Result<(), RawStoreFormatError> {
        let relative = header
            .self_offset()
            .checked_sub(RAW_STORE_ARENA_OFFSET)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        let segment_index = relative / RAW_STORE_SEGMENT_BYTES;
        let first_page_index = (relative % RAW_STORE_SEGMENT_BYTES) / RAW_STORE_PAGE_BYTES as u64;
        let final_page_index = first_page_index
            .checked_add(u64::from(header.record_pages()))
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        let segment = self
            .segments
            .get_mut(segment_index as usize)
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        if segment.segment_generation != header.segment_generation() {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        for page_index in first_page_index..final_page_index {
            let claim = segment.claims[page_index as usize - 1];
            if claim & RAW_STORE_PAGE_CLAIM_ROLE_MASK != RAW_STORE_PAGE_ROLE_OBJECT_RECORD
                || claim & RAW_STORE_PAGE_CLAIM_CURRENT == 0
                || claim & RAW_STORE_PAGE_CLAIM_MERGED != 0
                || claim & RAW_STORE_PAGE_CLAIM_BASE != 0
            {
                return Err(if claim & RAW_STORE_PAGE_CLAIM_MERGED != 0 {
                    RawStoreFormatError::PhysicalPageClaimDuplicate
                } else {
                    RawStoreFormatError::PhysicalPageClaimMismatch
                });
            }
        }
        let scope = RAW_STORE_PAGE_CLAIM_MERGED
            | if existed_in_base {
                RAW_STORE_PAGE_CLAIM_BASE
            } else {
                0
            };
        for page_index in first_page_index..final_page_index {
            segment.claims[page_index as usize - 1] |= scope;
        }
        Ok(())
    }

    fn record_inventory(
        &mut self,
        expected: RawStoreAllocationLeafExpectation,
        header: RawStoreSegmentHeaderView,
    ) -> Result<(), RawStoreFormatError> {
        let segment = self
            .segments
            .get_mut(expected.segment_index as usize)
            .ok_or(RawStoreFormatError::AllocationIndexMismatch)?;
        if segment.inventory_present
            || segment.segment_generation != 0
                && segment.segment_generation != expected.segment_generation
            || segment.observed_live_pages > expected.live_pages as u16
        {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }

        segment.segment_generation = expected.segment_generation;
        segment.activated_anchor_generation = header.activated_anchor_generation();
        segment.header_digest = expected.header_digest;
        segment.expected_live_pages = expected.live_pages as u16;
        segment.expected_charged_pages = expected.charged_pages as u16;
        segment.state = expected.state as u8;
        segment.inventory_present = true;
        Ok(())
    }

    fn finish_inventory(&self) -> Result<u64, RawStoreFormatError> {
        let mut charged_pages = 0u64;
        for segment in self.segments.iter() {
            if !segment.inventory_present
                || segment.observed_live_pages != segment.expected_live_pages
            {
                return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
            }
            charged_pages = charged_pages
                .checked_add(u64::from(segment.expected_charged_pages))
                .ok_or(RawStoreFormatError::AllocationChargeMismatch)?;
        }
        if charged_pages
            .checked_mul(RAW_STORE_PAGE_BYTES as u64)
            .is_none_or(|bytes| bytes != self.anchor.charged_bytes)
        {
            return Err(RawStoreFormatError::AllocationChargeMismatch);
        }
        Ok(charged_pages)
    }

    pub fn finish_formatter(
        self,
    ) -> Result<RawStoreAdmittedGeneration<'scratch>, RawStoreFormatError> {
        if self.anchor.anchor_generation != 1
            || self.anchor.last_transaction_offset != 0
            || self.anchor.object_root_offset != 0
            || self.anchor.ref_root_offset != 0
            || self.anchor.receipt_root_offset != 0
            || !self.selected_transaction_is_absent()
            || self.current_trees.iter().any(|tree| !tree.closed)
            || !self.current_object_records_closed
            || !self.object_merge_closed
            || !self.current_ref_bindings_closed
            || !self.transaction_receipt_closed
        {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        let charged_pages = self.finish_inventory()?;
        let closure = RawStorePhysicalPageClosure {
            store_id: self.anchor.store_id,
            anchor_generation: self.anchor.anchor_generation,
            transaction_offset: 0,
            transaction_digest: [0; 32],
            write_set_page_count: 0,
            write_set_digest: [0; 32],
            segment_count: self.segments.len() as u64,
            live_pages: self.observed_live_pages,
            charged_pages,
        };
        Ok(RawStoreAdmittedGeneration {
            physical: self,
            closure,
        })
    }

    pub fn finish_generation(
        self,
        selected: RawStoreSelectedTransaction<'_>,
        write_set: RawStorePhysicalWriteSetClosure,
    ) -> Result<RawStoreAdmittedGeneration<'scratch>, RawStoreFormatError> {
        let charged_pages = self.validate_generation_closure(selected, write_set)?;
        let transaction = selected.transaction();
        let closure = RawStorePhysicalPageClosure {
            store_id: self.anchor.store_id,
            anchor_generation: self.anchor.anchor_generation,
            transaction_offset: transaction.self_offset(),
            transaction_digest: transaction.page_digest(),
            write_set_page_count: write_set.page_count(),
            write_set_digest: write_set.digest(),
            segment_count: self.segments.len() as u64,
            live_pages: self.observed_live_pages,
            charged_pages,
        };
        Ok(RawStoreAdmittedGeneration {
            physical: self,
            closure,
        })
    }

    fn validate_generation_closure(
        &self,
        selected: RawStoreSelectedTransaction<'_>,
        write_set: RawStorePhysicalWriteSetClosure,
    ) -> Result<u64, RawStoreFormatError> {
        let transaction = selected.transaction();
        if self.anchor.anchor_generation == 1
            || self.anchor.last_transaction_offset == 0
            || selected.anchor() != self.anchor
            || !self.selected_transaction_matches(selected)
            || self.current_trees.iter().any(|tree| !tree.closed)
            || self.base_trees.iter().any(|tree| !tree.closed)
            || !self.current_object_records_closed
            || !self.object_merge_closed
            || !self.current_ref_bindings_closed
            || !self.transaction_receipt_closed
            || transaction.self_offset() != self.anchor.last_transaction_offset
            || !constant_time_eq::constant_time_eq_32(
                &transaction.page_digest(),
                &self.anchor.last_transaction_digest,
            )
            || write_set.store_id() != self.anchor.store_id
            || write_set.anchor_generation() != self.anchor.anchor_generation
            || write_set.transaction_offset() != transaction.self_offset()
            || !constant_time_eq::constant_time_eq_32(
                &write_set.transaction_digest(),
                &transaction.page_digest(),
            )
            || write_set.page_count() != transaction.write_set_page_count()
            || !constant_time_eq::constant_time_eq_32(
                &write_set.digest(),
                &transaction.write_set_digest(),
            )
        {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        self.finish_inventory()
    }
}

#[cfg(feature = "raw-store-format")]
impl Drop for RawStorePhysicalPageLedger<'_> {
    fn drop(&mut self) {
        self.segments.fill(RawStoreSegmentPageLedger::EMPTY);
    }
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy)]
struct RawStoreProposedSegmentFact {
    segment_generation: u64,
    activated_anchor_generation: u64,
    state: RawStoreSegmentState,
    live_pages: u32,
    charged_pages: u32,
    header_digest: [u8; 32],
}

/// Private immutable-record page sequence contributed by one New ObjectPut generation.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy)]
struct RawStoreGenerationObjectRecord<'pages> {
    header_offset: u64,
    header_digest: [u8; 32],
    payload_pages: &'pages [[u8; RAW_STORE_PAGE_BYTES]],
}

#[cfg(feature = "raw-store-format")]
impl RawStoreGenerationObjectRecord<'_> {
    const fn page_count(self) -> usize {
        self.payload_pages.len() + 1
    }

    fn page_offset(self, ordinal: usize) -> Result<u64, RawStoreFormatError> {
        if ordinal >= self.page_count() {
            return Err(RawStoreFormatError::InvalidWriteSet);
        }
        self.header_offset
            .checked_add(
                u64::try_from(ordinal)
                    .map_err(|_| RawStoreFormatError::CapacityOverflow)?
                    .checked_mul(RAW_STORE_PAGE_BYTES as u64)
                    .ok_or(RawStoreFormatError::CapacityOverflow)?,
            )
            .ok_or(RawStoreFormatError::CapacityOverflow)
    }

    fn page_digest(self, ordinal: usize) -> Result<[u8; 32], RawStoreFormatError> {
        if ordinal == 0 {
            return Ok(self.header_digest);
        }
        raw_store_object_payload_page_digest(
            self.payload_pages
                .get(ordinal - 1)
                .ok_or(RawStoreFormatError::InvalidWriteSet)?,
        )
    }
}

/// Private union of every newly placed data page in one proposed generation.
///
/// Receipt pages, the complete Allocation COW and the transaction have one physical ordering and
/// must feed the same segment activation, charge and claim calculation. BootSession uses an empty
/// Receipt slice; business mutations supply their owner-derived Receipt layout.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy)]
struct RawStoreGenerationPagePlan<'pages> {
    receipt_pages: &'pages [RawStoreReceiptAuthoringPage],
    receipt_replaced_pages: &'pages [[u8; RAW_STORE_PAGE_BYTES]],
    object_record: Option<RawStoreGenerationObjectRecord<'pages>>,
    object_pages: &'pages [RawStoreObjectAuthoringPage],
    object_replaced_pages: &'pages [[u8; RAW_STORE_PAGE_BYTES]],
    ref_pages: &'pages [RawStoreRefAuthoringPage],
    ref_replaced_pages: &'pages [[u8; RAW_STORE_PAGE_BYTES]],
    allocation_pages: &'pages [RawStoreAllocationAuthoringPage],
    transaction_offset: u64,
    receipt_root_changed: bool,
    object_root_changed: bool,
    ref_root_changed: bool,
}

#[cfg(feature = "raw-store-format")]
impl<'pages> RawStoreGenerationPagePlan<'pages> {
    const fn boot_session(
        allocation_pages: &'pages [RawStoreAllocationAuthoringPage],
        transaction_offset: u64,
    ) -> Self {
        Self {
            receipt_pages: &[],
            receipt_replaced_pages: &[],
            object_record: None,
            object_pages: &[],
            object_replaced_pages: &[],
            ref_pages: &[],
            ref_replaced_pages: &[],
            allocation_pages,
            transaction_offset,
            receipt_root_changed: false,
            object_root_changed: false,
            ref_root_changed: false,
        }
    }

    fn new_page_count_in_segment(self, segment_index: usize) -> u32 {
        let record_pages = self.object_record.map_or(0, |record| {
            if raw_store_segment_index(record.header_offset).ok() == Some(segment_index) {
                record.page_count() as u32
            } else {
                0
            }
        });
        self.receipt_pages
            .iter()
            .map(|page| page.offset)
            .chain(self.object_pages.iter().map(|page| page.offset))
            .chain(self.ref_pages.iter().map(|page| page.offset))
            .chain(self.allocation_pages.iter().map(|page| page.offset))
            .chain(core::iter::once(self.transaction_offset))
            .filter(|offset| raw_store_segment_index(*offset).ok() == Some(segment_index))
            .count() as u32
            + record_pages
    }
}

#[cfg(feature = "raw-store-format")]
fn raw_store_layout_allocation_tree<'plan>(
    segment_count: usize,
    start_cursor: u64,
    committed_capacity_bytes: u64,
    page_scratch: &'plan mut [RawStoreAllocationAuthoringPage],
) -> Result<(&'plan mut [RawStoreAllocationAuthoringPage], usize, u64), RawStoreFormatError> {
    page_scratch.fill(RawStoreAllocationAuthoringPage::EMPTY);
    let mut level_counts = [0usize; RAW_STORE_MAX_TREE_LEVEL as usize + 1];
    let mut level_count = 1usize;
    level_counts[0] = segment_count.div_ceil(RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES);
    while level_counts[level_count - 1] > 1 {
        if level_count == level_counts.len() {
            return Err(RawStoreFormatError::InvalidPageLevel);
        }
        level_counts[level_count] =
            level_counts[level_count - 1].div_ceil(RAW_STORE_TREE_INTERNAL_MAX_ENTRIES);
        level_count += 1;
    }
    let tree_page_count = level_counts[..level_count]
        .iter()
        .try_fold(0usize, |total, count| total.checked_add(*count))
        .ok_or(RawStoreFormatError::CapacityOverflow)?;
    if segment_count == 0 || page_scratch.len() < tree_page_count {
        return Err(RawStoreFormatError::AllocationScratchMismatch);
    }
    let tree_pages = &mut page_scratch[..tree_page_count];
    let mut cursor = start_cursor;
    for page in tree_pages.iter_mut() {
        let (offset, next) = raw_store_allocate_data_page(cursor, committed_capacity_bytes)?;
        page.offset = offset;
        cursor = next;
    }

    let leaf_count = level_counts[0];
    for (leaf_index, page) in tree_pages[..leaf_count].iter_mut().enumerate() {
        let source_start = leaf_index
            .checked_mul(RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES)
            .ok_or(RawStoreFormatError::CapacityOverflow)?;
        let source_end = core::cmp::min(
            source_start
                .checked_add(RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES)
                .ok_or(RawStoreFormatError::CapacityOverflow)?,
            segment_count,
        );
        page.source_start =
            u32::try_from(source_start).map_err(|_| RawStoreFormatError::CapacityOverflow)?;
        page.source_count = u32::try_from(source_end - source_start)
            .map_err(|_| RawStoreFormatError::CapacityOverflow)?;
        page.maximum_key = raw_store_allocation_key((source_end - 1) as u64);
    }
    let mut level_start = 0usize;
    let mut output_start = leaf_count;
    for level in 1..level_count {
        let child_count = level_counts[level - 1];
        let node_count = level_counts[level];
        for node_index in 0..node_count {
            let child_start = level_start
                .checked_add(
                    node_index
                        .checked_mul(RAW_STORE_TREE_INTERNAL_MAX_ENTRIES)
                        .ok_or(RawStoreFormatError::CapacityOverflow)?,
                )
                .ok_or(RawStoreFormatError::CapacityOverflow)?;
            let child_end = core::cmp::min(
                child_start
                    .checked_add(RAW_STORE_TREE_INTERNAL_MAX_ENTRIES)
                    .ok_or(RawStoreFormatError::CapacityOverflow)?,
                level_start
                    .checked_add(child_count)
                    .ok_or(RawStoreFormatError::CapacityOverflow)?,
            );
            let maximum_key = tree_pages[child_end - 1].maximum_key;
            let page = &mut tree_pages[output_start + node_index];
            page.level = level as u8;
            page.source_start =
                u32::try_from(child_start).map_err(|_| RawStoreFormatError::CapacityOverflow)?;
            page.source_count = u32::try_from(child_end - child_start)
                .map_err(|_| RawStoreFormatError::CapacityOverflow)?;
            page.maximum_key = maximum_key;
        }
        level_start = output_start;
        output_start = output_start
            .checked_add(node_count)
            .ok_or(RawStoreFormatError::CapacityOverflow)?;
    }
    Ok((tree_pages, leaf_count, cursor))
}

#[cfg(feature = "raw-store-format")]
// Keep the page used to author allocation metadata out of subsequent commit encoding/scans.
#[inline(never)]
fn raw_store_author_allocation_tree(
    physical: &RawStorePhysicalPageLedger<'_>,
    receipt_pages: &[RawStoreReceiptAuthoringPage],
    receipt_replaced_pages: &[[u8; RAW_STORE_PAGE_BYTES]],
    object_record: Option<RawStoreGenerationObjectRecord<'_>>,
    object_pages: &[RawStoreObjectAuthoringPage],
    object_replaced_pages: &[[u8; RAW_STORE_PAGE_BYTES]],
    ref_pages: &[RawStoreRefAuthoringPage],
    ref_replaced_pages: &[[u8; RAW_STORE_PAGE_BYTES]],
    allocation_pages: &mut [RawStoreAllocationAuthoringPage],
    transaction_offset: u64,
    receipt_root_changed: bool,
    object_root_changed: bool,
    ref_root_changed: bool,
    proposed_generation: u64,
) -> Result<(), RawStoreFormatError> {
    let mut output = [0u8; RAW_STORE_PAGE_BYTES];
    for page_index in 0..allocation_pages.len() {
        let pages = RawStoreGenerationPagePlan {
            receipt_pages,
            receipt_replaced_pages,
            object_record,
            object_pages,
            object_replaced_pages,
            ref_pages,
            ref_replaced_pages,
            allocation_pages,
            transaction_offset,
            receipt_root_changed,
            object_root_changed,
            ref_root_changed,
        };
        encode_raw_store_allocation_page(
            physical,
            pages,
            proposed_generation,
            page_index,
            &mut output,
        )?;
        allocation_pages[page_index].digest = read_array(&output, RAW_STORE_PAGE_DIGEST_OFFSET);
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn build_raw_store_boot_session_plan<'plan, 'scratch>(
    admitted: RawStoreAdmittedGeneration<'scratch>,
    page_scratch: &'plan mut [RawStoreAllocationAuthoringPage],
) -> Result<RawStoreBootSessionPlan<'scratch, 'plan>, RawStoreFormatError> {
    let physical = &admitted.physical;
    let base = physical.anchor;
    let proposed_generation = base
        .anchor_generation
        .checked_add(1)
        .filter(|generation| *generation != u64::MAX)
        .ok_or(RawStoreFormatError::InvalidGeneration)?;
    let (operation, proposed_session_state, proposed_session_sequence, proposed_unclean) =
        match base.session_state {
            RawStoreSessionState::Closed => (
                RawStoreTransactionOperation::Open,
                RawStoreSessionState::Open,
                base.session_sequence
                    .checked_add(1)
                    .ok_or(RawStoreFormatError::InvalidSession)?,
                base.unclean_recovery_count,
            ),
            RawStoreSessionState::Open | RawStoreSessionState::RecoveredOpen => (
                RawStoreTransactionOperation::RecoverOpen,
                RawStoreSessionState::RecoveredOpen,
                base.session_sequence
                    .checked_add(1)
                    .ok_or(RawStoreFormatError::InvalidSession)?,
                base.unclean_recovery_count
                    .checked_add(1)
                    .ok_or(RawStoreFormatError::InvalidSession)?,
            ),
        };

    let (tree_pages, _leaf_count, cursor) = raw_store_layout_allocation_tree(
        physical.segments.len(),
        base.allocation_cursor,
        base.committed_capacity_bytes,
        page_scratch,
    )?;
    let (transaction_offset, proposed_cursor) =
        raw_store_allocate_data_page(cursor, base.committed_capacity_bytes)?;
    let generation_pages = RawStoreGenerationPagePlan::boot_session(tree_pages, transaction_offset);
    raw_store_validate_generation_placement(physical, generation_pages)?;
    raw_store_author_allocation_tree(
        physical,
        &[],
        &[],
        None,
        &[],
        &[],
        &[],
        &[],
        tree_pages,
        transaction_offset,
        false,
        false,
        false,
        proposed_generation,
    )?;

    let mut charged_pages = 0u64;
    let mut activated_segment_count = 0usize;
    for segment_index in 0..physical.segments.len() {
        let fact = raw_store_proposed_segment_fact(
            physical,
            RawStoreGenerationPagePlan::boot_session(tree_pages, transaction_offset),
            proposed_generation,
            segment_index,
        )?;
        charged_pages = charged_pages
            .checked_add(u64::from(fact.charged_pages))
            .ok_or(RawStoreFormatError::AllocationChargeMismatch)?;
        if raw_store_segment_is_activated(
            physical,
            RawStoreGenerationPagePlan::boot_session(tree_pages, transaction_offset),
            segment_index,
        ) {
            activated_segment_count += 1;
        }
    }
    let proposed_charged_bytes = charged_pages
        .checked_mul(RAW_STORE_PAGE_BYTES as u64)
        .ok_or(RawStoreFormatError::AllocationChargeMismatch)?;
    let root = *tree_pages
        .last()
        .ok_or(RawStoreFormatError::AllocationScratchMismatch)?;

    let (write_set_page_count, write_set_digest) = raw_store_generation_write_set(
        physical,
        RawStoreGenerationPagePlan::boot_session(tree_pages, transaction_offset),
        proposed_generation,
        activated_segment_count,
    )?;
    let mut proposed = RawStoreAnchor {
        logical_block_bytes: base.logical_block_bytes,
        session_state: proposed_session_state,
        store_id: base.store_id,
        anchor_generation: proposed_generation,
        session_sequence: proposed_session_sequence,
        clean_session_sequence: base.clean_session_sequence,
        unclean_recovery_count: proposed_unclean,
        committed_capacity_bytes: base.committed_capacity_bytes,
        allocation_cursor: proposed_cursor,
        last_transaction_offset: transaction_offset,
        last_transaction_digest: [1; 32],
        allocation_root_offset: root.offset,
        allocation_root_digest: root.digest,
        object_root_offset: base.object_root_offset,
        object_root_digest: base.object_root_digest,
        ref_root_offset: base.ref_root_offset,
        ref_root_digest: base.ref_root_digest,
        receipt_root_offset: base.receipt_root_offset,
        receipt_root_digest: base.receipt_root_digest,
        charged_bytes: proposed_charged_bytes,
    };
    let proposed_index = physical.active_anchor_index ^ 1;
    let mut page = [0u8; RAW_STORE_PAGE_BYTES];
    proposed.encode_into(&mut page)?;
    let proposed_intent = raw_store_proposed_anchor_intent_digest(proposed_index, &page)?;
    base.encode_into(&mut page)?;
    let base_digest = raw_store_anchor_page_digest(physical.active_anchor_index, &page)?;
    let mut request_hasher = blake3::Hasher::new();
    request_hasher.update(RAW_STORE_SESSION_REQUEST_DIGEST_DOMAIN);
    request_hasher.update(&(operation as u16).to_le_bytes());
    request_hasher.update(&proposed_generation.to_le_bytes());
    request_hasher.update(&base_digest);
    request_hasher.update(&proposed_intent);
    let request_digest = *request_hasher.finalize().as_bytes();
    if digest_is_zero(&request_digest) {
        return Err(RawStoreFormatError::InvalidTransaction);
    }
    let transaction_segment = raw_store_segment_index(transaction_offset)?;
    let transaction_generation = raw_store_proposed_segment_fact(
        physical,
        RawStoreGenerationPagePlan::boot_session(tree_pages, transaction_offset),
        proposed_generation,
        transaction_segment,
    )?
    .segment_generation;
    encode_raw_store_transaction(
        physical.active_anchor_index,
        base,
        base_digest,
        proposed_index,
        proposed,
        operation,
        0,
        proposed_generation,
        request_digest,
        transaction_generation,
        write_set_page_count,
        write_set_digest,
        proposed_intent,
        &mut page,
    )?;
    proposed.last_transaction_digest = read_array(&page, RAW_STORE_PAGE_DIGEST_OFFSET);
    let mut transaction_header = [0u8; RAW_STORE_TRANSACTION_HEADER_BYTES];
    transaction_header.copy_from_slice(&page[..RAW_STORE_TRANSACTION_HEADER_BYTES]);
    proposed.encode_into(&mut page)?;
    if raw_store_proposed_anchor_intent_digest(proposed_index, &page)? != proposed_intent {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }

    Ok(RawStoreBootSessionPlan {
        admitted,
        tree_pages,
        operation,
        proposed_anchor: proposed,
        transaction_header,
        transaction_offset,
        activated_segment_count,
    })
}

#[cfg(feature = "raw-store-format")]
fn promote_raw_store_boot_session(
    admitted: &mut RawStoreAdmittedGeneration<'_>,
    tree_pages: &[RawStoreAllocationAuthoringPage],
    transaction_offset: u64,
    proposed_anchor: RawStoreAnchor,
    transaction_header: &[u8; RAW_STORE_TRANSACTION_HEADER_BYTES],
    page_scratch: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    // Scratch is not evidence of I/O: reconstruct from the immutable plan after the caller's
    // durable edge, then run the original complete transaction/anchor/ledger verification.
    render_raw_store_transaction(transaction_header, proposed_anchor, page_scratch)?;
    let transaction_page = &*page_scratch;
    let physical = &admitted.physical;
    let generation_pages = RawStoreGenerationPagePlan::boot_session(tree_pages, transaction_offset);
    let proposed_generation = physical
        .anchor
        .anchor_generation
        .checked_add(1)
        .filter(|generation| *generation != u64::MAX)
        .ok_or(RawStoreFormatError::InvalidGeneration)?;
    if proposed_anchor.anchor_generation != proposed_generation
        || proposed_anchor.store_id != physical.anchor.store_id
        || proposed_anchor.committed_capacity_bytes != physical.anchor.committed_capacity_bytes
        || tree_pages.is_empty()
        || tree_pages.last().is_none_or(|root| {
            root.offset != proposed_anchor.allocation_root_offset
                || !constant_time_eq::constant_time_eq_32(
                    &root.digest,
                    &proposed_anchor.allocation_root_digest,
                )
        })
    {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }
    raw_store_validate_generation_placement(physical, generation_pages)?;
    let transaction = RawStoreTransactionPageView::parse(
        transaction_page,
        proposed_anchor.committed_capacity_bytes,
    )?;
    let proposed_selection = RawStoreAnchorSelection {
        active_index: physical.active_anchor_index ^ 1,
        anchor: proposed_anchor,
    };
    let mut anchor_page = [0u8; RAW_STORE_PAGE_BYTES];
    proposed_anchor.encode_into(&mut anchor_page)?;
    let proposed_intent =
        raw_store_proposed_anchor_intent_digest(proposed_selection.active_index, &anchor_page)?;
    bind_selected_raw_store_transaction(proposed_selection, &anchor_page, transaction_page)?;
    let base = physical.anchor;
    base.encode_into(&mut anchor_page)?;
    let base_digest = raw_store_anchor_page_digest(physical.active_anchor_index, &anchor_page)?;
    let expected_operation = match base.session_state {
        RawStoreSessionState::Closed => RawStoreTransactionOperation::Open,
        RawStoreSessionState::Open | RawStoreSessionState::RecoveredOpen => {
            RawStoreTransactionOperation::RecoverOpen
        }
    };
    let base_roots_match = [
        RawStoreTreeKind::Allocation,
        RawStoreTreeKind::Object,
        RawStoreTreeKind::Ref,
        RawStoreTreeKind::Receipt,
    ]
    .into_iter()
    .all(|kind| transaction.base_root(kind) == raw_store_anchor_root(base, kind));
    if transaction.operation() != expected_operation
        || transaction.base_anchor_generation() != base.anchor_generation
        || !constant_time_eq::constant_time_eq_32(&transaction.base_anchor_digest(), &base_digest)
        || transaction.base_session_state() != base.session_state
        || transaction.base_session_sequence() != base.session_sequence
        || transaction.base_clean_session_sequence() != base.clean_session_sequence
        || transaction.base_unclean_recovery_count() != base.unclean_recovery_count
        || transaction.base_committed_capacity_bytes() != base.committed_capacity_bytes
        || transaction.base_allocation_cursor() != base.allocation_cursor
        || transaction.base_charged_bytes() != base.charged_bytes
        || !base_roots_match
        || transaction.store_domain_id() != 0
        || transaction.operation_id() != proposed_anchor.anchor_generation
    {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }
    let mut request_hasher = blake3::Hasher::new();
    request_hasher.update(RAW_STORE_SESSION_REQUEST_DIGEST_DOMAIN);
    request_hasher.update(&(expected_operation as u16).to_le_bytes());
    request_hasher.update(&proposed_anchor.anchor_generation.to_le_bytes());
    request_hasher.update(&base_digest);
    request_hasher.update(&proposed_intent);
    let expected_request_digest = *request_hasher.finalize().as_bytes();
    if !constant_time_eq::constant_time_eq_32(
        &transaction.request_digest(),
        &expected_request_digest,
    ) {
        return Err(RawStoreFormatError::InvalidTransaction);
    }

    let mut proposed_live_pages = 0u64;
    let mut proposed_charged_pages = 0u64;
    let mut claims = [0u8; RAW_STORE_SEGMENT_DATA_PAGE_COUNT];
    for segment_index in 0..physical.segments.len() {
        let fact = raw_store_proposed_segment_fact(
            physical,
            generation_pages,
            proposed_anchor.anchor_generation,
            segment_index,
        )?;
        let observed = raw_store_proposed_segment_claims(
            physical,
            generation_pages,
            segment_index,
            &mut claims,
        )?;
        if u32::from(observed) != fact.live_pages {
            return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
        }
        proposed_live_pages = proposed_live_pages
            .checked_add(u64::from(observed))
            .ok_or(RawStoreFormatError::AllocationChargeMismatch)?;
        proposed_charged_pages = proposed_charged_pages
            .checked_add(u64::from(fact.charged_pages))
            .ok_or(RawStoreFormatError::AllocationChargeMismatch)?;
    }
    let activated_segment_count = physical
        .segments
        .iter()
        .enumerate()
        .filter(|(index, _)| raw_store_segment_is_activated(physical, generation_pages, *index))
        .count();
    let (expected_write_set_pages, expected_write_set_digest) = raw_store_generation_write_set(
        physical,
        generation_pages,
        proposed_anchor.anchor_generation,
        activated_segment_count,
    )?;
    if proposed_charged_pages
        .checked_mul(RAW_STORE_PAGE_BYTES as u64)
        .is_none_or(|bytes| bytes != proposed_anchor.charged_bytes)
    {
        return Err(RawStoreFormatError::AllocationChargeMismatch);
    }
    let transaction_segment = raw_store_segment_index(transaction_offset)?;
    let expected_transaction_segment_generation = raw_store_proposed_segment_fact(
        physical,
        generation_pages,
        proposed_anchor.anchor_generation,
        transaction_segment,
    )?
    .segment_generation;
    if transaction.self_offset() != transaction_offset
        || transaction.segment_generation() != expected_transaction_segment_generation
        || transaction.proposed_anchor_generation() != proposed_anchor.anchor_generation
        || transaction.write_set_page_count() != expected_write_set_pages
        || !constant_time_eq::constant_time_eq_32(
            &transaction.write_set_digest(),
            &expected_write_set_digest,
        )
    {
        return Err(RawStoreFormatError::InvalidWriteSet);
    }

    let old_current_trees = physical.current_trees;
    let old_expected_object_records = physical.expected_current_object_records;
    let old_observed_object_records = physical.observed_current_object_records;
    let old_expected_ref_entries = physical.expected_current_ref_entries;
    let old_observed_ref_bindings = physical.observed_current_ref_bindings;
    let old_last_ref_key = physical.last_ref_key;
    let old_has_ref_key = physical.has_ref_key;
    let allocation_pages =
        u64::try_from(tree_pages.len()).map_err(|_| RawStoreFormatError::CapacityOverflow)?;
    let allocation_leaves = u64::try_from(tree_pages.iter().filter(|page| page.level == 0).count())
        .map_err(|_| RawStoreFormatError::CapacityOverflow)?;
    let allocation_root = RawStoreRootPair {
        offset: proposed_anchor.allocation_root_offset,
        digest: proposed_anchor.allocation_root_digest,
    };

    let physical = &mut admitted.physical;
    for segment_index in 0..physical.segments.len() {
        let fact = raw_store_proposed_segment_fact(
            physical,
            generation_pages,
            proposed_anchor.anchor_generation,
            segment_index,
        )?;
        let observed = raw_store_proposed_segment_claims(
            physical,
            generation_pages,
            segment_index,
            &mut claims,
        )?;
        physical.segments[segment_index] = RawStoreSegmentPageLedger {
            segment_generation: fact.segment_generation,
            activated_anchor_generation: fact.activated_anchor_generation,
            header_digest: fact.header_digest,
            expected_live_pages: u16::try_from(fact.live_pages)
                .map_err(|_| RawStoreFormatError::AllocationChargeMismatch)?,
            expected_charged_pages: u16::try_from(fact.charged_pages)
                .map_err(|_| RawStoreFormatError::AllocationChargeMismatch)?,
            observed_live_pages: observed,
            state: fact.state as u8,
            inventory_present: true,
            claims,
        };
    }
    physical.active_anchor_index ^= 1;
    physical.anchor = proposed_anchor;
    physical.observed_live_pages = proposed_live_pages;
    physical.selected_transaction_offset = transaction.self_offset();
    physical.selected_transaction_digest = transaction.page_digest();
    physical.current_trees = old_current_trees;
    physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Allocation)] =
        RawStoreTreeClaimProgress {
            kind: RawStoreTreeKind::Allocation,
            root: allocation_root,
            observed_pages: allocation_pages,
            observed_leaves: allocation_leaves,
            closed: true,
            closure: None,
        };
    physical.base_trees = old_current_trees;
    physical.expected_current_object_records = old_expected_object_records;
    physical.observed_current_object_records = old_observed_object_records;
    physical.current_object_records_closed = true;
    physical.selected_base_anchor_generation = transaction.base_anchor_generation();
    physical.observed_object_merge_records = old_expected_object_records;
    physical.observed_existing_object_records = old_expected_object_records;
    physical.observed_new_object_records = 0;
    physical.object_merge_closed = true;
    physical.expected_current_ref_entries = old_expected_ref_entries;
    physical.observed_current_ref_bindings = old_observed_ref_bindings;
    physical.current_ref_bindings_closed = true;
    physical.last_ref_key = old_last_ref_key;
    physical.has_ref_key = old_has_ref_key;
    physical.transaction_receipt_closed = true;
    admitted.closure = RawStorePhysicalPageClosure {
        store_id: proposed_anchor.store_id,
        anchor_generation: proposed_anchor.anchor_generation,
        transaction_offset,
        transaction_digest: transaction.page_digest(),
        write_set_page_count: transaction.write_set_page_count(),
        write_set_digest: transaction.write_set_digest(),
        segment_count: physical.segments.len() as u64,
        live_pages: proposed_live_pages,
        charged_pages: proposed_charged_pages,
    };
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn promote_raw_store_receipt_only(
    admitted: &mut RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    source: &RawStoreReceiptOnlySource,
    allocation_pages: &[RawStoreAllocationAuthoringPage],
    transaction_offset: u64,
    proposed_anchor: RawStoreAnchor,
    transaction_header: &[u8; RAW_STORE_TRANSACTION_HEADER_BYTES],
    page_scratch: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    raw_store_validate_receipt_only_source(admitted, receipt, source)?;
    promote_raw_store_business_generation(
        admitted,
        receipt,
        RawStoreBusinessGenerationTreeInput::receipt_only(receipt.next_allocation_cursor),
        allocation_pages,
        transaction_offset,
        proposed_anchor,
        transaction_header,
        page_scratch,
    )
}

#[cfg(feature = "raw-store-format")]
fn promote_raw_store_ref_mutation(
    admitted: &mut RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    reference: &RawStoreRefCowLayout<'_, '_>,
    allocation_pages: &[RawStoreAllocationAuthoringPage],
    transaction_offset: u64,
    proposed_anchor: RawStoreAnchor,
    transaction_header: &[u8; RAW_STORE_TRANSACTION_HEADER_BYTES],
    page_scratch: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    raw_store_validate_ref_cow_layout(admitted, receipt, reference)?;
    promote_raw_store_business_generation(
        admitted,
        receipt,
        RawStoreBusinessGenerationTreeInput::ref_mutation(reference),
        allocation_pages,
        transaction_offset,
        proposed_anchor,
        transaction_header,
        page_scratch,
    )
}

#[cfg(feature = "raw-store-format")]
#[allow(clippy::too_many_arguments)]
fn promote_raw_store_object_put_new(
    admitted: &mut RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    mutation: &RawStoreObjectPutNewRefCowLayout<'_, '_, '_, '_, '_>,
    allocation_pages: &[RawStoreAllocationAuthoringPage],
    transaction_offset: u64,
    proposed_anchor: RawStoreAnchor,
    transaction_header: &[u8; RAW_STORE_TRANSACTION_HEADER_BYTES],
    page_scratch: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    raw_store_validate_object_put_new_ref_cow_layout(admitted, receipt, mutation)?;
    promote_raw_store_business_generation(
        admitted,
        receipt,
        mutation.generation_tree_input(),
        allocation_pages,
        transaction_offset,
        proposed_anchor,
        transaction_header,
        page_scratch,
    )
}

#[cfg(feature = "raw-store-format")]
#[allow(clippy::too_many_arguments)]
fn promote_raw_store_business_generation(
    admitted: &mut RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    trees: RawStoreBusinessGenerationTreeInput<'_>,
    allocation_pages: &[RawStoreAllocationAuthoringPage],
    transaction_offset: u64,
    proposed_anchor: RawStoreAnchor,
    transaction_header: &[u8; RAW_STORE_TRANSACTION_HEADER_BYTES],
    page_scratch: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    // Scratch is not evidence of I/O: reconstruct from the immutable plan after the caller's
    // durable edge, then run the original complete transaction/anchor/ledger verification.
    render_raw_store_transaction(transaction_header, proposed_anchor, page_scratch)?;
    let transaction_page = &*page_scratch;
    let physical = &admitted.physical;
    let generation_pages = trees.generation_pages(receipt, allocation_pages, transaction_offset);
    let base = physical.anchor;
    let proposed_generation = base
        .anchor_generation
        .checked_add(1)
        .filter(|generation| *generation != u64::MAX)
        .ok_or(RawStoreFormatError::InvalidGeneration)?;
    let allocation_root = allocation_pages
        .last()
        .ok_or(RawStoreFormatError::AllocationScratchMismatch)?;
    if proposed_anchor.store_id != base.store_id
        || proposed_anchor.anchor_generation != proposed_generation
        || proposed_anchor.logical_block_bytes != base.logical_block_bytes
        || proposed_anchor.session_state != base.session_state
        || proposed_anchor.session_sequence != base.session_sequence
        || proposed_anchor.clean_session_sequence != base.clean_session_sequence
        || proposed_anchor.unclean_recovery_count != base.unclean_recovery_count
        || proposed_anchor.committed_capacity_bytes != base.committed_capacity_bytes
        || proposed_anchor.object_root_offset
            != trees
                .proposed_object_root
                .map_or(base.object_root_offset, RawStoreRootPair::offset)
        || proposed_anchor.object_root_digest
            != trees
                .proposed_object_root
                .map_or(base.object_root_digest, RawStoreRootPair::digest)
        || proposed_anchor.ref_root_offset
            != trees
                .proposed_ref_root
                .map_or(base.ref_root_offset, RawStoreRootPair::offset)
        || proposed_anchor.ref_root_digest
            != trees
                .proposed_ref_root
                .map_or(base.ref_root_digest, RawStoreRootPair::digest)
        || proposed_anchor.receipt_root_offset != receipt.root.offset()
        || proposed_anchor.receipt_root_digest != receipt.root.digest()
        || proposed_anchor.allocation_root_offset != allocation_root.offset
        || proposed_anchor.allocation_root_digest != allocation_root.digest
        || proposed_anchor.last_transaction_offset != transaction_offset
    {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }
    raw_store_validate_generation_placement(physical, generation_pages)?;
    let mut rendered = [0u8; RAW_STORE_PAGE_BYTES];
    for (page_index, page) in allocation_pages.iter().enumerate() {
        encode_raw_store_allocation_page(
            physical,
            generation_pages,
            proposed_generation,
            page_index,
            &mut rendered,
        )?;
        if !constant_time_eq::constant_time_eq_32(
            &read_array(&rendered, RAW_STORE_PAGE_DIGEST_OFFSET),
            &page.digest,
        ) {
            return Err(RawStoreFormatError::InvalidPageDigest);
        }
    }

    let transaction = RawStoreTransactionPageView::parse(
        transaction_page,
        proposed_anchor.committed_capacity_bytes,
    )?;
    let proposed_selection = RawStoreAnchorSelection {
        active_index: physical.active_anchor_index ^ 1,
        anchor: proposed_anchor,
    };
    proposed_anchor.encode_into(&mut rendered)?;
    let proposed_intent =
        raw_store_proposed_anchor_intent_digest(proposed_selection.active_index, &rendered)?;
    bind_selected_raw_store_transaction(proposed_selection, &rendered, transaction_page)?;
    base.encode_into(&mut rendered)?;
    let base_digest = raw_store_anchor_page_digest(physical.active_anchor_index, &rendered)?;
    let intent = receipt.fresh_mutation().intent();
    let roots_match = [
        RawStoreTreeKind::Allocation,
        RawStoreTreeKind::Object,
        RawStoreTreeKind::Ref,
        RawStoreTreeKind::Receipt,
    ]
    .into_iter()
    .all(|kind| {
        transaction.base_root(kind) == raw_store_anchor_root(base, kind)
            && transaction.proposed_root(kind) == raw_store_anchor_root(proposed_anchor, kind)
    });
    if transaction.operation() != intent.operation()
        || transaction.store_domain_id() != intent.domain().raw()
        || transaction.operation_id() != intent.operation_id()
        || !constant_time_eq::constant_time_eq_32(
            &transaction.request_digest(),
            &intent.request_digest(),
        )
        || transaction.base_anchor_generation() != base.anchor_generation
        || !constant_time_eq::constant_time_eq_32(&transaction.base_anchor_digest(), &base_digest)
        || transaction.base_session_state() != base.session_state
        || transaction.base_session_sequence() != base.session_sequence
        || transaction.base_clean_session_sequence() != base.clean_session_sequence
        || transaction.base_unclean_recovery_count() != base.unclean_recovery_count
        || transaction.base_committed_capacity_bytes() != base.committed_capacity_bytes
        || transaction.base_allocation_cursor() != base.allocation_cursor
        || transaction.base_charged_bytes() != base.charged_bytes
        || transaction.proposed_anchor_generation() != proposed_anchor.anchor_generation
        || transaction.proposed_session_state() != proposed_anchor.session_state
        || transaction.proposed_session_sequence() != proposed_anchor.session_sequence
        || transaction.proposed_clean_session_sequence() != proposed_anchor.clean_session_sequence
        || transaction.proposed_unclean_recovery_count() != proposed_anchor.unclean_recovery_count
        || transaction.proposed_committed_capacity_bytes()
            != proposed_anchor.committed_capacity_bytes
        || transaction.proposed_allocation_cursor() != proposed_anchor.allocation_cursor
        || transaction.proposed_charged_bytes() != proposed_anchor.charged_bytes
        || !roots_match
    {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }
    if !constant_time_eq::constant_time_eq_32(
        &transaction.proposed_anchor_intent_digest(),
        &proposed_intent,
    ) {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }

    let mut proposed_live_pages = 0u64;
    let mut proposed_charged_pages = 0u64;
    let mut claims = [0u8; RAW_STORE_SEGMENT_DATA_PAGE_COUNT];
    let mut activated_segment_count = 0usize;
    for segment_index in 0..physical.segments.len() {
        let fact = raw_store_proposed_segment_fact(
            physical,
            generation_pages,
            proposed_generation,
            segment_index,
        )?;
        let observed = raw_store_proposed_segment_claims(
            physical,
            generation_pages,
            segment_index,
            &mut claims,
        )?;
        if u32::from(observed) != fact.live_pages {
            return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
        }
        proposed_live_pages = proposed_live_pages
            .checked_add(u64::from(observed))
            .ok_or(RawStoreFormatError::AllocationChargeMismatch)?;
        proposed_charged_pages = proposed_charged_pages
            .checked_add(u64::from(fact.charged_pages))
            .ok_or(RawStoreFormatError::AllocationChargeMismatch)?;
        if raw_store_segment_is_activated(physical, generation_pages, segment_index) {
            activated_segment_count += 1;
        }
    }
    let (expected_write_set_pages, expected_write_set_digest) = raw_store_generation_write_set(
        physical,
        generation_pages,
        proposed_generation,
        activated_segment_count,
    )?;
    let transaction_segment = raw_store_segment_index(transaction_offset)?;
    let expected_transaction_segment_generation = raw_store_proposed_segment_fact(
        physical,
        generation_pages,
        proposed_generation,
        transaction_segment,
    )?
    .segment_generation;
    if proposed_charged_pages
        .checked_mul(RAW_STORE_PAGE_BYTES as u64)
        .is_none_or(|bytes| bytes != proposed_anchor.charged_bytes)
        || transaction.self_offset() != transaction_offset
        || transaction.segment_generation() != expected_transaction_segment_generation
        || transaction.write_set_page_count() != expected_write_set_pages
        || !constant_time_eq::constant_time_eq_32(
            &transaction.write_set_digest(),
            &expected_write_set_digest,
        )
    {
        return Err(RawStoreFormatError::InvalidWriteSet);
    }

    let old_current_trees = physical.current_trees;
    let old_expected_object_records = physical.expected_current_object_records;
    let old_observed_object_records = physical.observed_current_object_records;
    let old_expected_ref_entries = physical.expected_current_ref_entries;
    let old_observed_ref_bindings = physical.observed_current_ref_bindings;
    let old_business_refs = physical.observed_current_business_refs;
    let old_object_claims = physical.observed_current_object_claims;
    let old_logical_charge = physical.logical_claimed_bytes;
    let old_last_ref_key = physical.last_ref_key;
    let old_has_ref_key = physical.has_ref_key;
    let (
        proposed_ref_entries,
        proposed_business_refs,
        proposed_object_claims,
        proposed_logical_charge,
        proposed_last_ref_key,
        proposed_has_ref_key,
    ) = if let Some((
        entry_delta_add,
        entry_delta_remove,
        business_delta_add,
        business_delta_remove,
        claim_delta_add,
        claim_delta_remove,
    )) = trees.ref_entry_deltas
    {
        if old_observed_ref_bindings != old_expected_ref_entries
            || old_business_refs
                .checked_add(old_object_claims)
                .is_none_or(|classified| classified != old_expected_ref_entries)
        {
            return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
        }
        let proposed_ref_entries = old_expected_ref_entries
            .checked_add(entry_delta_add)
            .and_then(|count| count.checked_sub(entry_delta_remove))
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        let proposed_business_refs = old_business_refs
            .checked_add(business_delta_add)
            .and_then(|count| count.checked_sub(business_delta_remove))
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        let proposed_object_claims = old_object_claims
            .checked_add(claim_delta_add)
            .and_then(|count| count.checked_sub(claim_delta_remove))
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        let (last_key, has_key) = trees
            .proposed_ref_closure
            .flatten()
            .map_or(([0; 40], false), |closure| (closure.last_key(), true));
        (
            proposed_ref_entries,
            proposed_business_refs,
            proposed_object_claims,
            trees
                .proposed_logical_charge
                .ok_or(RawStoreFormatError::InvalidChargedBytes)?,
            last_key,
            has_key,
        )
    } else {
        (
            old_expected_ref_entries,
            old_business_refs,
            old_object_claims,
            old_logical_charge,
            old_last_ref_key,
            old_has_ref_key,
        )
    };
    let proposed_object_records = old_expected_object_records
        .checked_add(trees.object_record_add)
        .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
    if old_observed_object_records != old_expected_object_records
        || trees.proposed_object_root.is_some() != trees.proposed_object_closure.is_some()
        || trees.object_record_add != u64::from(trees.proposed_object_root.is_some())
        || trees.ref_entry_deltas.is_some() != trees.proposed_ref_closure.is_some()
        || trees.ref_entry_deltas.is_some() != trees.proposed_logical_charge.is_some()
        || trees.proposed_object_closure.is_some_and(|closure| {
            trees.proposed_object_root
                != Some(RawStoreRootPair {
                    offset: closure.root_offset(),
                    digest: closure.root_digest(),
                })
        })
        || match trees.proposed_ref_closure {
            Some(Some(closure)) => {
                trees.proposed_ref_root
                    != Some(RawStoreRootPair {
                        offset: closure.root_offset(),
                        digest: closure.root_digest(),
                    })
            }
            Some(None) => trees.proposed_ref_root != Some(RawStoreRootPair::EMPTY),
            None => trees.proposed_ref_root.is_some(),
        }
    {
        return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
    }
    let allocation_page_count = allocation_pages.len() as u64;
    let allocation_leaf_count = allocation_pages
        .iter()
        .filter(|page| page.level == 0)
        .count() as u64;
    let allocation_root_pair = RawStoreRootPair {
        offset: proposed_anchor.allocation_root_offset,
        digest: proposed_anchor.allocation_root_digest,
    };

    let physical = &mut admitted.physical;
    for segment_index in 0..physical.segments.len() {
        let fact = raw_store_proposed_segment_fact(
            physical,
            generation_pages,
            proposed_generation,
            segment_index,
        )?;
        let observed = raw_store_proposed_segment_claims(
            physical,
            generation_pages,
            segment_index,
            &mut claims,
        )?;
        physical.segments[segment_index] = RawStoreSegmentPageLedger {
            segment_generation: fact.segment_generation,
            activated_anchor_generation: fact.activated_anchor_generation,
            header_digest: fact.header_digest,
            expected_live_pages: fact.live_pages as u16,
            expected_charged_pages: fact.charged_pages as u16,
            observed_live_pages: observed,
            state: fact.state as u8,
            inventory_present: true,
            claims,
        };
    }
    physical.active_anchor_index ^= 1;
    physical.anchor = proposed_anchor;
    physical.observed_live_pages = proposed_live_pages;
    physical.selected_transaction_offset = transaction.self_offset();
    physical.selected_transaction_digest = transaction.page_digest();
    physical.current_trees = old_current_trees;
    physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Allocation)] =
        RawStoreTreeClaimProgress {
            kind: RawStoreTreeKind::Allocation,
            root: allocation_root_pair,
            observed_pages: allocation_page_count,
            observed_leaves: allocation_leaf_count,
            closed: true,
            closure: None,
        };
    physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Receipt)] =
        RawStoreTreeClaimProgress {
            kind: RawStoreTreeKind::Receipt,
            root: receipt.root,
            observed_pages: receipt.closure.page_count(),
            observed_leaves: receipt.closure.leaf_count(),
            closed: true,
            closure: Some(receipt.closure),
        };
    if let Some(closure) = trees.proposed_object_closure {
        physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Object)] =
            RawStoreTreeClaimProgress {
                kind: RawStoreTreeKind::Object,
                root: RawStoreRootPair {
                    offset: closure.root_offset(),
                    digest: closure.root_digest(),
                },
                observed_pages: closure.page_count(),
                observed_leaves: closure.leaf_count(),
                closed: true,
                closure: Some(closure),
            };
    }
    if let Some(ref_closure) = trees.proposed_ref_closure {
        let (observed_pages, observed_leaves) = ref_closure.map_or((0, 0), |closure| {
            (closure.page_count(), closure.leaf_count())
        });
        physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Ref)] =
            RawStoreTreeClaimProgress {
                kind: RawStoreTreeKind::Ref,
                root: trees
                    .proposed_ref_root
                    .ok_or(RawStoreFormatError::InvalidRoot)?,
                observed_pages,
                observed_leaves,
                closed: true,
                closure: ref_closure,
            };
    }
    physical.base_trees = old_current_trees;
    physical.expected_current_object_records = proposed_object_records;
    physical.observed_current_object_records = proposed_object_records;
    physical.current_object_records_closed = true;
    physical.selected_base_anchor_generation = transaction.base_anchor_generation();
    physical.observed_object_merge_records = proposed_object_records;
    physical.observed_existing_object_records = old_expected_object_records;
    physical.observed_new_object_records = trees.object_record_add;
    physical.object_merge_closed = true;
    physical.expected_current_ref_entries = proposed_ref_entries;
    physical.observed_current_ref_bindings = proposed_ref_entries;
    physical.observed_current_business_refs = proposed_business_refs;
    physical.observed_current_object_claims = proposed_object_claims;
    physical.logical_claimed_bytes = proposed_logical_charge;
    physical.current_ref_bindings_closed = true;
    physical.last_ref_key = proposed_last_ref_key;
    physical.has_ref_key = proposed_has_ref_key;
    physical.transaction_receipt_closed = true;
    admitted.closure = RawStorePhysicalPageClosure {
        store_id: proposed_anchor.store_id,
        anchor_generation: proposed_anchor.anchor_generation,
        transaction_offset,
        transaction_digest: transaction.page_digest(),
        write_set_page_count: transaction.write_set_page_count(),
        write_set_digest: transaction.write_set_digest(),
        segment_count: physical.segments.len() as u64,
        live_pages: proposed_live_pages,
        charged_pages: proposed_charged_pages,
    };
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_proposed_segment_claims(
    physical: &RawStorePhysicalPageLedger<'_>,
    pages: RawStoreGenerationPagePlan<'_>,
    segment_index: usize,
    output: &mut [u8; RAW_STORE_SEGMENT_DATA_PAGE_COUNT],
) -> Result<u16, RawStoreFormatError> {
    let segment = physical
        .segments
        .get(segment_index)
        .ok_or(RawStoreFormatError::AllocationIndexMismatch)?;
    output.fill(0);
    for (index, claim) in segment.claims.iter().copied().enumerate() {
        let role = claim & RAW_STORE_PAGE_CLAIM_ROLE_MASK;
        if claim & RAW_STORE_PAGE_CLAIM_CURRENT == 0 {
            continue;
        }
        output[index] = match role {
            RAW_STORE_PAGE_ROLE_ALLOCATION_TREE => {
                RAW_STORE_PAGE_ROLE_ALLOCATION_TREE | RAW_STORE_PAGE_CLAIM_BASE
            }
            RAW_STORE_PAGE_ROLE_OBJECT_TREE
                if pages.object_root_changed
                    && raw_store_cow_path_contains_slot(
                        pages.object_replaced_pages,
                        segment_index,
                        index,
                    )? =>
            {
                role | RAW_STORE_PAGE_CLAIM_BASE
            }
            RAW_STORE_PAGE_ROLE_OBJECT_TREE => {
                role | RAW_STORE_PAGE_CLAIM_CURRENT | RAW_STORE_PAGE_CLAIM_BASE
            }
            RAW_STORE_PAGE_ROLE_REF_TREE
                if pages.ref_root_changed
                    && raw_store_cow_path_contains_slot(
                        pages.ref_replaced_pages,
                        segment_index,
                        index,
                    )? =>
            {
                role | RAW_STORE_PAGE_CLAIM_BASE
            }
            RAW_STORE_PAGE_ROLE_REF_TREE => {
                role | RAW_STORE_PAGE_CLAIM_CURRENT | RAW_STORE_PAGE_CLAIM_BASE
            }
            RAW_STORE_PAGE_ROLE_RECEIPT_TREE
                if pages.receipt_root_changed
                    && raw_store_cow_path_contains_slot(
                        pages.receipt_replaced_pages,
                        segment_index,
                        index,
                    )? =>
            {
                role | RAW_STORE_PAGE_CLAIM_BASE
            }
            RAW_STORE_PAGE_ROLE_RECEIPT_TREE => {
                role | RAW_STORE_PAGE_CLAIM_CURRENT | RAW_STORE_PAGE_CLAIM_BASE
            }
            RAW_STORE_PAGE_ROLE_OBJECT_RECORD => {
                role | RAW_STORE_PAGE_CLAIM_CURRENT
                    | RAW_STORE_PAGE_CLAIM_BASE
                    | RAW_STORE_PAGE_CLAIM_MERGED
            }
            RAW_STORE_PAGE_ROLE_TRANSACTION => 0,
            _ => return Err(RawStoreFormatError::PhysicalPageClaimMismatch),
        };
    }
    for page in pages.receipt_pages {
        if raw_store_segment_index(page.offset)? == segment_index {
            let page_index = raw_store_segment_data_page_index(page.offset)? - 1;
            if output[page_index] != 0 {
                return Err(RawStoreFormatError::PhysicalPageClaimDuplicate);
            }
            output[page_index] = RAW_STORE_PAGE_ROLE_RECEIPT_TREE | RAW_STORE_PAGE_CLAIM_CURRENT;
        }
    }
    if let Some(record) = pages.object_record {
        for ordinal in 0..record.page_count() {
            let offset = record.page_offset(ordinal)?;
            if raw_store_segment_index(offset)? == segment_index {
                let page_index = raw_store_segment_data_page_index(offset)? - 1;
                if output[page_index] != 0 {
                    return Err(RawStoreFormatError::PhysicalPageClaimDuplicate);
                }
                output[page_index] = RAW_STORE_PAGE_ROLE_OBJECT_RECORD
                    | RAW_STORE_PAGE_CLAIM_CURRENT
                    | RAW_STORE_PAGE_CLAIM_MERGED;
            }
        }
    }
    for page in pages.object_pages {
        if raw_store_segment_index(page.offset)? == segment_index {
            let page_index = raw_store_segment_data_page_index(page.offset)? - 1;
            if output[page_index] != 0 {
                return Err(RawStoreFormatError::PhysicalPageClaimDuplicate);
            }
            output[page_index] = RAW_STORE_PAGE_ROLE_OBJECT_TREE | RAW_STORE_PAGE_CLAIM_CURRENT;
        }
    }
    for page in pages.ref_pages {
        if raw_store_segment_index(page.offset)? == segment_index {
            let page_index = raw_store_segment_data_page_index(page.offset)? - 1;
            if output[page_index] != 0 {
                return Err(RawStoreFormatError::PhysicalPageClaimDuplicate);
            }
            output[page_index] = RAW_STORE_PAGE_ROLE_REF_TREE | RAW_STORE_PAGE_CLAIM_CURRENT;
        }
    }
    for page in pages.allocation_pages {
        if raw_store_segment_index(page.offset)? == segment_index {
            let page_index = raw_store_segment_data_page_index(page.offset)? - 1;
            if output[page_index] != 0 {
                return Err(RawStoreFormatError::PhysicalPageClaimDuplicate);
            }
            output[page_index] = RAW_STORE_PAGE_ROLE_ALLOCATION_TREE | RAW_STORE_PAGE_CLAIM_CURRENT;
        }
    }
    if raw_store_segment_index(pages.transaction_offset)? == segment_index {
        let page_index = raw_store_segment_data_page_index(pages.transaction_offset)? - 1;
        if output[page_index] != 0 {
            return Err(RawStoreFormatError::PhysicalPageClaimDuplicate);
        }
        output[page_index] = RAW_STORE_PAGE_ROLE_TRANSACTION | RAW_STORE_PAGE_CLAIM_CURRENT;
    }
    u16::try_from(
        output
            .iter()
            .filter(|claim| **claim & RAW_STORE_PAGE_CLAIM_ROLE_MASK != 0)
            .count(),
    )
    .map_err(|_| RawStoreFormatError::PhysicalPageClaimMismatch)
}

#[cfg(feature = "raw-store-format")]
fn raw_store_cow_path_contains_slot(
    path: &[[u8; RAW_STORE_PAGE_BYTES]],
    segment_index: usize,
    data_page_index: usize,
) -> Result<bool, RawStoreFormatError> {
    for page in path {
        let offset = read_u64(page, 32);
        if raw_store_segment_index(offset)? == segment_index
            && raw_store_segment_data_page_index(offset)? - 1 == data_page_index
        {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(feature = "raw-store-format")]
fn raw_store_allocate_data_page(
    cursor: u64,
    committed_capacity_bytes: u64,
) -> Result<(u64, u64), RawStoreFormatError> {
    if !valid_data_page_offset(cursor, committed_capacity_bytes) {
        return Err(RawStoreFormatError::InvalidAllocationCursor);
    }
    let after = cursor
        .checked_add(RAW_STORE_PAGE_BYTES as u64)
        .ok_or(RawStoreFormatError::CapacityOverflow)?;
    let next = if after == committed_capacity_bytes {
        after
    } else if after % RAW_STORE_SEGMENT_BYTES == 0 {
        after
            .checked_add(RAW_STORE_PAGE_BYTES as u64)
            .filter(|next| *next < committed_capacity_bytes)
            .ok_or(RawStoreFormatError::InvalidAllocationCursor)?
    } else {
        after
    };
    Ok((cursor, next))
}

#[cfg(feature = "raw-store-format")]
fn raw_store_validate_generation_placement(
    physical: &RawStorePhysicalPageLedger<'_>,
    pages: RawStoreGenerationPagePlan<'_>,
) -> Result<(), RawStoreFormatError> {
    let mut previous_offset = None;
    let mut previous_segment = None;
    let mut validate = |offset| {
        if previous_offset.is_some_and(|prior| offset <= prior) {
            return Err(RawStoreFormatError::InvalidAllocationCursor);
        }
        let segment_index = raw_store_segment_index(offset)?;
        let page_index = raw_store_segment_data_page_index(offset)?;
        let segment = physical
            .segments
            .get(segment_index)
            .ok_or(RawStoreFormatError::InvalidAllocationCursor)?;
        let state = RawStoreSegmentState::from_raw(segment.state)?;
        let first_in_segment = previous_segment != Some(segment_index);
        if !matches!(
            state,
            RawStoreSegmentState::Active | RawStoreSegmentState::Free
        ) || state == RawStoreSegmentState::Free && first_in_segment && page_index != 1
            || segment.claims[page_index - 1] & RAW_STORE_PAGE_CLAIM_ROLE_MASK != 0
        {
            return Err(RawStoreFormatError::AllocationWrongState);
        }
        previous_offset = Some(offset);
        previous_segment = Some(segment_index);
        Ok(())
    };
    for page in pages.receipt_pages {
        validate(page.offset)?;
    }
    if let Some(record) = pages.object_record {
        for ordinal in 0..record.page_count() {
            validate(record.page_offset(ordinal)?)?;
        }
    }
    for page in pages.object_pages {
        validate(page.offset)?;
    }
    for page in pages.ref_pages {
        validate(page.offset)?;
    }
    for page in pages.allocation_pages {
        validate(page.offset)?;
    }
    validate(pages.transaction_offset)?;
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_segment_index(offset: u64) -> Result<usize, RawStoreFormatError> {
    usize::try_from(
        offset
            .checked_sub(RAW_STORE_ARENA_OFFSET)
            .ok_or(RawStoreFormatError::InvalidAllocationCursor)?
            / RAW_STORE_SEGMENT_BYTES,
    )
    .map_err(|_| RawStoreFormatError::CapacityOverflow)
}

#[cfg(feature = "raw-store-format")]
fn raw_store_segment_data_page_index(offset: u64) -> Result<usize, RawStoreFormatError> {
    let relative = offset
        .checked_sub(RAW_STORE_ARENA_OFFSET)
        .ok_or(RawStoreFormatError::InvalidAllocationCursor)?;
    let page_index = (relative % RAW_STORE_SEGMENT_BYTES) / RAW_STORE_PAGE_BYTES as u64;
    if relative % RAW_STORE_PAGE_BYTES as u64 != 0
        || page_index == 0
        || page_index as usize > RAW_STORE_SEGMENT_DATA_PAGE_COUNT
    {
        return Err(RawStoreFormatError::InvalidAllocationCursor);
    }
    Ok(page_index as usize)
}

#[cfg(feature = "raw-store-format")]
fn raw_store_segment_offset(segment_index: usize) -> Result<u64, RawStoreFormatError> {
    RAW_STORE_ARENA_OFFSET
        .checked_add(
            (segment_index as u64)
                .checked_mul(RAW_STORE_SEGMENT_BYTES)
                .ok_or(RawStoreFormatError::CapacityOverflow)?,
        )
        .ok_or(RawStoreFormatError::CapacityOverflow)
}

#[cfg(feature = "raw-store-format")]
fn raw_store_segment_is_activated(
    physical: &RawStorePhysicalPageLedger<'_>,
    pages: RawStoreGenerationPagePlan<'_>,
    segment_index: usize,
) -> bool {
    physical.segments[segment_index].state == RawStoreSegmentState::Free as u8
        && pages.new_page_count_in_segment(segment_index) != 0
}

#[cfg(feature = "raw-store-format")]
fn raw_store_proposed_segment_fact(
    physical: &RawStorePhysicalPageLedger<'_>,
    pages: RawStoreGenerationPagePlan<'_>,
    proposed_generation: u64,
    segment_index: usize,
) -> Result<RawStoreProposedSegmentFact, RawStoreFormatError> {
    let segment = physical
        .segments
        .get(segment_index)
        .ok_or(RawStoreFormatError::AllocationIndexMismatch)?;
    let base_state = RawStoreSegmentState::from_raw(segment.state)?;
    let new_pages = pages.new_page_count_in_segment(segment_index);
    let activated = base_state == RawStoreSegmentState::Free && new_pages != 0;
    if new_pages != 0
        && !matches!(
            base_state,
            RawStoreSegmentState::Active | RawStoreSegmentState::Free
        )
    {
        return Err(RawStoreFormatError::AllocationWrongState);
    }
    let segment_generation = if activated {
        segment
            .segment_generation
            .checked_add(1)
            .filter(|generation| *generation != u64::MAX)
            .ok_or(RawStoreFormatError::InvalidGeneration)?
    } else {
        segment.segment_generation
    };
    let activated_anchor_generation = if activated {
        proposed_generation
    } else {
        segment.activated_anchor_generation
    };
    let last_new_segment = raw_store_segment_index(pages.transaction_offset)?;
    let state = if matches!(base_state, RawStoreSegmentState::Active)
        && segment_index < last_new_segment
        || activated && segment_index < last_new_segment
    {
        RawStoreSegmentState::Sealed
    } else if activated {
        RawStoreSegmentState::Active
    } else {
        base_state
    };
    let retained_live = segment
        .claims
        .iter()
        .filter(|claim| {
            **claim & RAW_STORE_PAGE_CLAIM_CURRENT != 0
                && **claim & RAW_STORE_PAGE_CLAIM_ROLE_MASK != RAW_STORE_PAGE_ROLE_TRANSACTION
        })
        .count() as u32;
    let live_pages = retained_live
        .checked_add(new_pages)
        .filter(|count| *count <= RAW_STORE_SEGMENT_DATA_PAGE_COUNT as u32)
        .ok_or(RawStoreFormatError::AllocationChargeMismatch)?;
    let charged_pages = u32::from(segment.expected_charged_pages)
        .checked_add(new_pages)
        .filter(|count| *count <= RAW_STORE_SEGMENT_DATA_PAGE_COUNT as u32 + 1)
        .ok_or(RawStoreFormatError::AllocationChargeMismatch)?;
    if matches!(
        state,
        RawStoreSegmentState::Free | RawStoreSegmentState::Retired
    ) && (live_pages != 0 || charged_pages != 1)
        || !matches!(
            state,
            RawStoreSegmentState::Free | RawStoreSegmentState::Retired
        ) && charged_pages < live_pages + 1
    {
        return Err(RawStoreFormatError::AllocationChargeMismatch);
    }
    let header_digest = if activated {
        raw_store_segment_header_digest(
            physical.anchor.store_id,
            segment_index as u64,
            segment_generation,
            activated_anchor_generation,
        )?
    } else {
        segment.header_digest
    };
    Ok(RawStoreProposedSegmentFact {
        segment_generation,
        activated_anchor_generation,
        state,
        live_pages,
        charged_pages,
        header_digest,
    })
}

#[cfg(feature = "raw-store-format")]
fn encode_raw_store_segment_header(
    store_id: [u8; 32],
    segment_index: u64,
    segment_generation: u64,
    activated_anchor_generation: u64,
    output: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    output.fill(0);
    encode_raw_store_segment_header_prefix(
        store_id,
        segment_index,
        segment_generation,
        activated_anchor_generation,
        (&mut output[..RAW_STORE_SEGMENT_HEADER_BYTES])
            .try_into()
            .unwrap(),
    )?;
    let digest = raw_store_page_digest(RawStorePageKind::SegmentHeader, output)?;
    output[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
    Ok(())
}

// Allocation/write-set planning needs the digest, not a 4 KiB page. Hash the exact same prefix
// and canonical zero tail in bounded chunks, without reserving another page on the Native stack.
#[cfg(feature = "raw-store-format")]
fn raw_store_segment_header_digest(
    store_id: [u8; 32],
    segment_index: u64,
    segment_generation: u64,
    activated_anchor_generation: u64,
) -> Result<[u8; 32], RawStoreFormatError> {
    let mut header = [0u8; RAW_STORE_SEGMENT_HEADER_BYTES];
    encode_raw_store_segment_header_prefix(
        store_id,
        segment_index,
        segment_generation,
        activated_anchor_generation,
        &mut header,
    )?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(RAW_STORE_PAGE_DIGEST_DOMAIN);
    hasher.update(&(RawStorePageKind::SegmentHeader as u16).to_le_bytes());
    hasher.update(&header);
    let zeros = [0u8; 64];
    let mut remaining = RAW_STORE_PAGE_BYTES - RAW_STORE_SEGMENT_HEADER_BYTES;
    while remaining != 0 {
        let count = core::cmp::min(remaining, zeros.len());
        hasher.update(&zeros[..count]);
        remaining -= count;
    }
    Ok(*hasher.finalize().as_bytes())
}

#[cfg(feature = "raw-store-format")]
fn encode_raw_store_segment_header_prefix(
    store_id: [u8; 32],
    segment_index: u64,
    segment_generation: u64,
    activated_anchor_generation: u64,
    output: &mut [u8; RAW_STORE_SEGMENT_HEADER_BYTES],
) -> Result<(), RawStoreFormatError> {
    output.fill(0);
    output[..8].copy_from_slice(&RAW_STORE_SEGMENT_HEADER_MAGIC);
    put_u16(output, 8, RAW_STORE_FORMAT_VERSION);
    put_u16(output, 10, RAW_STORE_SEGMENT_HEADER_BYTES as u16);
    put_u16(output, 12, RawStorePageKind::SegmentHeader as u16);
    output[16..48].copy_from_slice(&store_id);
    put_u64(output, 48, segment_index);
    put_u64(
        output,
        56,
        RAW_STORE_ARENA_OFFSET
            .checked_add(
                segment_index
                    .checked_mul(RAW_STORE_SEGMENT_BYTES)
                    .ok_or(RawStoreFormatError::CapacityOverflow)?,
            )
            .ok_or(RawStoreFormatError::CapacityOverflow)?,
    );
    put_u64(output, 64, segment_generation);
    put_u64(
        output,
        72,
        segment_generation
            .checked_sub(1)
            .ok_or(RawStoreFormatError::InvalidGeneration)?,
    );
    put_u64(output, 80, activated_anchor_generation);
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn encode_raw_store_allocation_page(
    physical: &RawStorePhysicalPageLedger<'_>,
    pages: RawStoreGenerationPagePlan<'_>,
    proposed_generation: u64,
    page_index: usize,
    output: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    let page = *pages
        .allocation_pages
        .get(page_index)
        .ok_or(RawStoreFormatError::AllocationScratchMismatch)?;
    let source_start = page.source_start as usize;
    let source_count = page.source_count as usize;
    if source_count == 0 {
        return Err(RawStoreFormatError::InvalidPageEntryCount);
    }
    let entry_bytes = if page.level == 0 { 96 } else { 80 };
    output.fill(0);
    output[..8].copy_from_slice(&RAW_STORE_TREE_PAGE_MAGIC);
    put_u16(output, 8, RAW_STORE_FORMAT_VERSION);
    put_u16(output, 10, RawStoreTreeKind::Allocation as u16);
    output[12] = page.level;
    put_u16(output, 14, source_count as u16);
    put_u16(output, 16, RAW_STORE_TREE_HEADER_BYTES as u16);
    let segment_index = raw_store_segment_index(page.offset)?;
    let segment =
        raw_store_proposed_segment_fact(physical, pages, proposed_generation, segment_index)?;
    put_u64(output, 24, segment.segment_generation);
    put_u64(output, 32, page.offset);
    put_u32(output, 80, (source_count * entry_bytes) as u32);
    for entry_index in 0..source_count {
        let output_offset = RAW_STORE_TREE_HEADER_BYTES + entry_index * entry_bytes;
        if page.level == 0 {
            let segment_index = source_start + entry_index;
            let fact = raw_store_proposed_segment_fact(
                physical,
                pages,
                proposed_generation,
                segment_index,
            )?;
            put_u64(output, output_offset, segment_index as u64);
            put_u64(output, output_offset + 40, fact.segment_generation);
            output[output_offset + 48] = fact.state as u8;
            put_u32(output, output_offset + 56, fact.live_pages);
            put_u32(output, output_offset + 60, fact.charged_pages);
            output[output_offset + 64..output_offset + 96].copy_from_slice(&fact.header_digest);
        } else {
            let child = pages
                .allocation_pages
                .get(source_start + entry_index)
                .ok_or(RawStoreFormatError::InvalidPagePayload)?;
            if digest_is_zero(&child.digest) {
                return Err(RawStoreFormatError::InvalidPageDigest);
            }
            output[output_offset..output_offset + 40].copy_from_slice(&child.maximum_key);
            put_u64(output, output_offset + 40, child.offset);
            output[output_offset + 48..output_offset + 80].copy_from_slice(&child.digest);
        }
    }
    let digest = raw_store_tree_page_digest(RawStoreTreeKind::Allocation, output)?;
    output[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_allocation_key(segment_index: u64) -> [u8; 40] {
    let mut key = [0u8; 40];
    put_u64(&mut key, 0, segment_index);
    key
}

#[cfg(feature = "raw-store-format")]
fn raw_store_generation_write_set(
    physical: &RawStorePhysicalPageLedger<'_>,
    pages: RawStoreGenerationPagePlan<'_>,
    proposed_generation: u64,
    activated_segment_count: usize,
) -> Result<(u64, [u8; 32]), RawStoreFormatError> {
    let page_count = pages
        .receipt_pages
        .len()
        .checked_add(pages.object_record.map_or(0, |record| record.page_count()))
        .and_then(|count| count.checked_add(pages.object_pages.len()))
        .and_then(|count| count.checked_add(pages.ref_pages.len()))
        .and_then(|count| count.checked_add(pages.allocation_pages.len()))
        .and_then(|count| count.checked_add(activated_segment_count))
        .and_then(|count| u64::try_from(count).ok())
        .ok_or(RawStoreFormatError::InvalidWriteSet)?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(RAW_STORE_WRITE_SET_DIGEST_DOMAIN);
    hasher.update(&page_count.to_le_bytes());
    let mut receipt_index = 0usize;
    let mut object_record_index = 0usize;
    let mut object_index = 0usize;
    let mut ref_index = 0usize;
    let mut allocation_index = 0usize;
    let mut last_offset = None;
    for segment_index in 0..physical.segments.len() {
        let header_offset = raw_store_segment_offset(segment_index)?;
        while pages
            .receipt_pages
            .get(receipt_index)
            .is_some_and(|page| page.offset < header_offset)
        {
            raw_store_hash_write_set_pair(
                &mut hasher,
                &mut last_offset,
                pages.receipt_pages[receipt_index].offset,
                pages.receipt_pages[receipt_index].digest,
            )?;
            receipt_index += 1;
        }
        while pages.object_record.is_some_and(|record| {
            object_record_index < record.page_count()
                && record
                    .page_offset(object_record_index)
                    .is_ok_and(|offset| offset < header_offset)
        }) {
            let record = pages
                .object_record
                .ok_or(RawStoreFormatError::InvalidWriteSet)?;
            raw_store_hash_write_set_pair(
                &mut hasher,
                &mut last_offset,
                record.page_offset(object_record_index)?,
                record.page_digest(object_record_index)?,
            )?;
            object_record_index += 1;
        }
        while pages
            .object_pages
            .get(object_index)
            .is_some_and(|page| page.offset < header_offset)
        {
            raw_store_hash_write_set_pair(
                &mut hasher,
                &mut last_offset,
                pages.object_pages[object_index].offset,
                pages.object_pages[object_index].digest,
            )?;
            object_index += 1;
        }
        while pages
            .ref_pages
            .get(ref_index)
            .is_some_and(|page| page.offset < header_offset)
        {
            raw_store_hash_write_set_pair(
                &mut hasher,
                &mut last_offset,
                pages.ref_pages[ref_index].offset,
                pages.ref_pages[ref_index].digest,
            )?;
            ref_index += 1;
        }
        while pages
            .allocation_pages
            .get(allocation_index)
            .is_some_and(|page| page.offset < header_offset)
        {
            raw_store_hash_write_set_pair(
                &mut hasher,
                &mut last_offset,
                pages.allocation_pages[allocation_index].offset,
                pages.allocation_pages[allocation_index].digest,
            )?;
            allocation_index += 1;
        }
        if raw_store_segment_is_activated(physical, pages, segment_index) {
            let fact = raw_store_proposed_segment_fact(
                physical,
                pages,
                proposed_generation,
                segment_index,
            )?;
            raw_store_hash_write_set_pair(
                &mut hasher,
                &mut last_offset,
                header_offset,
                fact.header_digest,
            )?;
        }
    }
    while receipt_index < pages.receipt_pages.len() {
        raw_store_hash_write_set_pair(
            &mut hasher,
            &mut last_offset,
            pages.receipt_pages[receipt_index].offset,
            pages.receipt_pages[receipt_index].digest,
        )?;
        receipt_index += 1;
    }
    if let Some(record) = pages.object_record {
        while object_record_index < record.page_count() {
            raw_store_hash_write_set_pair(
                &mut hasher,
                &mut last_offset,
                record.page_offset(object_record_index)?,
                record.page_digest(object_record_index)?,
            )?;
            object_record_index += 1;
        }
    }
    while object_index < pages.object_pages.len() {
        raw_store_hash_write_set_pair(
            &mut hasher,
            &mut last_offset,
            pages.object_pages[object_index].offset,
            pages.object_pages[object_index].digest,
        )?;
        object_index += 1;
    }
    while ref_index < pages.ref_pages.len() {
        raw_store_hash_write_set_pair(
            &mut hasher,
            &mut last_offset,
            pages.ref_pages[ref_index].offset,
            pages.ref_pages[ref_index].digest,
        )?;
        ref_index += 1;
    }
    while allocation_index < pages.allocation_pages.len() {
        raw_store_hash_write_set_pair(
            &mut hasher,
            &mut last_offset,
            pages.allocation_pages[allocation_index].offset,
            pages.allocation_pages[allocation_index].digest,
        )?;
        allocation_index += 1;
    }
    let digest = *hasher.finalize().as_bytes();
    if page_count == 0 || digest_is_zero(&digest) {
        return Err(RawStoreFormatError::InvalidWriteSet);
    }
    Ok((page_count, digest))
}

#[cfg(feature = "raw-store-format")]
fn raw_store_hash_write_set_pair(
    hasher: &mut blake3::Hasher,
    last_offset: &mut Option<u64>,
    offset: u64,
    digest: [u8; 32],
) -> Result<(), RawStoreFormatError> {
    if last_offset.is_some_and(|last| offset <= last) || digest_is_zero(&digest) {
        return Err(RawStoreFormatError::WriteSetOutOfOrder);
    }
    hasher.update(&offset.to_le_bytes());
    hasher.update(&digest);
    *last_offset = Some(offset);
    Ok(())
}

#[cfg(feature = "raw-store-format")]
#[allow(clippy::too_many_arguments)]
fn encode_raw_store_transaction(
    base_index: u8,
    base: RawStoreAnchor,
    base_digest: [u8; 32],
    proposed_index: u8,
    proposed: RawStoreAnchor,
    operation: RawStoreTransactionOperation,
    store_domain_id: u64,
    operation_id: u64,
    request_digest: [u8; 32],
    transaction_segment_generation: u64,
    write_set_page_count: u64,
    write_set_digest: [u8; 32],
    proposed_intent: [u8; 32],
    output: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    if base_index ^ 1 != proposed_index {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }
    output.fill(0);
    output[..8].copy_from_slice(&RAW_STORE_TRANSACTION_PAGE_MAGIC);
    put_u16(output, 8, RAW_STORE_FORMAT_VERSION);
    put_u16(output, 10, RAW_STORE_TRANSACTION_HEADER_BYTES as u16);
    put_u16(output, 12, RawStorePageKind::Transaction as u16);
    put_u16(output, 14, operation as u16);
    output[20] = proposed_index;
    output[21] = base.session_state.flags() as u8;
    output[22] = proposed.session_state.flags() as u8;
    put_u64(output, 24, transaction_segment_generation);
    put_u64(output, 32, proposed.last_transaction_offset);
    put_u64(output, 40, base.anchor_generation);
    output[48..80].copy_from_slice(&base_digest);
    put_u64(output, 80, base.session_sequence);
    put_u64(output, 88, base.clean_session_sequence);
    put_u64(output, 96, base.unclean_recovery_count);
    put_u64(output, 104, base.committed_capacity_bytes);
    put_u64(output, 112, base.allocation_cursor);
    put_u64(output, 120, base.charged_bytes);
    put_u64(output, 128, proposed.anchor_generation);
    put_u64(output, 136, proposed.session_sequence);
    put_u64(output, 144, proposed.clean_session_sequence);
    put_u64(output, 152, proposed.unclean_recovery_count);
    put_u64(output, 160, proposed.committed_capacity_bytes);
    put_u64(output, 168, proposed.allocation_cursor);
    put_u64(output, 176, proposed.charged_bytes);
    put_u64(output, 184, store_domain_id);
    put_u64(output, 192, operation_id);
    output[200..232].copy_from_slice(&request_digest);
    for (offset, base_root, proposed_root) in [
        (
            232,
            raw_store_anchor_root(base, RawStoreTreeKind::Allocation),
            raw_store_anchor_root(proposed, RawStoreTreeKind::Allocation),
        ),
        (
            312,
            raw_store_anchor_root(base, RawStoreTreeKind::Object),
            raw_store_anchor_root(proposed, RawStoreTreeKind::Object),
        ),
        (
            392,
            raw_store_anchor_root(base, RawStoreTreeKind::Ref),
            raw_store_anchor_root(proposed, RawStoreTreeKind::Ref),
        ),
        (
            472,
            raw_store_anchor_root(base, RawStoreTreeKind::Receipt),
            raw_store_anchor_root(proposed, RawStoreTreeKind::Receipt),
        ),
    ] {
        put_u64(output, offset, base_root.offset());
        output[offset + 8..offset + 40].copy_from_slice(&base_root.digest());
        put_u64(output, offset + 40, proposed_root.offset());
        output[offset + 48..offset + 80].copy_from_slice(&proposed_root.digest());
    }
    put_u64(output, 552, write_set_page_count);
    output[560..592].copy_from_slice(&write_set_digest);
    output[592..624].copy_from_slice(&proposed_intent);
    let digest = raw_store_page_digest(RawStorePageKind::Transaction, output)?;
    output[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
    RawStoreTransactionPageView::parse(output, proposed.committed_capacity_bytes)?;
    Ok(())
}

// Store only the canonical nonzero prefix in the plan. Reconstruction uses the digest already
// committed by its anchor, then runs the same parser (including digest and reserved-byte checks).
// No semantic fields are recomputed and no new transaction identity is created here.
#[cfg(feature = "raw-store-format")]
fn render_raw_store_transaction(
    header: &[u8; RAW_STORE_TRANSACTION_HEADER_BYTES],
    proposed: RawStoreAnchor,
    output: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    output.fill(0);
    output[..RAW_STORE_TRANSACTION_HEADER_BYTES].copy_from_slice(header);
    output[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&proposed.last_transaction_digest);
    RawStoreTransactionPageView::parse(output, proposed.committed_capacity_bytes)?;
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_choose_next_source<Source: Copy>(
    next: &mut Option<(u64, Source)>,
    lower_offset: Option<u64>,
    offset: u64,
    source: Source,
) {
    if lower_offset.is_none_or(|lower| offset > lower)
        && next.is_none_or(|(candidate, _)| offset < candidate)
    {
        *next = Some((offset, source));
    }
}

/// Exact page read requested by the physical-ledger-driven canonical write-set scan.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStorePhysicalWriteSetRequest {
    offset: u64,
    kind: RawStorePageKind,
    segment_generation: u64,
}

#[cfg(feature = "raw-store-format")]
impl RawStorePhysicalWriteSetRequest {
    pub const fn offset(self) -> u64 {
        self.offset
    }

    pub const fn kind(self) -> RawStorePageKind {
        self.kind
    }
}

/// Exact transaction write-set reconstructed from one completed physical page ledger.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStorePhysicalWriteSetClosure {
    store_id: [u8; 32],
    anchor_generation: u64,
    transaction_offset: u64,
    transaction_digest: [u8; 32],
    page_count: u64,
    digest: [u8; 32],
}

#[cfg(feature = "raw-store-format")]
impl RawStorePhysicalWriteSetClosure {
    pub const fn store_id(self) -> [u8; 32] {
        self.store_id
    }

    pub const fn anchor_generation(self) -> u64 {
        self.anchor_generation
    }

    pub const fn transaction_offset(self) -> u64 {
        self.transaction_offset
    }

    pub const fn transaction_digest(self) -> [u8; 32] {
        self.transaction_digest
    }

    pub const fn page_count(self) -> u64 {
        self.page_count
    }

    pub const fn digest(self) -> [u8; 32] {
        self.digest
    }
}

/// Offset-ordered rescan of the exact pages that the physical ledger classifies as newly
/// published by the selected transaction.
#[cfg(feature = "raw-store-format")]
pub struct RawStorePhysicalWriteSetVerifier<'ledger> {
    segments: &'ledger [RawStoreSegmentPageLedger],
    store_id: [u8; 32],
    anchor_generation: u64,
    committed_capacity_bytes: u64,
    transaction_offset: u64,
    transaction_digest: [u8; 32],
    segment_index: usize,
    page_index: usize,
    pending: Option<RawStorePhysicalWriteSetRequest>,
    scan_complete: bool,
    write_set: RawStoreWriteSetVerifier,
}

#[cfg(feature = "raw-store-format")]
impl<'ledger> RawStorePhysicalWriteSetVerifier<'ledger> {
    pub fn new(
        ledger: &'ledger RawStorePhysicalPageLedger<'_>,
        selected: RawStoreSelectedTransaction<'_>,
    ) -> Result<Self, RawStoreFormatError> {
        let transaction = selected.transaction();
        if !ledger.selected_transaction_matches(selected)
            || ledger.current_trees.iter().any(|tree| !tree.closed)
            || ledger.base_trees.iter().any(|tree| !tree.closed)
            || !ledger.current_object_records_closed
            || !ledger.object_merge_closed
            || ledger.segments.iter().any(|segment| {
                !segment.inventory_present
                    || segment.observed_live_pages != segment.expected_live_pages
            })
        {
            return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
        }
        Ok(Self {
            segments: ledger.segments,
            store_id: ledger.anchor.store_id,
            anchor_generation: ledger.anchor.anchor_generation,
            committed_capacity_bytes: ledger.anchor.committed_capacity_bytes,
            transaction_offset: transaction.self_offset(),
            transaction_digest: transaction.page_digest(),
            segment_index: 0,
            page_index: 0,
            pending: None,
            scan_complete: false,
            write_set: RawStoreWriteSetVerifier::new(transaction),
        })
    }

    pub fn next_request(
        &mut self,
    ) -> Result<Option<RawStorePhysicalWriteSetRequest>, RawStoreFormatError> {
        if let Some(pending) = self.pending {
            return Ok(Some(pending));
        }
        while self.segment_index < self.segments.len() {
            let segment = &self.segments[self.segment_index];
            if self.page_index == 0 {
                if segment.activated_anchor_generation == self.anchor_generation {
                    let offset = RAW_STORE_ARENA_OFFSET
                        + self.segment_index as u64 * RAW_STORE_SEGMENT_BYTES;
                    self.write_set.observe(offset, segment.header_digest)?;
                }
                self.page_index = 1;
                continue;
            }
            if self.page_index > RAW_STORE_SEGMENT_DATA_PAGE_COUNT {
                self.segment_index += 1;
                self.page_index = 0;
                continue;
            }
            let claim = segment.claims[self.page_index - 1];
            let role = claim & RAW_STORE_PAGE_CLAIM_ROLE_MASK;
            let current_only =
                claim & RAW_STORE_PAGE_CLAIM_CURRENT != 0 && claim & RAW_STORE_PAGE_CLAIM_BASE == 0;
            let kind = match role {
                RAW_STORE_PAGE_ROLE_ALLOCATION_TREE if current_only => {
                    Some(RawStorePageKind::AllocationTree)
                }
                RAW_STORE_PAGE_ROLE_OBJECT_TREE if current_only => {
                    Some(RawStorePageKind::ObjectTree)
                }
                RAW_STORE_PAGE_ROLE_REF_TREE if current_only => Some(RawStorePageKind::RefTree),
                RAW_STORE_PAGE_ROLE_RECEIPT_TREE if current_only => {
                    Some(RawStorePageKind::ReceiptTree)
                }
                RAW_STORE_PAGE_ROLE_OBJECT_RECORD if current_only => {
                    if claim & RAW_STORE_PAGE_CLAIM_MERGED == 0 {
                        return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
                    }
                    Some(RawStorePageKind::ObjectHeader)
                }
                _ => None,
            };
            if let Some(kind) = kind {
                let offset = RAW_STORE_ARENA_OFFSET
                    + self.segment_index as u64 * RAW_STORE_SEGMENT_BYTES
                    + self.page_index as u64 * RAW_STORE_PAGE_BYTES as u64;
                let request = RawStorePhysicalWriteSetRequest {
                    offset,
                    kind,
                    segment_generation: segment.segment_generation,
                };
                self.pending = Some(request);
                return Ok(Some(request));
            }
            self.page_index += 1;
        }
        self.scan_complete = true;
        Ok(None)
    }

    pub fn consume(
        &mut self,
        request: RawStorePhysicalWriteSetRequest,
        page: &[u8],
    ) -> Result<(), RawStoreFormatError> {
        if self.pending != Some(request) {
            return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
        }
        match request.kind {
            RawStorePageKind::AllocationTree
            | RawStorePageKind::ObjectTree
            | RawStorePageKind::RefTree
            | RawStorePageKind::ReceiptTree => {
                let expected_kind = match request.kind {
                    RawStorePageKind::AllocationTree => RawStoreTreeKind::Allocation,
                    RawStorePageKind::ObjectTree => RawStoreTreeKind::Object,
                    RawStorePageKind::RefTree => RawStoreTreeKind::Ref,
                    RawStorePageKind::ReceiptTree => RawStoreTreeKind::Receipt,
                    _ => unreachable!(),
                };
                let view = RawStoreTreePageView::parse(page, self.committed_capacity_bytes)?;
                if view.kind() != expected_kind
                    || view.self_offset() != request.offset
                    || view.segment_generation() != request.segment_generation
                {
                    return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
                }
                self.write_set.observe(request.offset, view.page_digest())?;
                self.page_index += 1;
            }
            RawStorePageKind::ObjectHeader => {
                let header = RawStoreObjectHeaderView::parse(page, self.committed_capacity_bytes)?;
                if header.self_offset() != request.offset
                    || header.segment_generation() != request.segment_generation
                {
                    return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
                }
                let record_pages = header.record_pages() as usize;
                if self.page_index + record_pages > RAW_STORE_SEGMENT_DATA_PAGE_COUNT + 1
                    || self.write_set.observed_count + record_pages as u64
                        > self.write_set.expected_count
                {
                    return Err(RawStoreFormatError::IncompleteWriteSet);
                }
                let segment = &self.segments[self.segment_index];
                for index in 0..record_pages {
                    let claim = segment.claims[self.page_index + index - 1];
                    if claim & RAW_STORE_PAGE_CLAIM_ROLE_MASK != RAW_STORE_PAGE_ROLE_OBJECT_RECORD
                        || claim & RAW_STORE_PAGE_CLAIM_CURRENT == 0
                        || claim & RAW_STORE_PAGE_CLAIM_BASE != 0
                        || claim & RAW_STORE_PAGE_CLAIM_MERGED == 0
                    {
                        return Err(RawStoreFormatError::PhysicalPageClaimMismatch);
                    }
                }
                let mut preflight_count = self.write_set.observed_count;
                let mut preflight_last = self.write_set.last_offset;
                self.write_set.preflight_observe(
                    preflight_count,
                    preflight_last,
                    header.self_offset(),
                    header.page_digest(),
                )?;
                preflight_count += 1;
                preflight_last = Some(header.self_offset());
                for index in 0..header.payload_page_count() {
                    let offset = header
                        .payload_page_offset(index)
                        .ok_or(RawStoreFormatError::InvalidObjectHeader)?;
                    let digest = header
                        .payload_page_digest(index)
                        .ok_or(RawStoreFormatError::InvalidObjectHeader)?;
                    self.write_set.preflight_observe(
                        preflight_count,
                        preflight_last,
                        offset,
                        digest,
                    )?;
                    preflight_count += 1;
                    preflight_last = Some(offset);
                }

                // The whole record has passed the same checks as `observe`; commit is now
                // infallible, so a failed record can never leave a partial write-set hash.
                self.write_set
                    .commit_observe(header.self_offset(), header.page_digest());
                for index in 0..header.payload_page_count() {
                    self.write_set.commit_observe(
                        header
                            .payload_page_offset(index)
                            .expect("parsed object header has every payload offset"),
                        header
                            .payload_page_digest(index)
                            .expect("parsed object header has every payload digest"),
                    );
                }
                self.page_index += record_pages;
            }
            _ => return Err(RawStoreFormatError::PhysicalPageClaimMismatch),
        }
        self.pending = None;
        Ok(())
    }

    pub fn finish(&self) -> Result<RawStorePhysicalWriteSetClosure, RawStoreFormatError> {
        if !self.scan_complete || self.pending.is_some() {
            return Err(RawStoreFormatError::IncompleteWriteSet);
        }
        let digest = self.write_set.finish()?;
        Ok(RawStorePhysicalWriteSetClosure {
            store_id: self.store_id,
            anchor_generation: self.anchor_generation,
            transaction_offset: self.transaction_offset,
            transaction_digest: self.transaction_digest,
            page_count: self.write_set.observed_count,
            digest,
        })
    }
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawStoreAllocationLeafExpectation {
    segment_index: u64,
    segment_generation: u64,
    state: RawStoreSegmentState,
    live_pages: u32,
    charged_pages: u32,
    header_digest: [u8; 32],
}

/// Exact segment-header page requested by an allocation inventory walk.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreSegmentHeaderRequest {
    offset: u64,
    digest: [u8; 32],
}

#[cfg(feature = "raw-store-format")]
impl RawStoreSegmentHeaderRequest {
    pub const fn offset(self) -> u64 {
        self.offset
    }

    pub const fn digest(self) -> [u8; 32] {
        self.digest
    }
}

/// Complete selected-anchor allocation inventory. It is not a reachable-page or mount receipt.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreAllocationClosure {
    allocation_root: RawStoreRootPair,
    segment_count: u64,
    live_pages: u64,
    charged_pages: u64,
    charged_bytes: u64,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreAllocationClosure {
    pub const fn allocation_root(self) -> RawStoreRootPair {
        self.allocation_root
    }

    pub const fn segment_count(self) -> u64 {
        self.segment_count
    }

    pub const fn live_pages(self) -> u64 {
        self.live_pages
    }

    pub const fn charged_pages(self) -> u64 {
        self.charged_pages
    }

    pub const fn charged_bytes(self) -> u64 {
        self.charged_bytes
    }
}

/// Fixed-journal join between selected allocation leaves, immutable segment headers and the
/// caller-owned capacity-bounded physical-page ledger.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreAllocationClosureVerifier<'scratch> {
    anchor: RawStoreAnchor,
    segment_count: u64,
    next_segment_index: u64,
    total_live_pages: u64,
    total_charged_pages: u64,
    observed_tree_pages: u64,
    observed_leaf_pages: u64,
    pending: [Option<RawStoreAllocationLeafExpectation>; RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES],
    pending_count: usize,
    pending_next: usize,
    physical: RawStorePhysicalPageLedger<'scratch>,
}

#[cfg(feature = "raw-store-format")]
impl<'scratch> RawStoreAllocationClosureVerifier<'scratch> {
    pub fn new(
        selection: RawStoreAnchorSelection,
        scratch: &'scratch mut [RawStoreSegmentPageLedger],
    ) -> Result<Self, RawStoreFormatError> {
        let anchor = selection.anchor();
        Ok(Self {
            anchor,
            segment_count: (anchor.committed_capacity_bytes - RAW_STORE_ARENA_OFFSET)
                / RAW_STORE_SEGMENT_BYTES,
            next_segment_index: 0,
            total_live_pages: 0,
            total_charged_pages: 0,
            observed_tree_pages: 0,
            observed_leaf_pages: 0,
            pending: [None; RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES],
            pending_count: 0,
            pending_next: 0,
            physical: RawStorePhysicalPageLedger::new(selection.active_index(), anchor, scratch)?,
        })
    }

    pub fn observe_tree_page(
        &mut self,
        walked: RawStoreWalkedTreePage<'_>,
    ) -> Result<(), RawStoreFormatError> {
        let page = walked.view();
        if self.pending_next != self.pending_count {
            return Err(RawStoreFormatError::AllocationWrongState);
        }
        if walked.root().offset() != self.anchor.allocation_root_offset
            || !constant_time_eq::constant_time_eq_32(
                &walked.root().digest(),
                &self.anchor.allocation_root_digest,
            )
            || page.kind() != RawStoreTreeKind::Allocation
        {
            return Err(RawStoreFormatError::AllocationWrongState);
        }
        if page.level() != 0 {
            self.physical.claim_current_allocation_tree(page)?;
            self.observed_tree_pages += 1;
            return Ok(());
        }
        let entry_count = page.entry_count() as usize;
        if entry_count > RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES
            || self
                .next_segment_index
                .checked_add(entry_count as u64)
                .is_none_or(|end| end > self.segment_count)
        {
            return Err(RawStoreFormatError::AllocationIndexMismatch);
        }
        for index in 0..entry_count {
            let entry = page.entry(index);
            if read_u64(entry, 0) != self.next_segment_index + index as u64 {
                return Err(RawStoreFormatError::AllocationIndexMismatch);
            }
        }

        let mut pending = [None; RAW_STORE_ALLOCATION_LEAF_MAX_ENTRIES];
        for index in 0..entry_count {
            let entry = page.entry(index);
            pending[index] = Some(RawStoreAllocationLeafExpectation {
                segment_index: read_u64(entry, 0),
                segment_generation: read_u64(entry, 40),
                state: RawStoreSegmentState::from_raw(entry[48])?,
                live_pages: read_u32(entry, 56),
                charged_pages: read_u32(entry, 60),
                header_digest: read_array(entry, 64),
            });
        }
        self.physical.claim_current_allocation_tree(page)?;
        self.pending = pending;
        self.pending_count = entry_count;
        self.pending_next = 0;
        self.observed_tree_pages += 1;
        self.observed_leaf_pages += 1;
        Ok(())
    }

    pub fn next_header_request(&self) -> Option<RawStoreSegmentHeaderRequest> {
        let expected = self
            .pending
            .get(self.pending_next)
            .and_then(|entry| *entry)?;
        let offset = RAW_STORE_ARENA_OFFSET.checked_add(
            expected
                .segment_index
                .checked_mul(RAW_STORE_SEGMENT_BYTES)?,
        )?;
        Some(RawStoreSegmentHeaderRequest {
            offset,
            digest: expected.header_digest,
        })
    }

    pub fn consume_header(&mut self, page: &[u8]) -> Result<(), RawStoreFormatError> {
        let Some(expected) = self.pending.get(self.pending_next).and_then(|entry| *entry) else {
            return Err(RawStoreFormatError::AllocationWrongState);
        };
        let header = RawStoreSegmentHeaderView::parse(page, self.anchor.committed_capacity_bytes)?;
        if header.store_id() != self.anchor.store_id
            || header.segment_index() != expected.segment_index
            || header.segment_generation() != expected.segment_generation
            || header.activated_anchor_generation() > self.anchor.anchor_generation
            || !constant_time_eq::constant_time_eq_32(
                &header.page_digest(),
                &expected.header_digest,
            )
        {
            return Err(RawStoreFormatError::AllocationHeaderMismatch);
        }
        let total_live_pages = self
            .total_live_pages
            .checked_add(u64::from(expected.live_pages))
            .ok_or(RawStoreFormatError::AllocationChargeMismatch)?;
        let total_charged_pages = self
            .total_charged_pages
            .checked_add(u64::from(expected.charged_pages))
            .ok_or(RawStoreFormatError::AllocationChargeMismatch)?;
        self.physical.record_inventory(expected, header)?;

        self.total_live_pages = total_live_pages;
        self.total_charged_pages = total_charged_pages;
        self.next_segment_index += 1;
        self.pending_next += 1;
        if self.pending_next == self.pending_count {
            self.pending.fill(None);
            self.pending_count = 0;
            self.pending_next = 0;
        }
        Ok(())
    }

    pub fn finish(
        self,
        tree: RawStoreTreeClosure,
    ) -> Result<
        (
            RawStoreAllocationClosure,
            RawStorePhysicalPageLedger<'scratch>,
        ),
        RawStoreFormatError,
    > {
        if self.pending_next != self.pending_count
            || self.next_segment_index != self.segment_count
            || tree.kind() != RawStoreTreeKind::Allocation
            || tree.root_offset() != self.anchor.allocation_root_offset
            || !constant_time_eq::constant_time_eq_32(
                &tree.root_digest(),
                &self.anchor.allocation_root_digest,
            )
            || self.observed_tree_pages != tree.page_count()
            || self.observed_leaf_pages != tree.leaf_count()
        {
            return Err(RawStoreFormatError::IncompleteTree);
        }
        let first_key = [0u8; 40];
        let mut last_key = [0u8; 40];
        put_u64(&mut last_key, 0, self.segment_count - 1);
        if tree.first_key() != first_key || tree.last_key() != last_key {
            return Err(RawStoreFormatError::AllocationIndexMismatch);
        }
        let charged_bytes = self
            .total_charged_pages
            .checked_mul(RAW_STORE_PAGE_BYTES as u64)
            .ok_or(RawStoreFormatError::AllocationChargeMismatch)?;
        if charged_bytes != self.anchor.charged_bytes {
            return Err(RawStoreFormatError::AllocationChargeMismatch);
        }
        let mut physical = self.physical;
        physical.close_current_allocation_tree(tree)?;
        Ok((
            RawStoreAllocationClosure {
                allocation_root: RawStoreRootPair {
                    offset: tree.root_offset(),
                    digest: tree.root_digest(),
                },
                segment_count: self.segment_count,
                live_pages: self.total_live_pages,
                charged_pages: self.total_charged_pages,
                charged_bytes,
            },
            physical,
        ))
    }
}

/// Locally complete object-header fact. Payload bytes remain unread and untrusted.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug)]
pub struct RawStoreObjectHeaderView<'page> {
    page: &'page [u8],
    segment_generation: u64,
    self_offset: u64,
    object_id: [u8; 32],
    payload_bytes: u64,
    payload_page_count: u32,
    created_anchor_generation: u64,
}

#[cfg(feature = "raw-store-format")]
impl<'page> RawStoreObjectHeaderView<'page> {
    pub fn parse(
        page: &'page [u8],
        committed_capacity_bytes: u64,
    ) -> Result<Self, RawStoreFormatError> {
        if page.len() != RAW_STORE_PAGE_BYTES {
            return Err(RawStoreFormatError::WrongPageLength);
        }
        if page[..8] != RAW_STORE_OBJECT_HEADER_MAGIC {
            return Err(RawStoreFormatError::InvalidMagic);
        }
        let version = read_u16(page, 8);
        if version != RAW_STORE_FORMAT_VERSION {
            return Err(RawStoreFormatError::UnsupportedVersion(version));
        }
        if read_u16(page, 10) as usize != RAW_STORE_OBJECT_HEADER_BYTES
            || read_u16(page, 12) != RawStorePageKind::ObjectHeader as u16
            || read_u16(page, 14) != 0
        {
            return Err(RawStoreFormatError::InvalidObjectHeader);
        }
        if page[88..96].iter().any(|byte| *byte != 0)
            || page[RAW_STORE_OBJECT_HEADER_BYTES..RAW_STORE_PAGE_DIGEST_OFFSET]
                .iter()
                .any(|byte| *byte != 0)
        {
            return Err(RawStoreFormatError::NonZeroReserved);
        }
        let segment_generation = read_u64(page, 16);
        let self_offset = read_u64(page, 24);
        let object_id = read_array(page, 32);
        let payload_bytes = read_u64(page, 64);
        let payload_page_count = read_u32(page, 72);
        let record_pages = read_u32(page, 76);
        let created_anchor_generation = read_u64(page, 80);
        if segment_generation == 0
            || !valid_data_page_offset(self_offset, committed_capacity_bytes)
            || digest_is_zero(&object_id)
            || payload_bytes > RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES
            || created_anchor_generation == 0
            || created_anchor_generation == u64::MAX
        {
            return Err(RawStoreFormatError::InvalidObjectHeader);
        }
        let expected_payload_pages = if payload_bytes == 0 {
            1
        } else {
            payload_bytes.div_ceil(RAW_STORE_PAGE_BYTES as u64) as u32
        };
        if payload_page_count != expected_payload_pages
            || !(1..=64).contains(&payload_page_count)
            || record_pages != payload_page_count + 1
        {
            return Err(RawStoreFormatError::InvalidObjectHeader);
        }
        let record_bytes = u64::from(record_pages)
            .checked_mul(RAW_STORE_PAGE_BYTES as u64)
            .ok_or(RawStoreFormatError::InvalidObjectHeader)?;
        let segment_end = (self_offset / RAW_STORE_SEGMENT_BYTES * RAW_STORE_SEGMENT_BYTES)
            .checked_add(RAW_STORE_SEGMENT_BYTES)
            .ok_or(RawStoreFormatError::InvalidObjectHeader)?;
        if self_offset
            .checked_add(record_bytes)
            .is_none_or(|end| end > segment_end || end > committed_capacity_bytes)
        {
            return Err(RawStoreFormatError::InvalidObjectHeader);
        }
        for index in 0..64usize {
            let digest = read_array(page, 96 + index * 32);
            if (index < payload_page_count as usize) == digest_is_zero(&digest) {
                return Err(RawStoreFormatError::InvalidObjectHeader);
            }
        }
        let expected_digest = raw_store_page_digest(RawStorePageKind::ObjectHeader, page)?;
        if !constant_time_eq::constant_time_eq_32(
            &expected_digest,
            &read_array(page, RAW_STORE_PAGE_DIGEST_OFFSET),
        ) {
            return Err(RawStoreFormatError::InvalidPageDigest);
        }
        Ok(Self {
            page,
            segment_generation,
            self_offset,
            object_id,
            payload_bytes,
            payload_page_count,
            created_anchor_generation,
        })
    }

    pub const fn segment_generation(self) -> u64 {
        self.segment_generation
    }

    pub const fn self_offset(self) -> u64 {
        self.self_offset
    }

    pub const fn object_id(self) -> [u8; 32] {
        self.object_id
    }

    pub const fn payload_bytes(self) -> u64 {
        self.payload_bytes
    }

    pub const fn payload_page_count(self) -> u32 {
        self.payload_page_count
    }

    pub const fn record_pages(self) -> u32 {
        self.payload_page_count + 1
    }

    pub const fn created_anchor_generation(self) -> u64 {
        self.created_anchor_generation
    }

    pub fn payload_page_offset(self, index: u32) -> Option<u64> {
        if index >= self.payload_page_count {
            return None;
        }
        self.self_offset
            .checked_add(u64::from(index + 1) * RAW_STORE_PAGE_BYTES as u64)
    }

    pub fn payload_page_digest(self, index: u32) -> Option<[u8; 32]> {
        if index >= self.payload_page_count {
            return None;
        }
        Some(read_array(self.page, 96 + index as usize * 32))
    }

    pub fn page_digest(self) -> [u8; 32] {
        read_array(self.page, RAW_STORE_PAGE_DIGEST_OFFSET)
    }
}

/// The next exact physical payload page required by an object-record verifier.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreObjectPageRequest {
    offset: u64,
    digest: [u8; 32],
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectPageRequest {
    pub const fn offset(self) -> u64 {
        self.offset
    }

    pub const fn digest(self) -> [u8; 32] {
        self.digest
    }
}

/// Complete immutable object-record data fact. It grants no read or store authority.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreObjectClosure {
    header_offset: u64,
    header_digest: [u8; 32],
    segment_generation: u64,
    object_id: [u8; 32],
    payload_bytes: u64,
    payload_page_count: u32,
    created_anchor_generation: u64,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectClosure {
    pub const fn header_offset(self) -> u64 {
        self.header_offset
    }

    pub const fn header_digest(self) -> [u8; 32] {
        self.header_digest
    }

    pub const fn segment_generation(self) -> u64 {
        self.segment_generation
    }

    pub const fn object_id(self) -> [u8; 32] {
        self.object_id
    }

    pub const fn payload_bytes(self) -> u64 {
        self.payload_bytes
    }

    pub const fn payload_page_count(self) -> u32 {
        self.payload_page_count
    }

    pub const fn record_pages(self) -> u32 {
        self.payload_page_count + 1
    }

    pub const fn created_anchor_generation(self) -> u64 {
        self.created_anchor_generation
    }
}

/// Sequential verifier for one contiguous immutable object record.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreObjectRecordVerifier<'header> {
    header: RawStoreObjectHeaderView<'header>,
    next_page: u32,
    object_hasher: blake3::Hasher,
}

#[cfg(feature = "raw-store-format")]
impl<'header> RawStoreObjectRecordVerifier<'header> {
    pub fn new(header: RawStoreObjectHeaderView<'header>) -> Self {
        let mut object_hasher = blake3::Hasher::new();
        object_hasher.update(RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        Self {
            header,
            next_page: 0,
            object_hasher,
        }
    }

    pub fn next_request(&self) -> Option<RawStoreObjectPageRequest> {
        Some(RawStoreObjectPageRequest {
            offset: self.header.payload_page_offset(self.next_page)?,
            digest: self.header.payload_page_digest(self.next_page)?,
        })
    }

    pub fn consume(&mut self, offset: u64, page: &[u8]) -> Result<(), RawStoreFormatError> {
        let Some(expected) = self.next_request() else {
            return Err(RawStoreFormatError::IncompleteObject);
        };
        if offset != expected.offset {
            return Err(RawStoreFormatError::ObjectPageOutOfOrder);
        }
        let actual_digest = raw_store_object_payload_page_digest(page)?;
        if !constant_time_eq::constant_time_eq_32(&actual_digest, &expected.digest) {
            return Err(RawStoreFormatError::InvalidObjectPayload);
        }
        let page_start = u64::from(self.next_page) * RAW_STORE_PAGE_BYTES as u64;
        let used_bytes = core::cmp::min(
            self.header.payload_bytes().saturating_sub(page_start),
            RAW_STORE_PAGE_BYTES as u64,
        ) as usize;
        if page[used_bytes..].iter().any(|byte| *byte != 0) {
            return Err(RawStoreFormatError::InvalidObjectPayload);
        }

        // All checks are complete before the hash journal advances, so a failed exact read can be
        // retried without rebuilding the already-proven prefix.
        self.object_hasher.update(&page[..used_bytes]);
        self.next_page += 1;
        Ok(())
    }

    pub fn finish(&self) -> Result<RawStoreObjectClosure, RawStoreFormatError> {
        if self.next_page != self.header.payload_page_count() {
            return Err(RawStoreFormatError::IncompleteObject);
        }
        let object_id = *self.object_hasher.finalize().as_bytes();
        if !constant_time_eq::constant_time_eq_32(&object_id, &self.header.object_id()) {
            return Err(RawStoreFormatError::InvalidObjectPayload);
        }
        Ok(RawStoreObjectClosure {
            header_offset: self.header.self_offset(),
            header_digest: self.header.page_digest(),
            segment_generation: self.header.segment_generation(),
            object_id,
            payload_bytes: self.header.payload_bytes(),
            payload_page_count: self.header.payload_page_count(),
            created_anchor_generation: self.header.created_anchor_generation(),
        })
    }
}

/// Full-object verifier for one caller-requested byte range.
///
/// Requested bytes are copied only into caller-provided provider-private scratch. The returned
/// view cannot exist after the verifier is dropped, and drop scrubs every staged byte. Buffer
/// authority and the final client-visible copy remain responsibilities of the service owner.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreObjectRangeVerifier<'header, 'output> {
    relation: RawStoreRefRelationClosure,
    domain: RawStoreDomainId,
    record: RawStoreObjectRecordVerifier<'header>,
    object_offset: u64,
    range_end: u64,
    next_payload_offset: u64,
    copied_bytes: usize,
    output: &'output mut [u8],
}

#[cfg(feature = "raw-store-format")]
impl<'header, 'output> RawStoreObjectRangeVerifier<'header, 'output> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        relation: RawStoreRefRelationClosure,
        domain: RawStoreDomainId,
        claim: RawStoreWalkedRefEntry,
        object: RawStoreWalkedObjectEntry,
        header: RawStoreObjectHeaderView<'header>,
        object_offset: u64,
        requested_bytes: u64,
        output: &'output mut [u8],
    ) -> Result<Self, RawStoreFormatError> {
        let record_bytes = u64::from(header.record_pages())
            .checked_mul(RAW_STORE_PAGE_BYTES as u64)
            .ok_or(RawStoreFormatError::InvalidObjectHeader)?;
        let record_end = header
            .self_offset()
            .checked_add(record_bytes)
            .ok_or(RawStoreFormatError::InvalidObjectHeader)?;
        if relation.object_root().is_empty()
            || relation.ref_root().is_empty()
            || object.root() != relation.object_root()
            || claim.root() != relation.ref_root()
            || claim.domain_id() != domain.claim_tree_domain_raw()
            || claim.ref_key() != object.object_id()
            || claim.object_id() != object.object_id()
            || claim.ref_sequence() != 1
            || object.header_offset() != header.self_offset()
            || object.object_id() != header.object_id()
            || object.payload_bytes() != header.payload_bytes()
            || object.record_pages() != header.record_pages()
            || !constant_time_eq::constant_time_eq_32(
                &object.header_digest(),
                &header.page_digest(),
            )
            || header.created_anchor_generation() > relation.anchor_generation()
            || record_end > relation.committed_capacity_bytes()
        {
            return Err(RawStoreFormatError::InvalidObjectHeader);
        }
        if requested_bytes == 0
            || requested_bytes > RAW_STORE_MAX_TRANSFER_BYTES
            || object_offset > header.payload_bytes()
        {
            return Err(RawStoreFormatError::InvalidObjectPayload);
        }
        let range_end = core::cmp::min(
            object_offset
                .checked_add(requested_bytes)
                .ok_or(RawStoreFormatError::InvalidObjectPayload)?,
            header.payload_bytes(),
        );
        let copied_bytes = range_end - object_offset;
        if copied_bytes > output.len() as u64 {
            return Err(RawStoreFormatError::InvalidObjectPayload);
        }
        Ok(Self {
            relation,
            domain,
            record: RawStoreObjectRecordVerifier::new(header),
            object_offset,
            range_end,
            next_payload_offset: 0,
            copied_bytes: 0,
            output,
        })
    }

    pub fn next_request(&self) -> Option<RawStoreObjectPageRequest> {
        self.record.next_request()
    }

    pub fn consume(&mut self, offset: u64, page: &[u8]) -> Result<(), RawStoreFormatError> {
        let expected = self
            .record
            .next_request()
            .ok_or(RawStoreFormatError::IncompleteObject)?;
        if offset != expected.offset() {
            return Err(RawStoreFormatError::ObjectPageOutOfOrder);
        }
        let page_start = self.next_payload_offset;
        let next_payload_offset = page_start
            .checked_add(RAW_STORE_PAGE_BYTES as u64)
            .ok_or(RawStoreFormatError::InvalidObjectPayload)?;
        let page_end = core::cmp::min(next_payload_offset, self.record.header.payload_bytes());
        let copy_start = core::cmp::max(page_start, self.object_offset);
        let copy_end = core::cmp::min(page_end, self.range_end);
        let copy_plan = if copy_start < copy_end {
            let source_start = usize::try_from(copy_start - page_start)
                .map_err(|_| RawStoreFormatError::InvalidObjectPayload)?;
            let copy_bytes = usize::try_from(copy_end - copy_start)
                .map_err(|_| RawStoreFormatError::InvalidObjectPayload)?;
            let destination_end = self
                .copied_bytes
                .checked_add(copy_bytes)
                .ok_or(RawStoreFormatError::InvalidObjectPayload)?;
            let source_end = source_start
                .checked_add(copy_bytes)
                .ok_or(RawStoreFormatError::InvalidObjectPayload)?;
            if source_end > page.len() || destination_end > self.output.len() {
                return Err(RawStoreFormatError::InvalidObjectPayload);
            }
            Some((source_start, source_end, destination_end))
        } else {
            None
        };

        // No fallible staging work remains after the whole-object verifier advances.
        self.record.consume(offset, page)?;
        if let Some((source_start, source_end, destination_end)) = copy_plan {
            self.output[self.copied_bytes..destination_end]
                .copy_from_slice(&page[source_start..source_end]);
            self.copied_bytes = destination_end;
        }
        self.next_payload_offset = next_payload_offset;
        Ok(())
    }

    pub fn finish(&self) -> Result<RawStoreVerifiedObjectRange<'_>, RawStoreFormatError> {
        let object = self.record.finish()?;
        let expected_bytes = usize::try_from(self.range_end - self.object_offset)
            .map_err(|_| RawStoreFormatError::InvalidObjectPayload)?;
        if self.copied_bytes != expected_bytes {
            return Err(RawStoreFormatError::IncompleteObject);
        }
        Ok(RawStoreVerifiedObjectRange {
            store_id: self.relation.store_id(),
            anchor_generation: self.relation.anchor_generation(),
            domain: self.domain,
            object,
            object_offset: self.object_offset,
            bytes: &self.output[..self.copied_bytes],
        })
    }
}

#[cfg(feature = "raw-store-format")]
impl Drop for RawStoreObjectRangeVerifier<'_, '_> {
    fn drop(&mut self) {
        self.output[..self.copied_bytes].fill(0);
    }
}

/// Fully verified bytes staged for one object-range reply. This view grants no Buffer authority.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreVerifiedObjectRange<'output> {
    store_id: [u8; 32],
    anchor_generation: u64,
    domain: RawStoreDomainId,
    object: RawStoreObjectClosure,
    object_offset: u64,
    bytes: &'output [u8],
}

#[cfg(feature = "raw-store-format")]
impl RawStoreVerifiedObjectRange<'_> {
    pub const fn store_id(&self) -> [u8; 32] {
        self.store_id
    }

    pub const fn anchor_generation(&self) -> u64 {
        self.anchor_generation
    }

    pub const fn domain(&self) -> RawStoreDomainId {
        self.domain
    }

    pub const fn object(&self) -> RawStoreObjectClosure {
        self.object
    }

    pub const fn object_offset(&self) -> u64 {
        self.object_offset
    }

    pub const fn total_object_bytes(&self) -> u64 {
        self.object.payload_bytes()
    }

    pub fn bytes(&self) -> &[u8] {
        self.bytes
    }
}

#[cfg(feature = "raw-store-format")]
pub fn raw_store_object_payload_page_digest(page: &[u8]) -> Result<[u8; 32], RawStoreFormatError> {
    raw_store_page_digest(RawStorePageKind::ObjectPayload, page)
}

#[cfg(feature = "raw-store-format")]
const fn valid_arena_page_offset(offset: u64, capacity: u64) -> bool {
    offset >= RAW_STORE_ARENA_OFFSET
        && offset % RAW_STORE_PAGE_BYTES as u64 == 0
        && match offset.checked_add(RAW_STORE_PAGE_BYTES as u64) {
            Some(end) => end <= capacity,
            None => false,
        }
}

#[cfg(feature = "raw-store-format")]
const fn valid_data_page_offset(offset: u64, capacity: u64) -> bool {
    valid_arena_page_offset(offset, capacity) && offset % RAW_STORE_SEGMENT_BYTES != 0
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawStoreTreePageExpectation {
    offset: u64,
    digest: [u8; 32],
    expected_level: u8,
    has_expected_level: bool,
    lower: [u8; 40],
    has_lower: bool,
    upper: [u8; 40],
    has_upper: bool,
}

/// The next exact page requested by an active authority-free tree walk.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreTreePageRequest {
    offset: u64,
    digest: [u8; 32],
}

#[cfg(feature = "raw-store-format")]
impl RawStoreTreePageRequest {
    pub const fn offset(self) -> u64 {
        self.offset
    }

    pub const fn digest(self) -> [u8; 32] {
        self.digest
    }
}

/// Complete result of one anchor-rooted tree walk. It is a data fact, not mount authority.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreTreeClosure {
    kind: RawStoreTreeKind,
    root_offset: u64,
    root_digest: [u8; 32],
    page_count: u64,
    leaf_count: u64,
    first_key: [u8; 40],
    last_key: [u8; 40],
}

#[cfg(feature = "raw-store-format")]
impl RawStoreTreeClosure {
    pub const fn kind(self) -> RawStoreTreeKind {
        self.kind
    }

    pub const fn root_offset(self) -> u64 {
        self.root_offset
    }

    pub const fn root_digest(self) -> [u8; 32] {
        self.root_digest
    }

    pub const fn page_count(self) -> u64 {
        self.page_count
    }

    pub const fn leaf_count(self) -> u64 {
        self.leaf_count
    }

    pub const fn first_key(self) -> [u8; 40] {
        self.first_key
    }

    pub const fn last_key(self) -> [u8; 40] {
        self.last_key
    }
}

/// Reusable fixed-capacity DFS journal for one raw-store v1 tree.
///
/// Callers should place this large value in final static service storage and reuse it serially for
/// the four roots. `consume` is effect-free on error, so an exact block read may be retried without
/// rebuilding the already-proven prefix.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreTreeClosureVerifier {
    pending: [Option<RawStoreTreePageExpectation>; RAW_STORE_TREE_WALK_MAX_PENDING],
    pending_count: usize,
    active: bool,
    kind: RawStoreTreeKind,
    root_offset: u64,
    root_digest: [u8; 32],
    committed_capacity_bytes: u64,
    maximum_page_count: u64,
    page_count: u64,
    leaf_count: u64,
    first_key: Option<[u8; 40]>,
    last_key: Option<[u8; 40]>,
    last_receipt_domain: Option<u64>,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreTreeClosureVerifier {
    pub const fn new() -> Self {
        Self {
            pending: [None; RAW_STORE_TREE_WALK_MAX_PENDING],
            pending_count: 0,
            active: false,
            kind: RawStoreTreeKind::Allocation,
            root_offset: 0,
            root_digest: [0; 32],
            committed_capacity_bytes: 0,
            maximum_page_count: 0,
            page_count: 0,
            leaf_count: 0,
            first_key: None,
            last_key: None,
            last_receipt_domain: None,
        }
    }

    /// Discard the current walk in its existing storage. Replacing this large verifier with
    /// `Self::new()` can materialize its pending journal on the caller's bounded stack.
    pub fn reset(&mut self) {
        self.pending.fill(None);
        self.pending_count = 0;
        self.active = false;
        self.kind = RawStoreTreeKind::Allocation;
        self.root_offset = 0;
        self.root_digest.fill(0);
        self.committed_capacity_bytes = 0;
        self.maximum_page_count = 0;
        self.page_count = 0;
        self.leaf_count = 0;
        self.first_key = None;
        self.last_key = None;
        self.last_receipt_domain = None;
    }

    pub fn begin(
        &mut self,
        kind: RawStoreTreeKind,
        root_offset: u64,
        root_digest: [u8; 32],
        committed_capacity_bytes: u64,
    ) -> Result<(), RawStoreFormatError> {
        if self.active {
            return Err(RawStoreFormatError::TreeWalkWrongState);
        }
        if committed_capacity_bytes < RAW_STORE_MINIMUM_CAPACITY_BYTES
            || committed_capacity_bytes % RAW_STORE_SEGMENT_BYTES != 0
            || !offset_digest_pair_is_valid(
                root_offset,
                root_digest,
                committed_capacity_bytes,
                false,
            )
        {
            return Err(RawStoreFormatError::InvalidRoot);
        }
        self.pending.fill(None);
        self.pending[0] = Some(RawStoreTreePageExpectation {
            offset: root_offset,
            digest: root_digest,
            expected_level: 0,
            has_expected_level: false,
            lower: [0; 40],
            has_lower: false,
            upper: [0; 40],
            has_upper: false,
        });
        self.pending_count = 1;
        self.active = true;
        self.kind = kind;
        self.root_offset = root_offset;
        self.root_digest = root_digest;
        self.committed_capacity_bytes = committed_capacity_bytes;
        self.maximum_page_count =
            (committed_capacity_bytes - RAW_STORE_ARENA_OFFSET) / RAW_STORE_PAGE_BYTES as u64;
        self.page_count = 0;
        self.leaf_count = 0;
        self.first_key = None;
        self.last_key = None;
        self.last_receipt_domain = None;
        Ok(())
    }

    pub fn next_request(&self) -> Result<Option<RawStoreTreePageRequest>, RawStoreFormatError> {
        if !self.active {
            return Err(RawStoreFormatError::TreeWalkWrongState);
        }
        Ok(self.pending[..self.pending_count]
            .last()
            .and_then(|entry| *entry)
            .map(|expected| RawStoreTreePageRequest {
                offset: expected.offset,
                digest: expected.digest,
            }))
    }

    pub fn consume<'page>(
        &mut self,
        page: &'page [u8],
    ) -> Result<RawStoreWalkedTreePage<'page>, RawStoreFormatError> {
        if !self.active || self.pending_count == 0 {
            return Err(RawStoreFormatError::TreeWalkWrongState);
        }
        let expected =
            self.pending[self.pending_count - 1].expect("active pending prefix is complete");
        let view = RawStoreTreePageView::parse(page, self.committed_capacity_bytes)?;
        if view.kind() != self.kind
            || view.self_offset() != expected.offset
            || !constant_time_eq::constant_time_eq_32(&view.page_digest(), &expected.digest)
            || expected.has_expected_level && view.level() != expected.expected_level
        {
            return Err(RawStoreFormatError::TreeWalkOutOfOrder);
        }
        let first_key: [u8; 40] = view.entry(0)[..40]
            .try_into()
            .expect("validated entry has a complete key");
        let last_key: [u8; 40] = view.entry(view.entry_count() as usize - 1)[..40]
            .try_into()
            .expect("validated entry has a complete key");
        if expected.has_lower
            && compare_tree_keys(self.kind, &first_key, &expected.lower)
                != core::cmp::Ordering::Greater
        {
            return Err(RawStoreFormatError::TreeWalkRange);
        }
        if expected.has_upper && last_key != expected.upper {
            return Err(RawStoreFormatError::TreeWalkRange);
        }
        if self.last_key.is_some_and(|previous| {
            view.level() == 0
                && compare_tree_keys(self.kind, &first_key, &previous)
                    != core::cmp::Ordering::Greater
        }) {
            return Err(RawStoreFormatError::TreeWalkRange);
        }
        if self.kind == RawStoreTreeKind::Receipt
            && view.level() == 0
            && self.last_receipt_domain == Some(read_u64(&first_key, 0))
        {
            return Err(RawStoreFormatError::TreeWalkRange);
        }
        let child_count = if view.level() == 0 {
            0
        } else {
            view.entry_count() as usize
        };
        let next_pending_count = self.pending_count - 1 + child_count;
        if next_pending_count > RAW_STORE_TREE_WALK_MAX_PENDING
            || self.page_count >= self.maximum_page_count
        {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }
        // Every check above is effect-free. The remaining mutation is an infallible replacement
        // of the exact top expectation with its canonical children.
        self.pending_count -= 1;
        self.pending[self.pending_count] = None;
        if view.level() == 0 {
            if self.first_key.is_none() {
                self.first_key = Some(first_key);
            }
            self.last_key = Some(last_key);
            if self.kind == RawStoreTreeKind::Receipt {
                self.last_receipt_domain = Some(read_u64(&last_key, 0));
            }
            self.leaf_count += 1;
        } else {
            for child_index in (0..view.entry_count() as usize).rev() {
                let entry = view.entry(child_index);
                let child_offset = read_u64(entry, 40);
                let child_digest = read_array(entry, 48);
                let upper: [u8; 40] = entry[..40]
                    .try_into()
                    .expect("validated entry has a complete key");
                let (has_lower, lower) = if child_index == 0 {
                    (expected.has_lower, expected.lower)
                } else {
                    (
                        true,
                        view.entry(child_index - 1)[..40]
                            .try_into()
                            .expect("validated entry has a complete key"),
                    )
                };
                self.pending[self.pending_count] = Some(RawStoreTreePageExpectation {
                    offset: child_offset,
                    digest: child_digest,
                    expected_level: view.level() - 1,
                    has_expected_level: true,
                    lower,
                    has_lower,
                    upper,
                    has_upper: true,
                });
                self.pending_count += 1;
            }
        }
        self.page_count += 1;
        Ok(RawStoreWalkedTreePage {
            view,
            root: RawStoreRootPair {
                offset: self.root_offset,
                digest: self.root_digest,
            },
        })
    }

    pub fn finish(&mut self) -> Result<RawStoreTreeClosure, RawStoreFormatError> {
        if !self.active {
            return Err(RawStoreFormatError::TreeWalkWrongState);
        }
        if self.pending_count != 0 || self.page_count == 0 || self.leaf_count == 0 {
            return Err(RawStoreFormatError::IncompleteTree);
        }
        let closure = RawStoreTreeClosure {
            kind: self.kind,
            root_offset: self.root_offset,
            root_digest: self.root_digest,
            page_count: self.page_count,
            leaf_count: self.leaf_count,
            first_key: self.first_key.expect("complete tree has a first leaf key"),
            last_key: self.last_key.expect("complete tree has a last leaf key"),
        };
        self.active = false;
        Ok(closure)
    }
}

#[cfg(feature = "raw-store-format")]
impl Default for RawStoreTreeClosureVerifier {
    fn default() -> Self {
        Self::new()
    }
}

/// Bounded authenticated lookup of one exact entry in an already closed Object tree.
///
/// The full-tree closure remains the source of separator/range completeness. This verifier only
/// replays the unique root-to-leaf digest path, so each Ref entry costs at most eight page reads
/// and no capacity-sized cache.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreObjectLookupVerifier {
    root: RawStoreRootPair,
    object_id: [u8; 32],
    committed_capacity_bytes: u64,
    pending: Option<RawStoreTreePageRequest>,
    expected_level: Option<u8>,
    finished: bool,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectLookupVerifier {
    pub fn new(
        tree: RawStoreTreeClosure,
        object_id: [u8; 32],
        committed_capacity_bytes: u64,
    ) -> Result<Self, RawStoreFormatError> {
        let mut key = [0u8; 40];
        key[8..].copy_from_slice(&object_id);
        let root = RawStoreRootPair {
            offset: tree.root_offset(),
            digest: tree.root_digest(),
        };
        if tree.kind() != RawStoreTreeKind::Object
            || digest_is_zero(&object_id)
            || !offset_digest_pair_is_valid(
                root.offset(),
                root.digest(),
                committed_capacity_bytes,
                false,
            )
        {
            return Err(RawStoreFormatError::InvalidRoot);
        }
        if compare_tree_keys(RawStoreTreeKind::Object, &key, &tree.first_key())
            == core::cmp::Ordering::Less
            || compare_tree_keys(RawStoreTreeKind::Object, &key, &tree.last_key())
                == core::cmp::Ordering::Greater
        {
            return Err(RawStoreFormatError::TreeLookupNotFound);
        }
        Ok(Self {
            root,
            object_id,
            committed_capacity_bytes,
            pending: Some(RawStoreTreePageRequest {
                offset: root.offset(),
                digest: root.digest(),
            }),
            expected_level: None,
            finished: false,
        })
    }

    pub fn next_request(&self) -> Result<Option<RawStoreTreePageRequest>, RawStoreFormatError> {
        if self.finished {
            return Ok(None);
        }
        self.pending
            .map(Some)
            .ok_or(RawStoreFormatError::TreeLookupWrongState)
    }

    pub fn consume(
        &mut self,
        page: &[u8],
    ) -> Result<Option<RawStoreWalkedObjectEntry>, RawStoreFormatError> {
        if self.finished {
            return Err(RawStoreFormatError::TreeLookupWrongState);
        }
        let expected = self
            .pending
            .ok_or(RawStoreFormatError::TreeLookupWrongState)?;
        let view = RawStoreTreePageView::parse(page, self.committed_capacity_bytes)?;
        if view.kind() != RawStoreTreeKind::Object
            || view.self_offset() != expected.offset()
            || !constant_time_eq::constant_time_eq_32(&view.page_digest(), &expected.digest())
            || self
                .expected_level
                .is_some_and(|expected_level| view.level() != expected_level)
        {
            return Err(RawStoreFormatError::TreeLookupOutOfOrder);
        }

        let mut key = [0u8; 40];
        key[8..].copy_from_slice(&self.object_id);
        let entry_index = (0..view.entry_count() as usize).find(|index| {
            compare_tree_keys(RawStoreTreeKind::Object, view.entry(*index), &key)
                != core::cmp::Ordering::Less
        });
        let Some(entry_index) = entry_index else {
            return Err(RawStoreFormatError::TreeLookupNotFound);
        };
        let entry = view.entry(entry_index);
        if view.level() != 0 {
            self.pending = Some(RawStoreTreePageRequest {
                offset: read_u64(entry, 40),
                digest: read_array(entry, 48),
            });
            self.expected_level = Some(view.level() - 1);
            return Ok(None);
        }
        if compare_tree_keys(RawStoreTreeKind::Object, entry, &key) != core::cmp::Ordering::Equal {
            return Err(RawStoreFormatError::TreeLookupNotFound);
        }

        self.pending = None;
        self.finished = true;
        Ok(Some(RawStoreWalkedObjectEntry {
            root: self.root,
            object_id: read_array(entry, 8),
            header_offset: read_u64(entry, 40),
            payload_bytes: read_u64(entry, 48),
            record_pages: read_u32(entry, 56),
            header_digest: read_array(entry, 64),
        }))
    }
}

/// Bounded authenticated lookup of one exact entry in an already closed Ref tree.
///
/// This is used both for ordinary Ref reads and for proving that a business Ref has the internal
/// object claim required by its base domain. It retains only one root-to-leaf request at a time.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreRefLookupVerifier {
    root: RawStoreRootPair,
    key: [u8; 40],
    committed_capacity_bytes: u64,
    pending: Option<RawStoreTreePageRequest>,
    expected_level: Option<u8>,
    finished: bool,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreRefLookupVerifier {
    pub fn new(
        tree: RawStoreTreeClosure,
        tree_domain_id: u64,
        ref_key: [u8; 32],
        committed_capacity_bytes: u64,
    ) -> Result<Self, RawStoreFormatError> {
        let mut key = [0u8; 40];
        put_u64(&mut key, 0, tree_domain_id);
        key[8..].copy_from_slice(&ref_key);
        let root = RawStoreRootPair {
            offset: tree.root_offset(),
            digest: tree.root_digest(),
        };
        if tree.kind() != RawStoreTreeKind::Ref
            || (RawStoreDomainId::new(tree_domain_id).is_none()
                && RawStoreDomainId::from_claim_tree_domain(tree_domain_id).is_none())
            || digest_is_zero(&ref_key)
            || !offset_digest_pair_is_valid(
                root.offset(),
                root.digest(),
                committed_capacity_bytes,
                false,
            )
        {
            return Err(RawStoreFormatError::InvalidRoot);
        }
        if compare_tree_keys(RawStoreTreeKind::Ref, &key, &tree.first_key())
            == core::cmp::Ordering::Less
            || compare_tree_keys(RawStoreTreeKind::Ref, &key, &tree.last_key())
                == core::cmp::Ordering::Greater
        {
            return Err(RawStoreFormatError::TreeLookupNotFound);
        }
        Ok(Self {
            root,
            key,
            committed_capacity_bytes,
            pending: Some(RawStoreTreePageRequest {
                offset: root.offset(),
                digest: root.digest(),
            }),
            expected_level: None,
            finished: false,
        })
    }

    pub fn next_request(&self) -> Result<Option<RawStoreTreePageRequest>, RawStoreFormatError> {
        if self.finished {
            return Ok(None);
        }
        self.pending
            .map(Some)
            .ok_or(RawStoreFormatError::TreeLookupWrongState)
    }

    pub fn consume(
        &mut self,
        page: &[u8],
    ) -> Result<Option<RawStoreWalkedRefEntry>, RawStoreFormatError> {
        if self.finished {
            return Err(RawStoreFormatError::TreeLookupWrongState);
        }
        let expected = self
            .pending
            .ok_or(RawStoreFormatError::TreeLookupWrongState)?;
        let view = RawStoreTreePageView::parse(page, self.committed_capacity_bytes)?;
        if view.kind() != RawStoreTreeKind::Ref
            || view.self_offset() != expected.offset()
            || !constant_time_eq::constant_time_eq_32(&view.page_digest(), &expected.digest())
            || self
                .expected_level
                .is_some_and(|expected_level| view.level() != expected_level)
        {
            return Err(RawStoreFormatError::TreeLookupOutOfOrder);
        }

        let entry_index = (0..view.entry_count() as usize).find(|index| {
            compare_tree_keys(RawStoreTreeKind::Ref, view.entry(*index), &self.key)
                != core::cmp::Ordering::Less
        });
        let Some(entry_index) = entry_index else {
            return Err(RawStoreFormatError::TreeLookupNotFound);
        };
        let entry = view.entry(entry_index);
        if view.level() != 0 {
            self.pending = Some(RawStoreTreePageRequest {
                offset: read_u64(entry, 40),
                digest: read_array(entry, 48),
            });
            self.expected_level = Some(view.level() - 1);
            return Ok(None);
        }
        if compare_tree_keys(RawStoreTreeKind::Ref, entry, &self.key) != core::cmp::Ordering::Equal
        {
            return Err(RawStoreFormatError::TreeLookupNotFound);
        }

        self.pending = None;
        self.finished = true;
        Ok(Some(RawStoreWalkedRefEntry {
            root: self.root,
            domain_id: read_u64(entry, 0),
            ref_key: read_array(entry, 8),
            object_id: read_array(entry, 40),
            ref_sequence: read_u64(entry, 72),
        }))
    }
}

/// Exact current-generation fact that permits planning one fresh mutation.
///
/// It is still authority-free and copyable; only the linearly owned admitted generation can turn
/// an exact match into a COW plan. Private fields prevent callers from minting a different fact.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreFreshMutation {
    store_id: [u8; 32],
    anchor_generation: u64,
    committed_capacity_bytes: u64,
    receipt_root: RawStoreRootPair,
    intent: RawStoreMutationIntent,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreFreshMutation {
    pub const fn store_id(self) -> [u8; 32] {
        self.store_id
    }

    pub const fn anchor_generation(self) -> u64 {
        self.anchor_generation
    }

    pub const fn committed_capacity_bytes(self) -> u64 {
        self.committed_capacity_bytes
    }

    pub const fn receipt_root(self) -> RawStoreRootPair {
        self.receipt_root
    }

    pub const fn intent(self) -> RawStoreMutationIntent {
        self.intent
    }
}

/// Canonical terminal business outcome offered to Receipt COW planning.
///
/// This enum contains semantic values rather than raw provider/result words. Pairing it with the
/// wrong mutation kind, a zero Ref sequence, or an invalid logical charge fails before any page
/// allocation can be planned.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreMutationTerminal {
    ObjectPutNew,
    ObjectPutDeduplicated,
    RefCompareExchange,
    ObjectRelease { domain_charged_bytes: u64 },
    NotFound,
    Conflict,
}

/// Authenticated Receipt root-to-leaf source retained for one fresh COW mutation.
///
/// Page bytes remain privately borrowed from caller-owned scratch. The later author must consume
/// this value together with the exact admitted generation; the observable target is diagnostic
/// data and never caller-supplied placement authority.
#[cfg(feature = "raw-store-format")]
#[derive(PartialEq, Eq)]
pub struct RawStoreReceiptCowPath<'path> {
    fresh: RawStoreFreshMutation,
    pages: &'path [[u8; RAW_STORE_PAGE_BYTES]],
    target_entry_index: u16,
    replaces_existing: bool,
}

#[cfg(feature = "raw-store-format")]
impl<'path> RawStoreReceiptCowPath<'path> {
    pub const fn fresh_mutation(&self) -> RawStoreFreshMutation {
        self.fresh
    }

    pub const fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub const fn target_entry_index(&self) -> usize {
        self.target_entry_index as usize
    }

    pub const fn replaces_existing(&self) -> bool {
        self.replaces_existing
    }

    pub fn plan_terminal(
        self,
        terminal: RawStoreMutationTerminal,
    ) -> Result<RawStoreReceiptCowShape<'path>, RawStoreFormatError> {
        RawStoreReceiptCowShape::new(self, terminal)
    }
}

#[cfg(feature = "raw-store-format")]
impl core::fmt::Debug for RawStoreReceiptCowPath<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("RawStoreReceiptCowPath")
            .field("fresh", &self.fresh)
            .field("page_count", &self.pages.len())
            .field("target_entry_index", &self.target_entry_index)
            .field("replaces_existing", &self.replaces_existing)
            .finish()
    }
}

/// Placement-free canonical shape of one terminal Receipt path-copy.
///
/// It owns the authenticated source path and records only the split decisions that follow from
/// the existing entry counts and insert/replace result. Absolute offsets, segment generations,
/// page digests, Allocation-tree changes and publication remain outside this fact.
#[cfg(feature = "raw-store-format")]
#[derive(PartialEq, Eq)]
pub struct RawStoreReceiptCowShape<'path> {
    path: RawStoreReceiptCowPath<'path>,
    terminal: RawStoreMutationTerminal,
    proposed_anchor_generation: u64,
    split_levels: u16,
    authored_page_count: u8,
    proposed_root_level: u8,
}

#[cfg(feature = "raw-store-format")]
impl<'path> RawStoreReceiptCowShape<'path> {
    fn new(
        path: RawStoreReceiptCowPath<'path>,
        terminal: RawStoreMutationTerminal,
    ) -> Result<RawStoreReceiptCowShape<'path>, RawStoreFormatError> {
        let fresh = path.fresh_mutation();
        let proposed_anchor_generation = fresh
            .anchor_generation()
            .checked_add(1)
            .filter(|generation| *generation != u64::MAX)
            .ok_or(RawStoreFormatError::InvalidGeneration)?;
        if !raw_store_fresh_operation_id_is_valid(
            fresh.intent().operation_id(),
            fresh.anchor_generation(),
        ) {
            return Err(RawStoreFormatError::InvalidGeneration);
        }
        let valid_terminal = match (fresh.intent().operation(), terminal) {
            (
                RawStoreTransactionOperation::ObjectPut,
                RawStoreMutationTerminal::ObjectPutNew
                | RawStoreMutationTerminal::ObjectPutDeduplicated,
            ) => true,
            (
                RawStoreTransactionOperation::RefCompareExchange,
                RawStoreMutationTerminal::RefCompareExchange,
            ) => true,
            (
                RawStoreTransactionOperation::ObjectRelease,
                RawStoreMutationTerminal::ObjectRelease {
                    domain_charged_bytes,
                },
            ) => {
                domain_charged_bytes <= fresh.committed_capacity_bytes()
                    && domain_charged_bytes % RAW_STORE_PAGE_BYTES as u64 == 0
            }
            (
                RawStoreTransactionOperation::RefCompareExchange
                | RawStoreTransactionOperation::ObjectRelease,
                RawStoreMutationTerminal::NotFound | RawStoreMutationTerminal::Conflict,
            ) => true,
            _ => false,
        };
        if !valid_terminal {
            return Err(RawStoreFormatError::InvalidEntryValue);
        }

        let (provider_status, result0, result1) =
            raw_store_terminal_result(terminal, proposed_anchor_generation);
        if !raw_store_receipt_result_is_canonical(
            fresh.intent().operation() as u16,
            provider_status,
            result0,
            result1,
            proposed_anchor_generation,
            fresh.committed_capacity_bytes(),
        ) {
            return Err(RawStoreFormatError::InvalidEntryValue);
        }

        let mut split_levels = 0u16;
        let mut authored_page_count = 1usize;
        let proposed_root_level = if path.pages.is_empty() {
            if !fresh.receipt_root().is_empty()
                || path.target_entry_index != 0
                || path.replaces_existing
            {
                return Err(RawStoreFormatError::TreeLookupWrongState);
            }
            0
        } else {
            if fresh.receipt_root().is_empty() || path.pages.len() > RAW_STORE_TREE_PATH_MAX_PAGES {
                return Err(RawStoreFormatError::TreeLookupWrongState);
            }
            let root =
                RawStoreTreePageView::parse(&path.pages[0], fresh.committed_capacity_bytes())?;
            if root.kind() != RawStoreTreeKind::Receipt
                || root.self_offset() != fresh.receipt_root().offset()
                || !constant_time_eq::constant_time_eq_32(
                    &root.page_digest(),
                    &fresh.receipt_root().digest(),
                )
                || usize::from(root.level()) + 1 != path.pages.len()
            {
                return Err(RawStoreFormatError::TreeLookupOutOfOrder);
            }
            let leaf = RawStoreTreePageView::parse(
                path.pages
                    .last()
                    .expect("non-empty Receipt COW path has a leaf"),
                fresh.committed_capacity_bytes(),
            )?;
            let leaf_entries = leaf.entry_count() as usize;
            if leaf.kind() != RawStoreTreeKind::Receipt
                || leaf.level() != 0
                || path.target_entry_index as usize > leaf_entries
                || path.replaces_existing && path.target_entry_index as usize == leaf_entries
            {
                return Err(RawStoreFormatError::TreeLookupOutOfOrder);
            }
            let mut split = leaf_entries
                .checked_add(usize::from(!path.replaces_existing))
                .is_none_or(|entries| entries > RAW_STORE_RECEIPT_LEAF_MAX_ENTRIES);
            if split {
                split_levels |= 1;
                authored_page_count = 2;
            }
            for (distance, page) in path.pages[..path.pages.len() - 1].iter().rev().enumerate() {
                let parent = RawStoreTreePageView::parse(page, fresh.committed_capacity_bytes())?;
                if parent.kind() != RawStoreTreeKind::Receipt || parent.level() == 0 {
                    return Err(RawStoreFormatError::TreeLookupOutOfOrder);
                }
                split = (parent.entry_count() as usize)
                    .checked_add(usize::from(split))
                    .is_none_or(|entries| entries > RAW_STORE_TREE_INTERNAL_MAX_ENTRIES);
                if split {
                    split_levels |= 1u16 << (distance + 1);
                    authored_page_count = authored_page_count
                        .checked_add(2)
                        .ok_or(RawStoreFormatError::CapacityOverflow)?;
                } else {
                    authored_page_count = authored_page_count
                        .checked_add(1)
                        .ok_or(RawStoreFormatError::CapacityOverflow)?;
                }
            }
            if split {
                if root.level() == RAW_STORE_MAX_TREE_LEVEL {
                    return Err(RawStoreFormatError::InvalidPageLevel);
                }
                authored_page_count = authored_page_count
                    .checked_add(1)
                    .ok_or(RawStoreFormatError::CapacityOverflow)?;
                root.level() + 1
            } else {
                root.level()
            }
        };
        if authored_page_count > RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }

        Ok(RawStoreReceiptCowShape {
            path,
            terminal,
            proposed_anchor_generation,
            split_levels,
            authored_page_count: authored_page_count as u8,
            proposed_root_level,
        })
    }

    pub const fn fresh_mutation(&self) -> RawStoreFreshMutation {
        self.path.fresh
    }

    pub const fn terminal(&self) -> RawStoreMutationTerminal {
        self.terminal
    }

    pub const fn proposed_anchor_generation(&self) -> u64 {
        self.proposed_anchor_generation
    }

    pub const fn authored_page_count(&self) -> usize {
        self.authored_page_count as usize
    }

    pub const fn proposed_root_level(&self) -> u8 {
        self.proposed_root_level
    }

    pub const fn level_splits(&self, distance_from_leaf: usize) -> bool {
        distance_from_leaf < u16::BITS as usize
            && self.split_levels & (1u16 << distance_from_leaf) != 0
    }

    pub const fn provider_status(&self) -> u32 {
        raw_store_terminal_result(self.terminal, self.proposed_anchor_generation).0
    }

    pub const fn result0(&self) -> u64 {
        raw_store_terminal_result(self.terminal, self.proposed_anchor_generation).1
    }

    pub const fn result1(&self) -> u64 {
        raw_store_terminal_result(self.terminal, self.proposed_anchor_generation).2
    }
}

#[cfg(feature = "raw-store-format")]
impl core::fmt::Debug for RawStoreReceiptCowShape<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("RawStoreReceiptCowShape")
            .field("path", &self.path)
            .field("terminal", &self.terminal)
            .field(
                "proposed_anchor_generation",
                &self.proposed_anchor_generation,
            )
            .field("split_levels", &self.split_levels)
            .field("authored_page_count", &self.authored_page_count)
            .field("proposed_root_level", &self.proposed_root_level)
            .finish()
    }
}

#[cfg(feature = "raw-store-format")]
const fn raw_store_terminal_result(
    terminal: RawStoreMutationTerminal,
    proposed_anchor_generation: u64,
) -> (u32, u64, u64) {
    match terminal {
        RawStoreMutationTerminal::ObjectPutNew => (0, proposed_anchor_generation, 1),
        RawStoreMutationTerminal::ObjectPutDeduplicated => (0, proposed_anchor_generation, 2),
        RawStoreMutationTerminal::RefCompareExchange => {
            (0, proposed_anchor_generation, proposed_anchor_generation)
        }
        RawStoreMutationTerminal::ObjectRelease {
            domain_charged_bytes,
        } => (0, proposed_anchor_generation, domain_charged_bytes),
        RawStoreMutationTerminal::NotFound => (3, 0, 0),
        RawStoreMutationTerminal::Conflict => (4, 0, 0),
    }
}

/// Deterministic, authority-free physical layout of one Receipt path-copy.
///
/// Pages are allocated and authored bottom-up: the replacement leaf or leaf pair first, then
/// each copied ancestor, and finally a new root only when the old root split. The layout neither
/// reserves those offsets nor consumes the admitted-generation owner. A later whole-mutation
/// plan must consume that owner, recheck this exact layout and append every other business-tree,
/// Allocation-tree and transaction write before any I/O is authorized.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreReceiptCowLayout<'path, 'plan> {
    shape: RawStoreReceiptCowShape<'path>,
    pages: &'plan [RawStoreReceiptAuthoringPage],
    next_allocation_cursor: u64,
    root: RawStoreRootPair,
    closure: RawStoreTreeClosure,
}

#[cfg(feature = "raw-store-format")]
impl<'scratch> RawStoreAdmittedGeneration<'scratch> {
    pub fn layout_receipt_cow<'path, 'plan>(
        &self,
        shape: RawStoreReceiptCowShape<'path>,
        page_scratch: &'plan mut [RawStoreReceiptAuthoringPage],
    ) -> Result<RawStoreReceiptCowLayout<'path, 'plan>, RawStoreFormatError> {
        page_scratch.fill(RawStoreReceiptAuthoringPage::EMPTY);
        match build_raw_store_receipt_cow_metadata(self, &shape, page_scratch) {
            Ok((page_count, next_allocation_cursor, root, closure)) => {
                Ok(RawStoreReceiptCowLayout {
                    shape,
                    pages: &page_scratch[..page_count],
                    next_allocation_cursor,
                    root,
                    closure,
                })
            }
            Err(error) => {
                page_scratch.fill(RawStoreReceiptAuthoringPage::EMPTY);
                Err(error)
            }
        }
    }
}

#[cfg(feature = "raw-store-format")]
impl RawStoreReceiptCowLayout<'_, '_> {
    pub const fn fresh_mutation(&self) -> RawStoreFreshMutation {
        self.shape.fresh_mutation()
    }

    pub const fn terminal(&self) -> RawStoreMutationTerminal {
        self.shape.terminal()
    }

    pub const fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub const fn receipt_root(&self) -> RawStoreRootPair {
        self.root
    }

    pub const fn next_allocation_cursor(&self) -> u64 {
        self.next_allocation_cursor
    }

    pub const fn tree_closure(&self) -> RawStoreTreeClosure {
        self.closure
    }

    pub fn render_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        let expected = *self
            .pages
            .get(ordinal)
            .ok_or(RawStoreFormatError::InvalidWriteSet)?;
        encode_raw_store_receipt_cow_page(&self.shape, self.pages, ordinal, output)?;
        let view = RawStoreTreePageView::parse(
            output,
            self.shape.fresh_mutation().committed_capacity_bytes(),
        )?;
        if view.kind() != RawStoreTreeKind::Receipt
            || view.level() != expected.level
            || view.self_offset() != expected.offset
            || view.segment_generation() != expected.segment_generation
            || !constant_time_eq::constant_time_eq_32(&view.page_digest(), &expected.digest)
            || view.entry(view.entry_count() as usize - 1)[..40] != expected.maximum_key
        {
            return Err(RawStoreFormatError::InvalidPageDigest);
        }
        Ok(RawStoreAuthoredPage {
            offset: expected.offset,
            kind: RawStorePageKind::ReceiptTree,
            digest: expected.digest,
        })
    }
}

#[cfg(feature = "raw-store-format")]
impl<'scratch> RawStoreAdmittedGeneration<'scratch> {
    pub fn layout_object_put_new_record<'pages, 'object_path, 'claim_path>(
        &self,
        receipt: &RawStoreReceiptCowLayout<'_, '_>,
        source: RawStoreAuthorizedObjectPutNew<'pages, 'object_path, 'claim_path>,
    ) -> Result<
        RawStoreObjectPutNewRecordLayout<'pages, 'object_path, 'claim_path>,
        RawStoreFormatError,
    > {
        raw_store_validate_receipt_cow_layout(self, receipt, &mut [0u8; RAW_STORE_PAGE_BYTES])?;
        raw_store_validate_object_put_new_source(self, receipt, &source)?;
        let anchor = self.anchor();
        let page_count = source.payload.record_page_count();
        let (header_offset, next_allocation_cursor) = raw_store_place_object_record(
            receipt.next_allocation_cursor(),
            page_count,
            anchor.committed_capacity_bytes,
        )?;
        let segment_generation = raw_store_validate_object_record_placement(
            &self.physical,
            receipt.pages,
            header_offset,
            page_count,
        )?;
        let created_anchor_generation = anchor
            .anchor_generation
            .checked_add(1)
            .filter(|generation| *generation != u64::MAX)
            .ok_or(RawStoreFormatError::InvalidGeneration)?;
        let mut header = [0u8; RAW_STORE_PAGE_BYTES];
        encode_raw_store_object_put_new_header(
            &source,
            header_offset,
            segment_generation,
            created_anchor_generation,
            &mut header,
        )?;
        let view = RawStoreObjectHeaderView::parse(&header, anchor.committed_capacity_bytes)?;
        Ok(RawStoreObjectPutNewRecordLayout {
            source,
            header_offset,
            segment_generation,
            created_anchor_generation,
            header_digest: view.page_digest(),
            next_allocation_cursor,
        })
    }
}

#[cfg(feature = "raw-store-format")]
fn raw_store_validate_object_put_new_source(
    admitted: &RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    source: &RawStoreAuthorizedObjectPutNew<'_, '_, '_>,
) -> Result<(), RawStoreFormatError> {
    let relation = source.relation();
    let anchor = admitted.anchor();
    let object = admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Object)];
    let reference = admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Ref)];
    if receipt.terminal() != RawStoreMutationTerminal::ObjectPutNew
        || receipt.fresh_mutation().intent() != source.intent().mutation_intent()
        || relation != admitted.ref_relation_closure()
        || relation.store_id() != anchor.store_id
        || relation.anchor_generation() != anchor.anchor_generation
        || relation.committed_capacity_bytes() != anchor.committed_capacity_bytes
        || relation.object_root() != raw_store_anchor_root(anchor, RawStoreTreeKind::Object)
        || relation.ref_root() != raw_store_anchor_root(anchor, RawStoreTreeKind::Ref)
        || object.kind != RawStoreTreeKind::Object
        || object.root != relation.object_root()
        || !object.closed
        || reference.kind != RawStoreTreeKind::Ref
        || reference.root != relation.ref_root()
        || !reference.closed
        || source.record_charge()
            != raw_store_logical_object_charge(source.intent().total_bytes())
                .ok_or(RawStoreFormatError::InvalidChargedBytes)?
        || source.new_global_charged_bytes()
            != relation
                .logical_charged_bytes()
                .checked_add(source.record_charge())
                .ok_or(RawStoreFormatError::InvalidChargedBytes)?
    {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_place_object_record(
    cursor: u64,
    page_count: usize,
    committed_capacity_bytes: u64,
) -> Result<(u64, u64), RawStoreFormatError> {
    if !(2..=65).contains(&page_count) {
        return Err(RawStoreFormatError::InvalidObjectPayload);
    }
    // The canonical end cursor records an exhausted allocator. Treat only that
    // valid sentinel as capacity exhaustion; malformed offsets remain corruption.
    if cursor == committed_capacity_bytes {
        return Err(RawStoreFormatError::InvalidAllocationCursor);
    }
    if !valid_data_page_offset(cursor, committed_capacity_bytes) {
        return Err(RawStoreFormatError::InvalidObjectPayload);
    }
    let cursor_page = raw_store_segment_data_page_index(cursor)?;
    let header_offset = if cursor_page
        .checked_add(page_count - 1)
        .is_some_and(|last| last <= RAW_STORE_SEGMENT_DATA_PAGE_COUNT)
    {
        cursor
    } else {
        let next_segment = raw_store_segment_index(cursor)?
            .checked_add(1)
            .ok_or(RawStoreFormatError::CapacityOverflow)?;
        raw_store_segment_offset(next_segment)?
            .checked_add(RAW_STORE_PAGE_BYTES as u64)
            .filter(|offset| valid_data_page_offset(*offset, committed_capacity_bytes))
            .ok_or(RawStoreFormatError::InvalidAllocationCursor)?
    };
    let mut next = header_offset;
    for _ in 0..page_count {
        let (_, after) = raw_store_allocate_data_page(next, committed_capacity_bytes)?;
        next = after;
    }
    Ok((header_offset, next))
}

#[cfg(feature = "raw-store-format")]
fn raw_store_validate_object_record_placement(
    physical: &RawStorePhysicalPageLedger<'_>,
    receipt_pages: &[RawStoreReceiptAuthoringPage],
    header_offset: u64,
    page_count: usize,
) -> Result<u64, RawStoreFormatError> {
    let segment_index = raw_store_segment_index(header_offset)?;
    let header_page_index = raw_store_segment_data_page_index(header_offset)?;
    if !(2..=65).contains(&page_count)
        || header_page_index
            .checked_add(page_count - 1)
            .is_none_or(|last| last > RAW_STORE_SEGMENT_DATA_PAGE_COUNT)
    {
        return Err(RawStoreFormatError::InvalidObjectHeader);
    }
    let segment = physical
        .segments
        .get(segment_index)
        .ok_or(RawStoreFormatError::InvalidAllocationCursor)?;
    let state = RawStoreSegmentState::from_raw(segment.state)?;
    let receipt_precedes_in_segment = receipt_pages
        .last()
        .is_some_and(|page| raw_store_segment_index(page.offset).ok() == Some(segment_index));
    if !segment.inventory_present
        || !matches!(
            state,
            RawStoreSegmentState::Active | RawStoreSegmentState::Free
        )
        || state == RawStoreSegmentState::Free
            && !receipt_precedes_in_segment
            && header_page_index != 1
        || segment.claims[header_page_index - 1..header_page_index - 1 + page_count]
            .iter()
            .any(|claim| claim & RAW_STORE_PAGE_CLAIM_ROLE_MASK != 0)
    {
        return Err(RawStoreFormatError::AllocationWrongState);
    }
    if state == RawStoreSegmentState::Free {
        segment
            .segment_generation
            .checked_add(1)
            .filter(|generation| *generation != u64::MAX)
            .ok_or(RawStoreFormatError::InvalidGeneration)
    } else if segment.segment_generation == 0 || segment.segment_generation == u64::MAX {
        Err(RawStoreFormatError::InvalidGeneration)
    } else {
        Ok(segment.segment_generation)
    }
}

#[cfg(feature = "raw-store-format")]
fn encode_raw_store_object_put_new_header(
    source: &RawStoreAuthorizedObjectPutNew<'_, '_, '_>,
    header_offset: u64,
    segment_generation: u64,
    created_anchor_generation: u64,
    output: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    if segment_generation == 0
        || created_anchor_generation == 0
        || created_anchor_generation == u64::MAX
    {
        return Err(RawStoreFormatError::InvalidGeneration);
    }
    output.fill(0);
    output[..8].copy_from_slice(&RAW_STORE_OBJECT_HEADER_MAGIC);
    put_u16(output, 8, RAW_STORE_FORMAT_VERSION);
    put_u16(output, 10, RAW_STORE_OBJECT_HEADER_BYTES as u16);
    put_u16(output, 12, RawStorePageKind::ObjectHeader as u16);
    put_u64(output, 16, segment_generation);
    put_u64(output, 24, header_offset);
    output[32..64].copy_from_slice(&source.payload.object_id());
    put_u64(output, 64, source.payload.payload_bytes());
    put_u32(
        output,
        72,
        u32::try_from(source.payload.payload_page_count())
            .map_err(|_| RawStoreFormatError::InvalidObjectPayload)?,
    );
    put_u32(
        output,
        76,
        u32::try_from(source.payload.record_page_count())
            .map_err(|_| RawStoreFormatError::InvalidObjectPayload)?,
    );
    put_u64(output, 80, created_anchor_generation);
    for index in 0..source.payload.payload_page_count() {
        let digest = source
            .payload
            .payload_page_digest(index)
            .ok_or(RawStoreFormatError::InvalidObjectPayload)?;
        let start = 96 + index * 32;
        output[start..start + 32].copy_from_slice(&digest);
    }
    let digest = raw_store_page_digest(RawStorePageKind::ObjectHeader, output)?;
    output[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
    Ok(())
}

#[cfg(feature = "raw-store-format")]
impl<'scratch> RawStoreAdmittedGeneration<'scratch> {
    pub fn layout_object_put_new_object_cow<'pages, 'object_path, 'claim_path, 'object_pages>(
        &self,
        receipt: &RawStoreReceiptCowLayout<'_, '_>,
        shape: RawStoreObjectPutNewObjectCowShape<'pages, 'object_path, 'claim_path>,
        page_scratch: &'object_pages mut [RawStoreObjectAuthoringPage],
    ) -> Result<
        RawStoreObjectPutNewObjectCowLayout<'pages, 'object_path, 'claim_path, 'object_pages>,
        RawStoreFormatError,
    > {
        page_scratch.fill(RawStoreObjectAuthoringPage::EMPTY);
        match build_raw_store_object_put_new_cow_metadata(self, receipt, &shape, page_scratch) {
            Ok((page_count, next_allocation_cursor, root, closure)) => {
                Ok(RawStoreObjectPutNewObjectCowLayout {
                    shape,
                    pages: &page_scratch[..page_count],
                    next_allocation_cursor,
                    root,
                    closure,
                })
            }
            Err(error) => {
                page_scratch.fill(RawStoreObjectAuthoringPage::EMPTY);
                Err(error)
            }
        }
    }
}

#[cfg(feature = "raw-store-format")]
fn raw_store_validate_object_put_new_record_layout(
    admitted: &RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    record: &RawStoreObjectPutNewRecordLayout<'_, '_, '_>,
    rendered: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    raw_store_validate_receipt_cow_layout(admitted, receipt, rendered)?;
    raw_store_validate_object_put_new_source(admitted, receipt, &record.source)?;
    let anchor = admitted.anchor();
    let page_count = record.source.payload.record_page_count();
    let (header_offset, next_allocation_cursor) = raw_store_place_object_record(
        receipt.next_allocation_cursor(),
        page_count,
        anchor.committed_capacity_bytes,
    )?;
    let segment_generation = raw_store_validate_object_record_placement(
        &admitted.physical,
        receipt.pages,
        header_offset,
        page_count,
    )?;
    let created_anchor_generation = anchor
        .anchor_generation
        .checked_add(1)
        .filter(|generation| *generation != u64::MAX)
        .ok_or(RawStoreFormatError::InvalidGeneration)?;
    if record.header_offset != header_offset
        || record.next_allocation_cursor != next_allocation_cursor
        || record.segment_generation != segment_generation
        || record.created_anchor_generation != created_anchor_generation
    {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }
    for ordinal in 0..page_count {
        let authored = record.render_page(ordinal, rendered)?;
        let expected_offset = header_offset
            .checked_add(
                u64::try_from(ordinal)
                    .map_err(|_| RawStoreFormatError::CapacityOverflow)?
                    .checked_mul(RAW_STORE_PAGE_BYTES as u64)
                    .ok_or(RawStoreFormatError::CapacityOverflow)?,
            )
            .ok_or(RawStoreFormatError::CapacityOverflow)?;
        if authored.offset() != expected_offset
            || ordinal == 0 && authored.digest() != record.header_digest
        {
            return Err(RawStoreFormatError::InvalidPageDigest);
        }
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_validate_object_put_new_object_cow_layout(
    admitted: &RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    object: &RawStoreObjectPutNewObjectCowLayout<'_, '_, '_, '_>,
) -> Result<(), RawStoreFormatError> {
    let mut rendered = [0u8; RAW_STORE_PAGE_BYTES];
    raw_store_validate_object_put_new_record_layout(
        admitted,
        receipt,
        &object.shape.record,
        &mut rendered,
    )?;
    let anchor = admitted.anchor();
    let relation = object.shape.record.source.relation();
    let current_object =
        admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Object)];
    if relation != admitted.ref_relation_closure()
        || current_object.kind != RawStoreTreeKind::Object
        || current_object.root != relation.object_root()
        || !current_object.closed
        || object.pages.is_empty()
        || object.pages.len() != object.shape.authored_page_count()
    {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }

    let mut cursor = object.shape.record.next_allocation_cursor;
    for (ordinal, page) in object.pages.iter().copied().enumerate() {
        let (expected_offset, next) =
            raw_store_allocate_data_page(cursor, anchor.committed_capacity_bytes)?;
        let expected_segment_generation = raw_store_validate_object_tree_page_placement(
            &admitted.physical,
            &object.shape.record,
            &object.pages[..ordinal],
            expected_offset,
        )?;
        if page.offset != expected_offset || page.segment_generation != expected_segment_generation
        {
            return Err(RawStoreFormatError::InvalidAnchorBinding);
        }
        object.render_object_page(ordinal, &mut rendered)?;
        cursor = next;
    }
    let root = object
        .pages
        .last()
        .ok_or(RawStoreFormatError::InvalidRoot)?;
    if cursor != object.next_allocation_cursor
        || root.offset != object.root.offset()
        || !constant_time_eq::constant_time_eq_32(&root.digest, &object.root.digest())
        || object.closure.kind() != RawStoreTreeKind::Object
        || object.closure.root_offset() != object.root.offset()
        || !constant_time_eq::constant_time_eq_32(
            &object.closure.root_digest(),
            &object.root.digest(),
        )
        || object.closure.page_count() == 0
        || object.closure.leaf_count() == 0
    {
        return Err(RawStoreFormatError::InvalidRoot);
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn build_raw_store_object_put_new_cow_metadata(
    admitted: &RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    shape: &RawStoreObjectPutNewObjectCowShape<'_, '_, '_>,
    page_scratch: &mut [RawStoreObjectAuthoringPage],
) -> Result<(usize, u64, RawStoreRootPair, RawStoreTreeClosure), RawStoreFormatError> {
    let record = &shape.record;
    let mut authored = [0u8; RAW_STORE_PAGE_BYTES];
    raw_store_validate_object_put_new_record_layout(admitted, receipt, record, &mut authored)?;
    let anchor = admitted.anchor();
    let relation = record.source.relation();
    let current_object =
        admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Object)];
    if relation != admitted.ref_relation_closure()
        || current_object.kind != RawStoreTreeKind::Object
        || current_object.root != relation.object_root()
        || !current_object.closed
        || shape.authored_page_count() == 0
        || page_scratch.len() < shape.authored_page_count()
    {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }
    let pages = &mut page_scratch[..shape.authored_page_count()];
    let mut cursor = record.next_allocation_cursor;
    for ordinal in 0..pages.len() {
        let (offset, next) = raw_store_allocate_data_page(cursor, anchor.committed_capacity_bytes)?;
        let segment_generation = raw_store_validate_object_tree_page_placement(
            &admitted.physical,
            record,
            &pages[..ordinal],
            offset,
        )?;
        pages[ordinal].offset = offset;
        pages[ordinal].segment_generation = segment_generation;
        cursor = next;
    }

    let path = record.source.object_path.pages;
    let path_page_count = path.len();
    let target = raw_store_object_tree_key(record.source.intent().expected_object_id());
    let mut next_page = 0usize;
    let (mut child_start, mut child_count) = if path_page_count == 0 {
        let output =
            raw_store_define_object_level(pages, &mut next_page, 0, u8::MAX, 0, 0, 0, 1, false)?;
        raw_store_finalize_object_level(shape, pages, output.0, output.1, &mut authored)?;
        output
    } else {
        let leaf_path_index = path_page_count - 1;
        let leaf = RawStoreTreePageView::parse(
            path[leaf_path_index].as_slice(),
            anchor.committed_capacity_bytes,
        )?;
        let leaf_total = (leaf.entry_count() as usize)
            .checked_add(1)
            .ok_or(RawStoreFormatError::CapacityOverflow)?;
        let output = raw_store_define_object_level(
            pages,
            &mut next_page,
            0,
            u8::try_from(leaf_path_index).map_err(|_| RawStoreFormatError::TreeWalkCapacity)?,
            record.source.object_path.target_entry_index,
            0,
            0,
            leaf_total,
            shape.level_splits(0),
        )?;
        raw_store_finalize_object_level(shape, pages, output.0, output.1, &mut authored)?;
        output
    };

    for distance_from_leaf in 1..path_page_count {
        let source_path_index = path_page_count - 1 - distance_from_leaf;
        let parent = RawStoreTreePageView::parse(
            path[source_path_index].as_slice(),
            anchor.committed_capacity_bytes,
        )?;
        let replacement_index = raw_store_object_child_index(parent, &target)?;
        let total = (parent.entry_count() as usize)
            .checked_sub(1)
            .and_then(|count| count.checked_add(child_count))
            .ok_or(RawStoreFormatError::CapacityOverflow)?;
        let output = raw_store_define_object_level(
            pages,
            &mut next_page,
            parent.level(),
            u8::try_from(source_path_index).map_err(|_| RawStoreFormatError::TreeWalkCapacity)?,
            replacement_index as u16,
            child_start,
            child_count,
            total,
            shape.level_splits(distance_from_leaf),
        )?;
        raw_store_finalize_object_level(shape, pages, output.0, output.1, &mut authored)?;
        child_start = output.0;
        child_count = output.1;
    }

    if path_page_count != 0 && shape.level_splits(path_page_count - 1) {
        if child_count != 2 {
            return Err(RawStoreFormatError::InvalidPageEntryCount);
        }
        let output = raw_store_define_object_level(
            pages,
            &mut next_page,
            shape.proposed_root_level(),
            u8::MAX,
            0,
            child_start,
            child_count,
            child_count,
            false,
        )?;
        raw_store_finalize_object_level(shape, pages, output.0, output.1, &mut authored)?;
        child_start = output.0;
        child_count = output.1;
    }
    if next_page != pages.len() || child_count != 1 || child_start + 1 != pages.len() {
        return Err(RawStoreFormatError::InvalidRoot);
    }
    let root_page = pages[child_start];
    if root_page.level != shape.proposed_root_level() || digest_is_zero(&root_page.digest) {
        return Err(RawStoreFormatError::InvalidRoot);
    }
    let root = RawStoreRootPair {
        offset: root_page.offset,
        digest: root_page.digest,
    };
    let (page_count, leaf_count, first_key) = if path_page_count == 0 {
        if current_object.closure.is_some() || relation.object_root() != RawStoreRootPair::EMPTY {
            return Err(RawStoreFormatError::IncompleteTree);
        }
        (pages.len() as u64, 1, target)
    } else {
        let base = current_object
            .closure
            .ok_or(RawStoreFormatError::IncompleteTree)?;
        let leaf = RawStoreTreePageView::parse(
            path.last().ok_or(RawStoreFormatError::IncompleteTree)?,
            anchor.committed_capacity_bytes,
        )?;
        let page_count = base
            .page_count()
            .checked_sub(path_page_count as u64)
            .and_then(|count| count.checked_add(pages.len() as u64))
            .filter(|count| *count != 0)
            .ok_or(RawStoreFormatError::IncompleteTree)?;
        let leaf_count = base
            .leaf_count()
            .checked_sub(1)
            .and_then(|count| count.checked_add(if shape.level_splits(0) { 2 } else { 1 }))
            .filter(|count| *count != 0)
            .ok_or(RawStoreFormatError::IncompleteTree)?;
        let source_first: [u8; 40] = leaf.entry(0)[..40]
            .try_into()
            .map_err(|_| RawStoreFormatError::InvalidEntryKey)?;
        let first_key = if record.source.object_path.target_entry_index == 0
            && source_first == base.first_key()
        {
            target
        } else {
            base.first_key()
        };
        (page_count, leaf_count, first_key)
    };
    let closure = RawStoreTreeClosure {
        kind: RawStoreTreeKind::Object,
        root_offset: root.offset(),
        root_digest: root.digest(),
        page_count,
        leaf_count,
        first_key,
        last_key: root_page.maximum_key,
    };
    Ok((pages.len(), cursor, root, closure))
}

#[cfg(feature = "raw-store-format")]
fn raw_store_validate_object_tree_page_placement(
    physical: &RawStorePhysicalPageLedger<'_>,
    record: &RawStoreObjectPutNewRecordLayout<'_, '_, '_>,
    previous: &[RawStoreObjectAuthoringPage],
    offset: u64,
) -> Result<u64, RawStoreFormatError> {
    let segment_index = raw_store_segment_index(offset)?;
    let page_index = raw_store_segment_data_page_index(offset)?;
    let segment = physical
        .segments
        .get(segment_index)
        .ok_or(RawStoreFormatError::InvalidAllocationCursor)?;
    let state = RawStoreSegmentState::from_raw(segment.state)?;
    let record_last_offset = record
        .header_offset
        .checked_add(
            u64::try_from(record.page_count() - 1)
                .map_err(|_| RawStoreFormatError::CapacityOverflow)?
                .checked_mul(RAW_STORE_PAGE_BYTES as u64)
                .ok_or(RawStoreFormatError::CapacityOverflow)?,
        )
        .ok_or(RawStoreFormatError::CapacityOverflow)?;
    let preceding_offset = previous
        .last()
        .map(|page| page.offset)
        .or(Some(record_last_offset));
    let first_in_segment = preceding_offset.is_none_or(|previous_offset| {
        raw_store_segment_index(previous_offset).ok() != Some(segment_index)
    });
    if !segment.inventory_present
        || !matches!(
            state,
            RawStoreSegmentState::Active | RawStoreSegmentState::Free
        )
        || state == RawStoreSegmentState::Free && first_in_segment && page_index != 1
        || segment.claims[page_index - 1] & RAW_STORE_PAGE_CLAIM_ROLE_MASK != 0
    {
        return Err(RawStoreFormatError::AllocationWrongState);
    }
    if state == RawStoreSegmentState::Free {
        segment
            .segment_generation
            .checked_add(1)
            .filter(|generation| *generation != u64::MAX)
            .ok_or(RawStoreFormatError::InvalidGeneration)
    } else if segment.segment_generation == 0 || segment.segment_generation == u64::MAX {
        Err(RawStoreFormatError::InvalidGeneration)
    } else {
        Ok(segment.segment_generation)
    }
}

#[cfg(feature = "raw-store-format")]
#[allow(clippy::too_many_arguments)]
fn raw_store_define_object_level(
    pages: &mut [RawStoreObjectAuthoringPage],
    next_page: &mut usize,
    level: u8,
    source_path_index: u8,
    replacement_index: u16,
    child_start: usize,
    child_count: usize,
    total_entries: usize,
    split: bool,
) -> Result<(usize, usize), RawStoreFormatError> {
    if total_entries == 0
        || child_start > u8::MAX as usize
        || child_count > u8::MAX as usize
        || total_entries > u16::MAX as usize
    {
        return Err(RawStoreFormatError::InvalidPageEntryCount);
    }
    let maximum_entries = if level == 0 {
        RAW_STORE_OBJECT_LEAF_MAX_ENTRIES
    } else {
        RAW_STORE_TREE_INTERNAL_MAX_ENTRIES
    };
    let output_count = if split { 2 } else { 1 };
    if (total_entries > maximum_entries) != split || split && total_entries > maximum_entries * 2 {
        return Err(RawStoreFormatError::InvalidPageEntryCount);
    }
    let start = *next_page;
    let end = start
        .checked_add(output_count)
        .filter(|end| *end <= pages.len())
        .ok_or(RawStoreFormatError::AllocationScratchMismatch)?;
    let left_count = if split {
        total_entries.div_ceil(2)
    } else {
        total_entries
    };
    for (side, page) in pages[start..end].iter_mut().enumerate() {
        let entry_start = if side == 0 { 0 } else { left_count };
        let entry_count = if side == 0 {
            left_count
        } else {
            total_entries - left_count
        };
        if entry_count == 0 {
            return Err(RawStoreFormatError::InvalidPageEntryCount);
        }
        page.entry_start = entry_start as u16;
        page.entry_count = entry_count as u16;
        page.replacement_index = replacement_index;
        page.source_path_index = source_path_index;
        page.child_start = child_start as u8;
        page.child_count = child_count as u8;
        page.level = level;
    }
    *next_page = end;
    Ok((start, output_count))
}

#[cfg(feature = "raw-store-format")]
fn raw_store_finalize_object_level(
    shape: &RawStoreObjectPutNewObjectCowShape<'_, '_, '_>,
    pages: &mut [RawStoreObjectAuthoringPage],
    start: usize,
    count: usize,
    output: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    for page_index in start..start + count {
        encode_raw_store_object_put_new_cow_page(shape, pages, page_index, output)?;
        let view = RawStoreTreePageView::parse(
            output,
            shape.record.source.relation().committed_capacity_bytes(),
        )?;
        pages[page_index].digest = view.page_digest();
        pages[page_index].minimum_key = view.entry(0)[..40]
            .try_into()
            .map_err(|_| RawStoreFormatError::InvalidEntryKey)?;
        pages[page_index].maximum_key = view.entry(view.entry_count() as usize - 1)[..40]
            .try_into()
            .map_err(|_| RawStoreFormatError::InvalidEntryKey)?;
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn encode_raw_store_object_put_new_cow_page(
    shape: &RawStoreObjectPutNewObjectCowShape<'_, '_, '_>,
    pages: &[RawStoreObjectAuthoringPage],
    page_index: usize,
    output: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    let page = *pages
        .get(page_index)
        .ok_or(RawStoreFormatError::AllocationScratchMismatch)?;
    if page.entry_count == 0 || page.segment_generation == 0 {
        return Err(RawStoreFormatError::InvalidPageEntryCount);
    }
    let entry_bytes = if page.level == 0 { 96 } else { 80 };
    let payload_bytes = usize::from(page.entry_count)
        .checked_mul(entry_bytes)
        .filter(|bytes| RAW_STORE_TREE_HEADER_BYTES + *bytes <= RAW_STORE_PAGE_DIGEST_OFFSET)
        .ok_or(RawStoreFormatError::InvalidPagePayload)?;
    output.fill(0);
    output[..8].copy_from_slice(&RAW_STORE_TREE_PAGE_MAGIC);
    put_u16(output, 8, RAW_STORE_FORMAT_VERSION);
    put_u16(output, 10, RawStoreTreeKind::Object as u16);
    output[12] = page.level;
    put_u16(output, 14, page.entry_count);
    put_u16(output, 16, RAW_STORE_TREE_HEADER_BYTES as u16);
    put_u64(output, 24, page.segment_generation);
    put_u64(output, 32, page.offset);
    put_u32(output, 80, payload_bytes as u32);
    for local_index in 0..usize::from(page.entry_count) {
        let conceptual_index = usize::from(page.entry_start)
            .checked_add(local_index)
            .ok_or(RawStoreFormatError::InvalidPagePayload)?;
        let output_start = RAW_STORE_TREE_HEADER_BYTES + local_index * entry_bytes;
        raw_store_encode_object_conceptual_entry(
            shape,
            pages,
            page,
            conceptual_index,
            &mut output[output_start..output_start + entry_bytes],
        )?;
    }
    let digest = raw_store_tree_page_digest(RawStoreTreeKind::Object, output)?;
    output[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_encode_object_conceptual_entry(
    shape: &RawStoreObjectPutNewObjectCowShape<'_, '_, '_>,
    pages: &[RawStoreObjectAuthoringPage],
    page: RawStoreObjectAuthoringPage,
    conceptual_index: usize,
    output: &mut [u8],
) -> Result<(), RawStoreFormatError> {
    if page.source_path_index == u8::MAX {
        if page.level == 0 {
            if page.child_count != 0 || conceptual_index != 0 || output.len() != 96 {
                return Err(RawStoreFormatError::InvalidPagePayload);
            }
            return raw_store_encode_proposed_object(shape, output);
        }
        let child = raw_store_object_authored_child(
            pages,
            usize::from(page.child_start)
                .checked_add(conceptual_index)
                .ok_or(RawStoreFormatError::InvalidPagePayload)?,
            page.level - 1,
        )?;
        return raw_store_encode_object_child(child, output);
    }

    let source_path = shape.record.source.object_path.pages;
    let source = RawStoreTreePageView::parse(
        source_path
            .get(page.source_path_index as usize)
            .ok_or(RawStoreFormatError::TreeLookupOutOfOrder)?,
        shape.record.source.relation().committed_capacity_bytes(),
    )?;
    let replacement_index = usize::from(page.replacement_index);
    if source.kind() != RawStoreTreeKind::Object || source.level() != page.level {
        return Err(RawStoreFormatError::TreeLookupOutOfOrder);
    }
    if page.level == 0 {
        if output.len() != 96 || replacement_index > source.entry_count() as usize {
            return Err(RawStoreFormatError::InvalidPagePayload);
        }
        let source_index = if conceptual_index == replacement_index {
            return raw_store_encode_proposed_object(shape, output);
        } else if conceptual_index < replacement_index {
            conceptual_index
        } else {
            conceptual_index
                .checked_sub(1)
                .ok_or(RawStoreFormatError::InvalidPagePayload)?
        };
        if source_index >= source.entry_count() as usize {
            return Err(RawStoreFormatError::InvalidPagePayload);
        }
        output.copy_from_slice(source.entry(source_index));
        return Ok(());
    }

    let child = raw_store_object_conceptual_child(
        source,
        pages,
        replacement_index,
        usize::from(page.child_start),
        usize::from(page.child_count),
        conceptual_index,
    )?;
    raw_store_encode_object_child(child, output)
}

#[cfg(feature = "raw-store-format")]
fn raw_store_encode_proposed_object(
    shape: &RawStoreObjectPutNewObjectCowShape<'_, '_, '_>,
    output: &mut [u8],
) -> Result<(), RawStoreFormatError> {
    let record = shape.record.record_closure();
    if output.len() != 96 || digest_is_zero(&record.object_id()) {
        return Err(RawStoreFormatError::InvalidEntryValue);
    }
    output.fill(0);
    output[8..40].copy_from_slice(&record.object_id());
    put_u64(output, 40, record.header_offset());
    put_u64(output, 48, record.payload_bytes());
    put_u32(output, 56, record.record_pages());
    output[64..96].copy_from_slice(&record.header_digest());
    Ok(())
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy)]
struct RawStoreObjectConceptualChild {
    root: RawStoreRootPair,
    maximum_key: [u8; 40],
}

#[cfg(feature = "raw-store-format")]
fn raw_store_object_authored_child(
    pages: &[RawStoreObjectAuthoringPage],
    child_index: usize,
    expected_level: u8,
) -> Result<RawStoreObjectConceptualChild, RawStoreFormatError> {
    let child = *pages
        .get(child_index)
        .ok_or(RawStoreFormatError::InvalidPagePayload)?;
    if child.level != expected_level || digest_is_zero(&child.digest) {
        return Err(RawStoreFormatError::InvalidPageDigest);
    }
    Ok(RawStoreObjectConceptualChild {
        root: RawStoreRootPair {
            offset: child.offset,
            digest: child.digest,
        },
        maximum_key: child.maximum_key,
    })
}

#[cfg(feature = "raw-store-format")]
fn raw_store_object_conceptual_child(
    source: RawStoreTreePageView<'_>,
    pages: &[RawStoreObjectAuthoringPage],
    replacement_index: usize,
    child_start: usize,
    child_count: usize,
    conceptual_index: usize,
) -> Result<RawStoreObjectConceptualChild, RawStoreFormatError> {
    if source.kind() != RawStoreTreeKind::Object
        || source.level() == 0
        || replacement_index >= source.entry_count() as usize
    {
        return Err(RawStoreFormatError::TreeLookupOutOfOrder);
    }
    if conceptual_index >= replacement_index && conceptual_index < replacement_index + child_count {
        return raw_store_object_authored_child(
            pages,
            child_start + conceptual_index - replacement_index,
            source.level() - 1,
        );
    }
    let source_index = if conceptual_index < replacement_index {
        conceptual_index
    } else {
        conceptual_index
            .checked_sub(child_count)
            .and_then(|index| index.checked_add(1))
            .ok_or(RawStoreFormatError::InvalidPagePayload)?
    };
    if source_index >= source.entry_count() as usize {
        return Err(RawStoreFormatError::InvalidPagePayload);
    }
    let entry = source.entry(source_index);
    Ok(RawStoreObjectConceptualChild {
        root: RawStoreRootPair {
            offset: read_u64(entry, 40),
            digest: read_array(entry, 48),
        },
        maximum_key: entry[..40]
            .try_into()
            .map_err(|_| RawStoreFormatError::InvalidEntryKey)?,
    })
}

#[cfg(feature = "raw-store-format")]
fn raw_store_encode_object_child(
    child: RawStoreObjectConceptualChild,
    output: &mut [u8],
) -> Result<(), RawStoreFormatError> {
    if output.len() != 80 || child.root.is_empty() {
        return Err(RawStoreFormatError::InvalidPageDigest);
    }
    output[..40].copy_from_slice(&child.maximum_key);
    put_u64(output, 40, child.root.offset());
    output[48..].copy_from_slice(&child.root.digest());
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_object_tree_key(object_id: [u8; 32]) -> [u8; 40] {
    let mut key = [0u8; 40];
    key[8..].copy_from_slice(&object_id);
    key
}

#[cfg(feature = "raw-store-format")]
fn raw_store_object_child_index(
    parent: RawStoreTreePageView<'_>,
    target: &[u8; 40],
) -> Result<usize, RawStoreFormatError> {
    if parent.kind() != RawStoreTreeKind::Object || parent.level() == 0 || parent.entry_count() == 0
    {
        return Err(RawStoreFormatError::TreeLookupOutOfOrder);
    }
    Ok((0..parent.entry_count() as usize)
        .find(|index| {
            compare_tree_keys(RawStoreTreeKind::Object, parent.entry(*index), target)
                != core::cmp::Ordering::Less
        })
        .unwrap_or(parent.entry_count() as usize - 1))
}

/// Recoverable failure while turning an authority-free Receipt layout into one linearly owned
/// durable Receipt-only generation plan.
///
/// Planning can fail for ordinary capacity or caller-scratch reasons before any I/O. The exact
/// admitted-generation owner is therefore returned instead of being silently destroyed; callers
/// may resize scratch or report resource exhaustion without remounting the store.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreReceiptOnlyPlanningFailure<'scratch> {
    admitted: RawStoreAdmittedGeneration<'scratch>,
    error: RawStoreFormatError,
}

#[cfg(feature = "raw-store-format")]
impl<'scratch> RawStoreReceiptOnlyPlanningFailure<'scratch> {
    pub const fn error(&self) -> RawStoreFormatError {
        self.error
    }

    pub fn recover_before_device_effect(self) -> RawStoreAdmittedGeneration<'scratch> {
        self.admitted
    }
}

#[cfg(feature = "raw-store-format")]
impl core::fmt::Debug for RawStoreReceiptOnlyPlanningFailure<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("RawStoreReceiptOnlyPlanningFailure")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

/// Private proof selecting the semantic reason why a business generation changes only Receipt.
///
/// A typed ObjectPut authorization is consumed into this seal only after staged bytes, current
/// Object/Ref roots, the domain claim and the complete immutable record have been joined. Keeping
/// the seal inside the plan prevents a caller-supplied `Deduplicated` terminal from reaching the
/// same persistence path.
#[cfg(feature = "raw-store-format")]
enum RawStoreReceiptOnlySource {
    TerminalFailure,
    ObjectPutDeduplicated {
        intent: RawStoreObjectPutIntent,
        relation: RawStoreRefRelationClosure,
        claim: RawStoreWalkedRefEntry,
        object: RawStoreWalkedObjectEntry,
        record: RawStoreObjectClosure,
        record_charge: u64,
    },
}

#[cfg(feature = "raw-store-format")]
impl RawStoreReceiptOnlySource {
    fn object_put_deduplicated(authorized: RawStoreAuthorizedObjectPutDeduplicated<'_>) -> Self {
        Self::ObjectPutDeduplicated {
            intent: authorized.intent(),
            relation: authorized.relation,
            claim: authorized.claim,
            object: authorized.object,
            record: authorized.record,
            record_charge: authorized.record_charge,
        }
    }
}

/// Complete authority-free generation plan for a durable Receipt-only result.
///
/// This includes RefCAS/ObjectRelease NotFound or Conflict and the separately authorized
/// ObjectPut state where both the immutable object and this domain's direct claim already exist.
/// These outcomes modify only the Receipt tree, but still require a full Allocation-tree COW,
/// transaction page and inactive anchor. The plan linearly owns the admitted base generation,
/// retains its private semantic source and separates the canonical write set, transaction and
/// anchor into the three data shapes consumed by the trusted two-Flush runtime protocol. It
/// performs no block I/O and grants no publication authority.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreReceiptOnlyPlan<'scratch, 'path, 'receipt, 'allocation> {
    admitted: RawStoreAdmittedGeneration<'scratch>,
    receipt: RawStoreReceiptCowLayout<'path, 'receipt>,
    source: RawStoreReceiptOnlySource,
    allocation_pages: &'allocation [RawStoreAllocationAuthoringPage],
    proposed_anchor: RawStoreAnchor,
    // The canonical transaction tail is zero; its digest is already bound by proposed_anchor.
    transaction_header: [u8; RAW_STORE_TRANSACTION_HEADER_BYTES],
    transaction_offset: u64,
    activated_segment_count: usize,
}

#[cfg(feature = "raw-store-format")]
impl<'scratch> RawStoreAdmittedGeneration<'scratch> {
    pub fn plan_terminal_failure<'path, 'receipt, 'allocation>(
        self,
        receipt: RawStoreReceiptCowLayout<'path, 'receipt>,
        allocation_scratch: &'allocation mut [RawStoreAllocationAuthoringPage],
    ) -> Result<
        RawStoreReceiptOnlyPlan<'scratch, 'path, 'receipt, 'allocation>,
        RawStoreReceiptOnlyPlanningFailure<'scratch>,
    > {
        let source = RawStoreReceiptOnlySource::TerminalFailure;
        match build_raw_store_receipt_only_plan(&self, &receipt, &source, allocation_scratch) {
            Ok(facts) => Ok(RawStoreReceiptOnlyPlan {
                admitted: self,
                receipt,
                source,
                allocation_pages: &allocation_scratch[..facts.allocation_page_count],
                proposed_anchor: facts.proposed_anchor,
                transaction_header: facts.transaction_header,
                transaction_offset: facts.transaction_offset,
                activated_segment_count: facts.activated_segment_count,
            }),
            Err(error) => {
                allocation_scratch.fill(RawStoreAllocationAuthoringPage::EMPTY);
                Err(RawStoreReceiptOnlyPlanningFailure {
                    admitted: self,
                    error,
                })
            }
        }
    }

    pub fn plan_object_put_deduplicated<'path, 'receipt, 'allocation>(
        self,
        receipt: RawStoreReceiptCowLayout<'path, 'receipt>,
        authorized: RawStoreAuthorizedObjectPutDeduplicated<'_>,
        allocation_scratch: &'allocation mut [RawStoreAllocationAuthoringPage],
    ) -> Result<
        RawStoreReceiptOnlyPlan<'scratch, 'path, 'receipt, 'allocation>,
        RawStoreReceiptOnlyPlanningFailure<'scratch>,
    > {
        let source = RawStoreReceiptOnlySource::object_put_deduplicated(authorized);
        match build_raw_store_receipt_only_plan(&self, &receipt, &source, allocation_scratch) {
            Ok(facts) => Ok(RawStoreReceiptOnlyPlan {
                admitted: self,
                receipt,
                source,
                allocation_pages: &allocation_scratch[..facts.allocation_page_count],
                proposed_anchor: facts.proposed_anchor,
                transaction_header: facts.transaction_header,
                transaction_offset: facts.transaction_offset,
                activated_segment_count: facts.activated_segment_count,
            }),
            Err(error) => {
                allocation_scratch.fill(RawStoreAllocationAuthoringPage::EMPTY);
                Err(RawStoreReceiptOnlyPlanningFailure {
                    admitted: self,
                    error,
                })
            }
        }
    }
}

#[cfg(feature = "raw-store-format")]
impl<'scratch, 'path, 'receipt, 'allocation>
    RawStoreReceiptOnlyPlan<'scratch, 'path, 'receipt, 'allocation>
{
    /// Recover the exact admitted base when this plan is abandoned before any successful Write.
    ///
    /// This operation does not inspect or prove device I/O.  It is valid only on the trusted
    /// root's direct edge where zero successful Writes has been established; callers must not use
    /// it as an I/O recovery or durability claim.
    pub fn recover_before_device_effect(self) -> RawStoreAdmittedGeneration<'scratch> {
        self.admitted
    }

    pub const fn terminal(&self) -> RawStoreMutationTerminal {
        self.receipt.terminal()
    }

    pub const fn proposed_anchor(&self) -> RawStoreAnchor {
        self.proposed_anchor
    }

    pub const fn transaction_offset(&self) -> u64 {
        self.transaction_offset
    }

    pub const fn write_set_page_count(&self) -> usize {
        self.receipt.pages.len() + self.allocation_pages.len() + self.activated_segment_count
    }

    pub const fn inactive_anchor_offset(&self) -> u64 {
        if self.admitted.physical.active_anchor_index == 0 {
            RAW_STORE_ANCHOR_B_OFFSET
        } else {
            RAW_STORE_ANCHOR_A_OFFSET
        }
    }

    pub fn render_inactive_anchor_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        self.proposed_anchor.encode_into(output)
    }

    pub fn render_transaction_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        render_raw_store_transaction(&self.transaction_header, self.proposed_anchor, output)
    }

    pub fn render_write_set_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        let pages = self.generation_pages();
        let source = self
            .write_set_source(ordinal)
            .ok_or(RawStoreFormatError::InvalidWriteSet)?;
        let authored = match source {
            RawStoreReceiptOnlyPageSource::SegmentHeader(segment_index) => {
                let fact = raw_store_proposed_segment_fact(
                    &self.admitted.physical,
                    pages,
                    self.proposed_anchor.anchor_generation,
                    segment_index,
                )?;
                encode_raw_store_segment_header(
                    self.proposed_anchor.store_id,
                    segment_index as u64,
                    fact.segment_generation,
                    fact.activated_anchor_generation,
                    output,
                )?;
                RawStoreAuthoredPage {
                    offset: raw_store_segment_offset(segment_index)?,
                    kind: RawStorePageKind::SegmentHeader,
                    digest: fact.header_digest,
                }
            }
            RawStoreReceiptOnlyPageSource::Receipt(page_index) => {
                self.receipt.render_page(page_index, output)?
            }
            RawStoreReceiptOnlyPageSource::Allocation(page_index) => {
                encode_raw_store_allocation_page(
                    &self.admitted.physical,
                    pages,
                    self.proposed_anchor.anchor_generation,
                    page_index,
                    output,
                )?;
                let page = self.allocation_pages[page_index];
                RawStoreAuthoredPage {
                    offset: page.offset,
                    kind: RawStorePageKind::AllocationTree,
                    digest: page.digest,
                }
            }
        };
        let actual_digest = raw_store_page_digest(authored.kind, output)?;
        if !constant_time_eq::constant_time_eq_32(&actual_digest, &authored.digest) {
            return Err(RawStoreFormatError::InvalidPageDigest);
        }
        Ok(authored)
    }

    /// Consume the plan only after the trusted raw-store root has completed the second Flush that
    /// made the inactive anchor durable. This mutates only the in-memory admitted ledger; it does
    /// not itself prove that any write or Flush occurred.
    pub fn promote_after_durable(
        mut self,
        page_scratch: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAdmittedGeneration<'scratch>, RawStoreFormatError> {
        promote_raw_store_receipt_only(
            &mut self.admitted,
            &self.receipt,
            &self.source,
            self.allocation_pages,
            self.transaction_offset,
            self.proposed_anchor,
            &self.transaction_header,
            page_scratch,
        )?;
        Ok(self.admitted)
    }

    fn generation_pages(&self) -> RawStoreGenerationPagePlan<'_> {
        RawStoreGenerationPagePlan {
            receipt_pages: self.receipt.pages,
            receipt_replaced_pages: self.receipt.shape.path.pages,
            object_record: None,
            object_pages: &[],
            object_replaced_pages: &[],
            ref_pages: &[],
            ref_replaced_pages: &[],
            allocation_pages: self.allocation_pages,
            transaction_offset: self.transaction_offset,
            receipt_root_changed: true,
            object_root_changed: false,
            ref_root_changed: false,
        }
    }

    fn write_set_source(&self, ordinal: usize) -> Option<RawStoreReceiptOnlyPageSource> {
        let pages = self.generation_pages();
        let mut lower_offset = None;
        let mut source = None;
        for _ in 0..=ordinal {
            let mut next: Option<(u64, RawStoreReceiptOnlyPageSource)> = None;
            for segment_index in 0..self.admitted.physical.segments.len() {
                if raw_store_segment_is_activated(&self.admitted.physical, pages, segment_index) {
                    raw_store_choose_next_source(
                        &mut next,
                        lower_offset,
                        raw_store_segment_offset(segment_index).ok()?,
                        RawStoreReceiptOnlyPageSource::SegmentHeader(segment_index),
                    );
                }
            }
            for (page_index, page) in self.receipt.pages.iter().enumerate() {
                raw_store_choose_next_source(
                    &mut next,
                    lower_offset,
                    page.offset,
                    RawStoreReceiptOnlyPageSource::Receipt(page_index),
                );
            }
            for (page_index, page) in self.allocation_pages.iter().enumerate() {
                raw_store_choose_next_source(
                    &mut next,
                    lower_offset,
                    page.offset,
                    RawStoreReceiptOnlyPageSource::Allocation(page_index),
                );
            }
            let (offset, next_source) = next?;
            lower_offset = Some(offset);
            source = Some(next_source);
        }
        source
    }
}

#[cfg(feature = "raw-store-format")]
impl RawStoreDurableGenerationPlan for RawStoreReceiptOnlyPlan<'_, '_, '_, '_> {
    fn proposed_anchor(&self) -> RawStoreAnchor {
        RawStoreReceiptOnlyPlan::proposed_anchor(self)
    }

    fn write_set_page_count(&self) -> usize {
        RawStoreReceiptOnlyPlan::write_set_page_count(self)
    }

    fn render_write_set_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        RawStoreReceiptOnlyPlan::render_write_set_page(self, ordinal, output)
    }

    fn transaction_offset(&self) -> u64 {
        RawStoreReceiptOnlyPlan::transaction_offset(self)
    }

    fn render_transaction_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        RawStoreReceiptOnlyPlan::render_transaction_page(self, output)
    }

    fn inactive_anchor_offset(&self) -> u64 {
        RawStoreReceiptOnlyPlan::inactive_anchor_offset(self)
    }

    fn render_inactive_anchor_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        RawStoreReceiptOnlyPlan::render_inactive_anchor_page(self, output)
    }
}

/// Recoverable pre-I/O failure while combining exact Receipt and Ref layouts into one committed
/// Ref-mutation generation. The admitted-generation owner is returned; no layout is a reservation.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreRefMutationPlanningFailure<'scratch> {
    admitted: RawStoreAdmittedGeneration<'scratch>,
    error: RawStoreFormatError,
}

#[cfg(feature = "raw-store-format")]
impl<'scratch> RawStoreRefMutationPlanningFailure<'scratch> {
    pub const fn error(&self) -> RawStoreFormatError {
        self.error
    }

    pub fn recover_before_device_effect(self) -> RawStoreAdmittedGeneration<'scratch> {
        self.admitted
    }
}

#[cfg(feature = "raw-store-format")]
impl core::fmt::Debug for RawStoreRefMutationPlanningFailure<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("RawStoreRefMutationPlanningFailure")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

/// Complete authority-free durable generation for one successful Ref mutation.
///
/// RefCAS, claim-creating ObjectPut and ObjectRelease keep distinct authorization proofs but
/// converge here after their exact edit source and terminal have been bound. The plan owns the
/// base generation and exact Receipt/Ref layouts. It is the first point at which their pages, the
/// complete Allocation COW, transaction and inactive anchor form one inseparable two-Flush input.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreRefMutationPlan<
    'scratch,
    'receipt_path,
    'receipt_pages,
    'ref_path,
    'ref_pages,
    'allocation,
> {
    admitted: RawStoreAdmittedGeneration<'scratch>,
    receipt: RawStoreReceiptCowLayout<'receipt_path, 'receipt_pages>,
    reference: RawStoreRefCowLayout<'ref_path, 'ref_pages>,
    allocation_pages: &'allocation [RawStoreAllocationAuthoringPage],
    proposed_anchor: RawStoreAnchor,
    // The canonical transaction tail is zero; its digest is already bound by proposed_anchor.
    transaction_header: [u8; RAW_STORE_TRANSACTION_HEADER_BYTES],
    transaction_offset: u64,
    activated_segment_count: usize,
}

#[cfg(feature = "raw-store-format")]
impl<'scratch> RawStoreAdmittedGeneration<'scratch> {
    pub fn plan_ref_mutation<'receipt_path, 'receipt_pages, 'ref_path, 'ref_pages, 'allocation>(
        self,
        receipt: RawStoreReceiptCowLayout<'receipt_path, 'receipt_pages>,
        reference: RawStoreRefCowLayout<'ref_path, 'ref_pages>,
        allocation_scratch: &'allocation mut [RawStoreAllocationAuthoringPage],
    ) -> Result<
        RawStoreRefMutationPlan<
            'scratch,
            'receipt_path,
            'receipt_pages,
            'ref_path,
            'ref_pages,
            'allocation,
        >,
        RawStoreRefMutationPlanningFailure<'scratch>,
    > {
        match build_raw_store_ref_mutation_plan(&self, &receipt, &reference, allocation_scratch) {
            Ok(facts) => Ok(RawStoreRefMutationPlan {
                admitted: self,
                receipt,
                reference,
                allocation_pages: &allocation_scratch[..facts.allocation_page_count],
                proposed_anchor: facts.proposed_anchor,
                transaction_header: facts.transaction_header,
                transaction_offset: facts.transaction_offset,
                activated_segment_count: facts.activated_segment_count,
            }),
            Err(error) => {
                allocation_scratch.fill(RawStoreAllocationAuthoringPage::EMPTY);
                Err(RawStoreRefMutationPlanningFailure {
                    admitted: self,
                    error,
                })
            }
        }
    }
}

#[cfg(feature = "raw-store-format")]
impl<'scratch, 'receipt_path, 'receipt_pages, 'ref_path, 'ref_pages, 'allocation>
    RawStoreRefMutationPlan<
        'scratch,
        'receipt_path,
        'receipt_pages,
        'ref_path,
        'ref_pages,
        'allocation,
    >
{
    /// Recover the exact admitted base when this plan is abandoned before any successful Write.
    ///
    /// This operation does not inspect or prove device I/O.  It is valid only on the trusted
    /// root's direct edge where zero successful Writes has been established; callers must not use
    /// it as an I/O recovery or durability claim.
    pub fn recover_before_device_effect(self) -> RawStoreAdmittedGeneration<'scratch> {
        self.admitted
    }

    pub const fn proposed_anchor(&self) -> RawStoreAnchor {
        self.proposed_anchor
    }

    pub const fn transaction_offset(&self) -> u64 {
        self.transaction_offset
    }

    pub const fn write_set_page_count(&self) -> usize {
        self.receipt.pages.len()
            + self.reference.pages.len()
            + self.allocation_pages.len()
            + self.activated_segment_count
    }

    pub const fn inactive_anchor_offset(&self) -> u64 {
        if self.admitted.physical.active_anchor_index == 0 {
            RAW_STORE_ANCHOR_B_OFFSET
        } else {
            RAW_STORE_ANCHOR_A_OFFSET
        }
    }

    pub fn render_inactive_anchor_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        self.proposed_anchor.encode_into(output)
    }

    pub fn render_transaction_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        render_raw_store_transaction(&self.transaction_header, self.proposed_anchor, output)
    }

    pub fn render_write_set_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        let pages = self.generation_pages();
        let source = self
            .write_set_source(ordinal)
            .ok_or(RawStoreFormatError::InvalidWriteSet)?;
        let authored = match source {
            RawStoreRefMutationPageSource::SegmentHeader(segment_index) => {
                let fact = raw_store_proposed_segment_fact(
                    &self.admitted.physical,
                    pages,
                    self.proposed_anchor.anchor_generation,
                    segment_index,
                )?;
                encode_raw_store_segment_header(
                    self.proposed_anchor.store_id,
                    segment_index as u64,
                    fact.segment_generation,
                    fact.activated_anchor_generation,
                    output,
                )?;
                RawStoreAuthoredPage {
                    offset: raw_store_segment_offset(segment_index)?,
                    kind: RawStorePageKind::SegmentHeader,
                    digest: fact.header_digest,
                }
            }
            RawStoreRefMutationPageSource::Receipt(page_index) => {
                self.receipt.render_page(page_index, output)?
            }
            RawStoreRefMutationPageSource::Ref(page_index) => {
                self.reference.render_page(page_index, output)?
            }
            RawStoreRefMutationPageSource::Allocation(page_index) => {
                encode_raw_store_allocation_page(
                    &self.admitted.physical,
                    pages,
                    self.proposed_anchor.anchor_generation,
                    page_index,
                    output,
                )?;
                let page = self.allocation_pages[page_index];
                RawStoreAuthoredPage {
                    offset: page.offset,
                    kind: RawStorePageKind::AllocationTree,
                    digest: page.digest,
                }
            }
        };
        let actual_digest = raw_store_page_digest(authored.kind, output)?;
        if !constant_time_eq::constant_time_eq_32(&actual_digest, &authored.digest) {
            return Err(RawStoreFormatError::InvalidPageDigest);
        }
        Ok(authored)
    }

    pub fn promote_after_durable(
        mut self,
        page_scratch: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAdmittedGeneration<'scratch>, RawStoreFormatError> {
        promote_raw_store_ref_mutation(
            &mut self.admitted,
            &self.receipt,
            &self.reference,
            self.allocation_pages,
            self.transaction_offset,
            self.proposed_anchor,
            &self.transaction_header,
            page_scratch,
        )?;
        Ok(self.admitted)
    }

    const fn generation_pages(&self) -> RawStoreGenerationPagePlan<'_> {
        RawStoreGenerationPagePlan {
            receipt_pages: self.receipt.pages,
            receipt_replaced_pages: self.receipt.shape.path.pages,
            object_record: None,
            object_pages: &[],
            object_replaced_pages: &[],
            ref_pages: self.reference.pages,
            ref_replaced_pages: self.reference.shape.source.pages(),
            allocation_pages: self.allocation_pages,
            transaction_offset: self.transaction_offset,
            receipt_root_changed: true,
            object_root_changed: false,
            ref_root_changed: true,
        }
    }

    fn write_set_source(&self, ordinal: usize) -> Option<RawStoreRefMutationPageSource> {
        let pages = self.generation_pages();
        let mut lower_offset = None;
        let mut source = None;
        for _ in 0..=ordinal {
            let mut next: Option<(u64, RawStoreRefMutationPageSource)> = None;
            for segment_index in 0..self.admitted.physical.segments.len() {
                if raw_store_segment_is_activated(&self.admitted.physical, pages, segment_index) {
                    raw_store_choose_next_source(
                        &mut next,
                        lower_offset,
                        raw_store_segment_offset(segment_index).ok()?,
                        RawStoreRefMutationPageSource::SegmentHeader(segment_index),
                    );
                }
            }
            for (page_index, page) in self.receipt.pages.iter().enumerate() {
                raw_store_choose_next_source(
                    &mut next,
                    lower_offset,
                    page.offset,
                    RawStoreRefMutationPageSource::Receipt(page_index),
                );
            }
            for (page_index, page) in self.reference.pages.iter().enumerate() {
                raw_store_choose_next_source(
                    &mut next,
                    lower_offset,
                    page.offset,
                    RawStoreRefMutationPageSource::Ref(page_index),
                );
            }
            for (page_index, page) in self.allocation_pages.iter().enumerate() {
                raw_store_choose_next_source(
                    &mut next,
                    lower_offset,
                    page.offset,
                    RawStoreRefMutationPageSource::Allocation(page_index),
                );
            }
            let (offset, next_source) = next?;
            lower_offset = Some(offset);
            source = Some(next_source);
        }
        source
    }
}

#[cfg(feature = "raw-store-format")]
impl RawStoreDurableGenerationPlan for RawStoreRefMutationPlan<'_, '_, '_, '_, '_, '_> {
    fn proposed_anchor(&self) -> RawStoreAnchor {
        RawStoreRefMutationPlan::proposed_anchor(self)
    }

    fn write_set_page_count(&self) -> usize {
        RawStoreRefMutationPlan::write_set_page_count(self)
    }

    fn render_write_set_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        RawStoreRefMutationPlan::render_write_set_page(self, ordinal, output)
    }

    fn transaction_offset(&self) -> u64 {
        RawStoreRefMutationPlan::transaction_offset(self)
    }

    fn render_transaction_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        RawStoreRefMutationPlan::render_transaction_page(self, output)
    }

    fn inactive_anchor_offset(&self) -> u64 {
        RawStoreRefMutationPlan::inactive_anchor_offset(self)
    }

    fn render_inactive_anchor_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        RawStoreRefMutationPlan::render_inactive_anchor_page(self, output)
    }
}

/// Recoverable pre-I/O failure while closing one genuinely new ObjectPut generation.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreObjectPutNewPlanningFailure<'scratch> {
    admitted: RawStoreAdmittedGeneration<'scratch>,
    error: RawStoreFormatError,
}

#[cfg(feature = "raw-store-format")]
impl<'scratch> RawStoreObjectPutNewPlanningFailure<'scratch> {
    pub const fn error(&self) -> RawStoreFormatError {
        self.error
    }

    pub fn recover_before_device_effect(self) -> RawStoreAdmittedGeneration<'scratch> {
        self.admitted
    }
}

#[cfg(feature = "raw-store-format")]
impl core::fmt::Debug for RawStoreObjectPutNewPlanningFailure<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("RawStoreObjectPutNewPlanningFailure")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

/// Complete authority-free durable generation for one genuinely new immutable ObjectPut.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreObjectPutNewPlan<
    'scratch,
    'receipt_path,
    'receipt_pages,
    'payload_pages,
    'object_path,
    'claim_path,
    'object_pages,
    'ref_pages,
    'allocation,
> {
    admitted: RawStoreAdmittedGeneration<'scratch>,
    receipt: RawStoreReceiptCowLayout<'receipt_path, 'receipt_pages>,
    mutation: RawStoreObjectPutNewRefCowLayout<
        'payload_pages,
        'object_path,
        'claim_path,
        'object_pages,
        'ref_pages,
    >,
    allocation_pages: &'allocation [RawStoreAllocationAuthoringPage],
    proposed_anchor: RawStoreAnchor,
    // The canonical transaction tail is zero; its digest is already bound by proposed_anchor.
    transaction_header: [u8; RAW_STORE_TRANSACTION_HEADER_BYTES],
    transaction_offset: u64,
    activated_segment_count: usize,
}

#[cfg(feature = "raw-store-format")]
impl<'scratch> RawStoreAdmittedGeneration<'scratch> {
    pub fn plan_object_put_new<
        'receipt_path,
        'receipt_pages,
        'payload_pages,
        'object_path,
        'claim_path,
        'object_pages,
        'ref_pages,
        'allocation,
    >(
        self,
        receipt: RawStoreReceiptCowLayout<'receipt_path, 'receipt_pages>,
        mutation: RawStoreObjectPutNewRefCowLayout<
            'payload_pages,
            'object_path,
            'claim_path,
            'object_pages,
            'ref_pages,
        >,
        allocation_scratch: &'allocation mut [RawStoreAllocationAuthoringPage],
    ) -> Result<
        RawStoreObjectPutNewPlan<
            'scratch,
            'receipt_path,
            'receipt_pages,
            'payload_pages,
            'object_path,
            'claim_path,
            'object_pages,
            'ref_pages,
            'allocation,
        >,
        RawStoreObjectPutNewPlanningFailure<'scratch>,
    > {
        match build_raw_store_object_put_new_plan(&self, &receipt, &mutation, allocation_scratch) {
            Ok(facts) => Ok(RawStoreObjectPutNewPlan {
                admitted: self,
                receipt,
                mutation,
                allocation_pages: &allocation_scratch[..facts.allocation_page_count],
                proposed_anchor: facts.proposed_anchor,
                transaction_header: facts.transaction_header,
                transaction_offset: facts.transaction_offset,
                activated_segment_count: facts.activated_segment_count,
            }),
            Err(error) => {
                allocation_scratch.fill(RawStoreAllocationAuthoringPage::EMPTY);
                Err(RawStoreObjectPutNewPlanningFailure {
                    admitted: self,
                    error,
                })
            }
        }
    }
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectPutNewPlan<'_, '_, '_, '_, '_, '_, '_, '_, '_> {
    pub const fn proposed_anchor(&self) -> RawStoreAnchor {
        self.proposed_anchor
    }

    pub const fn transaction_offset(&self) -> u64 {
        self.transaction_offset
    }

    pub const fn write_set_page_count(&self) -> usize {
        self.receipt.pages.len()
            + self.mutation.record_page_count()
            + self.mutation.object_page_count()
            + self.mutation.ref_page_count()
            + self.allocation_pages.len()
            + self.activated_segment_count
    }

    pub const fn inactive_anchor_offset(&self) -> u64 {
        if self.admitted.physical.active_anchor_index == 0 {
            RAW_STORE_ANCHOR_B_OFFSET
        } else {
            RAW_STORE_ANCHOR_A_OFFSET
        }
    }

    pub fn render_inactive_anchor_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        self.proposed_anchor.encode_into(output)
    }

    pub fn render_transaction_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        render_raw_store_transaction(&self.transaction_header, self.proposed_anchor, output)
    }

    pub fn render_write_set_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        let pages = self.generation_pages();
        let source = self
            .write_set_source(ordinal)
            .ok_or(RawStoreFormatError::InvalidWriteSet)?;
        let authored = match source {
            RawStoreObjectPutNewPageSource::SegmentHeader(segment_index) => {
                let fact = raw_store_proposed_segment_fact(
                    &self.admitted.physical,
                    pages,
                    self.proposed_anchor.anchor_generation,
                    segment_index,
                )?;
                encode_raw_store_segment_header(
                    self.proposed_anchor.store_id,
                    segment_index as u64,
                    fact.segment_generation,
                    fact.activated_anchor_generation,
                    output,
                )?;
                RawStoreAuthoredPage {
                    offset: raw_store_segment_offset(segment_index)?,
                    kind: RawStorePageKind::SegmentHeader,
                    digest: fact.header_digest,
                }
            }
            RawStoreObjectPutNewPageSource::Receipt(page_index) => {
                self.receipt.render_page(page_index, output)?
            }
            RawStoreObjectPutNewPageSource::ObjectRecord(page_index) => {
                self.mutation.render_record_page(page_index, output)?
            }
            RawStoreObjectPutNewPageSource::Object(page_index) => {
                self.mutation.render_object_page(page_index, output)?
            }
            RawStoreObjectPutNewPageSource::Ref(page_index) => {
                self.mutation.render_ref_page(page_index, output)?
            }
            RawStoreObjectPutNewPageSource::Allocation(page_index) => {
                encode_raw_store_allocation_page(
                    &self.admitted.physical,
                    pages,
                    self.proposed_anchor.anchor_generation,
                    page_index,
                    output,
                )?;
                let page = self.allocation_pages[page_index];
                RawStoreAuthoredPage {
                    offset: page.offset,
                    kind: RawStorePageKind::AllocationTree,
                    digest: page.digest,
                }
            }
        };
        let actual_digest = raw_store_page_digest(authored.kind, output)?;
        if !constant_time_eq::constant_time_eq_32(&actual_digest, &authored.digest) {
            return Err(RawStoreFormatError::InvalidPageDigest);
        }
        Ok(authored)
    }

    fn generation_pages(&self) -> RawStoreGenerationPagePlan<'_> {
        self.mutation.generation_tree_input().generation_pages(
            &self.receipt,
            self.allocation_pages,
            self.transaction_offset,
        )
    }

    fn write_set_source(&self, ordinal: usize) -> Option<RawStoreObjectPutNewPageSource> {
        let pages = self.generation_pages();
        let record = pages.object_record?;
        let mut lower_offset = None;
        let mut source = None;
        for _ in 0..=ordinal {
            let mut next: Option<(u64, RawStoreObjectPutNewPageSource)> = None;
            for segment_index in 0..self.admitted.physical.segments.len() {
                if raw_store_segment_is_activated(&self.admitted.physical, pages, segment_index) {
                    raw_store_choose_next_source(
                        &mut next,
                        lower_offset,
                        raw_store_segment_offset(segment_index).ok()?,
                        RawStoreObjectPutNewPageSource::SegmentHeader(segment_index),
                    );
                }
            }
            for (page_index, page) in self.receipt.pages.iter().enumerate() {
                raw_store_choose_next_source(
                    &mut next,
                    lower_offset,
                    page.offset,
                    RawStoreObjectPutNewPageSource::Receipt(page_index),
                );
            }
            for page_index in 0..record.page_count() {
                raw_store_choose_next_source(
                    &mut next,
                    lower_offset,
                    record.page_offset(page_index).ok()?,
                    RawStoreObjectPutNewPageSource::ObjectRecord(page_index),
                );
            }
            for (page_index, page) in self.mutation.shape.object.pages.iter().enumerate() {
                raw_store_choose_next_source(
                    &mut next,
                    lower_offset,
                    page.offset,
                    RawStoreObjectPutNewPageSource::Object(page_index),
                );
            }
            for (page_index, page) in self.mutation.ref_pages.iter().enumerate() {
                raw_store_choose_next_source(
                    &mut next,
                    lower_offset,
                    page.offset,
                    RawStoreObjectPutNewPageSource::Ref(page_index),
                );
            }
            for (page_index, page) in self.allocation_pages.iter().enumerate() {
                raw_store_choose_next_source(
                    &mut next,
                    lower_offset,
                    page.offset,
                    RawStoreObjectPutNewPageSource::Allocation(page_index),
                );
            }
            let (offset, next_source) = next?;
            lower_offset = Some(offset);
            source = Some(next_source);
        }
        source
    }
}

#[cfg(feature = "raw-store-format")]
impl<
        'scratch,
        'receipt_path,
        'receipt_pages,
        'payload_pages,
        'object_path,
        'claim_path,
        'object_pages,
        'ref_pages,
        'allocation,
    >
    RawStoreObjectPutNewPlan<
        'scratch,
        'receipt_path,
        'receipt_pages,
        'payload_pages,
        'object_path,
        'claim_path,
        'object_pages,
        'ref_pages,
        'allocation,
    >
{
    /// Recover the exact admitted base when this plan is abandoned before any successful Write.
    ///
    /// This operation does not inspect or prove device I/O.  It is valid only on the trusted
    /// root's direct edge where zero successful Writes has been established; callers must not use
    /// it as an I/O recovery or durability claim.
    pub fn recover_before_device_effect(self) -> RawStoreAdmittedGeneration<'scratch> {
        self.admitted
    }

    pub fn promote_after_durable(
        mut self,
        page_scratch: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAdmittedGeneration<'scratch>, RawStoreFormatError> {
        promote_raw_store_object_put_new(
            &mut self.admitted,
            &self.receipt,
            &self.mutation,
            self.allocation_pages,
            self.transaction_offset,
            self.proposed_anchor,
            &self.transaction_header,
            page_scratch,
        )?;
        Ok(self.admitted)
    }
}

#[cfg(feature = "raw-store-format")]
impl RawStoreDurableGenerationPlan
    for RawStoreObjectPutNewPlan<'_, '_, '_, '_, '_, '_, '_, '_, '_>
{
    fn proposed_anchor(&self) -> RawStoreAnchor {
        RawStoreObjectPutNewPlan::proposed_anchor(self)
    }

    fn write_set_page_count(&self) -> usize {
        RawStoreObjectPutNewPlan::write_set_page_count(self)
    }

    fn render_write_set_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        RawStoreObjectPutNewPlan::render_write_set_page(self, ordinal, output)
    }

    fn transaction_offset(&self) -> u64 {
        RawStoreObjectPutNewPlan::transaction_offset(self)
    }

    fn render_transaction_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        RawStoreObjectPutNewPlan::render_transaction_page(self, output)
    }

    fn inactive_anchor_offset(&self) -> u64 {
        RawStoreObjectPutNewPlan::inactive_anchor_offset(self)
    }

    fn render_inactive_anchor_page(
        &self,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<(), RawStoreFormatError> {
        RawStoreObjectPutNewPlan::render_inactive_anchor_page(self, output)
    }
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy)]
enum RawStoreObjectPutNewPageSource {
    SegmentHeader(usize),
    Receipt(usize),
    ObjectRecord(usize),
    Object(usize),
    Ref(usize),
    Allocation(usize),
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy)]
enum RawStoreRefMutationPageSource {
    SegmentHeader(usize),
    Receipt(usize),
    Ref(usize),
    Allocation(usize),
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy)]
enum RawStoreReceiptOnlyPageSource {
    SegmentHeader(usize),
    Receipt(usize),
    Allocation(usize),
}

#[cfg(feature = "raw-store-format")]
struct RawStoreBusinessGenerationPlanFacts {
    allocation_page_count: usize,
    proposed_anchor: RawStoreAnchor,
    // The canonical transaction tail is zero; its digest is already bound by proposed_anchor.
    transaction_header: [u8; RAW_STORE_TRANSACTION_HEADER_BYTES],
    transaction_offset: u64,
    activated_segment_count: usize,
}

/// Private tree/page projection consumed by the one business-generation builder.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy)]
struct RawStoreBusinessGenerationTreeInput<'pages> {
    object_record: Option<RawStoreGenerationObjectRecord<'pages>>,
    object_pages: &'pages [RawStoreObjectAuthoringPage],
    object_replaced_pages: &'pages [[u8; RAW_STORE_PAGE_BYTES]],
    proposed_object_root: Option<RawStoreRootPair>,
    proposed_object_closure: Option<RawStoreTreeClosure>,
    object_record_add: u64,
    ref_pages: &'pages [RawStoreRefAuthoringPage],
    ref_replaced_pages: &'pages [[u8; RAW_STORE_PAGE_BYTES]],
    proposed_ref_root: Option<RawStoreRootPair>,
    proposed_ref_closure: Option<Option<RawStoreTreeClosure>>,
    ref_entry_deltas: Option<(u64, u64, u64, u64, u64, u64)>,
    proposed_logical_charge: Option<u64>,
    start_cursor: u64,
}

#[cfg(feature = "raw-store-format")]
impl<'pages> RawStoreBusinessGenerationTreeInput<'pages> {
    const fn receipt_only(start_cursor: u64) -> Self {
        Self {
            object_record: None,
            object_pages: &[],
            object_replaced_pages: &[],
            proposed_object_root: None,
            proposed_object_closure: None,
            object_record_add: 0,
            ref_pages: &[],
            ref_replaced_pages: &[],
            proposed_ref_root: None,
            proposed_ref_closure: None,
            ref_entry_deltas: None,
            proposed_logical_charge: None,
            start_cursor,
        }
    }

    fn ref_mutation(reference: &'pages RawStoreRefCowLayout<'_, '_>) -> Self {
        Self {
            ref_pages: reference.pages,
            ref_replaced_pages: reference.shape.source.pages(),
            proposed_ref_root: Some(reference.root),
            proposed_ref_closure: Some(reference.closure),
            ref_entry_deltas: Some(reference.shape.source.entry_class_deltas()),
            proposed_logical_charge: Some(
                reference
                    .shape
                    .source
                    .proposed_global_logical_charged_bytes(),
            ),
            start_cursor: reference.next_allocation_cursor,
            ..Self::receipt_only(reference.next_allocation_cursor)
        }
    }

    fn generation_pages(
        self,
        receipt: &'pages RawStoreReceiptCowLayout<'_, '_>,
        allocation_pages: &'pages [RawStoreAllocationAuthoringPage],
        transaction_offset: u64,
    ) -> RawStoreGenerationPagePlan<'pages> {
        RawStoreGenerationPagePlan {
            receipt_pages: receipt.pages,
            receipt_replaced_pages: receipt.shape.path.pages,
            object_record: self.object_record,
            object_pages: self.object_pages,
            object_replaced_pages: self.object_replaced_pages,
            ref_pages: self.ref_pages,
            ref_replaced_pages: self.ref_replaced_pages,
            allocation_pages,
            transaction_offset,
            receipt_root_changed: true,
            object_root_changed: self.proposed_object_root.is_some(),
            ref_root_changed: self.proposed_ref_root.is_some(),
        }
    }
}

#[cfg(feature = "raw-store-format")]
fn build_raw_store_receipt_only_plan(
    admitted: &RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    source: &RawStoreReceiptOnlySource,
    allocation_scratch: &mut [RawStoreAllocationAuthoringPage],
) -> Result<RawStoreBusinessGenerationPlanFacts, RawStoreFormatError> {
    raw_store_validate_receipt_only_source(admitted, receipt, source)?;
    build_raw_store_business_generation_plan(
        admitted,
        receipt,
        RawStoreBusinessGenerationTreeInput::receipt_only(receipt.next_allocation_cursor),
        allocation_scratch,
    )
}

#[cfg(feature = "raw-store-format")]
fn build_raw_store_ref_mutation_plan(
    admitted: &RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    reference: &RawStoreRefCowLayout<'_, '_>,
    allocation_scratch: &mut [RawStoreAllocationAuthoringPage],
) -> Result<RawStoreBusinessGenerationPlanFacts, RawStoreFormatError> {
    raw_store_validate_ref_cow_layout(admitted, receipt, reference)?;
    build_raw_store_business_generation_plan(
        admitted,
        receipt,
        RawStoreBusinessGenerationTreeInput::ref_mutation(reference),
        allocation_scratch,
    )
}

#[cfg(feature = "raw-store-format")]
fn build_raw_store_object_put_new_plan(
    admitted: &RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    mutation: &RawStoreObjectPutNewRefCowLayout<'_, '_, '_, '_, '_>,
    allocation_scratch: &mut [RawStoreAllocationAuthoringPage],
) -> Result<RawStoreBusinessGenerationPlanFacts, RawStoreFormatError> {
    raw_store_validate_object_put_new_ref_cow_layout(admitted, receipt, mutation)?;
    build_raw_store_business_generation_plan(
        admitted,
        receipt,
        mutation.generation_tree_input(),
        allocation_scratch,
    )
}

#[cfg(feature = "raw-store-format")]
fn build_raw_store_business_generation_plan(
    admitted: &RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    trees: RawStoreBusinessGenerationTreeInput<'_>,
    allocation_scratch: &mut [RawStoreAllocationAuthoringPage],
) -> Result<RawStoreBusinessGenerationPlanFacts, RawStoreFormatError> {
    allocation_scratch.fill(RawStoreAllocationAuthoringPage::EMPTY);

    let physical = &admitted.physical;
    let base = physical.anchor;
    let proposed_generation = base
        .anchor_generation
        .checked_add(1)
        .filter(|generation| *generation != u64::MAX)
        .ok_or(RawStoreFormatError::InvalidGeneration)?;
    let (allocation_pages, _allocation_leaf_count, cursor) = raw_store_layout_allocation_tree(
        physical.segments.len(),
        trees.start_cursor,
        base.committed_capacity_bytes,
        allocation_scratch,
    )?;
    let (transaction_offset, proposed_cursor) =
        raw_store_allocate_data_page(cursor, base.committed_capacity_bytes)?;
    let generation_pages = trees.generation_pages(receipt, allocation_pages, transaction_offset);
    raw_store_validate_generation_placement(physical, generation_pages)?;
    raw_store_author_allocation_tree(
        physical,
        receipt.pages,
        receipt.shape.path.pages,
        trees.object_record,
        trees.object_pages,
        trees.object_replaced_pages,
        trees.ref_pages,
        trees.ref_replaced_pages,
        allocation_pages,
        transaction_offset,
        true,
        trees.proposed_object_root.is_some(),
        trees.proposed_ref_root.is_some(),
        proposed_generation,
    )?;
    let generation_pages = trees.generation_pages(receipt, allocation_pages, transaction_offset);

    let mut charged_pages = 0u64;
    let mut activated_segment_count = 0usize;
    for segment_index in 0..physical.segments.len() {
        let fact = raw_store_proposed_segment_fact(
            physical,
            generation_pages,
            proposed_generation,
            segment_index,
        )?;
        charged_pages = charged_pages
            .checked_add(u64::from(fact.charged_pages))
            .ok_or(RawStoreFormatError::AllocationChargeMismatch)?;
        if raw_store_segment_is_activated(physical, generation_pages, segment_index) {
            activated_segment_count += 1;
        }
    }
    let proposed_charged_bytes = charged_pages
        .checked_mul(RAW_STORE_PAGE_BYTES as u64)
        .ok_or(RawStoreFormatError::AllocationChargeMismatch)?;
    let allocation_root = *allocation_pages
        .last()
        .ok_or(RawStoreFormatError::AllocationScratchMismatch)?;
    let (write_set_page_count, write_set_digest) = raw_store_generation_write_set(
        physical,
        generation_pages,
        proposed_generation,
        activated_segment_count,
    )?;

    let mut proposed = RawStoreAnchor {
        logical_block_bytes: base.logical_block_bytes,
        session_state: base.session_state,
        store_id: base.store_id,
        anchor_generation: proposed_generation,
        session_sequence: base.session_sequence,
        clean_session_sequence: base.clean_session_sequence,
        unclean_recovery_count: base.unclean_recovery_count,
        committed_capacity_bytes: base.committed_capacity_bytes,
        allocation_cursor: proposed_cursor,
        last_transaction_offset: transaction_offset,
        last_transaction_digest: [1; 32],
        allocation_root_offset: allocation_root.offset,
        allocation_root_digest: allocation_root.digest,
        object_root_offset: trees
            .proposed_object_root
            .map_or(base.object_root_offset, RawStoreRootPair::offset),
        object_root_digest: trees
            .proposed_object_root
            .map_or(base.object_root_digest, RawStoreRootPair::digest),
        ref_root_offset: trees
            .proposed_ref_root
            .map_or(base.ref_root_offset, RawStoreRootPair::offset),
        ref_root_digest: trees
            .proposed_ref_root
            .map_or(base.ref_root_digest, RawStoreRootPair::digest),
        receipt_root_offset: receipt.root.offset(),
        receipt_root_digest: receipt.root.digest(),
        charged_bytes: proposed_charged_bytes,
    };
    let transaction_segment = raw_store_segment_index(transaction_offset)?;
    let transaction_generation = raw_store_proposed_segment_fact(
        physical,
        generation_pages,
        proposed_generation,
        transaction_segment,
    )?
    .segment_generation;
    let mut transaction_header = [0u8; RAW_STORE_TRANSACTION_HEADER_BYTES];
    raw_store_encode_business_commit(
        physical.active_anchor_index,
        base,
        &mut proposed,
        receipt.fresh_mutation().intent(),
        transaction_generation,
        write_set_page_count,
        write_set_digest,
        &mut transaction_header,
    )?;

    Ok(RawStoreBusinessGenerationPlanFacts {
        allocation_page_count: allocation_pages.len(),
        proposed_anchor: proposed,
        transaction_header,
        transaction_offset,
        activated_segment_count,
    })
}

// Serialize only after allocation/write-set planning has returned. Keeping the temporary page
// in this phase prevents it from occupying the stack during nested segment and write-set scans.
#[cfg(feature = "raw-store-format")]
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn raw_store_encode_business_commit(
    base_index: u8,
    base: RawStoreAnchor,
    proposed: &mut RawStoreAnchor,
    intent: RawStoreMutationIntent,
    transaction_generation: u64,
    write_set_page_count: u64,
    write_set_digest: [u8; 32],
    transaction_header: &mut [u8; RAW_STORE_TRANSACTION_HEADER_BYTES],
) -> Result<(), RawStoreFormatError> {
    let proposed_index = base_index ^ 1;
    let mut page = [0u8; RAW_STORE_PAGE_BYTES];
    proposed.encode_into(&mut page)?;
    let proposed_intent = raw_store_proposed_anchor_intent_digest(proposed_index, &page)?;
    base.encode_into(&mut page)?;
    let base_digest = raw_store_anchor_page_digest(base_index, &page)?;
    encode_raw_store_transaction(
        base_index,
        base,
        base_digest,
        proposed_index,
        *proposed,
        intent.operation(),
        intent.domain().raw(),
        intent.operation_id(),
        intent.request_digest(),
        transaction_generation,
        write_set_page_count,
        write_set_digest,
        proposed_intent,
        &mut page,
    )?;
    proposed.last_transaction_digest = read_array(&page, RAW_STORE_PAGE_DIGEST_OFFSET);
    transaction_header.copy_from_slice(&page[..RAW_STORE_TRANSACTION_HEADER_BYTES]);
    proposed.encode_into(&mut page)?;
    if raw_store_proposed_anchor_intent_digest(proposed_index, &page)? != proposed_intent {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_validate_terminal_failure_layout(
    admitted: &RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
) -> Result<(), RawStoreFormatError> {
    let fresh = receipt.fresh_mutation();
    if !matches!(
        receipt.terminal(),
        RawStoreMutationTerminal::NotFound | RawStoreMutationTerminal::Conflict
    ) || !matches!(
        fresh.intent().operation(),
        RawStoreTransactionOperation::RefCompareExchange
            | RawStoreTransactionOperation::ObjectRelease
    ) {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }
    raw_store_validate_receipt_cow_layout(admitted, receipt, &mut [0u8; RAW_STORE_PAGE_BYTES])
}

#[cfg(feature = "raw-store-format")]
fn raw_store_validate_receipt_only_source(
    admitted: &RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    source: &RawStoreReceiptOnlySource,
) -> Result<(), RawStoreFormatError> {
    match source {
        RawStoreReceiptOnlySource::TerminalFailure => {
            raw_store_validate_terminal_failure_layout(admitted, receipt)
        }
        RawStoreReceiptOnlySource::ObjectPutDeduplicated {
            intent,
            relation,
            claim,
            object,
            record,
            record_charge,
        } => {
            if receipt.terminal() != RawStoreMutationTerminal::ObjectPutDeduplicated
                || receipt.fresh_mutation().intent() != intent.mutation_intent()
                || admitted.ref_relation_closure() != *relation
            {
                return Err(RawStoreFormatError::InvalidAnchorBinding);
            }
            raw_store_validate_object_put_deduplicated_binding(
                *intent,
                *relation,
                *claim,
                *object,
                *record,
                *record_charge,
            )?;
            raw_store_validate_receipt_cow_layout(
                admitted,
                receipt,
                &mut [0u8; RAW_STORE_PAGE_BYTES],
            )
        }
    }
}

#[cfg(feature = "raw-store-format")]
fn build_raw_store_receipt_cow_metadata(
    admitted: &RawStoreAdmittedGeneration<'_>,
    shape: &RawStoreReceiptCowShape<'_>,
    page_scratch: &mut [RawStoreReceiptAuthoringPage],
) -> Result<(usize, u64, RawStoreRootPair, RawStoreTreeClosure), RawStoreFormatError> {
    let fresh = shape.fresh_mutation();
    let anchor = admitted.anchor();
    let receipt_index = raw_store_tree_index(RawStoreTreeKind::Receipt);
    let current_receipt = admitted.physical.current_trees[receipt_index];
    let anchor_receipt = raw_store_anchor_root(anchor, RawStoreTreeKind::Receipt);
    let proposed_generation = anchor
        .anchor_generation
        .checked_add(1)
        .filter(|generation| *generation != u64::MAX)
        .ok_or(RawStoreFormatError::InvalidGeneration)?;
    if fresh.store_id() != anchor.store_id
        || fresh.anchor_generation() != anchor.anchor_generation
        || fresh.committed_capacity_bytes() != anchor.committed_capacity_bytes
        || fresh.receipt_root() != anchor_receipt
        || current_receipt.kind != RawStoreTreeKind::Receipt
        || current_receipt.root != anchor_receipt
        || !current_receipt.closed
        || shape.proposed_anchor_generation() != proposed_generation
    {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }

    let authored_page_count = shape.authored_page_count();
    if authored_page_count == 0 || page_scratch.len() < authored_page_count {
        return Err(RawStoreFormatError::AllocationScratchMismatch);
    }
    let pages = &mut page_scratch[..authored_page_count];
    let mut cursor = anchor.allocation_cursor;
    for ordinal in 0..pages.len() {
        let (offset, next) = raw_store_allocate_data_page(cursor, anchor.committed_capacity_bytes)?;
        let segment_generation = raw_store_validate_receipt_page_placement(
            &admitted.physical,
            &pages[..ordinal],
            offset,
        )?;
        pages[ordinal].offset = offset;
        pages[ordinal].segment_generation = segment_generation;
        cursor = next;
    }

    let mut next_page = 0usize;
    let mut authored = [0u8; RAW_STORE_PAGE_BYTES];
    let path_page_count = shape.path.pages.len();
    let (mut child_start, mut child_count) = if path_page_count == 0 {
        let output =
            raw_store_define_receipt_level(pages, &mut next_page, 0, u8::MAX, 0, 0, 0, 1, false)?;
        raw_store_finalize_receipt_level(shape, pages, output.0, output.1, &mut authored)?;
        output
    } else {
        let leaf_path_index = path_page_count - 1;
        let leaf = RawStoreTreePageView::parse(
            shape.path.pages[leaf_path_index].as_slice(),
            anchor.committed_capacity_bytes,
        )?;
        let leaf_total = (leaf.entry_count() as usize)
            .checked_add(usize::from(!shape.path.replaces_existing))
            .ok_or(RawStoreFormatError::CapacityOverflow)?;
        let output = raw_store_define_receipt_level(
            pages,
            &mut next_page,
            0,
            u8::try_from(leaf_path_index).map_err(|_| RawStoreFormatError::TreeWalkCapacity)?,
            shape.path.target_entry_index,
            0,
            0,
            leaf_total,
            shape.level_splits(0),
        )?;
        raw_store_finalize_receipt_level(shape, pages, output.0, output.1, &mut authored)?;
        output
    };

    for distance_from_leaf in 1..path_page_count {
        let source_path_index = path_page_count - 1 - distance_from_leaf;
        let parent = RawStoreTreePageView::parse(
            shape.path.pages[source_path_index].as_slice(),
            anchor.committed_capacity_bytes,
        )?;
        let replacement_index = raw_store_receipt_child_index(parent, fresh.intent().domain())?;
        let source_child = RawStoreTreePageView::parse(
            shape.path.pages[source_path_index + 1].as_slice(),
            anchor.committed_capacity_bytes,
        )?;
        let child_entry = parent.entry(replacement_index);
        if parent.level() as usize != distance_from_leaf
            || read_u64(child_entry, 40) != source_child.self_offset()
            || !constant_time_eq::constant_time_eq_32(
                &read_array(child_entry, 48),
                &source_child.page_digest(),
            )
        {
            return Err(RawStoreFormatError::TreeLookupOutOfOrder);
        }
        let total = (parent.entry_count() as usize)
            .checked_sub(1)
            .and_then(|count| count.checked_add(child_count))
            .ok_or(RawStoreFormatError::CapacityOverflow)?;
        let output = raw_store_define_receipt_level(
            pages,
            &mut next_page,
            parent.level(),
            u8::try_from(source_path_index).map_err(|_| RawStoreFormatError::TreeWalkCapacity)?,
            replacement_index as u16,
            child_start,
            child_count,
            total,
            shape.level_splits(distance_from_leaf),
        )?;
        raw_store_finalize_receipt_level(shape, pages, output.0, output.1, &mut authored)?;
        child_start = output.0;
        child_count = output.1;
    }

    if path_page_count != 0 && child_count == 2 {
        let output = raw_store_define_receipt_level(
            pages,
            &mut next_page,
            shape.proposed_root_level(),
            u8::MAX,
            0,
            child_start,
            child_count,
            child_count,
            false,
        )?;
        raw_store_finalize_receipt_level(shape, pages, output.0, output.1, &mut authored)?;
        child_start = output.0;
        child_count = output.1;
    }

    if next_page != pages.len() || child_count != 1 || child_start + 1 != pages.len() {
        return Err(RawStoreFormatError::InvalidPagePayload);
    }
    let root_page = pages[child_start];
    if root_page.level != shape.proposed_root_level() || digest_is_zero(&root_page.digest) {
        return Err(RawStoreFormatError::InvalidRoot);
    }
    let terminal_key = raw_store_terminal_receipt_key(shape);
    let (page_count, leaf_count, first_key) = if anchor_receipt.is_empty() {
        (pages.len() as u64, 1, terminal_key)
    } else {
        let base_closure = current_receipt
            .closure
            .ok_or(RawStoreFormatError::IncompleteTree)?;
        let leaf = RawStoreTreePageView::parse(
            shape
                .path
                .pages
                .last()
                .ok_or(RawStoreFormatError::IncompleteTree)?
                .as_slice(),
            anchor.committed_capacity_bytes,
        )?;
        let page_count = base_closure
            .page_count()
            .checked_sub(shape.path.pages.len() as u64)
            .and_then(|count| count.checked_add(pages.len() as u64))
            .ok_or(RawStoreFormatError::IncompleteTree)?;
        let leaf_outputs = if shape.level_splits(0) { 2 } else { 1 };
        let leaf_count = base_closure
            .leaf_count()
            .checked_sub(1)
            .and_then(|count| count.checked_add(leaf_outputs))
            .ok_or(RawStoreFormatError::IncompleteTree)?;
        let source_first: [u8; 40] = leaf.entry(0)[..40]
            .try_into()
            .map_err(|_| RawStoreFormatError::InvalidEntryKey)?;
        let first_key =
            if shape.path.target_entry_index == 0 && source_first == base_closure.first_key() {
                terminal_key
            } else {
                base_closure.first_key()
            };
        (page_count, leaf_count, first_key)
    };
    let closure = RawStoreTreeClosure {
        kind: RawStoreTreeKind::Receipt,
        root_offset: root_page.offset,
        root_digest: root_page.digest,
        page_count,
        leaf_count,
        first_key,
        last_key: root_page.maximum_key,
    };
    Ok((
        authored_page_count,
        cursor,
        RawStoreRootPair {
            offset: root_page.offset,
            digest: root_page.digest,
        },
        closure,
    ))
}

#[cfg(feature = "raw-store-format")]
fn raw_store_validate_receipt_page_placement(
    physical: &RawStorePhysicalPageLedger<'_>,
    previous: &[RawStoreReceiptAuthoringPage],
    offset: u64,
) -> Result<u64, RawStoreFormatError> {
    let segment_index = raw_store_segment_index(offset)?;
    let page_index = raw_store_segment_data_page_index(offset)?;
    let segment = physical
        .segments
        .get(segment_index)
        .ok_or(RawStoreFormatError::InvalidAllocationCursor)?;
    let state = RawStoreSegmentState::from_raw(segment.state)?;
    let first_in_segment = previous
        .last()
        .is_none_or(|page| raw_store_segment_index(page.offset).ok() != Some(segment_index));
    if !segment.inventory_present
        || !matches!(
            state,
            RawStoreSegmentState::Active | RawStoreSegmentState::Free
        )
        || state == RawStoreSegmentState::Free && first_in_segment && page_index != 1
        || segment.claims[page_index - 1] & RAW_STORE_PAGE_CLAIM_ROLE_MASK != 0
    {
        return Err(RawStoreFormatError::AllocationWrongState);
    }
    if state == RawStoreSegmentState::Free {
        segment
            .segment_generation
            .checked_add(1)
            .filter(|generation| *generation != u64::MAX)
            .ok_or(RawStoreFormatError::InvalidGeneration)
    } else if segment.segment_generation == 0 || segment.segment_generation == u64::MAX {
        Err(RawStoreFormatError::InvalidGeneration)
    } else {
        Ok(segment.segment_generation)
    }
}

#[cfg(feature = "raw-store-format")]
#[allow(clippy::too_many_arguments)]
fn raw_store_define_receipt_level(
    pages: &mut [RawStoreReceiptAuthoringPage],
    next_page: &mut usize,
    level: u8,
    source_path_index: u8,
    replacement_index: u16,
    child_start: usize,
    child_count: usize,
    total_entries: usize,
    split: bool,
) -> Result<(usize, usize), RawStoreFormatError> {
    if total_entries == 0
        || child_start > u8::MAX as usize
        || child_count > u8::MAX as usize
        || total_entries > u16::MAX as usize
    {
        return Err(RawStoreFormatError::InvalidPageEntryCount);
    }
    let output_count = if split { 2 } else { 1 };
    let start = *next_page;
    let end = start
        .checked_add(output_count)
        .filter(|end| *end <= pages.len())
        .ok_or(RawStoreFormatError::AllocationScratchMismatch)?;
    let left_count = if split {
        total_entries.div_ceil(2)
    } else {
        total_entries
    };
    for (side, page) in pages[start..end].iter_mut().enumerate() {
        let entry_start = if side == 0 { 0 } else { left_count };
        let entry_count = if side == 0 {
            left_count
        } else {
            total_entries - left_count
        };
        if entry_count == 0 {
            return Err(RawStoreFormatError::InvalidPageEntryCount);
        }
        page.entry_start = entry_start as u16;
        page.entry_count = entry_count as u16;
        page.replacement_index = replacement_index;
        page.source_path_index = source_path_index;
        page.child_start = child_start as u8;
        page.child_count = child_count as u8;
        page.level = level;
    }
    *next_page = end;
    Ok((start, output_count))
}

#[cfg(feature = "raw-store-format")]
fn raw_store_finalize_receipt_level(
    shape: &RawStoreReceiptCowShape<'_>,
    pages: &mut [RawStoreReceiptAuthoringPage],
    start: usize,
    count: usize,
    output: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    for page_index in start..start + count {
        encode_raw_store_receipt_cow_page(shape, pages, page_index, output)?;
        let view =
            RawStoreTreePageView::parse(output, shape.fresh_mutation().committed_capacity_bytes())?;
        let maximum_key: [u8; 40] = view.entry(view.entry_count() as usize - 1)[..40]
            .try_into()
            .map_err(|_| RawStoreFormatError::InvalidEntryKey)?;
        pages[page_index].digest = view.page_digest();
        pages[page_index].maximum_key = maximum_key;
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_receipt_child_index(
    parent: RawStoreTreePageView<'_>,
    domain: RawStoreDomainId,
) -> Result<usize, RawStoreFormatError> {
    if parent.kind() != RawStoreTreeKind::Receipt
        || parent.level() == 0
        || parent.entry_count() == 0
    {
        return Err(RawStoreFormatError::TreeLookupOutOfOrder);
    }
    let lower = raw_store_receipt_domain_bound(domain, false);
    Ok((0..parent.entry_count() as usize)
        .find(|index| {
            compare_tree_keys(RawStoreTreeKind::Receipt, parent.entry(*index), &lower)
                != core::cmp::Ordering::Less
        })
        .unwrap_or(parent.entry_count() as usize - 1))
}

#[cfg(feature = "raw-store-format")]
fn encode_raw_store_receipt_cow_page(
    shape: &RawStoreReceiptCowShape<'_>,
    pages: &[RawStoreReceiptAuthoringPage],
    page_index: usize,
    output: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    let page = *pages
        .get(page_index)
        .ok_or(RawStoreFormatError::AllocationScratchMismatch)?;
    if page.entry_count == 0 || page.segment_generation == 0 {
        return Err(RawStoreFormatError::InvalidPageEntryCount);
    }
    let entry_bytes = if page.level == 0 { 104 } else { 80 };
    let payload_bytes = usize::from(page.entry_count)
        .checked_mul(entry_bytes)
        .filter(|bytes| RAW_STORE_TREE_HEADER_BYTES + *bytes <= RAW_STORE_PAGE_DIGEST_OFFSET)
        .ok_or(RawStoreFormatError::InvalidPagePayload)?;
    output.fill(0);
    output[..8].copy_from_slice(&RAW_STORE_TREE_PAGE_MAGIC);
    put_u16(output, 8, RAW_STORE_FORMAT_VERSION);
    put_u16(output, 10, RawStoreTreeKind::Receipt as u16);
    output[12] = page.level;
    put_u16(output, 14, page.entry_count);
    put_u16(output, 16, RAW_STORE_TREE_HEADER_BYTES as u16);
    put_u64(output, 24, page.segment_generation);
    put_u64(output, 32, page.offset);
    put_u32(output, 80, payload_bytes as u32);
    for local_index in 0..usize::from(page.entry_count) {
        let conceptual_index = usize::from(page.entry_start)
            .checked_add(local_index)
            .ok_or(RawStoreFormatError::InvalidPagePayload)?;
        let output_start = RAW_STORE_TREE_HEADER_BYTES + local_index * entry_bytes;
        let output_entry = &mut output[output_start..output_start + entry_bytes];
        raw_store_encode_receipt_conceptual_entry(
            shape,
            pages,
            page,
            conceptual_index,
            output_entry,
        )?;
    }
    let digest = raw_store_tree_page_digest(RawStoreTreeKind::Receipt, output)?;
    output[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_encode_receipt_conceptual_entry(
    shape: &RawStoreReceiptCowShape<'_>,
    pages: &[RawStoreReceiptAuthoringPage],
    page: RawStoreReceiptAuthoringPage,
    conceptual_index: usize,
    output: &mut [u8],
) -> Result<(), RawStoreFormatError> {
    if page.source_path_index == u8::MAX {
        if page.child_count == 0 {
            if page.level != 0 || conceptual_index != 0 || output.len() != 104 {
                return Err(RawStoreFormatError::InvalidPagePayload);
            }
            raw_store_encode_terminal_receipt(shape, output);
            return Ok(());
        }
        if page.level == 0 || output.len() != 80 {
            return Err(RawStoreFormatError::InvalidPagePayload);
        }
        return raw_store_encode_receipt_child(
            pages,
            usize::from(page.child_start)
                .checked_add(conceptual_index)
                .ok_or(RawStoreFormatError::InvalidPagePayload)?,
            output,
        );
    }

    let source = RawStoreTreePageView::parse(
        shape
            .path
            .pages
            .get(page.source_path_index as usize)
            .ok_or(RawStoreFormatError::TreeLookupOutOfOrder)?
            .as_slice(),
        shape.fresh_mutation().committed_capacity_bytes(),
    )?;
    if source.kind() != RawStoreTreeKind::Receipt || source.level() != page.level {
        return Err(RawStoreFormatError::TreeLookupOutOfOrder);
    }
    let replacement_index = usize::from(page.replacement_index);
    if page.level == 0 {
        if output.len() != 104 {
            return Err(RawStoreFormatError::InvalidPagePayload);
        }
        if shape.path.replaces_existing {
            if conceptual_index >= source.entry_count() as usize {
                return Err(RawStoreFormatError::InvalidPagePayload);
            }
            if conceptual_index == replacement_index {
                raw_store_encode_terminal_receipt(shape, output);
            } else {
                output.copy_from_slice(source.entry(conceptual_index));
            }
        } else if conceptual_index == replacement_index {
            raw_store_encode_terminal_receipt(shape, output);
        } else {
            let source_index = if conceptual_index < replacement_index {
                conceptual_index
            } else {
                conceptual_index
                    .checked_sub(1)
                    .ok_or(RawStoreFormatError::InvalidPagePayload)?
            };
            if source_index >= source.entry_count() as usize {
                return Err(RawStoreFormatError::InvalidPagePayload);
            }
            output.copy_from_slice(source.entry(source_index));
        }
        return Ok(());
    }

    if output.len() != 80 || replacement_index >= source.entry_count() as usize {
        return Err(RawStoreFormatError::InvalidPagePayload);
    }
    let child_count = usize::from(page.child_count);
    if conceptual_index < replacement_index {
        output.copy_from_slice(source.entry(conceptual_index));
    } else if conceptual_index < replacement_index + child_count {
        raw_store_encode_receipt_child(
            pages,
            usize::from(page.child_start) + conceptual_index - replacement_index,
            output,
        )?;
    } else {
        let source_index = conceptual_index
            .checked_sub(child_count)
            .and_then(|index| index.checked_add(1))
            .ok_or(RawStoreFormatError::InvalidPagePayload)?;
        if source_index >= source.entry_count() as usize {
            return Err(RawStoreFormatError::InvalidPagePayload);
        }
        output.copy_from_slice(source.entry(source_index));
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_encode_receipt_child(
    pages: &[RawStoreReceiptAuthoringPage],
    child_index: usize,
    output: &mut [u8],
) -> Result<(), RawStoreFormatError> {
    let child = *pages
        .get(child_index)
        .ok_or(RawStoreFormatError::InvalidPagePayload)?;
    if output.len() != 80 || digest_is_zero(&child.digest) {
        return Err(RawStoreFormatError::InvalidPageDigest);
    }
    output[..40].copy_from_slice(&child.maximum_key);
    put_u64(output, 40, child.offset);
    output[48..80].copy_from_slice(&child.digest);
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_encode_terminal_receipt(shape: &RawStoreReceiptCowShape<'_>, output: &mut [u8]) {
    let intent = shape.fresh_mutation().intent();
    put_u64(output, 0, intent.domain().raw());
    put_u64(output, 8, intent.operation_id());
    output[40..72].copy_from_slice(&intent.request_digest());
    put_u16(output, 72, intent.operation() as u16);
    put_u32(output, 76, shape.provider_status());
    put_u64(output, 80, shape.result0());
    put_u64(output, 88, shape.result1());
    put_u64(output, 96, shape.proposed_anchor_generation());
}

#[cfg(feature = "raw-store-format")]
fn raw_store_terminal_receipt_key(shape: &RawStoreReceiptCowShape<'_>) -> [u8; 40] {
    let intent = shape.fresh_mutation().intent();
    let mut key = [0u8; 40];
    put_u64(&mut key, 0, intent.domain().raw());
    put_u64(&mut key, 8, intent.operation_id());
    key
}

/// Durable admission result for one canonical business mutation request.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
pub enum RawStoreMutationAdmission<'path> {
    Fresh(RawStoreReceiptCowPath<'path>),
    Replay(RawStoreWalkedReceiptEntry),
    Stale,
}

#[cfg(all(feature = "raw-store-format", test))]
impl RawStoreMutationAdmission<'static> {
    pub(crate) fn fresh_for_test(
        intent: RawStoreObjectPutIntent,
        anchor_generation: u64,
    ) -> Option<Self> {
        if !raw_store_fresh_operation_id_is_valid(
            intent.mutation_intent().operation_id(),
            anchor_generation,
        ) {
            return None;
        }
        Some(Self::Fresh(RawStoreReceiptCowPath {
            fresh: RawStoreFreshMutation {
                store_id: intent.mutation_intent().store_id(),
                anchor_generation,
                committed_capacity_bytes: RAW_STORE_MINIMUM_CAPACITY_BYTES,
                receipt_root: RawStoreRootPair::EMPTY,
                intent: intent.mutation_intent(),
            },
            pages: &[],
            target_entry_index: 0,
            replaces_existing: false,
        }))
    }
}

/// Receipt-gated admission for opening one volatile ObjectPut stream.
///
/// Fresh intentionally carries no Receipt COW path: a stream may span generations, so Commit must
/// re-admit against the then-current owner. The Begin-only producer scrubs its authenticated path
/// before returning this fact.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreObjectPutBeginAdmission {
    Fresh(RawStoreFreshObjectPutStream),
    Replay(RawStoreWalkedReceiptEntry),
    Stale,
}

/// Exact Fresh fact that may open provider-private staging, but cannot author a Receipt or write
/// any store page.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreFreshObjectPutStream {
    fresh: RawStoreFreshMutation,
    intent: RawStoreObjectPutIntent,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreFreshObjectPutStream {
    pub const fn fresh_mutation(self) -> RawStoreFreshMutation {
        self.fresh
    }

    pub const fn intent(self) -> RawStoreObjectPutIntent {
        self.intent
    }

    #[cfg(test)]
    pub(crate) fn for_test(
        intent: RawStoreObjectPutIntent,
        anchor_generation: u64,
    ) -> Option<Self> {
        if !raw_store_fresh_operation_id_is_valid(
            intent.mutation_intent().operation_id(),
            anchor_generation,
        ) {
            return None;
        }
        Some(Self {
            fresh: RawStoreFreshMutation {
                store_id: intent.mutation_intent().store_id(),
                anchor_generation,
                committed_capacity_bytes: RAW_STORE_MINIMUM_CAPACITY_BYTES,
                receipt_root: RawStoreRootPair::EMPTY,
                intent: intent.mutation_intent(),
            },
            intent,
        })
    }
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RawStoreMutationAdmissionState {
    Fresh(RawStoreFreshMutation),
    Replay(RawStoreWalkedReceiptEntry),
    Stale,
}

/// Authenticated lookup of one domain's latest terminal Receipt.
///
/// Construction is restricted to `RawStoreAdmittedGeneration`, which supplies the exact closed
/// current Receipt tree. The same descent copies the exact root-to-leaf COW source into bounded
/// caller-owned scratch, avoiding a second lookup or a caller-supplied insertion position. The
/// result is still authority-free; a service-local in-flight gate must separately serialize a
/// Fresh mutation before any Buffer or block effect.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreMutationAdmissionVerifier<'path> {
    anchor_generation: u64,
    committed_capacity_bytes: u64,
    root: RawStoreRootPair,
    intent: RawStoreMutationIntent,
    pending: Option<RawStoreTreePageExpectation>,
    path_scratch: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    path_page_count: usize,
    target_entry_index: u16,
    replaces_existing: bool,
    finished: bool,
    admission: Option<RawStoreMutationAdmissionState>,
}

#[cfg(feature = "raw-store-format")]
impl<'path> RawStoreMutationAdmissionVerifier<'path> {
    fn new(
        anchor: RawStoreAnchor,
        receipt_tree: Option<RawStoreTreeClosure>,
        intent: RawStoreMutationIntent,
        path_scratch: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    ) -> Result<Self, RawStoreFormatError> {
        if path_scratch.len() < RAW_STORE_TREE_PATH_MAX_PAGES {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }
        for page in path_scratch.iter_mut() {
            page.fill(0);
        }
        let root = RawStoreRootPair {
            offset: anchor.receipt_root_offset,
            digest: anchor.receipt_root_digest,
        };
        if !raw_store_operation_id_is_classifiable(intent.operation_id(), anchor.anchor_generation)
        {
            return Err(RawStoreFormatError::InvalidGeneration);
        }
        if intent.store_id() != anchor.store_id
            || !matches!(
                anchor.session_state,
                RawStoreSessionState::Open | RawStoreSessionState::RecoveredOpen
            )
        {
            return Err(RawStoreFormatError::InvalidTransaction);
        }
        let (pending, finished, admission) = if root.is_empty() {
            if receipt_tree.is_some() {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            require_fresh_operation_id(intent.operation_id(), anchor.anchor_generation)?;
            (
                None,
                true,
                Some(RawStoreMutationAdmissionState::Fresh(
                    RawStoreFreshMutation {
                        store_id: anchor.store_id,
                        anchor_generation: anchor.anchor_generation,
                        committed_capacity_bytes: anchor.committed_capacity_bytes,
                        receipt_root: root,
                        intent,
                    },
                )),
            )
        } else {
            let tree = receipt_tree.ok_or(RawStoreFormatError::InvalidRoot)?;
            if tree.kind() != RawStoreTreeKind::Receipt
                || tree.root_offset() != root.offset()
                || tree.root_digest() != root.digest()
                || !offset_digest_pair_is_valid(
                    root.offset(),
                    root.digest(),
                    anchor.committed_capacity_bytes,
                    false,
                )
            {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            (
                Some(RawStoreTreePageExpectation {
                    offset: root.offset(),
                    digest: root.digest(),
                    expected_level: 0,
                    has_expected_level: false,
                    lower: [0; 40],
                    has_lower: false,
                    upper: [0; 40],
                    has_upper: false,
                }),
                false,
                None,
            )
        };
        Ok(Self {
            anchor_generation: anchor.anchor_generation,
            committed_capacity_bytes: anchor.committed_capacity_bytes,
            root,
            intent,
            pending,
            path_scratch,
            path_page_count: 0,
            target_entry_index: 0,
            replaces_existing: false,
            finished,
            admission,
        })
    }

    pub fn next_request(&self) -> Result<Option<RawStoreTreePageRequest>, RawStoreFormatError> {
        if self.finished {
            return Ok(None);
        }
        self.pending
            .map(|expected| {
                Some(RawStoreTreePageRequest {
                    offset: expected.offset,
                    digest: expected.digest,
                })
            })
            .ok_or(RawStoreFormatError::TreeLookupWrongState)
    }

    pub fn consume(&mut self, page: &[u8]) -> Result<(), RawStoreFormatError> {
        if self.finished {
            return Err(RawStoreFormatError::TreeLookupWrongState);
        }
        let expected = self
            .pending
            .ok_or(RawStoreFormatError::TreeLookupWrongState)?;
        let view = RawStoreTreePageView::parse(page, self.committed_capacity_bytes)?;
        if view.kind() != RawStoreTreeKind::Receipt
            || view.self_offset() != expected.offset
            || !constant_time_eq::constant_time_eq_32(&view.page_digest(), &expected.digest)
            || expected.has_expected_level && view.level() != expected.expected_level
        {
            return Err(RawStoreFormatError::TreeLookupOutOfOrder);
        }

        let first_key: [u8; 40] = view.entry(0)[..40]
            .try_into()
            .expect("validated entry has a complete key");
        let last_key: [u8; 40] = view.entry(view.entry_count() as usize - 1)[..40]
            .try_into()
            .expect("validated entry has a complete key");
        if expected.has_lower
            && compare_tree_keys(RawStoreTreeKind::Receipt, &first_key, &expected.lower)
                != core::cmp::Ordering::Greater
            || expected.has_upper && last_key != expected.upper
        {
            return Err(RawStoreFormatError::TreeWalkRange);
        }
        if self.path_page_count >= self.path_scratch.len()
            || self.path_page_count == 0 && usize::from(view.level()) + 1 > self.path_scratch.len()
        {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }

        let lower = raw_store_receipt_domain_bound(self.intent.domain(), false);
        let lower_bound_index = (0..view.entry_count() as usize).find(|index| {
            compare_tree_keys(RawStoreTreeKind::Receipt, view.entry(*index), &lower)
                != core::cmp::Ordering::Less
        });
        if view.level() != 0 {
            let child_index = lower_bound_index.unwrap_or(view.entry_count() as usize - 1);
            let entry = view.entry(child_index);
            let (has_lower, child_lower) = if child_index == 0 {
                (expected.has_lower, expected.lower)
            } else {
                (
                    true,
                    view.entry(child_index - 1)[..40]
                        .try_into()
                        .expect("validated entry has a complete key"),
                )
            };
            let child_upper: [u8; 40] = entry[..40]
                .try_into()
                .expect("validated entry has a complete key");
            self.path_scratch[self.path_page_count].copy_from_slice(page);
            self.path_page_count += 1;
            self.pending = Some(RawStoreTreePageExpectation {
                offset: read_u64(entry, 40),
                digest: read_array(entry, 48),
                expected_level: view.level() - 1,
                has_expected_level: true,
                lower: child_lower,
                has_lower,
                upper: child_upper,
                has_upper: true,
            });
            return Ok(());
        }

        let target_entry_index = lower_bound_index.unwrap_or(view.entry_count() as usize);
        let (admission, replaces_existing) = if target_entry_index < view.entry_count() as usize
            && read_u64(view.entry(target_entry_index), 0) == self.intent.domain().raw()
        {
            let entry = view.entry(target_entry_index);
            let receipt = RawStoreWalkedReceiptEntry {
                root: self.root,
                domain_id: read_u64(entry, 0),
                operation_id: read_u64(entry, 8),
                request_digest: read_array(entry, 40),
                operation: RawStoreTransactionOperation::from_raw(read_u16(entry, 72))?,
                provider_status: read_u32(entry, 76),
                result0: read_u64(entry, 80),
                result1: read_u64(entry, 88),
                anchor_generation: read_u64(entry, 96),
            };
            if receipt.anchor_generation() > self.anchor_generation {
                return Err(RawStoreFormatError::InvalidGeneration);
            }
            match receipt.operation_id().cmp(&self.intent.operation_id()) {
                core::cmp::Ordering::Less => (
                    RawStoreMutationAdmissionState::Fresh(self.fresh_mutation()?),
                    true,
                ),
                core::cmp::Ordering::Greater => (RawStoreMutationAdmissionState::Stale, false),
                core::cmp::Ordering::Equal
                    if receipt.operation() == self.intent.operation()
                        && constant_time_eq::constant_time_eq_32(
                            &receipt.request_digest(),
                            &self.intent.request_digest(),
                        ) =>
                {
                    (RawStoreMutationAdmissionState::Replay(receipt), false)
                }
                core::cmp::Ordering::Equal => (RawStoreMutationAdmissionState::Stale, false),
            }
        } else {
            (
                RawStoreMutationAdmissionState::Fresh(self.fresh_mutation()?),
                false,
            )
        };
        self.path_scratch[self.path_page_count].copy_from_slice(page);
        self.path_page_count += 1;
        self.target_entry_index = target_entry_index as u16;
        self.replaces_existing = replaces_existing;
        self.close(admission);
        Ok(())
    }

    pub fn finish(self) -> Result<RawStoreMutationAdmission<'path>, RawStoreFormatError> {
        if !self.finished || self.pending.is_some() {
            return Err(RawStoreFormatError::TreeLookupWrongState);
        }
        match self
            .admission
            .ok_or(RawStoreFormatError::TreeLookupWrongState)?
        {
            RawStoreMutationAdmissionState::Fresh(fresh) => {
                let page_count = self.path_page_count;
                let pages = &self.path_scratch[..page_count];
                Ok(RawStoreMutationAdmission::Fresh(RawStoreReceiptCowPath {
                    fresh,
                    pages,
                    target_entry_index: self.target_entry_index,
                    replaces_existing: self.replaces_existing,
                }))
            }
            RawStoreMutationAdmissionState::Replay(receipt) => {
                for page in self.path_scratch[..self.path_page_count].iter_mut() {
                    page.fill(0);
                }
                Ok(RawStoreMutationAdmission::Replay(receipt))
            }
            RawStoreMutationAdmissionState::Stale => {
                for page in self.path_scratch[..self.path_page_count].iter_mut() {
                    page.fill(0);
                }
                Ok(RawStoreMutationAdmission::Stale)
            }
        }
    }

    /// Finish the Begin-time high-water check without retaining a COW path across IPC calls.
    /// Commit must run the ordinary admission again and keep that later path for its generation.
    pub fn finish_object_put_begin(
        self,
        intent: RawStoreObjectPutIntent,
    ) -> Result<RawStoreObjectPutBeginAdmission, RawStoreFormatError> {
        if self.intent != intent.mutation_intent() || !self.finished || self.pending.is_some() {
            self.path_scratch.fill([0; RAW_STORE_PAGE_BYTES]);
            return Err(RawStoreFormatError::InvalidTransaction);
        }
        let Some(state) = self.admission else {
            self.path_scratch.fill([0; RAW_STORE_PAGE_BYTES]);
            return Err(RawStoreFormatError::TreeLookupWrongState);
        };
        let admission = match state {
            RawStoreMutationAdmissionState::Fresh(fresh) => {
                RawStoreObjectPutBeginAdmission::Fresh(RawStoreFreshObjectPutStream {
                    fresh,
                    intent,
                })
            }
            RawStoreMutationAdmissionState::Replay(receipt) => {
                RawStoreObjectPutBeginAdmission::Replay(receipt)
            }
            RawStoreMutationAdmissionState::Stale => RawStoreObjectPutBeginAdmission::Stale,
        };
        self.path_scratch.fill([0; RAW_STORE_PAGE_BYTES]);
        Ok(admission)
    }

    fn close(&mut self, admission: RawStoreMutationAdmissionState) {
        self.pending = None;
        self.finished = true;
        self.admission = Some(admission);
    }

    fn fresh_mutation(&self) -> Result<RawStoreFreshMutation, RawStoreFormatError> {
        require_fresh_operation_id(self.intent.operation_id(), self.anchor_generation)?;
        Ok(RawStoreFreshMutation {
            store_id: self.intent.store_id(),
            anchor_generation: self.anchor_generation,
            committed_capacity_bytes: self.committed_capacity_bytes,
            receipt_root: self.root,
            intent: self.intent,
        })
    }
}

#[cfg(feature = "raw-store-format")]
fn raw_store_receipt_domain_bound(domain: RawStoreDomainId, upper: bool) -> [u8; 40] {
    let mut key = [0u8; 40];
    put_u64(&mut key, 0, domain.raw());
    put_u64(&mut key, 8, if upper { u64::MAX } else { 1 });
    key
}

/// Authenticated outcome of matching one fresh RefCAS request against the current Ref root.
///
/// NotFound and Conflict retain no path bytes. Only `Ready` can continue into desired-object
/// authorization and COW planning.
#[cfg(feature = "raw-store-format")]
#[derive(PartialEq, Eq)]
pub enum RawStoreRefCasMatch<'path> {
    Ready(RawStoreRefCowPath<'path>),
    NotFound,
    Conflict,
}

/// Exact current Ref root-to-leaf source for one semantically matched RefCAS.
///
/// This value has not yet proved that a nonzero desired object is held by the same domain. The
/// only transition to an authorable source is `authorize_desired`, which binds both the internal
/// claim and current Object entry.
#[cfg(feature = "raw-store-format")]
#[derive(PartialEq, Eq)]
pub struct RawStoreRefCowPath<'path> {
    relation: RawStoreRefRelationClosure,
    intent: RawStoreRefCasIntent,
    pages: &'path [[u8; RAW_STORE_PAGE_BYTES]],
    target_entry_index: u16,
    replaces_existing: bool,
}

#[cfg(feature = "raw-store-format")]
impl<'path> RawStoreRefCowPath<'path> {
    pub const fn relation(&self) -> RawStoreRefRelationClosure {
        self.relation
    }

    pub const fn intent(&self) -> RawStoreRefCasIntent {
        self.intent
    }

    pub const fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub const fn target_entry_index(&self) -> usize {
        self.target_entry_index as usize
    }

    pub const fn replaces_existing(&self) -> bool {
        self.replaces_existing
    }

    pub fn deletes_existing(&self) -> bool {
        self.replaces_existing && digest_is_zero(&self.intent.desired_object_id())
    }

    pub const fn proposed_anchor_generation(&self) -> u64 {
        self.relation.anchor_generation() + 1
    }

    pub fn authorize_desired(
        self,
        claim: Option<RawStoreWalkedRefEntry>,
        object: Option<RawStoreWalkedObjectEntry>,
    ) -> Result<RawStoreAuthorizedRefCowPath<'path>, RawStoreFormatError> {
        let desired = self.intent.desired_object_id();
        if digest_is_zero(&desired) {
            if claim.is_some() || object.is_some() {
                return Err(RawStoreFormatError::InvalidEntryValue);
            }
            return Ok(RawStoreAuthorizedRefCowPath { path: self });
        }

        let claim = claim.ok_or(RawStoreFormatError::TreeLookupNotFound)?;
        let object = object.ok_or(RawStoreFormatError::TreeLookupNotFound)?;
        if self.relation.ref_root().is_empty()
            || self.relation.object_root().is_empty()
            || claim.root() != self.relation.ref_root()
            || claim.domain_id() != self.intent.domain().claim_tree_domain_raw()
            || claim.ref_key() != desired
            || claim.object_id() != desired
            || claim.ref_sequence() != 1
            || object.root() != self.relation.object_root()
            || object.object_id() != desired
        {
            return Err(RawStoreFormatError::InvalidEntryValue);
        }
        Ok(RawStoreAuthorizedRefCowPath { path: self })
    }
}

#[cfg(feature = "raw-store-format")]
impl core::fmt::Debug for RawStoreRefCowPath<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("RawStoreRefCowPath")
            .field("relation", &self.relation)
            .field("intent", &self.intent)
            .field("page_count", &self.pages.len())
            .field("target_entry_index", &self.target_entry_index)
            .field("replaces_existing", &self.replaces_existing)
            .finish()
    }
}

/// RefCAS COW source after exact desired-object authorization.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
pub struct RawStoreAuthorizedRefCowPath<'path> {
    path: RawStoreRefCowPath<'path>,
}

#[cfg(feature = "raw-store-format")]
impl<'path> RawStoreAuthorizedRefCowPath<'path> {
    pub const fn path(&self) -> &RawStoreRefCowPath<'_> {
        &self.path
    }

    pub const fn proposed_anchor_generation(&self) -> u64 {
        self.path.proposed_anchor_generation()
    }

    pub const fn new_ref_sequence(&self) -> u64 {
        self.path.proposed_anchor_generation()
    }

    pub fn plan_shape(self) -> Result<RawStoreRefCowShape<'path>, RawStoreFormatError> {
        RawStoreRefCowShape::new(RawStoreAuthorizedRefCowSource::RefCas(self))
    }
}

/// Exact current Object root-to-leaf insertion source for an ObjectId proven absent from the
/// admitted generation.
#[cfg(feature = "raw-store-format")]
#[derive(PartialEq, Eq)]
pub struct RawStoreObjectPutObjectInsertPath<'path> {
    relation: RawStoreRefRelationClosure,
    intent: RawStoreObjectPutIntent,
    pages: &'path [[u8; RAW_STORE_PAGE_BYTES]],
    target_entry_index: u16,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectPutObjectInsertPath<'_> {
    pub const fn relation(&self) -> RawStoreRefRelationClosure {
        self.relation
    }

    pub const fn intent(&self) -> RawStoreObjectPutIntent {
        self.intent
    }

    pub const fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub const fn target_entry_index(&self) -> usize {
        self.target_entry_index as usize
    }
}

#[cfg(feature = "raw-store-format")]
impl core::fmt::Debug for RawStoreObjectPutObjectInsertPath<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("RawStoreObjectPutObjectInsertPath")
            .field("relation", &self.relation)
            .field("intent", &self.intent)
            .field("page_count", &self.pages.len())
            .field("target_entry_index", &self.target_entry_index)
            .finish()
    }
}

/// Exact current Ref root-to-leaf insertion source for an ObjectPut whose immutable Object is
/// already present and whose domain-local internal claim is authentically absent.
#[cfg(feature = "raw-store-format")]
#[derive(PartialEq, Eq)]
pub struct RawStoreObjectPutClaimInsertPath<'path> {
    relation: RawStoreRefRelationClosure,
    intent: RawStoreObjectPutIntent,
    pages: &'path [[u8; RAW_STORE_PAGE_BYTES]],
    target_entry_index: u16,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectPutClaimInsertPath<'_> {
    pub const fn relation(&self) -> RawStoreRefRelationClosure {
        self.relation
    }

    pub const fn intent(&self) -> RawStoreObjectPutIntent {
        self.intent
    }

    pub const fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub const fn target_entry_index(&self) -> usize {
        self.target_entry_index as usize
    }
}

#[cfg(feature = "raw-store-format")]
impl core::fmt::Debug for RawStoreObjectPutClaimInsertPath<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("RawStoreObjectPutClaimInsertPath")
            .field("relation", &self.relation)
            .field("intent", &self.intent)
            .field("page_count", &self.pages.len())
            .field("target_entry_index", &self.target_entry_index)
            .finish()
    }
}

/// Fully authorized new-Object source.
///
/// Unlike either deduplicated state, this value retains the exact verified staging pages because
/// the later record author must write those bytes. The independent Object and claim absence paths
/// are both bound to the same immutable intent and admitted relation.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
pub struct RawStoreAuthorizedObjectPutNew<'pages, 'object_path, 'claim_path> {
    payload: RawStoreVerifiedObjectPutPayload<'pages>,
    object_path: RawStoreObjectPutObjectInsertPath<'object_path>,
    claim_path: RawStoreObjectPutClaimInsertPath<'claim_path>,
    record_charge: u64,
    new_global_charged_bytes: u64,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreAuthorizedObjectPutNew<'_, '_, '_> {
    pub const fn intent(&self) -> RawStoreObjectPutIntent {
        self.payload.intent
    }

    pub const fn object_path_page_count(&self) -> usize {
        self.object_path.pages.len()
    }

    pub const fn claim_path_page_count(&self) -> usize {
        self.claim_path.pages.len()
    }

    pub const fn payload_page_count(&self) -> usize {
        self.payload.pages.len()
    }

    pub fn payload_page(&self, index: usize) -> Option<&[u8; RAW_STORE_PAGE_BYTES]> {
        self.payload.pages.get(index)
    }

    pub const fn record_charge(&self) -> u64 {
        self.record_charge
    }

    pub const fn new_global_charged_bytes(&self) -> u64 {
        self.new_global_charged_bytes
    }

    pub const fn relation(&self) -> RawStoreRefRelationClosure {
        self.object_path.relation
    }
}

/// Deterministic single-segment layout of one newly authorized immutable Object record.
///
/// The layout owns the exact staged payload and both authenticated absence paths. It is not yet a
/// durable generation: the later Object/Ref COW planner must consume it together with the same
/// Receipt layout. If the current segment tail cannot contain the whole record, placement advances
/// to data page 1 of the next segment and leaves the unused tail unclaimed.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
pub struct RawStoreObjectPutNewRecordLayout<'pages, 'object_path, 'claim_path> {
    source: RawStoreAuthorizedObjectPutNew<'pages, 'object_path, 'claim_path>,
    header_offset: u64,
    segment_generation: u64,
    created_anchor_generation: u64,
    header_digest: [u8; 32],
    next_allocation_cursor: u64,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectPutNewRecordLayout<'_, '_, '_> {
    pub const fn header_offset(&self) -> u64 {
        self.header_offset
    }

    pub const fn segment_generation(&self) -> u64 {
        self.segment_generation
    }

    pub const fn created_anchor_generation(&self) -> u64 {
        self.created_anchor_generation
    }

    pub const fn page_count(&self) -> usize {
        self.source.payload.record_page_count()
    }

    pub const fn next_allocation_cursor(&self) -> u64 {
        self.next_allocation_cursor
    }

    pub const fn record_closure(&self) -> RawStoreObjectClosure {
        RawStoreObjectClosure {
            header_offset: self.header_offset,
            header_digest: self.header_digest,
            segment_generation: self.segment_generation,
            object_id: self.source.payload.object_id(),
            payload_bytes: self.source.payload.payload_bytes(),
            payload_page_count: self.source.payload.payload_page_count() as u32,
            created_anchor_generation: self.created_anchor_generation,
        }
    }

    pub fn render_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        let offset = self
            .header_offset
            .checked_add(
                u64::try_from(ordinal)
                    .ok()
                    .and_then(|ordinal| ordinal.checked_mul(RAW_STORE_PAGE_BYTES as u64))
                    .ok_or(RawStoreFormatError::CapacityOverflow)?,
            )
            .ok_or(RawStoreFormatError::CapacityOverflow)?;
        if ordinal == 0 {
            encode_raw_store_object_put_new_header(
                &self.source,
                self.header_offset,
                self.segment_generation,
                self.created_anchor_generation,
                output,
            )?;
            let view = RawStoreObjectHeaderView::parse(
                output,
                self.source.relation().committed_capacity_bytes(),
            )?;
            if view.self_offset() != self.header_offset
                || view.segment_generation() != self.segment_generation
                || view.created_anchor_generation() != self.created_anchor_generation
                || !constant_time_eq::constant_time_eq_32(&view.page_digest(), &self.header_digest)
            {
                return Err(RawStoreFormatError::InvalidPageDigest);
            }
            return Ok(RawStoreAuthoredPage {
                offset,
                kind: RawStorePageKind::ObjectHeader,
                digest: self.header_digest,
            });
        }

        let payload_index = ordinal - 1;
        let payload = self
            .source
            .payload
            .payload_page(payload_index)
            .ok_or(RawStoreFormatError::InvalidWriteSet)?;
        output.copy_from_slice(payload);
        let digest = raw_store_object_payload_page_digest(output)?;
        if self.source.payload.payload_page_digest(payload_index) != Some(digest) {
            return Err(RawStoreFormatError::InvalidPageDigest);
        }
        Ok(RawStoreAuthoredPage {
            offset,
            kind: RawStorePageKind::ObjectPayload,
            digest,
        })
    }
}

#[cfg(feature = "raw-store-format")]
impl<'pages, 'object_path, 'claim_path>
    RawStoreObjectPutNewRecordLayout<'pages, 'object_path, 'claim_path>
{
    pub fn plan_object_cow_shape(
        self,
    ) -> Result<
        RawStoreObjectPutNewObjectCowShape<'pages, 'object_path, 'claim_path>,
        RawStoreFormatError,
    > {
        RawStoreObjectPutNewObjectCowShape::new(self)
    }
}

/// Placement-free canonical insertion shape for the Object index of one new immutable record.
///
/// It owns the record layout, and therefore the dual-absence authority and staged payload. Object
/// entries are immutable: this shape has no replacement or deletion disposition.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
pub struct RawStoreObjectPutNewObjectCowShape<'pages, 'object_path, 'claim_path> {
    record: RawStoreObjectPutNewRecordLayout<'pages, 'object_path, 'claim_path>,
    split_levels: u16,
    authored_page_count: u8,
    proposed_root_level: u8,
}

#[cfg(feature = "raw-store-format")]
impl<'pages, 'object_path, 'claim_path>
    RawStoreObjectPutNewObjectCowShape<'pages, 'object_path, 'claim_path>
{
    fn new(
        record: RawStoreObjectPutNewRecordLayout<'pages, 'object_path, 'claim_path>,
    ) -> Result<Self, RawStoreFormatError> {
        let source = &record.source;
        let relation = source.relation();
        let path = source.object_path.pages;
        let target_index = source.object_path.target_entry_index as usize;
        let target = raw_store_object_tree_key(source.intent().expected_object_id());
        let proposed_generation = relation
            .anchor_generation()
            .checked_add(1)
            .filter(|generation| *generation != u64::MAX)
            .ok_or(RawStoreFormatError::InvalidGeneration)?;
        if proposed_generation != record.created_anchor_generation
            || path.len() > RAW_STORE_TREE_PATH_MAX_PAGES
        {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }

        let mut split_levels = 0u16;
        let mut authored_page_count = 1usize;
        let proposed_root_level = if path.is_empty() {
            if !relation.object_root().is_empty() || target_index != 0 {
                return Err(RawStoreFormatError::TreeLookupWrongState);
            }
            0
        } else {
            if relation.object_root().is_empty() {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            let root = RawStoreTreePageView::parse(
                path.first().ok_or(RawStoreFormatError::InvalidRoot)?,
                relation.committed_capacity_bytes(),
            )?;
            if root.kind() != RawStoreTreeKind::Object
                || root.self_offset() != relation.object_root().offset()
                || !constant_time_eq::constant_time_eq_32(
                    &root.page_digest(),
                    &relation.object_root().digest(),
                )
                || usize::from(root.level()) + 1 != path.len()
            {
                return Err(RawStoreFormatError::TreeLookupOutOfOrder);
            }
            let leaf = RawStoreTreePageView::parse(
                path.last().ok_or(RawStoreFormatError::InvalidRoot)?,
                relation.committed_capacity_bytes(),
            )?;
            let leaf_entries = leaf.entry_count() as usize;
            let lower_bound = (0..leaf_entries)
                .find(|index| {
                    compare_tree_keys(RawStoreTreeKind::Object, leaf.entry(*index), &target)
                        != core::cmp::Ordering::Less
                })
                .unwrap_or(leaf_entries);
            if leaf.kind() != RawStoreTreeKind::Object
                || leaf.level() != 0
                || lower_bound != target_index
                || target_index < leaf_entries
                    && compare_tree_keys(
                        RawStoreTreeKind::Object,
                        leaf.entry(target_index),
                        &target,
                    ) == core::cmp::Ordering::Equal
            {
                return Err(RawStoreFormatError::TreeLookupOutOfOrder);
            }
            let mut split = leaf_entries
                .checked_add(1)
                .is_none_or(|entries| entries > RAW_STORE_OBJECT_LEAF_MAX_ENTRIES);
            if split {
                split_levels |= 1;
                authored_page_count = 2;
            }
            for (distance, page) in path[..path.len() - 1].iter().rev().enumerate() {
                let parent =
                    RawStoreTreePageView::parse(page, relation.committed_capacity_bytes())?;
                let child = RawStoreTreePageView::parse(
                    &path[path.len() - 1 - distance],
                    relation.committed_capacity_bytes(),
                )?;
                let replacement_index = raw_store_object_child_index(parent, &target)?;
                let child_entry = parent.entry(replacement_index);
                if parent.kind() != RawStoreTreeKind::Object
                    || parent.level() == 0
                    || child.level().checked_add(1) != Some(parent.level())
                    || read_u64(child_entry, 40) != child.self_offset()
                    || !constant_time_eq::constant_time_eq_32(
                        &read_array(child_entry, 48),
                        &child.page_digest(),
                    )
                {
                    return Err(RawStoreFormatError::TreeLookupOutOfOrder);
                }
                split = (parent.entry_count() as usize)
                    .checked_add(usize::from(split))
                    .is_none_or(|entries| entries > RAW_STORE_TREE_INTERNAL_MAX_ENTRIES);
                if split {
                    split_levels |= 1u16 << (distance + 1);
                    authored_page_count = authored_page_count
                        .checked_add(2)
                        .ok_or(RawStoreFormatError::CapacityOverflow)?;
                } else {
                    authored_page_count = authored_page_count
                        .checked_add(1)
                        .ok_or(RawStoreFormatError::CapacityOverflow)?;
                }
            }
            if split {
                if root.level() == RAW_STORE_MAX_TREE_LEVEL {
                    return Err(RawStoreFormatError::InvalidPageLevel);
                }
                authored_page_count = authored_page_count
                    .checked_add(1)
                    .ok_or(RawStoreFormatError::CapacityOverflow)?;
                root.level() + 1
            } else {
                root.level()
            }
        };
        if authored_page_count > RAW_STORE_OBJECT_COW_MAX_AUTHORED_PAGES {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }
        Ok(Self {
            record,
            split_levels,
            authored_page_count: authored_page_count as u8,
            proposed_root_level,
        })
    }

    pub const fn authored_page_count(&self) -> usize {
        self.authored_page_count as usize
    }

    pub const fn proposed_root_level(&self) -> u8 {
        self.proposed_root_level
    }

    pub const fn level_splits(&self, distance_from_leaf: usize) -> bool {
        distance_from_leaf < RAW_STORE_TREE_PATH_MAX_PAGES
            && self.split_levels & (1u16 << distance_from_leaf) != 0
    }
}

/// Deterministic Object-index path-copy placed after the complete immutable record.
///
/// The layout still owns the record layout and all original authority. It can render record and
/// Object pages, but only a later composite New generation may expose them as one write set.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
pub struct RawStoreObjectPutNewObjectCowLayout<'pages, 'object_path, 'claim_path, 'object_pages> {
    shape: RawStoreObjectPutNewObjectCowShape<'pages, 'object_path, 'claim_path>,
    pages: &'object_pages [RawStoreObjectAuthoringPage],
    next_allocation_cursor: u64,
    root: RawStoreRootPair,
    closure: RawStoreTreeClosure,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectPutNewObjectCowLayout<'_, '_, '_, '_> {
    pub const fn record_page_count(&self) -> usize {
        self.shape.record.page_count()
    }

    pub const fn object_page_count(&self) -> usize {
        self.pages.len()
    }

    pub const fn object_root(&self) -> RawStoreRootPair {
        self.root
    }

    pub const fn tree_closure(&self) -> RawStoreTreeClosure {
        self.closure
    }

    pub const fn record_closure(&self) -> RawStoreObjectClosure {
        self.shape.record.record_closure()
    }

    pub const fn next_allocation_cursor(&self) -> u64 {
        self.next_allocation_cursor
    }

    pub fn render_record_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        self.shape.record.render_page(ordinal, output)
    }

    pub fn render_object_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        let expected = *self
            .pages
            .get(ordinal)
            .ok_or(RawStoreFormatError::InvalidWriteSet)?;
        encode_raw_store_object_put_new_cow_page(&self.shape, self.pages, ordinal, output)?;
        let view = RawStoreTreePageView::parse(
            output,
            self.shape
                .record
                .source
                .relation()
                .committed_capacity_bytes(),
        )?;
        if view.kind() != RawStoreTreeKind::Object
            || view.level() != expected.level
            || view.self_offset() != expected.offset
            || view.segment_generation() != expected.segment_generation
            || !constant_time_eq::constant_time_eq_32(&view.page_digest(), &expected.digest)
            || view.entry(0)[..40] != expected.minimum_key
            || view.entry(view.entry_count() as usize - 1)[..40] != expected.maximum_key
        {
            return Err(RawStoreFormatError::InvalidPageDigest);
        }
        Ok(RawStoreAuthoredPage {
            offset: expected.offset,
            kind: RawStorePageKind::ObjectTree,
            digest: expected.digest,
        })
    }
}

#[cfg(feature = "raw-store-format")]
impl<'pages, 'object_path, 'claim_path, 'object_pages>
    RawStoreObjectPutNewObjectCowLayout<'pages, 'object_path, 'claim_path, 'object_pages>
{
    /// Consume the Object layout into the one composite shape that may author the matching
    /// domain-local claim. The claim proof never leaves this owner independently.
    pub fn plan_ref_cow_shape(
        self,
    ) -> Result<
        RawStoreObjectPutNewRefCowShape<'pages, 'object_path, 'claim_path, 'object_pages>,
        RawStoreFormatError,
    > {
        let source = &self.shape.record.source;
        let view = RawStoreObjectPutNewClaimInsertView {
            relation: source.relation(),
            intent: source.intent(),
            pages: source.claim_path.pages,
            target_entry_index: source.claim_path.target_entry_index,
            new_global_charged_bytes: source.new_global_charged_bytes,
        };
        let reference =
            RawStoreRefCowShape::new(RawStoreAuthorizedRefCowSource::ObjectPutNew(view))?;
        Ok(RawStoreObjectPutNewRefCowShape {
            object: self,
            reference,
        })
    }
}

/// Placement-free composite Object+claim shape for one genuinely new ObjectPut.
///
/// It is the first public owner that contains both authenticated absence paths after Object
/// authoring. The internal Ref projection cannot be extracted or reused with another Object.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
pub struct RawStoreObjectPutNewRefCowShape<'pages, 'object_path, 'claim_path, 'object_pages> {
    object: RawStoreObjectPutNewObjectCowLayout<'pages, 'object_path, 'claim_path, 'object_pages>,
    reference: RawStoreRefCowShape<'claim_path>,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectPutNewRefCowShape<'_, '_, '_, '_> {
    pub const fn record_page_count(&self) -> usize {
        self.object.record_page_count()
    }

    pub const fn object_page_count(&self) -> usize {
        self.object.object_page_count()
    }

    pub const fn ref_page_count(&self) -> usize {
        self.reference.authored_page_count()
    }

    pub const fn ref_root_disposition(&self) -> RawStoreRefCowRootDisposition {
        self.reference.root_disposition()
    }
}

/// Authority-free physical Object+claim layout in canonical Receipt -> record -> Object -> Ref
/// order. It still grants no Block Write or generation-publication authority.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
pub struct RawStoreObjectPutNewRefCowLayout<
    'pages,
    'object_path,
    'claim_path,
    'object_pages,
    'ref_pages,
> {
    shape: RawStoreObjectPutNewRefCowShape<'pages, 'object_path, 'claim_path, 'object_pages>,
    ref_pages: &'ref_pages [RawStoreRefAuthoringPage],
    next_allocation_cursor: u64,
    ref_root: RawStoreRootPair,
    ref_closure: RawStoreTreeClosure,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectPutNewRefCowLayout<'_, '_, '_, '_, '_> {
    pub const fn record_page_count(&self) -> usize {
        self.shape.object.record_page_count()
    }

    pub const fn object_page_count(&self) -> usize {
        self.shape.object.object_page_count()
    }

    pub const fn ref_page_count(&self) -> usize {
        self.ref_pages.len()
    }

    pub const fn object_root(&self) -> RawStoreRootPair {
        self.shape.object.object_root()
    }

    pub const fn object_tree_closure(&self) -> RawStoreTreeClosure {
        self.shape.object.tree_closure()
    }

    pub const fn record_closure(&self) -> RawStoreObjectClosure {
        self.shape.object.record_closure()
    }

    pub const fn ref_root(&self) -> RawStoreRootPair {
        self.ref_root
    }

    pub const fn ref_tree_closure(&self) -> RawStoreTreeClosure {
        self.ref_closure
    }

    pub const fn next_allocation_cursor(&self) -> u64 {
        self.next_allocation_cursor
    }

    pub fn render_record_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        self.shape.object.render_record_page(ordinal, output)
    }

    pub fn render_object_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        self.shape.object.render_object_page(ordinal, output)
    }

    pub fn render_ref_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        raw_store_render_ref_cow_page(&self.shape.reference, self.ref_pages, ordinal, output)
    }

    fn generation_tree_input(&self) -> RawStoreBusinessGenerationTreeInput<'_> {
        let record = &self.shape.object.shape.record;
        RawStoreBusinessGenerationTreeInput {
            object_record: Some(RawStoreGenerationObjectRecord {
                header_offset: record.header_offset,
                header_digest: record.header_digest,
                payload_pages: record.source.payload.pages,
            }),
            object_pages: self.shape.object.pages,
            object_replaced_pages: record.source.object_path.pages,
            proposed_object_root: Some(self.shape.object.root),
            proposed_object_closure: Some(self.shape.object.closure),
            object_record_add: 1,
            ref_pages: self.ref_pages,
            ref_replaced_pages: self.shape.reference.source.pages(),
            proposed_ref_root: Some(self.ref_root),
            proposed_ref_closure: Some(Some(self.ref_closure)),
            ref_entry_deltas: Some(self.shape.reference.source.entry_class_deltas()),
            proposed_logical_charge: Some(
                self.shape
                    .reference
                    .source
                    .proposed_global_logical_charged_bytes(),
            ),
            start_cursor: self.next_allocation_cursor,
        }
    }
}

#[cfg(feature = "raw-store-format")]
impl<'scratch> RawStoreAdmittedGeneration<'scratch> {
    pub fn layout_object_put_new_ref_cow<
        'pages,
        'object_path,
        'claim_path,
        'object_pages,
        'ref_pages,
    >(
        &self,
        receipt: &RawStoreReceiptCowLayout<'_, '_>,
        shape: RawStoreObjectPutNewRefCowShape<'pages, 'object_path, 'claim_path, 'object_pages>,
        page_scratch: &'ref_pages mut [RawStoreRefAuthoringPage],
    ) -> Result<
        RawStoreObjectPutNewRefCowLayout<
            'pages,
            'object_path,
            'claim_path,
            'object_pages,
            'ref_pages,
        >,
        RawStoreFormatError,
    > {
        page_scratch.fill(RawStoreRefAuthoringPage::EMPTY);
        if let Err(error) =
            raw_store_validate_object_put_new_object_cow_layout(self, receipt, &shape.object)
        {
            page_scratch.fill(RawStoreRefAuthoringPage::EMPTY);
            return Err(error);
        }
        let preceding_offset = shape.object.pages.last().map(|page| page.offset);
        match build_raw_store_ref_cow_metadata(
            self,
            receipt,
            &shape.reference,
            None,
            shape.object.next_allocation_cursor(),
            preceding_offset,
            page_scratch,
        ) {
            Ok((page_count, next_allocation_cursor, ref_root, Some(ref_closure))) => {
                Ok(RawStoreObjectPutNewRefCowLayout {
                    shape,
                    ref_pages: &page_scratch[..page_count],
                    next_allocation_cursor,
                    ref_root,
                    ref_closure,
                })
            }
            Ok((_, _, _, None)) => {
                page_scratch.fill(RawStoreRefAuthoringPage::EMPTY);
                Err(RawStoreFormatError::InvalidRoot)
            }
            Err(error) => {
                page_scratch.fill(RawStoreRefAuthoringPage::EMPTY);
                Err(error)
            }
        }
    }
}

/// ObjectPut claim insertion after staged bytes and the complete immutable Object record have
/// been joined to the authenticated claim-absence path.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
pub struct RawStoreAuthorizedObjectPutClaimInsert<'path> {
    path: RawStoreObjectPutClaimInsertPath<'path>,
    object: RawStoreWalkedObjectEntry,
    record: RawStoreObjectClosure,
    record_charge: u64,
    new_global_charged_bytes: u64,
}

/// Private Ref-author projection of a New ObjectPut.
///
/// The projection is never returned on its own: it exists only inside the composite shape that
/// still owns the immutable record and Object COW layout. This lets the common Ref COW algorithm
/// consume the authenticated claim-absence path without splitting authority at the public API.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
struct RawStoreObjectPutNewClaimInsertView<'path> {
    relation: RawStoreRefRelationClosure,
    intent: RawStoreObjectPutIntent,
    pages: &'path [[u8; RAW_STORE_PAGE_BYTES]],
    target_entry_index: u16,
    new_global_charged_bytes: u64,
}

#[cfg(feature = "raw-store-format")]
impl<'path> RawStoreAuthorizedObjectPutClaimInsert<'path> {
    pub const fn intent(&self) -> RawStoreObjectPutIntent {
        self.path.intent
    }

    pub const fn object(&self) -> RawStoreWalkedObjectEntry {
        self.object
    }

    pub const fn record(&self) -> RawStoreObjectClosure {
        self.record
    }

    pub const fn record_charge(&self) -> u64 {
        self.record_charge
    }

    pub const fn new_global_charged_bytes(&self) -> u64 {
        self.new_global_charged_bytes
    }

    pub fn plan_shape(self) -> Result<RawStoreRefCowShape<'path>, RawStoreFormatError> {
        RawStoreRefCowShape::new(RawStoreAuthorizedRefCowSource::ObjectPutClaimInsert(self))
    }
}

/// One fully authorized source for changing the Ref tree.
///
/// RefCAS, claim-creating ObjectPut and ObjectRelease deliberately share the path-copy algorithm,
/// but keep distinct authorization proofs. This private sum type is the only point where those
/// proofs converge; it exposes semantic edit facts to the COW author without erasing which proof
/// established them.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
enum RawStoreAuthorizedRefCowSource<'path> {
    RefCas(RawStoreAuthorizedRefCowPath<'path>),
    ObjectPutClaimInsert(RawStoreAuthorizedObjectPutClaimInsert<'path>),
    ObjectPutNew(RawStoreObjectPutNewClaimInsertView<'path>),
    ObjectRelease(RawStoreAuthorizedObjectReleasePath<'path>),
}

#[cfg(feature = "raw-store-format")]
impl<'path> RawStoreAuthorizedRefCowSource<'path> {
    const fn relation(&self) -> RawStoreRefRelationClosure {
        match self {
            Self::RefCas(source) => source.path.relation,
            Self::ObjectPutClaimInsert(source) => source.path.relation,
            Self::ObjectPutNew(source) => source.relation,
            Self::ObjectRelease(source) => source.path.relation,
        }
    }

    const fn mutation_intent(&self) -> RawStoreMutationIntent {
        match self {
            Self::RefCas(source) => source.path.intent.mutation_intent(),
            Self::ObjectPutClaimInsert(source) => source.path.intent.mutation_intent(),
            Self::ObjectPutNew(source) => source.intent.mutation_intent(),
            Self::ObjectRelease(source) => source.path.intent.mutation_intent(),
        }
    }

    fn tree_key(&self) -> [u8; 40] {
        match self {
            Self::RefCas(source) => source.path.intent.tree_key(),
            Self::ObjectPutClaimInsert(source) => source.path.intent.claim_tree_key(),
            Self::ObjectPutNew(source) => source.intent.claim_tree_key(),
            Self::ObjectRelease(source) => source.path.intent.claim_tree_key(),
        }
    }

    const fn pages(&self) -> &'path [[u8; RAW_STORE_PAGE_BYTES]] {
        match self {
            Self::RefCas(source) => source.path.pages,
            Self::ObjectPutClaimInsert(source) => source.path.pages,
            Self::ObjectPutNew(source) => source.pages,
            Self::ObjectRelease(source) => source.path.pages,
        }
    }

    const fn target_entry_index(&self) -> usize {
        match self {
            Self::RefCas(source) => source.path.target_entry_index as usize,
            Self::ObjectPutClaimInsert(source) => source.path.target_entry_index as usize,
            Self::ObjectPutNew(source) => source.target_entry_index as usize,
            Self::ObjectRelease(source) => source.path.target_entry_index as usize,
        }
    }

    const fn replaces_existing(&self) -> bool {
        match self {
            Self::RefCas(source) => source.path.replaces_existing,
            Self::ObjectPutClaimInsert(_) | Self::ObjectPutNew(_) => false,
            Self::ObjectRelease(_) => true,
        }
    }

    fn deletes_existing(&self) -> bool {
        match self {
            Self::RefCas(source) => source.path.deletes_existing(),
            Self::ObjectPutClaimInsert(_) | Self::ObjectPutNew(_) => false,
            Self::ObjectRelease(_) => true,
        }
    }

    const fn expected_object_id(&self) -> [u8; 32] {
        match self {
            Self::RefCas(source) => source.path.intent.expected_object_id(),
            Self::ObjectPutClaimInsert(source) => source.path.intent.expected_object_id(),
            Self::ObjectPutNew(source) => source.intent.expected_object_id(),
            Self::ObjectRelease(source) => source.path.intent.object_id(),
        }
    }

    const fn expected_ref_sequence(&self) -> u64 {
        match self {
            Self::RefCas(source) => source.path.intent.expected_ref_sequence(),
            Self::ObjectPutClaimInsert(_) | Self::ObjectPutNew(_) => 0,
            Self::ObjectRelease(_) => 1,
        }
    }

    const fn proposed_anchor_generation(&self) -> u64 {
        self.relation().anchor_generation() + 1
    }

    fn proposed_ref(&self) -> Option<([u8; 40], [u8; 32], u64)> {
        match self {
            Self::RefCas(source) if !source.path.deletes_existing() => Some((
                source.path.intent.tree_key(),
                source.path.intent.desired_object_id(),
                source.new_ref_sequence(),
            )),
            Self::ObjectPutClaimInsert(source) => Some((
                source.path.intent.claim_tree_key(),
                source.path.intent.expected_object_id(),
                1,
            )),
            Self::ObjectPutNew(source) => Some((
                source.intent.claim_tree_key(),
                source.intent.expected_object_id(),
                1,
            )),
            Self::RefCas(_) | Self::ObjectRelease(_) => None,
        }
    }

    const fn terminal(&self) -> RawStoreMutationTerminal {
        match self {
            Self::RefCas(_) => RawStoreMutationTerminal::RefCompareExchange,
            Self::ObjectPutClaimInsert(_) => RawStoreMutationTerminal::ObjectPutDeduplicated,
            Self::ObjectPutNew(_) => RawStoreMutationTerminal::ObjectPutNew,
            Self::ObjectRelease(source) => RawStoreMutationTerminal::ObjectRelease {
                domain_charged_bytes: source.new_domain_charged_bytes,
            },
        }
    }

    const fn proposed_global_logical_charged_bytes(&self) -> u64 {
        match self {
            Self::RefCas(source) => source.path.relation.logical_charged_bytes(),
            Self::ObjectPutClaimInsert(source) => source.new_global_charged_bytes,
            Self::ObjectPutNew(source) => source.new_global_charged_bytes,
            Self::ObjectRelease(source) => source.new_global_charged_bytes,
        }
    }

    fn entry_class_deltas(&self) -> (u64, u64, u64, u64, u64, u64) {
        match self {
            Self::RefCas(source) => {
                let add = (!source.path.replaces_existing) as u64;
                let remove = source.path.deletes_existing() as u64;
                (add, remove, add, remove, 0, 0)
            }
            Self::ObjectPutClaimInsert(_) | Self::ObjectPutNew(_) => (1, 0, 0, 0, 1, 0),
            Self::ObjectRelease(_) => (0, 1, 0, 0, 0, 1),
        }
    }
}

/// Canonical final-root treatment for one Ref path-copy.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawStoreRefCowRootDisposition {
    Empty,
    Replaced,
    Collapsed,
    Split,
}

/// Placement-free canonical Ref COW shape.
///
/// Two bits per original path level record the number of newly authored pages at that level.
/// Empty propagation and root collapse therefore allocate no synthetic empty or unary root page;
/// the root disposition disambiguates those cases.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
pub struct RawStoreRefCowShape<'path> {
    source: RawStoreAuthorizedRefCowSource<'path>,
    level_output_counts: u16,
    authored_page_count: u8,
    proposed_root_level: u8,
    root_disposition: RawStoreRefCowRootDisposition,
}

#[cfg(feature = "raw-store-format")]
impl<'path> RawStoreRefCowShape<'path> {
    fn new(
        source: RawStoreAuthorizedRefCowSource<'path>,
    ) -> Result<RawStoreRefCowShape<'path>, RawStoreFormatError> {
        let relation = source.relation();
        let pages = source.pages();
        let proposed_generation = relation
            .anchor_generation()
            .checked_add(1)
            .filter(|generation| *generation != u64::MAX)
            .ok_or(RawStoreFormatError::InvalidGeneration)?;
        if proposed_generation != source.proposed_anchor_generation()
            || pages.len() > RAW_STORE_TREE_PATH_MAX_PAGES
        {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }

        if pages.is_empty() {
            let proposed_ref = source.proposed_ref();
            if !relation.ref_root().is_empty()
                || source.target_entry_index() != 0
                || source.replaces_existing()
                || proposed_ref.is_none_or(|(_, object_id, _)| digest_is_zero(&object_id))
            {
                return Err(RawStoreFormatError::TreeLookupWrongState);
            }
            return Ok(Self {
                source,
                level_output_counts: 1,
                authored_page_count: 1,
                proposed_root_level: 0,
                root_disposition: RawStoreRefCowRootDisposition::Replaced,
            });
        }

        if relation.ref_root().is_empty() {
            return Err(RawStoreFormatError::InvalidRoot);
        }
        let root =
            RawStoreTreePageView::parse(pages[0].as_slice(), relation.committed_capacity_bytes())?;
        if root.kind() != RawStoreTreeKind::Ref
            || root.self_offset() != relation.ref_root().offset()
            || !constant_time_eq::constant_time_eq_32(
                &root.page_digest(),
                &relation.ref_root().digest(),
            )
            || usize::from(root.level()) + 1 != pages.len()
        {
            return Err(RawStoreFormatError::TreeLookupOutOfOrder);
        }

        let target = source.tree_key();
        let mut level_output_counts = 0u16;
        let mut authored_page_count = 0usize;
        let mut child_output_count = 0usize;
        let mut root_disposition = RawStoreRefCowRootDisposition::Empty;
        let mut proposed_root_level = u8::MAX;

        for distance_from_leaf in 0..pages.len() {
            let source_index = pages.len() - 1 - distance_from_leaf;
            let page = RawStoreTreePageView::parse(
                pages[source_index].as_slice(),
                relation.committed_capacity_bytes(),
            )?;
            if page.kind() != RawStoreTreeKind::Ref || page.level() as usize != distance_from_leaf {
                return Err(RawStoreFormatError::TreeLookupOutOfOrder);
            }

            let total_entries = if distance_from_leaf == 0 {
                let entry_count = page.entry_count() as usize;
                if source.target_entry_index() > entry_count {
                    return Err(RawStoreFormatError::TreeLookupOutOfOrder);
                }
                let exact = source.target_entry_index() != entry_count
                    && compare_tree_keys(
                        RawStoreTreeKind::Ref,
                        page.entry(source.target_entry_index()),
                        &target,
                    ) == core::cmp::Ordering::Equal;
                if exact != source.replaces_existing() {
                    return Err(RawStoreFormatError::TreeLookupOutOfOrder);
                }
                if exact {
                    let entry = page.entry(source.target_entry_index());
                    if !constant_time_eq::constant_time_eq_32(
                        &read_array(entry, 40),
                        &source.expected_object_id(),
                    ) || read_u64(entry, 72) != source.expected_ref_sequence()
                    {
                        return Err(RawStoreFormatError::TreeLookupOutOfOrder);
                    }
                }
                if source.deletes_existing() {
                    entry_count
                        .checked_sub(1)
                        .ok_or(RawStoreFormatError::InvalidPageEntryCount)?
                } else {
                    entry_count
                        .checked_add(usize::from(!source.replaces_existing()))
                        .ok_or(RawStoreFormatError::CapacityOverflow)?
                }
            } else {
                let child = RawStoreTreePageView::parse(
                    pages[source_index + 1].as_slice(),
                    relation.committed_capacity_bytes(),
                )?;
                let replacement_index = raw_store_ref_child_index(page, &target)?;
                let child_entry = page.entry(replacement_index);
                if child.level().checked_add(1) != Some(page.level())
                    || read_u64(child_entry, 40) != child.self_offset()
                    || !constant_time_eq::constant_time_eq_32(
                        &read_array(child_entry, 48),
                        &child.page_digest(),
                    )
                {
                    return Err(RawStoreFormatError::TreeLookupOutOfOrder);
                }
                (page.entry_count() as usize)
                    .checked_sub(1)
                    .and_then(|count| count.checked_add(child_output_count))
                    .ok_or(RawStoreFormatError::CapacityOverflow)?
            };

            let is_root = source_index == 0;
            let max_entries = if page.level() == 0 {
                RAW_STORE_REF_LEAF_MAX_ENTRIES
            } else {
                RAW_STORE_TREE_INTERNAL_MAX_ENTRIES
            };
            let output_count = if total_entries == 0 {
                0
            } else if total_entries > max_entries {
                2
            } else {
                1
            };
            if output_count > 2 {
                return Err(RawStoreFormatError::InvalidPageEntryCount);
            }

            if is_root {
                match (total_entries, page.level(), output_count) {
                    (0, _, _) => {
                        root_disposition = RawStoreRefCowRootDisposition::Empty;
                    }
                    (1, level, 1) if level != 0 => {
                        root_disposition = RawStoreRefCowRootDisposition::Collapsed;
                        proposed_root_level = level - 1;
                    }
                    (_, level, 2) => {
                        if level == RAW_STORE_MAX_TREE_LEVEL {
                            return Err(RawStoreFormatError::InvalidPageLevel);
                        }
                        raw_store_set_ref_level_output_count(
                            &mut level_output_counts,
                            distance_from_leaf,
                            2,
                        )?;
                        authored_page_count = authored_page_count
                            .checked_add(3)
                            .ok_or(RawStoreFormatError::CapacityOverflow)?;
                        root_disposition = RawStoreRefCowRootDisposition::Split;
                        proposed_root_level = level + 1;
                    }
                    (_, level, 1) => {
                        raw_store_set_ref_level_output_count(
                            &mut level_output_counts,
                            distance_from_leaf,
                            1,
                        )?;
                        authored_page_count = authored_page_count
                            .checked_add(1)
                            .ok_or(RawStoreFormatError::CapacityOverflow)?;
                        root_disposition = RawStoreRefCowRootDisposition::Replaced;
                        proposed_root_level = level;
                    }
                    _ => return Err(RawStoreFormatError::InvalidPageEntryCount),
                }
            } else {
                raw_store_set_ref_level_output_count(
                    &mut level_output_counts,
                    distance_from_leaf,
                    output_count,
                )?;
                authored_page_count = authored_page_count
                    .checked_add(output_count)
                    .ok_or(RawStoreFormatError::CapacityOverflow)?;
            }
            child_output_count = output_count;
        }

        if authored_page_count > RAW_STORE_REF_COW_MAX_AUTHORED_PAGES
            || root_disposition == RawStoreRefCowRootDisposition::Empty
                && proposed_root_level != u8::MAX
            || root_disposition != RawStoreRefCowRootDisposition::Empty
                && proposed_root_level == u8::MAX
        {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }
        Ok(Self {
            source,
            level_output_counts,
            authored_page_count: authored_page_count as u8,
            proposed_root_level,
            root_disposition,
        })
    }

    pub const fn authored_page_count(&self) -> usize {
        self.authored_page_count as usize
    }

    pub const fn root_disposition(&self) -> RawStoreRefCowRootDisposition {
        self.root_disposition
    }

    pub const fn proposed_root_level(&self) -> Option<u8> {
        if self.proposed_root_level == u8::MAX {
            None
        } else {
            Some(self.proposed_root_level)
        }
    }

    pub const fn level_output_page_count(&self, distance_from_leaf: usize) -> usize {
        if distance_from_leaf >= RAW_STORE_TREE_PATH_MAX_PAGES {
            0
        } else {
            ((self.level_output_counts >> (distance_from_leaf * 2)) & 0x3) as usize
        }
    }

    /// Begin the extra authenticated descent needed only when deletion removes the current
    /// global-left leaf and the next surviving subtree was not part of the mutation path.
    ///
    /// Parent separator keys prove a child's maximum, never its minimum. A later layout must use
    /// this verifier's fact to derive the proposed tree closure instead of guessing `first_key`.
    pub fn begin_left_boundary_verification(
        &self,
    ) -> Result<Option<RawStoreRefLeftBoundaryVerifier>, RawStoreFormatError> {
        let Some((subtree, expected_level)) = raw_store_ref_left_boundary_requirement(self)? else {
            return Ok(None);
        };
        Ok(Some(RawStoreRefLeftBoundaryVerifier::new(
            self.source.relation(),
            subtree,
            expected_level,
        )?))
    }
}

/// Authenticated first-key fact for the untouched subtree that becomes globally leftmost after a
/// Ref deletion. Private fields keep callers from supplying an arbitrary closure boundary; later
/// layout still rebinds every identity to the exact COW shape.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreRefLeftBoundaryFact {
    store_id: [u8; 32],
    anchor_generation: u64,
    ref_root: RawStoreRootPair,
    subtree: RawStoreRootPair,
    subtree_level: u8,
    first_key: [u8; 40],
}

#[cfg(feature = "raw-store-format")]
impl RawStoreRefLeftBoundaryFact {
    pub const fn first_key(self) -> [u8; 40] {
        self.first_key
    }
}

/// Bounded leftmost descent beneath one sibling pair already authenticated by the Ref COW path.
/// It is a proof reader only: it retains no page bytes and grants no mutation or placement
/// authority.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreRefLeftBoundaryVerifier {
    relation: RawStoreRefRelationClosure,
    subtree: RawStoreRootPair,
    pending: Option<RawStoreTreePageRequest>,
    expected_level: u8,
    subtree_level: u8,
    finished: bool,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreRefLeftBoundaryVerifier {
    fn new(
        relation: RawStoreRefRelationClosure,
        subtree: RawStoreRootPair,
        expected_level: u8,
    ) -> Result<Self, RawStoreFormatError> {
        if relation.ref_root().is_empty()
            || subtree.is_empty()
            || expected_level > RAW_STORE_MAX_TREE_LEVEL
            || !offset_digest_pair_is_valid(
                subtree.offset(),
                subtree.digest(),
                relation.committed_capacity_bytes(),
                false,
            )
        {
            return Err(RawStoreFormatError::InvalidRoot);
        }
        Ok(Self {
            relation,
            subtree,
            pending: Some(RawStoreTreePageRequest {
                offset: subtree.offset(),
                digest: subtree.digest(),
            }),
            expected_level,
            subtree_level: expected_level,
            finished: false,
        })
    }

    pub fn next_request(&self) -> Result<Option<RawStoreTreePageRequest>, RawStoreFormatError> {
        if self.finished {
            return Ok(None);
        }
        self.pending
            .map(Some)
            .ok_or(RawStoreFormatError::TreeLookupWrongState)
    }

    pub fn consume(
        &mut self,
        page: &[u8],
    ) -> Result<Option<RawStoreRefLeftBoundaryFact>, RawStoreFormatError> {
        if self.finished {
            return Err(RawStoreFormatError::TreeLookupWrongState);
        }
        let expected = self
            .pending
            .ok_or(RawStoreFormatError::TreeLookupWrongState)?;
        let view = RawStoreTreePageView::parse(page, self.relation.committed_capacity_bytes())?;
        if view.kind() != RawStoreTreeKind::Ref
            || view.level() != self.expected_level
            || view.self_offset() != expected.offset()
            || !constant_time_eq::constant_time_eq_32(&view.page_digest(), &expected.digest())
        {
            return Err(RawStoreFormatError::TreeLookupOutOfOrder);
        }
        if view.level() != 0 {
            let child = view.entry(0);
            self.pending = Some(RawStoreTreePageRequest {
                offset: read_u64(child, 40),
                digest: read_array(child, 48),
            });
            self.expected_level -= 1;
            return Ok(None);
        }

        let first_key: [u8; 40] = view.entry(0)[..40]
            .try_into()
            .map_err(|_| RawStoreFormatError::InvalidEntryKey)?;
        self.pending = None;
        self.finished = true;
        Ok(Some(RawStoreRefLeftBoundaryFact {
            store_id: self.relation.store_id(),
            anchor_generation: self.relation.anchor_generation(),
            ref_root: self.relation.ref_root(),
            subtree: self.subtree,
            subtree_level: self.subtree_level,
            first_key,
        }))
    }
}

#[cfg(feature = "raw-store-format")]
fn raw_store_ref_left_boundary_requirement(
    shape: &RawStoreRefCowShape<'_>,
) -> Result<Option<(RawStoreRootPair, u8)>, RawStoreFormatError> {
    let source = &shape.source;
    let path = source.pages();
    if !source.deletes_existing() || shape.level_output_page_count(0) != 0 || path.len() < 2 {
        return Ok(None);
    }
    let target = source.tree_key();
    for distance_from_leaf in 1..path.len() {
        let source_index = path.len() - 1 - distance_from_leaf;
        let parent = RawStoreTreePageView::parse(
            path[source_index].as_slice(),
            source.relation().committed_capacity_bytes(),
        )?;
        let replacement_index = raw_store_ref_child_index(parent, &target)?;
        if replacement_index != 0 {
            return Ok(None);
        }
        if parent.entry_count() > 1 {
            let sibling = parent.entry(1);
            return Ok(Some((
                RawStoreRootPair {
                    offset: read_u64(sibling, 40),
                    digest: read_array(sibling, 48),
                },
                parent.level() - 1,
            )));
        }
    }
    Ok(None)
}

/// Deterministic, authority-free physical layout of one Ref path-copy.
///
/// Receipt pages are the canonical first business-tree pages of every mutation generation. This
/// layout therefore accepts the already-derived Receipt layout rather than a caller-selected
/// start offset. Empty-tree and root-collapse outcomes may author zero Ref pages while still
/// producing an exact proposed root and closure.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreRefCowLayout<'path, 'plan> {
    shape: RawStoreRefCowShape<'path>,
    pages: &'plan [RawStoreRefAuthoringPage],
    next_allocation_cursor: u64,
    root: RawStoreRootPair,
    closure: Option<RawStoreTreeClosure>,
}

#[cfg(feature = "raw-store-format")]
impl<'scratch> RawStoreAdmittedGeneration<'scratch> {
    pub fn layout_ref_cow_after_receipt<'path, 'plan>(
        &self,
        receipt: &RawStoreReceiptCowLayout<'_, '_>,
        shape: RawStoreRefCowShape<'path>,
        left_boundary: Option<RawStoreRefLeftBoundaryFact>,
        page_scratch: &'plan mut [RawStoreRefAuthoringPage],
    ) -> Result<RawStoreRefCowLayout<'path, 'plan>, RawStoreFormatError> {
        page_scratch.fill(RawStoreRefAuthoringPage::EMPTY);
        match build_raw_store_ref_cow_metadata(
            self,
            receipt,
            &shape,
            left_boundary,
            receipt.next_allocation_cursor(),
            receipt.pages.last().map(|page| page.offset),
            page_scratch,
        ) {
            Ok((page_count, next_allocation_cursor, root, closure)) => Ok(RawStoreRefCowLayout {
                shape,
                pages: &page_scratch[..page_count],
                next_allocation_cursor,
                root,
                closure,
            }),
            Err(error) => {
                page_scratch.fill(RawStoreRefAuthoringPage::EMPTY);
                Err(error)
            }
        }
    }
}

#[cfg(feature = "raw-store-format")]
impl RawStoreRefCowLayout<'_, '_> {
    pub const fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub const fn ref_root(&self) -> RawStoreRootPair {
        self.root
    }

    pub const fn next_allocation_cursor(&self) -> u64 {
        self.next_allocation_cursor
    }

    pub const fn tree_closure(&self) -> Option<RawStoreTreeClosure> {
        self.closure
    }

    pub fn render_page(
        &self,
        ordinal: usize,
        output: &mut [u8; RAW_STORE_PAGE_BYTES],
    ) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
        raw_store_render_ref_cow_page(&self.shape, self.pages, ordinal, output)
    }
}

#[cfg(feature = "raw-store-format")]
fn raw_store_render_ref_cow_page(
    shape: &RawStoreRefCowShape<'_>,
    pages: &[RawStoreRefAuthoringPage],
    ordinal: usize,
    output: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<RawStoreAuthoredPage, RawStoreFormatError> {
    let expected = *pages
        .get(ordinal)
        .ok_or(RawStoreFormatError::InvalidWriteSet)?;
    encode_raw_store_ref_cow_page(shape, pages, ordinal, output)?;
    let view =
        RawStoreTreePageView::parse(output, shape.source.relation().committed_capacity_bytes())?;
    if view.kind() != RawStoreTreeKind::Ref
        || view.level() != expected.level
        || view.self_offset() != expected.offset
        || view.segment_generation() != expected.segment_generation
        || !constant_time_eq::constant_time_eq_32(&view.page_digest(), &expected.digest)
        || view.entry(0)[..40] != expected.minimum_key
        || view.entry(view.entry_count() as usize - 1)[..40] != expected.maximum_key
    {
        return Err(RawStoreFormatError::InvalidPageDigest);
    }
    Ok(RawStoreAuthoredPage {
        offset: expected.offset,
        kind: RawStorePageKind::RefTree,
        digest: expected.digest,
    })
}

#[cfg(feature = "raw-store-format")]
fn build_raw_store_ref_cow_metadata(
    admitted: &RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    shape: &RawStoreRefCowShape<'_>,
    left_boundary: Option<RawStoreRefLeftBoundaryFact>,
    start_allocation_cursor: u64,
    preceding_offset: Option<u64>,
    page_scratch: &mut [RawStoreRefAuthoringPage],
) -> Result<(usize, u64, RawStoreRootPair, Option<RawStoreTreeClosure>), RawStoreFormatError> {
    let mut authored = [0u8; RAW_STORE_PAGE_BYTES];
    raw_store_validate_receipt_cow_layout(admitted, receipt, &mut authored)?;
    let anchor = admitted.anchor();
    let source = &shape.source;
    let relation = source.relation();
    let intent = source.mutation_intent();
    let target = source.tree_key();
    let ref_index = raw_store_tree_index(RawStoreTreeKind::Ref);
    let current_ref = admitted.physical.current_trees[ref_index];
    let anchor_ref = raw_store_anchor_root(anchor, RawStoreTreeKind::Ref);
    if relation.store_id() != anchor.store_id
        || relation.anchor_generation() != anchor.anchor_generation
        || relation.committed_capacity_bytes() != anchor.committed_capacity_bytes
        || relation.ref_root() != anchor_ref
        || current_ref.kind != RawStoreTreeKind::Ref
        || current_ref.root != anchor_ref
        || !current_ref.closed
        || receipt.terminal() != source.terminal()
        || receipt.fresh_mutation().intent() != intent
        || receipt.shape.proposed_anchor_generation() != shape.source.proposed_anchor_generation()
    {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }

    let boundary_requirement = raw_store_ref_left_boundary_requirement(shape)?;
    match (boundary_requirement, left_boundary) {
        (None, None) => {}
        (Some((subtree, subtree_level)), Some(fact))
            if fact.store_id == relation.store_id()
                && fact.anchor_generation == relation.anchor_generation()
                && fact.ref_root == relation.ref_root()
                && fact.subtree == subtree
                && fact.subtree_level == subtree_level
                && compare_tree_keys(RawStoreTreeKind::Ref, &fact.first_key, &target)
                    == core::cmp::Ordering::Greater => {}
        _ => return Err(RawStoreFormatError::TreeLookupOutOfOrder),
    }

    let authored_page_count = shape.authored_page_count();
    if page_scratch.len() < authored_page_count {
        return Err(RawStoreFormatError::AllocationScratchMismatch);
    }
    let pages = &mut page_scratch[..authored_page_count];
    let mut cursor = start_allocation_cursor;
    for ordinal in 0..pages.len() {
        let (offset, next) = raw_store_allocate_data_page(cursor, anchor.committed_capacity_bytes)?;
        let segment_generation = raw_store_validate_ref_page_placement(
            &admitted.physical,
            preceding_offset,
            &pages[..ordinal],
            offset,
        )?;
        pages[ordinal].offset = offset;
        pages[ordinal].segment_generation = segment_generation;
        cursor = next;
    }

    let path = source.pages();
    let path_page_count = path.len();
    let mut next_page = 0usize;
    let (mut child_start, mut child_count) = if path_page_count == 0 {
        let output = raw_store_define_ref_level(pages, &mut next_page, 0, u8::MAX, 0, 0, 0, 1, 1)?;
        raw_store_finalize_ref_level(shape, pages, output.0, output.1, &mut authored)?;
        output
    } else {
        let leaf_path_index = path_page_count - 1;
        let leaf = RawStoreTreePageView::parse(
            path[leaf_path_index].as_slice(),
            anchor.committed_capacity_bytes,
        )?;
        let leaf_total = if source.deletes_existing() {
            (leaf.entry_count() as usize)
                .checked_sub(1)
                .ok_or(RawStoreFormatError::InvalidPageEntryCount)?
        } else {
            (leaf.entry_count() as usize)
                .checked_add(usize::from(!source.replaces_existing()))
                .ok_or(RawStoreFormatError::CapacityOverflow)?
        };
        let output_count = shape.level_output_page_count(0);
        if output_count == 0 {
            (0, 0)
        } else {
            let output = raw_store_define_ref_level(
                pages,
                &mut next_page,
                0,
                u8::try_from(leaf_path_index).map_err(|_| RawStoreFormatError::TreeWalkCapacity)?,
                source.target_entry_index() as u16,
                0,
                0,
                leaf_total,
                output_count,
            )?;
            raw_store_finalize_ref_level(shape, pages, output.0, output.1, &mut authored)?;
            output
        }
    };

    let mut collapsed_root_input = None;
    for distance_from_leaf in 1..path_page_count {
        let source_path_index = path_page_count - 1 - distance_from_leaf;
        let parent = RawStoreTreePageView::parse(
            path[source_path_index].as_slice(),
            anchor.committed_capacity_bytes,
        )?;
        let replacement_index = raw_store_ref_child_index(parent, &target)?;
        let total = (parent.entry_count() as usize)
            .checked_sub(1)
            .and_then(|count| count.checked_add(child_count))
            .ok_or(RawStoreFormatError::CapacityOverflow)?;
        let output_count = shape.level_output_page_count(distance_from_leaf);
        if source_path_index == 0
            && shape.root_disposition == RawStoreRefCowRootDisposition::Collapsed
        {
            if total != 1 || output_count != 0 {
                return Err(RawStoreFormatError::InvalidPageEntryCount);
            }
            collapsed_root_input = Some((replacement_index, child_start, child_count));
        }
        if output_count == 0 {
            child_start = 0;
            child_count = 0;
        } else {
            let output = raw_store_define_ref_level(
                pages,
                &mut next_page,
                parent.level(),
                u8::try_from(source_path_index)
                    .map_err(|_| RawStoreFormatError::TreeWalkCapacity)?,
                replacement_index as u16,
                child_start,
                child_count,
                total,
                output_count,
            )?;
            raw_store_finalize_ref_level(shape, pages, output.0, output.1, &mut authored)?;
            child_start = output.0;
            child_count = output.1;
        }
    }

    if shape.root_disposition == RawStoreRefCowRootDisposition::Split {
        if child_count != 2 {
            return Err(RawStoreFormatError::InvalidPageEntryCount);
        }
        let output = raw_store_define_ref_level(
            pages,
            &mut next_page,
            shape
                .proposed_root_level()
                .ok_or(RawStoreFormatError::InvalidPageLevel)?,
            u8::MAX,
            0,
            child_start,
            child_count,
            child_count,
            1,
        )?;
        raw_store_finalize_ref_level(shape, pages, output.0, output.1, &mut authored)?;
        child_start = output.0;
        child_count = output.1;
    }
    if next_page != pages.len() {
        return Err(RawStoreFormatError::InvalidPagePayload);
    }

    let (root, root_maximum) = match shape.root_disposition {
        RawStoreRefCowRootDisposition::Empty => {
            if child_count != 0 || !pages.is_empty() {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            (RawStoreRootPair::EMPTY, [0; 40])
        }
        RawStoreRefCowRootDisposition::Replaced | RawStoreRefCowRootDisposition::Split => {
            if child_count != 1 || child_start + 1 != pages.len() {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            let root_page = pages[child_start];
            if Some(root_page.level) != shape.proposed_root_level()
                || digest_is_zero(&root_page.digest)
            {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            (
                RawStoreRootPair {
                    offset: root_page.offset,
                    digest: root_page.digest,
                },
                root_page.maximum_key,
            )
        }
        RawStoreRefCowRootDisposition::Collapsed => {
            let source_root = RawStoreTreePageView::parse(
                path.first()
                    .ok_or(RawStoreFormatError::IncompleteTree)?
                    .as_slice(),
                anchor.committed_capacity_bytes,
            )?;
            let (replacement_index, collapsed_child_start, collapsed_child_count) =
                collapsed_root_input.ok_or(RawStoreFormatError::InvalidRoot)?;
            let child = raw_store_ref_conceptual_child(
                source_root,
                pages,
                replacement_index,
                collapsed_child_start,
                collapsed_child_count,
                0,
            )?;
            if child.level
                != shape
                    .proposed_root_level()
                    .ok_or(RawStoreFormatError::InvalidPageLevel)?
            {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            (child.root, child.maximum_key)
        }
    };

    let base_closure = current_ref.closure;
    let closure = if root.is_empty() {
        let base = base_closure.ok_or(RawStoreFormatError::IncompleteTree)?;
        if base.page_count() != path_page_count as u64 || base.leaf_count() != 1 {
            return Err(RawStoreFormatError::IncompleteTree);
        }
        None
    } else if anchor_ref.is_empty() {
        if path_page_count != 0 || pages.len() != 1 {
            return Err(RawStoreFormatError::IncompleteTree);
        }
        let key = target;
        Some(RawStoreTreeClosure {
            kind: RawStoreTreeKind::Ref,
            root_offset: root.offset(),
            root_digest: root.digest(),
            page_count: 1,
            leaf_count: 1,
            first_key: key,
            last_key: key,
        })
    } else {
        let base = base_closure.ok_or(RawStoreFormatError::IncompleteTree)?;
        let leaf = RawStoreTreePageView::parse(
            path.last()
                .ok_or(RawStoreFormatError::IncompleteTree)?
                .as_slice(),
            anchor.committed_capacity_bytes,
        )?;
        let page_count = base
            .page_count()
            .checked_sub(path_page_count as u64)
            .and_then(|count| count.checked_add(pages.len() as u64))
            .filter(|count| *count != 0)
            .ok_or(RawStoreFormatError::IncompleteTree)?;
        let leaf_outputs = shape.level_output_page_count(0) as u64;
        let leaf_count = base
            .leaf_count()
            .checked_sub(1)
            .and_then(|count| count.checked_add(leaf_outputs))
            .filter(|count| *count != 0)
            .ok_or(RawStoreFormatError::IncompleteTree)?;
        let source_first: [u8; 40] = leaf.entry(0)[..40]
            .try_into()
            .map_err(|_| RawStoreFormatError::InvalidEntryKey)?;
        let mut first_key = base.first_key();
        if source.target_entry_index() == 0 && source_first == base.first_key() {
            if source.deletes_existing() {
                first_key = if leaf_outputs == 0 {
                    left_boundary
                        .ok_or(RawStoreFormatError::IncompleteTree)?
                        .first_key
                } else {
                    pages
                        .first()
                        .ok_or(RawStoreFormatError::IncompleteTree)?
                        .minimum_key
                };
            } else if !source.replaces_existing() {
                first_key = target;
            }
        }
        Some(RawStoreTreeClosure {
            kind: RawStoreTreeKind::Ref,
            root_offset: root.offset(),
            root_digest: root.digest(),
            page_count,
            leaf_count,
            first_key,
            last_key: root_maximum,
        })
    };
    Ok((pages.len(), cursor, root, closure))
}

#[cfg(feature = "raw-store-format")]
fn raw_store_validate_receipt_cow_layout(
    admitted: &RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    rendered: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    let physical = &admitted.physical;
    let anchor = physical.anchor;
    let fresh = receipt.fresh_mutation();
    if !matches!(
        anchor.session_state,
        RawStoreSessionState::Open | RawStoreSessionState::RecoveredOpen
    ) || fresh.store_id() != anchor.store_id
        || fresh.anchor_generation() != anchor.anchor_generation
        || fresh.committed_capacity_bytes() != anchor.committed_capacity_bytes
        || fresh.receipt_root() != raw_store_anchor_root(anchor, RawStoreTreeKind::Receipt)
        || receipt.shape.proposed_anchor_generation()
            != anchor
                .anchor_generation
                .checked_add(1)
                .ok_or(RawStoreFormatError::InvalidGeneration)?
        || receipt.pages.is_empty()
        || receipt.pages.len() != receipt.shape.authored_page_count()
    {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }

    let mut cursor = anchor.allocation_cursor;
    for (ordinal, page) in receipt.pages.iter().copied().enumerate() {
        let (expected_offset, next) =
            raw_store_allocate_data_page(cursor, anchor.committed_capacity_bytes)?;
        let expected_segment_generation = raw_store_validate_receipt_page_placement(
            physical,
            &receipt.pages[..ordinal],
            expected_offset,
        )?;
        if page.offset != expected_offset || page.segment_generation != expected_segment_generation
        {
            return Err(RawStoreFormatError::InvalidAnchorBinding);
        }
        receipt.render_page(ordinal, rendered)?;
        cursor = next;
    }
    let root = receipt
        .pages
        .last()
        .ok_or(RawStoreFormatError::InvalidRoot)?;
    if cursor != receipt.next_allocation_cursor
        || root.offset != receipt.root.offset()
        || !constant_time_eq::constant_time_eq_32(&root.digest, &receipt.root.digest())
        || receipt.closure.kind() != RawStoreTreeKind::Receipt
        || receipt.closure.root_offset() != receipt.root.offset()
        || !constant_time_eq::constant_time_eq_32(
            &receipt.closure.root_digest(),
            &receipt.root.digest(),
        )
    {
        return Err(RawStoreFormatError::InvalidRoot);
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_validate_ref_cow_layout(
    admitted: &RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    reference: &RawStoreRefCowLayout<'_, '_>,
) -> Result<(), RawStoreFormatError> {
    raw_store_validate_ref_cow_parts(
        admitted,
        receipt,
        &reference.shape,
        reference.pages,
        reference.next_allocation_cursor,
        reference.root,
        reference.closure,
        receipt.next_allocation_cursor(),
        receipt.pages.last().map(|page| page.offset),
    )
}

#[cfg(feature = "raw-store-format")]
#[allow(clippy::too_many_arguments)]
fn raw_store_validate_ref_cow_parts(
    admitted: &RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    shape: &RawStoreRefCowShape<'_>,
    pages: &[RawStoreRefAuthoringPage],
    next_allocation_cursor: u64,
    root: RawStoreRootPair,
    closure: Option<RawStoreTreeClosure>,
    start_allocation_cursor: u64,
    preceding_offset: Option<u64>,
) -> Result<(), RawStoreFormatError> {
    let mut rendered = [0u8; RAW_STORE_PAGE_BYTES];
    raw_store_validate_receipt_cow_layout(admitted, receipt, &mut rendered)?;
    let anchor = admitted.anchor();
    let source = &shape.source;
    let relation = source.relation();
    let current_ref = admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Ref)];
    if receipt.terminal() != source.terminal()
        || receipt.fresh_mutation().intent() != source.mutation_intent()
        || relation.store_id() != anchor.store_id
        || relation.anchor_generation() != anchor.anchor_generation
        || relation.committed_capacity_bytes() != anchor.committed_capacity_bytes
        || relation.ref_root() != raw_store_anchor_root(anchor, RawStoreTreeKind::Ref)
        || current_ref.kind != RawStoreTreeKind::Ref
        || current_ref.root != relation.ref_root()
        || !current_ref.closed
        || relation.business_ref_count() != admitted.physical.observed_current_business_refs
        || relation.object_claim_count() != admitted.physical.observed_current_object_claims
        || relation.logical_charged_bytes() != admitted.physical.logical_claimed_bytes
        || pages.len() != shape.authored_page_count()
    {
        return Err(RawStoreFormatError::InvalidAnchorBinding);
    }

    let mut cursor = start_allocation_cursor;
    for (ordinal, page) in pages.iter().copied().enumerate() {
        let (expected_offset, next) =
            raw_store_allocate_data_page(cursor, anchor.committed_capacity_bytes)?;
        let expected_segment_generation = raw_store_validate_ref_page_placement(
            &admitted.physical,
            preceding_offset,
            &pages[..ordinal],
            expected_offset,
        )?;
        if page.offset != expected_offset || page.segment_generation != expected_segment_generation
        {
            return Err(RawStoreFormatError::InvalidAnchorBinding);
        }
        raw_store_render_ref_cow_page(shape, pages, ordinal, &mut rendered)?;
        cursor = next;
    }
    if cursor != next_allocation_cursor {
        return Err(RawStoreFormatError::InvalidAllocationCursor);
    }
    match (root.is_empty(), closure) {
        (true, None) if shape.root_disposition == RawStoreRefCowRootDisposition::Empty => {}
        (false, Some(closure))
            if closure.kind() == RawStoreTreeKind::Ref
                && closure.root_offset() == root.offset()
                && constant_time_eq::constant_time_eq_32(
                    &closure.root_digest(),
                    &root.digest(),
                )
                && closure.page_count() != 0
                && closure.leaf_count() != 0 => {}
        _ => return Err(RawStoreFormatError::InvalidRoot),
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_validate_object_put_new_ref_cow_layout(
    admitted: &RawStoreAdmittedGeneration<'_>,
    receipt: &RawStoreReceiptCowLayout<'_, '_>,
    layout: &RawStoreObjectPutNewRefCowLayout<'_, '_, '_, '_, '_>,
) -> Result<(), RawStoreFormatError> {
    raw_store_validate_object_put_new_object_cow_layout(admitted, receipt, &layout.shape.object)?;
    raw_store_validate_ref_cow_parts(
        admitted,
        receipt,
        &layout.shape.reference,
        layout.ref_pages,
        layout.next_allocation_cursor,
        layout.ref_root,
        Some(layout.ref_closure),
        layout.shape.object.next_allocation_cursor(),
        layout.shape.object.pages.last().map(|page| page.offset),
    )
}

#[cfg(feature = "raw-store-format")]
fn raw_store_validate_ref_page_placement(
    physical: &RawStorePhysicalPageLedger<'_>,
    preceding_offset: Option<u64>,
    previous: &[RawStoreRefAuthoringPage],
    offset: u64,
) -> Result<u64, RawStoreFormatError> {
    let segment_index = raw_store_segment_index(offset)?;
    let page_index = raw_store_segment_data_page_index(offset)?;
    let segment = physical
        .segments
        .get(segment_index)
        .ok_or(RawStoreFormatError::InvalidAllocationCursor)?;
    let state = RawStoreSegmentState::from_raw(segment.state)?;
    let preceding_offset = previous.last().map(|page| page.offset).or(preceding_offset);
    let first_in_segment = preceding_offset.is_none_or(|previous_offset| {
        raw_store_segment_index(previous_offset).ok() != Some(segment_index)
    });
    if !segment.inventory_present
        || !matches!(
            state,
            RawStoreSegmentState::Active | RawStoreSegmentState::Free
        )
        || state == RawStoreSegmentState::Free && first_in_segment && page_index != 1
        || segment.claims[page_index - 1] & RAW_STORE_PAGE_CLAIM_ROLE_MASK != 0
    {
        return Err(RawStoreFormatError::AllocationWrongState);
    }
    if state == RawStoreSegmentState::Free {
        segment
            .segment_generation
            .checked_add(1)
            .filter(|generation| *generation != u64::MAX)
            .ok_or(RawStoreFormatError::InvalidGeneration)
    } else if segment.segment_generation == 0 || segment.segment_generation == u64::MAX {
        Err(RawStoreFormatError::InvalidGeneration)
    } else {
        Ok(segment.segment_generation)
    }
}

#[cfg(feature = "raw-store-format")]
#[allow(clippy::too_many_arguments)]
fn raw_store_define_ref_level(
    pages: &mut [RawStoreRefAuthoringPage],
    next_page: &mut usize,
    level: u8,
    source_path_index: u8,
    replacement_index: u16,
    child_start: usize,
    child_count: usize,
    total_entries: usize,
    output_count: usize,
) -> Result<(usize, usize), RawStoreFormatError> {
    let max_entries = if level == 0 {
        RAW_STORE_REF_LEAF_MAX_ENTRIES
    } else {
        RAW_STORE_TREE_INTERNAL_MAX_ENTRIES
    };
    let expected_output_count = if total_entries == 0 {
        0
    } else if total_entries > max_entries {
        2
    } else {
        1
    };
    if output_count != expected_output_count
        || !matches!(output_count, 1 | 2)
        || child_start > u8::MAX as usize
        || child_count > u8::MAX as usize
        || total_entries > u16::MAX as usize
    {
        return Err(RawStoreFormatError::InvalidPageEntryCount);
    }
    let start = *next_page;
    let end = start
        .checked_add(output_count)
        .filter(|end| *end <= pages.len())
        .ok_or(RawStoreFormatError::AllocationScratchMismatch)?;
    let left_count = if output_count == 2 {
        total_entries.div_ceil(2)
    } else {
        total_entries
    };
    for (side, page) in pages[start..end].iter_mut().enumerate() {
        let entry_start = if side == 0 { 0 } else { left_count };
        let entry_count = if side == 0 {
            left_count
        } else {
            total_entries - left_count
        };
        if entry_count == 0 {
            return Err(RawStoreFormatError::InvalidPageEntryCount);
        }
        page.entry_start = entry_start as u16;
        page.entry_count = entry_count as u16;
        page.replacement_index = replacement_index;
        page.source_path_index = source_path_index;
        page.child_start = child_start as u8;
        page.child_count = child_count as u8;
        page.level = level;
    }
    *next_page = end;
    Ok((start, output_count))
}

#[cfg(feature = "raw-store-format")]
fn raw_store_finalize_ref_level(
    shape: &RawStoreRefCowShape<'_>,
    pages: &mut [RawStoreRefAuthoringPage],
    start: usize,
    count: usize,
    output: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    for page_index in start..start + count {
        encode_raw_store_ref_cow_page(shape, pages, page_index, output)?;
        let view = RawStoreTreePageView::parse(
            output,
            shape.source.relation().committed_capacity_bytes(),
        )?;
        pages[page_index].digest = view.page_digest();
        pages[page_index].minimum_key = view.entry(0)[..40]
            .try_into()
            .map_err(|_| RawStoreFormatError::InvalidEntryKey)?;
        pages[page_index].maximum_key = view.entry(view.entry_count() as usize - 1)[..40]
            .try_into()
            .map_err(|_| RawStoreFormatError::InvalidEntryKey)?;
    }
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn encode_raw_store_ref_cow_page(
    shape: &RawStoreRefCowShape<'_>,
    pages: &[RawStoreRefAuthoringPage],
    page_index: usize,
    output: &mut [u8; RAW_STORE_PAGE_BYTES],
) -> Result<(), RawStoreFormatError> {
    let page = *pages
        .get(page_index)
        .ok_or(RawStoreFormatError::AllocationScratchMismatch)?;
    if page.entry_count == 0 || page.segment_generation == 0 {
        return Err(RawStoreFormatError::InvalidPageEntryCount);
    }
    let payload_bytes = usize::from(page.entry_count)
        .checked_mul(80)
        .filter(|bytes| RAW_STORE_TREE_HEADER_BYTES + *bytes <= RAW_STORE_PAGE_DIGEST_OFFSET)
        .ok_or(RawStoreFormatError::InvalidPagePayload)?;
    output.fill(0);
    output[..8].copy_from_slice(&RAW_STORE_TREE_PAGE_MAGIC);
    put_u16(output, 8, RAW_STORE_FORMAT_VERSION);
    put_u16(output, 10, RawStoreTreeKind::Ref as u16);
    output[12] = page.level;
    put_u16(output, 14, page.entry_count);
    put_u16(output, 16, RAW_STORE_TREE_HEADER_BYTES as u16);
    put_u64(output, 24, page.segment_generation);
    put_u64(output, 32, page.offset);
    put_u32(output, 80, payload_bytes as u32);
    for local_index in 0..usize::from(page.entry_count) {
        let conceptual_index = usize::from(page.entry_start)
            .checked_add(local_index)
            .ok_or(RawStoreFormatError::InvalidPagePayload)?;
        let output_start = RAW_STORE_TREE_HEADER_BYTES + local_index * 80;
        raw_store_encode_ref_conceptual_entry(
            shape,
            pages,
            page,
            conceptual_index,
            &mut output[output_start..output_start + 80],
        )?;
    }
    let digest = raw_store_tree_page_digest(RawStoreTreeKind::Ref, output)?;
    output[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_encode_ref_conceptual_entry(
    shape: &RawStoreRefCowShape<'_>,
    pages: &[RawStoreRefAuthoringPage],
    page: RawStoreRefAuthoringPage,
    conceptual_index: usize,
    output: &mut [u8],
) -> Result<(), RawStoreFormatError> {
    if output.len() != 80 {
        return Err(RawStoreFormatError::InvalidPagePayload);
    }
    if page.source_path_index == u8::MAX {
        if page.level == 0 {
            if page.child_count != 0 || conceptual_index != 0 {
                return Err(RawStoreFormatError::InvalidPagePayload);
            }
            raw_store_encode_proposed_ref(shape, output)?;
            return Ok(());
        }
        let child = raw_store_ref_authored_child(
            pages,
            usize::from(page.child_start)
                .checked_add(conceptual_index)
                .ok_or(RawStoreFormatError::InvalidPagePayload)?,
            page.level - 1,
        )?;
        return raw_store_encode_ref_child(child, output);
    }

    let cow_source = &shape.source;
    let path = cow_source.pages();
    let source = RawStoreTreePageView::parse(
        path.get(page.source_path_index as usize)
            .ok_or(RawStoreFormatError::TreeLookupOutOfOrder)?
            .as_slice(),
        cow_source.relation().committed_capacity_bytes(),
    )?;
    if source.kind() != RawStoreTreeKind::Ref || source.level() != page.level {
        return Err(RawStoreFormatError::TreeLookupOutOfOrder);
    }
    let replacement_index = usize::from(page.replacement_index);
    if page.level == 0 {
        let source_index = if cow_source.deletes_existing() {
            if conceptual_index < replacement_index {
                conceptual_index
            } else {
                conceptual_index
                    .checked_add(1)
                    .ok_or(RawStoreFormatError::InvalidPagePayload)?
            }
        } else if cow_source.replaces_existing() {
            if conceptual_index == replacement_index {
                raw_store_encode_proposed_ref(shape, output)?;
                return Ok(());
            }
            conceptual_index
        } else if conceptual_index == replacement_index {
            raw_store_encode_proposed_ref(shape, output)?;
            return Ok(());
        } else if conceptual_index < replacement_index {
            conceptual_index
        } else {
            conceptual_index
                .checked_sub(1)
                .ok_or(RawStoreFormatError::InvalidPagePayload)?
        };
        if source_index >= source.entry_count() as usize {
            return Err(RawStoreFormatError::InvalidPagePayload);
        }
        output.copy_from_slice(source.entry(source_index));
        return Ok(());
    }

    let child = raw_store_ref_conceptual_child(
        source,
        pages,
        replacement_index,
        usize::from(page.child_start),
        usize::from(page.child_count),
        conceptual_index,
    )?;
    raw_store_encode_ref_child(child, output)
}

#[cfg(feature = "raw-store-format")]
fn raw_store_encode_proposed_ref(
    shape: &RawStoreRefCowShape<'_>,
    output: &mut [u8],
) -> Result<(), RawStoreFormatError> {
    let Some((key, object_id, sequence)) = shape.source.proposed_ref() else {
        return Err(RawStoreFormatError::InvalidEntryValue);
    };
    if output.len() != 80 || digest_is_zero(&object_id) {
        return Err(RawStoreFormatError::InvalidEntryValue);
    }
    output[..40].copy_from_slice(&key);
    output[40..72].copy_from_slice(&object_id);
    put_u64(output, 72, sequence);
    Ok(())
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy)]
struct RawStoreRefConceptualChild {
    root: RawStoreRootPair,
    maximum_key: [u8; 40],
    level: u8,
}

#[cfg(feature = "raw-store-format")]
fn raw_store_ref_authored_child(
    pages: &[RawStoreRefAuthoringPage],
    child_index: usize,
    expected_level: u8,
) -> Result<RawStoreRefConceptualChild, RawStoreFormatError> {
    let child = *pages
        .get(child_index)
        .ok_or(RawStoreFormatError::InvalidPagePayload)?;
    if child.level != expected_level || digest_is_zero(&child.digest) {
        return Err(RawStoreFormatError::InvalidPageDigest);
    }
    Ok(RawStoreRefConceptualChild {
        root: RawStoreRootPair {
            offset: child.offset,
            digest: child.digest,
        },
        maximum_key: child.maximum_key,
        level: child.level,
    })
}

#[cfg(feature = "raw-store-format")]
fn raw_store_ref_conceptual_child(
    source: RawStoreTreePageView<'_>,
    pages: &[RawStoreRefAuthoringPage],
    replacement_index: usize,
    child_start: usize,
    child_count: usize,
    conceptual_index: usize,
) -> Result<RawStoreRefConceptualChild, RawStoreFormatError> {
    if source.kind() != RawStoreTreeKind::Ref
        || source.level() == 0
        || replacement_index >= source.entry_count() as usize
    {
        return Err(RawStoreFormatError::TreeLookupOutOfOrder);
    }
    if conceptual_index >= replacement_index && conceptual_index < replacement_index + child_count {
        return raw_store_ref_authored_child(
            pages,
            child_start + conceptual_index - replacement_index,
            source.level() - 1,
        );
    }
    let source_index = if conceptual_index < replacement_index {
        conceptual_index
    } else {
        conceptual_index
            .checked_sub(child_count)
            .and_then(|index| index.checked_add(1))
            .ok_or(RawStoreFormatError::InvalidPagePayload)?
    };
    if source_index >= source.entry_count() as usize {
        return Err(RawStoreFormatError::InvalidPagePayload);
    }
    let entry = source.entry(source_index);
    Ok(RawStoreRefConceptualChild {
        root: RawStoreRootPair {
            offset: read_u64(entry, 40),
            digest: read_array(entry, 48),
        },
        maximum_key: entry[..40]
            .try_into()
            .map_err(|_| RawStoreFormatError::InvalidEntryKey)?,
        level: source.level() - 1,
    })
}

#[cfg(feature = "raw-store-format")]
fn raw_store_encode_ref_child(
    child: RawStoreRefConceptualChild,
    output: &mut [u8],
) -> Result<(), RawStoreFormatError> {
    if output.len() != 80 || child.root.is_empty() {
        return Err(RawStoreFormatError::InvalidPageDigest);
    }
    output[..40].copy_from_slice(&child.maximum_key);
    put_u64(output, 40, child.root.offset());
    output[48..].copy_from_slice(&child.root.digest());
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_set_ref_level_output_count(
    counts: &mut u16,
    distance_from_leaf: usize,
    output_count: usize,
) -> Result<(), RawStoreFormatError> {
    if distance_from_leaf >= RAW_STORE_TREE_PATH_MAX_PAGES || output_count > 2 {
        return Err(RawStoreFormatError::TreeWalkCapacity);
    }
    *counts |= (output_count as u16) << (distance_from_leaf * 2);
    Ok(())
}

#[cfg(feature = "raw-store-format")]
fn raw_store_ref_child_index(
    parent: RawStoreTreePageView<'_>,
    target: &[u8; 40],
) -> Result<usize, RawStoreFormatError> {
    if parent.kind() != RawStoreTreeKind::Ref || parent.level() == 0 || parent.entry_count() == 0 {
        return Err(RawStoreFormatError::TreeLookupOutOfOrder);
    }
    Ok((0..parent.entry_count() as usize)
        .find(|index| {
            compare_tree_keys(RawStoreTreeKind::Ref, parent.entry(*index), target)
                != core::cmp::Ordering::Less
        })
        .unwrap_or(parent.entry_count() as usize - 1))
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RawStoreRefCasMatchState {
    Ready {
        target_entry_index: u16,
        replaces_existing: bool,
    },
    NotFound,
    Conflict,
}

/// Authenticated, bounded current-Ref descent for one RefCAS request.
///
/// Construction is restricted to the admitted generation. It copies the exact root-to-leaf path
/// into caller scratch only for a semantically successful compare; all terminal failures scrub
/// the visited pages before returning.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreRefCasVerifier<'path> {
    relation: RawStoreRefRelationClosure,
    intent: RawStoreRefCasIntent,
    pending: Option<RawStoreTreePageExpectation>,
    path_scratch: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    path_page_count: usize,
    finished: bool,
    outcome: Option<RawStoreRefCasMatchState>,
}

#[cfg(feature = "raw-store-format")]
impl<'path> RawStoreRefCasVerifier<'path> {
    fn new(
        anchor: RawStoreAnchor,
        ref_tree: Option<RawStoreTreeClosure>,
        relation: RawStoreRefRelationClosure,
        intent: RawStoreRefCasIntent,
        path_scratch: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    ) -> Result<Self, RawStoreFormatError> {
        if path_scratch.len() < RAW_STORE_TREE_PATH_MAX_PAGES {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }
        path_scratch.fill([0; RAW_STORE_PAGE_BYTES]);
        let root = RawStoreRootPair {
            offset: anchor.ref_root_offset,
            digest: anchor.ref_root_digest,
        };
        let _proposed_generation = anchor
            .anchor_generation
            .checked_add(1)
            .filter(|generation| *generation != u64::MAX)
            .ok_or(RawStoreFormatError::InvalidGeneration)?;
        if relation.store_id() != anchor.store_id
            || relation.anchor_generation() != anchor.anchor_generation
            || relation.committed_capacity_bytes() != anchor.committed_capacity_bytes
            || relation.object_root()
                != (RawStoreRootPair {
                    offset: anchor.object_root_offset,
                    digest: anchor.object_root_digest,
                })
            || relation.ref_root() != root
            || intent.mutation_intent().store_id() != anchor.store_id
            || intent.mutation_intent().operation()
                != RawStoreTransactionOperation::RefCompareExchange
            || !matches!(
                anchor.session_state,
                RawStoreSessionState::Open | RawStoreSessionState::RecoveredOpen
            )
        {
            return Err(RawStoreFormatError::InvalidTransaction);
        }

        let (pending, finished, outcome) = if root.is_empty() {
            if ref_tree.is_some() {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            let outcome = if digest_is_zero(&intent.expected_object_id()) {
                RawStoreRefCasMatchState::Ready {
                    target_entry_index: 0,
                    replaces_existing: false,
                }
            } else {
                RawStoreRefCasMatchState::NotFound
            };
            (None, true, Some(outcome))
        } else {
            let tree = ref_tree.ok_or(RawStoreFormatError::InvalidRoot)?;
            if tree.kind() != RawStoreTreeKind::Ref
                || tree.root_offset() != root.offset()
                || tree.root_digest() != root.digest()
                || !offset_digest_pair_is_valid(
                    root.offset(),
                    root.digest(),
                    anchor.committed_capacity_bytes,
                    false,
                )
            {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            (
                Some(RawStoreTreePageExpectation {
                    offset: root.offset(),
                    digest: root.digest(),
                    expected_level: 0,
                    has_expected_level: false,
                    lower: [0; 40],
                    has_lower: false,
                    upper: [0; 40],
                    has_upper: false,
                }),
                false,
                None,
            )
        };
        Ok(Self {
            relation,
            intent,
            pending,
            path_scratch,
            path_page_count: 0,
            finished,
            outcome,
        })
    }

    pub fn next_request(&self) -> Result<Option<RawStoreTreePageRequest>, RawStoreFormatError> {
        if self.finished {
            return Ok(None);
        }
        self.pending
            .map(|expected| {
                Some(RawStoreTreePageRequest {
                    offset: expected.offset,
                    digest: expected.digest,
                })
            })
            .ok_or(RawStoreFormatError::TreeLookupWrongState)
    }

    pub fn consume(&mut self, page: &[u8]) -> Result<(), RawStoreFormatError> {
        if self.finished {
            return Err(RawStoreFormatError::TreeLookupWrongState);
        }
        let expected = self
            .pending
            .ok_or(RawStoreFormatError::TreeLookupWrongState)?;
        let view = RawStoreTreePageView::parse(page, self.relation.committed_capacity_bytes())?;
        if view.kind() != RawStoreTreeKind::Ref
            || view.self_offset() != expected.offset
            || !constant_time_eq::constant_time_eq_32(&view.page_digest(), &expected.digest)
            || expected.has_expected_level && view.level() != expected.expected_level
        {
            return Err(RawStoreFormatError::TreeLookupOutOfOrder);
        }

        let first_key: [u8; 40] = view.entry(0)[..40]
            .try_into()
            .expect("validated entry has a complete key");
        let last_key: [u8; 40] = view.entry(view.entry_count() as usize - 1)[..40]
            .try_into()
            .expect("validated entry has a complete key");
        if (expected.has_lower
            && compare_tree_keys(RawStoreTreeKind::Ref, &first_key, &expected.lower)
                != core::cmp::Ordering::Greater)
            || expected.has_upper && last_key != expected.upper
        {
            return Err(RawStoreFormatError::TreeWalkRange);
        }
        if self.path_page_count >= self.path_scratch.len()
            || self.path_page_count == 0 && usize::from(view.level()) + 1 > self.path_scratch.len()
        {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }

        let target = self.intent.tree_key();
        let lower_bound_index = (0..view.entry_count() as usize).find(|index| {
            compare_tree_keys(RawStoreTreeKind::Ref, view.entry(*index), &target)
                != core::cmp::Ordering::Less
        });
        if view.level() != 0 {
            let child_index = lower_bound_index.unwrap_or(view.entry_count() as usize - 1);
            let entry = view.entry(child_index);
            let (has_lower, child_lower) = if child_index == 0 {
                (expected.has_lower, expected.lower)
            } else {
                (
                    true,
                    view.entry(child_index - 1)[..40]
                        .try_into()
                        .expect("validated entry has a complete key"),
                )
            };
            let child_upper: [u8; 40] = entry[..40]
                .try_into()
                .expect("validated entry has a complete key");
            self.path_scratch[self.path_page_count].copy_from_slice(page);
            self.path_page_count += 1;
            self.pending = Some(RawStoreTreePageExpectation {
                offset: read_u64(entry, 40),
                digest: read_array(entry, 48),
                expected_level: view.level() - 1,
                has_expected_level: true,
                lower: child_lower,
                has_lower,
                upper: child_upper,
                has_upper: true,
            });
            return Ok(());
        }

        let target_entry_index = lower_bound_index.unwrap_or(view.entry_count() as usize);
        let exact = target_entry_index < view.entry_count() as usize
            && compare_tree_keys(
                RawStoreTreeKind::Ref,
                view.entry(target_entry_index),
                &target,
            ) == core::cmp::Ordering::Equal;
        let outcome = if exact {
            let entry = view.entry(target_entry_index);
            let current_object = read_array(entry, 40);
            let current_sequence = read_u64(entry, 72);
            if digest_is_zero(&self.intent.expected_object_id())
                || !constant_time_eq::constant_time_eq_32(
                    &current_object,
                    &self.intent.expected_object_id(),
                )
                || current_sequence != self.intent.expected_ref_sequence()
                || current_sequence > self.relation.anchor_generation()
            {
                RawStoreRefCasMatchState::Conflict
            } else {
                RawStoreRefCasMatchState::Ready {
                    target_entry_index: target_entry_index as u16,
                    replaces_existing: true,
                }
            }
        } else if digest_is_zero(&self.intent.expected_object_id()) {
            RawStoreRefCasMatchState::Ready {
                target_entry_index: target_entry_index as u16,
                replaces_existing: false,
            }
        } else {
            RawStoreRefCasMatchState::NotFound
        };
        self.path_scratch[self.path_page_count].copy_from_slice(page);
        self.path_page_count += 1;
        self.pending = None;
        self.finished = true;
        self.outcome = Some(outcome);
        Ok(())
    }

    pub fn finish(self) -> Result<RawStoreRefCasMatch<'path>, RawStoreFormatError> {
        if !self.finished || self.pending.is_some() {
            return Err(RawStoreFormatError::TreeLookupWrongState);
        }
        match self
            .outcome
            .ok_or(RawStoreFormatError::TreeLookupWrongState)?
        {
            RawStoreRefCasMatchState::Ready {
                target_entry_index,
                replaces_existing,
            } => {
                let page_count = self.path_page_count;
                Ok(RawStoreRefCasMatch::Ready(RawStoreRefCowPath {
                    relation: self.relation,
                    intent: self.intent,
                    pages: &self.path_scratch[..page_count],
                    target_entry_index,
                    replaces_existing,
                }))
            }
            RawStoreRefCasMatchState::NotFound => {
                for page in self.path_scratch[..self.path_page_count].iter_mut() {
                    page.fill(0);
                }
                Ok(RawStoreRefCasMatch::NotFound)
            }
            RawStoreRefCasMatchState::Conflict => {
                for page in self.path_scratch[..self.path_page_count].iter_mut() {
                    page.fill(0);
                }
                Ok(RawStoreRefCasMatch::Conflict)
            }
        }
    }
}

/// Authenticated current-Object classification for an immutable ObjectPut.
///
/// `Insert` retains the exact current Object path and insertion index. `Existing` retains only
/// the authenticated entry because an immutable Object is never replaced in place.
#[cfg(feature = "raw-store-format")]
pub enum RawStoreObjectPutObjectMatch<'path> {
    Insert(RawStoreObjectPutObjectInsertPath<'path>),
    Existing(RawStoreWalkedObjectEntry),
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RawStoreObjectPutObjectMatchState {
    Insert { target_entry_index: u16 },
    Existing(RawStoreWalkedObjectEntry),
}

/// Bounded authenticated descent for the immutable Object key targeted by ObjectPut.
///
/// Absence is a path-bearing fact, not a caller claim. Existing entries scrub the retained path
/// before return and must continue through record verification before either deduplicated state
/// can be authorized.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreObjectPutObjectVerifier<'path> {
    relation: RawStoreRefRelationClosure,
    intent: RawStoreObjectPutIntent,
    pending: Option<RawStoreTreePageExpectation>,
    path_scratch: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    path_page_count: usize,
    finished: bool,
    outcome: Option<RawStoreObjectPutObjectMatchState>,
}

#[cfg(feature = "raw-store-format")]
impl<'path> RawStoreObjectPutObjectVerifier<'path> {
    fn new(
        anchor: RawStoreAnchor,
        object_tree: Option<RawStoreTreeClosure>,
        relation: RawStoreRefRelationClosure,
        current_object_records: u64,
        intent: RawStoreObjectPutIntent,
        path_scratch: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    ) -> Result<Self, RawStoreFormatError> {
        if path_scratch.len() < RAW_STORE_TREE_PATH_MAX_PAGES {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }
        path_scratch.fill([0; RAW_STORE_PAGE_BYTES]);
        let root = raw_store_anchor_root(anchor, RawStoreTreeKind::Object);
        let _proposed_generation = anchor
            .anchor_generation
            .checked_add(1)
            .filter(|generation| *generation != u64::MAX)
            .ok_or(RawStoreFormatError::InvalidGeneration)?;
        if relation.store_id() != anchor.store_id
            || relation.anchor_generation() != anchor.anchor_generation
            || relation.committed_capacity_bytes() != anchor.committed_capacity_bytes
            || relation.object_root() != root
            || relation.ref_root() != raw_store_anchor_root(anchor, RawStoreTreeKind::Ref)
            || intent.mutation_intent().store_id() != anchor.store_id
            || intent.mutation_intent().operation() != RawStoreTransactionOperation::ObjectPut
            || !matches!(
                anchor.session_state,
                RawStoreSessionState::Open | RawStoreSessionState::RecoveredOpen
            )
        {
            return Err(RawStoreFormatError::InvalidTransaction);
        }

        let (pending, finished, outcome) = if root.is_empty() {
            if object_tree.is_some() || current_object_records != 0 {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            (
                None,
                true,
                Some(RawStoreObjectPutObjectMatchState::Insert {
                    target_entry_index: 0,
                }),
            )
        } else {
            let tree = object_tree.ok_or(RawStoreFormatError::InvalidRoot)?;
            if tree.kind() != RawStoreTreeKind::Object
                || tree.root_offset() != root.offset()
                || tree.root_digest() != root.digest()
                || !offset_digest_pair_is_valid(
                    root.offset(),
                    root.digest(),
                    anchor.committed_capacity_bytes,
                    false,
                )
            {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            (
                Some(RawStoreTreePageExpectation {
                    offset: root.offset(),
                    digest: root.digest(),
                    expected_level: 0,
                    has_expected_level: false,
                    lower: [0; 40],
                    has_lower: false,
                    upper: [0; 40],
                    has_upper: false,
                }),
                false,
                None,
            )
        };
        Ok(Self {
            relation,
            intent,
            pending,
            path_scratch,
            path_page_count: 0,
            finished,
            outcome,
        })
    }

    pub fn next_request(&self) -> Result<Option<RawStoreTreePageRequest>, RawStoreFormatError> {
        if self.finished {
            return Ok(None);
        }
        self.pending
            .map(|expected| {
                Some(RawStoreTreePageRequest {
                    offset: expected.offset,
                    digest: expected.digest,
                })
            })
            .ok_or(RawStoreFormatError::TreeLookupWrongState)
    }

    pub fn consume(&mut self, page: &[u8]) -> Result<(), RawStoreFormatError> {
        if self.finished {
            return Err(RawStoreFormatError::TreeLookupWrongState);
        }
        let expected = self
            .pending
            .ok_or(RawStoreFormatError::TreeLookupWrongState)?;
        let view = RawStoreTreePageView::parse(page, self.relation.committed_capacity_bytes())?;
        if view.kind() != RawStoreTreeKind::Object
            || view.self_offset() != expected.offset
            || !constant_time_eq::constant_time_eq_32(&view.page_digest(), &expected.digest)
            || expected.has_expected_level && view.level() != expected.expected_level
        {
            return Err(RawStoreFormatError::TreeLookupOutOfOrder);
        }
        let first_key: [u8; 40] = view.entry(0)[..40]
            .try_into()
            .map_err(|_| RawStoreFormatError::InvalidEntryKey)?;
        let last_key: [u8; 40] = view.entry(view.entry_count() as usize - 1)[..40]
            .try_into()
            .map_err(|_| RawStoreFormatError::InvalidEntryKey)?;
        if (expected.has_lower
            && compare_tree_keys(RawStoreTreeKind::Object, &first_key, &expected.lower)
                != core::cmp::Ordering::Greater)
            || expected.has_upper && last_key != expected.upper
        {
            return Err(RawStoreFormatError::TreeWalkRange);
        }
        if self.path_page_count >= self.path_scratch.len()
            || self.path_page_count == 0 && usize::from(view.level()) + 1 > self.path_scratch.len()
        {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }

        let mut target = [0u8; 40];
        target[8..].copy_from_slice(&self.intent.expected_object_id());
        let lower_bound_index = (0..view.entry_count() as usize).find(|index| {
            compare_tree_keys(RawStoreTreeKind::Object, view.entry(*index), &target)
                != core::cmp::Ordering::Less
        });
        self.path_scratch[self.path_page_count].copy_from_slice(page);
        self.path_page_count += 1;
        if view.level() != 0 {
            let child_index = lower_bound_index.unwrap_or(view.entry_count() as usize - 1);
            let entry = view.entry(child_index);
            let (has_lower, lower) = if child_index == 0 {
                (expected.has_lower, expected.lower)
            } else {
                (
                    true,
                    view.entry(child_index - 1)[..40]
                        .try_into()
                        .map_err(|_| RawStoreFormatError::InvalidEntryKey)?,
                )
            };
            self.pending = Some(RawStoreTreePageExpectation {
                offset: read_u64(entry, 40),
                digest: read_array(entry, 48),
                expected_level: view.level() - 1,
                has_expected_level: true,
                lower,
                has_lower,
                upper: entry[..40]
                    .try_into()
                    .map_err(|_| RawStoreFormatError::InvalidEntryKey)?,
                has_upper: true,
            });
            return Ok(());
        }

        let target_entry_index = lower_bound_index.unwrap_or(view.entry_count() as usize);
        let exact = target_entry_index < view.entry_count() as usize
            && compare_tree_keys(
                RawStoreTreeKind::Object,
                view.entry(target_entry_index),
                &target,
            ) == core::cmp::Ordering::Equal;
        self.outcome = Some(if exact {
            let entry = view.entry(target_entry_index);
            let object = RawStoreWalkedObjectEntry {
                root: self.relation.object_root(),
                object_id: read_array(entry, 8),
                header_offset: read_u64(entry, 40),
                payload_bytes: read_u64(entry, 48),
                record_pages: read_u32(entry, 56),
                header_digest: read_array(entry, 64),
            };
            if object.object_id() != self.intent.expected_object_id()
                || object.payload_bytes() != self.intent.total_bytes()
            {
                return Err(RawStoreFormatError::InvalidEntryValue);
            }
            RawStoreObjectPutObjectMatchState::Existing(object)
        } else {
            RawStoreObjectPutObjectMatchState::Insert {
                target_entry_index: target_entry_index as u16,
            }
        });
        self.pending = None;
        self.finished = true;
        Ok(())
    }

    pub fn finish(self) -> Result<RawStoreObjectPutObjectMatch<'path>, RawStoreFormatError> {
        if !self.finished || self.pending.is_some() {
            return Err(RawStoreFormatError::TreeLookupWrongState);
        }
        match self
            .outcome
            .ok_or(RawStoreFormatError::TreeLookupWrongState)?
        {
            RawStoreObjectPutObjectMatchState::Insert { target_entry_index } => {
                let page_count = self.path_page_count;
                Ok(RawStoreObjectPutObjectMatch::Insert(
                    RawStoreObjectPutObjectInsertPath {
                        relation: self.relation,
                        intent: self.intent,
                        pages: &self.path_scratch[..page_count],
                        target_entry_index,
                    },
                ))
            }
            RawStoreObjectPutObjectMatchState::Existing(object) => {
                for page in self.path_scratch[..self.path_page_count].iter_mut() {
                    page.fill(0);
                }
                Ok(RawStoreObjectPutObjectMatch::Existing(object))
            }
        }
    }
}

/// Authenticated domain-claim classification for an immutable ObjectPut.
///
/// `Insert` retains the exact current Ref path and insertion index. `AlreadyClaimed` retains only
/// the authenticated entry because that state must use the Receipt-only disposition.
#[cfg(feature = "raw-store-format")]
pub enum RawStoreObjectPutClaimMatch<'path> {
    Insert(RawStoreObjectPutClaimInsertPath<'path>),
    AlreadyClaimed(RawStoreWalkedRefEntry),
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RawStoreObjectPutClaimMatchState {
    Insert { target_entry_index: u16 },
    AlreadyClaimed(RawStoreWalkedRefEntry),
}

/// Bounded authenticated descent for the domain-local ObjectPut claim.
///
/// Claim absence is a positive, path-bearing fact: only the exact lower-bound descent from the
/// admitted Ref root can authorize insertion. An existing claim is accepted only in canonical
/// `(object_id, sequence=1)` form and scrubs all retained path bytes before return.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreObjectPutClaimVerifier<'path> {
    relation: RawStoreRefRelationClosure,
    intent: RawStoreObjectPutIntent,
    pending: Option<RawStoreTreePageExpectation>,
    path_scratch: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    path_page_count: usize,
    finished: bool,
    outcome: Option<RawStoreObjectPutClaimMatchState>,
}

#[cfg(feature = "raw-store-format")]
impl<'path> RawStoreObjectPutClaimVerifier<'path> {
    fn new(
        anchor: RawStoreAnchor,
        ref_tree: Option<RawStoreTreeClosure>,
        relation: RawStoreRefRelationClosure,
        intent: RawStoreObjectPutIntent,
        path_scratch: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    ) -> Result<Self, RawStoreFormatError> {
        if path_scratch.len() < RAW_STORE_TREE_PATH_MAX_PAGES {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }
        path_scratch.fill([0; RAW_STORE_PAGE_BYTES]);
        let root = raw_store_anchor_root(anchor, RawStoreTreeKind::Ref);
        let _proposed_generation = anchor
            .anchor_generation
            .checked_add(1)
            .filter(|generation| *generation != u64::MAX)
            .ok_or(RawStoreFormatError::InvalidGeneration)?;
        if relation.store_id() != anchor.store_id
            || relation.anchor_generation() != anchor.anchor_generation
            || relation.committed_capacity_bytes() != anchor.committed_capacity_bytes
            || relation.object_root() != raw_store_anchor_root(anchor, RawStoreTreeKind::Object)
            || relation.ref_root() != root
            || intent.mutation_intent().store_id() != anchor.store_id
            || intent.mutation_intent().operation() != RawStoreTransactionOperation::ObjectPut
            || !matches!(
                anchor.session_state,
                RawStoreSessionState::Open | RawStoreSessionState::RecoveredOpen
            )
        {
            return Err(RawStoreFormatError::InvalidTransaction);
        }

        let (pending, finished, outcome) = if root.is_empty() {
            if ref_tree.is_some()
                || relation.business_ref_count() != 0
                || relation.object_claim_count() != 0
                || relation.logical_charged_bytes() != 0
            {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            (
                None,
                true,
                Some(RawStoreObjectPutClaimMatchState::Insert {
                    target_entry_index: 0,
                }),
            )
        } else {
            let tree = ref_tree.ok_or(RawStoreFormatError::InvalidRoot)?;
            if tree.kind() != RawStoreTreeKind::Ref
                || tree.root_offset() != root.offset()
                || tree.root_digest() != root.digest()
                || !offset_digest_pair_is_valid(
                    root.offset(),
                    root.digest(),
                    anchor.committed_capacity_bytes,
                    false,
                )
            {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            (
                Some(RawStoreTreePageExpectation {
                    offset: root.offset(),
                    digest: root.digest(),
                    expected_level: 0,
                    has_expected_level: false,
                    lower: [0; 40],
                    has_lower: false,
                    upper: [0; 40],
                    has_upper: false,
                }),
                false,
                None,
            )
        };
        Ok(Self {
            relation,
            intent,
            pending,
            path_scratch,
            path_page_count: 0,
            finished,
            outcome,
        })
    }

    pub fn next_request(&self) -> Result<Option<RawStoreTreePageRequest>, RawStoreFormatError> {
        if self.finished {
            return Ok(None);
        }
        self.pending
            .map(|expected| {
                Some(RawStoreTreePageRequest {
                    offset: expected.offset,
                    digest: expected.digest,
                })
            })
            .ok_or(RawStoreFormatError::TreeLookupWrongState)
    }

    pub fn consume(&mut self, page: &[u8]) -> Result<(), RawStoreFormatError> {
        if self.finished {
            return Err(RawStoreFormatError::TreeLookupWrongState);
        }
        let expected = self
            .pending
            .ok_or(RawStoreFormatError::TreeLookupWrongState)?;
        let view = RawStoreTreePageView::parse(page, self.relation.committed_capacity_bytes())?;
        if view.kind() != RawStoreTreeKind::Ref
            || view.self_offset() != expected.offset
            || !constant_time_eq::constant_time_eq_32(&view.page_digest(), &expected.digest)
            || expected.has_expected_level && view.level() != expected.expected_level
        {
            return Err(RawStoreFormatError::TreeLookupOutOfOrder);
        }
        let first_key: [u8; 40] = view.entry(0)[..40]
            .try_into()
            .map_err(|_| RawStoreFormatError::InvalidEntryKey)?;
        let last_key: [u8; 40] = view.entry(view.entry_count() as usize - 1)[..40]
            .try_into()
            .map_err(|_| RawStoreFormatError::InvalidEntryKey)?;
        if (expected.has_lower
            && compare_tree_keys(RawStoreTreeKind::Ref, &first_key, &expected.lower)
                != core::cmp::Ordering::Greater)
            || expected.has_upper && last_key != expected.upper
        {
            return Err(RawStoreFormatError::TreeWalkRange);
        }
        if self.path_page_count >= self.path_scratch.len()
            || self.path_page_count == 0 && usize::from(view.level()) + 1 > self.path_scratch.len()
        {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }

        let target = self.intent.claim_tree_key();
        let lower_bound_index = (0..view.entry_count() as usize).find(|index| {
            compare_tree_keys(RawStoreTreeKind::Ref, view.entry(*index), &target)
                != core::cmp::Ordering::Less
        });
        self.path_scratch[self.path_page_count].copy_from_slice(page);
        self.path_page_count += 1;
        if view.level() != 0 {
            let child_index = lower_bound_index.unwrap_or(view.entry_count() as usize - 1);
            let entry = view.entry(child_index);
            let (has_lower, lower) = if child_index == 0 {
                (expected.has_lower, expected.lower)
            } else {
                (
                    true,
                    view.entry(child_index - 1)[..40]
                        .try_into()
                        .map_err(|_| RawStoreFormatError::InvalidEntryKey)?,
                )
            };
            self.pending = Some(RawStoreTreePageExpectation {
                offset: read_u64(entry, 40),
                digest: read_array(entry, 48),
                expected_level: view.level() - 1,
                has_expected_level: true,
                lower,
                has_lower,
                upper: entry[..40]
                    .try_into()
                    .map_err(|_| RawStoreFormatError::InvalidEntryKey)?,
                has_upper: true,
            });
            return Ok(());
        }

        let target_entry_index = lower_bound_index.unwrap_or(view.entry_count() as usize);
        let exact = target_entry_index < view.entry_count() as usize
            && compare_tree_keys(
                RawStoreTreeKind::Ref,
                view.entry(target_entry_index),
                &target,
            ) == core::cmp::Ordering::Equal;
        self.outcome = Some(if exact {
            let entry = view.entry(target_entry_index);
            let claim = RawStoreWalkedRefEntry {
                root: self.relation.ref_root(),
                domain_id: read_u64(entry, 0),
                ref_key: read_array(entry, 8),
                object_id: read_array(entry, 40),
                ref_sequence: read_u64(entry, 72),
            };
            if claim.domain_id() != self.intent.domain().claim_tree_domain_raw()
                || claim.ref_key() != self.intent.expected_object_id()
                || claim.object_id() != self.intent.expected_object_id()
                || claim.ref_sequence() != 1
            {
                return Err(RawStoreFormatError::InvalidEntryValue);
            }
            RawStoreObjectPutClaimMatchState::AlreadyClaimed(claim)
        } else {
            RawStoreObjectPutClaimMatchState::Insert {
                target_entry_index: target_entry_index as u16,
            }
        });
        self.pending = None;
        self.finished = true;
        Ok(())
    }

    pub fn finish(self) -> Result<RawStoreObjectPutClaimMatch<'path>, RawStoreFormatError> {
        if !self.finished || self.pending.is_some() {
            return Err(RawStoreFormatError::TreeLookupWrongState);
        }
        match self
            .outcome
            .ok_or(RawStoreFormatError::TreeLookupWrongState)?
        {
            RawStoreObjectPutClaimMatchState::Insert { target_entry_index } => {
                let page_count = self.path_page_count;
                Ok(RawStoreObjectPutClaimMatch::Insert(
                    RawStoreObjectPutClaimInsertPath {
                        relation: self.relation,
                        intent: self.intent,
                        pages: &self.path_scratch[..page_count],
                        target_entry_index,
                    },
                ))
            }
            RawStoreObjectPutClaimMatchState::AlreadyClaimed(claim) => {
                for page in self.path_scratch[..self.path_page_count].iter_mut() {
                    page.fill(0);
                }
                Ok(RawStoreObjectPutClaimMatch::AlreadyClaimed(claim))
            }
        }
    }
}

/// Authenticated outcome of locating the exact internal claim targeted by ObjectRelease.
#[cfg(feature = "raw-store-format")]
pub enum RawStoreObjectReleaseClaimMatch<'path> {
    Ready(RawStoreObjectReleaseCowPath<'path>),
    NotFound,
}

/// Exact current Ref root-to-leaf source for deleting one domain-local internal claim.
#[cfg(feature = "raw-store-format")]
#[derive(PartialEq, Eq)]
pub struct RawStoreObjectReleaseCowPath<'path> {
    relation: RawStoreRefRelationClosure,
    intent: RawStoreObjectReleaseIntent,
    pages: &'path [[u8; RAW_STORE_PAGE_BYTES]],
    target_entry_index: u16,
    claim: RawStoreWalkedRefEntry,
}

#[cfg(feature = "raw-store-format")]
impl<'path> RawStoreObjectReleaseCowPath<'path> {
    pub const fn relation(&self) -> RawStoreRefRelationClosure {
        self.relation
    }

    pub const fn intent(&self) -> RawStoreObjectReleaseIntent {
        self.intent
    }

    pub const fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub const fn target_entry_index(&self) -> usize {
        self.target_entry_index as usize
    }

    pub const fn claim(&self) -> RawStoreWalkedRefEntry {
        self.claim
    }

    pub fn authorize(
        self,
        object: RawStoreWalkedObjectEntry,
        references: RawStoreObjectReferenceClosure,
        charge: RawStoreDomainChargeClosure,
    ) -> Result<RawStoreAuthorizedObjectReleasePath<'path>, RawStoreFormatError> {
        let relation = self.relation;
        let domain = self.intent.domain();
        let object_id = self.intent.object_id();
        let record_charge = u64::from(object.record_pages())
            .checked_mul(RAW_STORE_PAGE_BYTES as u64)
            .ok_or(RawStoreFormatError::InvalidChargedBytes)?;
        if self.claim.root() != relation.ref_root()
            || self.claim.domain_id() != domain.claim_tree_domain_raw()
            || self.claim.ref_key() != object_id
            || self.claim.object_id() != object_id
            || self.claim.ref_sequence() != 1
            || object.root() != relation.object_root()
            || object.object_id() != object_id
            || raw_store_logical_object_charge(object.payload_bytes()) != Some(record_charge)
            || references.store_id() != relation.store_id()
            || references.anchor_generation() != relation.anchor_generation()
            || references.committed_capacity_bytes() != relation.committed_capacity_bytes()
            || references.object_root() != relation.object_root()
            || references.ref_root() != relation.ref_root()
            || references.domain() != domain
            || references.object_id() != object_id
            || references.referenced()
            || charge.store_id() != relation.store_id()
            || charge.anchor_generation() != relation.anchor_generation()
            || charge.committed_capacity_bytes() != relation.committed_capacity_bytes()
            || charge.object_root() != relation.object_root()
            || charge.ref_root() != relation.ref_root()
            || charge.domain() != domain
            || charge.claim_count() == 0
        {
            return Err(RawStoreFormatError::InvalidEntryValue);
        }
        let new_domain_charged_bytes = charge
            .logical_charged_bytes()
            .checked_sub(record_charge)
            .ok_or(RawStoreFormatError::InvalidChargedBytes)?;
        let new_global_charged_bytes = relation
            .logical_charged_bytes()
            .checked_sub(record_charge)
            .ok_or(RawStoreFormatError::InvalidChargedBytes)?;
        Ok(RawStoreAuthorizedObjectReleasePath {
            path: self,
            object,
            references,
            charge,
            record_charge,
            new_domain_charged_bytes,
            new_global_charged_bytes,
        })
    }
}

#[cfg(feature = "raw-store-format")]
impl core::fmt::Debug for RawStoreObjectReleaseCowPath<'_> {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("RawStoreObjectReleaseCowPath")
            .field("relation", &self.relation)
            .field("intent", &self.intent)
            .field("page_count", &self.pages.len())
            .field("target_entry_index", &self.target_entry_index)
            .field("claim", &self.claim)
            .finish()
    }
}

/// ObjectRelease claim path after exact Object, reverse-reference and charge authorization.
#[cfg(feature = "raw-store-format")]
#[derive(Debug, PartialEq, Eq)]
pub struct RawStoreAuthorizedObjectReleasePath<'path> {
    path: RawStoreObjectReleaseCowPath<'path>,
    object: RawStoreWalkedObjectEntry,
    references: RawStoreObjectReferenceClosure,
    charge: RawStoreDomainChargeClosure,
    record_charge: u64,
    new_domain_charged_bytes: u64,
    new_global_charged_bytes: u64,
}

#[cfg(feature = "raw-store-format")]
impl<'path> RawStoreAuthorizedObjectReleasePath<'path> {
    pub const fn intent(&self) -> RawStoreObjectReleaseIntent {
        self.path.intent
    }

    pub const fn object(&self) -> RawStoreWalkedObjectEntry {
        self.object
    }

    pub const fn references(&self) -> RawStoreObjectReferenceClosure {
        self.references
    }

    pub const fn domain_charge(&self) -> RawStoreDomainChargeClosure {
        self.charge
    }

    pub const fn record_charge(&self) -> u64 {
        self.record_charge
    }

    pub const fn new_domain_charged_bytes(&self) -> u64 {
        self.new_domain_charged_bytes
    }

    pub const fn new_global_charged_bytes(&self) -> u64 {
        self.new_global_charged_bytes
    }

    pub fn plan_shape(self) -> Result<RawStoreRefCowShape<'path>, RawStoreFormatError> {
        RawStoreRefCowShape::new(RawStoreAuthorizedRefCowSource::ObjectRelease(self))
    }
}

/// Bounded exact-claim descent for ObjectRelease. Only an exact internal claim preserves path
/// bytes; NotFound scrubs every visited page.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreObjectReleaseClaimVerifier<'path> {
    relation: RawStoreRefRelationClosure,
    intent: RawStoreObjectReleaseIntent,
    pending: Option<RawStoreTreePageExpectation>,
    path_scratch: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    path_page_count: usize,
    target_entry_index: u16,
    claim: Option<RawStoreWalkedRefEntry>,
    finished: bool,
}

#[cfg(feature = "raw-store-format")]
impl<'path> RawStoreObjectReleaseClaimVerifier<'path> {
    fn new(
        anchor: RawStoreAnchor,
        ref_tree: Option<RawStoreTreeClosure>,
        relation: RawStoreRefRelationClosure,
        intent: RawStoreObjectReleaseIntent,
        path_scratch: &'path mut [[u8; RAW_STORE_PAGE_BYTES]],
    ) -> Result<Self, RawStoreFormatError> {
        if path_scratch.len() < RAW_STORE_TREE_PATH_MAX_PAGES {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }
        path_scratch.fill([0; RAW_STORE_PAGE_BYTES]);
        let root = raw_store_anchor_root(anchor, RawStoreTreeKind::Ref);
        if relation.store_id() != anchor.store_id
            || relation.anchor_generation() != anchor.anchor_generation
            || relation.committed_capacity_bytes() != anchor.committed_capacity_bytes
            || relation.object_root() != raw_store_anchor_root(anchor, RawStoreTreeKind::Object)
            || relation.ref_root() != root
            || intent.mutation_intent().store_id() != anchor.store_id
            || intent.mutation_intent().operation() != RawStoreTransactionOperation::ObjectRelease
            || !matches!(
                anchor.session_state,
                RawStoreSessionState::Open | RawStoreSessionState::RecoveredOpen
            )
        {
            return Err(RawStoreFormatError::InvalidTransaction);
        }
        let (pending, finished) = if root.is_empty() {
            if ref_tree.is_some() {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            (None, true)
        } else {
            let tree = ref_tree.ok_or(RawStoreFormatError::InvalidRoot)?;
            if tree.kind() != RawStoreTreeKind::Ref
                || tree.root_offset() != root.offset()
                || tree.root_digest() != root.digest()
                || !offset_digest_pair_is_valid(
                    root.offset(),
                    root.digest(),
                    anchor.committed_capacity_bytes,
                    false,
                )
            {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            (
                Some(RawStoreTreePageExpectation {
                    offset: root.offset(),
                    digest: root.digest(),
                    expected_level: 0,
                    has_expected_level: false,
                    lower: [0; 40],
                    has_lower: false,
                    upper: [0; 40],
                    has_upper: false,
                }),
                false,
            )
        };
        Ok(Self {
            relation,
            intent,
            pending,
            path_scratch,
            path_page_count: 0,
            target_entry_index: 0,
            claim: None,
            finished,
        })
    }

    pub fn next_request(&self) -> Result<Option<RawStoreTreePageRequest>, RawStoreFormatError> {
        if self.finished {
            return Ok(None);
        }
        self.pending
            .map(|expected| {
                Some(RawStoreTreePageRequest {
                    offset: expected.offset,
                    digest: expected.digest,
                })
            })
            .ok_or(RawStoreFormatError::TreeLookupWrongState)
    }

    pub fn consume(&mut self, page: &[u8]) -> Result<(), RawStoreFormatError> {
        if self.finished {
            return Err(RawStoreFormatError::TreeLookupWrongState);
        }
        let expected = self
            .pending
            .ok_or(RawStoreFormatError::TreeLookupWrongState)?;
        let view = RawStoreTreePageView::parse(page, self.relation.committed_capacity_bytes())?;
        if view.kind() != RawStoreTreeKind::Ref
            || view.self_offset() != expected.offset
            || !constant_time_eq::constant_time_eq_32(&view.page_digest(), &expected.digest)
            || expected.has_expected_level && view.level() != expected.expected_level
        {
            return Err(RawStoreFormatError::TreeLookupOutOfOrder);
        }
        let first_key: [u8; 40] = view.entry(0)[..40].try_into().unwrap();
        let last_key: [u8; 40] = view.entry(view.entry_count() as usize - 1)[..40]
            .try_into()
            .unwrap();
        if expected.has_lower
            && compare_tree_keys(RawStoreTreeKind::Ref, &first_key, &expected.lower)
                != core::cmp::Ordering::Greater
            || expected.has_upper && last_key != expected.upper
        {
            return Err(RawStoreFormatError::TreeWalkRange);
        }
        if self.path_page_count >= self.path_scratch.len()
            || self.path_page_count == 0 && usize::from(view.level()) + 1 > self.path_scratch.len()
        {
            return Err(RawStoreFormatError::TreeWalkCapacity);
        }

        let target = self.intent.claim_tree_key();
        let lower_bound_index = (0..view.entry_count() as usize).find(|index| {
            compare_tree_keys(RawStoreTreeKind::Ref, view.entry(*index), &target)
                != core::cmp::Ordering::Less
        });
        self.path_scratch[self.path_page_count].copy_from_slice(page);
        self.path_page_count += 1;
        if view.level() != 0 {
            let child_index = lower_bound_index.unwrap_or(view.entry_count() as usize - 1);
            let entry = view.entry(child_index);
            let (has_lower, lower) = if child_index == 0 {
                (expected.has_lower, expected.lower)
            } else {
                (true, view.entry(child_index - 1)[..40].try_into().unwrap())
            };
            self.pending = Some(RawStoreTreePageExpectation {
                offset: read_u64(entry, 40),
                digest: read_array(entry, 48),
                expected_level: view.level() - 1,
                has_expected_level: true,
                lower,
                has_lower,
                upper: entry[..40].try_into().unwrap(),
                has_upper: true,
            });
            return Ok(());
        }

        let Some(target_entry_index) = lower_bound_index.filter(|index| {
            compare_tree_keys(RawStoreTreeKind::Ref, view.entry(*index), &target)
                == core::cmp::Ordering::Equal
        }) else {
            self.pending = None;
            self.finished = true;
            return Ok(());
        };
        let entry = view.entry(target_entry_index);
        let claim = RawStoreWalkedRefEntry {
            root: self.relation.ref_root(),
            domain_id: read_u64(entry, 0),
            ref_key: read_array(entry, 8),
            object_id: read_array(entry, 40),
            ref_sequence: read_u64(entry, 72),
        };
        if claim.domain_id() != self.intent.domain().claim_tree_domain_raw()
            || claim.ref_key() != self.intent.object_id()
            || claim.object_id() != self.intent.object_id()
            || claim.ref_sequence() != 1
        {
            return Err(RawStoreFormatError::InvalidEntryValue);
        }
        self.target_entry_index = target_entry_index as u16;
        self.claim = Some(claim);
        self.pending = None;
        self.finished = true;
        Ok(())
    }

    pub fn finish(self) -> Result<RawStoreObjectReleaseClaimMatch<'path>, RawStoreFormatError> {
        if !self.finished || self.pending.is_some() {
            return Err(RawStoreFormatError::TreeLookupWrongState);
        }
        let Some(claim) = self.claim else {
            for page in self.path_scratch[..self.path_page_count].iter_mut() {
                page.fill(0);
            }
            return Ok(RawStoreObjectReleaseClaimMatch::NotFound);
        };
        let page_count = self.path_page_count;
        Ok(RawStoreObjectReleaseClaimMatch::Ready(
            RawStoreObjectReleaseCowPath {
                relation: self.relation,
                intent: self.intent,
                pages: &self.path_scratch[..page_count],
                target_entry_index: self.target_entry_index,
                claim,
            },
        ))
    }
}

/// One borrowed Ref leaf slice containing the exact entries of one tree-domain range.
///
/// The caller must keep the supplied page stable while using this view. The entries are data
/// facts rooted in the mounted Ref closure; whether they are business refs or internal claims is
/// fixed by `tree_domain_id` and never inferred from the caller's intended operation.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreRefDomainLeaf<'page> {
    page: RawStoreTreePageView<'page>,
    root: RawStoreRootPair,
    tree_domain_id: u64,
    start: usize,
    count: usize,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreRefDomainLeaf<'_> {
    pub const fn entry_count(&self) -> usize {
        self.count
    }

    pub fn entry(&self, index: usize) -> Option<RawStoreWalkedRefEntry> {
        if index >= self.count {
            return None;
        }
        let entry = self.page.entry(self.start + index);
        if read_u64(entry, 0) != self.tree_domain_id {
            return None;
        }
        Some(RawStoreWalkedRefEntry {
            root: self.root,
            domain_id: self.tree_domain_id,
            ref_key: read_array(entry, 8),
            object_id: read_array(entry, 40),
            ref_sequence: read_u64(entry, 72),
        })
    }
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy)]
struct RawStoreTreeCursorFrame {
    parent: RawStoreTreePageRequest,
    level: u8,
    child_index: u16,
    child: RawStoreTreePageRequest,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreTreeCursorFrame {
    const EMPTY: Self = Self {
        parent: RawStoreTreePageRequest {
            offset: 0,
            digest: [0; 32],
        },
        level: 0,
        child_index: 0,
        child: RawStoreTreePageRequest {
            offset: 0,
            digest: [0; 32],
        },
    };
}

#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RawStoreTreeCursorMode {
    LowerBound,
    Leftmost,
    Ascend,
}

/// Reusable authenticated cursor over one exact Ref tree-domain range.
///
/// It retains only a bounded root path. Crossing a leaf boundary re-authenticates the nearest
/// parent with a remaining child before descending that child's left edge; no sibling pointer or
/// caller-provided continuation can enter the scan.
#[cfg(feature = "raw-store-format")]
struct RawStoreRefDomainRangeCursor {
    relation: RawStoreRefRelationClosure,
    tree_domain_id: u64,
    pending: Option<RawStoreTreePageRequest>,
    expected_level: Option<u8>,
    frames: [RawStoreTreeCursorFrame; RAW_STORE_MAX_TREE_LEVEL as usize],
    frame_count: usize,
    cursor_mode: RawStoreTreeCursorMode,
    traversal_finished: bool,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreRefDomainRangeCursor {
    fn new(
        relation: RawStoreRefRelationClosure,
        tree_domain_id: u64,
        ref_tree: Option<RawStoreTreeClosure>,
    ) -> Result<Self, RawStoreFormatError> {
        if RawStoreDomainId::new(tree_domain_id).is_none()
            && RawStoreDomainId::from_claim_tree_domain(tree_domain_id).is_none()
        {
            return Err(RawStoreFormatError::InvalidEntryKey);
        }
        let (pending, traversal_finished) = if relation.ref_root().is_empty() {
            if ref_tree.is_some() {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            (None, true)
        } else {
            let tree = ref_tree.ok_or(RawStoreFormatError::InvalidRoot)?;
            let root = RawStoreRootPair {
                offset: tree.root_offset(),
                digest: tree.root_digest(),
            };
            if tree.kind() != RawStoreTreeKind::Ref
                || root != relation.ref_root()
                || !offset_digest_pair_is_valid(
                    root.offset(),
                    root.digest(),
                    relation.committed_capacity_bytes(),
                    false,
                )
            {
                return Err(RawStoreFormatError::InvalidRoot);
            }
            let lower = raw_store_ref_domain_bound(tree_domain_id, false);
            let upper = raw_store_ref_domain_bound(tree_domain_id, true);
            if compare_tree_keys(RawStoreTreeKind::Ref, &tree.last_key(), &lower)
                == core::cmp::Ordering::Less
                || compare_tree_keys(RawStoreTreeKind::Ref, &tree.first_key(), &upper)
                    == core::cmp::Ordering::Greater
            {
                (None, true)
            } else {
                (
                    Some(RawStoreTreePageRequest {
                        offset: root.offset(),
                        digest: root.digest(),
                    }),
                    false,
                )
            }
        };
        Ok(Self {
            relation,
            tree_domain_id,
            pending,
            expected_level: None,
            frames: [RawStoreTreeCursorFrame::EMPTY; RAW_STORE_MAX_TREE_LEVEL as usize],
            frame_count: 0,
            cursor_mode: RawStoreTreeCursorMode::LowerBound,
            traversal_finished,
        })
    }

    fn next_request(&self) -> Result<Option<RawStoreTreePageRequest>, RawStoreFormatError> {
        if self.traversal_finished {
            return Ok(None);
        }
        self.pending
            .map(Some)
            .ok_or(RawStoreFormatError::TreeLookupWrongState)
    }

    fn consume<'page>(
        &mut self,
        page: &'page [u8],
    ) -> Result<Option<RawStoreRefDomainLeaf<'page>>, RawStoreFormatError> {
        if self.traversal_finished {
            return Err(RawStoreFormatError::TreeLookupWrongState);
        }
        let expected = self
            .pending
            .ok_or(RawStoreFormatError::TreeLookupWrongState)?;
        let view = RawStoreTreePageView::parse(page, self.relation.committed_capacity_bytes())?;
        if view.kind() != RawStoreTreeKind::Ref
            || view.self_offset() != expected.offset()
            || !constant_time_eq::constant_time_eq_32(&view.page_digest(), &expected.digest())
            || self
                .expected_level
                .is_some_and(|expected_level| view.level() != expected_level)
        {
            return Err(RawStoreFormatError::TreeLookupOutOfOrder);
        }

        let lower = raw_store_ref_domain_bound(self.tree_domain_id, false);
        if view.level() != 0 {
            if self.cursor_mode == RawStoreTreeCursorMode::Ascend {
                let frame_index = self
                    .frame_count
                    .checked_sub(1)
                    .ok_or(RawStoreFormatError::TreeLookupWrongState)?;
                let frame = self.frames[frame_index];
                let current_index = usize::from(frame.child_index);
                if current_index >= view.entry_count() as usize {
                    return Err(RawStoreFormatError::TreeLookupWrongState);
                }
                let current_entry = view.entry(current_index);
                if frame.parent != expected
                    || frame.level != view.level()
                    || read_u64(current_entry, 40) != frame.child.offset()
                    || !constant_time_eq::constant_time_eq_32(
                        &read_array(current_entry, 48),
                        &frame.child.digest(),
                    )
                {
                    return Err(RawStoreFormatError::TreeLookupOutOfOrder);
                }
                let next_index = current_index + 1;
                if next_index < view.entry_count() as usize {
                    let entry = view.entry(next_index);
                    let child = RawStoreTreePageRequest {
                        offset: read_u64(entry, 40),
                        digest: read_array(entry, 48),
                    };
                    self.frames[frame_index].child_index = next_index as u16;
                    self.frames[frame_index].child = child;
                    self.pending = Some(child);
                    self.expected_level = Some(view.level() - 1);
                    self.cursor_mode = RawStoreTreeCursorMode::Leftmost;
                } else {
                    self.frames[frame_index] = RawStoreTreeCursorFrame::EMPTY;
                    self.frame_count = frame_index;
                    self.schedule_successor();
                }
                return Ok(None);
            }

            let child_index = match self.cursor_mode {
                RawStoreTreeCursorMode::LowerBound => {
                    (0..view.entry_count() as usize).find(|index| {
                        compare_tree_keys(RawStoreTreeKind::Ref, view.entry(*index), &lower)
                            != core::cmp::Ordering::Less
                    })
                }
                RawStoreTreeCursorMode::Leftmost => Some(0),
                RawStoreTreeCursorMode::Ascend => unreachable!("handled above"),
            };
            let Some(child_index) = child_index else {
                self.close_traversal();
                return Ok(None);
            };
            if self.frame_count >= self.frames.len() {
                return Err(RawStoreFormatError::TreeWalkCapacity);
            }
            let entry = view.entry(child_index);
            let child = RawStoreTreePageRequest {
                offset: read_u64(entry, 40),
                digest: read_array(entry, 48),
            };
            self.frames[self.frame_count] = RawStoreTreeCursorFrame {
                parent: expected,
                level: view.level(),
                child_index: child_index as u16,
                child,
            };
            self.frame_count += 1;
            self.pending = Some(child);
            self.expected_level = Some(view.level() - 1);
            return Ok(None);
        }
        if self.cursor_mode == RawStoreTreeCursorMode::Ascend {
            return Err(RawStoreFormatError::TreeLookupOutOfOrder);
        }

        let entry_count = view.entry_count() as usize;
        let start = (0..entry_count)
            .find(|index| read_u64(view.entry(*index), 0) >= self.tree_domain_id)
            .unwrap_or(entry_count);
        let end = (start..entry_count)
            .find(|index| read_u64(view.entry(*index), 0) != self.tree_domain_id)
            .unwrap_or(entry_count);
        if end < entry_count {
            self.close_traversal();
        } else {
            self.schedule_successor();
        }
        Ok((end != start).then_some(RawStoreRefDomainLeaf {
            page: view,
            root: self.relation.ref_root(),
            tree_domain_id: self.tree_domain_id,
            start,
            count: end - start,
        }))
    }

    const fn is_finished(&self) -> bool {
        self.traversal_finished && self.pending.is_none() && self.frame_count == 0
    }

    fn schedule_successor(&mut self) {
        if self.frame_count == 0 {
            self.close_traversal();
            return;
        }
        let frame = self.frames[self.frame_count - 1];
        self.pending = Some(frame.parent);
        self.expected_level = Some(frame.level);
        self.cursor_mode = RawStoreTreeCursorMode::Ascend;
        self.traversal_finished = false;
    }

    fn close_traversal(&mut self) {
        self.frames.fill(RawStoreTreeCursorFrame::EMPTY);
        self.frame_count = 0;
        self.pending = None;
        self.expected_level = None;
        self.traversal_finished = true;
    }
}

/// Complete scan of one base domain's business Ref range for an ObjectRelease target.
///
/// A true `referenced` result proves Conflict from authenticated current-root data. A false result
/// is useful only after `finish` has proved that the entire exact domain range was consumed.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreObjectReferenceVerifier {
    relation: RawStoreRefRelationClosure,
    domain: RawStoreDomainId,
    object_id: [u8; 32],
    cursor: RawStoreRefDomainRangeCursor,
    observed_business_refs: u64,
    business_ref_hasher: blake3::Hasher,
    referenced: bool,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectReferenceVerifier {
    pub fn new(
        relation: RawStoreRefRelationClosure,
        domain: RawStoreDomainId,
        object_id: [u8; 32],
        ref_tree: Option<RawStoreTreeClosure>,
    ) -> Result<Self, RawStoreFormatError> {
        if digest_is_zero(&object_id) {
            return Err(RawStoreFormatError::InvalidEntryValue);
        }
        if relation.ref_root().is_empty()
            && (relation.business_ref_count() != 0
                || relation.object_claim_count() != 0
                || relation.logical_charged_bytes() != 0)
        {
            return Err(RawStoreFormatError::InvalidRoot);
        }
        let cursor = RawStoreRefDomainRangeCursor::new(relation, domain.raw(), ref_tree)?;
        Ok(Self {
            relation,
            domain,
            object_id,
            cursor,
            observed_business_refs: 0,
            business_ref_hasher: raw_store_domain_business_ref_set_hasher(
                relation, domain, object_id,
            ),
            referenced: false,
        })
    }

    pub fn next_request(&self) -> Result<Option<RawStoreTreePageRequest>, RawStoreFormatError> {
        self.cursor.next_request()
    }

    pub fn consume(&mut self, page: &[u8]) -> Result<(), RawStoreFormatError> {
        let leaf = self.cursor.consume(page)?;
        let Some(leaf) = leaf else {
            return Ok(());
        };
        let next_count = self
            .observed_business_refs
            .checked_add(leaf.entry_count() as u64)
            .filter(|count| *count <= self.relation.business_ref_count())
            .ok_or(RawStoreFormatError::PhysicalPageClaimMismatch)?;
        for index in 0..leaf.entry_count() {
            let reference = leaf
                .entry(index)
                .ok_or(RawStoreFormatError::InvalidEntryValue)?;
            if reference.root() != self.relation.ref_root()
                || reference.domain_id() != self.domain.raw()
                || reference.ref_sequence() > self.relation.anchor_generation()
            {
                return Err(RawStoreFormatError::InvalidEntryValue);
            }
            raw_store_hash_ref_entry(&mut self.business_ref_hasher, reference);
            self.referenced |=
                constant_time_eq::constant_time_eq_32(&reference.object_id(), &self.object_id);
        }
        self.observed_business_refs = next_count;
        Ok(())
    }

    pub fn finish(&self) -> Result<RawStoreObjectReferenceClosure, RawStoreFormatError> {
        if !self.cursor.is_finished() {
            return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
        }
        Ok(RawStoreObjectReferenceClosure {
            store_id: self.relation.store_id(),
            anchor_generation: self.relation.anchor_generation(),
            committed_capacity_bytes: self.relation.committed_capacity_bytes(),
            object_root: self.relation.object_root(),
            ref_root: self.relation.ref_root(),
            domain: self.domain,
            object_id: self.object_id,
            observed_business_refs: self.observed_business_refs,
            business_ref_set_digest: *self.business_ref_hasher.finalize().as_bytes(),
            referenced: self.referenced,
        })
    }
}

/// Current-generation proof that one complete base-domain Ref range does or does not reference an
/// exact object. It is data, not release or write authority.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreObjectReferenceClosure {
    store_id: [u8; 32],
    anchor_generation: u64,
    committed_capacity_bytes: u64,
    object_root: RawStoreRootPair,
    ref_root: RawStoreRootPair,
    domain: RawStoreDomainId,
    object_id: [u8; 32],
    observed_business_refs: u64,
    business_ref_set_digest: [u8; 32],
    referenced: bool,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreObjectReferenceClosure {
    pub const fn store_id(self) -> [u8; 32] {
        self.store_id
    }

    pub const fn anchor_generation(self) -> u64 {
        self.anchor_generation
    }

    pub const fn committed_capacity_bytes(self) -> u64 {
        self.committed_capacity_bytes
    }

    pub const fn object_root(self) -> RawStoreRootPair {
        self.object_root
    }

    pub const fn ref_root(self) -> RawStoreRootPair {
        self.ref_root
    }

    pub const fn domain(self) -> RawStoreDomainId {
        self.domain
    }

    pub const fn object_id(self) -> [u8; 32] {
        self.object_id
    }

    pub const fn observed_business_refs(self) -> u64 {
        self.observed_business_refs
    }

    pub const fn business_ref_set_digest(self) -> [u8; 32] {
        self.business_ref_set_digest
    }

    pub const fn referenced(self) -> bool {
        self.referenced
    }
}

/// Authenticated per-domain claim range and logical-charge verifier.
///
/// Every claim discovered by the shared range cursor must be paired with its exact current Object
/// entry before the charge can close.
#[cfg(feature = "raw-store-format")]
pub struct RawStoreDomainChargeVerifier {
    relation: RawStoreRefRelationClosure,
    domain: RawStoreDomainId,
    cursor: RawStoreRefDomainRangeCursor,
    discovered_claims: u64,
    observed_claims: u64,
    discovered_hasher: blake3::Hasher,
    observed_hasher: blake3::Hasher,
    logical_charged_bytes: u64,
    last_observed_object_id: [u8; 32],
    has_observed_object: bool,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreDomainChargeVerifier {
    pub fn new(
        relation: RawStoreRefRelationClosure,
        domain: RawStoreDomainId,
        ref_tree: Option<RawStoreTreeClosure>,
    ) -> Result<Self, RawStoreFormatError> {
        let discovered_hasher = raw_store_domain_claim_set_hasher(relation, domain);
        let observed_hasher = raw_store_domain_claim_set_hasher(relation, domain);
        if relation.ref_root().is_empty()
            && (relation.business_ref_count() != 0
                || relation.object_claim_count() != 0
                || relation.logical_charged_bytes() != 0)
        {
            return Err(RawStoreFormatError::InvalidRoot);
        }
        let cursor =
            RawStoreRefDomainRangeCursor::new(relation, domain.claim_tree_domain_raw(), ref_tree)?;
        Ok(Self {
            relation,
            domain,
            cursor,
            discovered_claims: 0,
            observed_claims: 0,
            discovered_hasher,
            observed_hasher,
            logical_charged_bytes: 0,
            last_observed_object_id: [0; 32],
            has_observed_object: false,
        })
    }

    pub fn next_request(&self) -> Result<Option<RawStoreTreePageRequest>, RawStoreFormatError> {
        self.cursor.next_request()
    }

    pub fn consume<'page>(
        &mut self,
        page: &'page [u8],
    ) -> Result<Option<RawStoreRefDomainLeaf<'page>>, RawStoreFormatError> {
        let leaf = self.cursor.consume(page)?;
        let count = leaf.as_ref().map_or(0, RawStoreRefDomainLeaf::entry_count);
        let next_discovered = self
            .discovered_claims
            .checked_add(count as u64)
            .ok_or(RawStoreFormatError::InvalidChargedBytes)?;
        if next_discovered > self.relation.object_claim_count() {
            return Err(RawStoreFormatError::InvalidChargedBytes);
        }
        if let Some(leaf) = &leaf {
            for index in 0..leaf.entry_count() {
                let claim = leaf
                    .entry(index)
                    .ok_or(RawStoreFormatError::InvalidEntryValue)?;
                raw_store_hash_domain_claim_entry(&mut self.discovered_hasher, claim);
            }
        }
        self.discovered_claims = next_discovered;
        Ok(leaf)
    }

    pub fn observe_claim_object(
        &mut self,
        claim: RawStoreWalkedRefEntry,
        object: RawStoreWalkedObjectEntry,
    ) -> Result<(), RawStoreFormatError> {
        let expected_charge = raw_store_logical_object_charge(object.payload_bytes())
            .ok_or(RawStoreFormatError::InvalidChargedBytes)?;
        let record_charge = u64::from(object.record_pages())
            .checked_mul(RAW_STORE_PAGE_BYTES as u64)
            .ok_or(RawStoreFormatError::InvalidChargedBytes)?;
        let next_observed = self
            .observed_claims
            .checked_add(1)
            .ok_or(RawStoreFormatError::InvalidChargedBytes)?;
        let next_charge = self
            .logical_charged_bytes
            .checked_add(record_charge)
            .ok_or(RawStoreFormatError::InvalidChargedBytes)?;
        if claim.root() != self.relation.ref_root()
            || claim.domain_id() != self.domain.claim_tree_domain_raw()
            || claim.ref_key() != claim.object_id()
            || claim.ref_sequence() != 1
            || object.root() != self.relation.object_root()
            || object.object_id() != claim.object_id()
            || record_charge != expected_charge
            || next_observed > self.discovered_claims
            || next_charge > self.relation.logical_charged_bytes()
            || self.has_observed_object && self.last_observed_object_id >= object.object_id()
        {
            return Err(RawStoreFormatError::InvalidEntryValue);
        }
        raw_store_hash_domain_claim_entry(&mut self.observed_hasher, claim);
        self.observed_claims = next_observed;
        self.logical_charged_bytes = next_charge;
        self.last_observed_object_id = object.object_id();
        self.has_observed_object = true;
        Ok(())
    }

    pub fn finish(&self) -> Result<RawStoreDomainChargeClosure, RawStoreFormatError> {
        let discovered_digest = *self.discovered_hasher.finalize().as_bytes();
        let observed_digest = *self.observed_hasher.finalize().as_bytes();
        if !self.cursor.is_finished()
            || self.discovered_claims != self.observed_claims
            || !constant_time_eq::constant_time_eq_32(&discovered_digest, &observed_digest)
        {
            return Err(RawStoreFormatError::IncompletePhysicalPageClaims);
        }
        Ok(RawStoreDomainChargeClosure {
            store_id: self.relation.store_id(),
            anchor_generation: self.relation.anchor_generation(),
            committed_capacity_bytes: self.relation.committed_capacity_bytes(),
            object_root: self.relation.object_root(),
            ref_root: self.relation.ref_root(),
            domain: self.domain,
            claim_count: self.observed_claims,
            claim_set_digest: discovered_digest,
            logical_charged_bytes: self.logical_charged_bytes,
        })
    }
}

/// Current-generation logical charge for one base domain. This fact grants no store authority.
#[cfg(feature = "raw-store-format")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawStoreDomainChargeClosure {
    store_id: [u8; 32],
    anchor_generation: u64,
    committed_capacity_bytes: u64,
    object_root: RawStoreRootPair,
    ref_root: RawStoreRootPair,
    domain: RawStoreDomainId,
    claim_count: u64,
    claim_set_digest: [u8; 32],
    logical_charged_bytes: u64,
}

#[cfg(feature = "raw-store-format")]
impl RawStoreDomainChargeClosure {
    pub const fn store_id(self) -> [u8; 32] {
        self.store_id
    }

    pub const fn anchor_generation(self) -> u64 {
        self.anchor_generation
    }

    pub const fn committed_capacity_bytes(self) -> u64 {
        self.committed_capacity_bytes
    }

    pub const fn object_root(self) -> RawStoreRootPair {
        self.object_root
    }

    pub const fn ref_root(self) -> RawStoreRootPair {
        self.ref_root
    }

    pub const fn domain(self) -> RawStoreDomainId {
        self.domain
    }

    pub const fn claim_count(self) -> u64 {
        self.claim_count
    }

    pub const fn claim_set_digest(self) -> [u8; 32] {
        self.claim_set_digest
    }

    pub const fn logical_charged_bytes(self) -> u64 {
        self.logical_charged_bytes
    }
}

#[cfg(feature = "raw-store-format")]
fn raw_store_ref_domain_bound(tree_domain_id: u64, upper: bool) -> [u8; 40] {
    let mut key = [0u8; 40];
    put_u64(&mut key, 0, tree_domain_id);
    if upper {
        key[8..].fill(u8::MAX);
    }
    key
}

#[cfg(feature = "raw-store-format")]
fn raw_store_domain_claim_set_hasher(
    relation: RawStoreRefRelationClosure,
    domain: RawStoreDomainId,
) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    hasher.update(RAW_STORE_DOMAIN_CLAIM_SET_DIGEST_DOMAIN);
    hasher.update(&relation.store_id());
    hasher.update(&relation.anchor_generation().to_le_bytes());
    hasher.update(&relation.object_root().offset().to_le_bytes());
    hasher.update(&relation.object_root().digest());
    hasher.update(&relation.ref_root().offset().to_le_bytes());
    hasher.update(&relation.ref_root().digest());
    hasher.update(&domain.claim_tree_domain_raw().to_le_bytes());
    hasher
}

#[cfg(feature = "raw-store-format")]
fn raw_store_domain_business_ref_set_hasher(
    relation: RawStoreRefRelationClosure,
    domain: RawStoreDomainId,
    object_id: [u8; 32],
) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    hasher.update(RAW_STORE_DOMAIN_BUSINESS_REF_SET_DIGEST_DOMAIN);
    hasher.update(&relation.store_id());
    hasher.update(&relation.anchor_generation().to_le_bytes());
    hasher.update(&relation.object_root().offset().to_le_bytes());
    hasher.update(&relation.object_root().digest());
    hasher.update(&relation.ref_root().offset().to_le_bytes());
    hasher.update(&relation.ref_root().digest());
    hasher.update(&domain.raw().to_le_bytes());
    hasher.update(&object_id);
    hasher
}

#[cfg(feature = "raw-store-format")]
fn raw_store_hash_domain_claim_entry(hasher: &mut blake3::Hasher, claim: RawStoreWalkedRefEntry) {
    raw_store_hash_ref_entry(hasher, claim);
}

#[cfg(feature = "raw-store-format")]
fn raw_store_hash_ref_entry(hasher: &mut blake3::Hasher, reference: RawStoreWalkedRefEntry) {
    hasher.update(&reference.domain_id().to_le_bytes());
    hasher.update(&reference.ref_key());
    hasher.update(&reference.object_id());
    hasher.update(&reference.ref_sequence().to_le_bytes());
}

fn validate_session_facts(
    state: RawStoreSessionState,
    session_sequence: u64,
    clean_session_sequence: u64,
    unclean_recovery_count: u64,
) -> Result<(), RawStoreFormatError> {
    match state {
        RawStoreSessionState::Closed if clean_session_sequence != session_sequence => {
            Err(RawStoreFormatError::InvalidSession)
        }
        RawStoreSessionState::Open | RawStoreSessionState::RecoveredOpen
            if session_sequence == 0 || clean_session_sequence >= session_sequence =>
        {
            Err(RawStoreFormatError::InvalidSession)
        }
        RawStoreSessionState::RecoveredOpen if unclean_recovery_count == 0 => {
            Err(RawStoreFormatError::InvalidSession)
        }
        _ => Ok(()),
    }
}

fn validate_capacity_facts(
    committed_capacity_bytes: u64,
    allocation_cursor: u64,
    charged_bytes: u64,
) -> Result<(), RawStoreFormatError> {
    if committed_capacity_bytes < RAW_STORE_MINIMUM_CAPACITY_BYTES
        || committed_capacity_bytes % RAW_STORE_SEGMENT_BYTES != 0
    {
        return Err(RawStoreFormatError::InvalidCommittedCapacity);
    }
    if allocation_cursor < RAW_STORE_ARENA_OFFSET
        || allocation_cursor % RAW_STORE_PAGE_BYTES as u64 != 0
        || allocation_cursor > committed_capacity_bytes
        || allocation_cursor < committed_capacity_bytes
            && allocation_cursor % RAW_STORE_SEGMENT_BYTES == 0
    {
        return Err(RawStoreFormatError::InvalidAllocationCursor);
    }
    if charged_bytes == 0
        || charged_bytes % RAW_STORE_PAGE_BYTES as u64 != 0
        || charged_bytes > committed_capacity_bytes - RAW_STORE_ARENA_OFFSET
    {
        return Err(RawStoreFormatError::InvalidChargedBytes);
    }
    Ok(())
}

const fn logical_block_bytes_is_supported(bytes: u32) -> bool {
    matches!(bytes, 512 | 1024 | 2048 | 4096)
}

fn offset_digest_pair_is_valid(
    offset: u64,
    digest: [u8; 32],
    capacity: u64,
    zero_allowed: bool,
) -> bool {
    if offset == 0 {
        return zero_allowed && digest_is_zero(&digest);
    }
    offset >= RAW_STORE_ARENA_OFFSET
        && offset % RAW_STORE_PAGE_BYTES as u64 == 0
        && offset % RAW_STORE_SEGMENT_BYTES != 0
        && offset
            .checked_add(RAW_STORE_PAGE_BYTES as u64)
            .is_some_and(|end| end <= capacity)
        && !digest_is_zero(&digest)
}

fn digest_is_zero(digest: &[u8; 32]) -> bool {
    digest.iter().all(|byte| *byte == 0)
}

fn read_array(bytes: &[u8], offset: usize) -> [u8; 32] {
    let mut value = [0u8; 32];
    value.copy_from_slice(&bytes[offset..offset + 32]);
    value
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(
        bytes[offset..offset + 2]
            .try_into()
            .expect("fixed anchor field"),
    )
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(
        bytes[offset..offset + 4]
            .try_into()
            .expect("fixed anchor field"),
    )
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(
        bytes[offset..offset + 8]
            .try_into()
            .expect("fixed anchor field"),
    )
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    extern crate std;

    #[cfg(feature = "raw-store-format")]
    use std::boxed::Box;

    use super::*;

    fn geometry() -> RawStoreGeometry {
        RawStoreGeometry::from_blocks(64 * 1024 * 1024 / 512, 512).unwrap()
    }

    fn formatter_anchor() -> RawStoreAnchor {
        RawStoreAnchor {
            logical_block_bytes: 512,
            session_state: RawStoreSessionState::Closed,
            store_id: [0x51; 32],
            anchor_generation: 1,
            session_sequence: 0,
            clean_session_sequence: 0,
            unclean_recovery_count: 0,
            committed_capacity_bytes: 16 * 1024 * 1024,
            allocation_cursor: RAW_STORE_ARENA_OFFSET + 2 * RAW_STORE_PAGE_BYTES as u64,
            last_transaction_offset: 0,
            last_transaction_digest: [0; 32],
            allocation_root_offset: RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64,
            allocation_root_digest: [0x61; 32],
            object_root_offset: 0,
            object_root_digest: [0; 32],
            ref_root_offset: 0,
            ref_root_digest: [0; 32],
            receipt_root_offset: 0,
            receipt_root_digest: [0; 32],
            charged_bytes: 2 * RAW_STORE_PAGE_BYTES as u64,
        }
    }

    fn committed_anchor(generation: u64) -> RawStoreAnchor {
        RawStoreAnchor {
            session_state: RawStoreSessionState::Open,
            anchor_generation: generation,
            session_sequence: 1,
            clean_session_sequence: 0,
            last_transaction_offset: RAW_STORE_ARENA_OFFSET + 2 * RAW_STORE_PAGE_BYTES as u64,
            last_transaction_digest: [0x71; 32],
            object_root_offset: RAW_STORE_ARENA_OFFSET + 3 * RAW_STORE_PAGE_BYTES as u64,
            object_root_digest: [0x81; 32],
            ..formatter_anchor()
        }
    }

    #[test]
    fn physical_headroom_excludes_future_segment_headers_and_reaches_zero() {
        let mut anchor = committed_anchor(1);
        anchor.committed_capacity_bytes = RAW_STORE_MINIMUM_CAPACITY_BYTES;
        let last_two_segments = anchor.committed_capacity_bytes - 2 * RAW_STORE_SEGMENT_BYTES;
        anchor.allocation_cursor = last_two_segments + RAW_STORE_PAGE_BYTES as u64;
        assert_eq!(
            anchor.remaining_allocatable_bytes(),
            Some(2 * (RAW_STORE_SEGMENT_BYTES - RAW_STORE_PAGE_BYTES as u64))
        );
        anchor.allocation_cursor =
            last_two_segments + RAW_STORE_SEGMENT_BYTES - RAW_STORE_PAGE_BYTES as u64;
        assert_eq!(
            anchor.remaining_allocatable_bytes(),
            Some(RAW_STORE_SEGMENT_BYTES)
        );
        anchor.allocation_cursor = last_two_segments + RAW_STORE_SEGMENT_BYTES;
        assert_eq!(anchor.remaining_allocatable_bytes(), None);
        anchor.allocation_cursor += RAW_STORE_PAGE_BYTES as u64;
        assert_eq!(
            anchor.remaining_allocatable_bytes(),
            Some(RAW_STORE_SEGMENT_BYTES - RAW_STORE_PAGE_BYTES as u64)
        );
        anchor.allocation_cursor = anchor.committed_capacity_bytes;
        assert_eq!(anchor.remaining_allocatable_bytes(), Some(0));
    }

    #[cfg(feature = "raw-store-format")]
    fn admitted_for_receipt_layout<'scratch>(
        mut anchor: RawStoreAnchor,
        scratch: &'scratch mut [RawStoreSegmentPageLedger],
        receipt_closure: Option<RawStoreTreeClosure>,
    ) -> RawStoreAdmittedGeneration<'scratch> {
        let occupied_before_cursor = raw_store_segment_data_page_index(anchor.allocation_cursor)
            .unwrap()
            .saturating_sub(1);
        let segment_count = scratch.len() as u64;
        let charged_pages = segment_count + occupied_before_cursor as u64;
        anchor.charged_bytes = charged_pages * RAW_STORE_PAGE_BYTES as u64;
        let mut physical = RawStorePhysicalPageLedger::new(0, anchor, scratch).unwrap();
        for (segment_index, segment) in physical.segments.iter_mut().enumerate() {
            segment.segment_generation = 1;
            segment.activated_anchor_generation = usize::from(segment_index == 0) as u64;
            segment.header_digest = [0x80 + segment_index as u8; 32];
            segment.expected_live_pages = if segment_index == 0 {
                occupied_before_cursor as u16
            } else {
                0
            };
            segment.expected_charged_pages = segment.expected_live_pages + 1;
            segment.observed_live_pages = segment.expected_live_pages;
            segment.state = if segment_index == 0 {
                RawStoreSegmentState::Active as u8
            } else {
                RawStoreSegmentState::Free as u8
            };
            segment.inventory_present = true;
        }
        physical.segments[0].claims[..occupied_before_cursor]
            .fill(RAW_STORE_PAGE_ROLE_ALLOCATION_TREE | RAW_STORE_PAGE_CLAIM_CURRENT);
        let receipt = &mut physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Receipt)];
        receipt.closed = true;
        receipt.closure = receipt_closure;
        RawStoreAdmittedGeneration {
            physical,
            closure: RawStorePhysicalPageClosure {
                store_id: anchor.store_id,
                anchor_generation: anchor.anchor_generation,
                transaction_offset: anchor.last_transaction_offset,
                transaction_digest: anchor.last_transaction_digest,
                write_set_page_count: 0,
                write_set_digest: [0; 32],
                segment_count,
                live_pages: occupied_before_cursor as u64,
                charged_pages,
            },
        }
    }

    #[cfg(feature = "raw-store-format")]
    fn admitted_for_ref_layout<'scratch>(
        anchor: RawStoreAnchor,
        scratch: &'scratch mut [RawStoreSegmentPageLedger],
        receipt_closure: Option<RawStoreTreeClosure>,
        ref_closure: Option<RawStoreTreeClosure>,
    ) -> RawStoreAdmittedGeneration<'scratch> {
        let mut admitted = admitted_for_receipt_layout(anchor, scratch, receipt_closure);
        let reference =
            &mut admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Ref)];
        reference.closed = true;
        reference.closure = ref_closure;
        admitted
    }

    fn repair_crc(page: &mut [u8; RAW_STORE_PAGE_BYTES]) {
        let crc = crc32c(&page[..RAW_STORE_ANCHOR_CRC_OFFSET]);
        put_u32(page, RAW_STORE_ANCHOR_CRC_OFFSET, crc);
    }

    #[test]
    fn store_domains_and_logical_object_charge_are_canonical() {
        let domain = RawStoreDomainId::new(7).unwrap();
        assert_eq!(domain.raw(), 7);
        assert_eq!(
            RawStoreDomainId::from_claim_tree_domain(domain.claim_tree_domain_raw()),
            Some(domain)
        );
        assert_eq!(RawStoreDomainId::new(0), None);
        assert_eq!(
            RawStoreDomainId::new(RAW_STORE_INTERNAL_CLAIM_DOMAIN_BIT),
            None
        );
        assert_eq!(
            RawStoreDomainId::from_claim_tree_domain(RAW_STORE_INTERNAL_CLAIM_DOMAIN_BIT),
            None
        );
        assert_eq!(raw_store_logical_object_charge(0), Some(8192));
        assert_eq!(raw_store_logical_object_charge(4096), Some(8192));
        assert_eq!(raw_store_logical_object_charge(4097), Some(12288));
        assert_eq!(
            raw_store_logical_object_charge(RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES + 1),
            None
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn mutation_intents_bind_semantics_but_not_stream_chunking() {
        let store_id = [0x21; 32];
        let domain = RawStoreDomainId::new(7).unwrap();
        let object = [0x31; 32];
        let put = RawStoreObjectPutIntent::new(store_id, domain, 9, object, 8192)
            .unwrap()
            .mutation_intent();
        assert_eq!(put.store_id(), store_id);
        assert_eq!(put.domain(), domain);
        assert_eq!(put.operation(), RawStoreTransactionOperation::ObjectPut);
        assert_eq!(put.operation_id(), 9);
        assert_eq!(
            put,
            RawStoreObjectPutIntent::new(store_id, domain, 9, object, 8192)
                .unwrap()
                .mutation_intent()
        );
        assert_ne!(
            put.request_digest(),
            RawStoreObjectPutIntent::new(store_id, domain, 9, object, 8193)
                .unwrap()
                .mutation_intent()
                .request_digest()
        );
        assert_ne!(
            put.request_digest(),
            RawStoreObjectPutIntent::new(store_id, domain, 10, object, 8192)
                .unwrap()
                .mutation_intent()
                .request_digest()
        );

        let cas = RawStoreMutationIntent::ref_compare_exchange(
            store_id, domain, 10, [0x41; 32], [0; 32], 0, [0x42; 32],
        )
        .unwrap();
        assert_eq!(
            cas.operation(),
            RawStoreTransactionOperation::RefCompareExchange
        );
        assert!(RawStoreMutationIntent::ref_compare_exchange(
            store_id, domain, 10, [0x41; 32], [0x43; 32], 0, [0x42; 32],
        )
        .is_none());
        assert!(RawStoreMutationIntent::ref_compare_exchange(
            store_id, domain, 10, [0x41; 32], [0; 32], 0, [0; 32],
        )
        .is_none());
        let release = RawStoreMutationIntent::object_release(store_id, domain, 11, object).unwrap();
        assert_ne!(cas.request_digest(), release.request_digest());
        assert!(RawStoreObjectPutIntent::new(store_id, domain, u64::MAX, object, 8192).is_none());
        assert!(RawStoreMutationIntent::ref_compare_exchange(
            store_id,
            domain,
            u64::MAX,
            [0x41; 32],
            [0; 32],
            0,
            [0x42; 32],
        )
        .is_none());
        assert!(
            RawStoreMutationIntent::object_release(store_id, domain, u64::MAX, object).is_none()
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_put_payload_binds_exact_pages_tail_and_whole_identity() {
        let store_id = [0x21; 32];
        let domain = RawStoreDomainId::new(7).unwrap();
        let mut pages = [[0u8; RAW_STORE_PAGE_BYTES]; 2];
        pages[0].fill(0x41);
        pages[1][0] = 0x42;
        let object_id = object_id_for_pages(4097, &pages);
        let intent = RawStoreObjectPutIntent::new(store_id, domain, 9, object_id, 4097).unwrap();
        assert_eq!(intent.domain(), domain);
        assert_eq!(intent.expected_object_id(), object_id);
        assert_eq!(intent.total_bytes(), 4097);
        let verified = intent.verify_staged_payload(&pages).unwrap();
        assert_eq!(verified.intent(), intent);
        assert_eq!(verified.object_id(), object_id);
        assert_eq!(verified.payload_bytes(), 4097);
        assert_eq!(verified.payload_page_count(), 2);
        assert_eq!(verified.record_page_count(), 3);
        assert_eq!(verified.payload_page(1).unwrap()[0], 0x42);
        assert_eq!(
            verified.payload_page_digest(1).unwrap(),
            raw_store_object_payload_page_digest(&pages[1]).unwrap()
        );

        let mut dirty_tail = pages;
        dirty_tail[1][1] = 1;
        assert!(matches!(
            intent.verify_staged_payload(&dirty_tail),
            Err(RawStoreFormatError::InvalidObjectPayload)
        ));
        assert!(matches!(
            intent.verify_staged_payload(&pages[..1]),
            Err(RawStoreFormatError::InvalidObjectPayload)
        ));
        let wrong = RawStoreObjectPutIntent::new(store_id, domain, 9, [0x55; 32], 4097).unwrap();
        assert!(matches!(
            wrong.verify_staged_payload(&pages),
            Err(RawStoreFormatError::InvalidObjectPayload)
        ));

        let zero_page = [[0u8; RAW_STORE_PAGE_BYTES]; 1];
        let zero_id = object_id_for_pages(0, &zero_page);
        let zero = RawStoreObjectPutIntent::new(store_id, domain, 10, zero_id, 0).unwrap();
        assert_eq!(
            zero.verify_staged_payload(&zero_page)
                .unwrap()
                .record_page_count(),
            2
        );
        let mut dirty_zero = zero_page;
        dirty_zero[0][0] = 1;
        assert!(matches!(
            zero.verify_staged_payload(&dirty_zero),
            Err(RawStoreFormatError::InvalidObjectPayload)
        ));

        let relation = RawStoreRefRelationClosure {
            store_id,
            anchor_generation: 12,
            committed_capacity_bytes: 16 * 1024 * 1024,
            object_root: RawStoreRootPair {
                offset: RAW_STORE_ARENA_OFFSET,
                digest: [0x61; 32],
            },
            ref_root: RawStoreRootPair {
                offset: RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64,
                digest: [0x62; 32],
            },
            business_ref_count: 0,
            object_claim_count: 1,
            logical_charged_bytes: 3 * RAW_STORE_PAGE_BYTES as u64,
        };
        let header_offset = RAW_STORE_ARENA_OFFSET + 8 * RAW_STORE_PAGE_BYTES as u64;
        let header_digest = [0x63; 32];
        let claim = RawStoreWalkedRefEntry {
            root: relation.ref_root(),
            domain_id: domain.claim_tree_domain_raw(),
            ref_key: object_id,
            object_id,
            ref_sequence: 1,
        };
        let object = RawStoreWalkedObjectEntry {
            root: relation.object_root(),
            object_id,
            header_offset,
            payload_bytes: 4097,
            record_pages: 3,
            header_digest,
        };
        let record = RawStoreObjectClosure {
            header_offset,
            header_digest,
            segment_generation: 1,
            object_id,
            payload_bytes: 4097,
            payload_page_count: 2,
            created_anchor_generation: 11,
        };
        let authorized = intent
            .verify_staged_payload(&pages)
            .unwrap()
            .authorize_existing_claim(relation, claim, object, record)
            .unwrap();
        assert_eq!(authorized.intent(), intent);
        assert_eq!(authorized.relation(), relation);
        assert_eq!(authorized.claim(), claim);
        assert_eq!(authorized.object(), object);
        assert_eq!(authorized.record(), record);
        assert_eq!(authorized.record_charge(), 3 * RAW_STORE_PAGE_BYTES as u64);

        let mut short_relation = relation;
        short_relation.committed_capacity_bytes = header_offset + RAW_STORE_PAGE_BYTES as u64;
        assert!(matches!(
            intent
                .verify_staged_payload(&pages)
                .unwrap()
                .authorize_existing_claim(short_relation, claim, object, record),
            Err(RawStoreFormatError::InvalidEntryValue)
        ));

        let mut wrong_claim = claim;
        wrong_claim.domain_id = domain.raw();
        assert!(matches!(
            intent
                .verify_staged_payload(&pages)
                .unwrap()
                .authorize_existing_claim(relation, wrong_claim, object, record),
            Err(RawStoreFormatError::InvalidEntryValue)
        ));
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_put_claim_match_distinguishes_authenticated_presence_and_absence() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let domain = RawStoreDomainId::new(7).unwrap();
        let payload_pages = [[0u8; RAW_STORE_PAGE_BYTES]; 1];
        let object_id = object_id_for_pages(0, &payload_pages);
        let mut other_object = [0x11; 32];
        if other_object == object_id {
            other_object = [0x22; 32];
        }
        let ref_offset = RAW_STORE_ARENA_OFFSET + 4 * RAW_STORE_PAGE_BYTES as u64;
        let other_claim = ref_entry(
            domain.claim_tree_domain_raw(),
            other_object,
            other_object,
            1,
        );
        let absent_root = tree_page_at(RawStoreTreeKind::Ref, 0, ref_offset, None, &other_claim);
        let (_, absent_closure) = walk_single_tree_page(RawStoreTreeKind::Ref, &absent_root);
        let object_root = RawStoreRootPair {
            offset: RAW_STORE_ARENA_OFFSET + 3 * RAW_STORE_PAGE_BYTES as u64,
            digest: [0x71; 32],
        };
        let mut anchor = committed_anchor(12);
        anchor.object_root_offset = object_root.offset();
        anchor.object_root_digest = object_root.digest();
        anchor.ref_root_offset = absent_closure.root_offset();
        anchor.ref_root_digest = absent_closure.root_digest();
        let relation = RawStoreRefRelationClosure {
            store_id: anchor.store_id,
            anchor_generation: anchor.anchor_generation,
            committed_capacity_bytes: CAPACITY,
            object_root,
            ref_root: RawStoreRootPair {
                offset: absent_closure.root_offset(),
                digest: absent_closure.root_digest(),
            },
            business_ref_count: 0,
            object_claim_count: 1,
            logical_charged_bytes: 2 * RAW_STORE_PAGE_BYTES as u64,
        };
        let intent =
            RawStoreObjectPutIntent::new(anchor.store_id, domain, 1, object_id, 0).unwrap();
        let mut absent_scratch = [[0xa5; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut absent = RawStoreObjectPutClaimVerifier::new(
            anchor,
            Some(absent_closure),
            relation,
            intent,
            &mut absent_scratch,
        )
        .unwrap();
        absent.consume(&absent_root).unwrap();
        let path = match absent.finish().unwrap() {
            RawStoreObjectPutClaimMatch::Insert(path) => path,
            RawStoreObjectPutClaimMatch::AlreadyClaimed(_) => {
                panic!("a different claim cannot satisfy this ObjectPut")
            }
        };
        assert_eq!(path.page_count(), 1);
        let header_offset = RAW_STORE_ARENA_OFFSET + 8 * RAW_STORE_PAGE_BYTES as u64;
        let header_digest = [0x72; 32];
        let object = RawStoreWalkedObjectEntry {
            root: object_root,
            object_id,
            header_offset,
            payload_bytes: 0,
            record_pages: 2,
            header_digest,
        };
        let record = RawStoreObjectClosure {
            header_offset,
            header_digest,
            segment_generation: 1,
            object_id,
            payload_bytes: 0,
            payload_page_count: 1,
            created_anchor_generation: 11,
        };
        let shape = intent
            .verify_staged_payload(&payload_pages)
            .unwrap()
            .authorize_claim_insert(path, object, record)
            .unwrap()
            .plan_shape()
            .unwrap();
        assert_eq!(shape.authored_page_count(), 1);

        let exact_claim = ref_entry(domain.claim_tree_domain_raw(), object_id, object_id, 1);
        let exact_root = tree_page_at(RawStoreTreeKind::Ref, 0, ref_offset, None, &exact_claim);
        let (_, exact_closure) = walk_single_tree_page(RawStoreTreeKind::Ref, &exact_root);
        anchor.ref_root_digest = exact_closure.root_digest();
        let exact_relation = RawStoreRefRelationClosure {
            ref_root: RawStoreRootPair {
                offset: exact_closure.root_offset(),
                digest: exact_closure.root_digest(),
            },
            ..relation
        };
        let mut exact_scratch = [[0xa5; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut exact = RawStoreObjectPutClaimVerifier::new(
            anchor,
            Some(exact_closure),
            exact_relation,
            intent,
            &mut exact_scratch,
        )
        .unwrap();
        exact.consume(&exact_root).unwrap();
        let claim = match exact.finish().unwrap() {
            RawStoreObjectPutClaimMatch::AlreadyClaimed(claim) => claim,
            RawStoreObjectPutClaimMatch::Insert(_) => {
                panic!("the exact canonical claim must classify as present")
            }
        };
        assert_eq!(claim.object_id(), object_id);
        assert!(exact_scratch
            .iter()
            .all(|page| *page == [0; RAW_STORE_PAGE_BYTES]));

        let corrupt_claim = ref_entry(domain.claim_tree_domain_raw(), object_id, other_object, 1);
        let corrupt_root = tree_page_at(RawStoreTreeKind::Ref, 0, ref_offset, None, &corrupt_claim);
        let mut corrupt = Box::new(RawStoreTreeClosureVerifier::new());
        corrupt
            .begin(
                RawStoreTreeKind::Ref,
                ref_offset,
                read_array(&corrupt_root, RAW_STORE_PAGE_DIGEST_OFFSET),
                CAPACITY,
            )
            .unwrap();
        assert_eq!(
            corrupt.consume(&corrupt_root),
            Err(RawStoreFormatError::InvalidEntryValue)
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_put_new_requires_both_authenticated_absence_paths_and_keeps_payload() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let domain = RawStoreDomainId::new(7).unwrap();
        let payload_pages = [[0u8; RAW_STORE_PAGE_BYTES]; 1];
        let object_id = object_id_for_pages(0, &payload_pages);
        let mut other_object = [0x11; 32];
        if other_object == object_id {
            other_object = [0x22; 32];
        }
        let object_offset = RAW_STORE_ARENA_OFFSET + 3 * RAW_STORE_PAGE_BYTES as u64;
        let other_entry = exact_object_entry(
            other_object,
            RAW_STORE_ARENA_OFFSET + 8 * RAW_STORE_PAGE_BYTES as u64,
            0,
            [0x71; 32],
        );
        let object_root = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            object_offset,
            None,
            &other_entry,
        );
        let (_, object_closure) = walk_single_tree_page(RawStoreTreeKind::Object, &object_root);
        let mut anchor = committed_anchor(12);
        anchor.object_root_offset = object_closure.root_offset();
        anchor.object_root_digest = object_closure.root_digest();
        anchor.ref_root_offset = 0;
        anchor.ref_root_digest = [0; 32];
        let relation = RawStoreRefRelationClosure {
            store_id: anchor.store_id,
            anchor_generation: anchor.anchor_generation,
            committed_capacity_bytes: CAPACITY,
            object_root: RawStoreRootPair {
                offset: object_closure.root_offset(),
                digest: object_closure.root_digest(),
            },
            ref_root: RawStoreRootPair::EMPTY,
            business_ref_count: 0,
            object_claim_count: 0,
            logical_charged_bytes: 0,
        };
        let intent =
            RawStoreObjectPutIntent::new(anchor.store_id, domain, 1, object_id, 0).unwrap();

        let mut object_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut object_match = RawStoreObjectPutObjectVerifier::new(
            anchor,
            Some(object_closure),
            relation,
            1,
            intent,
            &mut object_scratch,
        )
        .unwrap();
        object_match.consume(&object_root).unwrap();
        let object_path = match object_match.finish().unwrap() {
            RawStoreObjectPutObjectMatch::Insert(path) => path,
            RawStoreObjectPutObjectMatch::Existing(_) => {
                panic!("a different Object entry cannot satisfy this ObjectPut")
            }
        };
        assert_eq!(object_path.page_count(), 1);

        let mut claim_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let claim_path = match RawStoreObjectPutClaimVerifier::new(
            anchor,
            None,
            relation,
            intent,
            &mut claim_scratch,
        )
        .unwrap()
        .finish()
        .unwrap()
        {
            RawStoreObjectPutClaimMatch::Insert(path) => path,
            RawStoreObjectPutClaimMatch::AlreadyClaimed(_) => unreachable!(),
        };
        let authorized = intent
            .verify_staged_payload(&payload_pages)
            .unwrap()
            .authorize_new(object_path, claim_path)
            .unwrap();
        assert_eq!(authorized.intent(), intent);
        assert_eq!(authorized.object_path_page_count(), 1);
        assert_eq!(authorized.claim_path_page_count(), 0);
        assert_eq!(authorized.payload_page_count(), 1);
        assert_eq!(authorized.payload_page(0), Some(&payload_pages[0]));
        assert_eq!(authorized.record_charge(), 2 * RAW_STORE_PAGE_BYTES as u64);
        assert_eq!(
            authorized.new_global_charged_bytes(),
            2 * RAW_STORE_PAGE_BYTES as u64
        );

        let exact_entry = exact_object_entry(
            object_id,
            RAW_STORE_ARENA_OFFSET + 10 * RAW_STORE_PAGE_BYTES as u64,
            0,
            [0x72; 32],
        );
        let exact_root = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            object_offset,
            None,
            &exact_entry,
        );
        let (_, exact_closure) = walk_single_tree_page(RawStoreTreeKind::Object, &exact_root);
        anchor.object_root_digest = exact_closure.root_digest();
        let exact_relation = RawStoreRefRelationClosure {
            object_root: RawStoreRootPair {
                offset: exact_closure.root_offset(),
                digest: exact_closure.root_digest(),
            },
            ..relation
        };
        let mut exact_scratch = [[0xa5; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut exact = RawStoreObjectPutObjectVerifier::new(
            anchor,
            Some(exact_closure),
            exact_relation,
            1,
            intent,
            &mut exact_scratch,
        )
        .unwrap();
        exact.consume(&exact_root).unwrap();
        let existing = match exact.finish().unwrap() {
            RawStoreObjectPutObjectMatch::Existing(object) => object,
            RawStoreObjectPutObjectMatch::Insert(_) => {
                panic!("the exact immutable Object must classify as existing")
            }
        };
        assert_eq!(existing.object_id(), object_id);
        assert!(exact_scratch
            .iter()
            .all(|page| *page == [0; RAW_STORE_PAGE_BYTES]));
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_put_new_record_recover_before_device_effect() {
        const SEGMENTS: usize = 15;
        let domain = RawStoreDomainId::new(7).unwrap();
        let payload_pages = [[0u8; RAW_STORE_PAGE_BYTES]; 1];
        let object_id = object_id_for_pages(0, &payload_pages);
        let intent = RawStoreObjectPutIntent::new([0x51; 32], domain, 1, object_id, 0).unwrap();
        let mut anchor = committed_anchor(12);
        anchor.object_root_offset = 0;
        anchor.object_root_digest = [0; 32];
        anchor.ref_root_offset = 0;
        anchor.ref_root_digest = [0; 32];
        anchor.receipt_root_offset = 0;
        anchor.receipt_root_digest = [0; 32];
        // Receipt consumes data page 254. Only page 255 remains, so the two-page immutable
        // record must start at data page 1 of the next segment.
        anchor.allocation_cursor = RAW_STORE_ARENA_OFFSET + 254 * RAW_STORE_PAGE_BYTES as u64;
        let mut ledger = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mut admitted = admitted_for_ref_layout(anchor, &mut ledger, None, None);
        admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Allocation)]
            .closed = true;
        admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Object)].closed =
            true;
        admitted.physical.current_object_records_closed = true;
        admitted.physical.selected_base_anchor_generation = 11;
        admitted.physical.object_merge_closed = true;
        admitted.physical.current_ref_bindings_closed = true;
        admitted.physical.transaction_receipt_closed = true;

        let base_anchor = admitted.anchor();
        let base_physical = admitted.physical_closure();
        let base_relation = admitted.ref_relation_closure();
        let base_object_tree = admitted.current_object_tree_closure();
        let base_ref_tree = admitted.current_ref_tree_closure();
        let base_receipt_tree = admitted.current_receipt_tree_closure();

        let mut receipt_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let receipt_path = match admitted
            .begin_mutation_admission(intent.mutation_intent(), &mut receipt_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected Fresh, got {other:?}"),
        };
        let mut receipt_scratch =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let receipt = admitted
            .layout_receipt_cow(
                receipt_path
                    .plan_terminal(RawStoreMutationTerminal::ObjectPutNew)
                    .unwrap(),
                &mut receipt_scratch,
            )
            .unwrap();
        assert_eq!(
            receipt.next_allocation_cursor(),
            RAW_STORE_ARENA_OFFSET + 255 * RAW_STORE_PAGE_BYTES as u64
        );

        let mut object_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let object_path = match admitted
            .begin_object_put_object_match(intent, &mut object_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreObjectPutObjectMatch::Insert(path) => path,
            RawStoreObjectPutObjectMatch::Existing(_) => unreachable!(),
        };
        let mut claim_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let claim_path = match admitted
            .begin_object_put_claim_match(intent, &mut claim_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreObjectPutClaimMatch::Insert(path) => path,
            RawStoreObjectPutClaimMatch::AlreadyClaimed(_) => unreachable!(),
        };
        let source = intent
            .verify_staged_payload(&payload_pages)
            .unwrap()
            .authorize_new(object_path, claim_path)
            .unwrap();
        let layout = admitted
            .layout_object_put_new_record(&receipt, source)
            .unwrap();
        let expected_header =
            RAW_STORE_ARENA_OFFSET + RAW_STORE_SEGMENT_BYTES + RAW_STORE_PAGE_BYTES as u64;
        assert_eq!(layout.header_offset(), expected_header);
        assert_eq!(layout.segment_generation(), 2);
        assert_eq!(layout.created_anchor_generation(), 13);
        assert_eq!(layout.page_count(), 2);
        assert_eq!(
            layout.next_allocation_cursor(),
            expected_header + 2 * RAW_STORE_PAGE_BYTES as u64
        );
        assert_eq!(layout.record_closure().object_id(), object_id);

        let mut rendered = [0u8; RAW_STORE_PAGE_BYTES];
        let header_fact = layout.render_page(0, &mut rendered).unwrap();
        assert_eq!(header_fact.offset(), expected_header);
        assert_eq!(header_fact.kind(), RawStorePageKind::ObjectHeader);
        let header =
            RawStoreObjectHeaderView::parse(&rendered, anchor.committed_capacity_bytes).unwrap();
        assert_eq!(header.record_pages(), 2);
        assert_eq!(header.created_anchor_generation(), 13);
        let payload_fact = layout.render_page(1, &mut rendered).unwrap();
        assert_eq!(
            payload_fact.offset(),
            expected_header + RAW_STORE_PAGE_BYTES as u64
        );
        assert_eq!(payload_fact.kind(), RawStorePageKind::ObjectPayload);
        assert_eq!(rendered, payload_pages[0]);

        let object_shape = layout.plan_object_cow_shape().unwrap();
        assert_eq!(object_shape.authored_page_count(), 1);
        assert_eq!(object_shape.proposed_root_level(), 0);
        let mut object_scratch =
            [RawStoreObjectAuthoringPage::EMPTY; RAW_STORE_OBJECT_COW_MAX_AUTHORED_PAGES];
        let object_layout = admitted
            .layout_object_put_new_object_cow(&receipt, object_shape, &mut object_scratch)
            .unwrap();
        assert_eq!(object_layout.record_page_count(), 2);
        assert_eq!(object_layout.object_page_count(), 1);
        assert_eq!(object_layout.tree_closure().page_count(), 1);
        assert_eq!(object_layout.tree_closure().leaf_count(), 1);
        assert_eq!(
            object_layout.next_allocation_cursor(),
            expected_header + 3 * RAW_STORE_PAGE_BYTES as u64
        );
        let object_fact = object_layout.render_object_page(0, &mut rendered).unwrap();
        assert_eq!(
            object_fact.offset(),
            expected_header + 2 * RAW_STORE_PAGE_BYTES as u64
        );
        assert_eq!(object_fact.kind(), RawStorePageKind::ObjectTree);
        let object_page =
            RawStoreTreePageView::parse(&rendered, anchor.committed_capacity_bytes).unwrap();
        assert_eq!(object_page.kind(), RawStoreTreeKind::Object);
        assert_eq!(object_page.entry_count(), 1);
        let object_entry = object_page.entry(0);
        assert_eq!(read_array(object_entry, 8), object_id);
        assert_eq!(read_u64(object_entry, 40), expected_header);
        assert_eq!(read_u64(object_entry, 48), 0);
        assert_eq!(read_u32(object_entry, 56), 2);
        assert_eq!(read_array(object_entry, 64), header_fact.digest());

        let ref_shape = object_layout.plan_ref_cow_shape().unwrap();
        assert_eq!(ref_shape.record_page_count(), 2);
        assert_eq!(ref_shape.object_page_count(), 1);
        assert_eq!(ref_shape.ref_page_count(), 1);
        assert_eq!(
            ref_shape.ref_root_disposition(),
            RawStoreRefCowRootDisposition::Replaced
        );
        let mut ref_scratch =
            [RawStoreRefAuthoringPage::EMPTY; RAW_STORE_REF_COW_MAX_AUTHORED_PAGES];
        let combined = admitted
            .layout_object_put_new_ref_cow(&receipt, ref_shape, &mut ref_scratch)
            .unwrap();
        assert_eq!(combined.record_page_count(), 2);
        assert_eq!(combined.object_page_count(), 1);
        assert_eq!(combined.ref_page_count(), 1);
        assert_eq!(combined.object_tree_closure().page_count(), 1);
        assert_eq!(combined.ref_tree_closure().page_count(), 1);
        assert_eq!(combined.ref_tree_closure().leaf_count(), 1);
        assert_eq!(
            combined.next_allocation_cursor(),
            expected_header + 4 * RAW_STORE_PAGE_BYTES as u64
        );
        let ref_fact = combined.render_ref_page(0, &mut rendered).unwrap();
        assert_eq!(
            ref_fact.offset(),
            expected_header + 3 * RAW_STORE_PAGE_BYTES as u64
        );
        assert_eq!(ref_fact.kind(), RawStorePageKind::RefTree);
        let ref_page =
            RawStoreTreePageView::parse(&rendered, anchor.committed_capacity_bytes).unwrap();
        assert_eq!(ref_page.kind(), RawStoreTreeKind::Ref);
        assert_eq!(ref_page.entry_count(), 1);
        let claim = ref_page.entry(0);
        assert_eq!(read_u64(claim, 0), domain.claim_tree_domain_raw());
        assert_eq!(read_array(claim, 8), object_id);
        assert_eq!(read_array(claim, 40), object_id);
        assert_eq!(read_u64(claim, 72), 1);

        let proposed_object_root = combined.object_root();
        let proposed_ref_root = combined.ref_root();
        let mut allocation_scratch = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        let plan = admitted
            .plan_object_put_new(receipt, combined, &mut allocation_scratch)
            .unwrap();
        assert_eq!(
            raw_store_anchor_root(plan.proposed_anchor(), RawStoreTreeKind::Object),
            proposed_object_root
        );
        assert_eq!(
            raw_store_anchor_root(plan.proposed_anchor(), RawStoreTreeKind::Ref),
            proposed_ref_root
        );
        assert_eq!(plan.write_set_page_count(), 7);
        let expected_kinds = [
            RawStorePageKind::ReceiptTree,
            RawStorePageKind::SegmentHeader,
            RawStorePageKind::ObjectHeader,
            RawStorePageKind::ObjectPayload,
            RawStorePageKind::ObjectTree,
            RawStorePageKind::RefTree,
            RawStorePageKind::AllocationTree,
        ];
        let mut previous_offset = None;
        for (ordinal, expected_kind) in expected_kinds.into_iter().enumerate() {
            let fact = plan.render_write_set_page(ordinal, &mut rendered).unwrap();
            assert_eq!(fact.kind(), expected_kind);
            assert!(previous_offset.is_none_or(|offset| fact.offset() > offset));
            previous_offset = Some(fact.offset());
        }
        let mut rendered_transaction = [0u8; RAW_STORE_PAGE_BYTES];
        plan.render_transaction_page(&mut rendered_transaction)
            .unwrap();
        let transaction = RawStoreTransactionPageView::parse(
            &rendered_transaction,
            anchor.committed_capacity_bytes,
        )
        .unwrap();
        assert_eq!(
            transaction.operation(),
            RawStoreTransactionOperation::ObjectPut
        );
        assert_eq!(transaction.write_set_page_count(), 7);
        assert_eq!(
            transaction.proposed_root(RawStoreTreeKind::Object),
            proposed_object_root
        );
        assert_eq!(
            transaction.proposed_root(RawStoreTreeKind::Ref),
            proposed_ref_root
        );

        let recovered = plan.recover_before_device_effect();
        assert_eq!(recovered.anchor(), base_anchor);
        assert_eq!(recovered.physical_closure(), base_physical);
        assert_eq!(recovered.ref_relation_closure(), base_relation);
        assert_eq!(recovered.current_object_tree_closure(), base_object_tree);
        assert_eq!(recovered.current_ref_tree_closure(), base_ref_tree);
        assert_eq!(recovered.current_receipt_tree_closure(), base_receipt_tree);
        assert_eq!(
            recovered.anchor().anchor_generation,
            base_anchor.anchor_generation
        );

        let mut recovery_path_scratch =
            [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let recovery_admission = recovered
            .begin_mutation_admission(intent.mutation_intent(), &mut recovery_path_scratch)
            .unwrap()
            .finish()
            .unwrap();
        assert!(matches!(
            recovery_admission,
            RawStoreMutationAdmission::Fresh(_)
        ));
        let committed_capacity = RAW_STORE_ARENA_OFFSET + RAW_STORE_SEGMENT_BYTES;
        assert_eq!(
            raw_store_place_object_record(
                RAW_STORE_ARENA_OFFSET + 255 * RAW_STORE_PAGE_BYTES as u64,
                2,
                committed_capacity,
            ),
            Err(RawStoreFormatError::InvalidAllocationCursor)
        );
        assert_eq!(
            raw_store_place_object_record(committed_capacity, 2, committed_capacity),
            Err(RawStoreFormatError::InvalidAllocationCursor)
        );
        for (cursor, page_count) in [
            (committed_capacity, 1),
            (RAW_STORE_ARENA_OFFSET + 1, 2),
            (RAW_STORE_ARENA_OFFSET - RAW_STORE_PAGE_BYTES as u64, 2),
            (RAW_STORE_ARENA_OFFSET, 2),
            (committed_capacity + RAW_STORE_PAGE_BYTES as u64, 2),
        ] {
            assert_eq!(
                raw_store_place_object_record(cursor, page_count, committed_capacity),
                Err(RawStoreFormatError::InvalidObjectPayload),
                "cursor={cursor:#x}, page_count={page_count}"
            );
        }
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_put_new_commit_succeeds_with_one_record_fitting_committed_capacity() {
        const SEGMENTS: usize = 15;
        let domain = RawStoreDomainId::new(7).unwrap();
        let payload_pages = [[0u8; RAW_STORE_PAGE_BYTES]; 1];
        let object_id = object_id_for_pages(0, &payload_pages);
        let intent = RawStoreObjectPutIntent::new([0x51; 32], domain, 1, object_id, 0).unwrap();
        assert_eq!(intent.total_bytes(), 0);

        let mut anchor = committed_anchor(12);
        anchor.object_root_offset = 0;
        anchor.object_root_digest = [0; 32];
        anchor.ref_root_offset = 0;
        anchor.ref_root_digest = [0; 32];
        anchor.receipt_root_offset = 0;
        anchor.receipt_root_digest = [0; 32];
        anchor.allocation_cursor =
            anchor.committed_capacity_bytes - 3 * RAW_STORE_PAGE_BYTES as u64;
        let committed_capacity = anchor.committed_capacity_bytes;
        let mut ledger = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mut admitted = admitted_for_ref_layout(anchor, &mut ledger, None, None);
        let occupied_before_cursor =
            raw_store_segment_data_page_index(anchor.allocation_cursor).unwrap() - 1;
        let first = &mut admitted.physical.segments[0];
        first.activated_anchor_generation = 0;
        first.expected_live_pages = 0;
        first.expected_charged_pages = 1;
        first.observed_live_pages = 0;
        first.state = RawStoreSegmentState::Free as u8;
        first.claims.fill(0);
        let last = &mut admitted.physical.segments[SEGMENTS - 1];
        last.activated_anchor_generation = 1;
        last.expected_live_pages = occupied_before_cursor as u16;
        last.expected_charged_pages = last.expected_live_pages + 1;
        last.observed_live_pages = last.expected_live_pages;
        last.state = RawStoreSegmentState::Active as u8;
        last.claims[..occupied_before_cursor]
            .fill(RAW_STORE_PAGE_ROLE_ALLOCATION_TREE | RAW_STORE_PAGE_CLAIM_CURRENT);
        admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Allocation)]
            .closed = true;
        admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Object)].closed =
            true;
        admitted.physical.current_object_records_closed = true;
        admitted.physical.selected_base_anchor_generation = 11;
        admitted.physical.object_merge_closed = true;
        admitted.physical.current_ref_bindings_closed = true;
        admitted.physical.transaction_receipt_closed = true;

        let mut receipt_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let receipt_path = match admitted
            .begin_mutation_admission(intent.mutation_intent(), &mut receipt_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected Fresh admission, got {other:?}"),
        };
        let mut receipt_scratch =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let receipt = admitted
            .layout_receipt_cow(
                receipt_path
                    .plan_terminal(RawStoreMutationTerminal::ObjectPutNew)
                    .unwrap(),
                &mut receipt_scratch,
            )
            .unwrap();
        assert_eq!(
            receipt.next_allocation_cursor(),
            committed_capacity - 2 * RAW_STORE_PAGE_BYTES as u64
        );

        let mut object_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let object_path = match admitted
            .begin_object_put_object_match(intent, &mut object_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreObjectPutObjectMatch::Insert(path) => path,
            RawStoreObjectPutObjectMatch::Existing(_) => unreachable!(),
        };
        let mut claim_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let claim_path = match admitted
            .begin_object_put_claim_match(intent, &mut claim_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreObjectPutClaimMatch::Insert(path) => path,
            RawStoreObjectPutClaimMatch::AlreadyClaimed(_) => unreachable!(),
        };
        let source = intent
            .verify_staged_payload(&payload_pages)
            .unwrap()
            .authorize_new(object_path, claim_path)
            .unwrap();
        let record = admitted
            .layout_object_put_new_record(&receipt, source)
            .unwrap();
        assert_eq!(
            record.header_offset(),
            committed_capacity - 2 * RAW_STORE_PAGE_BYTES as u64
        );
        assert_eq!(record.next_allocation_cursor(), committed_capacity);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_put_new_commit_rejects_exhausted_committed_capacity() {
        const SEGMENTS: usize = 15;
        let domain = RawStoreDomainId::new(7).unwrap();
        let payload_pages = [[0u8; RAW_STORE_PAGE_BYTES]; 1];
        let object_id = object_id_for_pages(0, &payload_pages);
        let intent = RawStoreObjectPutIntent::new([0x51; 32], domain, 1, object_id, 0).unwrap();
        assert_eq!(intent.total_bytes(), 0);

        let mut anchor = committed_anchor(12);
        anchor.object_root_offset = 0;
        anchor.object_root_digest = [0; 32];
        anchor.ref_root_offset = 0;
        anchor.ref_root_digest = [0; 32];
        anchor.receipt_root_offset = 0;
        anchor.receipt_root_digest = [0; 32];
        anchor.allocation_cursor = anchor.committed_capacity_bytes - RAW_STORE_PAGE_BYTES as u64;
        let committed_capacity = anchor.committed_capacity_bytes;
        let mut ledger = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mut admitted = admitted_for_ref_layout(anchor, &mut ledger, None, None);
        let occupied_before_cursor =
            raw_store_segment_data_page_index(anchor.allocation_cursor).unwrap() - 1;
        let first = &mut admitted.physical.segments[0];
        first.activated_anchor_generation = 0;
        first.expected_live_pages = 0;
        first.expected_charged_pages = 1;
        first.observed_live_pages = 0;
        first.state = RawStoreSegmentState::Free as u8;
        first.claims.fill(0);
        let last = &mut admitted.physical.segments[SEGMENTS - 1];
        last.activated_anchor_generation = 1;
        last.expected_live_pages = occupied_before_cursor as u16;
        last.expected_charged_pages = last.expected_live_pages + 1;
        last.observed_live_pages = last.expected_live_pages;
        last.state = RawStoreSegmentState::Active as u8;
        last.claims[..occupied_before_cursor]
            .fill(RAW_STORE_PAGE_ROLE_ALLOCATION_TREE | RAW_STORE_PAGE_CLAIM_CURRENT);
        admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Allocation)]
            .closed = true;
        admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Object)].closed =
            true;
        admitted.physical.current_object_records_closed = true;
        admitted.physical.selected_base_anchor_generation = 11;
        admitted.physical.object_merge_closed = true;
        admitted.physical.current_ref_bindings_closed = true;
        admitted.physical.transaction_receipt_closed = true;

        let mut receipt_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let receipt_path = match admitted
            .begin_mutation_admission(intent.mutation_intent(), &mut receipt_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected Fresh admission, got {other:?}"),
        };
        let mut receipt_scratch =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let receipt = admitted
            .layout_receipt_cow(
                receipt_path
                    .plan_terminal(RawStoreMutationTerminal::ObjectPutNew)
                    .unwrap(),
                &mut receipt_scratch,
            )
            .unwrap();
        assert_eq!(receipt.next_allocation_cursor(), committed_capacity);

        let mut object_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let object_path = match admitted
            .begin_object_put_object_match(intent, &mut object_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreObjectPutObjectMatch::Insert(path) => path,
            RawStoreObjectPutObjectMatch::Existing(_) => unreachable!(),
        };
        let mut claim_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let claim_path = match admitted
            .begin_object_put_claim_match(intent, &mut claim_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreObjectPutClaimMatch::Insert(path) => path,
            RawStoreObjectPutClaimMatch::AlreadyClaimed(_) => unreachable!(),
        };
        let source = intent
            .verify_staged_payload(&payload_pages)
            .unwrap()
            .authorize_new(object_path, claim_path)
            .unwrap();

        // Begin/admission and verified payload are valid; the original record allocator must
        // reject the attempted commit because no data page remains under the committed limit.
        match admitted.layout_object_put_new_record(&receipt, source) {
            Err(error) => assert_eq!(error, RawStoreFormatError::InvalidAllocationCursor),
            Ok(_) => panic!("ObjectPut commit unexpectedly fit in committed capacity"),
        }
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_put_new_object_cow_splits_a_full_leaf_twenty_one_twenty_one() {
        const SEGMENTS: usize = 15;
        let domain = RawStoreDomainId::new(7).unwrap();
        let payload_pages = [[0u8; RAW_STORE_PAGE_BYTES]; 1];
        let object_id = object_id_for_pages(0, &payload_pages);
        let intent = RawStoreObjectPutIntent::new([0x51; 32], domain, 1, object_id, 0).unwrap();
        let object_offset = RAW_STORE_ARENA_OFFSET + 3 * RAW_STORE_PAGE_BYTES as u64;
        let mut existing_ids = std::vec::Vec::new();
        for byte in 1u8..=255 {
            let candidate = [byte; 32];
            if candidate != object_id {
                existing_ids.push(candidate);
            }
            if existing_ids.len() == RAW_STORE_OBJECT_LEAF_MAX_ENTRIES {
                break;
            }
        }
        existing_ids.sort();
        let mut entries = std::vec::Vec::new();
        for (index, id) in existing_ids.iter().copied().enumerate() {
            let entry = exact_object_entry(
                id,
                RAW_STORE_ARENA_OFFSET + (10 + index as u64 * 2) * RAW_STORE_PAGE_BYTES as u64,
                0,
                [0x40 + index as u8; 32],
            );
            entries.extend_from_slice(&entry);
        }
        let object_root = tree_page_at(RawStoreTreeKind::Object, 0, object_offset, None, &entries);
        let (_, object_closure) = walk_single_tree_page(RawStoreTreeKind::Object, &object_root);

        let mut anchor = committed_anchor(12);
        anchor.object_root_offset = object_closure.root_offset();
        anchor.object_root_digest = object_closure.root_digest();
        anchor.ref_root_offset = 0;
        anchor.ref_root_digest = [0; 32];
        anchor.receipt_root_offset = 0;
        anchor.receipt_root_digest = [0; 32];
        anchor.allocation_cursor = RAW_STORE_ARENA_OFFSET + 100 * RAW_STORE_PAGE_BYTES as u64;
        let mut ledger = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mut admitted = admitted_for_ref_layout(anchor, &mut ledger, None, None);
        admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Allocation)]
            .closed = true;
        let object_tree =
            &mut admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Object)];
        object_tree.root = RawStoreRootPair {
            offset: object_closure.root_offset(),
            digest: object_closure.root_digest(),
        };
        object_tree.observed_pages = 1;
        object_tree.observed_leaves = 1;
        object_tree.closed = true;
        object_tree.closure = Some(object_closure);
        admitted.physical.expected_current_object_records =
            RAW_STORE_OBJECT_LEAF_MAX_ENTRIES as u64;
        admitted.physical.observed_current_object_records =
            RAW_STORE_OBJECT_LEAF_MAX_ENTRIES as u64;
        admitted.physical.current_object_records_closed = true;
        admitted.physical.selected_base_anchor_generation = 11;
        admitted.physical.observed_object_merge_records = RAW_STORE_OBJECT_LEAF_MAX_ENTRIES as u64;
        admitted.physical.observed_existing_object_records =
            RAW_STORE_OBJECT_LEAF_MAX_ENTRIES as u64;
        admitted.physical.object_merge_closed = true;
        admitted.physical.current_ref_bindings_closed = true;
        admitted.physical.transaction_receipt_closed = true;
        admitted.physical.segments[0].claims[2] =
            RAW_STORE_PAGE_ROLE_OBJECT_TREE | RAW_STORE_PAGE_CLAIM_CURRENT;

        let mut receipt_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let receipt_path = match admitted
            .begin_mutation_admission(intent.mutation_intent(), &mut receipt_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected Fresh, got {other:?}"),
        };
        let mut receipt_scratch =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let receipt = admitted
            .layout_receipt_cow(
                receipt_path
                    .plan_terminal(RawStoreMutationTerminal::ObjectPutNew)
                    .unwrap(),
                &mut receipt_scratch,
            )
            .unwrap();
        let mut object_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut object_match = admitted
            .begin_object_put_object_match(intent, &mut object_path_scratch)
            .unwrap();
        object_match.consume(&object_root).unwrap();
        let object_path = match object_match.finish().unwrap() {
            RawStoreObjectPutObjectMatch::Insert(path) => path,
            RawStoreObjectPutObjectMatch::Existing(_) => unreachable!(),
        };
        let mut claim_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let claim_path = match admitted
            .begin_object_put_claim_match(intent, &mut claim_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreObjectPutClaimMatch::Insert(path) => path,
            RawStoreObjectPutClaimMatch::AlreadyClaimed(_) => unreachable!(),
        };
        let source = intent
            .verify_staged_payload(&payload_pages)
            .unwrap()
            .authorize_new(object_path, claim_path)
            .unwrap();
        let relation_before = admitted.ref_relation_closure();
        let record = admitted
            .layout_object_put_new_record(&receipt, source)
            .unwrap();
        let shape = record.plan_object_cow_shape().unwrap();
        assert_eq!(shape.authored_page_count(), 3);
        assert!(shape.level_splits(0));
        assert_eq!(shape.proposed_root_level(), 1);
        let mut object_scratch =
            [RawStoreObjectAuthoringPage::EMPTY; RAW_STORE_OBJECT_COW_MAX_AUTHORED_PAGES];
        let layout = admitted
            .layout_object_put_new_object_cow(&receipt, shape, &mut object_scratch)
            .unwrap();
        let exact_record_charge = u64::try_from(layout.record_page_count())
            .unwrap()
            .checked_mul(RAW_STORE_PAGE_BYTES as u64)
            .unwrap();
        assert_eq!(layout.object_page_count(), 3);
        assert_eq!(layout.tree_closure().page_count(), 3);
        assert_eq!(layout.tree_closure().leaf_count(), 2);

        let mut rendered = [0u8; RAW_STORE_PAGE_BYTES];
        let mut observed_target = 0usize;
        let mut leaf_offsets = [0u64; 2];
        for ordinal in 0..2 {
            leaf_offsets[ordinal] = layout
                .render_object_page(ordinal, &mut rendered)
                .unwrap()
                .offset();
            let leaf =
                RawStoreTreePageView::parse(&rendered, anchor.committed_capacity_bytes).unwrap();
            assert_eq!(leaf.level(), 0);
            assert_eq!(leaf.entry_count(), 21);
            observed_target += (0..leaf.entry_count() as usize)
                .filter(|index| read_array(leaf.entry(*index), 8) == object_id)
                .count();
        }
        assert_eq!(observed_target, 1);
        layout.render_object_page(2, &mut rendered).unwrap();
        let root = RawStoreTreePageView::parse(&rendered, anchor.committed_capacity_bytes).unwrap();
        assert_eq!(root.level(), 1);
        assert_eq!(root.entry_count(), 2);
        assert_eq!(read_u64(root.entry(0), 40), leaf_offsets[0]);
        assert_eq!(read_u64(root.entry(1), 40), leaf_offsets[1]);

        let ref_shape = layout.plan_ref_cow_shape().unwrap();
        let mut ref_scratch =
            [RawStoreRefAuthoringPage::EMPTY; RAW_STORE_REF_COW_MAX_AUTHORED_PAGES];
        let combined = admitted
            .layout_object_put_new_ref_cow(&receipt, ref_shape, &mut ref_scratch)
            .unwrap();
        let proposed_object_root = combined.object_root();
        let mut allocation_scratch = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        let plan = admitted
            .plan_object_put_new(receipt, combined, &mut allocation_scratch)
            .unwrap();
        assert_eq!(plan.write_set_page_count(), 8);
        let promoted = plan
            .promote_after_durable(&mut [0xa5; RAW_STORE_PAGE_BYTES])
            .unwrap();
        let relation_after = promoted.ref_relation_closure();
        assert_eq!(
            relation_after.business_ref_count(),
            relation_before.business_ref_count()
        );
        assert_eq!(relation_after.business_ref_count(), 0);
        assert_eq!(
            relation_after.object_claim_count(),
            relation_before.object_claim_count() + 1
        );
        assert_eq!(
            relation_after.logical_charged_bytes(),
            relation_before.logical_charged_bytes() + exact_record_charge
        );
        assert_eq!(relation_after.object_root(), proposed_object_root);
        assert_eq!(promoted.physical.expected_current_object_records, 42);
        assert_eq!(promoted.physical.observed_existing_object_records, 41);
        assert_eq!(promoted.physical.observed_new_object_records, 1);
        assert_eq!(
            promoted.physical.segments[0].claims[2],
            RAW_STORE_PAGE_ROLE_OBJECT_TREE | RAW_STORE_PAGE_CLAIM_BASE
        );
        for offset in leaf_offsets {
            assert_eq!(
                promoted.physical.segments[raw_store_segment_index(offset).unwrap()].claims
                    [raw_store_segment_data_page_index(offset).unwrap() - 1],
                RAW_STORE_PAGE_ROLE_OBJECT_TREE | RAW_STORE_PAGE_CLAIM_CURRENT
            );
        }
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_put_existing_claim_recover_before_device_effect() {
        const SEGMENTS: usize = 15;
        let domain = RawStoreDomainId::new(7).unwrap();
        let payload_pages = [[0u8; RAW_STORE_PAGE_BYTES]; 1];
        let object_id = object_id_for_pages(0, &payload_pages);
        let object_offset = RAW_STORE_ARENA_OFFSET + 3 * RAW_STORE_PAGE_BYTES as u64;
        let ref_offset = object_offset + RAW_STORE_PAGE_BYTES as u64;
        let header_offset = ref_offset + RAW_STORE_PAGE_BYTES as u64;
        let header_page = object_header_page(header_offset, 0, &payload_pages, object_id);
        let header = RawStoreObjectHeaderView::parse(&header_page, 16 * 1024 * 1024).unwrap();
        let mut record_verifier = RawStoreObjectRecordVerifier::new(header);
        record_verifier
            .consume(
                header_offset + RAW_STORE_PAGE_BYTES as u64,
                &payload_pages[0],
            )
            .unwrap();
        let record = record_verifier.finish().unwrap();

        let object_entry = exact_object_entry(
            object_id,
            header_offset,
            0,
            read_array(&header_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        );
        let object_page = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            object_offset,
            None,
            &object_entry,
        );
        let (walked_object_page, object_closure) =
            walk_single_tree_page(RawStoreTreeKind::Object, &object_page);
        let object = walked_object_page.object_entry(0).unwrap();
        let claim_entry = ref_entry(domain.claim_tree_domain_raw(), object_id, object_id, 1);
        let ref_page = tree_page_at(RawStoreTreeKind::Ref, 0, ref_offset, None, &claim_entry);
        let (walked_ref_page, ref_closure) =
            walk_single_tree_page(RawStoreTreeKind::Ref, &ref_page);
        let claim = walked_ref_page.ref_entry(0).unwrap();

        let mut anchor = committed_anchor(12);
        anchor.object_root_offset = object_closure.root_offset();
        anchor.object_root_digest = object_closure.root_digest();
        anchor.ref_root_offset = ref_closure.root_offset();
        anchor.ref_root_digest = ref_closure.root_digest();
        anchor.receipt_root_offset = 0;
        anchor.receipt_root_digest = [0; 32];
        anchor.allocation_cursor = header_offset + 2 * RAW_STORE_PAGE_BYTES as u64;
        let mut ledger = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mut admitted = admitted_for_ref_layout(anchor, &mut ledger, None, Some(ref_closure));
        let allocation = &mut admitted.physical.current_trees
            [raw_store_tree_index(RawStoreTreeKind::Allocation)];
        allocation.closed = true;
        let object_tree =
            &mut admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Object)];
        object_tree.observed_pages = 1;
        object_tree.observed_leaves = 1;
        object_tree.closed = true;
        object_tree.closure = Some(object_closure);
        let ref_tree =
            &mut admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Ref)];
        ref_tree.observed_pages = 1;
        ref_tree.observed_leaves = 1;
        admitted.physical.expected_current_object_records = 1;
        admitted.physical.observed_current_object_records = 1;
        admitted.physical.current_object_records_closed = true;
        admitted.physical.selected_base_anchor_generation = 11;
        admitted.physical.observed_object_merge_records = 1;
        admitted.physical.observed_existing_object_records = 1;
        admitted.physical.object_merge_closed = true;
        admitted.physical.expected_current_ref_entries = 1;
        admitted.physical.observed_current_ref_bindings = 1;
        admitted.physical.observed_current_object_claims = 1;
        admitted.physical.logical_claimed_bytes = 2 * RAW_STORE_PAGE_BYTES as u64;
        admitted.physical.current_ref_bindings_closed = true;
        admitted.physical.last_ref_key = ref_closure.last_key();
        admitted.physical.has_ref_key = true;
        admitted.physical.transaction_receipt_closed = true;
        admitted.physical.segments[0].segment_generation = header.segment_generation();
        admitted.physical.segments[0].claims[0] =
            RAW_STORE_PAGE_ROLE_ALLOCATION_TREE | RAW_STORE_PAGE_CLAIM_CURRENT;
        admitted.physical.segments[0].claims[1] =
            RAW_STORE_PAGE_ROLE_TRANSACTION | RAW_STORE_PAGE_CLAIM_CURRENT;
        admitted.physical.segments[0].claims[2] =
            RAW_STORE_PAGE_ROLE_OBJECT_TREE | RAW_STORE_PAGE_CLAIM_CURRENT;
        admitted.physical.segments[0].claims[3] =
            RAW_STORE_PAGE_ROLE_REF_TREE | RAW_STORE_PAGE_CLAIM_CURRENT;
        admitted.physical.segments[0].claims[4..6]
            .fill(RAW_STORE_PAGE_ROLE_OBJECT_RECORD | RAW_STORE_PAGE_CLAIM_CURRENT);

        let base_anchor = admitted.anchor();
        let base_physical = admitted.physical_closure();
        let base_relation = admitted.ref_relation_closure();
        let base_object_tree = admitted.current_object_tree_closure();
        let base_ref_tree = admitted.current_ref_tree_closure();
        let base_receipt_tree = admitted.current_receipt_tree_closure();

        let intent =
            RawStoreObjectPutIntent::new(anchor.store_id, domain, 1, object_id, 0).unwrap();
        let mut receipt_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let path = match admitted
            .begin_mutation_admission(intent.mutation_intent(), &mut receipt_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected Fresh, got {other:?}"),
        };
        let shape = path
            .plan_terminal(RawStoreMutationTerminal::ObjectPutDeduplicated)
            .unwrap();
        let mut receipt_scratch =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let receipt = admitted
            .layout_receipt_cow(shape, &mut receipt_scratch)
            .unwrap();
        let mut naked_allocation = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        assert!(matches!(
            build_raw_store_receipt_only_plan(
                &admitted,
                &receipt,
                &RawStoreReceiptOnlySource::TerminalFailure,
                &mut naked_allocation,
            ),
            Err(RawStoreFormatError::InvalidAnchorBinding)
        ));
        assert_eq!(
            naked_allocation,
            [RawStoreAllocationAuthoringPage::EMPTY; 1]
        );
        let short_authority = intent
            .verify_staged_payload(&payload_pages)
            .unwrap()
            .authorize_existing_claim(admitted.ref_relation_closure(), claim, object, record)
            .unwrap();
        let mut short_allocation = [];
        let failure = match admitted.plan_object_put_deduplicated(
            receipt,
            short_authority,
            &mut short_allocation,
        ) {
            Ok(_) => panic!("short Allocation scratch unexpectedly planned a generation"),
            Err(failure) => failure,
        };
        assert_eq!(
            failure.error(),
            RawStoreFormatError::AllocationScratchMismatch
        );
        let admitted = failure.recover_before_device_effect();

        let mut retry_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let retry_path = match admitted
            .begin_mutation_admission(intent.mutation_intent(), &mut retry_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected Fresh retry, got {other:?}"),
        };
        let retry_shape = retry_path
            .plan_terminal(RawStoreMutationTerminal::ObjectPutDeduplicated)
            .unwrap();
        let receipt = admitted
            .layout_receipt_cow(retry_shape, &mut receipt_scratch)
            .unwrap();
        let relation_before = admitted.ref_relation_closure();
        let authority = intent
            .verify_staged_payload(&payload_pages)
            .unwrap()
            .authorize_existing_claim(relation_before, claim, object, record)
            .unwrap();
        let mut allocation_scratch = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        let plan = admitted
            .plan_object_put_deduplicated(receipt, authority, &mut allocation_scratch)
            .unwrap();
        assert_eq!(
            plan.terminal(),
            RawStoreMutationTerminal::ObjectPutDeduplicated
        );
        assert_eq!(
            raw_store_anchor_root(plan.proposed_anchor(), RawStoreTreeKind::Object),
            relation_before.object_root()
        );
        assert_eq!(
            raw_store_anchor_root(plan.proposed_anchor(), RawStoreTreeKind::Ref),
            relation_before.ref_root()
        );
        assert_eq!(plan.write_set_page_count(), 2);

        let mut rendered = [0u8; RAW_STORE_PAGE_BYTES];
        let receipt_fact = plan.render_write_set_page(0, &mut rendered).unwrap();
        let receipt_view =
            RawStoreTreePageView::parse(&rendered, anchor.committed_capacity_bytes).unwrap();
        let entry = receipt_view.entry(0);
        assert_eq!(read_u32(entry, 76), 0);
        assert_eq!(read_u64(entry, 80), 13);
        assert_eq!(read_u64(entry, 88), 2);
        assert_eq!(receipt_fact.kind(), RawStorePageKind::ReceiptTree);
        let allocation_fact = plan.render_write_set_page(1, &mut rendered).unwrap();
        assert_eq!(allocation_fact.kind(), RawStorePageKind::AllocationTree);
        let mut rendered_transaction = [0u8; RAW_STORE_PAGE_BYTES];
        plan.render_transaction_page(&mut rendered_transaction)
            .unwrap();
        let transaction = RawStoreTransactionPageView::parse(
            &rendered_transaction,
            anchor.committed_capacity_bytes,
        )
        .unwrap();
        assert_eq!(
            transaction.operation(),
            RawStoreTransactionOperation::ObjectPut
        );
        assert_eq!(transaction.store_domain_id(), domain.raw());
        assert_eq!(transaction.operation_id(), 1);
        assert_eq!(
            transaction.request_digest(),
            intent.mutation_intent().request_digest()
        );
        assert_eq!(transaction.write_set_page_count(), 2);
        assert_eq!(
            transaction.base_root(RawStoreTreeKind::Object),
            transaction.proposed_root(RawStoreTreeKind::Object)
        );
        assert_eq!(
            transaction.base_root(RawStoreTreeKind::Ref),
            transaction.proposed_root(RawStoreTreeKind::Ref)
        );

        let recovered = plan.recover_before_device_effect();
        assert_eq!(recovered.anchor(), base_anchor);
        assert_eq!(recovered.physical_closure(), base_physical);
        assert_eq!(recovered.ref_relation_closure(), base_relation);
        assert_eq!(recovered.current_object_tree_closure(), base_object_tree);
        assert_eq!(recovered.current_ref_tree_closure(), base_ref_tree);
        assert_eq!(recovered.current_receipt_tree_closure(), base_receipt_tree);
        assert_eq!(
            recovered.anchor().anchor_generation,
            base_anchor.anchor_generation
        );

        let mut recovery_path_scratch =
            [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let recovery_path = match recovered
            .begin_mutation_admission(intent.mutation_intent(), &mut recovery_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected Fresh recovery, got {other:?}"),
        };

        let recovery_shape = recovery_path
            .plan_terminal(RawStoreMutationTerminal::ObjectPutDeduplicated)
            .unwrap();
        let recovery_receipt = recovered
            .layout_receipt_cow(recovery_shape, &mut receipt_scratch)
            .unwrap();
        let recovery_authority = intent
            .verify_staged_payload(&payload_pages)
            .unwrap()
            .authorize_existing_claim(recovered.ref_relation_closure(), claim, object, record)
            .unwrap();
        let mut recovery_allocation_scratch = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        let promoted = recovered
            .plan_object_put_deduplicated(
                recovery_receipt,
                recovery_authority,
                &mut recovery_allocation_scratch,
            )
            .unwrap()
            .promote_after_durable(&mut [0xa5; RAW_STORE_PAGE_BYTES])
            .unwrap();
        let relation_after = promoted.ref_relation_closure();
        assert_eq!(relation_after.anchor_generation(), 13);
        assert_eq!(relation_after.object_root(), relation_before.object_root());
        assert_eq!(relation_after.ref_root(), relation_before.ref_root());
        assert_eq!(relation_after.business_ref_count(), 0);
        assert_eq!(relation_after.object_claim_count(), 1);
        assert_eq!(
            relation_after.logical_charged_bytes(),
            relation_before.logical_charged_bytes()
        );
        assert_eq!(
            promoted.physical.segments[0].claims[2],
            RAW_STORE_PAGE_ROLE_OBJECT_TREE
                | RAW_STORE_PAGE_CLAIM_CURRENT
                | RAW_STORE_PAGE_CLAIM_BASE
        );
        assert_eq!(
            promoted.physical.segments[0].claims[3],
            RAW_STORE_PAGE_ROLE_REF_TREE | RAW_STORE_PAGE_CLAIM_CURRENT | RAW_STORE_PAGE_CLAIM_BASE
        );
        assert!(promoted.physical.segments[0].claims[4..6]
            .iter()
            .all(|claim| {
                *claim
                    == RAW_STORE_PAGE_ROLE_OBJECT_RECORD
                        | RAW_STORE_PAGE_CLAIM_CURRENT
                        | RAW_STORE_PAGE_CLAIM_BASE
                        | RAW_STORE_PAGE_CLAIM_MERGED
            }));
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_put_existing_object_recover_before_device_effect() {
        const SEGMENTS: usize = 15;
        let domain = RawStoreDomainId::new(7).unwrap();
        let payload_pages = [[0u8; RAW_STORE_PAGE_BYTES]; 1];
        let object_id = object_id_for_pages(0, &payload_pages);
        let object_offset = RAW_STORE_ARENA_OFFSET + 3 * RAW_STORE_PAGE_BYTES as u64;
        let header_offset = object_offset + RAW_STORE_PAGE_BYTES as u64;
        let header_page = object_header_page(header_offset, 0, &payload_pages, object_id);
        let header = RawStoreObjectHeaderView::parse(&header_page, 16 * 1024 * 1024).unwrap();
        let mut record_verifier = RawStoreObjectRecordVerifier::new(header);
        record_verifier
            .consume(
                header_offset + RAW_STORE_PAGE_BYTES as u64,
                &payload_pages[0],
            )
            .unwrap();
        let record = record_verifier.finish().unwrap();
        let object_entry = exact_object_entry(
            object_id,
            header_offset,
            0,
            read_array(&header_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        );
        let object_page = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            object_offset,
            None,
            &object_entry,
        );
        let (walked_object_page, object_closure) =
            walk_single_tree_page(RawStoreTreeKind::Object, &object_page);
        let object = walked_object_page.object_entry(0).unwrap();

        let mut anchor = committed_anchor(12);
        anchor.object_root_offset = object_closure.root_offset();
        anchor.object_root_digest = object_closure.root_digest();
        anchor.ref_root_offset = 0;
        anchor.ref_root_digest = [0; 32];
        anchor.receipt_root_offset = 0;
        anchor.receipt_root_digest = [0; 32];
        anchor.allocation_cursor = header_offset + 2 * RAW_STORE_PAGE_BYTES as u64;
        let mut ledger = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mut admitted = admitted_for_ref_layout(anchor, &mut ledger, None, None);
        let allocation = &mut admitted.physical.current_trees
            [raw_store_tree_index(RawStoreTreeKind::Allocation)];
        allocation.closed = true;
        let object_tree =
            &mut admitted.physical.current_trees[raw_store_tree_index(RawStoreTreeKind::Object)];
        object_tree.observed_pages = 1;
        object_tree.observed_leaves = 1;
        object_tree.closed = true;
        object_tree.closure = Some(object_closure);
        admitted.physical.expected_current_object_records = 1;
        admitted.physical.observed_current_object_records = 1;
        admitted.physical.current_object_records_closed = true;
        admitted.physical.selected_base_anchor_generation = 11;
        admitted.physical.observed_object_merge_records = 1;
        admitted.physical.observed_existing_object_records = 1;
        admitted.physical.object_merge_closed = true;
        admitted.physical.expected_current_ref_entries = 0;
        admitted.physical.observed_current_ref_bindings = 0;
        admitted.physical.observed_current_object_claims = 0;
        admitted.physical.logical_claimed_bytes = 0;
        admitted.physical.current_ref_bindings_closed = true;
        admitted.physical.transaction_receipt_closed = true;
        admitted.physical.segments[0].segment_generation = header.segment_generation();
        admitted.physical.segments[0].claims[0] =
            RAW_STORE_PAGE_ROLE_ALLOCATION_TREE | RAW_STORE_PAGE_CLAIM_CURRENT;
        admitted.physical.segments[0].claims[1] =
            RAW_STORE_PAGE_ROLE_TRANSACTION | RAW_STORE_PAGE_CLAIM_CURRENT;
        admitted.physical.segments[0].claims[2] =
            RAW_STORE_PAGE_ROLE_OBJECT_TREE | RAW_STORE_PAGE_CLAIM_CURRENT;
        admitted.physical.segments[0].claims[3..5]
            .fill(RAW_STORE_PAGE_ROLE_OBJECT_RECORD | RAW_STORE_PAGE_CLAIM_CURRENT);

        let base_anchor = admitted.anchor();
        let base_physical = admitted.physical_closure();
        let base_relation = admitted.ref_relation_closure();
        let base_object_tree = admitted.current_object_tree_closure();
        let base_ref_tree = admitted.current_ref_tree_closure();
        let base_receipt_tree = admitted.current_receipt_tree_closure();

        let intent =
            RawStoreObjectPutIntent::new(anchor.store_id, domain, 1, object_id, 0).unwrap();
        let mut claim_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let claim_path = match admitted
            .begin_object_put_claim_match(intent, &mut claim_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreObjectPutClaimMatch::Insert(path) => path,
            RawStoreObjectPutClaimMatch::AlreadyClaimed(_) => {
                panic!("empty Ref root cannot contain the claim")
            }
        };
        assert_eq!(claim_path.page_count(), 0);
        assert_eq!(claim_path.target_entry_index(), 0);

        let mut receipt_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let receipt_path = match admitted
            .begin_mutation_admission(intent.mutation_intent(), &mut receipt_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected Fresh, got {other:?}"),
        };
        let receipt_shape = receipt_path
            .plan_terminal(RawStoreMutationTerminal::ObjectPutDeduplicated)
            .unwrap();
        let authorized = intent
            .verify_staged_payload(&payload_pages)
            .unwrap()
            .authorize_claim_insert(claim_path, object, record)
            .unwrap();
        assert_eq!(authorized.intent(), intent);
        assert_eq!(authorized.object(), object);
        assert_eq!(authorized.record(), record);
        assert_eq!(authorized.record_charge(), 2 * RAW_STORE_PAGE_BYTES as u64);
        assert_eq!(
            authorized.new_global_charged_bytes(),
            2 * RAW_STORE_PAGE_BYTES as u64
        );
        let ref_shape = authorized.plan_shape().unwrap();
        assert_eq!(ref_shape.authored_page_count(), 1);
        assert_eq!(
            ref_shape.root_disposition(),
            RawStoreRefCowRootDisposition::Replaced
        );

        let mut receipt_scratch =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let receipt = admitted
            .layout_receipt_cow(receipt_shape, &mut receipt_scratch)
            .unwrap();
        let mut ref_scratch =
            [RawStoreRefAuthoringPage::EMPTY; RAW_STORE_REF_COW_MAX_AUTHORED_PAGES];
        let reference = admitted
            .layout_ref_cow_after_receipt(&receipt, ref_shape, None, &mut ref_scratch)
            .unwrap();
        let relation_before = admitted.ref_relation_closure();
        assert!(relation_before.ref_root().is_empty());
        let mut allocation_scratch = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        let plan = admitted
            .plan_ref_mutation(receipt, reference, &mut allocation_scratch)
            .unwrap();
        assert_eq!(
            raw_store_anchor_root(plan.proposed_anchor(), RawStoreTreeKind::Object),
            relation_before.object_root()
        );
        assert!(!raw_store_anchor_root(plan.proposed_anchor(), RawStoreTreeKind::Ref).is_empty());
        assert_eq!(plan.write_set_page_count(), 3);

        let mut rendered = [0u8; RAW_STORE_PAGE_BYTES];
        let receipt_fact = plan.render_write_set_page(0, &mut rendered).unwrap();
        assert_eq!(receipt_fact.kind(), RawStorePageKind::ReceiptTree);
        let ref_fact = plan.render_write_set_page(1, &mut rendered).unwrap();
        assert_eq!(ref_fact.kind(), RawStorePageKind::RefTree);
        let view = RawStoreTreePageView::parse(&rendered, anchor.committed_capacity_bytes).unwrap();
        let claim = view.entry(0);
        assert_eq!(read_u64(claim, 0), domain.claim_tree_domain_raw());
        assert_eq!(read_array(claim, 8), object_id);
        assert_eq!(read_array(claim, 40), object_id);
        assert_eq!(read_u64(claim, 72), 1);
        let allocation_fact = plan.render_write_set_page(2, &mut rendered).unwrap();
        assert_eq!(allocation_fact.kind(), RawStorePageKind::AllocationTree);

        let recovered = plan.recover_before_device_effect();
        assert_eq!(recovered.anchor(), base_anchor);
        assert_eq!(recovered.physical_closure(), base_physical);
        assert_eq!(recovered.ref_relation_closure(), base_relation);
        assert_eq!(recovered.current_object_tree_closure(), base_object_tree);
        assert_eq!(recovered.current_ref_tree_closure(), base_ref_tree);
        assert_eq!(recovered.current_receipt_tree_closure(), base_receipt_tree);
        assert_eq!(
            recovered.anchor().anchor_generation,
            base_anchor.anchor_generation
        );

        let mut recovery_path_scratch =
            [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let recovery_path = match recovered
            .begin_mutation_admission(intent.mutation_intent(), &mut recovery_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected Fresh recovery, got {other:?}"),
        };
        let recovery_shape = recovery_path
            .plan_terminal(RawStoreMutationTerminal::ObjectPutDeduplicated)
            .unwrap();
        let recovery_receipt = recovered
            .layout_receipt_cow(recovery_shape, &mut receipt_scratch)
            .unwrap();
        let mut recovery_claim_path_scratch =
            [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let recovery_claim_path = match recovered
            .begin_object_put_claim_match(intent, &mut recovery_claim_path_scratch)
            .unwrap()
            .finish()
            .unwrap()
        {
            RawStoreObjectPutClaimMatch::Insert(path) => path,
            RawStoreObjectPutClaimMatch::AlreadyClaimed(_) => {
                panic!("recovered empty Ref root unexpectedly contains the claim")
            }
        };
        let recovery_authorized = intent
            .verify_staged_payload(&payload_pages)
            .unwrap()
            .authorize_claim_insert(recovery_claim_path, object, record)
            .unwrap();
        let recovery_ref_shape = recovery_authorized.plan_shape().unwrap();
        let recovery_reference = recovered
            .layout_ref_cow_after_receipt(
                &recovery_receipt,
                recovery_ref_shape,
                None,
                &mut ref_scratch,
            )
            .unwrap();
        let mut recovery_allocation_scratch = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        let promoted = recovered
            .plan_ref_mutation(
                recovery_receipt,
                recovery_reference,
                &mut recovery_allocation_scratch,
            )
            .unwrap()
            .promote_after_durable(&mut [0xa5; RAW_STORE_PAGE_BYTES])
            .unwrap();
        let relation_after = promoted.ref_relation_closure();
        assert_eq!(relation_after.anchor_generation(), 13);
        assert_eq!(relation_after.object_root(), relation_before.object_root());
        assert!(!relation_after.ref_root().is_empty());
        assert_eq!(relation_after.business_ref_count(), 0);
        assert_eq!(relation_after.object_claim_count(), 1);
        assert_eq!(
            relation_after.logical_charged_bytes(),
            2 * RAW_STORE_PAGE_BYTES as u64
        );
    }

    #[test]
    fn geometry_is_checked_and_exposes_only_complete_segments() {
        let geometry = RawStoreGeometry::from_blocks((16 * 1024 * 1024 + 512) / 512, 512).unwrap();
        assert_eq!(geometry.live_capacity_bytes(), 16 * 1024 * 1024 + 512);
        assert_eq!(
            geometry.maximum_committed_capacity_bytes(),
            16 * 1024 * 1024
        );
        assert_eq!(
            RawStoreGeometry::from_blocks(u64::MAX, 4096),
            Err(RawStoreFormatError::CapacityOverflow)
        );
        assert_eq!(
            RawStoreGeometry::from_blocks(4096, 768),
            Err(RawStoreFormatError::InvalidLogicalBlockBytes)
        );
        assert_eq!(
            RawStoreGeometry::from_blocks(1, 512),
            Err(RawStoreFormatError::LiveCapacityTooSmall)
        );
    }

    #[test]
    fn formatter_anchor_round_trips_and_one_valid_anchor_wins() {
        let anchor = formatter_anchor();
        let page = anchor.encode().unwrap();
        assert_eq!(RawStoreAnchor::parse(&page, geometry()).unwrap(), anchor);

        let selection =
            select_newest_anchor(&page, &[0; RAW_STORE_PAGE_BYTES], geometry()).unwrap();
        assert_eq!(selection.active_index(), 0);
        assert_eq!(selection.inactive_index(), 1);
        assert_eq!(selection.anchor(), anchor);
    }

    #[test]
    fn selection_requires_unique_monotonic_store_history() {
        let older = committed_anchor(2).encode().unwrap();
        let newest = committed_anchor(3).encode().unwrap();
        let selection = select_newest_anchor(&older, &newest, geometry()).unwrap();
        assert_eq!(selection.active_index(), 1);
        assert_eq!(selection.anchor().anchor_generation, 3);
        assert_eq!(
            select_newest_anchor(&newest, &newest, geometry()),
            Err(RawStoreAnchorSelectionError::AmbiguousGeneration)
        );

        let mut other_store = committed_anchor(4);
        other_store.store_id = [0x91; 32];
        assert_eq!(
            select_newest_anchor(&newest, &other_store.encode().unwrap(), geometry()),
            Err(RawStoreAnchorSelectionError::DivergentHistory)
        );

        let mut regressed = committed_anchor(4);
        regressed.session_sequence = 1;
        let mut previous = committed_anchor(3);
        previous.session_sequence = 2;
        previous.clean_session_sequence = 1;
        assert_eq!(
            select_newest_anchor(
                &previous.encode().unwrap(),
                &regressed.encode().unwrap(),
                geometry()
            ),
            Err(RawStoreAnchorSelectionError::DivergentHistory)
        );

        let limited = RawStoreGeometry::from_blocks(16 * 1024 * 1024 / 512, 512).unwrap();
        let old_fits = committed_anchor(3).encode().unwrap();
        let mut new_requires_larger_device = committed_anchor(4);
        new_requires_larger_device.committed_capacity_bytes = 32 * 1024 * 1024;
        assert_eq!(
            select_newest_anchor(
                &old_fits,
                &new_requires_larger_device.encode().unwrap(),
                limited
            ),
            Err(RawStoreAnchorSelectionError::GeometryMismatch)
        );
    }

    #[test]
    fn anchor_rejects_crc_padding_marker_pointer_and_capacity_drift() {
        let canonical = committed_anchor(2).encode().unwrap();

        let mut corrupt = canonical;
        corrupt[100] ^= 1;
        assert_eq!(
            RawStoreAnchor::parse(&corrupt, geometry()),
            Err(RawStoreFormatError::InvalidChecksum)
        );

        let mut padded = canonical;
        padded[700] = 1;
        repair_crc(&mut padded);
        assert_eq!(
            RawStoreAnchor::parse(&padded, geometry()),
            Err(RawStoreFormatError::NonZeroReserved)
        );

        let mut marker = canonical;
        marker[RAW_STORE_ANCHOR_MARKER_OFFSET] ^= 1;
        assert_eq!(
            RawStoreAnchor::parse(&marker, geometry()),
            Err(RawStoreFormatError::InvalidCommitMarker)
        );

        let mut prefix_pointer = committed_anchor(2);
        prefix_pointer.object_root_offset = RAW_STORE_RESERVED_PREFIX_OFFSET;
        prefix_pointer.object_root_digest = [0x31; 32];
        assert_eq!(
            prefix_pointer.encode(),
            Err(RawStoreFormatError::InvalidRoot)
        );

        let mut segment_header_pointer = committed_anchor(2);
        segment_header_pointer.allocation_root_offset = RAW_STORE_ARENA_OFFSET;
        assert_eq!(
            segment_header_pointer.encode(),
            Err(RawStoreFormatError::InvalidRoot)
        );

        let mut segment_header_cursor = committed_anchor(2);
        segment_header_cursor.allocation_cursor = RAW_STORE_ARENA_OFFSET + RAW_STORE_SEGMENT_BYTES;
        assert_eq!(
            segment_header_cursor.encode(),
            Err(RawStoreFormatError::InvalidAllocationCursor)
        );

        let mut partial_segment = committed_anchor(2);
        partial_segment.committed_capacity_bytes += RAW_STORE_PAGE_BYTES as u64;
        assert_eq!(
            partial_segment.encode(),
            Err(RawStoreFormatError::InvalidCommittedCapacity)
        );

        let overflow = committed_anchor(u64::MAX);
        assert_eq!(
            overflow.encode(),
            Err(RawStoreFormatError::InvalidGeneration)
        );
    }

    #[test]
    fn anchor_rejects_unknown_session_flags() {
        // Session flags live as a u32 at byte offset 20; only bits 0 (open) and
        // 1 (recovered-open) are defined. Set bit 2 alongside a defined flag and
        // repair the CRC so parse reaches the flag classifier, not the checksum.
        let mut unknown_flag = committed_anchor(2).encode().unwrap();
        put_u32(&mut unknown_flag, 20, RAW_STORE_FLAG_OPEN | 0x4);
        repair_crc(&mut unknown_flag);
        assert_eq!(
            RawStoreAnchor::parse(&unknown_flag, geometry()),
            Err(RawStoreFormatError::UnknownFlags)
        );
    }

    #[test]
    fn session_and_root_pairs_are_exact() {
        let mut invalid_open = committed_anchor(2);
        invalid_open.clean_session_sequence = invalid_open.session_sequence;
        assert_eq!(
            invalid_open.encode(),
            Err(RawStoreFormatError::InvalidSession)
        );

        let mut invalid_recovery = committed_anchor(2);
        invalid_recovery.session_state = RawStoreSessionState::RecoveredOpen;
        assert_eq!(
            invalid_recovery.encode(),
            Err(RawStoreFormatError::InvalidSession)
        );

        let mut half_root = committed_anchor(2);
        half_root.ref_root_digest = [0x41; 32];
        assert_eq!(half_root.encode(), Err(RawStoreFormatError::InvalidRoot));

        let mut zero_transaction = committed_anchor(2);
        zero_transaction.last_transaction_offset = 0;
        zero_transaction.last_transaction_digest = [0; 32];
        assert_eq!(
            zero_transaction.encode(),
            Err(RawStoreFormatError::InvalidTransaction)
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn only_business_transactions_require_a_new_receipt_root() {
        let base = RawStoreRootPair {
            offset: RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64,
            digest: [0x41; 32],
        };
        let changed = RawStoreRootPair {
            offset: base.offset() + RAW_STORE_PAGE_BYTES as u64,
            digest: [0x42; 32],
        };
        for operation in [
            RawStoreTransactionOperation::ObjectPut,
            RawStoreTransactionOperation::RefCompareExchange,
            RawStoreTransactionOperation::ObjectRelease,
        ] {
            assert!(!raw_store_receipt_relation_initially_closed(
                operation, changed, base
            ));
            assert!(!raw_store_receipt_relation_initially_closed(
                operation, base, base
            ));
        }
        for operation in [
            RawStoreTransactionOperation::Open,
            RawStoreTransactionOperation::RecoverOpen,
            RawStoreTransactionOperation::Close,
            RawStoreTransactionOperation::Grow,
            RawStoreTransactionOperation::CleanSegment,
            RawStoreTransactionOperation::ReclaimSegment,
        ] {
            assert!(raw_store_receipt_relation_initially_closed(
                operation, base, base
            ));
            assert!(!raw_store_receipt_relation_initially_closed(
                operation, changed, base
            ));
        }
    }

    #[test]
    fn reserved_prefix_requires_one_contiguous_complete_zero_observation() {
        let mut verifier = RawStoreReservedPrefixVerifier::new();
        let zeros = [0u8; 64 * 1024];
        let mut offset = RAW_STORE_RESERVED_PREFIX_OFFSET;
        while offset < RAW_STORE_ARENA_OFFSET {
            let remaining = (RAW_STORE_ARENA_OFFSET - offset) as usize;
            let bytes = &zeros[..core::cmp::min(remaining, zeros.len())];
            verifier.observe(offset, bytes).unwrap();
            offset += bytes.len() as u64;
        }
        assert_eq!(verifier.finish(), Ok(()));

        let mut incomplete = RawStoreReservedPrefixVerifier::new();
        incomplete
            .observe(RAW_STORE_RESERVED_PREFIX_OFFSET, &zeros)
            .unwrap();
        assert_eq!(
            incomplete.finish(),
            Err(RawStoreFormatError::IncompleteReservedPrefix)
        );

        let mut out_of_order = RawStoreReservedPrefixVerifier::new();
        assert_eq!(
            out_of_order.observe(RAW_STORE_RESERVED_PREFIX_OFFSET + 4096, &[0; 4096]),
            Err(RawStoreFormatError::ReservedPrefixOutOfOrder)
        );

        let mut nonzero = [0u8; 4096];
        nonzero[2048] = 1;
        assert_eq!(
            out_of_order.observe(RAW_STORE_RESERVED_PREFIX_OFFSET, &nonzero),
            Err(RawStoreFormatError::NonZeroReservedPrefix)
        );
    }

    #[cfg(feature = "raw-store-format")]
    fn tree_page(kind: RawStoreTreeKind, level: u8, entries: &[u8]) -> [u8; RAW_STORE_PAGE_BYTES] {
        tree_page_at(
            kind,
            level,
            RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64,
            None,
            entries,
        )
    }

    #[cfg(feature = "raw-store-format")]
    fn tree_page_at(
        kind: RawStoreTreeKind,
        level: u8,
        self_offset: u64,
        reserved_navigation: Option<(u64, [u8; 32])>,
        entries: &[u8],
    ) -> [u8; RAW_STORE_PAGE_BYTES] {
        let entry_bytes = if level == 0 {
            kind.leaf_entry_bytes()
        } else {
            80
        };
        assert_eq!(entries.len() % entry_bytes, 0);
        let mut page = [0u8; RAW_STORE_PAGE_BYTES];
        page[..8].copy_from_slice(&RAW_STORE_TREE_PAGE_MAGIC);
        put_u16(&mut page, 8, RAW_STORE_FORMAT_VERSION);
        put_u16(&mut page, 10, kind as u16);
        page[12] = level;
        put_u16(&mut page, 14, (entries.len() / entry_bytes) as u16);
        put_u16(&mut page, 16, RAW_STORE_TREE_HEADER_BYTES as u16);
        put_u64(&mut page, 24, 1);
        put_u64(&mut page, 32, self_offset);
        if let Some((offset, digest)) = reserved_navigation {
            put_u64(&mut page, 40, offset);
            page[48..80].copy_from_slice(&digest);
        }
        put_u32(&mut page, 80, entries.len() as u32);
        page[RAW_STORE_TREE_HEADER_BYTES..RAW_STORE_TREE_HEADER_BYTES + entries.len()]
            .copy_from_slice(entries);
        let digest = raw_store_tree_page_digest(kind, &page).unwrap();
        page[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
        page
    }

    #[cfg(feature = "raw-store-format")]
    fn object_entry(id: u8, header_offset: u64, payload_bytes: u64) -> [u8; 96] {
        let mut entry = [0u8; 96];
        entry[8..40].fill(id);
        put_u64(&mut entry, 40, header_offset);
        put_u64(&mut entry, 48, payload_bytes);
        let payload_pages = core::cmp::max(1, payload_bytes.div_ceil(RAW_STORE_PAGE_BYTES as u64));
        put_u32(&mut entry, 56, (1 + payload_pages) as u32);
        entry[64..96].fill(id + 0x40);
        entry
    }

    #[cfg(feature = "raw-store-format")]
    fn exact_object_entry(
        object_id: [u8; 32],
        header_offset: u64,
        payload_bytes: u64,
        header_digest: [u8; 32],
    ) -> [u8; 96] {
        let mut entry = [0u8; 96];
        entry[8..40].copy_from_slice(&object_id);
        put_u64(&mut entry, 40, header_offset);
        put_u64(&mut entry, 48, payload_bytes);
        let payload_pages = core::cmp::max(1, payload_bytes.div_ceil(RAW_STORE_PAGE_BYTES as u64));
        put_u32(&mut entry, 56, (1 + payload_pages) as u32);
        entry[64..96].copy_from_slice(&header_digest);
        entry
    }

    #[cfg(feature = "raw-store-format")]
    fn ref_entry(
        domain_id: u64,
        ref_key: [u8; 32],
        object_id: [u8; 32],
        ref_sequence: u64,
    ) -> [u8; 80] {
        let mut entry = [0u8; 80];
        put_u64(&mut entry, 0, domain_id);
        entry[8..40].copy_from_slice(&ref_key);
        entry[40..72].copy_from_slice(&object_id);
        put_u64(&mut entry, 72, ref_sequence);
        entry
    }

    #[cfg(feature = "raw-store-format")]
    fn receipt_entry(
        domain_id: u64,
        operation_id: u64,
        request_digest: [u8; 32],
        operation: RawStoreTransactionOperation,
        provider_status: u32,
        result0: u64,
        result1: u64,
        anchor_generation: u64,
    ) -> [u8; 104] {
        let mut entry = [0u8; 104];
        put_u64(&mut entry, 0, domain_id);
        put_u64(&mut entry, 8, operation_id);
        entry[40..72].copy_from_slice(&request_digest);
        put_u16(&mut entry, 72, operation as u16);
        put_u32(&mut entry, 76, provider_status);
        put_u64(&mut entry, 80, result0);
        put_u64(&mut entry, 88, result1);
        put_u64(&mut entry, 96, anchor_generation);
        entry
    }

    #[cfg(feature = "raw-store-format")]
    fn internal_entry(key: &[u8], child_offset: u64, child_digest: [u8; 32]) -> [u8; 80] {
        assert_eq!(key.len(), 40);
        let mut entry = [0u8; 80];
        entry[..40].copy_from_slice(key);
        put_u64(&mut entry, 40, child_offset);
        entry[48..80].copy_from_slice(&child_digest);
        entry
    }

    #[cfg(feature = "raw-store-format")]
    fn write_set_digest(pairs: &[(u64, [u8; 32])]) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(RAW_STORE_WRITE_SET_DIGEST_DOMAIN);
        hasher.update(&(pairs.len() as u64).to_le_bytes());
        for (offset, digest) in pairs {
            hasher.update(&offset.to_le_bytes());
            hasher.update(digest);
        }
        *hasher.finalize().as_bytes()
    }

    #[cfg(feature = "raw-store-format")]
    fn put_anchor_root_pair(
        page: &mut [u8],
        offset: usize,
        root_offset: u64,
        root_digest: [u8; 32],
    ) {
        put_u64(page, offset, root_offset);
        page[offset + 8..offset + 40].copy_from_slice(&root_digest);
    }

    #[cfg(feature = "raw-store-format")]
    fn transaction_page(
        base_index: u8,
        base: RawStoreAnchor,
        proposed_index: u8,
        proposed: RawStoreAnchor,
        operation: RawStoreTransactionOperation,
        domain: u64,
        write_set: &[(u64, [u8; 32])],
    ) -> [u8; RAW_STORE_PAGE_BYTES] {
        let base_page = base.encode().unwrap();
        let proposed_page = proposed.encode().unwrap();
        let mut page = [0u8; RAW_STORE_PAGE_BYTES];
        page[..8].copy_from_slice(&RAW_STORE_TRANSACTION_PAGE_MAGIC);
        put_u16(&mut page, 8, RAW_STORE_FORMAT_VERSION);
        put_u16(&mut page, 10, RAW_STORE_TRANSACTION_HEADER_BYTES as u16);
        put_u16(&mut page, 12, RawStorePageKind::Transaction as u16);
        put_u16(&mut page, 14, operation as u16);
        page[20] = proposed_index;
        page[21] = base.session_state.flags() as u8;
        page[22] = proposed.session_state.flags() as u8;
        put_u64(&mut page, 24, 1);
        put_u64(&mut page, 32, proposed.last_transaction_offset);
        put_u64(&mut page, 40, base.anchor_generation);
        page[48..80]
            .copy_from_slice(&raw_store_anchor_page_digest(base_index, &base_page).unwrap());
        put_u64(&mut page, 80, base.session_sequence);
        put_u64(&mut page, 88, base.clean_session_sequence);
        put_u64(&mut page, 96, base.unclean_recovery_count);
        put_u64(&mut page, 104, base.committed_capacity_bytes);
        put_u64(&mut page, 112, base.allocation_cursor);
        put_u64(&mut page, 120, base.charged_bytes);
        put_u64(&mut page, 128, proposed.anchor_generation);
        put_u64(&mut page, 136, proposed.session_sequence);
        put_u64(&mut page, 144, proposed.clean_session_sequence);
        put_u64(&mut page, 152, proposed.unclean_recovery_count);
        put_u64(&mut page, 160, proposed.committed_capacity_bytes);
        put_u64(&mut page, 168, proposed.allocation_cursor);
        put_u64(&mut page, 176, proposed.charged_bytes);
        put_u64(&mut page, 184, domain);
        put_u64(&mut page, 192, proposed.anchor_generation);
        page[200..232].fill(0x52);
        for (offset, base_offset, base_digest, proposed_offset, proposed_digest) in [
            (
                232,
                base.allocation_root_offset,
                base.allocation_root_digest,
                proposed.allocation_root_offset,
                proposed.allocation_root_digest,
            ),
            (
                312,
                base.object_root_offset,
                base.object_root_digest,
                proposed.object_root_offset,
                proposed.object_root_digest,
            ),
            (
                392,
                base.ref_root_offset,
                base.ref_root_digest,
                proposed.ref_root_offset,
                proposed.ref_root_digest,
            ),
            (
                472,
                base.receipt_root_offset,
                base.receipt_root_digest,
                proposed.receipt_root_offset,
                proposed.receipt_root_digest,
            ),
        ] {
            put_anchor_root_pair(&mut page, offset, base_offset, base_digest);
            put_anchor_root_pair(&mut page, offset + 40, proposed_offset, proposed_digest);
        }
        put_u64(&mut page, 552, write_set.len() as u64);
        page[560..592].copy_from_slice(&write_set_digest(write_set));
        page[592..624].copy_from_slice(
            &raw_store_proposed_anchor_intent_digest(proposed_index, &proposed_page).unwrap(),
        );
        let digest = raw_store_page_digest(RawStorePageKind::Transaction, &page).unwrap();
        page[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
        page
    }

    #[cfg(feature = "raw-store-format")]
    fn committed_transaction_fixture() -> (
        [u8; RAW_STORE_PAGE_BYTES],
        [u8; RAW_STORE_PAGE_BYTES],
        [u8; RAW_STORE_PAGE_BYTES],
        [(u64, [u8; 32]); 2],
    ) {
        let base = committed_anchor(2);
        let base_page = base.encode().unwrap();
        let transaction_offset = RAW_STORE_ARENA_OFFSET + 10 * RAW_STORE_PAGE_BYTES as u64;
        let allocation_offset = transaction_offset + RAW_STORE_PAGE_BYTES as u64;
        let object_offset = allocation_offset + RAW_STORE_PAGE_BYTES as u64;
        let write_set = [(allocation_offset, [0x91; 32]), (object_offset, [0x92; 32])];
        let mut proposed = RawStoreAnchor {
            anchor_generation: 3,
            allocation_cursor: object_offset + RAW_STORE_PAGE_BYTES as u64,
            last_transaction_offset: transaction_offset,
            last_transaction_digest: [0xa5; 32],
            allocation_root_offset: allocation_offset,
            allocation_root_digest: write_set[0].1,
            object_root_offset: object_offset,
            object_root_digest: write_set[1].1,
            charged_bytes: 4 * RAW_STORE_PAGE_BYTES as u64,
            ..base
        };
        let transaction = transaction_page(
            0,
            base,
            1,
            proposed,
            RawStoreTransactionOperation::ObjectPut,
            9,
            &write_set,
        );
        proposed.last_transaction_digest = read_array(&transaction, RAW_STORE_PAGE_DIGEST_OFFSET);
        let proposed_page = proposed.encode().unwrap();
        (base_page, proposed_page, transaction, write_set)
    }

    #[test]
    fn anchor_encode_into_replaces_dirty_page_and_preserves_canonical_bytes() {
        for anchor in [formatter_anchor(), committed_anchor(7)] {
            let expected = anchor.encode().unwrap();
            let mut output = [0xa5; RAW_STORE_PAGE_BYTES];
            anchor.encode_into(&mut output).unwrap();
            assert_eq!(output, expected);
            assert_eq!(RawStoreAnchor::parse(&output, geometry()).unwrap(), anchor);
        }
        let mut invalid = formatter_anchor();
        invalid.anchor_generation = 0;
        let mut output = [0xa5; RAW_STORE_PAGE_BYTES];
        assert_eq!(
            invalid.encode_into(&mut output),
            Err(RawStoreFormatError::InvalidGeneration)
        );
        assert_eq!(output, [0xa5; RAW_STORE_PAGE_BYTES]);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn compact_transaction_reconstructs_independent_wire_and_rejects_tampering() {
        let (_, anchor_page, expected, _) = committed_transaction_fixture();
        let proposed = RawStoreAnchor::parse(&anchor_page, geometry()).unwrap();
        let mut header = [0; RAW_STORE_TRANSACTION_HEADER_BYTES];
        header.copy_from_slice(&expected[..RAW_STORE_TRANSACTION_HEADER_BYTES]);
        let mut output = [0xa5; RAW_STORE_PAGE_BYTES];
        render_raw_store_transaction(&header, proposed, &mut output).unwrap();
        assert_eq!(output, expected);
        // All reserved tail bytes must be reset when the existing device buffer held another page.
        output.fill(0xff);
        render_raw_store_transaction(&header, proposed, &mut output).unwrap();
        assert_eq!(output, expected);
        for offset in [
            16,
            23,
            200,
            560,
            592,
            RAW_STORE_TRANSACTION_HEADER_BYTES - 1,
        ] {
            let mut corrupt = header;
            corrupt[offset] ^= 1;
            assert!(render_raw_store_transaction(&corrupt, proposed, &mut output).is_err());
        }
        let mut corrupt_anchor = proposed;
        corrupt_anchor.last_transaction_digest[0] ^= 1;
        assert!(render_raw_store_transaction(&header, corrupt_anchor, &mut output).is_err());
    }

    #[cfg(feature = "raw-store-format")]
    fn transaction_for_tree_claims(
        allocation_root: RawStoreRootPair,
        base_object_root: RawStoreRootPair,
        proposed_object_root: RawStoreRootPair,
        transaction_offset: u64,
    ) -> (
        [u8; RAW_STORE_PAGE_BYTES],
        [u8; RAW_STORE_PAGE_BYTES],
        [u8; RAW_STORE_PAGE_BYTES],
    ) {
        let mut base = committed_anchor(2);
        base.allocation_cursor = transaction_offset + RAW_STORE_PAGE_BYTES as u64;
        base.allocation_root_offset = allocation_root.offset();
        base.allocation_root_digest = allocation_root.digest();
        base.object_root_offset = base_object_root.offset();
        base.object_root_digest = base_object_root.digest();
        base.charged_bytes = 8 * RAW_STORE_PAGE_BYTES as u64;
        let base_page = base.encode().unwrap();

        let mut proposed = RawStoreAnchor {
            anchor_generation: 3,
            last_transaction_offset: transaction_offset,
            last_transaction_digest: [0xa5; 32],
            object_root_offset: proposed_object_root.offset(),
            object_root_digest: proposed_object_root.digest(),
            ..base
        };
        let write_set = [(proposed_object_root.offset(), proposed_object_root.digest())];
        let transaction = transaction_page(
            0,
            base,
            1,
            proposed,
            RawStoreTransactionOperation::ObjectPut,
            9,
            &write_set,
        );
        proposed.last_transaction_digest = read_array(&transaction, RAW_STORE_PAGE_DIGEST_OFFSET);
        (base_page, proposed.encode().unwrap(), transaction)
    }

    #[cfg(feature = "raw-store-format")]
    #[derive(Clone, Copy)]
    enum ReceiptRootMembership {
        CurrentOnly,
        BaseOnly,
        Shared,
    }

    #[cfg(feature = "raw-store-format")]
    fn assert_receipt_generation_drift_rejected(membership: ReceiptRootMembership) {
        const SEGMENTS: usize = 15;
        let allocation_offset = RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64;
        let receipt_offset = allocation_offset + RAW_STORE_PAGE_BYTES as u64;
        let base_receipt_root_offset = receipt_offset + RAW_STORE_PAGE_BYTES as u64;
        let current_receipt_root_offset = base_receipt_root_offset + RAW_STORE_PAGE_BYTES as u64;
        let transaction_offset = current_receipt_root_offset + RAW_STORE_PAGE_BYTES as u64;
        let receipt_anchor_generation = match membership {
            ReceiptRootMembership::CurrentOnly => 4,
            ReceiptRootMembership::BaseOnly | ReceiptRootMembership::Shared => 3,
        };
        let receipt = receipt_entry(
            8,
            1,
            [0x72; 32],
            RawStoreTransactionOperation::ObjectPut,
            0,
            receipt_anchor_generation,
            1,
            receipt_anchor_generation,
        );
        let receipt_page =
            tree_page_at(RawStoreTreeKind::Receipt, 0, receipt_offset, None, &receipt);
        let receipt_leaf_root = RawStoreRootPair {
            offset: receipt_offset,
            digest: read_array(&receipt_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let base_receipt_root_page = tree_page_at(
            RawStoreTreeKind::Receipt,
            1,
            base_receipt_root_offset,
            None,
            &internal_entry(
                &receipt[..40],
                receipt_leaf_root.offset(),
                receipt_leaf_root.digest(),
            ),
        );
        let current_receipt_root_page = tree_page_at(
            RawStoreTreeKind::Receipt,
            1,
            current_receipt_root_offset,
            None,
            &internal_entry(
                &receipt[..40],
                receipt_leaf_root.offset(),
                receipt_leaf_root.digest(),
            ),
        );
        let base_receipt_root = if matches!(membership, ReceiptRootMembership::Shared) {
            RawStoreRootPair {
                offset: base_receipt_root_offset,
                digest: read_array(&base_receipt_root_page, RAW_STORE_PAGE_DIGEST_OFFSET),
            }
        } else {
            receipt_leaf_root
        };
        let current_receipt_root = if matches!(membership, ReceiptRootMembership::Shared) {
            RawStoreRootPair {
                offset: current_receipt_root_offset,
                digest: read_array(&current_receipt_root_page, RAW_STORE_PAGE_DIGEST_OFFSET),
            }
        } else {
            receipt_leaf_root
        };
        let allocation_page = tree_page_at(
            RawStoreTreeKind::Allocation,
            0,
            allocation_offset,
            None,
            &allocation_entry(0, 1, RawStoreSegmentState::Active, 3, 4, [0x41; 32]),
        );
        let allocation_root = RawStoreRootPair {
            offset: allocation_offset,
            digest: read_array(&allocation_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };

        let mut base = committed_anchor(2);
        base.allocation_cursor = transaction_offset + RAW_STORE_PAGE_BYTES as u64;
        base.allocation_root_offset = allocation_root.offset();
        base.allocation_root_digest = allocation_root.digest();
        base.object_root_offset = 0;
        base.object_root_digest = [0; 32];
        base.ref_root_offset = 0;
        base.ref_root_digest = [0; 32];
        if matches!(
            membership,
            ReceiptRootMembership::BaseOnly | ReceiptRootMembership::Shared
        ) {
            base.receipt_root_offset = base_receipt_root.offset();
            base.receipt_root_digest = base_receipt_root.digest();
        } else {
            base.receipt_root_offset = 0;
            base.receipt_root_digest = [0; 32];
        }
        base.charged_bytes = 4 * RAW_STORE_PAGE_BYTES as u64;
        let base_page = base.encode().unwrap();

        let mut proposed = RawStoreAnchor {
            anchor_generation: 3,
            last_transaction_offset: transaction_offset,
            last_transaction_digest: [0xa5; 32],
            ..base
        };
        if matches!(
            membership,
            ReceiptRootMembership::CurrentOnly | ReceiptRootMembership::Shared
        ) {
            proposed.receipt_root_offset = current_receipt_root.offset();
            proposed.receipt_root_digest = current_receipt_root.digest();
        } else {
            proposed.receipt_root_offset = 0;
            proposed.receipt_root_digest = [0; 32];
        }
        let write_set = [(current_receipt_root.offset(), current_receipt_root.digest())];
        let transaction_page = transaction_page(
            0,
            base,
            1,
            proposed,
            RawStoreTransactionOperation::ObjectPut,
            9,
            &write_set,
        );
        proposed.last_transaction_digest =
            read_array(&transaction_page, RAW_STORE_PAGE_DIGEST_OFFSET);
        let proposed_page = proposed.encode().unwrap();
        let selection = select_newest_anchor(&base_page, &proposed_page, geometry()).unwrap();
        let selected =
            bind_selected_raw_store_transaction(selection, &proposed_page, &transaction_page)
                .unwrap();
        let (walked_allocation, allocation_closure) =
            walk_single_tree_page(RawStoreTreeKind::Allocation, &allocation_page);
        let mut scratch = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mut ledger = RawStorePhysicalPageLedger::new(
            selection.active_index(),
            selection.anchor(),
            &mut scratch,
        )
        .unwrap();
        ledger
            .claim_current_allocation_tree(walked_allocation.view())
            .unwrap();
        ledger
            .close_current_allocation_tree(allocation_closure)
            .unwrap();
        ledger.observe_selected_transaction(selected).unwrap();

        let receipt_index = raw_store_tree_index(RawStoreTreeKind::Receipt);
        let walked_receipt = if matches!(membership, ReceiptRootMembership::Shared) {
            let mut premature_current = RawStoreTreeClosureVerifier::new();
            premature_current
                .begin(
                    RawStoreTreeKind::Receipt,
                    current_receipt_root.offset(),
                    current_receipt_root.digest(),
                    proposed.committed_capacity_bytes,
                )
                .unwrap();
            let walked_current_root = premature_current
                .consume(&current_receipt_root_page)
                .unwrap();
            let before_current = ledger.observed_live_pages;
            assert_eq!(
                ledger.observe_tree_page(walked_current_root),
                Err(RawStoreFormatError::PhysicalPageClaimMismatch)
            );
            assert_eq!(ledger.observed_live_pages, before_current);
            assert_eq!(ledger.current_trees[receipt_index].observed_pages, 0);

            let mut base_walker = RawStoreTreeClosureVerifier::new();
            base_walker
                .begin(
                    RawStoreTreeKind::Receipt,
                    base_receipt_root.offset(),
                    base_receipt_root.digest(),
                    proposed.committed_capacity_bytes,
                )
                .unwrap();
            let walked_root = base_walker.consume(&base_receipt_root_page).unwrap();
            ledger.observe_tree_page(walked_root).unwrap();
            base_walker.consume(&receipt_page).unwrap()
        } else {
            walk_single_tree_page(RawStoreTreeKind::Receipt, &receipt_page).0
        };
        let observed_live_pages = ledger.observed_live_pages;
        assert_eq!(
            ledger.observe_tree_page(walked_receipt),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        assert_eq!(ledger.observed_live_pages, observed_live_pages);
        assert_eq!(ledger.current_trees[receipt_index].observed_pages, 0);
        assert_eq!(
            ledger.base_trees[receipt_index].observed_pages,
            u64::from(matches!(membership, ReceiptRootMembership::Shared))
        );
        assert_eq!(ledger.segments[0].claims[1], 0);
    }

    #[cfg(feature = "raw-store-format")]
    fn walk_single_tree_page<'page>(
        kind: RawStoreTreeKind,
        page: &'page [u8; RAW_STORE_PAGE_BYTES],
    ) -> (RawStoreWalkedTreePage<'page>, RawStoreTreeClosure) {
        let root = RawStoreRootPair {
            offset: read_u64(page, 32),
            digest: read_array(page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let mut verifier = Box::new(RawStoreTreeClosureVerifier::new());
        verifier
            .begin(kind, root.offset(), root.digest(), 16 * 1024 * 1024)
            .unwrap();
        let walked = verifier.consume(page).unwrap();
        let closure = verifier.finish().unwrap();
        (walked, closure)
    }

    #[cfg(feature = "raw-store-format")]
    fn object_id_for_pages(payload_bytes: u64, pages: &[[u8; RAW_STORE_PAGE_BYTES]]) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(RAW_STORE_OBJECT_ID_DIGEST_DOMAIN);
        let mut remaining = payload_bytes as usize;
        for page in pages {
            let used = core::cmp::min(remaining, RAW_STORE_PAGE_BYTES);
            hasher.update(&page[..used]);
            remaining -= used;
        }
        assert_eq!(remaining, 0);
        *hasher.finalize().as_bytes()
    }

    #[cfg(feature = "raw-store-format")]
    fn object_header_page(
        self_offset: u64,
        payload_bytes: u64,
        pages: &[[u8; RAW_STORE_PAGE_BYTES]],
        object_id: [u8; 32],
    ) -> [u8; RAW_STORE_PAGE_BYTES] {
        let mut header = [0u8; RAW_STORE_PAGE_BYTES];
        header[..8].copy_from_slice(&RAW_STORE_OBJECT_HEADER_MAGIC);
        put_u16(&mut header, 8, RAW_STORE_FORMAT_VERSION);
        put_u16(&mut header, 10, RAW_STORE_OBJECT_HEADER_BYTES as u16);
        put_u16(&mut header, 12, RawStorePageKind::ObjectHeader as u16);
        put_u64(&mut header, 16, 3);
        put_u64(&mut header, 24, self_offset);
        header[32..64].copy_from_slice(&object_id);
        put_u64(&mut header, 64, payload_bytes);
        put_u32(&mut header, 72, pages.len() as u32);
        put_u32(&mut header, 76, pages.len() as u32 + 1);
        put_u64(&mut header, 80, 7);
        for (index, page) in pages.iter().enumerate() {
            let digest = raw_store_object_payload_page_digest(page).unwrap();
            header[96 + index * 32..128 + index * 32].copy_from_slice(&digest);
        }
        let digest = raw_store_page_digest(RawStorePageKind::ObjectHeader, &header).unwrap();
        header[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
        header
    }

    #[cfg(feature = "raw-store-format")]
    fn segment_header_page(
        store_id: [u8; 32],
        segment_index: u64,
        generation: u64,
        previous_generation: u64,
        activated_anchor_generation: u64,
    ) -> [u8; RAW_STORE_PAGE_BYTES] {
        let mut header = [0u8; RAW_STORE_PAGE_BYTES];
        header[..8].copy_from_slice(&RAW_STORE_SEGMENT_HEADER_MAGIC);
        put_u16(&mut header, 8, RAW_STORE_FORMAT_VERSION);
        put_u16(&mut header, 10, RAW_STORE_SEGMENT_HEADER_BYTES as u16);
        put_u16(&mut header, 12, RawStorePageKind::SegmentHeader as u16);
        header[16..48].copy_from_slice(&store_id);
        put_u64(&mut header, 48, segment_index);
        put_u64(
            &mut header,
            56,
            RAW_STORE_ARENA_OFFSET + segment_index * RAW_STORE_SEGMENT_BYTES,
        );
        put_u64(&mut header, 64, generation);
        put_u64(&mut header, 72, previous_generation);
        put_u64(&mut header, 80, activated_anchor_generation);
        let digest = raw_store_page_digest(RawStorePageKind::SegmentHeader, &header).unwrap();
        header[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
        header
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn segment_digest_stream_matches_independent_complete_pages() {
        for (store, index, generation, activation) in [
            ([0x51; 32], 0, 1, 1),
            ([0x92; 32], 7, 2, 19),
            ([0xff; 32], 255, u64::MAX - 1, u64::MAX - 1),
        ] {
            let expected =
                segment_header_page(store, index, generation, generation - 1, activation);
            let mut output = [0xa5; RAW_STORE_PAGE_BYTES];
            encode_raw_store_segment_header(store, index, generation, activation, &mut output)
                .unwrap();
            assert_eq!(output, expected);
            assert_eq!(
                raw_store_segment_header_digest(store, index, generation, activation).unwrap(),
                read_array(&expected, RAW_STORE_PAGE_DIGEST_OFFSET)
            );
        }
        for (index, generation, error) in [
            (0, 0, RawStoreFormatError::InvalidGeneration),
            (u64::MAX, 1, RawStoreFormatError::CapacityOverflow),
        ] {
            let mut output = [0xa5; RAW_STORE_PAGE_BYTES];
            assert_eq!(
                encode_raw_store_segment_header([1; 32], index, generation, 1, &mut output),
                Err(error)
            );
            assert_eq!(
                raw_store_segment_header_digest([1; 32], index, generation, 1),
                Err(error)
            );
        }
    }

    #[cfg(feature = "raw-store-format")]
    fn allocation_entry(
        segment_index: u64,
        segment_generation: u64,
        state: RawStoreSegmentState,
        live_pages: u32,
        charged_pages: u32,
        header_digest: [u8; 32],
    ) -> [u8; 96] {
        let mut entry = [0u8; 96];
        put_u64(&mut entry, 0, segment_index);
        put_u64(&mut entry, 40, segment_generation);
        entry[48] = state as u8;
        put_u32(&mut entry, 56, live_pages);
        put_u32(&mut entry, 60, charged_pages);
        entry[64..96].copy_from_slice(&header_digest);
        entry
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn tree_page_envelope_and_object_leaf_are_exact() {
        let mut entries = [0u8; 192];
        entries[..96].copy_from_slice(&object_entry(1, RAW_STORE_ARENA_OFFSET + 0x1000, 0));
        entries[96..].copy_from_slice(&object_entry(2, RAW_STORE_ARENA_OFFSET + 0x3000, 4097));
        let page = tree_page(RawStoreTreeKind::Object, 0, &entries);
        let view = RawStoreTreePageView::parse(&page, 16 * 1024 * 1024).unwrap();
        assert_eq!(view.kind(), RawStoreTreeKind::Object);
        assert_eq!(view.level(), 0);
        assert_eq!(view.entry_count(), 2);
        assert_eq!(view.segment_generation(), 1);
        assert_eq!(
            view.self_offset(),
            RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64
        );
        assert!(page[40..80].iter().all(|byte| *byte == 0));
        assert_eq!(view.payload(), entries);
        assert_eq!(
            view.page_digest(),
            read_array(&page, RAW_STORE_PAGE_DIGEST_OFFSET)
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn tree_page_rejects_digest_tail_order_and_value_drift() {
        let entries = object_entry(1, RAW_STORE_ARENA_OFFSET + 0x1000, 0);
        let canonical = tree_page(RawStoreTreeKind::Object, 0, &entries);

        let mut bad_digest = canonical;
        bad_digest[2000] = 1;
        assert_eq!(
            RawStoreTreePageView::parse(&bad_digest, 16 * 1024 * 1024).unwrap_err(),
            RawStoreFormatError::NonZeroReserved
        );

        let mut bad_hash = canonical;
        bad_hash[RAW_STORE_PAGE_DIGEST_OFFSET] ^= 1;
        assert_eq!(
            RawStoreTreePageView::parse(&bad_hash, 16 * 1024 * 1024).unwrap_err(),
            RawStoreFormatError::InvalidPageDigest
        );

        let obsolete_navigation = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64,
            Some((
                RAW_STORE_ARENA_OFFSET + 2 * RAW_STORE_PAGE_BYTES as u64,
                [0x5a; 32],
            )),
            &entries,
        );
        assert_eq!(
            RawStoreTreePageView::parse(&obsolete_navigation, 16 * 1024 * 1024).unwrap_err(),
            RawStoreFormatError::NonZeroReserved
        );

        let mut duplicate = [0u8; 192];
        duplicate[..96].copy_from_slice(&entries);
        duplicate[96..].copy_from_slice(&entries);
        let duplicate = tree_page(RawStoreTreeKind::Object, 0, &duplicate);
        assert_eq!(
            RawStoreTreePageView::parse(&duplicate, 16 * 1024 * 1024).unwrap_err(),
            RawStoreFormatError::InvalidEntryKey
        );

        let mut bad_record = entries;
        put_u32(&mut bad_record, 56, 3);
        let bad_record = tree_page(RawStoreTreeKind::Object, 0, &bad_record);
        assert_eq!(
            RawStoreTreePageView::parse(&bad_record, 16 * 1024 * 1024).unwrap_err(),
            RawStoreFormatError::InvalidEntryValue
        );

        let crossing_record = object_entry(
            1,
            RAW_STORE_ARENA_OFFSET + RAW_STORE_SEGMENT_BYTES - RAW_STORE_PAGE_BYTES as u64,
            4096,
        );
        assert_eq!(
            RawStoreTreePageView::parse(
                &tree_page(RawStoreTreeKind::Object, 0, &crossing_record),
                16 * 1024 * 1024,
            )
            .unwrap_err(),
            RawStoreFormatError::InvalidEntryValue
        );

        let segment_header_tree = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            RAW_STORE_ARENA_OFFSET + RAW_STORE_SEGMENT_BYTES,
            None,
            &entries,
        );
        assert_eq!(
            RawStoreTreePageView::parse(&segment_header_tree, 16 * 1024 * 1024).unwrap_err(),
            RawStoreFormatError::InvalidHeader
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn each_leaf_key_and_value_shape_is_closed() {
        let mut allocation = [0u8; 96];
        put_u64(&mut allocation, 40, 1);
        allocation[48] = 1;
        put_u32(&mut allocation, 60, 1);
        allocation[64..96].fill(0x31);
        RawStoreTreePageView::parse(
            &tree_page(RawStoreTreeKind::Allocation, 0, &allocation),
            16 * 1024 * 1024,
        )
        .unwrap();

        let mut reference = [0u8; 80];
        put_u64(&mut reference, 0, 7);
        reference[8..40].fill(0x11);
        reference[40..72].fill(0x21);
        put_u64(&mut reference, 72, 1);
        RawStoreTreePageView::parse(
            &tree_page(RawStoreTreeKind::Ref, 0, &reference),
            16 * 1024 * 1024,
        )
        .unwrap();

        let domain = RawStoreDomainId::new(7).unwrap();
        let mut claim = [0u8; 80];
        put_u64(&mut claim, 0, domain.claim_tree_domain_raw());
        claim[8..40].fill(0x31);
        claim[40..72].fill(0x31);
        put_u64(&mut claim, 72, 1);
        RawStoreTreePageView::parse(
            &tree_page(RawStoreTreeKind::Ref, 0, &claim),
            16 * 1024 * 1024,
        )
        .unwrap();
        put_u64(&mut claim, 72, 2);
        assert_eq!(
            RawStoreTreePageView::parse(
                &tree_page(RawStoreTreeKind::Ref, 0, &claim),
                16 * 1024 * 1024,
            )
            .unwrap_err(),
            RawStoreFormatError::InvalidEntryValue
        );
        put_u64(&mut claim, 72, 1);
        claim[40] ^= 1;
        assert_eq!(
            RawStoreTreePageView::parse(
                &tree_page(RawStoreTreeKind::Ref, 0, &claim),
                16 * 1024 * 1024,
            )
            .unwrap_err(),
            RawStoreFormatError::InvalidEntryValue
        );
        put_u64(&mut claim, 0, RAW_STORE_INTERNAL_CLAIM_DOMAIN_BIT);
        assert_eq!(
            RawStoreTreePageView::parse(
                &tree_page(RawStoreTreeKind::Ref, 0, &claim),
                16 * 1024 * 1024,
            )
            .unwrap_err(),
            RawStoreFormatError::InvalidEntryKey
        );

        let mut receipt = [0u8; 104];
        put_u64(&mut receipt, 0, 7);
        put_u64(&mut receipt, 8, 1);
        receipt[40..72].fill(0x41);
        put_u16(&mut receipt, 72, 1);
        put_u64(&mut receipt, 80, 2);
        put_u64(&mut receipt, 88, 1);
        put_u64(&mut receipt, 96, 2);
        RawStoreTreePageView::parse(
            &tree_page(RawStoreTreeKind::Receipt, 0, &receipt),
            16 * 1024 * 1024,
        )
        .unwrap();
        put_u64(&mut receipt, 8, 2);
        RawStoreTreePageView::parse(
            &tree_page(RawStoreTreeKind::Receipt, 0, &receipt),
            16 * 1024 * 1024,
        )
        .unwrap();
        put_u64(&mut receipt, 8, 3);
        assert_eq!(
            RawStoreTreePageView::parse(
                &tree_page(RawStoreTreeKind::Receipt, 0, &receipt),
                16 * 1024 * 1024,
            )
            .unwrap_err(),
            RawStoreFormatError::InvalidEntryValue
        );
        put_u64(&mut receipt, 8, 1);
        put_u16(
            &mut receipt,
            72,
            RawStoreTransactionOperation::ObjectRelease as u16,
        );
        put_u64(&mut receipt, 88, RAW_STORE_PAGE_BYTES as u64);
        RawStoreTreePageView::parse(
            &tree_page(RawStoreTreeKind::Receipt, 0, &receipt),
            16 * 1024 * 1024,
        )
        .unwrap();

        put_u32(&mut receipt, 76, 9);
        assert_eq!(
            RawStoreTreePageView::parse(
                &tree_page(RawStoreTreeKind::Receipt, 0, &receipt),
                16 * 1024 * 1024,
            )
            .unwrap_err(),
            RawStoreFormatError::InvalidEntryValue
        );
        put_u32(&mut receipt, 76, 4);
        assert_eq!(
            RawStoreTreePageView::parse(
                &tree_page(RawStoreTreeKind::Receipt, 0, &receipt),
                16 * 1024 * 1024,
            )
            .unwrap_err(),
            RawStoreFormatError::InvalidEntryValue
        );
        put_u64(&mut receipt, 80, 0);
        put_u64(&mut receipt, 88, 0);
        RawStoreTreePageView::parse(
            &tree_page(RawStoreTreeKind::Receipt, 0, &receipt),
            16 * 1024 * 1024,
        )
        .unwrap();

        put_u16(
            &mut receipt,
            72,
            RawStoreTransactionOperation::ObjectPut as u16,
        );
        assert_eq!(
            RawStoreTreePageView::parse(
                &tree_page(RawStoreTreeKind::Receipt, 0, &receipt),
                16 * 1024 * 1024,
            )
            .unwrap_err(),
            RawStoreFormatError::InvalidEntryValue
        );

        put_u16(&mut receipt, 72, RawStoreTransactionOperation::Open as u16);
        assert_eq!(
            RawStoreTreePageView::parse(
                &tree_page(RawStoreTreeKind::Receipt, 0, &receipt),
                16 * 1024 * 1024
            )
            .unwrap_err(),
            RawStoreFormatError::InvalidEntryValue
        );
        put_u16(
            &mut receipt,
            72,
            RawStoreTransactionOperation::ObjectPut as u16,
        );
        receipt[16] = 1;
        assert_eq!(
            RawStoreTreePageView::parse(
                &tree_page(RawStoreTreeKind::Receipt, 0, &receipt),
                16 * 1024 * 1024
            )
            .unwrap_err(),
            RawStoreFormatError::InvalidEntryKey
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn internal_page_accepts_only_bounded_nonself_children() {
        let mut entry = [0u8; 80];
        entry[8..40].fill(0x11);
        put_u64(&mut entry, 40, RAW_STORE_ARENA_OFFSET + 0x2000);
        entry[48..80].fill(0x51);
        let page = tree_page(RawStoreTreeKind::Object, 1, &entry);
        RawStoreTreePageView::parse(&page, 16 * 1024 * 1024).unwrap();

        put_u64(&mut entry, 40, RAW_STORE_ARENA_OFFSET + 0x1000);
        let self_child = tree_page(RawStoreTreeKind::Object, 1, &entry);
        assert_eq!(
            RawStoreTreePageView::parse(&self_child, 16 * 1024 * 1024).unwrap_err(),
            RawStoreFormatError::InvalidEntryValue
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn transaction_page_binds_selected_anchor_without_a_digest_cycle() {
        let (base, proposed, transaction, write_set) = committed_transaction_fixture();
        let selection = select_newest_anchor(&base, &proposed, geometry()).unwrap();
        let bound =
            bind_selected_raw_store_transaction(selection, &proposed, &transaction).unwrap();
        let view = bound.transaction();
        assert_eq!(bound.anchor().anchor_generation, 3);
        assert_eq!(view.operation(), RawStoreTransactionOperation::ObjectPut);
        assert_eq!(view.proposed_anchor_index(), 1);
        assert_eq!(view.base_anchor_generation(), 2);
        assert_eq!(view.proposed_anchor_generation(), 3);
        assert_eq!(view.store_domain_id(), 9);
        assert_eq!(view.operation_id(), 3);
        assert_eq!(view.write_set_page_count(), 2);

        let mut verifier = RawStoreWriteSetVerifier::new(view);
        verifier.observe(write_set[0].0, write_set[0].1).unwrap();
        assert_eq!(
            verifier.finish(),
            Err(RawStoreFormatError::IncompleteWriteSet)
        );
        assert_eq!(
            verifier.observe(write_set[0].0, write_set[0].1),
            Err(RawStoreFormatError::WriteSetOutOfOrder)
        );
        verifier.observe(write_set[1].0, write_set[1].1).unwrap();
        assert_eq!(verifier.finish().unwrap(), write_set_digest(&write_set));

        let mut placeholder = RawStoreAnchor::parse(&proposed, geometry()).unwrap();
        let final_intent = raw_store_proposed_anchor_intent_digest(1, &proposed).unwrap();
        placeholder.last_transaction_digest = [0xa5; 32];
        let placeholder_page = placeholder.encode().unwrap();
        assert_eq!(
            raw_store_proposed_anchor_intent_digest(1, &placeholder_page).unwrap(),
            final_intent
        );
        assert_ne!(
            raw_store_proposed_anchor_intent_digest(0, &proposed).unwrap(),
            final_intent
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn transaction_rejects_transition_reserved_and_anchor_drift() {
        let (base, proposed, canonical, _) = committed_transaction_fixture();

        let mut bad_transition = canonical;
        bad_transition[22] = RawStoreSessionState::Closed.flags() as u8;
        let digest = raw_store_page_digest(RawStorePageKind::Transaction, &bad_transition).unwrap();
        bad_transition[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
        assert_eq!(
            RawStoreTransactionPageView::parse(&bad_transition, 16 * 1024 * 1024).unwrap_err(),
            RawStoreFormatError::InvalidSession
        );

        let mut hidden = canonical;
        hidden[1000] = 1;
        assert_eq!(
            RawStoreTransactionPageView::parse(&hidden, 16 * 1024 * 1024).unwrap_err(),
            RawStoreFormatError::NonZeroReserved
        );

        let mut future_operation = canonical;
        put_u64(&mut future_operation, 192, 4);
        let digest =
            raw_store_page_digest(RawStorePageKind::Transaction, &future_operation).unwrap();
        future_operation[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
        assert_eq!(
            RawStoreTransactionPageView::parse(&future_operation, 16 * 1024 * 1024).unwrap_err(),
            RawStoreFormatError::InvalidTransaction
        );

        let mut drifted_intent = canonical;
        drifted_intent[592] ^= 1;
        let digest = raw_store_page_digest(RawStorePageKind::Transaction, &drifted_intent).unwrap();
        drifted_intent[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
        let selection = select_newest_anchor(&base, &proposed, geometry()).unwrap();
        assert_eq!(
            bind_selected_raw_store_transaction(selection, &proposed, &drifted_intent).unwrap_err(),
            RawStoreFormatError::InvalidAnchorBinding
        );

        let view = RawStoreTransactionPageView::parse(&canonical, 16 * 1024 * 1024).unwrap();
        let mut verifier = RawStoreWriteSetVerifier::new(view);
        assert_eq!(
            verifier.observe(view.self_offset(), [0x31; 32]),
            Err(RawStoreFormatError::InvalidWriteSet)
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn every_transaction_operation_has_one_exact_session_transition() {
        let write_set = [(RAW_STORE_ARENA_OFFSET + 20 * 4096, [0xb1; 32])];
        let transaction_offset = RAW_STORE_ARENA_OFFSET + 19 * 4096;
        let verify = |base: RawStoreAnchor,
                      mut proposed: RawStoreAnchor,
                      operation: RawStoreTransactionOperation,
                      domain: u64| {
            proposed.anchor_generation = base.anchor_generation + 1;
            proposed.last_transaction_offset = transaction_offset;
            proposed.last_transaction_digest = [0xa5; 32];
            proposed.allocation_cursor = RAW_STORE_ARENA_OFFSET + 21 * 4096;
            let page = transaction_page(0, base, 1, proposed, operation, domain, &write_set);
            assert_eq!(
                RawStoreTransactionPageView::parse(&page, proposed.committed_capacity_bytes)
                    .unwrap()
                    .operation(),
                operation
            );
        };

        let closed = formatter_anchor();
        verify(
            closed,
            RawStoreAnchor {
                session_state: RawStoreSessionState::Open,
                session_sequence: 1,
                ..closed
            },
            RawStoreTransactionOperation::Open,
            0,
        );

        let open = committed_anchor(2);
        verify(
            open,
            RawStoreAnchor {
                session_state: RawStoreSessionState::RecoveredOpen,
                session_sequence: 2,
                unclean_recovery_count: 1,
                ..open
            },
            RawStoreTransactionOperation::RecoverOpen,
            0,
        );
        verify(
            open,
            RawStoreAnchor {
                session_state: RawStoreSessionState::Closed,
                clean_session_sequence: open.session_sequence,
                ..open
            },
            RawStoreTransactionOperation::Close,
            0,
        );
        verify(
            open,
            RawStoreAnchor {
                committed_capacity_bytes: 32 * 1024 * 1024,
                ..open
            },
            RawStoreTransactionOperation::Grow,
            0,
        );
        verify(open, open, RawStoreTransactionOperation::ObjectPut, 9);
        verify(
            open,
            open,
            RawStoreTransactionOperation::RefCompareExchange,
            9,
        );
        verify(open, open, RawStoreTransactionOperation::ObjectRelease, 9);
        verify(open, open, RawStoreTransactionOperation::CleanSegment, 0);
        verify(open, open, RawStoreTransactionOperation::ReclaimSegment, 0);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn segment_header_binds_store_index_offset_and_generation_lineage() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let page = segment_header_page([0x51; 32], 2, 3, 2, 7);
        let header = RawStoreSegmentHeaderView::parse(&page, CAPACITY).unwrap();
        assert_eq!(header.store_id(), [0x51; 32]);
        assert_eq!(header.segment_index(), 2);
        assert_eq!(
            header.self_offset(),
            RAW_STORE_ARENA_OFFSET + 2 * RAW_STORE_SEGMENT_BYTES
        );
        assert_eq!(header.segment_generation(), 3);
        assert_eq!(header.previous_segment_generation(), 2);
        assert_eq!(header.activated_anchor_generation(), 7);

        let formatter = segment_header_page([0x51; 32], 0, 1, 0, 1);
        RawStoreSegmentHeaderView::parse(&formatter, CAPACITY).unwrap();

        let wrong_predecessor = segment_header_page([0x51; 32], 2, 3, 1, 7);
        assert_eq!(
            RawStoreSegmentHeaderView::parse(&wrong_predecessor, CAPACITY).unwrap_err(),
            RawStoreFormatError::InvalidSegmentHeader
        );

        let out_of_range = segment_header_page([0x51; 32], 15, 1, 0, 7);
        assert_eq!(
            RawStoreSegmentHeaderView::parse(&out_of_range, CAPACITY).unwrap_err(),
            RawStoreFormatError::InvalidSegmentHeader
        );

        let mut hidden_tail = page;
        hidden_tail[100] = 1;
        assert_eq!(
            RawStoreSegmentHeaderView::parse(&hidden_tail, CAPACITY).unwrap_err(),
            RawStoreFormatError::NonZeroReserved
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn allocation_leaf_distinguishes_live_from_physically_charged_pages() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let mut active = [0u8; 96];
        put_u64(&mut active, 40, 3);
        active[48] = 2;
        put_u32(&mut active, 56, 2);
        put_u32(&mut active, 60, 4);
        active[64..96].fill(0x31);
        RawStoreTreePageView::parse(
            &tree_page(RawStoreTreeKind::Allocation, 0, &active),
            CAPACITY,
        )
        .unwrap();

        put_u32(&mut active, 60, 2);
        assert_eq!(
            RawStoreTreePageView::parse(
                &tree_page(RawStoreTreeKind::Allocation, 0, &active),
                CAPACITY,
            )
            .unwrap_err(),
            RawStoreFormatError::InvalidEntryValue
        );

        active[48] = 1;
        put_u32(&mut active, 56, 0);
        put_u32(&mut active, 60, 2);
        assert_eq!(
            RawStoreTreePageView::parse(
                &tree_page(RawStoreTreeKind::Allocation, 0, &active),
                CAPACITY,
            )
            .unwrap_err(),
            RawStoreFormatError::InvalidEntryValue
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn allocation_closure_joins_every_index_header_and_anchor_charge() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        const SEGMENTS: usize = 15;
        let mut headers = [[0u8; RAW_STORE_PAGE_BYTES]; SEGMENTS];
        let mut entries = [0u8; SEGMENTS * 96];
        for index in 0..SEGMENTS {
            headers[index] = segment_header_page([0x51; 32], index as u64, 1, 0, 1);
            let digest = read_array(&headers[index], RAW_STORE_PAGE_DIGEST_OFFSET);
            let (state, live, charged) = if index == 0 {
                (RawStoreSegmentState::Active, 1, 2)
            } else {
                (RawStoreSegmentState::Free, 0, 1)
            };
            entries[index * 96..(index + 1) * 96].copy_from_slice(&allocation_entry(
                index as u64,
                1,
                state,
                live,
                charged,
                digest,
            ));
        }
        let root_offset = RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64;
        let root_page = tree_page_at(RawStoreTreeKind::Allocation, 0, root_offset, None, &entries);
        let root_digest = read_array(&root_page, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut anchor = formatter_anchor();
        anchor.allocation_root_offset = root_offset;
        anchor.allocation_root_digest = root_digest;
        anchor.charged_bytes = (SEGMENTS as u64 + 1) * RAW_STORE_PAGE_BYTES as u64;
        let anchor_page = anchor.encode().unwrap();
        let selection =
            select_newest_anchor(&anchor_page, &[0; RAW_STORE_PAGE_BYTES], geometry()).unwrap();

        let mut tree = Box::new(RawStoreTreeClosureVerifier::new());
        tree.begin(
            RawStoreTreeKind::Allocation,
            root_offset,
            root_digest,
            CAPACITY,
        )
        .unwrap();
        let walked = tree.consume(&root_page).unwrap();
        let tree_closure = tree.finish().unwrap();

        let mut scratch = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mut allocation =
            RawStoreAllocationClosureVerifier::new(selection, &mut scratch).unwrap();
        allocation.observe_tree_page(walked).unwrap();
        let first_request = allocation.next_header_request().unwrap();
        assert_eq!(first_request.offset(), RAW_STORE_ARENA_OFFSET);
        assert_eq!(
            allocation.consume_header(&headers[1]),
            Err(RawStoreFormatError::AllocationHeaderMismatch)
        );
        assert_eq!(allocation.next_header_request().unwrap(), first_request);
        for header in &headers {
            allocation.consume_header(header).unwrap();
        }
        assert_eq!(allocation.next_header_request(), None);
        let (closure, physical) = allocation.finish(tree_closure).unwrap();
        assert_eq!(closure.segment_count(), SEGMENTS as u64);
        assert_eq!(closure.live_pages(), 1);
        assert_eq!(closure.charged_pages(), SEGMENTS as u64 + 1);
        assert_eq!(closure.charged_bytes(), anchor.charged_bytes);
        assert_eq!(closure.allocation_root().digest(), root_digest);
        let admitted = physical.finish_formatter().unwrap();
        let physical = admitted.physical_closure();
        assert_eq!(physical.store_id(), anchor.store_id);
        assert_eq!(physical.anchor_generation(), 1);
        assert_eq!(physical.transaction_offset(), 0);
        assert_eq!(physical.transaction_digest(), [0; 32]);
        assert_eq!(physical.write_set_page_count(), 0);
        assert_eq!(physical.write_set_digest(), [0; 32]);
        assert_eq!(physical.segment_count(), SEGMENTS as u64);
        assert_eq!(physical.live_pages(), 1);
        assert_eq!(physical.charged_pages(), SEGMENTS as u64 + 1);
        let relations = admitted.ref_relation_closure();
        assert_eq!(relations.store_id(), anchor.store_id);
        assert_eq!(relations.anchor_generation(), 1);
        assert_eq!(relations.committed_capacity_bytes(), CAPACITY);
        assert!(relations.object_root().is_empty());
        assert!(relations.ref_root().is_empty());
        assert_eq!(relations.business_ref_count(), 0);
        assert_eq!(relations.object_claim_count(), 0);
        assert_eq!(relations.logical_charged_bytes(), 0);

        let mut authoring_pages = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        let plan = admitted.plan_boot_session(&mut authoring_pages).unwrap();
        assert_eq!(plan.operation(), RawStoreTransactionOperation::Open);
        assert_eq!(plan.proposed_anchor().anchor_generation, 2);
        assert_eq!(
            plan.proposed_anchor().session_state,
            RawStoreSessionState::Open
        );
        assert_eq!(plan.proposed_anchor().session_sequence, 1);
        assert_eq!(plan.proposed_anchor().clean_session_sequence, 0);
        assert_eq!(plan.proposed_anchor().unclean_recovery_count, 0);
        assert_eq!(plan.inactive_anchor_offset(), RAW_STORE_ANCHOR_B_OFFSET);
        assert_eq!(plan.write_set_page_count(), 1);

        let mut authored_allocation_page = [0u8; RAW_STORE_PAGE_BYTES];
        let allocation_fact = plan
            .render_write_set_page(0, &mut authored_allocation_page)
            .unwrap();
        assert_eq!(allocation_fact.kind(), RawStorePageKind::AllocationTree);
        assert_eq!(allocation_fact.offset(), anchor.allocation_cursor);
        let authored_allocation =
            RawStoreTreePageView::parse(&authored_allocation_page, CAPACITY).unwrap();
        assert_eq!(authored_allocation.kind(), RawStoreTreeKind::Allocation);
        assert_eq!(authored_allocation.self_offset(), allocation_fact.offset());
        assert_eq!(authored_allocation.page_digest(), allocation_fact.digest());

        let mut authored_transaction_page = [0u8; RAW_STORE_PAGE_BYTES];
        plan.render_transaction_page(&mut authored_transaction_page)
            .unwrap();
        assert!(plan.transaction_offset() > allocation_fact.offset());
        let transaction =
            RawStoreTransactionPageView::parse(&authored_transaction_page, CAPACITY).unwrap();
        assert_eq!(transaction.operation(), RawStoreTransactionOperation::Open);
        assert_eq!(transaction.operation_id(), 2);
        assert_eq!(transaction.base_anchor_generation(), 1);
        assert_eq!(transaction.proposed_anchor_generation(), 2);
        assert_eq!(transaction.write_set_page_count(), 1);
        assert_eq!(
            transaction
                .proposed_root(RawStoreTreeKind::Allocation)
                .offset(),
            allocation_fact.offset()
        );
        assert_eq!(
            transaction
                .proposed_root(RawStoreTreeKind::Allocation)
                .digest(),
            allocation_fact.digest()
        );

        let mut write_set = RawStoreWriteSetVerifier::new(transaction);
        write_set
            .observe(allocation_fact.offset(), allocation_fact.digest())
            .unwrap();
        assert_eq!(write_set.finish().unwrap(), transaction.write_set_digest());
        let mut out_of_range_page = [0u8; RAW_STORE_PAGE_BYTES];
        assert_eq!(
            plan.render_write_set_page(1, &mut out_of_range_page),
            Err(RawStoreFormatError::InvalidWriteSet)
        );

        let mut proposed_anchor_page = [0u8; RAW_STORE_PAGE_BYTES];
        plan.render_inactive_anchor_page(&mut proposed_anchor_page)
            .unwrap();
        let proposed_selection =
            select_newest_anchor(&anchor_page, &proposed_anchor_page, geometry()).unwrap();
        assert_eq!(proposed_selection.active_index(), 1);
        let selected = bind_selected_raw_store_transaction(
            proposed_selection,
            &proposed_anchor_page,
            &authored_transaction_page,
        )
        .unwrap();
        assert_eq!(selected.anchor(), plan.proposed_anchor());
        assert_eq!(
            selected.transaction().page_digest(),
            transaction.page_digest()
        );
        let promoted = plan
            .promote_after_durable(&mut [0xa5; RAW_STORE_PAGE_BYTES])
            .unwrap();
        let promoted_closure = promoted.physical_closure();
        assert_eq!(promoted.anchor(), selected.anchor());
        assert_eq!(promoted_closure.anchor_generation(), 2);
        assert_eq!(
            promoted_closure.transaction_offset(),
            transaction.self_offset()
        );
        assert_eq!(
            promoted_closure.transaction_digest(),
            transaction.page_digest()
        );
        assert_eq!(promoted_closure.write_set_page_count(), 1);
        assert_eq!(
            promoted_closure.write_set_digest(),
            transaction.write_set_digest()
        );
        assert_eq!(promoted_closure.live_pages(), 3);
        assert_eq!(promoted_closure.charged_pages(), SEGMENTS as u64 + 3);
        let promoted_relations = promoted.ref_relation_closure();
        assert_eq!(promoted_relations.store_id(), anchor.store_id);
        assert_eq!(promoted_relations.anchor_generation(), 2);
        assert_eq!(promoted_relations.committed_capacity_bytes(), CAPACITY);
        assert!(promoted_relations.object_root().is_empty());
        assert!(promoted_relations.ref_root().is_empty());
        assert_eq!(promoted_relations.business_ref_count(), 0);
        assert_eq!(promoted_relations.object_claim_count(), 0);
        assert_eq!(promoted_relations.logical_charged_bytes(), 0);
        assert_eq!(promoted.physical.active_anchor_index, 1);
        assert_eq!(
            promoted.physical.base_trees[raw_store_tree_index(RawStoreTreeKind::Allocation)].root,
            RawStoreRootPair {
                offset: root_offset,
                digest: root_digest,
            }
        );

        // A durable business failure still advances Receipt high-water through the complete
        // Receipt -> Allocation -> transaction -> inactive-anchor generation protocol.
        let domain = RawStoreDomainId::new(7).unwrap();
        let intent = RawStoreMutationIntent::object_release(
            promoted.anchor().store_id,
            domain,
            1,
            [0x91; 32],
        )
        .unwrap();
        let mut path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let admission = promoted
            .begin_mutation_admission(intent, &mut path_scratch)
            .unwrap();
        assert_eq!(admission.next_request().unwrap(), None);
        let path = match admission.finish().unwrap() {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected Fresh, got {other:?}"),
        };
        let shape = path
            .plan_terminal(RawStoreMutationTerminal::NotFound)
            .unwrap();
        let mut receipt_pages =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let receipt_layout = promoted
            .layout_receipt_cow(shape, &mut receipt_pages)
            .unwrap();
        let mut short_allocation = [];
        let failure = match promoted.plan_terminal_failure(receipt_layout, &mut short_allocation) {
            Ok(_) => panic!("short Allocation scratch unexpectedly planned a generation"),
            Err(failure) => failure,
        };
        assert_eq!(
            failure.error(),
            RawStoreFormatError::AllocationScratchMismatch
        );
        let promoted = failure.recover_before_device_effect();

        let mut second_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let admission = promoted
            .begin_mutation_admission(intent, &mut second_path_scratch)
            .unwrap();
        let path = match admission.finish().unwrap() {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected Fresh retry, got {other:?}"),
        };
        let shape = path
            .plan_terminal(RawStoreMutationTerminal::NotFound)
            .unwrap();
        let receipt_layout = promoted
            .layout_receipt_cow(shape, &mut receipt_pages)
            .unwrap();
        let mut business_allocation = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        let plan = promoted
            .plan_terminal_failure(receipt_layout, &mut business_allocation)
            .unwrap_or_else(|_| panic!("valid Receipt-only failure plan was rejected"));
        assert_eq!(plan.terminal(), RawStoreMutationTerminal::NotFound);
        assert_eq!(plan.proposed_anchor().anchor_generation, 3);
        assert_eq!(
            plan.proposed_anchor().session_state,
            RawStoreSessionState::Open
        );
        assert_eq!(plan.write_set_page_count(), 2);
        assert_eq!(plan.inactive_anchor_offset(), RAW_STORE_ANCHOR_A_OFFSET);

        let mut receipt_page = [0u8; RAW_STORE_PAGE_BYTES];
        let receipt_fact = plan.render_write_set_page(0, &mut receipt_page).unwrap();
        assert_eq!(receipt_fact.kind(), RawStorePageKind::ReceiptTree);
        let receipt_view = RawStoreTreePageView::parse(&receipt_page, CAPACITY).unwrap();
        assert_eq!(receipt_view.kind(), RawStoreTreeKind::Receipt);
        let terminal = receipt_view.entry(0);
        assert_eq!(read_u64(terminal, 0), domain.raw());
        assert_eq!(read_u64(terminal, 8), intent.operation_id());
        assert_eq!(read_u32(terminal, 76), 3);
        assert_eq!(read_u64(terminal, 80), 0);
        assert_eq!(read_u64(terminal, 88), 0);

        let mut business_allocation_page = [0u8; RAW_STORE_PAGE_BYTES];
        let allocation_fact = plan
            .render_write_set_page(1, &mut business_allocation_page)
            .unwrap();
        assert_eq!(allocation_fact.kind(), RawStorePageKind::AllocationTree);
        assert!(receipt_fact.offset() < allocation_fact.offset());
        let mut rendered_transaction = [0u8; RAW_STORE_PAGE_BYTES];
        plan.render_transaction_page(&mut rendered_transaction)
            .unwrap();
        let business_transaction = RawStoreTransactionPageView::parse(
            &rendered_transaction,
            plan.proposed_anchor().committed_capacity_bytes,
        )
        .unwrap();
        assert_eq!(
            business_transaction.operation(),
            RawStoreTransactionOperation::ObjectRelease
        );
        assert_eq!(business_transaction.store_domain_id(), domain.raw());
        assert_eq!(business_transaction.operation_id(), intent.operation_id());
        assert_eq!(
            business_transaction.request_digest(),
            intent.request_digest()
        );
        assert_eq!(business_transaction.write_set_page_count(), 2);
        assert_eq!(
            business_transaction.proposed_root(RawStoreTreeKind::Receipt),
            RawStoreRootPair {
                offset: receipt_fact.offset(),
                digest: receipt_fact.digest(),
            }
        );
        assert_eq!(
            business_transaction.base_root(RawStoreTreeKind::Object),
            business_transaction.proposed_root(RawStoreTreeKind::Object)
        );
        assert_eq!(
            business_transaction.base_root(RawStoreTreeKind::Ref),
            business_transaction.proposed_root(RawStoreTreeKind::Ref)
        );
        let mut business_write_set = RawStoreWriteSetVerifier::new(business_transaction);
        business_write_set
            .observe(receipt_fact.offset(), receipt_fact.digest())
            .unwrap();
        business_write_set
            .observe(allocation_fact.offset(), allocation_fact.digest())
            .unwrap();
        business_write_set.finish().unwrap();
        let mut business_anchor_page = [0u8; RAW_STORE_PAGE_BYTES];
        plan.render_inactive_anchor_page(&mut business_anchor_page)
            .unwrap();
        let mut rendered_transaction = [0u8; RAW_STORE_PAGE_BYTES];
        plan.render_transaction_page(&mut rendered_transaction)
            .unwrap();
        let business_selection =
            select_newest_anchor(&business_anchor_page, &proposed_anchor_page, geometry()).unwrap();
        bind_selected_raw_store_transaction(
            business_selection,
            &business_anchor_page,
            &rendered_transaction,
        )
        .unwrap();
        let promoted = plan
            .promote_after_durable(&mut [0xa5; RAW_STORE_PAGE_BYTES])
            .unwrap();
        assert_eq!(promoted.anchor(), business_selection.anchor());
        assert_eq!(promoted.physical_closure().live_pages(), 4);
        assert_eq!(
            promoted.physical_closure().charged_pages(),
            SEGMENTS as u64 + 6
        );
        let receipt_closure = promoted.current_receipt_tree_closure().unwrap();
        assert_eq!(receipt_closure.root_offset(), receipt_fact.offset());
        assert_eq!(receipt_closure.root_digest(), receipt_fact.digest());
        assert_eq!(receipt_closure.page_count(), 1);
        assert_eq!(receipt_closure.leaf_count(), 1);

        // Replacing the same domain's high-water keeps the previous Receipt and Allocation roots
        // alive only as the exact base generation while dropping older base-only pages.
        let next_intent = RawStoreMutationIntent::object_release(
            promoted.anchor().store_id,
            domain,
            2,
            [0x91; 32],
        )
        .unwrap();
        let mut replacement_path_scratch =
            [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut admission = promoted
            .begin_mutation_admission(next_intent, &mut replacement_path_scratch)
            .unwrap();
        assert_eq!(
            admission.next_request().unwrap().unwrap().offset(),
            receipt_fact.offset()
        );
        admission.consume(&receipt_page).unwrap();
        let path = match admission.finish().unwrap() {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected replacement Fresh, got {other:?}"),
        };
        assert!(path.replaces_existing());
        let shape = path
            .plan_terminal(RawStoreMutationTerminal::Conflict)
            .unwrap();
        let receipt_layout = promoted
            .layout_receipt_cow(shape, &mut receipt_pages)
            .unwrap();
        let mut replacement_allocation = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        let replacement = promoted
            .plan_terminal_failure(receipt_layout, &mut replacement_allocation)
            .unwrap_or_else(|_| panic!("valid replacement plan was rejected"));
        let mut replacement_receipt_page = [0u8; RAW_STORE_PAGE_BYTES];
        let replacement_receipt = replacement
            .render_write_set_page(0, &mut replacement_receipt_page)
            .unwrap();
        let replacement_entry = RawStoreTreePageView::parse(&replacement_receipt_page, CAPACITY)
            .unwrap()
            .entry(0);
        assert_eq!(read_u64(replacement_entry, 8), next_intent.operation_id());
        assert_eq!(read_u32(replacement_entry, 76), 4);
        let old_receipt_offset = receipt_fact.offset();
        let old_allocation_offset = allocation_fact.offset();
        let promoted = replacement
            .promote_after_durable(&mut [0xa5; RAW_STORE_PAGE_BYTES])
            .unwrap();
        assert_eq!(promoted.anchor().anchor_generation, 4);
        assert_eq!(promoted.physical_closure().live_pages(), 5);
        assert_eq!(
            promoted.physical_closure().charged_pages(),
            SEGMENTS as u64 + 9
        );
        let old_receipt_segment = raw_store_segment_index(old_receipt_offset).unwrap();
        let old_receipt_page = raw_store_segment_data_page_index(old_receipt_offset).unwrap() - 1;
        assert_eq!(
            promoted.physical.segments[old_receipt_segment].claims[old_receipt_page],
            RAW_STORE_PAGE_ROLE_RECEIPT_TREE | RAW_STORE_PAGE_CLAIM_BASE
        );
        let old_allocation_segment = raw_store_segment_index(old_allocation_offset).unwrap();
        let old_allocation_page =
            raw_store_segment_data_page_index(old_allocation_offset).unwrap() - 1;
        assert_eq!(
            promoted.physical.segments[old_allocation_segment].claims[old_allocation_page],
            RAW_STORE_PAGE_ROLE_ALLOCATION_TREE | RAW_STORE_PAGE_CLAIM_BASE
        );
        assert_eq!(
            promoted
                .current_receipt_tree_closure()
                .unwrap()
                .root_offset(),
            replacement_receipt.offset()
        );

        // A failed follow-on promotion consumes the only owner and scrubs the physical ledger;
        // no base or half-promoted owner can escape for retry.
        let mut invalid_plan = promoted.plan_boot_session(&mut authoring_pages).unwrap();
        invalid_plan.transaction_header[0] ^= 1;
        assert!(matches!(
            invalid_plan.promote_after_durable(&mut [0xa5; RAW_STORE_PAGE_BYTES]),
            Err(RawStoreFormatError::InvalidMagic)
        ));
        assert!(scratch
            .iter()
            .all(|segment| *segment == RawStoreSegmentPageLedger::EMPTY));
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn physical_page_ledger_requires_exact_bounded_scratch_and_rejects_duplicate_claims() {
        assert!(core::mem::size_of::<RawStoreSegmentPageLedger>() <= 512);

        let anchor_page = formatter_anchor().encode().unwrap();
        let selection =
            select_newest_anchor(&anchor_page, &[0; RAW_STORE_PAGE_BYTES], geometry()).unwrap();
        let mut short = [RawStoreSegmentPageLedger::EMPTY; 14];
        assert!(matches!(
            RawStoreAllocationClosureVerifier::new(selection, &mut short),
            Err(RawStoreFormatError::AllocationScratchMismatch)
        ));

        let page = tree_page(
            RawStoreTreeKind::Allocation,
            0,
            &allocation_entry(0, 1, RawStoreSegmentState::Active, 1, 2, [0x41; 32]),
        );
        let view = RawStoreTreePageView::parse(&page, 16 * 1024 * 1024).unwrap();
        let mut scratch = [RawStoreSegmentPageLedger::EMPTY; 15];
        let mut ledger =
            RawStorePhysicalPageLedger::new(0, formatter_anchor(), &mut scratch).unwrap();
        ledger.claim_current_allocation_tree(view).unwrap();
        assert_eq!(
            ledger.claim_current_allocation_tree(view),
            Err(RawStoreFormatError::PhysicalPageClaimDuplicate)
        );
        assert_eq!(ledger.segments[0].observed_live_pages(), 1);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn physical_page_ledger_rejects_tree_and_inventory_generation_drift() {
        let header = segment_header_page([0x51; 32], 0, 1, 0, 1);
        let entry = allocation_entry(
            0,
            1,
            RawStoreSegmentState::Active,
            1,
            2,
            read_array(&header, RAW_STORE_PAGE_DIGEST_OFFSET),
        );
        let mut page = tree_page(RawStoreTreeKind::Allocation, 0, &entry);
        put_u64(&mut page, 24, 2);
        let digest = raw_store_tree_page_digest(RawStoreTreeKind::Allocation, &page).unwrap();
        page[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
        let view = RawStoreTreePageView::parse(&page, 16 * 1024 * 1024).unwrap();

        let mut scratch = [RawStoreSegmentPageLedger::EMPTY; 15];
        let mut ledger =
            RawStorePhysicalPageLedger::new(0, formatter_anchor(), &mut scratch).unwrap();
        ledger.claim_current_allocation_tree(view).unwrap();
        let expected = RawStoreAllocationLeafExpectation {
            segment_index: 0,
            segment_generation: 1,
            state: RawStoreSegmentState::Active,
            live_pages: 1,
            charged_pages: 2,
            header_digest: read_array(&header, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        assert_eq!(
            ledger.record_inventory(
                expected,
                RawStoreSegmentHeaderView::parse(&header, 16 * 1024 * 1024).unwrap(),
            ),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        assert_eq!(ledger.segments[0].segment_generation(), 2);
        assert_eq!(ledger.segments[0].expected_live_pages(), 0);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn physical_page_ledger_joins_selected_transaction_and_current_base_trees() {
        const SEGMENTS: usize = 15;
        let allocation_offset = RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64;
        let current_object_offset = allocation_offset + 2 * RAW_STORE_PAGE_BYTES as u64;
        let base_object_offset = current_object_offset + RAW_STORE_PAGE_BYTES as u64;
        let transaction_offset = base_object_offset + RAW_STORE_PAGE_BYTES as u64;

        let allocation_page = tree_page_at(
            RawStoreTreeKind::Allocation,
            0,
            allocation_offset,
            None,
            &allocation_entry(0, 1, RawStoreSegmentState::Active, 4, 8, [0x41; 32]),
        );
        let current_object_page = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            current_object_offset,
            None,
            &object_entry(
                1,
                RAW_STORE_ARENA_OFFSET + 10 * RAW_STORE_PAGE_BYTES as u64,
                1,
            ),
        );
        let base_object_page = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            base_object_offset,
            None,
            &object_entry(
                2,
                RAW_STORE_ARENA_OFFSET + 12 * RAW_STORE_PAGE_BYTES as u64,
                1,
            ),
        );
        let allocation_root = RawStoreRootPair {
            offset: allocation_offset,
            digest: read_array(&allocation_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let current_object_root = RawStoreRootPair {
            offset: current_object_offset,
            digest: read_array(&current_object_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let base_object_root = RawStoreRootPair {
            offset: base_object_offset,
            digest: read_array(&base_object_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let (base_anchor_page, proposed_anchor_page, transaction_page) =
            transaction_for_tree_claims(
                allocation_root,
                base_object_root,
                current_object_root,
                transaction_offset,
            );
        let selection =
            select_newest_anchor(&base_anchor_page, &proposed_anchor_page, geometry()).unwrap();
        let selected = bind_selected_raw_store_transaction(
            selection,
            &proposed_anchor_page,
            &transaction_page,
        )
        .unwrap();
        let (walked_allocation, allocation_closure) =
            walk_single_tree_page(RawStoreTreeKind::Allocation, &allocation_page);
        let mut scratch = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mut ledger = RawStorePhysicalPageLedger::new(
            selection.active_index(),
            selection.anchor(),
            &mut scratch,
        )
        .unwrap();
        ledger
            .claim_current_allocation_tree(walked_allocation.view())
            .unwrap();
        assert_eq!(
            ledger.observe_selected_transaction(selected),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        ledger
            .close_current_allocation_tree(allocation_closure)
            .unwrap();
        ledger.observe_selected_transaction(selected).unwrap();

        let (walked_current, current_closure) =
            walk_single_tree_page(RawStoreTreeKind::Object, &current_object_page);
        ledger.observe_tree_page(walked_current).unwrap();
        ledger.close_tree(current_closure).unwrap();
        let (walked_base, base_closure) =
            walk_single_tree_page(RawStoreTreeKind::Object, &base_object_page);
        ledger.observe_tree_page(walked_base).unwrap();
        ledger.close_tree(base_closure).unwrap();

        let segment = &ledger.segments[0];
        assert_eq!(segment.observed_live_pages(), 4);
        assert_eq!(
            segment.claims[0],
            RAW_STORE_PAGE_ROLE_ALLOCATION_TREE
                | RAW_STORE_PAGE_CLAIM_CURRENT
                | RAW_STORE_PAGE_CLAIM_BASE
        );
        assert_eq!(
            segment.claims[2],
            RAW_STORE_PAGE_ROLE_OBJECT_TREE | RAW_STORE_PAGE_CLAIM_CURRENT
        );
        assert_eq!(
            segment.claims[3],
            RAW_STORE_PAGE_ROLE_OBJECT_TREE | RAW_STORE_PAGE_CLAIM_BASE
        );
        assert_eq!(
            segment.claims[4],
            RAW_STORE_PAGE_ROLE_TRANSACTION | RAW_STORE_PAGE_CLAIM_CURRENT
        );
        assert!(ledger.current_trees.iter().all(|tree| tree.closed));
        assert!(ledger.base_trees.iter().all(|tree| tree.closed));
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn physical_page_ledger_rejects_future_non_target_receipt_in_current_root() {
        assert_receipt_generation_drift_rejected(ReceiptRootMembership::CurrentOnly);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn physical_page_ledger_rejects_receipt_newer_than_base_root() {
        assert_receipt_generation_drift_rejected(ReceiptRootMembership::BaseOnly);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn physical_page_ledger_applies_base_ceiling_to_shared_receipt_root() {
        assert_receipt_generation_drift_rejected(ReceiptRootMembership::Shared);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn physical_page_ledger_rejects_transaction_tree_role_alias() {
        const SEGMENTS: usize = 15;
        let allocation_offset = RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64;
        let transaction_offset = allocation_offset + 2 * RAW_STORE_PAGE_BYTES as u64;
        let allocation_page = tree_page_at(
            RawStoreTreeKind::Allocation,
            0,
            allocation_offset,
            None,
            &allocation_entry(0, 1, RawStoreSegmentState::Active, 2, 4, [0x41; 32]),
        );
        let object_page = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            transaction_offset,
            None,
            &object_entry(
                1,
                RAW_STORE_ARENA_OFFSET + 10 * RAW_STORE_PAGE_BYTES as u64,
                1,
            ),
        );
        let allocation_root = RawStoreRootPair {
            offset: allocation_offset,
            digest: read_array(&allocation_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let object_root = RawStoreRootPair {
            offset: transaction_offset,
            digest: read_array(&object_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let (base_anchor_page, proposed_anchor_page, transaction_page) =
            transaction_for_tree_claims(
                allocation_root,
                object_root,
                object_root,
                transaction_offset,
            );
        let selection =
            select_newest_anchor(&base_anchor_page, &proposed_anchor_page, geometry()).unwrap();
        let selected = bind_selected_raw_store_transaction(
            selection,
            &proposed_anchor_page,
            &transaction_page,
        )
        .unwrap();
        let (walked_allocation, allocation_closure) =
            walk_single_tree_page(RawStoreTreeKind::Allocation, &allocation_page);
        let mut scratch = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mut ledger = RawStorePhysicalPageLedger::new(
            selection.active_index(),
            selection.anchor(),
            &mut scratch,
        )
        .unwrap();
        ledger
            .claim_current_allocation_tree(walked_allocation.view())
            .unwrap();
        ledger
            .close_current_allocation_tree(allocation_closure)
            .unwrap();
        ledger.observe_selected_transaction(selected).unwrap();

        let (walked_object, _) = walk_single_tree_page(RawStoreTreeKind::Object, &object_page);
        assert_eq!(
            ledger.observe_tree_page(walked_object),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        assert_eq!(ledger.segments[0].observed_live_pages(), 2);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn physical_page_ledger_binds_current_object_entry_header_and_record_slots() {
        const SEGMENTS: usize = 15;
        let allocation_offset = RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64;
        let object_tree_offset = allocation_offset + 2 * RAW_STORE_PAGE_BYTES as u64;
        let transaction_offset = object_tree_offset + 2 * RAW_STORE_PAGE_BYTES as u64;
        let object_header_offset = RAW_STORE_ARENA_OFFSET + 10 * RAW_STORE_PAGE_BYTES as u64;

        let allocation_page = tree_page_at(
            RawStoreTreeKind::Allocation,
            0,
            allocation_offset,
            None,
            &allocation_entry(0, 1, RawStoreSegmentState::Active, 5, 8, [0x41; 32]),
        );
        let mut payload = [0u8; RAW_STORE_PAGE_BYTES];
        payload[..16].fill(0x31);
        let object_id = object_id_for_pages(16, &[payload]);
        let mut object_header_page =
            object_header_page(object_header_offset, 16, &[payload], object_id);
        put_u64(&mut object_header_page, 16, 1);
        put_u64(&mut object_header_page, 80, 2);
        let header_digest =
            raw_store_page_digest(RawStorePageKind::ObjectHeader, &object_header_page).unwrap();
        object_header_page[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&header_digest);
        let object_page = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            object_tree_offset,
            None,
            &exact_object_entry(object_id, object_header_offset, 16, header_digest),
        );
        let allocation_root = RawStoreRootPair {
            offset: allocation_offset,
            digest: read_array(&allocation_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let object_root = RawStoreRootPair {
            offset: object_tree_offset,
            digest: read_array(&object_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let (base_anchor_page, proposed_anchor_page, transaction_page) =
            transaction_for_tree_claims(
                allocation_root,
                object_root,
                object_root,
                transaction_offset,
            );
        let selection =
            select_newest_anchor(&base_anchor_page, &proposed_anchor_page, geometry()).unwrap();
        let selected = bind_selected_raw_store_transaction(
            selection,
            &proposed_anchor_page,
            &transaction_page,
        )
        .unwrap();

        let (walked_allocation, allocation_closure) =
            walk_single_tree_page(RawStoreTreeKind::Allocation, &allocation_page);
        let mut scratch = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mut ledger = RawStorePhysicalPageLedger::new(
            selection.active_index(),
            selection.anchor(),
            &mut scratch,
        )
        .unwrap();
        ledger
            .claim_current_allocation_tree(walked_allocation.view())
            .unwrap();
        ledger
            .close_current_allocation_tree(allocation_closure)
            .unwrap();
        ledger.observe_selected_transaction(selected).unwrap();

        let (walked_object, object_closure) =
            walk_single_tree_page(RawStoreTreeKind::Object, &object_page);
        let entry = walked_object.object_entry(0).unwrap();
        ledger.observe_tree_page(walked_object).unwrap();
        let header = RawStoreObjectHeaderView::parse(
            &object_header_page,
            selection.anchor().committed_capacity_bytes,
        )
        .unwrap();
        let mut wrong_header_page = object_header_page;
        put_u64(&mut wrong_header_page, 80, 3);
        let wrong_digest =
            raw_store_page_digest(RawStorePageKind::ObjectHeader, &wrong_header_page).unwrap();
        wrong_header_page[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&wrong_digest);
        let wrong_header = RawStoreObjectHeaderView::parse(
            &wrong_header_page,
            selection.anchor().committed_capacity_bytes,
        )
        .unwrap();
        assert_eq!(
            ledger.observe_current_object_record(entry, wrong_header),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        assert_eq!(ledger.observed_current_object_records, 0);

        ledger.observe_current_object_record(entry, header).unwrap();
        assert_eq!(
            ledger.observe_current_object_record(entry, header),
            Err(RawStoreFormatError::PhysicalPageClaimDuplicate)
        );
        assert_eq!(ledger.observed_current_object_records, 1);
        assert_eq!(
            ledger.close_current_object_records(),
            Err(RawStoreFormatError::IncompletePhysicalPageClaims)
        );
        ledger.close_tree(object_closure).unwrap();
        ledger.close_current_object_records().unwrap();
        let mut merge = RawStoreObjectMergeVerifier::new(selected);
        merge.observe_current_leaf(walked_object).unwrap();
        merge.close_current(object_closure).unwrap();
        let merged = merge.next_record().unwrap().unwrap();
        assert!(merged.existed_in_base());
        ledger.observe_object_merge_record(merged, header).unwrap();
        assert_eq!(merge.next_record().unwrap(), None);
        ledger.close_object_merge(merge.finish().unwrap()).unwrap();

        assert_eq!(
            ledger.segments[0].claims[9],
            RAW_STORE_PAGE_ROLE_OBJECT_RECORD
                | RAW_STORE_PAGE_CLAIM_CURRENT
                | RAW_STORE_PAGE_CLAIM_BASE
                | RAW_STORE_PAGE_CLAIM_MERGED
        );
        assert_eq!(
            ledger.segments[0].claims[10],
            RAW_STORE_PAGE_ROLE_OBJECT_RECORD
                | RAW_STORE_PAGE_CLAIM_CURRENT
                | RAW_STORE_PAGE_CLAIM_BASE
                | RAW_STORE_PAGE_CLAIM_MERGED
        );
        assert_eq!(ledger.segments[0].observed_live_pages(), 5);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn physical_ledger_reconstructs_the_exact_new_write_set_in_offset_order() {
        const SEGMENTS: usize = 15;
        let current_allocation_offset = RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64;
        let base_allocation_offset = current_allocation_offset + RAW_STORE_PAGE_BYTES as u64;
        let object_tree_offset = base_allocation_offset + RAW_STORE_PAGE_BYTES as u64;
        let ref_tree_offset = object_tree_offset + RAW_STORE_PAGE_BYTES as u64;
        let transaction_offset = RAW_STORE_ARENA_OFFSET + 5 * RAW_STORE_PAGE_BYTES as u64;
        let receipt_tree_offset = transaction_offset + RAW_STORE_PAGE_BYTES as u64;
        let object_header_offset = RAW_STORE_ARENA_OFFSET + 10 * RAW_STORE_PAGE_BYTES as u64;

        let mut current_headers = [[0u8; RAW_STORE_PAGE_BYTES]; SEGMENTS];
        let mut current_allocation_entries = [0u8; SEGMENTS * 96];
        let mut base_allocation_entries = [0u8; SEGMENTS * 96];
        for index in 0..SEGMENTS {
            current_headers[index] = segment_header_page(
                [0x51; 32],
                index as u64,
                1,
                0,
                if index == 0 { 3 } else { 1 },
            );
            let current_header_digest =
                read_array(&current_headers[index], RAW_STORE_PAGE_DIGEST_OFFSET);
            let base_header = segment_header_page(
                [0x51; 32],
                index as u64,
                1,
                0,
                if index == 0 { 2 } else { 1 },
            );
            let (state, live, charged) = if index == 0 {
                (RawStoreSegmentState::Active, 8, 9)
            } else {
                (RawStoreSegmentState::Free, 0, 1)
            };
            current_allocation_entries[index * 96..(index + 1) * 96].copy_from_slice(
                &allocation_entry(index as u64, 1, state, live, charged, current_header_digest),
            );
            base_allocation_entries[index * 96..(index + 1) * 96].copy_from_slice(
                &allocation_entry(
                    index as u64,
                    1,
                    state,
                    live,
                    charged,
                    read_array(&base_header, RAW_STORE_PAGE_DIGEST_OFFSET),
                ),
            );
        }
        let current_allocation_page = tree_page_at(
            RawStoreTreeKind::Allocation,
            0,
            current_allocation_offset,
            None,
            &current_allocation_entries,
        );
        let base_allocation_page = tree_page_at(
            RawStoreTreeKind::Allocation,
            0,
            base_allocation_offset,
            None,
            &base_allocation_entries,
        );

        let mut payload = [0u8; RAW_STORE_PAGE_BYTES];
        payload[..16].fill(0x31);
        let object_id = object_id_for_pages(16, &[payload]);
        let mut object_header_page =
            object_header_page(object_header_offset, 16, &[payload], object_id);
        put_u64(&mut object_header_page, 16, 1);
        put_u64(&mut object_header_page, 80, 3);
        let object_header_digest =
            raw_store_page_digest(RawStorePageKind::ObjectHeader, &object_header_page).unwrap();
        object_header_page[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&object_header_digest);
        let object_tree_page = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            object_tree_offset,
            None,
            &exact_object_entry(object_id, object_header_offset, 16, object_header_digest),
        );
        let domain = RawStoreDomainId::new(7).unwrap();
        let mut ref_entries = [0u8; 160];
        ref_entries[..80].copy_from_slice(&ref_entry(domain.raw(), [0x41; 32], object_id, 1));
        ref_entries[80..].copy_from_slice(&ref_entry(
            domain.claim_tree_domain_raw(),
            object_id,
            object_id,
            1,
        ));
        let ref_tree_page = tree_page_at(
            RawStoreTreeKind::Ref,
            0,
            ref_tree_offset,
            None,
            &ref_entries,
        );
        let receipt_tree_page = tree_page_at(
            RawStoreTreeKind::Receipt,
            0,
            receipt_tree_offset,
            None,
            &receipt_entry(
                9,
                3,
                [0x52; 32],
                RawStoreTransactionOperation::ObjectPut,
                0,
                3,
                1,
                3,
            ),
        );

        let current_allocation_root = RawStoreRootPair {
            offset: current_allocation_offset,
            digest: read_array(&current_allocation_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let base_allocation_root = RawStoreRootPair {
            offset: base_allocation_offset,
            digest: read_array(&base_allocation_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let object_root = RawStoreRootPair {
            offset: object_tree_offset,
            digest: read_array(&object_tree_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let ref_root = RawStoreRootPair {
            offset: ref_tree_offset,
            digest: read_array(&ref_tree_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let receipt_root = RawStoreRootPair {
            offset: receipt_tree_offset,
            digest: read_array(&receipt_tree_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let write_set = [
            (
                RAW_STORE_ARENA_OFFSET,
                read_array(&current_headers[0], RAW_STORE_PAGE_DIGEST_OFFSET),
            ),
            (
                current_allocation_root.offset(),
                current_allocation_root.digest(),
            ),
            (object_root.offset(), object_root.digest()),
            (receipt_root.offset(), receipt_root.digest()),
            (object_header_offset, object_header_digest),
            (
                object_header_offset + RAW_STORE_PAGE_BYTES as u64,
                raw_store_object_payload_page_digest(&payload).unwrap(),
            ),
        ];

        let mut base = committed_anchor(2);
        base.allocation_cursor = transaction_offset + RAW_STORE_PAGE_BYTES as u64;
        base.last_transaction_offset = RAW_STORE_ARENA_OFFSET + 4 * RAW_STORE_PAGE_BYTES as u64;
        base.allocation_root_offset = base_allocation_root.offset();
        base.allocation_root_digest = base_allocation_root.digest();
        base.object_root_offset = 0;
        base.object_root_digest = [0; 32];
        base.ref_root_offset = ref_root.offset();
        base.ref_root_digest = ref_root.digest();
        base.charged_bytes = 18 * RAW_STORE_PAGE_BYTES as u64;
        let base_anchor_page = base.encode().unwrap();
        let mut proposed = RawStoreAnchor {
            anchor_generation: 3,
            allocation_cursor: object_header_offset + 2 * RAW_STORE_PAGE_BYTES as u64,
            last_transaction_offset: transaction_offset,
            last_transaction_digest: [0xa5; 32],
            allocation_root_offset: current_allocation_root.offset(),
            allocation_root_digest: current_allocation_root.digest(),
            object_root_offset: object_root.offset(),
            object_root_digest: object_root.digest(),
            receipt_root_offset: receipt_root.offset(),
            receipt_root_digest: receipt_root.digest(),
            charged_bytes: 23 * RAW_STORE_PAGE_BYTES as u64,
            ..base
        };
        let transaction_page = transaction_page(
            0,
            base,
            1,
            proposed,
            RawStoreTransactionOperation::ObjectPut,
            9,
            &write_set,
        );
        proposed.last_transaction_digest =
            read_array(&transaction_page, RAW_STORE_PAGE_DIGEST_OFFSET);
        let proposed_anchor_page = proposed.encode().unwrap();
        let selection =
            select_newest_anchor(&base_anchor_page, &proposed_anchor_page, geometry()).unwrap();
        let selected = bind_selected_raw_store_transaction(
            selection,
            &proposed_anchor_page,
            &transaction_page,
        )
        .unwrap();
        let mut rebound_transaction_page = transaction_page;
        rebound_transaction_page[200] ^= 1;
        let rebound_digest =
            raw_store_page_digest(RawStorePageKind::Transaction, &rebound_transaction_page)
                .unwrap();
        rebound_transaction_page[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&rebound_digest);
        let rebound_selected = RawStoreSelectedTransaction {
            anchor: selected.anchor(),
            transaction: RawStoreTransactionPageView::parse(
                &rebound_transaction_page,
                proposed.committed_capacity_bytes,
            )
            .unwrap(),
        };

        let (walked_current_allocation, current_allocation_closure) =
            walk_single_tree_page(RawStoreTreeKind::Allocation, &current_allocation_page);
        let mut scratch = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mut allocation =
            RawStoreAllocationClosureVerifier::new(selection, &mut scratch).unwrap();
        allocation
            .observe_tree_page(walked_current_allocation)
            .unwrap();
        for header in &current_headers {
            allocation.consume_header(header).unwrap();
        }
        let (_, mut ledger) = allocation.finish(current_allocation_closure).unwrap();
        ledger.observe_selected_transaction(selected).unwrap();
        assert_eq!(ledger.selected_transaction_offset, transaction_offset);
        assert_eq!(
            ledger.selected_transaction_digest,
            read_array(&transaction_page, RAW_STORE_PAGE_DIGEST_OFFSET)
        );
        assert!(!ledger.selected_transaction_matches(rebound_selected));

        let (walked_base_allocation, base_allocation_closure) =
            walk_single_tree_page(RawStoreTreeKind::Allocation, &base_allocation_page);
        ledger.observe_tree_page(walked_base_allocation).unwrap();
        ledger.close_tree(base_allocation_closure).unwrap();
        let (walked_ref, ref_closure) =
            walk_single_tree_page(RawStoreTreeKind::Ref, &ref_tree_page);
        let reference = walked_ref.ref_entry(0).unwrap();
        let claim = walked_ref.ref_entry(1).unwrap();
        ledger.observe_tree_page(walked_ref).unwrap();
        let (walked_object, object_closure) =
            walk_single_tree_page(RawStoreTreeKind::Object, &object_tree_page);
        let object_entry = walked_object.object_entry(0).unwrap();
        ledger.observe_tree_page(walked_object).unwrap();
        let object_header =
            RawStoreObjectHeaderView::parse(&object_header_page, proposed.committed_capacity_bytes)
                .unwrap();
        ledger
            .observe_current_object_record(object_entry, object_header)
            .unwrap();
        ledger.close_tree(object_closure).unwrap();
        ledger.close_current_object_records().unwrap();
        let mut merge = RawStoreObjectMergeVerifier::new(selected);
        merge.observe_current_leaf(walked_object).unwrap();
        merge.close_current(object_closure).unwrap();
        let merged = merge.next_record().unwrap().unwrap();
        assert!(!merged.existed_in_base());
        ledger
            .observe_object_merge_record(merged, object_header)
            .unwrap();
        assert_eq!(merge.next_record().unwrap(), None);
        ledger.close_object_merge(merge.finish().unwrap()).unwrap();
        let mut object_lookup = RawStoreObjectLookupVerifier::new(
            object_closure,
            reference.object_id(),
            proposed.committed_capacity_bytes,
        )
        .unwrap();
        let lookup_request = object_lookup.next_request().unwrap().unwrap();
        assert_eq!(lookup_request.offset(), object_tree_offset);
        let looked_up_object = object_lookup.consume(&object_tree_page).unwrap().unwrap();
        ledger.close_tree(ref_closure).unwrap();
        assert_eq!(
            ledger.close_current_ref_bindings(),
            Err(RawStoreFormatError::IncompletePhysicalPageClaims)
        );
        let wrong_reference = RawStoreWalkedRefEntry {
            object_id: [0x91; 32],
            ..reference
        };
        assert_eq!(
            ledger.observe_current_ref_relation(wrong_reference, looked_up_object, Some(claim),),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        assert_eq!(ledger.observed_current_ref_bindings, 0);
        let future_reference = RawStoreWalkedRefEntry {
            ref_sequence: ledger.anchor.anchor_generation + 1,
            ..reference
        };
        assert_eq!(
            ledger.observe_current_ref_relation(future_reference, looked_up_object, Some(claim),),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        assert_eq!(ledger.observed_current_ref_bindings, 0);
        assert_eq!(
            ledger.observe_current_ref_relation(reference, looked_up_object, None),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        let wrong_domain_claim = RawStoreWalkedRefEntry {
            domain_id: RawStoreDomainId::new(8).unwrap().claim_tree_domain_raw(),
            ..claim
        };
        assert_eq!(
            ledger.observe_current_ref_relation(
                reference,
                looked_up_object,
                Some(wrong_domain_claim),
            ),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        ledger
            .observe_current_ref_relation(reference, looked_up_object, Some(claim))
            .unwrap();
        ledger
            .observe_current_ref_relation(claim, looked_up_object, None)
            .unwrap();
        ledger.close_current_ref_bindings().unwrap();

        let (walked_receipt, receipt_closure) =
            walk_single_tree_page(RawStoreTreeKind::Receipt, &receipt_tree_page);
        let receipt = walked_receipt.receipt_entry(0).unwrap();
        assert_eq!(receipt.provider_status(), 0);
        assert_eq!(receipt.result0(), 3);
        assert_eq!(receipt.result1(), 1);
        ledger.observe_tree_page(walked_receipt).unwrap();
        assert_eq!(
            ledger.observe_transaction_receipt(selected, receipt),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        ledger.close_tree(receipt_closure).unwrap();
        assert_eq!(
            ledger.observe_transaction_receipt(rebound_selected, receipt),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        let wrong_receipt = RawStoreWalkedReceiptEntry {
            request_digest: [0x53; 32],
            ..receipt
        };
        assert_eq!(
            ledger.observe_transaction_receipt(selected, wrong_receipt),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        ledger
            .observe_transaction_receipt(selected, receipt)
            .unwrap();
        assert_eq!(
            ledger.observe_transaction_receipt(selected, receipt),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );

        assert!(matches!(
            RawStorePhysicalWriteSetVerifier::new(&ledger, rebound_selected),
            Err(RawStoreFormatError::IncompletePhysicalPageClaims)
        ));
        let mut verifier = RawStorePhysicalWriteSetVerifier::new(&ledger, selected).unwrap();
        let allocation_request = verifier.next_request().unwrap().unwrap();
        assert_eq!(allocation_request.offset(), current_allocation_offset);
        assert_eq!(allocation_request.kind(), RawStorePageKind::AllocationTree);
        assert_eq!(
            verifier.consume(allocation_request, &object_tree_page),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        assert_eq!(verifier.next_request().unwrap(), Some(allocation_request));
        verifier
            .consume(allocation_request, &current_allocation_page)
            .unwrap();
        let object_tree_request = verifier.next_request().unwrap().unwrap();
        assert_eq!(object_tree_request.offset(), object_tree_offset);
        verifier
            .consume(object_tree_request, &object_tree_page)
            .unwrap();
        let receipt_tree_request = verifier.next_request().unwrap().unwrap();
        assert_eq!(receipt_tree_request.offset(), receipt_tree_offset);
        verifier
            .consume(receipt_tree_request, &receipt_tree_page)
            .unwrap();
        let object_header_request = verifier.next_request().unwrap().unwrap();
        assert_eq!(object_header_request.offset(), object_header_offset);
        verifier.write_set.expected_count -= 1;
        assert_eq!(
            verifier.consume(object_header_request, &object_header_page),
            Err(RawStoreFormatError::IncompleteWriteSet)
        );
        assert_eq!(
            verifier.next_request().unwrap(),
            Some(object_header_request)
        );
        verifier.write_set.expected_count += 1;
        verifier
            .consume(object_header_request, &object_header_page)
            .unwrap();
        assert_eq!(verifier.next_request().unwrap(), None);
        let write_set_closure = verifier.finish().unwrap();
        assert_eq!(write_set_closure.store_id(), proposed.store_id);
        assert_eq!(
            write_set_closure.anchor_generation(),
            proposed.anchor_generation
        );
        assert_eq!(write_set_closure.transaction_offset(), transaction_offset);
        assert_eq!(
            write_set_closure.transaction_digest(),
            read_array(&transaction_page, RAW_STORE_PAGE_DIGEST_OFFSET)
        );
        assert_eq!(write_set_closure.page_count(), write_set.len() as u64);
        assert_eq!(write_set_closure.digest(), write_set_digest(&write_set));
        drop(verifier);

        ledger.transaction_receipt_closed = false;
        assert_eq!(
            ledger.validate_generation_closure(selected, write_set_closure),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        ledger.transaction_receipt_closed = true;
        let wrong_write_set = RawStorePhysicalWriteSetClosure {
            digest: [0x81; 32],
            ..write_set_closure
        };
        assert_eq!(
            ledger.validate_generation_closure(selected, wrong_write_set),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        assert_eq!(
            ledger.validate_generation_closure(rebound_selected, write_set_closure),
            Err(RawStoreFormatError::PhysicalPageClaimMismatch)
        );
        ledger.segments[0].expected_charged_pages += 1;
        assert_eq!(
            ledger.validate_generation_closure(selected, write_set_closure),
            Err(RawStoreFormatError::AllocationChargeMismatch)
        );
        ledger.segments[0].expected_charged_pages -= 1;

        let admitted = ledger
            .finish_generation(selected, write_set_closure)
            .unwrap();
        let closure = admitted.physical_closure();
        let relations = admitted.ref_relation_closure();
        assert_eq!(relations.store_id(), proposed.store_id);
        assert_eq!(relations.anchor_generation(), proposed.anchor_generation);
        assert_eq!(
            relations.committed_capacity_bytes(),
            proposed.committed_capacity_bytes
        );
        assert_eq!(relations.object_root(), object_root);
        assert_eq!(relations.ref_root(), ref_root);
        assert_eq!(relations.business_ref_count(), 1);
        assert_eq!(relations.object_claim_count(), 1);
        assert_eq!(
            relations.logical_charged_bytes(),
            2 * RAW_STORE_PAGE_BYTES as u64
        );
        assert_eq!(admitted.current_object_tree_closure(), Some(object_closure));
        assert_eq!(admitted.current_ref_tree_closure(), Some(ref_closure));
        assert_eq!(closure.store_id(), proposed.store_id);
        assert_eq!(closure.anchor_generation(), proposed.anchor_generation);
        assert_eq!(closure.transaction_offset(), transaction_offset);
        assert_eq!(
            closure.transaction_digest(),
            read_array(&transaction_page, RAW_STORE_PAGE_DIGEST_OFFSET)
        );
        assert_eq!(closure.write_set_page_count(), write_set.len() as u64);
        assert_eq!(closure.write_set_digest(), write_set_digest(&write_set));
        assert_eq!(closure.segment_count(), SEGMENTS as u64);
        assert_eq!(closure.live_pages(), 8);
        assert_eq!(closure.charged_pages(), 23);

        let mut authoring_pages = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        let plan = admitted.plan_boot_session(&mut authoring_pages).unwrap();
        assert_eq!(plan.operation(), RawStoreTransactionOperation::RecoverOpen);
        assert_eq!(
            plan.proposed_anchor().session_state,
            RawStoreSessionState::RecoveredOpen
        );
        assert_eq!(plan.proposed_anchor().anchor_generation, 4);
        assert_eq!(plan.proposed_anchor().session_sequence, 2);
        assert_eq!(plan.proposed_anchor().clean_session_sequence, 0);
        assert_eq!(plan.proposed_anchor().unclean_recovery_count, 1);
        assert_eq!(
            plan.proposed_anchor().charged_bytes,
            25 * RAW_STORE_PAGE_BYTES as u64
        );
        assert_eq!(plan.inactive_anchor_offset(), RAW_STORE_ANCHOR_A_OFFSET);
        assert_eq!(plan.write_set_page_count(), 1);

        let mut recovered_allocation_page = [0u8; RAW_STORE_PAGE_BYTES];
        let allocation_fact = plan
            .render_write_set_page(0, &mut recovered_allocation_page)
            .unwrap();
        let mut recovered_transaction_page = [0u8; RAW_STORE_PAGE_BYTES];
        plan.render_transaction_page(&mut recovered_transaction_page)
            .unwrap();
        assert_eq!(allocation_fact.kind(), RawStorePageKind::AllocationTree);
        let recovery = RawStoreTransactionPageView::parse(
            &recovered_transaction_page,
            proposed.committed_capacity_bytes,
        )
        .unwrap();
        assert_eq!(
            recovery.operation(),
            RawStoreTransactionOperation::RecoverOpen
        );
        assert_eq!(recovery.operation_id(), 4);
        assert_eq!(recovery.base_anchor_generation(), 3);
        assert_eq!(recovery.proposed_anchor_generation(), 4);
        assert_eq!(recovery.write_set_page_count(), 1);
        let mut recovery_write_set = RawStoreWriteSetVerifier::new(recovery);
        recovery_write_set
            .observe(allocation_fact.offset(), allocation_fact.digest())
            .unwrap();
        recovery_write_set.finish().unwrap();

        let mut recovered_anchor_page = [0u8; RAW_STORE_PAGE_BYTES];
        plan.render_inactive_anchor_page(&mut recovered_anchor_page)
            .unwrap();
        let recovered_selection =
            select_newest_anchor(&recovered_anchor_page, &proposed_anchor_page, geometry())
                .unwrap();
        assert_eq!(recovered_selection.active_index(), 0);
        bind_selected_raw_store_transaction(
            recovered_selection,
            &recovered_anchor_page,
            &recovered_transaction_page,
        )
        .unwrap();
        let promoted = plan
            .promote_after_durable(&mut [0xa5; RAW_STORE_PAGE_BYTES])
            .unwrap();
        let promoted_closure = promoted.physical_closure();
        assert_eq!(promoted.anchor(), recovered_selection.anchor());
        assert_eq!(promoted_closure.anchor_generation(), 4);
        assert_eq!(
            promoted_closure.transaction_offset(),
            recovery.self_offset()
        );
        assert_eq!(
            promoted_closure.transaction_digest(),
            recovery.page_digest()
        );
        assert_eq!(promoted_closure.write_set_page_count(), 1);
        assert_eq!(
            promoted_closure.write_set_digest(),
            recovery.write_set_digest()
        );
        assert_eq!(promoted_closure.live_pages(), 8);
        assert_eq!(promoted_closure.charged_pages(), 25);
        let promoted_relations = promoted.ref_relation_closure();
        assert_eq!(promoted_relations.store_id(), proposed.store_id);
        assert_eq!(
            promoted_relations.anchor_generation(),
            recovery.proposed_anchor_generation()
        );
        assert_eq!(
            promoted_relations.committed_capacity_bytes(),
            proposed.committed_capacity_bytes
        );
        assert_eq!(promoted_relations.object_root(), object_root);
        assert_eq!(promoted_relations.ref_root(), ref_root);
        assert_eq!(promoted_relations.business_ref_count(), 1);
        assert_eq!(promoted_relations.object_claim_count(), 1);
        assert_eq!(
            promoted_relations.logical_charged_bytes(),
            2 * RAW_STORE_PAGE_BYTES as u64
        );
        assert_eq!(promoted.current_object_tree_closure(), Some(object_closure));
        assert_eq!(promoted.current_ref_tree_closure(), Some(ref_closure));
        assert_eq!(promoted.physical.active_anchor_index, 0);
        assert_eq!(
            promoted.physical.selected_transaction_offset,
            recovery.self_offset()
        );
        assert_eq!(
            promoted.physical.selected_transaction_digest,
            recovery.page_digest()
        );
        drop(promoted);
        assert!(scratch
            .iter()
            .all(|segment| *segment == RawStoreSegmentPageLedger::EMPTY));
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_merge_is_linear_and_distinguishes_existing_changed_and_base_only_entries() {
        assert!(core::mem::size_of::<RawStoreObjectMergeVerifier>() <= 16 * 1024);
        let allocation_root = RawStoreRootPair {
            offset: RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64,
            digest: [0x61; 32],
        };
        let current_offset = RAW_STORE_ARENA_OFFSET + 3 * RAW_STORE_PAGE_BYTES as u64;
        let base_offset = current_offset + RAW_STORE_PAGE_BYTES as u64;
        let transaction_offset = base_offset + RAW_STORE_PAGE_BYTES as u64;
        let mut current_entries = [0u8; 3 * 96];
        current_entries[..96].copy_from_slice(&object_entry(
            1,
            RAW_STORE_ARENA_OFFSET + 10 * RAW_STORE_PAGE_BYTES as u64,
            1,
        ));
        current_entries[96..192].copy_from_slice(&object_entry(
            3,
            RAW_STORE_ARENA_OFFSET + 12 * RAW_STORE_PAGE_BYTES as u64,
            1,
        ));
        current_entries[192..].copy_from_slice(&object_entry(
            4,
            RAW_STORE_ARENA_OFFSET + 14 * RAW_STORE_PAGE_BYTES as u64,
            1,
        ));
        let mut base_entries = [0u8; 3 * 96];
        base_entries[..96].copy_from_slice(&object_entry(
            1,
            RAW_STORE_ARENA_OFFSET + 10 * RAW_STORE_PAGE_BYTES as u64,
            1,
        ));
        base_entries[96..192].copy_from_slice(&object_entry(
            2,
            RAW_STORE_ARENA_OFFSET + 16 * RAW_STORE_PAGE_BYTES as u64,
            1,
        ));
        base_entries[192..].copy_from_slice(&object_entry(
            4,
            RAW_STORE_ARENA_OFFSET + 18 * RAW_STORE_PAGE_BYTES as u64,
            1,
        ));
        let current_page = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            current_offset,
            None,
            &current_entries,
        );
        let base_page = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            base_offset,
            None,
            &base_entries,
        );
        let current_root = RawStoreRootPair {
            offset: current_offset,
            digest: read_array(&current_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let base_root = RawStoreRootPair {
            offset: base_offset,
            digest: read_array(&base_page, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let (base_anchor_page, proposed_anchor_page, transaction_page) =
            transaction_for_tree_claims(
                allocation_root,
                base_root,
                current_root,
                transaction_offset,
            );
        let selection =
            select_newest_anchor(&base_anchor_page, &proposed_anchor_page, geometry()).unwrap();
        let selected = bind_selected_raw_store_transaction(
            selection,
            &proposed_anchor_page,
            &transaction_page,
        )
        .unwrap();
        let (walked_current, current_closure) =
            walk_single_tree_page(RawStoreTreeKind::Object, &current_page);
        let (walked_base, base_closure) =
            walk_single_tree_page(RawStoreTreeKind::Object, &base_page);

        // Preflight errors must not overwrite even stale slots in the consumed leaf journal.
        for current in [true, false] {
            for failure in 0..3 {
                let mut rejected = RawStoreObjectMergeVerifier::new(selected);
                rejected.current.fill(walked_current.object_entry(0));
                rejected.base.fill(walked_base.object_entry(0));
                if failure == 1 {
                    rejected.has_current_key = true;
                    rejected.has_base_key = true;
                    rejected.current_last = [0xff; 32];
                    rejected.base_last = [0xff; 32];
                } else if failure == 2 {
                    rejected.current_leaf_count = u64::MAX;
                    rejected.base_leaf_count = u64::MAX;
                }
                let before_current = rejected.current;
                let before_base = rejected.base;
                let before_facts = (
                    rejected.current_leaf_count,
                    rejected.base_leaf_count,
                    rejected.current_first,
                    rejected.base_first,
                    rejected.current_last,
                    rejected.base_last,
                    rejected.has_current_key,
                    rejected.has_base_key,
                );
                let walked = if current ^ (failure == 0) {
                    walked_current
                } else {
                    walked_base
                };
                let result = if current {
                    rejected.observe_current_leaf(walked)
                } else {
                    rejected.observe_base_leaf(walked)
                };
                assert_eq!(result, Err(RawStoreFormatError::PhysicalPageClaimMismatch));
                assert_eq!(rejected.current, before_current);
                assert_eq!(rejected.base, before_base);
                assert_eq!(
                    (
                        rejected.current_leaf_count,
                        rejected.base_leaf_count,
                        rejected.current_first,
                        rejected.base_first,
                        rejected.current_last,
                        rejected.base_last,
                        rejected.has_current_key,
                        rejected.has_base_key
                    ),
                    before_facts
                );
                assert_eq!(
                    (
                        rejected.current_next,
                        rejected.current_count,
                        rejected.base_next,
                        rejected.base_count
                    ),
                    (0, 0, 0, 0)
                );
            }
        }

        let mut merge = RawStoreObjectMergeVerifier::new(selected);
        merge.current.fill(walked_current.object_entry(0));
        merge.observe_current_leaf(walked_current).unwrap();
        assert!(merge.current[3..].iter().all(Option::is_none));
        assert_eq!(merge.next_record().unwrap(), None);
        merge.base.fill(walked_base.object_entry(0));
        merge.observe_base_leaf(walked_base).unwrap();
        assert!(merge.base[3..].iter().all(Option::is_none));
        merge.close_current(current_closure).unwrap();
        merge.close_base(base_closure).unwrap();
        let existing = merge.next_record().unwrap().unwrap();
        assert_eq!(existing.entry().object_id(), [1; 32]);
        assert!(existing.existed_in_base());
        let new = merge.next_record().unwrap().unwrap();
        assert_eq!(new.entry().object_id(), [3; 32]);
        assert!(!new.existed_in_base());
        let changed = merge.next_record().unwrap().unwrap();
        assert_eq!(changed.entry().object_id(), [4; 32]);
        assert!(!changed.existed_in_base());
        assert_eq!(merge.next_record().unwrap(), None);
        let closure = merge.finish().unwrap();
        assert_eq!(closure.current_records(), 3);
        assert_eq!(closure.existing_records(), 1);
        assert_eq!(closure.new_records(), 2);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn allocation_closure_rejects_segment_index_gaps_before_header_reads() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let header0 = segment_header_page([0x51; 32], 0, 1, 0, 1);
        let header2 = segment_header_page([0x51; 32], 2, 1, 0, 1);
        let mut entries = [0u8; 192];
        entries[..96].copy_from_slice(&allocation_entry(
            0,
            1,
            RawStoreSegmentState::Free,
            0,
            1,
            read_array(&header0, RAW_STORE_PAGE_DIGEST_OFFSET),
        ));
        entries[96..].copy_from_slice(&allocation_entry(
            2,
            1,
            RawStoreSegmentState::Free,
            0,
            1,
            read_array(&header2, RAW_STORE_PAGE_DIGEST_OFFSET),
        ));
        let page = tree_page(RawStoreTreeKind::Allocation, 0, &entries);
        let root_digest = read_array(&page, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut tree = Box::new(RawStoreTreeClosureVerifier::new());
        tree.begin(
            RawStoreTreeKind::Allocation,
            RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64,
            root_digest,
            CAPACITY,
        )
        .unwrap();
        let walked = tree.consume(&page).unwrap();
        let wrong_root_page = formatter_anchor().encode().unwrap();
        let wrong_root_selection =
            select_newest_anchor(&wrong_root_page, &[0; RAW_STORE_PAGE_BYTES], geometry()).unwrap();
        let mut wrong_root_scratch = [RawStoreSegmentPageLedger::EMPTY; 15];
        let mut wrong_root =
            RawStoreAllocationClosureVerifier::new(wrong_root_selection, &mut wrong_root_scratch)
                .unwrap();
        assert_eq!(
            wrong_root.observe_tree_page(walked),
            Err(RawStoreFormatError::AllocationWrongState)
        );

        let mut anchor = formatter_anchor();
        anchor.allocation_root_digest = root_digest;
        let anchor_page = anchor.encode().unwrap();
        let selection =
            select_newest_anchor(&anchor_page, &[0; RAW_STORE_PAGE_BYTES], geometry()).unwrap();
        let mut scratch = [RawStoreSegmentPageLedger::EMPTY; 15];
        let mut verifier = RawStoreAllocationClosureVerifier::new(selection, &mut scratch).unwrap();
        assert_eq!(
            verifier.observe_tree_page(walked),
            Err(RawStoreFormatError::AllocationIndexMismatch)
        );
        assert_eq!(verifier.next_header_request(), None);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn tree_key_order_decodes_little_endian_numeric_components() {
        let receipt = |operation_id: u64| {
            let mut entry = [0u8; 104];
            put_u64(&mut entry, 0, 7);
            put_u64(&mut entry, 8, operation_id);
            entry[40..72].fill(0x41);
            put_u16(
                &mut entry,
                72,
                RawStoreTransactionOperation::ObjectPut as u16,
            );
            put_u64(&mut entry, 80, 3);
            put_u64(&mut entry, 88, 1);
            put_u64(&mut entry, 96, 3);
            entry
        };
        let lower = receipt(255);
        let upper = receipt(256);
        assert!(lower[..40] > upper[..40]);
        assert_eq!(
            compare_tree_keys(RawStoreTreeKind::Receipt, &lower, &upper),
            core::cmp::Ordering::Less
        );
        assert_eq!(
            compare_tree_keys(RawStoreTreeKind::Receipt, &upper, &lower),
            core::cmp::Ordering::Greater
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_record_closes_exact_offsets_pages_tail_and_whole_id() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let header_offset = RAW_STORE_ARENA_OFFSET + 100 * RAW_STORE_PAGE_BYTES as u64;
        let mut first = [0u8; RAW_STORE_PAGE_BYTES];
        for (index, byte) in first.iter_mut().enumerate() {
            *byte = (index as u8).wrapping_mul(17).wrapping_add(3);
        }
        let mut second = [0u8; RAW_STORE_PAGE_BYTES];
        second[0] = 0x71;
        let pages = [first, second];
        let object_id = object_id_for_pages(4097, &pages);
        let header_page = object_header_page(header_offset, 4097, &pages, object_id);
        let header = RawStoreObjectHeaderView::parse(&header_page, CAPACITY).unwrap();
        assert_eq!(header.object_id(), object_id);
        assert_eq!(header.payload_page_count(), 2);
        assert_eq!(header.record_pages(), 3);

        let mut verifier = RawStoreObjectRecordVerifier::new(header);
        let first_request = verifier.next_request().unwrap();
        assert_eq!(first_request.offset(), header_offset + 4096);
        assert_eq!(
            verifier.consume(first_request.offset() + 4096, &pages[0]),
            Err(RawStoreFormatError::ObjectPageOutOfOrder)
        );
        assert_eq!(verifier.next_request().unwrap(), first_request);
        verifier.consume(first_request.offset(), &pages[0]).unwrap();
        let second_request = verifier.next_request().unwrap();
        verifier
            .consume(second_request.offset(), &pages[1])
            .unwrap();
        assert_eq!(verifier.next_request(), None);
        let closure = verifier.finish().unwrap();
        assert_eq!(closure.header_offset(), header_offset);
        assert_eq!(closure.header_digest(), header.page_digest());
        assert_eq!(closure.object_id(), object_id);
        assert_eq!(closure.payload_bytes(), 4097);
        assert_eq!(closure.record_pages(), 3);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn empty_object_is_one_zero_page_but_hashes_zero_payload_bytes() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let header_offset = RAW_STORE_ARENA_OFFSET + 30 * RAW_STORE_PAGE_BYTES as u64;
        let pages = [[0u8; RAW_STORE_PAGE_BYTES]];
        let object_id = object_id_for_pages(0, &pages);
        let header_page = object_header_page(header_offset, 0, &pages, object_id);
        let header = RawStoreObjectHeaderView::parse(&header_page, CAPACITY).unwrap();
        let mut verifier = RawStoreObjectRecordVerifier::new(header);
        let request = verifier.next_request().unwrap();
        verifier.consume(request.offset(), &pages[0]).unwrap();
        assert_eq!(verifier.finish().unwrap().object_id(), object_id);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_record_rejects_cross_segment_unused_digest_tail_and_id_drift() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let mut first = [0x31u8; RAW_STORE_PAGE_BYTES];
        let mut second = [0u8; RAW_STORE_PAGE_BYTES];
        second[0] = 0x41;
        let pages = [first, second];
        let object_id = object_id_for_pages(4097, &pages);

        let crossing_offset =
            RAW_STORE_ARENA_OFFSET + RAW_STORE_SEGMENT_BYTES - 2 * RAW_STORE_PAGE_BYTES as u64;
        let crossing = object_header_page(crossing_offset, 4097, &pages, object_id);
        assert_eq!(
            RawStoreObjectHeaderView::parse(&crossing, CAPACITY).unwrap_err(),
            RawStoreFormatError::InvalidObjectHeader
        );

        let header_offset = RAW_STORE_ARENA_OFFSET + 40 * RAW_STORE_PAGE_BYTES as u64;
        let mut unused = object_header_page(header_offset, 4097, &pages, object_id);
        unused[96 + 2 * 32] = 1;
        let digest = raw_store_page_digest(RawStorePageKind::ObjectHeader, &unused).unwrap();
        unused[RAW_STORE_PAGE_DIGEST_OFFSET..].copy_from_slice(&digest);
        assert_eq!(
            RawStoreObjectHeaderView::parse(&unused, CAPACITY).unwrap_err(),
            RawStoreFormatError::InvalidObjectHeader
        );

        second[1] = 1;
        let dirty_pages = [first, second];
        let dirty_header = object_header_page(header_offset, 4097, &dirty_pages, object_id);
        let dirty = RawStoreObjectHeaderView::parse(&dirty_header, CAPACITY).unwrap();
        let mut verifier = RawStoreObjectRecordVerifier::new(dirty);
        verifier
            .consume(dirty.payload_page_offset(0).unwrap(), &dirty_pages[0])
            .unwrap();
        assert_eq!(
            verifier.consume(dirty.payload_page_offset(1).unwrap(), &dirty_pages[1]),
            Err(RawStoreFormatError::InvalidObjectPayload)
        );
        assert_eq!(
            verifier.next_request().unwrap().offset(),
            dirty.payload_page_offset(1).unwrap()
        );

        first[0] ^= 1;
        let wrong_id_pages = [first];
        let wrong_id_header = object_header_page(header_offset, 4096, &wrong_id_pages, object_id);
        let wrong_id = RawStoreObjectHeaderView::parse(&wrong_id_header, CAPACITY).unwrap();
        let mut verifier = RawStoreObjectRecordVerifier::new(wrong_id);
        verifier
            .consume(wrong_id.payload_page_offset(0).unwrap(), &wrong_id_pages[0])
            .unwrap();
        assert_eq!(
            verifier.finish(),
            Err(RawStoreFormatError::InvalidObjectPayload)
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_range_requires_exact_claim_and_full_identity_before_exposing_staging() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let header_offset = RAW_STORE_ARENA_OFFSET + 80 * RAW_STORE_PAGE_BYTES as u64;
        let mut first = [0u8; RAW_STORE_PAGE_BYTES];
        for (index, byte) in first.iter_mut().enumerate() {
            *byte = index as u8;
        }
        let mut second = [0u8; RAW_STORE_PAGE_BYTES];
        second[..32].fill(0x71);
        let pages = [first, second];
        let object_id = object_id_for_pages(4128, &pages);
        let header_page = object_header_page(header_offset, 4128, &pages, object_id);
        let header = RawStoreObjectHeaderView::parse(&header_page, CAPACITY).unwrap();
        let object_root = RawStoreRootPair {
            offset: RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64,
            digest: [0x41; 32],
        };
        let ref_root = RawStoreRootPair {
            offset: RAW_STORE_ARENA_OFFSET + 2 * RAW_STORE_PAGE_BYTES as u64,
            digest: [0x42; 32],
        };
        let domain = RawStoreDomainId::new(7).unwrap();
        let relation = RawStoreRefRelationClosure {
            store_id: [0x31; 32],
            anchor_generation: 9,
            committed_capacity_bytes: CAPACITY,
            object_root,
            ref_root,
            business_ref_count: 1,
            object_claim_count: 1,
            logical_charged_bytes: 3 * RAW_STORE_PAGE_BYTES as u64,
        };
        let object = RawStoreWalkedObjectEntry {
            root: object_root,
            object_id,
            header_offset,
            payload_bytes: 4128,
            record_pages: 3,
            header_digest: header.page_digest(),
        };
        let claim = RawStoreWalkedRefEntry {
            root: ref_root,
            domain_id: domain.claim_tree_domain_raw(),
            ref_key: object_id,
            object_id,
            ref_sequence: 1,
        };
        let mut staging = [0xa5u8; 64];
        let mut published = [0xa5u8; 64];
        {
            let mut verifier = RawStoreObjectRangeVerifier::new(
                relation,
                domain,
                claim,
                object,
                header,
                4080,
                32,
                &mut staging,
            )
            .unwrap();
            let first_request = verifier.next_request().unwrap();
            verifier.consume(first_request.offset(), &pages[0]).unwrap();
            let second_request = verifier.next_request().unwrap();
            verifier
                .consume(second_request.offset(), &pages[1])
                .unwrap();
            assert_eq!(verifier.next_request(), None);
            let verified = verifier.finish().unwrap();
            assert_eq!(verified.store_id(), relation.store_id());
            assert_eq!(verified.anchor_generation(), 9);
            assert_eq!(verified.domain(), domain);
            assert_eq!(verified.object().object_id(), object_id);
            assert_eq!(verified.object_offset(), 4080);
            assert_eq!(verified.total_object_bytes(), 4128);
            assert_eq!(&verified.bytes()[..16], &pages[0][4080..]);
            assert_eq!(&verified.bytes()[16..], &pages[1][..16]);
            // The service publishes into a distinct client/peer window before verifier Drop.
            published[..verified.bytes().len()].copy_from_slice(verified.bytes());
        }
        assert_eq!(&staging[..32], &[0; 32]);
        assert_eq!(&staging[32..], &[0xa5; 32]);
        assert_eq!(&published[..16], &pages[0][4080..]);
        assert_eq!(&published[16..32], &pages[1][..16]);
        assert_eq!(&published[32..], &[0xa5; 32]);

        let wrong_domain_claim = RawStoreWalkedRefEntry {
            domain_id: RawStoreDomainId::new(8).unwrap().claim_tree_domain_raw(),
            ..claim
        };
        assert!(matches!(
            RawStoreObjectRangeVerifier::new(
                relation,
                domain,
                wrong_domain_claim,
                object,
                header,
                0,
                1,
                &mut staging,
            ),
            Err(RawStoreFormatError::InvalidObjectHeader)
        ));
        assert!(matches!(
            RawStoreObjectRangeVerifier::new(
                relation,
                domain,
                claim,
                object,
                header,
                4129,
                1,
                &mut staging,
            ),
            Err(RawStoreFormatError::InvalidObjectPayload)
        ));
        assert!(matches!(
            RawStoreObjectRangeVerifier::new(
                relation,
                domain,
                claim,
                object,
                header,
                0,
                RAW_STORE_MAX_TRANSFER_BYTES + 1,
                &mut staging,
            ),
            Err(RawStoreFormatError::InvalidObjectPayload)
        ));

        let before_eof_read = staging;
        {
            let mut verifier = RawStoreObjectRangeVerifier::new(
                relation,
                domain,
                claim,
                object,
                header,
                4128,
                1,
                &mut staging,
            )
            .unwrap();
            verifier
                .consume(verifier.next_request().unwrap().offset(), &pages[0])
                .unwrap();
            verifier
                .consume(verifier.next_request().unwrap().offset(), &pages[1])
                .unwrap();
            let verified = verifier.finish().unwrap();
            assert_eq!(verified.object_offset(), 4128);
            assert!(verified.bytes().is_empty());
        }
        assert_eq!(staging, before_eof_read);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_range_rejects_late_payload_drift_and_scrubs_verified_prefix() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let header_offset = RAW_STORE_ARENA_OFFSET + 90 * RAW_STORE_PAGE_BYTES as u64;
        let first = [0x21u8; RAW_STORE_PAGE_BYTES];
        let mut second = [0u8; RAW_STORE_PAGE_BYTES];
        second[0] = 0x31;
        let pages = [first, second];
        let object_id = object_id_for_pages(4097, &pages);
        let header_page = object_header_page(header_offset, 4097, &pages, object_id);
        let header = RawStoreObjectHeaderView::parse(&header_page, CAPACITY).unwrap();
        let object_root = RawStoreRootPair {
            offset: RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64,
            digest: [0x51; 32],
        };
        let ref_root = RawStoreRootPair {
            offset: RAW_STORE_ARENA_OFFSET + 2 * RAW_STORE_PAGE_BYTES as u64,
            digest: [0x52; 32],
        };
        let domain = RawStoreDomainId::new(11).unwrap();
        let relation = RawStoreRefRelationClosure {
            store_id: [0x53; 32],
            anchor_generation: 9,
            committed_capacity_bytes: CAPACITY,
            object_root,
            ref_root,
            business_ref_count: 0,
            object_claim_count: 1,
            logical_charged_bytes: 3 * RAW_STORE_PAGE_BYTES as u64,
        };
        let object = RawStoreWalkedObjectEntry {
            root: object_root,
            object_id,
            header_offset,
            payload_bytes: 4097,
            record_pages: 3,
            header_digest: header.page_digest(),
        };
        let claim = RawStoreWalkedRefEntry {
            root: ref_root,
            domain_id: domain.claim_tree_domain_raw(),
            ref_key: object_id,
            object_id,
            ref_sequence: 1,
        };
        let mut staging = [0xa5u8; 16];
        {
            let mut verifier = RawStoreObjectRangeVerifier::new(
                relation,
                domain,
                claim,
                object,
                header,
                0,
                16,
                &mut staging,
            )
            .unwrap();
            verifier
                .consume(verifier.next_request().unwrap().offset(), &pages[0])
                .unwrap();
            let mut corrupt = pages[1];
            corrupt[0] ^= 1;
            assert_eq!(
                verifier.consume(verifier.next_request().unwrap().offset(), &corrupt),
                Err(RawStoreFormatError::InvalidObjectPayload)
            );
            assert!(matches!(
                verifier.finish(),
                Err(RawStoreFormatError::IncompleteObject)
            ));
        }
        assert_eq!(staging, [0; 16]);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn business_ref_read_is_bound_to_exact_domain_and_current_root() {
        let domain = RawStoreDomainId::new(7).unwrap();
        let ref_root = RawStoreRootPair {
            offset: RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64,
            digest: [0x61; 32],
        };
        let relation = RawStoreRefRelationClosure {
            store_id: [0x62; 32],
            anchor_generation: 4,
            committed_capacity_bytes: 16 * 1024 * 1024,
            object_root: RawStoreRootPair {
                offset: RAW_STORE_ARENA_OFFSET + 2 * RAW_STORE_PAGE_BYTES as u64,
                digest: [0x63; 32],
            },
            ref_root,
            business_ref_count: 1,
            object_claim_count: 1,
            logical_charged_bytes: RAW_STORE_PAGE_BYTES as u64,
        };
        let reference = RawStoreWalkedRefEntry {
            root: ref_root,
            domain_id: domain.raw(),
            ref_key: [0x64; 32],
            object_id: [0x65; 32],
            ref_sequence: 9,
        };
        let verified = relation.bind_business_ref(domain, reference).unwrap();
        assert_eq!(verified.store_id(), relation.store_id());
        assert_eq!(verified.anchor_generation(), 4);
        assert_eq!(verified.ref_root(), ref_root);
        assert_eq!(verified.domain(), domain);
        assert_eq!(verified.ref_key(), [0x64; 32]);
        assert_eq!(verified.object_id(), [0x65; 32]);
        assert_eq!(verified.ref_sequence(), 9);

        let internal_claim = RawStoreWalkedRefEntry {
            domain_id: domain.claim_tree_domain_raw(),
            ..reference
        };
        assert_eq!(
            relation.bind_business_ref(domain, internal_claim),
            Err(RawStoreFormatError::InvalidEntryValue)
        );
        let wrong_root = RawStoreWalkedRefEntry {
            root: RawStoreRootPair {
                offset: ref_root.offset() + RAW_STORE_PAGE_BYTES as u64,
                digest: ref_root.digest(),
            },
            ..reference
        };
        assert_eq!(
            relation.bind_business_ref(domain, wrong_root),
            Err(RawStoreFormatError::InvalidEntryValue)
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn anchor_rooted_walk_closes_ranges_and_levels_from_internal_dag() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let root_offset = RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64;
        let first_offset = root_offset + 0x1000;
        let second_offset = root_offset + 0x2000;
        let first_entry = object_entry(1, root_offset + 0x8000, 0);
        let second_entry = object_entry(2, root_offset + 0xa000, 4096);

        let second = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            second_offset,
            None,
            &second_entry,
        );
        let second_digest = read_array(&second, RAW_STORE_PAGE_DIGEST_OFFSET);
        let first = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            first_offset,
            None,
            &first_entry,
        );
        let first_digest = read_array(&first, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut root_entries = [0u8; 160];
        root_entries[..80].copy_from_slice(&internal_entry(
            &first_entry[..40],
            first_offset,
            first_digest,
        ));
        root_entries[80..].copy_from_slice(&internal_entry(
            &second_entry[..40],
            second_offset,
            second_digest,
        ));
        let root = tree_page_at(
            RawStoreTreeKind::Object,
            1,
            root_offset,
            None,
            &root_entries,
        );
        let root_digest = read_array(&root, RAW_STORE_PAGE_DIGEST_OFFSET);

        let mut verifier = Box::new(RawStoreTreeClosureVerifier::new());
        verifier
            .begin(RawStoreTreeKind::Object, root_offset, root_digest, CAPACITY)
            .unwrap();
        assert_eq!(
            verifier.consume(&first),
            Err(RawStoreFormatError::TreeWalkOutOfOrder)
        );
        assert_eq!(
            verifier.next_request().unwrap().unwrap().offset(),
            root_offset
        );
        verifier.consume(&root).unwrap();
        assert_eq!(
            verifier.next_request().unwrap().unwrap(),
            RawStoreTreePageRequest {
                offset: first_offset,
                digest: first_digest,
            }
        );
        verifier.consume(&first).unwrap();
        assert_eq!(
            verifier.next_request().unwrap().unwrap().offset(),
            second_offset
        );
        verifier.consume(&second).unwrap();
        assert_eq!(verifier.next_request().unwrap(), None);
        let closure = verifier.finish().unwrap();
        assert_eq!(closure.kind(), RawStoreTreeKind::Object);
        assert_eq!(closure.root_offset(), root_offset);
        assert_eq!(closure.root_digest(), root_digest);
        assert_eq!(closure.page_count(), 3);
        assert_eq!(closure.leaf_count(), 2);
        assert_eq!(closure.first_key(), first_entry[..40]);
        assert_eq!(closure.last_key(), second_entry[..40]);

        // Abandon a partially consumed walk, then reuse the same storage for a different root.
        verifier
            .begin(RawStoreTreeKind::Object, root_offset, root_digest, CAPACITY)
            .unwrap();
        verifier.consume(&root).unwrap();
        verifier.consume(&first).unwrap();
        verifier.reset();
        assert_eq!(
            verifier.next_request(),
            Err(RawStoreFormatError::TreeWalkWrongState)
        );
        assert_eq!(
            verifier.finish(),
            Err(RawStoreFormatError::TreeWalkWrongState)
        );
        assert!(verifier.pending.iter().all(Option::is_none));
        assert_eq!(verifier.root_digest, [0; 32]);
        verifier
            .begin(
                RawStoreTreeKind::Object,
                second_offset,
                second_digest,
                CAPACITY,
            )
            .unwrap();
        verifier.consume(&second).unwrap();
        let restarted = verifier.finish().unwrap();
        assert_eq!(restarted.root_offset(), second_offset);
        assert_eq!(restarted.page_count(), 1);
        assert_eq!(restarted.leaf_count(), 1);
        assert_eq!(restarted.first_key(), second_entry[..40]);
        assert_eq!(restarted.last_key(), second_entry[..40]);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_lookup_follows_one_authenticated_path_and_rejects_missing_keys() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let root_offset = RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64;
        let first_offset = root_offset + RAW_STORE_PAGE_BYTES as u64;
        let second_offset = first_offset + RAW_STORE_PAGE_BYTES as u64;
        let first_entry = object_entry(1, root_offset + 0x8000, 0);
        let second_entry = object_entry(3, root_offset + 0xa000, 0);
        let second = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            second_offset,
            None,
            &second_entry,
        );
        let second_digest = read_array(&second, RAW_STORE_PAGE_DIGEST_OFFSET);
        let first = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            first_offset,
            None,
            &first_entry,
        );
        let first_digest = read_array(&first, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut root_entries = [0u8; 160];
        root_entries[..80].copy_from_slice(&internal_entry(
            &first_entry[..40],
            first_offset,
            first_digest,
        ));
        root_entries[80..].copy_from_slice(&internal_entry(
            &second_entry[..40],
            second_offset,
            second_digest,
        ));
        let root = tree_page_at(
            RawStoreTreeKind::Object,
            1,
            root_offset,
            None,
            &root_entries,
        );
        let root_digest = read_array(&root, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut walk = Box::new(RawStoreTreeClosureVerifier::new());
        walk.begin(RawStoreTreeKind::Object, root_offset, root_digest, CAPACITY)
            .unwrap();
        walk.consume(&root).unwrap();
        walk.consume(&first).unwrap();
        walk.consume(&second).unwrap();
        let closure = walk.finish().unwrap();

        let mut lookup = RawStoreObjectLookupVerifier::new(closure, [3; 32], CAPACITY).unwrap();
        let root_request = lookup.next_request().unwrap().unwrap();
        assert_eq!(root_request.offset(), root_offset);
        assert_eq!(
            lookup.consume(&first),
            Err(RawStoreFormatError::TreeLookupOutOfOrder)
        );
        assert_eq!(lookup.next_request().unwrap(), Some(root_request));
        assert_eq!(lookup.consume(&root).unwrap(), None);
        assert_eq!(
            lookup.next_request().unwrap().unwrap().offset(),
            second_offset
        );
        let found = lookup.consume(&second).unwrap().unwrap();
        assert_eq!(found.object_id(), [3; 32]);
        assert_eq!(found.root().offset(), root_offset);
        assert_eq!(lookup.next_request().unwrap(), None);

        let mut missing = RawStoreObjectLookupVerifier::new(closure, [2; 32], CAPACITY).unwrap();
        missing.consume(&root).unwrap();
        assert_eq!(
            missing.consume(&second),
            Err(RawStoreFormatError::TreeLookupNotFound)
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn ref_lookup_follows_closed_root_and_finds_exact_internal_claim() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let root_offset = RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64;
        let first_offset = root_offset + RAW_STORE_PAGE_BYTES as u64;
        let second_offset = first_offset + RAW_STORE_PAGE_BYTES as u64;
        let domain = RawStoreDomainId::new(7).unwrap();
        let business = ref_entry(domain.raw(), [1; 32], [3; 32], 9);
        let claim = ref_entry(domain.claim_tree_domain_raw(), [3; 32], [3; 32], 1);
        let second = tree_page_at(RawStoreTreeKind::Ref, 0, second_offset, None, &claim);
        let second_digest = read_array(&second, RAW_STORE_PAGE_DIGEST_OFFSET);
        let first = tree_page_at(RawStoreTreeKind::Ref, 0, first_offset, None, &business);
        let first_digest = read_array(&first, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut root_entries = [0u8; 160];
        root_entries[..80].copy_from_slice(&internal_entry(
            &business[..40],
            first_offset,
            first_digest,
        ));
        root_entries[80..].copy_from_slice(&internal_entry(
            &claim[..40],
            second_offset,
            second_digest,
        ));
        let root = tree_page_at(RawStoreTreeKind::Ref, 1, root_offset, None, &root_entries);
        let root_digest = read_array(&root, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut walk = Box::new(RawStoreTreeClosureVerifier::new());
        walk.begin(RawStoreTreeKind::Ref, root_offset, root_digest, CAPACITY)
            .unwrap();
        walk.consume(&root).unwrap();
        walk.consume(&first).unwrap();
        walk.consume(&second).unwrap();
        let closure = walk.finish().unwrap();

        let mut lookup = RawStoreRefLookupVerifier::new(
            closure,
            domain.claim_tree_domain_raw(),
            [3; 32],
            CAPACITY,
        )
        .unwrap();
        assert_eq!(lookup.consume(&root).unwrap(), None);
        let found = lookup.consume(&second).unwrap().unwrap();
        assert_eq!(found.domain_id(), domain.claim_tree_domain_raw());
        assert_eq!(found.ref_key(), [3; 32]);
        assert_eq!(found.object_id(), [3; 32]);
        assert_eq!(found.ref_sequence(), 1);
        assert_eq!(found.root().offset(), root_offset);
        assert_eq!(lookup.next_request().unwrap(), None);

        let mut missing = RawStoreRefLookupVerifier::new(
            closure,
            domain.claim_tree_domain_raw(),
            [2; 32],
            CAPACITY,
        )
        .unwrap();
        missing.consume(&root).unwrap();
        assert_eq!(
            missing.consume(&second),
            Err(RawStoreFormatError::TreeLookupNotFound)
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn ref_cas_match_retains_only_success_path_and_requires_exact_desired_claim() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        const SEGMENTS: usize = 15;
        let domain = RawStoreDomainId::new(7).unwrap();
        let current_object = [0x31; 32];
        let desired_object = [0x41; 32];
        let ref_key = [0x21; 32];
        let root_offset = RAW_STORE_ARENA_OFFSET + 5 * RAW_STORE_PAGE_BYTES as u64;
        let mut entries = [0u8; 160];
        entries[..80].copy_from_slice(&ref_entry(domain.raw(), ref_key, current_object, 9));
        entries[80..].copy_from_slice(&ref_entry(
            domain.claim_tree_domain_raw(),
            current_object,
            current_object,
            1,
        ));
        let root = tree_page_at(RawStoreTreeKind::Ref, 0, root_offset, None, &entries);
        let (_, closure) = walk_single_tree_page(RawStoreTreeKind::Ref, &root);
        let mut anchor = committed_anchor(9);
        anchor.ref_root_offset = root_offset;
        anchor.ref_root_digest = closure.root_digest();
        let relation = RawStoreRefRelationClosure {
            store_id: anchor.store_id,
            anchor_generation: anchor.anchor_generation,
            committed_capacity_bytes: CAPACITY,
            object_root: RawStoreRootPair {
                offset: anchor.object_root_offset,
                digest: anchor.object_root_digest,
            },
            ref_root: RawStoreRootPair {
                offset: root_offset,
                digest: closure.root_digest(),
            },
            business_ref_count: 1,
            object_claim_count: 1,
            logical_charged_bytes: 2 * RAW_STORE_PAGE_BYTES as u64,
        };
        let intent = RawStoreRefCasIntent::new(
            anchor.store_id,
            domain,
            1,
            ref_key,
            current_object,
            9,
            desired_object,
        )
        .unwrap();
        let mut path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut verifier =
            RawStoreRefCasVerifier::new(anchor, Some(closure), relation, intent, &mut path_scratch)
                .unwrap();
        assert_eq!(
            verifier.next_request().unwrap().unwrap().offset(),
            root_offset
        );
        verifier.consume(&root).unwrap();
        let path = match verifier.finish().unwrap() {
            RawStoreRefCasMatch::Ready(path) => path,
            _ => panic!("exact current value must match"),
        };
        assert_eq!(path.page_count(), 1);
        assert_eq!(path.target_entry_index(), 0);
        assert!(path.replaces_existing());
        assert_eq!(path.proposed_anchor_generation(), 10);
        let desired_claim = RawStoreWalkedRefEntry {
            root: relation.ref_root(),
            domain_id: domain.claim_tree_domain_raw(),
            ref_key: desired_object,
            object_id: desired_object,
            ref_sequence: 1,
        };
        let desired_entry = RawStoreWalkedObjectEntry {
            root: relation.object_root(),
            object_id: desired_object,
            header_offset: RAW_STORE_ARENA_OFFSET + 20 * RAW_STORE_PAGE_BYTES as u64,
            payload_bytes: 0,
            record_pages: 2,
            header_digest: [0x51; 32],
        };
        let wrong_claim = RawStoreWalkedRefEntry {
            domain_id: RawStoreDomainId::new(8).unwrap().claim_tree_domain_raw(),
            ..desired_claim
        };
        assert!(matches!(
            path.authorize_desired(Some(wrong_claim), Some(desired_entry)),
            Err(RawStoreFormatError::InvalidEntryValue)
        ));

        let mut authorized_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut verifier = RawStoreRefCasVerifier::new(
            anchor,
            Some(closure),
            relation,
            intent,
            &mut authorized_scratch,
        )
        .unwrap();
        verifier.consume(&root).unwrap();
        let path = match verifier.finish().unwrap() {
            RawStoreRefCasMatch::Ready(path) => path,
            _ => unreachable!(),
        };
        let authorized = path
            .authorize_desired(Some(desired_claim), Some(desired_entry))
            .unwrap();
        assert_eq!(authorized.new_ref_sequence(), 10);
        let replacement_shape = authorized.plan_shape().unwrap();
        assert_eq!(replacement_shape.authored_page_count(), 1);
        assert_eq!(replacement_shape.level_output_page_count(0), 1);
        assert_eq!(replacement_shape.proposed_root_level(), Some(0));
        assert_eq!(
            replacement_shape.root_disposition(),
            RawStoreRefCowRootDisposition::Replaced
        );
        assert!(replacement_shape
            .begin_left_boundary_verification()
            .unwrap()
            .is_none());

        let conflict_intent = RawStoreRefCasIntent::new(
            anchor.store_id,
            domain,
            2,
            ref_key,
            [0x32; 32],
            9,
            desired_object,
        )
        .unwrap();
        let mut conflict_scratch = [[0xa5u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut conflict = RawStoreRefCasVerifier::new(
            anchor,
            Some(closure),
            relation,
            conflict_intent,
            &mut conflict_scratch,
        )
        .unwrap();
        conflict.consume(&root).unwrap();
        assert!(matches!(
            conflict.finish().unwrap(),
            RawStoreRefCasMatch::Conflict
        ));
        assert!(conflict_scratch
            .iter()
            .all(|page| *page == [0; RAW_STORE_PAGE_BYTES]));

        let missing_intent = RawStoreRefCasIntent::new(
            anchor.store_id,
            domain,
            3,
            [0x22; 32],
            current_object,
            9,
            desired_object,
        )
        .unwrap();
        let mut missing_scratch = [[0xa5u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut missing = RawStoreRefCasVerifier::new(
            anchor,
            Some(closure),
            relation,
            missing_intent,
            &mut missing_scratch,
        )
        .unwrap();
        missing.consume(&root).unwrap();
        assert!(matches!(
            missing.finish().unwrap(),
            RawStoreRefCasMatch::NotFound
        ));
        assert!(missing_scratch
            .iter()
            .all(|page| *page == [0; RAW_STORE_PAGE_BYTES]));

        let tombstone_intent = RawStoreRefCasIntent::new(
            anchor.store_id,
            domain,
            4,
            ref_key,
            current_object,
            9,
            [0; 32],
        )
        .unwrap();
        let mut tombstone_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut tombstone = RawStoreRefCasVerifier::new(
            anchor,
            Some(closure),
            relation,
            tombstone_intent,
            &mut tombstone_scratch,
        )
        .unwrap();
        tombstone.consume(&root).unwrap();
        let tombstone_path = match tombstone.finish().unwrap() {
            RawStoreRefCasMatch::Ready(path) => path,
            _ => unreachable!(),
        };
        assert!(tombstone_path.deletes_existing());
        let tombstone_shape = tombstone_path
            .authorize_desired(None, None)
            .unwrap()
            .plan_shape()
            .unwrap();
        assert_eq!(tombstone_shape.authored_page_count(), 1);
        assert_eq!(tombstone_shape.level_output_page_count(0), 1);
        assert_eq!(
            tombstone_shape.root_disposition(),
            RawStoreRefCowRootDisposition::Replaced
        );

        let mut empty_anchor = formatter_anchor();
        empty_anchor.session_state = RawStoreSessionState::Open;
        empty_anchor.anchor_generation = 2;
        let create_intent = RawStoreRefCasIntent::new(
            empty_anchor.store_id,
            domain,
            5,
            ref_key,
            [0; 32],
            0,
            desired_object,
        )
        .unwrap();
        let mut ledger = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let admitted = admitted_for_receipt_layout(empty_anchor, &mut ledger, None);
        let mut empty_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let create = admitted
            .begin_ref_cas_match(create_intent, &mut empty_scratch)
            .unwrap()
            .finish()
            .unwrap();
        let create_path = match create {
            RawStoreRefCasMatch::Ready(path) => path,
            _ => unreachable!(),
        };
        assert_eq!(create_path.page_count(), 0);
        assert!(!create_path.replaces_existing());
        assert_eq!(create_path.proposed_anchor_generation(), 3);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn ref_cow_shape_splits_full_leaf_and_collapses_unary_root() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let domain = RawStoreDomainId::new(7).unwrap();
        let object_root = RawStoreRootPair {
            offset: RAW_STORE_ARENA_OFFSET + 100 * RAW_STORE_PAGE_BYTES as u64,
            digest: [0x71; 32],
        };

        let full_offset = RAW_STORE_ARENA_OFFSET + 10 * RAW_STORE_PAGE_BYTES as u64;
        let mut full_entries = [0u8; RAW_STORE_REF_LEAF_MAX_ENTRIES * 80];
        for index in 0..RAW_STORE_REF_LEAF_MAX_ENTRIES {
            let key = [(index + 1) as u8; 32];
            full_entries[index * 80..(index + 1) * 80].copy_from_slice(&ref_entry(
                domain.raw(),
                key,
                [0x31; 32],
                1,
            ));
        }
        let full_leaf = tree_page_at(RawStoreTreeKind::Ref, 0, full_offset, None, &full_entries);
        let (_, full_closure) = walk_single_tree_page(RawStoreTreeKind::Ref, &full_leaf);
        let mut full_anchor = committed_anchor(9);
        full_anchor.object_root_offset = object_root.offset();
        full_anchor.object_root_digest = object_root.digest();
        full_anchor.ref_root_offset = full_offset;
        full_anchor.ref_root_digest = full_closure.root_digest();
        let full_relation = RawStoreRefRelationClosure {
            store_id: full_anchor.store_id,
            anchor_generation: 9,
            committed_capacity_bytes: CAPACITY,
            object_root,
            ref_root: RawStoreRootPair {
                offset: full_offset,
                digest: full_closure.root_digest(),
            },
            business_ref_count: RAW_STORE_REF_LEAF_MAX_ENTRIES as u64,
            object_claim_count: 1,
            logical_charged_bytes: 2 * RAW_STORE_PAGE_BYTES as u64,
        };
        let desired = [0x81; 32];
        let insert_intent = RawStoreRefCasIntent::new(
            full_anchor.store_id,
            domain,
            1,
            [0xff; 32],
            [0; 32],
            0,
            desired,
        )
        .unwrap();
        let mut insert_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut insert = RawStoreRefCasVerifier::new(
            full_anchor,
            Some(full_closure),
            full_relation,
            insert_intent,
            &mut insert_scratch,
        )
        .unwrap();
        insert.consume(&full_leaf).unwrap();
        let insert_path = match insert.finish().unwrap() {
            RawStoreRefCasMatch::Ready(path) => path,
            _ => unreachable!(),
        };
        let desired_claim = RawStoreWalkedRefEntry {
            root: full_relation.ref_root(),
            domain_id: domain.claim_tree_domain_raw(),
            ref_key: desired,
            object_id: desired,
            ref_sequence: 1,
        };
        let desired_entry = RawStoreWalkedObjectEntry {
            root: object_root,
            object_id: desired,
            header_offset: object_root.offset() + RAW_STORE_PAGE_BYTES as u64,
            payload_bytes: 0,
            record_pages: 2,
            header_digest: [0x72; 32],
        };
        let split = insert_path
            .authorize_desired(Some(desired_claim), Some(desired_entry))
            .unwrap()
            .plan_shape()
            .unwrap();
        assert_eq!(split.level_output_page_count(0), 2);
        assert_eq!(split.authored_page_count(), 3);
        assert_eq!(split.proposed_root_level(), Some(1));
        assert_eq!(
            split.root_disposition(),
            RawStoreRefCowRootDisposition::Split
        );
        let receipt_path = RawStoreReceiptCowPath {
            fresh: RawStoreFreshMutation {
                store_id: full_anchor.store_id,
                anchor_generation: full_anchor.anchor_generation,
                committed_capacity_bytes: full_anchor.committed_capacity_bytes,
                receipt_root: RawStoreRootPair::EMPTY,
                intent: insert_intent.mutation_intent(),
            },
            pages: &[],
            target_entry_index: 0,
            replaces_existing: false,
        };
        let receipt_shape = receipt_path
            .plan_terminal(RawStoreMutationTerminal::RefCompareExchange)
            .unwrap();
        let mut split_ledger = [RawStoreSegmentPageLedger::EMPTY; 15];
        let split_admitted =
            admitted_for_ref_layout(full_anchor, &mut split_ledger, None, Some(full_closure));
        let mut split_receipt_scratch =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let split_receipt = split_admitted
            .layout_receipt_cow(receipt_shape, &mut split_receipt_scratch)
            .unwrap();
        let mut split_ref_scratch =
            [RawStoreRefAuthoringPage::EMPTY; RAW_STORE_REF_COW_MAX_AUTHORED_PAGES];
        let split_layout = split_admitted
            .layout_ref_cow_after_receipt(&split_receipt, split, None, &mut split_ref_scratch)
            .unwrap();
        assert_eq!(split_layout.page_count(), 3);
        assert_eq!(split_layout.tree_closure().unwrap().page_count(), 3);
        assert_eq!(split_layout.tree_closure().unwrap().leaf_count(), 2);
        let mut split_pages = [[0u8; RAW_STORE_PAGE_BYTES]; 3];
        let split_left = split_layout.render_page(0, &mut split_pages[0]).unwrap();
        let split_right = split_layout.render_page(1, &mut split_pages[1]).unwrap();
        let split_root = split_layout.render_page(2, &mut split_pages[2]).unwrap();
        let split_left_view = RawStoreTreePageView::parse(&split_pages[0], CAPACITY).unwrap();
        let split_right_view = RawStoreTreePageView::parse(&split_pages[1], CAPACITY).unwrap();
        let split_root_view = RawStoreTreePageView::parse(&split_pages[2], CAPACITY).unwrap();
        assert_eq!(
            (split_left_view.level(), split_left_view.entry_count()),
            (0, 25)
        );
        assert_eq!(
            (split_right_view.level(), split_right_view.entry_count()),
            (0, 25)
        );
        assert_eq!(
            (split_root_view.level(), split_root_view.entry_count()),
            (1, 2)
        );
        assert_eq!(read_u64(split_root_view.entry(0), 40), split_left.offset());
        assert_eq!(read_u64(split_root_view.entry(1), 40), split_right.offset());
        assert_eq!(split_layout.ref_root().offset(), split_root.offset());
        assert_eq!(read_array(split_right_view.entry(24), 8), [0xff; 32]);

        let business_object = [0x41; 32];
        let business_key = [0x21; 32];
        let claim = ref_entry(
            domain.claim_tree_domain_raw(),
            business_object,
            business_object,
            1,
        );
        let left_offset = RAW_STORE_ARENA_OFFSET + 20 * RAW_STORE_PAGE_BYTES as u64;
        let right_offset = left_offset + RAW_STORE_PAGE_BYTES as u64;
        let root_offset = right_offset + RAW_STORE_PAGE_BYTES as u64;
        let business = ref_entry(domain.raw(), business_key, business_object, 9);
        let left = tree_page_at(RawStoreTreeKind::Ref, 0, left_offset, None, &business);
        let right = tree_page_at(RawStoreTreeKind::Ref, 0, right_offset, None, &claim);
        let mut root_entries = [0u8; 160];
        root_entries[..80].copy_from_slice(&internal_entry(
            &business[..40],
            left_offset,
            read_array(&left, RAW_STORE_PAGE_DIGEST_OFFSET),
        ));
        root_entries[80..].copy_from_slice(&internal_entry(
            &claim[..40],
            right_offset,
            read_array(&right, RAW_STORE_PAGE_DIGEST_OFFSET),
        ));
        let root = tree_page_at(RawStoreTreeKind::Ref, 1, root_offset, None, &root_entries);
        let mut walk = Box::new(RawStoreTreeClosureVerifier::new());
        walk.begin(
            RawStoreTreeKind::Ref,
            root_offset,
            read_array(&root, RAW_STORE_PAGE_DIGEST_OFFSET),
            CAPACITY,
        )
        .unwrap();
        walk.consume(&root).unwrap();
        walk.consume(&left).unwrap();
        walk.consume(&right).unwrap();
        let collapse_closure = walk.finish().unwrap();
        let mut collapse_anchor = committed_anchor(9);
        collapse_anchor.object_root_offset = object_root.offset();
        collapse_anchor.object_root_digest = object_root.digest();
        collapse_anchor.ref_root_offset = root_offset;
        collapse_anchor.ref_root_digest = collapse_closure.root_digest();
        let collapse_relation = RawStoreRefRelationClosure {
            store_id: collapse_anchor.store_id,
            anchor_generation: 9,
            committed_capacity_bytes: CAPACITY,
            object_root,
            ref_root: RawStoreRootPair {
                offset: root_offset,
                digest: collapse_closure.root_digest(),
            },
            business_ref_count: 1,
            object_claim_count: 1,
            logical_charged_bytes: 2 * RAW_STORE_PAGE_BYTES as u64,
        };
        let delete_intent = RawStoreRefCasIntent::new(
            collapse_anchor.store_id,
            domain,
            2,
            business_key,
            business_object,
            9,
            [0; 32],
        )
        .unwrap();
        let mut delete_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut delete = RawStoreRefCasVerifier::new(
            collapse_anchor,
            Some(collapse_closure),
            collapse_relation,
            delete_intent,
            &mut delete_scratch,
        )
        .unwrap();
        delete.consume(&root).unwrap();
        delete.consume(&left).unwrap();
        let delete_path = match delete.finish().unwrap() {
            RawStoreRefCasMatch::Ready(path) => path,
            _ => unreachable!(),
        };
        let collapsed = delete_path
            .authorize_desired(None, None)
            .unwrap()
            .plan_shape()
            .unwrap();
        assert_eq!(collapsed.level_output_page_count(0), 0);
        assert_eq!(collapsed.level_output_page_count(1), 0);
        assert_eq!(collapsed.authored_page_count(), 0);
        assert_eq!(collapsed.proposed_root_level(), Some(0));
        assert_eq!(
            collapsed.root_disposition(),
            RawStoreRefCowRootDisposition::Collapsed
        );
        let mut boundary = collapsed
            .begin_left_boundary_verification()
            .unwrap()
            .expect("removing the global-left leaf needs the untouched sibling minimum");
        assert_eq!(
            boundary.next_request().unwrap().unwrap().offset(),
            right_offset
        );
        assert_eq!(
            boundary.consume(&left),
            Err(RawStoreFormatError::TreeLookupOutOfOrder)
        );
        let fact = boundary
            .consume(&right)
            .unwrap()
            .expect("the sibling is already a leaf");
        assert_eq!(fact.first_key(), claim[..40]);
        assert_eq!(boundary.next_request().unwrap(), None);

        let collapse_receipt_path = RawStoreReceiptCowPath {
            fresh: RawStoreFreshMutation {
                store_id: collapse_anchor.store_id,
                anchor_generation: collapse_anchor.anchor_generation,
                committed_capacity_bytes: collapse_anchor.committed_capacity_bytes,
                receipt_root: RawStoreRootPair::EMPTY,
                intent: delete_intent.mutation_intent(),
            },
            pages: &[],
            target_entry_index: 0,
            replaces_existing: false,
        };
        let collapse_receipt_shape = collapse_receipt_path
            .plan_terminal(RawStoreMutationTerminal::RefCompareExchange)
            .unwrap();
        let mut collapse_ledger = [RawStoreSegmentPageLedger::EMPTY; 15];
        let collapse_admitted = admitted_for_ref_layout(
            collapse_anchor,
            &mut collapse_ledger,
            None,
            Some(collapse_closure),
        );
        let mut collapse_receipt_scratch =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let collapse_receipt = collapse_admitted
            .layout_receipt_cow(collapse_receipt_shape, &mut collapse_receipt_scratch)
            .unwrap();
        let mut collapse_ref_scratch =
            [RawStoreRefAuthoringPage::EMPTY; RAW_STORE_REF_COW_MAX_AUTHORED_PAGES];
        let collapse_layout = collapse_admitted
            .layout_ref_cow_after_receipt(
                &collapse_receipt,
                collapsed,
                Some(fact),
                &mut collapse_ref_scratch,
            )
            .unwrap();
        assert_eq!(collapse_layout.page_count(), 0);
        assert_eq!(collapse_layout.ref_root().offset(), right_offset);
        assert_eq!(
            collapse_layout.ref_root().digest(),
            read_array(&right, RAW_STORE_PAGE_DIGEST_OFFSET)
        );
        let collapse_result = collapse_layout.tree_closure().unwrap();
        assert_eq!(
            (collapse_result.page_count(), collapse_result.leaf_count()),
            (1, 1)
        );
        assert_eq!(collapse_result.first_key(), claim[..40]);
        assert_eq!(collapse_result.last_key(), claim[..40]);
        assert_eq!(
            collapse_layout.next_allocation_cursor(),
            collapse_receipt.next_allocation_cursor()
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn domain_charge_scans_only_exact_claim_range_and_binds_every_object() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let root_offset = RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64;
        let left_internal_offset = root_offset + RAW_STORE_PAGE_BYTES as u64;
        let right_internal_offset = left_internal_offset + RAW_STORE_PAGE_BYTES as u64;
        let first_offset = right_internal_offset + RAW_STORE_PAGE_BYTES as u64;
        let second_offset = first_offset + RAW_STORE_PAGE_BYTES as u64;
        let third_offset = second_offset + RAW_STORE_PAGE_BYTES as u64;
        let domain = RawStoreDomainId::new(7).unwrap();
        let other_domain = RawStoreDomainId::new(8).unwrap();
        let first_object = [0x11; 32];
        let second_object = [0x22; 32];
        let third_object = [0x33; 32];
        let business = ref_entry(1, [0x01; 32], first_object, 4);
        let first_claim = ref_entry(
            domain.claim_tree_domain_raw(),
            first_object,
            first_object,
            1,
        );
        let second_claim = ref_entry(
            domain.claim_tree_domain_raw(),
            second_object,
            second_object,
            1,
        );
        let third_claim = ref_entry(
            other_domain.claim_tree_domain_raw(),
            third_object,
            third_object,
            1,
        );

        let third = tree_page_at(RawStoreTreeKind::Ref, 0, third_offset, None, &third_claim);
        let third_digest = read_array(&third, RAW_STORE_PAGE_DIGEST_OFFSET);
        let second = tree_page_at(RawStoreTreeKind::Ref, 0, second_offset, None, &second_claim);
        let second_digest = read_array(&second, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut first_entries = [0u8; 160];
        first_entries[..80].copy_from_slice(&business);
        first_entries[80..].copy_from_slice(&first_claim);
        let first = tree_page_at(RawStoreTreeKind::Ref, 0, first_offset, None, &first_entries);
        let first_digest = read_array(&first, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut left_entries = [0u8; 160];
        left_entries[..80].copy_from_slice(&internal_entry(
            &first_claim[..40],
            first_offset,
            first_digest,
        ));
        left_entries[80..].copy_from_slice(&internal_entry(
            &second_claim[..40],
            second_offset,
            second_digest,
        ));
        let left_internal = tree_page_at(
            RawStoreTreeKind::Ref,
            1,
            left_internal_offset,
            None,
            &left_entries,
        );
        let left_internal_digest = read_array(&left_internal, RAW_STORE_PAGE_DIGEST_OFFSET);
        let right_entry = internal_entry(&third_claim[..40], third_offset, third_digest);
        let right_internal = tree_page_at(
            RawStoreTreeKind::Ref,
            1,
            right_internal_offset,
            None,
            &right_entry,
        );
        let right_internal_digest = read_array(&right_internal, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut root_entries = [0u8; 160];
        root_entries[..80].copy_from_slice(&internal_entry(
            &second_claim[..40],
            left_internal_offset,
            left_internal_digest,
        ));
        root_entries[80..].copy_from_slice(&internal_entry(
            &third_claim[..40],
            right_internal_offset,
            right_internal_digest,
        ));
        let root = tree_page_at(RawStoreTreeKind::Ref, 2, root_offset, None, &root_entries);
        let root_digest = read_array(&root, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut walk = Box::new(RawStoreTreeClosureVerifier::new());
        walk.begin(RawStoreTreeKind::Ref, root_offset, root_digest, CAPACITY)
            .unwrap();
        walk.consume(&root).unwrap();
        walk.consume(&left_internal).unwrap();
        walk.consume(&first).unwrap();
        walk.consume(&second).unwrap();
        walk.consume(&right_internal).unwrap();
        walk.consume(&third).unwrap();
        let ref_closure = walk.finish().unwrap();

        let object_root = RawStoreRootPair {
            offset: third_offset + RAW_STORE_PAGE_BYTES as u64,
            digest: [0x71; 32],
        };
        let relation = RawStoreRefRelationClosure {
            store_id: [0x72; 32],
            anchor_generation: 12,
            committed_capacity_bytes: CAPACITY,
            object_root,
            ref_root: RawStoreRootPair {
                offset: root_offset,
                digest: root_digest,
            },
            business_ref_count: 1,
            object_claim_count: 3,
            logical_charged_bytes: 7 * RAW_STORE_PAGE_BYTES as u64,
        };
        let business_domain = RawStoreDomainId::new(1).unwrap();
        let mut referenced = RawStoreObjectReferenceVerifier::new(
            relation,
            business_domain,
            first_object,
            Some(ref_closure),
        )
        .unwrap();
        assert_eq!(
            referenced.finish(),
            Err(RawStoreFormatError::IncompletePhysicalPageClaims)
        );
        assert!(matches!(
            referenced.consume(&first),
            Err(RawStoreFormatError::TreeLookupOutOfOrder)
        ));
        referenced.consume(&root).unwrap();
        referenced.consume(&left_internal).unwrap();
        referenced.consume(&first).unwrap();
        assert_eq!(referenced.next_request().unwrap(), None);
        let referenced = referenced.finish().unwrap();
        assert_eq!(referenced.store_id(), relation.store_id());
        assert_eq!(referenced.anchor_generation(), relation.anchor_generation());
        assert_eq!(referenced.object_root(), relation.object_root());
        assert_eq!(referenced.ref_root(), relation.ref_root());
        assert_eq!(referenced.domain(), business_domain);
        assert_eq!(referenced.object_id(), first_object);
        assert_eq!(referenced.observed_business_refs(), 1);
        assert_ne!(referenced.business_ref_set_digest(), [0; 32]);
        assert!(referenced.referenced());

        let absent_object = [0x44; 32];
        let mut unreferenced = RawStoreObjectReferenceVerifier::new(
            relation,
            business_domain,
            absent_object,
            Some(ref_closure),
        )
        .unwrap();
        unreferenced.consume(&root).unwrap();
        unreferenced.consume(&left_internal).unwrap();
        unreferenced.consume(&first).unwrap();
        let unreferenced = unreferenced.finish().unwrap();
        assert_eq!(unreferenced.object_id(), absent_object);
        assert_eq!(unreferenced.observed_business_refs(), 1);
        assert!(!unreferenced.referenced());
        assert_ne!(
            unreferenced.business_ref_set_digest(),
            referenced.business_ref_set_digest()
        );
        let first_object_entry = RawStoreWalkedObjectEntry {
            root: object_root,
            object_id: first_object,
            header_offset: object_root.offset() + RAW_STORE_PAGE_BYTES as u64,
            payload_bytes: 0,
            record_pages: 2,
            header_digest: [0x73; 32],
        };
        let second_object_entry = RawStoreWalkedObjectEntry {
            root: object_root,
            object_id: second_object,
            header_offset: object_root.offset() + 3 * RAW_STORE_PAGE_BYTES as u64,
            payload_bytes: 4097,
            record_pages: 3,
            header_digest: [0x74; 32],
        };

        let mut verifier =
            RawStoreDomainChargeVerifier::new(relation, domain, Some(ref_closure)).unwrap();
        let root_request = verifier.next_request().unwrap().unwrap();
        assert_eq!(root_request.offset(), root_offset);
        assert!(matches!(
            verifier.consume(&first),
            Err(RawStoreFormatError::TreeLookupOutOfOrder)
        ));
        assert_eq!(verifier.next_request().unwrap(), Some(root_request));
        assert!(verifier.consume(&root).unwrap().is_none());
        assert!(verifier.consume(&left_internal).unwrap().is_none());

        let first_leaf = verifier.consume(&first).unwrap().unwrap();
        assert_eq!(first_leaf.entry_count(), 1);
        let observed_first_claim = first_leaf.entry(0).unwrap();
        assert_eq!(observed_first_claim.object_id(), first_object);
        let wrong_object_root = RawStoreWalkedObjectEntry {
            root: RawStoreRootPair {
                offset: object_root.offset(),
                digest: [0x75; 32],
            },
            ..first_object_entry
        };
        assert_eq!(
            verifier.observe_claim_object(observed_first_claim, wrong_object_root),
            Err(RawStoreFormatError::InvalidEntryValue)
        );
        verifier
            .observe_claim_object(observed_first_claim, first_object_entry)
            .unwrap();

        assert_eq!(
            verifier.next_request().unwrap().unwrap().offset(),
            left_internal_offset
        );
        assert!(matches!(
            verifier.consume(&second),
            Err(RawStoreFormatError::TreeLookupOutOfOrder)
        ));
        assert!(verifier.consume(&left_internal).unwrap().is_none());
        let second_leaf = verifier.consume(&second).unwrap().unwrap();
        assert_eq!(second_leaf.entry_count(), 1);
        let observed_second_claim = second_leaf.entry(0).unwrap();
        verifier
            .observe_claim_object(observed_second_claim, second_object_entry)
            .unwrap();
        assert!(verifier.consume(&left_internal).unwrap().is_none());
        assert_eq!(verifier.next_request().unwrap(), Some(root_request));
        assert!(verifier.consume(&root).unwrap().is_none());
        assert!(verifier.consume(&right_internal).unwrap().is_none());
        assert!(verifier.consume(&third).unwrap().is_none());
        assert_eq!(verifier.next_request().unwrap(), None);
        let charge = verifier.finish().unwrap();
        assert_eq!(charge.store_id(), relation.store_id());
        assert_eq!(charge.anchor_generation(), 12);
        assert_eq!(charge.committed_capacity_bytes(), CAPACITY);
        assert_eq!(charge.object_root(), object_root);
        assert_eq!(charge.ref_root(), relation.ref_root());
        assert_eq!(charge.domain(), domain);
        assert_eq!(charge.claim_count(), 2);
        assert_ne!(charge.claim_set_digest(), [0; 32]);
        assert_eq!(
            charge.logical_charged_bytes(),
            5 * RAW_STORE_PAGE_BYTES as u64
        );

        let mut skipped =
            RawStoreDomainChargeVerifier::new(relation, domain, Some(ref_closure)).unwrap();
        skipped.consume(&root).unwrap();
        skipped.consume(&left_internal).unwrap();
        let leaf = skipped.consume(&first).unwrap().unwrap();
        skipped
            .observe_claim_object(leaf.entry(0).unwrap(), first_object_entry)
            .unwrap();
        skipped.consume(&left_internal).unwrap();
        skipped.consume(&second).unwrap();
        skipped.consume(&left_internal).unwrap();
        skipped.consume(&root).unwrap();
        skipped.consume(&right_internal).unwrap();
        skipped.consume(&third).unwrap();
        assert_eq!(
            skipped.finish(),
            Err(RawStoreFormatError::IncompletePhysicalPageClaims)
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_release_authority_binds_claim_absence_object_and_charge() {
        const SEGMENTS: usize = 15;
        let domain = RawStoreDomainId::new(7).unwrap();
        let target = [0x31; 32];
        let other = [0x41; 32];
        let ref_offset = RAW_STORE_ARENA_OFFSET + 4 * RAW_STORE_PAGE_BYTES as u64;
        let business = ref_entry(domain.raw(), [0x11; 32], other, 9);
        let target_claim = ref_entry(domain.claim_tree_domain_raw(), target, target, 1);
        let other_claim = ref_entry(domain.claim_tree_domain_raw(), other, other, 1);
        let mut entries = [0u8; 240];
        entries[..80].copy_from_slice(&business);
        entries[80..160].copy_from_slice(&target_claim);
        entries[160..].copy_from_slice(&other_claim);
        let ref_page = tree_page_at(RawStoreTreeKind::Ref, 0, ref_offset, None, &entries);
        let (_, ref_closure) = walk_single_tree_page(RawStoreTreeKind::Ref, &ref_page);
        let mut anchor = committed_anchor(9);
        anchor.ref_root_offset = ref_offset;
        anchor.ref_root_digest = ref_closure.root_digest();
        anchor.allocation_cursor = ref_offset + RAW_STORE_PAGE_BYTES as u64;
        let mut ledger = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mut admitted = admitted_for_ref_layout(anchor, &mut ledger, None, Some(ref_closure));
        admitted.physical.expected_current_ref_entries = 3;
        admitted.physical.observed_current_ref_bindings = 3;
        admitted.physical.observed_current_business_refs = 1;
        admitted.physical.observed_current_object_claims = 2;
        admitted.physical.logical_claimed_bytes = 4 * RAW_STORE_PAGE_BYTES as u64;
        admitted.physical.current_ref_bindings_closed = true;

        let intent = RawStoreObjectReleaseIntent::new(anchor.store_id, domain, 1, target).unwrap();
        assert_eq!(
            intent.mutation_intent().operation(),
            RawStoreTransactionOperation::ObjectRelease
        );
        let mut path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut claim_match = admitted
            .begin_object_release_claim_match(intent, &mut path_scratch)
            .unwrap();
        claim_match.consume(&ref_page).unwrap();
        let path = match claim_match.finish().unwrap() {
            RawStoreObjectReleaseClaimMatch::Ready(path) => path,
            RawStoreObjectReleaseClaimMatch::NotFound => unreachable!(),
        };
        assert_eq!(path.page_count(), 1);
        assert_eq!(path.target_entry_index(), 1);
        assert_eq!(path.claim().object_id(), target);

        let relation = path.relation();
        let target_object = RawStoreWalkedObjectEntry {
            root: relation.object_root(),
            object_id: target,
            header_offset: RAW_STORE_ARENA_OFFSET + 20 * RAW_STORE_PAGE_BYTES as u64,
            payload_bytes: 0,
            record_pages: 2,
            header_digest: [0x51; 32],
        };
        let other_object = RawStoreWalkedObjectEntry {
            root: relation.object_root(),
            object_id: other,
            header_offset: RAW_STORE_ARENA_OFFSET + 22 * RAW_STORE_PAGE_BYTES as u64,
            payload_bytes: 0,
            record_pages: 2,
            header_digest: [0x52; 32],
        };
        let mut references =
            RawStoreObjectReferenceVerifier::new(relation, domain, target, Some(ref_closure))
                .unwrap();
        references.consume(&ref_page).unwrap();
        let references = references.finish().unwrap();
        assert_eq!(references.observed_business_refs(), 1);
        assert!(!references.referenced());

        let mut charge =
            RawStoreDomainChargeVerifier::new(relation, domain, Some(ref_closure)).unwrap();
        let claims = charge.consume(&ref_page).unwrap().unwrap();
        assert_eq!(claims.entry_count(), 2);
        charge
            .observe_claim_object(claims.entry(0).unwrap(), target_object)
            .unwrap();
        charge
            .observe_claim_object(claims.entry(1).unwrap(), other_object)
            .unwrap();
        let charge = charge.finish().unwrap();
        let authorized = path.authorize(target_object, references, charge).unwrap();
        assert_eq!(authorized.intent(), intent);
        assert_eq!(authorized.object(), target_object);
        assert_eq!(authorized.record_charge(), 2 * RAW_STORE_PAGE_BYTES as u64);
        assert_eq!(
            authorized.new_domain_charged_bytes(),
            2 * RAW_STORE_PAGE_BYTES as u64
        );
        assert_eq!(
            authorized.new_global_charged_bytes(),
            2 * RAW_STORE_PAGE_BYTES as u64
        );

        let missing = [0x55; 32];
        let missing_intent =
            RawStoreObjectReleaseIntent::new(anchor.store_id, domain, 2, missing).unwrap();
        let mut missing_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut missing_match = admitted
            .begin_object_release_claim_match(missing_intent, &mut missing_scratch)
            .unwrap();
        missing_match.consume(&ref_page).unwrap();
        assert!(matches!(
            missing_match.finish().unwrap(),
            RawStoreObjectReleaseClaimMatch::NotFound
        ));
        assert!(missing_scratch
            .iter()
            .all(|page| *page == [0; RAW_STORE_PAGE_BYTES]));

        let mut conflicting =
            RawStoreObjectReferenceVerifier::new(relation, domain, other, Some(ref_closure))
                .unwrap();
        conflicting.consume(&ref_page).unwrap();
        assert!(conflicting.finish().unwrap().referenced());

        let ref_shape = authorized.plan_shape().unwrap();
        assert_eq!(ref_shape.authored_page_count(), 1);
        assert_eq!(
            ref_shape.root_disposition(),
            RawStoreRefCowRootDisposition::Replaced
        );
        let receipt_shape = RawStoreReceiptCowPath {
            fresh: RawStoreFreshMutation {
                store_id: anchor.store_id,
                anchor_generation: anchor.anchor_generation,
                committed_capacity_bytes: anchor.committed_capacity_bytes,
                receipt_root: RawStoreRootPair::EMPTY,
                intent: intent.mutation_intent(),
            },
            pages: &[],
            target_entry_index: 0,
            replaces_existing: false,
        }
        .plan_terminal(RawStoreMutationTerminal::ObjectRelease {
            domain_charged_bytes: 2 * RAW_STORE_PAGE_BYTES as u64,
        })
        .unwrap();
        let old_ref_page_index = raw_store_segment_data_page_index(ref_offset).unwrap() - 1;
        admitted.physical.segments[0].claims[old_ref_page_index] =
            RAW_STORE_PAGE_ROLE_REF_TREE | RAW_STORE_PAGE_CLAIM_CURRENT | RAW_STORE_PAGE_CLAIM_BASE;
        admitted.physical.last_ref_key = ref_closure.last_key();
        admitted.physical.has_ref_key = true;
        let mut receipt_scratch =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let receipt = admitted
            .layout_receipt_cow(receipt_shape, &mut receipt_scratch)
            .unwrap();
        let mut ref_scratch =
            [RawStoreRefAuthoringPage::EMPTY; RAW_STORE_REF_COW_MAX_AUTHORED_PAGES];
        let layout = admitted
            .layout_ref_cow_after_receipt(&receipt, ref_shape, None, &mut ref_scratch)
            .unwrap();
        assert_eq!(layout.page_count(), 1);
        let mut rendered_ref = [0u8; RAW_STORE_PAGE_BYTES];
        layout.render_page(0, &mut rendered_ref).unwrap();
        let ref_view =
            RawStoreTreePageView::parse(&rendered_ref, anchor.committed_capacity_bytes).unwrap();
        assert_eq!(ref_view.entry_count(), 2);
        assert_eq!(ref_view.entry(0), business);
        assert_eq!(ref_view.entry(1), other_claim);

        let wrong_receipt_shape = RawStoreReceiptCowPath {
            fresh: RawStoreFreshMutation {
                store_id: anchor.store_id,
                anchor_generation: anchor.anchor_generation,
                committed_capacity_bytes: anchor.committed_capacity_bytes,
                receipt_root: RawStoreRootPair::EMPTY,
                intent: intent.mutation_intent(),
            },
            pages: &[],
            target_entry_index: 0,
            replaces_existing: false,
        }
        .plan_terminal(RawStoreMutationTerminal::ObjectRelease {
            domain_charged_bytes: 0,
        })
        .unwrap();
        let mut wrong_receipt_scratch =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let wrong_receipt = admitted
            .layout_receipt_cow(wrong_receipt_shape, &mut wrong_receipt_scratch)
            .unwrap();
        let mut rejected_allocation = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        assert!(matches!(
            build_raw_store_ref_mutation_plan(
                &admitted,
                &wrong_receipt,
                &layout,
                &mut rejected_allocation,
            ),
            Err(RawStoreFormatError::InvalidAnchorBinding)
        ));
        assert_eq!(
            rejected_allocation,
            [RawStoreAllocationAuthoringPage::EMPTY; 1]
        );

        let old_object_root = raw_store_anchor_root(anchor, RawStoreTreeKind::Object);
        let mut allocation = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        let plan = admitted
            .plan_ref_mutation(receipt, layout, &mut allocation)
            .unwrap();
        assert_eq!(plan.proposed_anchor().anchor_generation, 10);
        assert_eq!(
            raw_store_anchor_root(plan.proposed_anchor(), RawStoreTreeKind::Object),
            old_object_root
        );
        assert_eq!(plan.write_set_page_count(), 3);
        let mut rendered_transaction = [0u8; RAW_STORE_PAGE_BYTES];
        plan.render_transaction_page(&mut rendered_transaction)
            .unwrap();
        let transaction = RawStoreTransactionPageView::parse(
            &rendered_transaction,
            anchor.committed_capacity_bytes,
        )
        .unwrap();
        assert_eq!(
            transaction.operation(),
            RawStoreTransactionOperation::ObjectRelease
        );
        let mut write_set = RawStoreWriteSetVerifier::new(transaction);
        let mut rendered = [0u8; RAW_STORE_PAGE_BYTES];
        let mut kinds = [RawStorePageKind::ReceiptTree; 3];
        for (ordinal, kind) in kinds.iter_mut().enumerate() {
            let page = plan.render_write_set_page(ordinal, &mut rendered).unwrap();
            *kind = page.kind();
            write_set.observe(page.offset(), page.digest()).unwrap();
        }
        write_set.finish().unwrap();
        assert_eq!(
            kinds,
            [
                RawStorePageKind::ReceiptTree,
                RawStorePageKind::RefTree,
                RawStorePageKind::AllocationTree,
            ]
        );

        let promoted = plan
            .promote_after_durable(&mut [0xa5; RAW_STORE_PAGE_BYTES])
            .unwrap();
        let relation = promoted.ref_relation_closure();
        assert_eq!(relation.business_ref_count(), 1);
        assert_eq!(relation.object_claim_count(), 1);
        assert_eq!(
            relation.logical_charged_bytes(),
            2 * RAW_STORE_PAGE_BYTES as u64
        );
        assert_eq!(
            raw_store_anchor_root(promoted.anchor(), RawStoreTreeKind::Object),
            old_object_root
        );
        assert_eq!(
            promoted.physical.segments[0].claims[old_ref_page_index],
            RAW_STORE_PAGE_ROLE_REF_TREE | RAW_STORE_PAGE_CLAIM_BASE
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn domain_charge_closes_empty_and_nonintersecting_ranges_without_object_facts() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let root_offset = RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64;
        let domain = RawStoreDomainId::new(7).unwrap();
        let claim = ref_entry(domain.claim_tree_domain_raw(), [0x31; 32], [0x31; 32], 1);
        let page = tree_page_at(RawStoreTreeKind::Ref, 0, root_offset, None, &claim);
        let (_, closure) = walk_single_tree_page(RawStoreTreeKind::Ref, &page);
        let relation = RawStoreRefRelationClosure {
            store_id: [0x32; 32],
            anchor_generation: 3,
            committed_capacity_bytes: CAPACITY,
            object_root: RawStoreRootPair {
                offset: root_offset + RAW_STORE_PAGE_BYTES as u64,
                digest: [0x33; 32],
            },
            ref_root: RawStoreRootPair {
                offset: closure.root_offset(),
                digest: closure.root_digest(),
            },
            business_ref_count: 0,
            object_claim_count: 1,
            logical_charged_bytes: 2 * RAW_STORE_PAGE_BYTES as u64,
        };
        let absent_domain = RawStoreDomainId::new(9).unwrap();
        let absent =
            RawStoreDomainChargeVerifier::new(relation, absent_domain, Some(closure)).unwrap();
        assert_eq!(absent.next_request().unwrap(), None);
        let absent_charge = absent.finish().unwrap();
        assert_eq!(absent_charge.claim_count(), 0);
        assert_eq!(absent_charge.logical_charged_bytes(), 0);

        let empty_relation = RawStoreRefRelationClosure {
            store_id: [0x41; 32],
            anchor_generation: 1,
            committed_capacity_bytes: CAPACITY,
            object_root: RawStoreRootPair {
                offset: 0,
                digest: [0; 32],
            },
            ref_root: RawStoreRootPair {
                offset: 0,
                digest: [0; 32],
            },
            business_ref_count: 0,
            object_claim_count: 0,
            logical_charged_bytes: 0,
        };
        let empty = RawStoreDomainChargeVerifier::new(empty_relation, domain, None).unwrap();
        assert_eq!(empty.next_request().unwrap(), None);
        let empty_charge = empty.finish().unwrap();
        assert_eq!(empty_charge.claim_count(), 0);
        assert_eq!(empty_charge.logical_charged_bytes(), 0);
        assert!(matches!(
            RawStoreDomainChargeVerifier::new(empty_relation, domain, Some(closure)),
            Err(RawStoreFormatError::InvalidRoot)
        ));
        let empty_refs =
            RawStoreObjectReferenceVerifier::new(empty_relation, domain, [0x51; 32], None)
                .unwrap()
                .finish()
                .unwrap();
        assert_eq!(empty_refs.observed_business_refs(), 0);
        assert!(!empty_refs.referenced());
        assert!(matches!(
            RawStoreObjectReferenceVerifier::new(empty_relation, domain, [0; 32], None),
            Err(RawStoreFormatError::InvalidEntryValue)
        ));
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn tree_walk_rejects_alias_range_drift_without_leaf_cross_edges() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let root_offset = RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64;
        let leaf_offset = root_offset + 0x1000;
        let leaf_entry = object_entry(1, root_offset + 0x8000, 0);
        let upper_entry = object_entry(2, root_offset + 0xa000, 0);
        let leaf = tree_page_at(RawStoreTreeKind::Object, 0, leaf_offset, None, &leaf_entry);
        let leaf_digest = read_array(&leaf, RAW_STORE_PAGE_DIGEST_OFFSET);

        let mut alias_entries = [0u8; 160];
        alias_entries[..80].copy_from_slice(&internal_entry(
            &leaf_entry[..40],
            leaf_offset,
            leaf_digest,
        ));
        alias_entries[80..].copy_from_slice(&internal_entry(
            &upper_entry[..40],
            leaf_offset,
            leaf_digest,
        ));
        let alias_root = tree_page_at(
            RawStoreTreeKind::Object,
            1,
            root_offset,
            None,
            &alias_entries,
        );
        let alias_root_digest = read_array(&alias_root, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut verifier = Box::new(RawStoreTreeClosureVerifier::new());
        verifier
            .begin(
                RawStoreTreeKind::Object,
                root_offset,
                alias_root_digest,
                CAPACITY,
            )
            .unwrap();
        verifier.consume(&alias_root).unwrap();
        verifier.consume(&leaf).unwrap();
        assert_eq!(
            verifier.consume(&leaf),
            Err(RawStoreFormatError::TreeWalkRange)
        );

        let second_offset = root_offset + 0x2000;
        let second = tree_page_at(
            RawStoreTreeKind::Object,
            0,
            second_offset,
            None,
            &upper_entry,
        );
        let second_digest = read_array(&second, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut two_leaf_entries = [0u8; 160];
        two_leaf_entries[..80].copy_from_slice(&internal_entry(
            &leaf_entry[..40],
            leaf_offset,
            leaf_digest,
        ));
        two_leaf_entries[80..].copy_from_slice(&internal_entry(
            &upper_entry[..40],
            second_offset,
            second_digest,
        ));
        let two_leaf_root = tree_page_at(
            RawStoreTreeKind::Object,
            1,
            root_offset,
            None,
            &two_leaf_entries,
        );
        let two_leaf_root_digest = read_array(&two_leaf_root, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut verifier = Box::new(RawStoreTreeClosureVerifier::new());
        verifier
            .begin(
                RawStoreTreeKind::Object,
                root_offset,
                two_leaf_root_digest,
                CAPACITY,
            )
            .unwrap();
        verifier.consume(&two_leaf_root).unwrap();
        verifier.consume(&leaf).unwrap();
        verifier.consume(&second).unwrap();
        assert_eq!(verifier.finish().unwrap().leaf_count(), 2);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn receipt_tree_allows_only_one_terminal_entry_per_domain() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let domain = RawStoreDomainId::new(7).unwrap();
        let first = receipt_entry(
            domain.raw(),
            7,
            [0x31; 32],
            RawStoreTransactionOperation::ObjectRelease,
            0,
            7,
            8192,
            7,
        );
        let second = receipt_entry(
            domain.raw(),
            8,
            [0x32; 32],
            RawStoreTransactionOperation::ObjectRelease,
            0,
            8,
            8192,
            8,
        );
        let mut duplicate = [0u8; 208];
        duplicate[..104].copy_from_slice(&first);
        duplicate[104..].copy_from_slice(&second);
        assert_eq!(
            RawStoreTreePageView::parse(
                &tree_page(RawStoreTreeKind::Receipt, 0, &duplicate),
                CAPACITY,
            ),
            Err(RawStoreFormatError::InvalidEntryKey)
        );

        let root_offset = RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64;
        let first_offset = root_offset + RAW_STORE_PAGE_BYTES as u64;
        let second_offset = first_offset + RAW_STORE_PAGE_BYTES as u64;
        let second_leaf = tree_page_at(RawStoreTreeKind::Receipt, 0, second_offset, None, &second);
        let second_digest = read_array(&second_leaf, RAW_STORE_PAGE_DIGEST_OFFSET);
        let first_leaf = tree_page_at(RawStoreTreeKind::Receipt, 0, first_offset, None, &first);
        let first_digest = read_array(&first_leaf, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut internal = [0u8; 160];
        internal[..80].copy_from_slice(&internal_entry(&first[..40], first_offset, first_digest));
        internal[80..].copy_from_slice(&internal_entry(
            &second[..40],
            second_offset,
            second_digest,
        ));
        let root = tree_page_at(RawStoreTreeKind::Receipt, 1, root_offset, None, &internal);
        let root_digest = read_array(&root, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut verifier = Box::new(RawStoreTreeClosureVerifier::new());
        verifier
            .begin(
                RawStoreTreeKind::Receipt,
                root_offset,
                root_digest,
                CAPACITY,
            )
            .unwrap();
        verifier.consume(&root).unwrap();
        verifier.consume(&first_leaf).unwrap();
        assert_eq!(
            verifier.consume(&second_leaf),
            Err(RawStoreFormatError::TreeWalkRange)
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn mutation_admission_is_fresh_replay_or_stale_from_current_receipt() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let store_id = formatter_anchor().store_id;
        let domain = RawStoreDomainId::new(7).unwrap();
        let object_id = [0x61; 32];
        let intent =
            RawStoreMutationIntent::object_release(store_id, domain, 9, object_id).unwrap();
        let root_offset = RAW_STORE_ARENA_OFFSET + 5 * RAW_STORE_PAGE_BYTES as u64;
        let receipt = receipt_entry(
            domain.raw(),
            intent.operation_id(),
            intent.request_digest(),
            intent.operation(),
            0,
            11,
            8192,
            11,
        );
        let page = tree_page_at(RawStoreTreeKind::Receipt, 0, root_offset, None, &receipt);
        let (_, closure) = walk_single_tree_page(RawStoreTreeKind::Receipt, &page);
        let mut anchor = committed_anchor(12);
        anchor.receipt_root_offset = root_offset;
        anchor.receipt_root_digest = closure.root_digest();

        let mut replay_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut replay = RawStoreMutationAdmissionVerifier::new(
            anchor,
            Some(closure),
            intent,
            &mut replay_scratch,
        )
        .expect("current owner facts bind the receipt tree");
        let request = replay.next_request().unwrap().unwrap();
        let wrong = tree_page_at(
            RawStoreTreeKind::Receipt,
            0,
            root_offset,
            None,
            &receipt_entry(
                domain.raw(),
                10,
                [0x71; 32],
                RawStoreTransactionOperation::ObjectRelease,
                0,
                12,
                8192,
                12,
            ),
        );
        assert_eq!(
            replay.consume(&wrong),
            Err(RawStoreFormatError::TreeLookupOutOfOrder)
        );
        assert_eq!(replay.next_request().unwrap(), Some(request));
        replay.consume(&page).unwrap();
        assert!(matches!(
            replay.finish(),
            Ok(RawStoreMutationAdmission::Replay(entry))
                if entry.operation_id() == 9 && entry.request_digest() == intent.request_digest()
        ));

        let newer =
            RawStoreMutationIntent::object_release(store_id, domain, 10, object_id).unwrap();
        let mut fresh_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut fresh = RawStoreMutationAdmissionVerifier::new(
            anchor,
            Some(closure),
            newer,
            &mut fresh_scratch,
        )
        .unwrap();
        fresh.consume(&page).unwrap();
        let fresh_path = match fresh.finish().unwrap() {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected fresh admission, got {other:?}"),
        };
        let fresh = fresh_path.fresh_mutation();
        assert_eq!(fresh.store_id(), store_id);
        assert_eq!(fresh.anchor_generation(), anchor.anchor_generation);
        assert_eq!(fresh.committed_capacity_bytes(), CAPACITY);
        assert_eq!(fresh.receipt_root().offset(), root_offset);
        assert_eq!(fresh.intent(), newer);
        assert_eq!(fresh_path.page_count(), 1);
        assert_eq!(fresh_path.target_entry_index(), 0);
        assert!(fresh_path.replaces_existing());

        let older = RawStoreMutationIntent::object_release(store_id, domain, 8, object_id).unwrap();
        let mut stale_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut stale = RawStoreMutationAdmissionVerifier::new(
            anchor,
            Some(closure),
            older,
            &mut stale_scratch,
        )
        .unwrap();
        stale.consume(&page).unwrap();
        assert_eq!(stale.finish(), Ok(RawStoreMutationAdmission::Stale));

        let drifted =
            RawStoreMutationIntent::object_release(store_id, domain, 9, [0x62; 32]).unwrap();
        let mut drift_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut drift = RawStoreMutationAdmissionVerifier::new(
            anchor,
            Some(closure),
            drifted,
            &mut drift_scratch,
        )
        .unwrap();
        drift.consume(&page).unwrap();
        assert_eq!(drift.finish(), Ok(RawStoreMutationAdmission::Stale));

        let empty_anchor = committed_anchor(12);
        let mut empty_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let empty =
            RawStoreMutationAdmissionVerifier::new(empty_anchor, None, intent, &mut empty_scratch)
                .unwrap();
        assert_eq!(empty.next_request().unwrap(), None);
        assert!(matches!(
            empty.finish(),
            Ok(RawStoreMutationAdmission::Fresh(path))
                if path.page_count() == 0
                    && path.fresh_mutation().receipt_root().is_empty()
                    && path.fresh_mutation().anchor_generation() == empty_anchor.anchor_generation
                    && path.fresh_mutation().intent() == intent
        ));
        let mut invalid_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        assert!(matches!(
            RawStoreMutationAdmissionVerifier::new(
                empty_anchor,
                Some(closure),
                intent,
                &mut invalid_scratch,
            ),
            Err(RawStoreFormatError::InvalidRoot)
        ));
        assert_eq!(anchor.committed_capacity_bytes, CAPACITY);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn fresh_mutation_operation_id_is_generation_bounded_and_domain_local() {
        let anchor = committed_anchor(12);
        let store_id = anchor.store_id;
        let first_domain = RawStoreDomainId::new(7).unwrap();
        let second_domain = RawStoreDomainId::new(8).unwrap();

        let upper =
            RawStoreMutationIntent::object_release(store_id, first_domain, 13, [0x61; 32]).unwrap();
        let mut upper_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let upper_admission =
            RawStoreMutationAdmissionVerifier::new(anchor, None, upper, &mut upper_scratch)
                .unwrap();
        assert!(matches!(
            upper_admission.finish(),
            Ok(RawStoreMutationAdmission::Fresh(path))
                if path.fresh_mutation().intent() == upper
        ));

        let over =
            RawStoreMutationIntent::object_release(store_id, first_domain, 14, [0x62; 32]).unwrap();
        let mut over_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        assert!(matches!(
            RawStoreMutationAdmissionVerifier::new(anchor, None, over, &mut over_scratch,),
            Err(RawStoreFormatError::InvalidGeneration)
        ));
        let forged_path = RawStoreReceiptCowPath {
            fresh: RawStoreFreshMutation {
                store_id,
                anchor_generation: anchor.anchor_generation,
                committed_capacity_bytes: anchor.committed_capacity_bytes,
                receipt_root: RawStoreRootPair::EMPTY,
                intent: over,
            },
            pages: &[],
            target_entry_index: 0,
            replaces_existing: false,
        };
        assert!(matches!(
            forged_path.plan_terminal(RawStoreMutationTerminal::ObjectRelease {
                domain_charged_bytes: RAW_STORE_PAGE_BYTES as u64,
            }),
            Err(RawStoreFormatError::InvalidGeneration)
        ));

        let mut last_authorable_anchor = anchor;
        last_authorable_anchor.anchor_generation = u64::MAX - 2;
        let last_authorable = RawStoreMutationIntent::object_release(
            store_id,
            first_domain,
            u64::MAX - 1,
            [0x64; 32],
        )
        .unwrap();
        let mut last_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        assert!(matches!(
            RawStoreMutationAdmissionVerifier::new(
                last_authorable_anchor,
                None,
                last_authorable,
                &mut last_scratch,
            )
            .unwrap()
            .finish(),
            Ok(RawStoreMutationAdmission::Fresh(_))
        ));

        assert_eq!(
            RawStoreMutationIntent::object_release(store_id, first_domain, u64::MAX, [0x65; 32]),
            None
        );

        for invalid_generation in [0, u64::MAX] {
            let mut boundary_anchor = anchor;
            boundary_anchor.anchor_generation = invalid_generation;
            let intent =
                RawStoreMutationIntent::object_release(store_id, first_domain, 1, [0x63; 32])
                    .unwrap();
            let mut scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
            assert!(matches!(
                RawStoreMutationAdmissionVerifier::new(boundary_anchor, None, intent, &mut scratch,),
                Err(RawStoreFormatError::InvalidGeneration)
            ));
        }

        let terminal_receipt = receipt_entry(
            first_domain.raw(),
            u64::MAX - 1,
            last_authorable.request_digest(),
            RawStoreTransactionOperation::ObjectRelease,
            0,
            u64::MAX - 1,
            RAW_STORE_PAGE_BYTES as u64,
            u64::MAX - 1,
        );
        let terminal_root_offset = RAW_STORE_ARENA_OFFSET + 4 * RAW_STORE_PAGE_BYTES as u64;
        let terminal_page = tree_page_at(
            RawStoreTreeKind::Receipt,
            0,
            terminal_root_offset,
            None,
            &terminal_receipt,
        );
        let (_, terminal_closure) =
            walk_single_tree_page(RawStoreTreeKind::Receipt, &terminal_page);
        let mut terminal_anchor = anchor;
        terminal_anchor.anchor_generation = u64::MAX - 1;
        terminal_anchor.receipt_root_offset = terminal_root_offset;
        terminal_anchor.receipt_root_digest = terminal_closure.root_digest();
        let mut replay_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut replay = RawStoreMutationAdmissionVerifier::new(
            terminal_anchor,
            Some(terminal_closure),
            last_authorable,
            &mut replay_scratch,
        )
        .unwrap();
        replay.consume(&terminal_page).unwrap();
        assert!(matches!(
            replay.finish(),
            Ok(RawStoreMutationAdmission::Replay(receipt))
                if receipt.anchor_generation() == u64::MAX - 1
                    && receipt.operation_id() == u64::MAX - 1
        ));

        let terminal_stale = RawStoreMutationIntent::object_release(
            store_id,
            first_domain,
            u64::MAX - 2,
            [0x67; 32],
        )
        .unwrap();
        let mut stale_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut stale = RawStoreMutationAdmissionVerifier::new(
            terminal_anchor,
            Some(terminal_closure),
            terminal_stale,
            &mut stale_scratch,
        )
        .unwrap();
        stale.consume(&terminal_page).unwrap();
        assert_eq!(stale.finish(), Ok(RawStoreMutationAdmission::Stale));

        let terminal_fresh = RawStoreMutationIntent::object_release(
            store_id,
            second_domain,
            u64::MAX - 1,
            [0x66; 32],
        )
        .unwrap();
        let mut exhausted_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut exhausted = RawStoreMutationAdmissionVerifier::new(
            terminal_anchor,
            Some(terminal_closure),
            terminal_fresh,
            &mut exhausted_scratch,
        )
        .unwrap();
        assert_eq!(
            exhausted.consume(&terminal_page),
            Err(RawStoreFormatError::GenerationExhausted)
        );

        let mut empty_terminal_anchor = terminal_anchor;
        empty_terminal_anchor.receipt_root_offset = 0;
        empty_terminal_anchor.receipt_root_digest = [0; 32];
        let mut empty_terminal_scratch =
            [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        assert!(matches!(
            RawStoreMutationAdmissionVerifier::new(
                empty_terminal_anchor,
                None,
                terminal_fresh,
                &mut empty_terminal_scratch,
            ),
            Err(RawStoreFormatError::GenerationExhausted)
        ));

        let receipt = receipt_entry(
            first_domain.raw(),
            12,
            [0x71; 32],
            RawStoreTransactionOperation::ObjectRelease,
            0,
            12,
            RAW_STORE_PAGE_BYTES as u64,
            12,
        );
        let root_offset = RAW_STORE_ARENA_OFFSET + 5 * RAW_STORE_PAGE_BYTES as u64;
        let page = tree_page_at(RawStoreTreeKind::Receipt, 0, root_offset, None, &receipt);
        let (_, closure) = walk_single_tree_page(RawStoreTreeKind::Receipt, &page);
        let mut rooted_anchor = anchor;
        rooted_anchor.receipt_root_offset = root_offset;
        rooted_anchor.receipt_root_digest = closure.root_digest();
        let same_id_other_domain =
            RawStoreMutationIntent::object_release(store_id, second_domain, 12, [0x72; 32])
                .unwrap();
        let mut domain_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut domain_admission = RawStoreMutationAdmissionVerifier::new(
            rooted_anchor,
            Some(closure),
            same_id_other_domain,
            &mut domain_scratch,
        )
        .unwrap();
        domain_admission.consume(&page).unwrap();
        assert!(matches!(
            domain_admission.finish(),
            Ok(RawStoreMutationAdmission::Fresh(path))
                if path.fresh_mutation().intent() == same_id_other_domain
        ));
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn object_put_begin_admission_scrubs_the_non_authoring_path() {
        let anchor = committed_anchor(12);
        let domain = RawStoreDomainId::new(7).unwrap();
        let empty_page = [[0u8; RAW_STORE_PAGE_BYTES]];
        let intent = RawStoreObjectPutIntent::new(
            anchor.store_id,
            domain,
            9,
            object_id_for_pages(0, &empty_page),
            0,
        )
        .unwrap();
        let mut scratch = [[0xa5; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let verifier = RawStoreMutationAdmissionVerifier::new(
            anchor,
            None,
            intent.mutation_intent(),
            &mut scratch,
        )
        .unwrap();
        let admitted = verifier.finish_object_put_begin(intent).unwrap();
        assert!(matches!(
            admitted,
            RawStoreObjectPutBeginAdmission::Fresh(fresh)
                if fresh.intent() == intent
                    && fresh.fresh_mutation().anchor_generation() == anchor.anchor_generation
        ));
        assert!(scratch.iter().flatten().all(|byte| *byte == 0));
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn mutation_admission_retains_only_the_authenticated_receipt_cow_path() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let store_id = formatter_anchor().store_id;
        let first_domain = RawStoreDomainId::new(3).unwrap();
        let second_domain = RawStoreDomainId::new(9).unwrap();
        let target_domain = RawStoreDomainId::new(7).unwrap();
        let root_offset = RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64;
        let first_offset = root_offset + RAW_STORE_PAGE_BYTES as u64;
        let second_offset = first_offset + RAW_STORE_PAGE_BYTES as u64;
        let first_entry = receipt_entry(
            first_domain.raw(),
            5,
            [0x31; 32],
            RawStoreTransactionOperation::ObjectRelease,
            0,
            11,
            RAW_STORE_PAGE_BYTES as u64,
            11,
        );
        let second_entry = receipt_entry(
            second_domain.raw(),
            5,
            [0x32; 32],
            RawStoreTransactionOperation::ObjectRelease,
            0,
            11,
            RAW_STORE_PAGE_BYTES as u64,
            11,
        );
        let first_leaf = tree_page_at(
            RawStoreTreeKind::Receipt,
            0,
            first_offset,
            None,
            &first_entry,
        );
        let second_leaf = tree_page_at(
            RawStoreTreeKind::Receipt,
            0,
            second_offset,
            None,
            &second_entry,
        );
        let mut root_entries = [0u8; 160];
        root_entries[..80].copy_from_slice(&internal_entry(
            &first_entry[..40],
            first_offset,
            read_array(&first_leaf, RAW_STORE_PAGE_DIGEST_OFFSET),
        ));
        root_entries[80..].copy_from_slice(&internal_entry(
            &second_entry[..40],
            second_offset,
            read_array(&second_leaf, RAW_STORE_PAGE_DIGEST_OFFSET),
        ));
        let root = tree_page_at(
            RawStoreTreeKind::Receipt,
            1,
            root_offset,
            None,
            &root_entries,
        );
        let root_digest = read_array(&root, RAW_STORE_PAGE_DIGEST_OFFSET);
        let mut walk = Box::new(RawStoreTreeClosureVerifier::new());
        walk.begin(
            RawStoreTreeKind::Receipt,
            root_offset,
            root_digest,
            CAPACITY,
        )
        .unwrap();
        walk.consume(&root).unwrap();
        walk.consume(&first_leaf).unwrap();
        walk.consume(&second_leaf).unwrap();
        let closure = walk.finish().unwrap();
        let mut anchor = committed_anchor(12);
        anchor.receipt_root_offset = root_offset;
        anchor.receipt_root_digest = root_digest;
        let intent =
            RawStoreMutationIntent::object_release(store_id, target_domain, 1, [0x61; 32]).unwrap();

        let mut short_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES - 1];
        assert!(matches!(
            RawStoreMutationAdmissionVerifier::new(
                anchor,
                Some(closure),
                intent,
                &mut short_scratch,
            ),
            Err(RawStoreFormatError::TreeWalkCapacity)
        ));

        let mut path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut admission = RawStoreMutationAdmissionVerifier::new(
            anchor,
            Some(closure),
            intent,
            &mut path_scratch,
        )
        .unwrap();
        admission.consume(&root).unwrap();
        let leaf_request = admission.next_request().unwrap().unwrap();
        assert_eq!(leaf_request.offset(), second_offset);
        assert_eq!(
            admission.consume(&first_leaf),
            Err(RawStoreFormatError::TreeLookupOutOfOrder)
        );
        assert_eq!(admission.next_request().unwrap(), Some(leaf_request));
        admission.consume(&second_leaf).unwrap();
        let path = match admission.finish().unwrap() {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected fresh path, got {other:?}"),
        };
        assert_eq!(path.page_count(), 2);
        assert_eq!(path.target_entry_index(), 0);
        assert!(!path.replaces_existing());
        assert_eq!(path.pages[0], root);
        assert_eq!(path.pages[1], second_leaf);
        assert_eq!(path.fresh_mutation().intent(), intent);
        let shape = path
            .plan_terminal(RawStoreMutationTerminal::ObjectRelease {
                domain_charged_bytes: RAW_STORE_PAGE_BYTES as u64,
            })
            .unwrap();
        assert_eq!(shape.proposed_anchor_generation(), 13);
        assert_eq!(shape.authored_page_count(), 2);
        assert_eq!(shape.proposed_root_level(), 1);
        assert!(!shape.level_splits(0));
        assert_eq!(shape.provider_status(), 0);
        assert_eq!(shape.result0(), 13);
        assert_eq!(shape.result1(), RAW_STORE_PAGE_BYTES as u64);

        let replacement_intent =
            RawStoreMutationIntent::object_release(store_id, second_domain, 6, [0x62; 32]).unwrap();
        let mut replacement_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut replacement = RawStoreMutationAdmissionVerifier::new(
            anchor,
            Some(closure),
            replacement_intent,
            &mut replacement_scratch,
        )
        .unwrap();
        replacement.consume(&root).unwrap();
        replacement.consume(&second_leaf).unwrap();
        let replacement_path = match replacement.finish().unwrap() {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected replacement path, got {other:?}"),
        };
        assert_eq!(replacement_path.page_count(), 2);
        assert_eq!(replacement_path.target_entry_index(), 0);
        assert!(replacement_path.replaces_existing());
        let replacement_shape = replacement_path
            .plan_terminal(RawStoreMutationTerminal::Conflict)
            .unwrap();
        assert_eq!(replacement_shape.authored_page_count(), 2);
        assert_eq!(replacement_shape.provider_status(), 4);
        assert_eq!(replacement_shape.result0(), 0);
        assert_eq!(replacement_shape.result1(), 0);
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn receipt_cow_shape_is_canonical_for_split_and_terminal_kind() {
        const CAPACITY: u64 = 16 * 1024 * 1024;
        let store_id = formatter_anchor().store_id;
        let root_offset = RAW_STORE_ARENA_OFFSET + RAW_STORE_PAGE_BYTES as u64;
        let mut entries = [0u8; RAW_STORE_RECEIPT_LEAF_MAX_ENTRIES * 104];
        for index in 0..RAW_STORE_RECEIPT_LEAF_MAX_ENTRIES {
            let domain = (index + 1) as u64;
            entries[index * 104..(index + 1) * 104].copy_from_slice(&receipt_entry(
                domain,
                5,
                [domain as u8; 32],
                RawStoreTransactionOperation::ObjectRelease,
                0,
                11,
                RAW_STORE_PAGE_BYTES as u64,
                11,
            ));
        }
        let root = tree_page_at(RawStoreTreeKind::Receipt, 0, root_offset, None, &entries);
        let (_, closure) = walk_single_tree_page(RawStoreTreeKind::Receipt, &root);
        let mut anchor = committed_anchor(12);
        anchor.receipt_root_offset = root_offset;
        anchor.receipt_root_digest = closure.root_digest();
        let append_domain =
            RawStoreDomainId::new(RAW_STORE_RECEIPT_LEAF_MAX_ENTRIES as u64 + 1).unwrap();
        let append_intent =
            RawStoreMutationIntent::object_release(store_id, append_domain, 1, [0x71; 32]).unwrap();
        let mut append_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut append = RawStoreMutationAdmissionVerifier::new(
            anchor,
            Some(closure),
            append_intent,
            &mut append_scratch,
        )
        .unwrap();
        append.consume(&root).unwrap();
        let append_path = match append.finish().unwrap() {
            RawStoreMutationAdmission::Fresh(path) => path,
            other => panic!("expected append path, got {other:?}"),
        };
        assert_eq!(
            append_path.target_entry_index(),
            RAW_STORE_RECEIPT_LEAF_MAX_ENTRIES
        );
        let append_shape = append_path
            .plan_terminal(RawStoreMutationTerminal::NotFound)
            .unwrap();
        assert!(append_shape.level_splits(0));
        assert_eq!(append_shape.authored_page_count(), 3);
        assert_eq!(append_shape.proposed_root_level(), 1);
        assert_eq!(append_shape.provider_status(), 3);

        let object_put = RawStoreObjectPutIntent::new(store_id, append_domain, 2, [0x72; 32], 0)
            .unwrap()
            .mutation_intent();
        let empty_fresh = RawStoreFreshMutation {
            store_id,
            anchor_generation: 12,
            committed_capacity_bytes: CAPACITY,
            receipt_root: RawStoreRootPair {
                offset: 0,
                digest: [0; 32],
            },
            intent: object_put,
        };
        let empty_path = RawStoreReceiptCowPath {
            fresh: empty_fresh,
            pages: &[],
            target_entry_index: 0,
            replaces_existing: false,
        };
        assert_eq!(
            empty_path.plan_terminal(RawStoreMutationTerminal::NotFound),
            Err(RawStoreFormatError::InvalidEntryValue)
        );

        let ref_intent = RawStoreMutationIntent::ref_compare_exchange(
            store_id,
            append_domain,
            3,
            [0x73; 32],
            [0; 32],
            0,
            [0x74; 32],
        )
        .unwrap();
        let ref_path = RawStoreReceiptCowPath {
            fresh: RawStoreFreshMutation {
                intent: ref_intent,
                ..empty_fresh
            },
            pages: &[],
            target_entry_index: 0,
            replaces_existing: false,
        };
        let shape = ref_path
            .plan_terminal(RawStoreMutationTerminal::RefCompareExchange)
            .unwrap();
        assert_eq!(shape.result1(), shape.proposed_anchor_generation());
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn receipt_cow_layout_authors_empty_root_from_exact_owner() {
        const SEGMENTS: usize = 15;
        let anchor = formatter_anchor();
        let domain = RawStoreDomainId::new(7).unwrap();
        let intent = RawStoreObjectPutIntent::new(anchor.store_id, domain, 1, [0x91; 32], 17)
            .unwrap()
            .mutation_intent();
        let empty_path = RawStoreReceiptCowPath {
            fresh: RawStoreFreshMutation {
                store_id: anchor.store_id,
                anchor_generation: anchor.anchor_generation,
                committed_capacity_bytes: anchor.committed_capacity_bytes,
                receipt_root: RawStoreRootPair {
                    offset: 0,
                    digest: [0; 32],
                },
                intent,
            },
            pages: &[],
            target_entry_index: 0,
            replaces_existing: false,
        };
        let shape = empty_path
            .plan_terminal(RawStoreMutationTerminal::ObjectPutNew)
            .unwrap();
        let mut ledger = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let admitted = admitted_for_receipt_layout(anchor, &mut ledger, None);
        let mut authoring =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let layout = admitted.layout_receipt_cow(shape, &mut authoring).unwrap();
        assert_eq!(layout.page_count(), 1);
        assert_eq!(layout.receipt_root().offset(), anchor.allocation_cursor);
        assert_eq!(layout.tree_closure().page_count(), 1);
        assert_eq!(layout.tree_closure().leaf_count(), 1);
        assert_eq!(
            read_u64(&layout.tree_closure().first_key(), 0),
            domain.raw()
        );
        assert_eq!(
            layout.tree_closure().first_key(),
            layout.tree_closure().last_key()
        );
        assert_eq!(
            layout.next_allocation_cursor(),
            anchor.allocation_cursor + RAW_STORE_PAGE_BYTES as u64
        );

        let mut page = [0u8; RAW_STORE_PAGE_BYTES];
        let fact = layout.render_page(0, &mut page).unwrap();
        assert_eq!(fact.kind(), RawStorePageKind::ReceiptTree);
        assert_eq!(fact.offset(), anchor.allocation_cursor);
        assert_eq!(fact.digest(), layout.receipt_root().digest());
        let view = RawStoreTreePageView::parse(&page, anchor.committed_capacity_bytes).unwrap();
        assert_eq!(view.level(), 0);
        assert_eq!(view.entry_count(), 1);
        let entry = view.entry(0);
        assert_eq!(read_u64(entry, 0), domain.raw());
        assert_eq!(read_u64(entry, 8), 1);
        assert_eq!(read_array(entry, 40), intent.request_digest());
        assert_eq!(
            read_u16(entry, 72),
            RawStoreTransactionOperation::ObjectPut as u16
        );
        assert_eq!(read_u32(entry, 76), 0);
        assert_eq!(read_u64(entry, 80), 2);
        assert_eq!(read_u64(entry, 88), 1);
        assert_eq!(read_u64(entry, 96), 2);
        assert_eq!(
            layout.render_page(1, &mut page),
            Err(RawStoreFormatError::InvalidWriteSet)
        );

        let wrong_path = RawStoreReceiptCowPath {
            fresh: RawStoreFreshMutation {
                store_id: anchor.store_id,
                anchor_generation: anchor.anchor_generation,
                committed_capacity_bytes: anchor.committed_capacity_bytes,
                receipt_root: RawStoreRootPair {
                    offset: 0,
                    digest: [0; 32],
                },
                intent,
            },
            pages: &[],
            target_entry_index: 0,
            replaces_existing: false,
        };
        let wrong_shape = wrong_path
            .plan_terminal(RawStoreMutationTerminal::ObjectPutNew)
            .unwrap();
        let mut wrong_anchor = anchor;
        wrong_anchor.store_id = [0xa1; 32];
        let mut wrong_ledger = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let wrong_owner = admitted_for_receipt_layout(wrong_anchor, &mut wrong_ledger, None);
        assert!(matches!(
            wrong_owner.layout_receipt_cow(wrong_shape, &mut authoring),
            Err(RawStoreFormatError::InvalidAnchorBinding)
        ));
        assert!(authoring
            .iter()
            .all(|page| *page == RawStoreReceiptAuthoringPage::EMPTY));
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn receipt_cow_layout_activates_only_free_segment_data_page_one() {
        const SEGMENTS: usize = 15;
        let mut anchor = formatter_anchor();
        anchor.allocation_cursor =
            RAW_STORE_ARENA_OFFSET + RAW_STORE_SEGMENT_BYTES + RAW_STORE_PAGE_BYTES as u64;
        let domain = RawStoreDomainId::new(7).unwrap();
        let intent = RawStoreObjectPutIntent::new(anchor.store_id, domain, 1, [0x92; 32], 1)
            .unwrap()
            .mutation_intent();
        let make_shape = || {
            RawStoreReceiptCowPath {
                fresh: RawStoreFreshMutation {
                    store_id: anchor.store_id,
                    anchor_generation: anchor.anchor_generation,
                    committed_capacity_bytes: anchor.committed_capacity_bytes,
                    receipt_root: RawStoreRootPair {
                        offset: 0,
                        digest: [0; 32],
                    },
                    intent,
                },
                pages: &[],
                target_entry_index: 0,
                replaces_existing: false,
            }
            .plan_terminal(RawStoreMutationTerminal::ObjectPutDeduplicated)
            .unwrap()
        };
        let mut ledger = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let admitted = admitted_for_receipt_layout(anchor, &mut ledger, None);
        let mut authoring =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let layout = admitted
            .layout_receipt_cow(make_shape(), &mut authoring)
            .unwrap();
        let mut page = [0u8; RAW_STORE_PAGE_BYTES];
        layout.render_page(0, &mut page).unwrap();
        assert_eq!(
            RawStoreTreePageView::parse(&page, anchor.committed_capacity_bytes)
                .unwrap()
                .segment_generation(),
            2
        );
        admitted.physical.segments[1].claims[0] =
            RAW_STORE_PAGE_ROLE_RECEIPT_TREE | RAW_STORE_PAGE_CLAIM_CURRENT;
        assert!(matches!(
            admitted.layout_receipt_cow(make_shape(), &mut authoring),
            Err(RawStoreFormatError::AllocationWrongState)
        ));
        assert!(authoring
            .iter()
            .all(|page| *page == RawStoreReceiptAuthoringPage::EMPTY));
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn receipt_cow_layout_replaces_leaf_and_parent_without_split() {
        const SEGMENTS: usize = 15;
        let root_offset = RAW_STORE_ARENA_OFFSET + 4 * RAW_STORE_PAGE_BYTES as u64;
        let first_offset = root_offset + RAW_STORE_PAGE_BYTES as u64;
        let second_offset = first_offset + RAW_STORE_PAGE_BYTES as u64;
        let first_entry = receipt_entry(
            1,
            5,
            [0x31; 32],
            RawStoreTransactionOperation::ObjectRelease,
            0,
            12,
            RAW_STORE_PAGE_BYTES as u64,
            12,
        );
        let second_entry = receipt_entry(
            10,
            5,
            [0x41; 32],
            RawStoreTransactionOperation::ObjectRelease,
            0,
            12,
            RAW_STORE_PAGE_BYTES as u64,
            12,
        );
        let first_leaf = tree_page_at(
            RawStoreTreeKind::Receipt,
            0,
            first_offset,
            None,
            &first_entry,
        );
        let second_leaf = tree_page_at(
            RawStoreTreeKind::Receipt,
            0,
            second_offset,
            None,
            &second_entry,
        );
        let mut root_entries = [0u8; 160];
        root_entries[..80].copy_from_slice(&internal_entry(
            &first_entry[..40],
            first_offset,
            read_array(&first_leaf, RAW_STORE_PAGE_DIGEST_OFFSET),
        ));
        root_entries[80..].copy_from_slice(&internal_entry(
            &second_entry[..40],
            second_offset,
            read_array(&second_leaf, RAW_STORE_PAGE_DIGEST_OFFSET),
        ));
        let root = tree_page_at(
            RawStoreTreeKind::Receipt,
            1,
            root_offset,
            None,
            &root_entries,
        );
        let root_pair = RawStoreRootPair {
            offset: root_offset,
            digest: read_array(&root, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let mut anchor = committed_anchor(12);
        anchor.receipt_root_offset = root_pair.offset();
        anchor.receipt_root_digest = root_pair.digest();
        anchor.allocation_cursor = second_offset + RAW_STORE_PAGE_BYTES as u64;
        let domain = RawStoreDomainId::new(10).unwrap();
        let intent =
            RawStoreMutationIntent::object_release(anchor.store_id, domain, 6, [0x51; 32]).unwrap();
        let source_pages = [root, second_leaf];
        let shape = RawStoreReceiptCowPath {
            fresh: RawStoreFreshMutation {
                store_id: anchor.store_id,
                anchor_generation: anchor.anchor_generation,
                committed_capacity_bytes: anchor.committed_capacity_bytes,
                receipt_root: root_pair,
                intent,
            },
            pages: &source_pages,
            target_entry_index: 0,
            replaces_existing: true,
        }
        .plan_terminal(RawStoreMutationTerminal::Conflict)
        .unwrap();
        let base_closure = RawStoreTreeClosure {
            kind: RawStoreTreeKind::Receipt,
            root_offset,
            root_digest: root_pair.digest(),
            page_count: 3,
            leaf_count: 2,
            first_key: first_entry[..40].try_into().unwrap(),
            last_key: second_entry[..40].try_into().unwrap(),
        };
        let mut ledger = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let admitted = admitted_for_receipt_layout(anchor, &mut ledger, Some(base_closure));
        for offset in [root_offset, first_offset, second_offset] {
            let page_index = raw_store_segment_data_page_index(offset).unwrap() - 1;
            admitted.physical.segments[0].claims[page_index] = RAW_STORE_PAGE_ROLE_RECEIPT_TREE
                | RAW_STORE_PAGE_CLAIM_CURRENT
                | RAW_STORE_PAGE_CLAIM_BASE;
        }
        let mut authoring =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let layout = admitted.layout_receipt_cow(shape, &mut authoring).unwrap();
        assert_eq!(layout.page_count(), 2);
        assert_eq!(layout.tree_closure().page_count(), 3);
        assert_eq!(layout.tree_closure().leaf_count(), 2);
        assert_eq!(layout.tree_closure().first_key(), base_closure.first_key());
        assert_eq!(read_u64(&layout.tree_closure().last_key(), 0), domain.raw());
        assert_eq!(read_u64(&layout.tree_closure().last_key(), 8), 6);
        let mut replacement_leaf = [0u8; RAW_STORE_PAGE_BYTES];
        let leaf_fact = layout.render_page(0, &mut replacement_leaf).unwrap();
        let mut replacement_root = [0u8; RAW_STORE_PAGE_BYTES];
        let root_fact = layout.render_page(1, &mut replacement_root).unwrap();
        assert_eq!(layout.receipt_root().offset(), root_fact.offset());
        let leaf_view =
            RawStoreTreePageView::parse(&replacement_leaf, anchor.committed_capacity_bytes)
                .unwrap();
        let terminal = leaf_view.entry(0);
        assert_eq!(read_u64(terminal, 0), domain.raw());
        assert_eq!(read_u64(terminal, 8), 6);
        assert_eq!(read_u32(terminal, 76), 4);
        assert_eq!(read_u64(terminal, 80), 0);
        assert_eq!(read_u64(terminal, 88), 0);
        let root_view =
            RawStoreTreePageView::parse(&replacement_root, anchor.committed_capacity_bytes)
                .unwrap();
        assert_eq!(root_view.level(), 1);
        assert_eq!(root_view.entry_count(), 2);
        assert_eq!(read_u64(root_view.entry(0), 40), first_offset);
        assert_eq!(read_u64(root_view.entry(1), 40), leaf_fact.offset());
        assert_eq!(read_array(root_view.entry(1), 48), leaf_fact.digest());

        let mut walk = Box::new(RawStoreTreeClosureVerifier::new());
        walk.begin(
            RawStoreTreeKind::Receipt,
            root_fact.offset(),
            root_fact.digest(),
            anchor.committed_capacity_bytes,
        )
        .unwrap();
        walk.consume(&replacement_root).unwrap();
        walk.consume(&first_leaf).unwrap();
        walk.consume(&replacement_leaf).unwrap();
        let closure = walk.finish().unwrap();
        assert_eq!(closure.page_count(), 3);
        assert_eq!(closure.leaf_count(), 2);

        let mut allocation = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        let plan = admitted
            .plan_terminal_failure(layout, &mut allocation)
            .unwrap();
        let promoted = plan
            .promote_after_durable(&mut [0xa5; RAW_STORE_PAGE_BYTES])
            .unwrap();
        let old_root_index = raw_store_segment_data_page_index(root_offset).unwrap() - 1;
        let sibling_index = raw_store_segment_data_page_index(first_offset).unwrap() - 1;
        let replaced_leaf_index = raw_store_segment_data_page_index(second_offset).unwrap() - 1;
        assert_eq!(
            promoted.physical.segments[0].claims[old_root_index],
            RAW_STORE_PAGE_ROLE_RECEIPT_TREE | RAW_STORE_PAGE_CLAIM_BASE
        );
        assert_eq!(
            promoted.physical.segments[0].claims[sibling_index],
            RAW_STORE_PAGE_ROLE_RECEIPT_TREE
                | RAW_STORE_PAGE_CLAIM_CURRENT
                | RAW_STORE_PAGE_CLAIM_BASE
        );
        assert_eq!(
            promoted.physical.segments[0].claims[replaced_leaf_index],
            RAW_STORE_PAGE_ROLE_RECEIPT_TREE | RAW_STORE_PAGE_CLAIM_BASE
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn receipt_cow_layout_splits_full_leaf_twenty_nineteen() {
        const SEGMENTS: usize = 15;
        let root_offset = RAW_STORE_ARENA_OFFSET + 4 * RAW_STORE_PAGE_BYTES as u64;
        let mut entries = [0u8; RAW_STORE_RECEIPT_LEAF_MAX_ENTRIES * 104];
        for index in 0..RAW_STORE_RECEIPT_LEAF_MAX_ENTRIES {
            let domain = (index + 1) as u64;
            entries[index * 104..(index + 1) * 104].copy_from_slice(&receipt_entry(
                domain,
                5,
                [domain as u8; 32],
                RawStoreTransactionOperation::ObjectRelease,
                0,
                12,
                RAW_STORE_PAGE_BYTES as u64,
                12,
            ));
        }
        let old_root = tree_page_at(RawStoreTreeKind::Receipt, 0, root_offset, None, &entries);
        let root_pair = RawStoreRootPair {
            offset: root_offset,
            digest: read_array(&old_root, RAW_STORE_PAGE_DIGEST_OFFSET),
        };
        let mut anchor = committed_anchor(12);
        anchor.receipt_root_offset = root_pair.offset();
        anchor.receipt_root_digest = root_pair.digest();
        anchor.allocation_cursor = root_offset + RAW_STORE_PAGE_BYTES as u64;
        let domain = RawStoreDomainId::new(39).unwrap();
        let intent =
            RawStoreMutationIntent::object_release(anchor.store_id, domain, 1, [0x61; 32]).unwrap();
        let source_pages = [old_root];
        let make_shape = || {
            RawStoreReceiptCowPath {
                fresh: RawStoreFreshMutation {
                    store_id: anchor.store_id,
                    anchor_generation: anchor.anchor_generation,
                    committed_capacity_bytes: anchor.committed_capacity_bytes,
                    receipt_root: root_pair,
                    intent,
                },
                pages: &source_pages,
                target_entry_index: RAW_STORE_RECEIPT_LEAF_MAX_ENTRIES as u16,
                replaces_existing: false,
            }
            .plan_terminal(RawStoreMutationTerminal::NotFound)
            .unwrap()
        };
        let base_closure = RawStoreTreeClosure {
            kind: RawStoreTreeKind::Receipt,
            root_offset,
            root_digest: root_pair.digest(),
            page_count: 1,
            leaf_count: 1,
            first_key: entries[..40].try_into().unwrap(),
            last_key: entries[entries.len() - 104..entries.len() - 64]
                .try_into()
                .unwrap(),
        };
        let mut ledger = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let admitted = admitted_for_receipt_layout(anchor, &mut ledger, Some(base_closure));
        let mut short = [RawStoreReceiptAuthoringPage::EMPTY; 2];
        assert!(matches!(
            admitted.layout_receipt_cow(make_shape(), &mut short),
            Err(RawStoreFormatError::AllocationScratchMismatch)
        ));
        assert!(short
            .iter()
            .all(|page| *page == RawStoreReceiptAuthoringPage::EMPTY));

        let mut authoring =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let layout = admitted
            .layout_receipt_cow(make_shape(), &mut authoring)
            .unwrap();
        assert_eq!(layout.page_count(), 3);
        assert_eq!(layout.tree_closure().page_count(), 3);
        assert_eq!(layout.tree_closure().leaf_count(), 2);
        assert_eq!(read_u64(&layout.tree_closure().first_key(), 0), 1);
        assert_eq!(read_u64(&layout.tree_closure().last_key(), 0), domain.raw());
        let mut rendered = [[0u8; RAW_STORE_PAGE_BYTES]; 3];
        let left = layout.render_page(0, &mut rendered[0]).unwrap();
        let right = layout.render_page(1, &mut rendered[1]).unwrap();
        let root = layout.render_page(2, &mut rendered[2]).unwrap();
        let left_view =
            RawStoreTreePageView::parse(&rendered[0], anchor.committed_capacity_bytes).unwrap();
        let right_view =
            RawStoreTreePageView::parse(&rendered[1], anchor.committed_capacity_bytes).unwrap();
        let root_view =
            RawStoreTreePageView::parse(&rendered[2], anchor.committed_capacity_bytes).unwrap();
        assert_eq!((left_view.level(), left_view.entry_count()), (0, 20));
        assert_eq!((right_view.level(), right_view.entry_count()), (0, 19));
        assert_eq!((root_view.level(), root_view.entry_count()), (1, 2));
        assert_eq!(read_u64(root_view.entry(0), 40), left.offset());
        assert_eq!(read_array(root_view.entry(0), 48), left.digest());
        assert_eq!(read_u64(root_view.entry(1), 40), right.offset());
        assert_eq!(read_array(root_view.entry(1), 48), right.digest());
        let terminal = right_view.entry(right_view.entry_count() as usize - 1);
        assert_eq!(read_u64(terminal, 0), domain.raw());
        assert_eq!(read_u64(terminal, 8), 1);
        assert_eq!(read_u32(terminal, 76), 3);
        assert_eq!(read_u64(terminal, 80), 0);
        assert_eq!(read_u64(terminal, 88), 0);
        assert_eq!(read_u64(terminal, 96), 13);
        assert_eq!(layout.receipt_root().offset(), root.offset());
        assert_eq!(layout.receipt_root().digest(), root.digest());

        let mut walk = Box::new(RawStoreTreeClosureVerifier::new());
        walk.begin(
            RawStoreTreeKind::Receipt,
            root.offset(),
            root.digest(),
            anchor.committed_capacity_bytes,
        )
        .unwrap();
        walk.consume(&rendered[2]).unwrap();
        walk.consume(&rendered[0]).unwrap();
        walk.consume(&rendered[1]).unwrap();
        let closure = walk.finish().unwrap();
        assert_eq!(closure.page_count(), 3);
        assert_eq!(closure.leaf_count(), 2);
        assert_eq!(read_u64(&closure.first_key(), 0), 1);
        assert_eq!(read_u64(&closure.last_key(), 0), domain.raw());
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn ref_cow_layout_follows_receipt_and_replaces_exact_leaf() {
        const SEGMENTS: usize = 15;
        let domain = RawStoreDomainId::new(7).unwrap();
        let ref_key = [0x21; 32];
        let current_object = [0x31; 32];
        let desired_object = [0x41; 32];
        let ref_offset = RAW_STORE_ARENA_OFFSET + 4 * RAW_STORE_PAGE_BYTES as u64;
        let current_entry = ref_entry(domain.raw(), ref_key, current_object, 9);
        let claim_entry = ref_entry(
            domain.claim_tree_domain_raw(),
            desired_object,
            desired_object,
            1,
        );
        let mut current_entries = [0u8; 160];
        current_entries[..80].copy_from_slice(&current_entry);
        current_entries[80..].copy_from_slice(&claim_entry);
        let ref_page = tree_page_at(RawStoreTreeKind::Ref, 0, ref_offset, None, &current_entries);
        let (_, ref_closure) = walk_single_tree_page(RawStoreTreeKind::Ref, &ref_page);
        let mut anchor = committed_anchor(9);
        anchor.ref_root_offset = ref_offset;
        anchor.ref_root_digest = ref_closure.root_digest();
        anchor.receipt_root_offset = 0;
        anchor.receipt_root_digest = [0; 32];
        anchor.allocation_cursor = ref_offset + RAW_STORE_PAGE_BYTES as u64;
        let intent = RawStoreRefCasIntent::new(
            anchor.store_id,
            domain,
            1,
            ref_key,
            current_object,
            9,
            desired_object,
        )
        .unwrap();

        let mut ledger = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mut admitted = admitted_for_ref_layout(anchor, &mut ledger, None, Some(ref_closure));
        admitted.physical.expected_current_ref_entries = 2;
        admitted.physical.observed_current_ref_bindings = 2;
        admitted.physical.observed_current_business_refs = 1;
        admitted.physical.observed_current_object_claims = 1;
        admitted.physical.logical_claimed_bytes = 2 * RAW_STORE_PAGE_BYTES as u64;
        admitted.physical.current_ref_bindings_closed = true;
        admitted.physical.last_ref_key = ref_closure.last_key();
        admitted.physical.has_ref_key = true;
        admitted.physical.expected_current_object_records = 1;
        admitted.physical.observed_current_object_records = 1;
        admitted.physical.current_object_records_closed = true;
        let old_ref_page_index = raw_store_segment_data_page_index(ref_offset).unwrap() - 1;
        admitted.physical.segments[0].claims[old_ref_page_index] =
            RAW_STORE_PAGE_ROLE_REF_TREE | RAW_STORE_PAGE_CLAIM_CURRENT | RAW_STORE_PAGE_CLAIM_BASE;
        let mut ref_path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut verifier = admitted
            .begin_ref_cas_match(intent, &mut ref_path_scratch)
            .unwrap();
        verifier.consume(&ref_page).unwrap();
        let path = match verifier.finish().unwrap() {
            RawStoreRefCasMatch::Ready(path) => path,
            _ => unreachable!(),
        };
        let relation = path.relation();
        let claim = RawStoreWalkedRefEntry {
            root: relation.ref_root(),
            domain_id: domain.claim_tree_domain_raw(),
            ref_key: desired_object,
            object_id: desired_object,
            ref_sequence: 1,
        };
        let object = RawStoreWalkedObjectEntry {
            root: relation.object_root(),
            object_id: desired_object,
            header_offset: RAW_STORE_ARENA_OFFSET + 20 * RAW_STORE_PAGE_BYTES as u64,
            payload_bytes: 0,
            record_pages: 2,
            header_digest: [0x51; 32],
        };
        let ref_shape = path
            .authorize_desired(Some(claim), Some(object))
            .unwrap()
            .plan_shape()
            .unwrap();

        let receipt_path = RawStoreReceiptCowPath {
            fresh: RawStoreFreshMutation {
                store_id: anchor.store_id,
                anchor_generation: anchor.anchor_generation,
                committed_capacity_bytes: anchor.committed_capacity_bytes,
                receipt_root: RawStoreRootPair::EMPTY,
                intent: intent.mutation_intent(),
            },
            pages: &[],
            target_entry_index: 0,
            replaces_existing: false,
        };
        let receipt_shape = receipt_path
            .plan_terminal(RawStoreMutationTerminal::RefCompareExchange)
            .unwrap();
        let mut receipt_scratch =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let receipt = admitted
            .layout_receipt_cow(receipt_shape, &mut receipt_scratch)
            .unwrap();
        let mut ref_scratch =
            [RawStoreRefAuthoringPage::EMPTY; RAW_STORE_REF_COW_MAX_AUTHORED_PAGES];
        let layout = admitted
            .layout_ref_cow_after_receipt(&receipt, ref_shape, None, &mut ref_scratch)
            .unwrap();
        assert_eq!(layout.page_count(), 1);
        assert_eq!(layout.ref_root().offset(), receipt.next_allocation_cursor());
        assert_eq!(layout.tree_closure().unwrap().page_count(), 1);
        assert_eq!(layout.tree_closure().unwrap().leaf_count(), 1);
        assert_eq!(
            layout.tree_closure().unwrap().first_key(),
            current_entry[..40]
        );
        assert_eq!(layout.tree_closure().unwrap().last_key(), claim_entry[..40]);

        let mut rendered = [0u8; RAW_STORE_PAGE_BYTES];
        let authored = layout.render_page(0, &mut rendered).unwrap();
        assert_eq!(authored.kind(), RawStorePageKind::RefTree);
        let view = RawStoreTreePageView::parse(&rendered, anchor.committed_capacity_bytes).unwrap();
        assert_eq!(view.level(), 0);
        assert_eq!(view.entry_count(), 2);
        assert_eq!(read_u64(view.entry(0), 0), domain.raw());
        assert_eq!(read_array(view.entry(0), 8), ref_key);
        assert_eq!(read_array(view.entry(0), 40), desired_object);
        assert_eq!(read_u64(view.entry(0), 72), 10);
        assert_eq!(view.entry(1), claim_entry);

        let expected_ref_closure = layout.tree_closure();
        let mut allocation = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        let plan = admitted
            .plan_ref_mutation(receipt, layout, &mut allocation)
            .unwrap();
        assert_eq!(plan.proposed_anchor().anchor_generation, 10);
        assert_eq!(plan.write_set_page_count(), 3);
        assert_eq!(
            raw_store_anchor_root(plan.proposed_anchor(), RawStoreTreeKind::Ref),
            RawStoreRootPair {
                offset: authored.offset(),
                digest: authored.digest(),
            }
        );
        let mut rendered_transaction = [0u8; RAW_STORE_PAGE_BYTES];
        plan.render_transaction_page(&mut rendered_transaction)
            .unwrap();
        let mut write_set = RawStoreWriteSetVerifier::new(
            RawStoreTransactionPageView::parse(
                &rendered_transaction,
                anchor.committed_capacity_bytes,
            )
            .unwrap(),
        );
        let mut write_page = [0u8; RAW_STORE_PAGE_BYTES];
        let mut authored_kinds = [RawStorePageKind::ReceiptTree; 3];
        for (ordinal, kind) in authored_kinds.iter_mut().enumerate() {
            let page = plan
                .render_write_set_page(ordinal, &mut write_page)
                .unwrap();
            *kind = page.kind();
            write_set.observe(page.offset(), page.digest()).unwrap();
        }
        write_set.finish().unwrap();
        assert_eq!(
            authored_kinds,
            [
                RawStorePageKind::ReceiptTree,
                RawStorePageKind::RefTree,
                RawStorePageKind::AllocationTree,
            ]
        );
        let promoted = plan
            .promote_after_durable(&mut [0xa5; RAW_STORE_PAGE_BYTES])
            .unwrap();
        assert_eq!(promoted.anchor().anchor_generation, 10);
        assert_eq!(promoted.current_ref_tree_closure(), expected_ref_closure);
        let relation = promoted.ref_relation_closure();
        assert_eq!(relation.business_ref_count(), 1);
        assert_eq!(relation.object_claim_count(), 1);
        assert_eq!(
            relation.logical_charged_bytes(),
            2 * RAW_STORE_PAGE_BYTES as u64
        );
        assert_eq!(
            promoted.physical.segments[0].claims[old_ref_page_index],
            RAW_STORE_PAGE_ROLE_REF_TREE | RAW_STORE_PAGE_CLAIM_BASE
        );
    }

    #[cfg(feature = "raw-store-format")]
    #[test]
    fn ref_cow_layout_deletes_the_last_leaf_without_an_empty_page() {
        const SEGMENTS: usize = 15;
        let domain = RawStoreDomainId::new(7).unwrap();
        let ref_key = [0x21; 32];
        let current_object = [0x31; 32];
        let ref_offset = RAW_STORE_ARENA_OFFSET + 4 * RAW_STORE_PAGE_BYTES as u64;
        let current_entry = ref_entry(domain.raw(), ref_key, current_object, 9);
        let ref_page = tree_page_at(RawStoreTreeKind::Ref, 0, ref_offset, None, &current_entry);
        let (_, ref_closure) = walk_single_tree_page(RawStoreTreeKind::Ref, &ref_page);
        let mut anchor = committed_anchor(9);
        anchor.ref_root_offset = ref_offset;
        anchor.ref_root_digest = ref_closure.root_digest();
        anchor.receipt_root_offset = 0;
        anchor.receipt_root_digest = [0; 32];
        anchor.allocation_cursor = ref_offset + RAW_STORE_PAGE_BYTES as u64;
        let intent = RawStoreRefCasIntent::new(
            anchor.store_id,
            domain,
            1,
            ref_key,
            current_object,
            9,
            [0; 32],
        )
        .unwrap();
        let mut ledger = [RawStoreSegmentPageLedger::EMPTY; SEGMENTS];
        let mut admitted = admitted_for_ref_layout(anchor, &mut ledger, None, Some(ref_closure));
        admitted.physical.expected_current_ref_entries = 1;
        admitted.physical.observed_current_ref_bindings = 1;
        admitted.physical.observed_current_business_refs = 1;
        admitted.physical.current_ref_bindings_closed = true;
        admitted.physical.last_ref_key = ref_closure.last_key();
        admitted.physical.has_ref_key = true;
        let old_ref_page_index = raw_store_segment_data_page_index(ref_offset).unwrap() - 1;
        admitted.physical.segments[0].claims[old_ref_page_index] =
            RAW_STORE_PAGE_ROLE_REF_TREE | RAW_STORE_PAGE_CLAIM_CURRENT | RAW_STORE_PAGE_CLAIM_BASE;
        let mut path_scratch = [[0u8; RAW_STORE_PAGE_BYTES]; RAW_STORE_TREE_PATH_MAX_PAGES];
        let mut verifier = admitted
            .begin_ref_cas_match(intent, &mut path_scratch)
            .unwrap();
        verifier.consume(&ref_page).unwrap();
        let path = match verifier.finish().unwrap() {
            RawStoreRefCasMatch::Ready(path) => path,
            _ => unreachable!(),
        };
        let shape = path
            .authorize_desired(None, None)
            .unwrap()
            .plan_shape()
            .unwrap();
        assert_eq!(
            shape.root_disposition(),
            RawStoreRefCowRootDisposition::Empty
        );
        assert!(shape.begin_left_boundary_verification().unwrap().is_none());

        let receipt_shape = RawStoreReceiptCowPath {
            fresh: RawStoreFreshMutation {
                store_id: anchor.store_id,
                anchor_generation: anchor.anchor_generation,
                committed_capacity_bytes: anchor.committed_capacity_bytes,
                receipt_root: RawStoreRootPair::EMPTY,
                intent: intent.mutation_intent(),
            },
            pages: &[],
            target_entry_index: 0,
            replaces_existing: false,
        }
        .plan_terminal(RawStoreMutationTerminal::RefCompareExchange)
        .unwrap();
        let mut receipt_scratch =
            [RawStoreReceiptAuthoringPage::EMPTY; RAW_STORE_RECEIPT_COW_MAX_AUTHORED_PAGES];
        let receipt = admitted
            .layout_receipt_cow(receipt_shape, &mut receipt_scratch)
            .unwrap();
        let mut ref_scratch =
            [RawStoreRefAuthoringPage::EMPTY; RAW_STORE_REF_COW_MAX_AUTHORED_PAGES];
        let layout = admitted
            .layout_ref_cow_after_receipt(&receipt, shape, None, &mut ref_scratch)
            .unwrap();
        assert_eq!(layout.page_count(), 0);
        assert!(layout.ref_root().is_empty());
        assert_eq!(layout.tree_closure(), None);
        assert_eq!(
            layout.next_allocation_cursor(),
            receipt.next_allocation_cursor()
        );

        let mut allocation = [RawStoreAllocationAuthoringPage::EMPTY; 1];
        let plan = admitted
            .plan_ref_mutation(receipt, layout, &mut allocation)
            .unwrap();
        assert_eq!(plan.write_set_page_count(), 2);
        assert!(raw_store_anchor_root(plan.proposed_anchor(), RawStoreTreeKind::Ref).is_empty());
        let mut write_page = [0u8; RAW_STORE_PAGE_BYTES];
        assert_eq!(
            plan.render_write_set_page(0, &mut write_page)
                .unwrap()
                .kind(),
            RawStorePageKind::ReceiptTree
        );
        assert_eq!(
            plan.render_write_set_page(1, &mut write_page)
                .unwrap()
                .kind(),
            RawStorePageKind::AllocationTree
        );
        let promoted = plan
            .promote_after_durable(&mut [0xa5; RAW_STORE_PAGE_BYTES])
            .unwrap();
        assert!(promoted.anchor().ref_root_offset == 0);
        assert!(promoted.anchor().ref_root_digest == [0; 32]);
        assert_eq!(promoted.current_ref_tree_closure(), None);
        assert_eq!(promoted.ref_relation_closure().business_ref_count(), 0);
        assert_eq!(
            promoted.physical.segments[0].claims[old_ref_page_index],
            RAW_STORE_PAGE_ROLE_REF_TREE | RAW_STORE_PAGE_CLAIM_BASE
        );
    }
}
