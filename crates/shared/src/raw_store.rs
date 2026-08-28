//! Authority-free persistent raw-store v1 mount-admission format core.
//!
//! This module validates only namespace geometry, the two canonical anchor pages and the exact
//! zero-filled format-reserved prefix. It performs no I/O, selects no device, authenticates no
//! caller and publishes no mount or service authority. Metadata trees, transaction closure and
//! object records remain later validation layers.

use crate::boot_control::crc32c;

pub const RAW_STORE_FORMAT_VERSION: u16 = 1;
pub const RAW_STORE_PAGE_BYTES: usize = 4096;
pub const RAW_STORE_SEGMENT_BYTES: u64 = 1024 * 1024;
pub const RAW_STORE_MINIMUM_CAPACITY_BYTES: u64 = 16 * 1024 * 1024;
pub const RAW_STORE_ANCHOR_A_OFFSET: u64 = 0;
pub const RAW_STORE_ANCHOR_B_OFFSET: u64 = RAW_STORE_PAGE_BYTES as u64;
pub const RAW_STORE_RESERVED_PREFIX_OFFSET: u64 = 2 * RAW_STORE_PAGE_BYTES as u64;
pub const RAW_STORE_ARENA_OFFSET: u64 = RAW_STORE_SEGMENT_BYTES;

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
        self.validate_intrinsic()?;

        let mut page = [0u8; RAW_STORE_PAGE_BYTES];
        page[..8].copy_from_slice(&RAW_STORE_ANCHOR_MAGIC);
        put_u16(&mut page, 8, RAW_STORE_FORMAT_VERSION);
        put_u16(&mut page, 10, RAW_STORE_ANCHOR_HEADER_BYTES);
        put_u32(&mut page, 12, RAW_STORE_PAGE_BYTES as u32);
        put_u32(&mut page, 16, self.logical_block_bytes);
        put_u32(&mut page, 20, self.session_state.flags());
        page[24..56].copy_from_slice(&self.store_id);
        put_u64(&mut page, 56, self.anchor_generation);
        put_u64(&mut page, 64, self.session_sequence);
        put_u64(&mut page, 72, self.clean_session_sequence);
        put_u64(&mut page, 80, self.unclean_recovery_count);
        put_u64(&mut page, 88, self.committed_capacity_bytes);
        put_u64(&mut page, 96, self.allocation_cursor);
        put_u64(&mut page, 104, self.last_transaction_offset);
        page[112..144].copy_from_slice(&self.last_transaction_digest);
        put_u64(&mut page, 144, self.allocation_root_offset);
        page[152..184].copy_from_slice(&self.allocation_root_digest);
        put_u64(&mut page, 184, self.object_root_offset);
        page[192..224].copy_from_slice(&self.object_root_digest);
        put_u64(&mut page, 224, self.ref_root_offset);
        page[232..264].copy_from_slice(&self.ref_root_digest);
        put_u64(&mut page, 264, self.receipt_root_offset);
        page[272..304].copy_from_slice(&self.receipt_root_digest);
        put_u64(&mut page, 304, self.charged_bytes);
        let crc = crc32c(&page[..RAW_STORE_ANCHOR_CRC_OFFSET]);
        put_u32(&mut page, RAW_STORE_ANCHOR_CRC_OFFSET, crc);
        page[RAW_STORE_ANCHOR_MARKER_OFFSET..].copy_from_slice(&RAW_STORE_ANCHOR_COMMIT_MARKER);
        Ok(page)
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
        match self.session_state {
            RawStoreSessionState::Closed
                if self.clean_session_sequence != self.session_sequence =>
            {
                return Err(RawStoreFormatError::InvalidSession);
            }
            RawStoreSessionState::Open | RawStoreSessionState::RecoveredOpen
                if self.session_sequence == 0
                    || self.clean_session_sequence >= self.session_sequence =>
            {
                return Err(RawStoreFormatError::InvalidSession);
            }
            RawStoreSessionState::RecoveredOpen if self.unclean_recovery_count == 0 => {
                return Err(RawStoreFormatError::InvalidSession);
            }
            _ => {}
        }
        if self.committed_capacity_bytes < RAW_STORE_MINIMUM_CAPACITY_BYTES
            || self.committed_capacity_bytes % RAW_STORE_SEGMENT_BYTES != 0
        {
            return Err(RawStoreFormatError::InvalidCommittedCapacity);
        }
        if self.allocation_cursor < RAW_STORE_ARENA_OFFSET
            || self.allocation_cursor % RAW_STORE_PAGE_BYTES as u64 != 0
            || self.allocation_cursor > self.committed_capacity_bytes
        {
            return Err(RawStoreFormatError::InvalidAllocationCursor);
        }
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
        if self.charged_bytes == 0
            || self.charged_bytes % RAW_STORE_PAGE_BYTES as u64 != 0
            || self.charged_bytes > self.committed_capacity_bytes - RAW_STORE_ARENA_OFFSET
        {
            return Err(RawStoreFormatError::InvalidChargedBytes);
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

    fn repair_crc(page: &mut [u8; RAW_STORE_PAGE_BYTES]) {
        let crc = crc32c(&page[..RAW_STORE_ANCHOR_CRC_OFFSET]);
        put_u32(page, RAW_STORE_ANCHOR_CRC_OFFSET, crc);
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
}
