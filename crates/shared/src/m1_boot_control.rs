//! Authority-free codec for the M1 protected A/B boot-control pages (v2).
//!
//! Identity byte counts and digests identify the complete M1 source. The caller supplies the
//! exact physical slot capacity; this codec checks that the source beginning after the 4096-byte
//! slot header fits. It does not authenticate a slot or assert that the capacity is machine policy
//! approved. CRC and commit marker are integrity checks, not authentication.

use crate::m1_boot_slot::M1BootSlotHeader;
use crate::m1_boot_source::{
    M1_BOOT_SOURCE_HEADER_BLOCK_BYTES, M1_BOOT_SOURCE_SLOT_OFFSET, MAX_M1_BOOT_SOURCE_BYTES,
};

pub const M1_BOOT_CONTROL_MAGIC: [u8; 8] = *b"SOSBCTL2";
pub const M1_BOOT_CONTROL_VERSION: u16 = 2;
pub const M1_BOOT_CONTROL_HEADER_BYTES: usize = 320;
pub const M1_BOOT_CONTROL_RECORD_BYTES: usize = 4096;
pub const M1_BOOT_CONTROL_CRC_OFFSET: usize = 4080;
pub const M1_BOOT_CONTROL_MARKER_OFFSET: usize = 4088;
pub const M1_BOOT_CONTROL_COMMIT_MARKER: [u8; 8] = *b"SOSCMT1!";
pub const M1_BOOT_CONTROL_FLAG_LAST_GOOD: u16 = 1 << 0;
pub const M1_BOOT_CONTROL_FLAG_CANDIDATE: u16 = 1 << 1;
pub const M1_BOOT_CONTROL_FLAG_IN_FLIGHT: u16 = 1 << 2;
pub const M1_BOOT_CONTROL_KNOWN_FLAGS: u16 = M1_BOOT_CONTROL_FLAG_LAST_GOOD
    | M1_BOOT_CONTROL_FLAG_CANDIDATE
    | M1_BOOT_CONTROL_FLAG_IN_FLIGHT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum M1BootControlError {
    Truncated,
    InvalidMagic,
    UnsupportedVersion(u16),
    InvalidHeaderBytes,
    InvalidRecordBytes,
    UnknownFlags,
    NonZeroReserved,
    InvalidRecordGeneration,
    InvalidPolicyIdentity,
    InvalidIdentity,
    InvalidSlotCapacity,
    SourceExceedsSlot,
    IdentityReserved,
    DuplicateSlotIdentity,
    CandidateAttemptsWithoutCandidate,
    InFlightMismatch,
    InvalidInFlightSource,
    CrcMismatch,
    InvalidCommitMarker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M1SourceIdentity {
    physical_slot: u8,
    physical_slot_generation: u64,
    generation_sequence: u64,
    source_bytes: u64,
    source_digest: [u8; 32],
}

impl M1SourceIdentity {
    pub const fn new(
        physical_slot: u8,
        physical_slot_generation: u64,
        generation_sequence: u64,
        source_bytes: u64,
        source_digest: [u8; 32],
    ) -> Option<Self> {
        if (physical_slot > 1)
            || physical_slot_generation == 0
            || generation_sequence == 0
            || source_bytes < M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as u64
            || source_bytes > MAX_M1_BOOT_SOURCE_BYTES
            || digest_is_zero(&source_digest)
        {
            None
        } else {
            Some(Self {
                physical_slot,
                physical_slot_generation,
                generation_sequence,
                source_bytes,
                source_digest,
            })
        }
    }

    pub const fn physical_slot(self) -> u8 {
        self.physical_slot
    }
    pub const fn physical_slot_generation(self) -> u64 {
        self.physical_slot_generation
    }
    pub const fn generation_sequence(self) -> u64 {
        self.generation_sequence
    }
    pub const fn source_bytes(self) -> u64 {
        self.source_bytes
    }
    pub const fn source_digest(self) -> [u8; 32] {
        self.source_digest
    }

    /// Compare every source identity field with a separately authenticated slot header.
    /// The caller supplies the physical slot selected from machine-approved ranges; this
    /// data comparison does not authenticate the header or commit an InFlight attempt.
    pub fn matches_slot_header(self, selected_physical_slot: u8, header: M1BootSlotHeader) -> bool {
        self.physical_slot == selected_physical_slot
            && self.physical_slot_generation == header.physical_slot_generation
            && self.generation_sequence == header.generation_sequence
            && self.source_bytes == header.source_bytes
            && self.source_digest == header.source_digest
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum M1InFlightSource {
    LastGood,
    Candidate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M1InFlightState {
    pub boot_attempt: u64,
    pub identity: M1SourceIdentity,
    pub source: M1InFlightSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M1BootControlState {
    pub record_generation: u64,
    pub machine_policy_epoch: u64,
    pub machine_policy_digest: [u8; 32],
    pub last_boot_attempt: u64,
    pub candidate_attempts_started: u32,
    pub last_good: Option<M1SourceIdentity>,
    pub candidate: Option<M1SourceIdentity>,
    pub in_flight: Option<M1InFlightState>,
}

impl M1BootControlState {
    pub fn validate(self, slot_capacity_bytes: u64) -> Result<(), M1BootControlError> {
        validate_capacity(slot_capacity_bytes)?;
        if self.record_generation == 0 || self.machine_policy_epoch == 0 {
            return Err(M1BootControlError::InvalidRecordGeneration);
        }
        if digest_is_zero(&self.machine_policy_digest) {
            return Err(M1BootControlError::InvalidPolicyIdentity);
        }
        validate_pair(self.last_good, self.candidate)?;
        validate_identity_capacity(self.last_good, slot_capacity_bytes)?;
        validate_identity_capacity(self.candidate, slot_capacity_bytes)?;
        if self.candidate.is_none() && self.candidate_attempts_started != 0 {
            return Err(M1BootControlError::CandidateAttemptsWithoutCandidate);
        }
        if let Some(in_flight) = self.in_flight {
            if in_flight.boot_attempt == 0 || in_flight.boot_attempt != self.last_boot_attempt {
                return Err(M1BootControlError::InFlightMismatch);
            }
            let expected = match in_flight.source {
                M1InFlightSource::LastGood => self.last_good,
                M1InFlightSource::Candidate => {
                    if self.candidate_attempts_started == 0 {
                        return Err(M1BootControlError::InFlightMismatch);
                    }
                    self.candidate
                }
            };
            validate_identity_capacity(Some(in_flight.identity), slot_capacity_bytes)?;
            if expected != Some(in_flight.identity) {
                return Err(M1BootControlError::InFlightMismatch);
            }
        }
        Ok(())
    }

    pub const fn flags(self) -> u16 {
        (if self.last_good.is_some() {
            M1_BOOT_CONTROL_FLAG_LAST_GOOD
        } else {
            0
        }) | (if self.candidate.is_some() {
            M1_BOOT_CONTROL_FLAG_CANDIDATE
        } else {
            0
        }) | (if self.in_flight.is_some() {
            M1_BOOT_CONTROL_FLAG_IN_FLIGHT
        } else {
            0
        })
    }

    pub fn encode(
        self,
        slot_capacity_bytes: u64,
    ) -> Result<[u8; M1_BOOT_CONTROL_RECORD_BYTES], M1BootControlError> {
        self.validate(slot_capacity_bytes)?;
        let mut bytes = [0u8; M1_BOOT_CONTROL_RECORD_BYTES];
        bytes[0..8].copy_from_slice(&M1_BOOT_CONTROL_MAGIC);
        put_u16(&mut bytes, 8, M1_BOOT_CONTROL_VERSION);
        put_u16(&mut bytes, 10, M1_BOOT_CONTROL_HEADER_BYTES as u16);
        put_u16(&mut bytes, 12, M1_BOOT_CONTROL_RECORD_BYTES as u16);
        put_u16(&mut bytes, 14, self.flags());
        put_u64(&mut bytes, 16, self.record_generation);
        put_u64(&mut bytes, 24, self.machine_policy_epoch);
        bytes[32..64].copy_from_slice(&self.machine_policy_digest);
        put_u64(&mut bytes, 64, self.last_boot_attempt);
        put_u32(&mut bytes, 72, self.candidate_attempts_started);
        if let Some(identity) = self.last_good {
            encode_identity(&mut bytes, 80, identity);
        }
        if let Some(identity) = self.candidate {
            encode_identity(&mut bytes, 144, identity);
        }
        if let Some(in_flight) = self.in_flight {
            put_u64(&mut bytes, 208, in_flight.boot_attempt);
            encode_identity(&mut bytes, 216, in_flight.identity);
            bytes[280] = match in_flight.source {
                M1InFlightSource::LastGood => 1,
                M1InFlightSource::Candidate => 2,
            };
        }
        let crc = crc32c(&bytes[..M1_BOOT_CONTROL_CRC_OFFSET]);
        put_u32(&mut bytes, M1_BOOT_CONTROL_CRC_OFFSET, crc);
        bytes[M1_BOOT_CONTROL_MARKER_OFFSET..].copy_from_slice(&M1_BOOT_CONTROL_COMMIT_MARKER);
        Ok(bytes)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M1BootControlPage<'a> {
    state: M1BootControlState,
    bytes: &'a [u8],
}

impl<'a> M1BootControlPage<'a> {
    pub fn parse(bytes: &'a [u8], slot_capacity_bytes: u64) -> Result<Self, M1BootControlError> {
        validate_capacity(slot_capacity_bytes)?;
        if bytes.len() < M1_BOOT_CONTROL_RECORD_BYTES {
            return Err(M1BootControlError::Truncated);
        }
        if bytes.len() != M1_BOOT_CONTROL_RECORD_BYTES {
            return Err(M1BootControlError::InvalidRecordBytes);
        }
        if bytes[0..8] != M1_BOOT_CONTROL_MAGIC {
            return Err(M1BootControlError::InvalidMagic);
        }
        let version = read_u16(bytes, 8);
        if version != M1_BOOT_CONTROL_VERSION {
            return Err(M1BootControlError::UnsupportedVersion(version));
        }
        if read_u16(bytes, 10) as usize != M1_BOOT_CONTROL_HEADER_BYTES {
            return Err(M1BootControlError::InvalidHeaderBytes);
        }
        if read_u16(bytes, 12) as usize != M1_BOOT_CONTROL_RECORD_BYTES {
            return Err(M1BootControlError::InvalidRecordBytes);
        }
        let flags = read_u16(bytes, 14);
        if flags & !M1_BOOT_CONTROL_KNOWN_FLAGS != 0 {
            return Err(M1BootControlError::UnknownFlags);
        }
        if bytes[76..80].iter().any(|x| *x != 0)
            || bytes[281..320].iter().any(|x| *x != 0)
            || bytes[320..4080].iter().any(|x| *x != 0)
            || bytes[4084..4088].iter().any(|x| *x != 0)
        {
            return Err(M1BootControlError::NonZeroReserved);
        }
        if bytes[M1_BOOT_CONTROL_MARKER_OFFSET..] != M1_BOOT_CONTROL_COMMIT_MARKER {
            return Err(M1BootControlError::InvalidCommitMarker);
        }
        if crc32c(&bytes[..M1_BOOT_CONTROL_CRC_OFFSET])
            != read_u32(bytes, M1_BOOT_CONTROL_CRC_OFFSET)
        {
            return Err(M1BootControlError::CrcMismatch);
        }
        let mut policy_digest = [0u8; 32];
        policy_digest.copy_from_slice(&bytes[32..64]);
        let last_good =
            decode_flagged_identity(bytes, 80, flags & M1_BOOT_CONTROL_FLAG_LAST_GOOD != 0)?;
        let candidate =
            decode_flagged_identity(bytes, 144, flags & M1_BOOT_CONTROL_FLAG_CANDIDATE != 0)?;
        validate_pair(last_good, candidate)?;
        let attempts = read_u32(bytes, 72);
        if candidate.is_none() && attempts != 0 {
            return Err(M1BootControlError::CandidateAttemptsWithoutCandidate);
        }
        let in_flight = if flags & M1_BOOT_CONTROL_FLAG_IN_FLIGHT != 0 {
            let boot_attempt = read_u64(bytes, 208);
            let identity = decode_identity(bytes, 216)?;
            let source = match bytes[280] {
                1 => M1InFlightSource::LastGood,
                2 => M1InFlightSource::Candidate,
                _ => return Err(M1BootControlError::InvalidInFlightSource),
            };
            Some(M1InFlightState {
                boot_attempt,
                identity,
                source,
            })
        } else {
            if bytes[208..280].iter().any(|x| *x != 0) || bytes[280] != 0 {
                return Err(M1BootControlError::InFlightMismatch);
            }
            None
        };
        let state = M1BootControlState {
            record_generation: read_u64(bytes, 16),
            machine_policy_epoch: read_u64(bytes, 24),
            machine_policy_digest: policy_digest,
            last_boot_attempt: read_u64(bytes, 64),
            candidate_attempts_started: attempts,
            last_good,
            candidate,
            in_flight,
        };
        state.validate(slot_capacity_bytes)?;
        Ok(Self { state, bytes })
    }

    pub const fn state(self) -> M1BootControlState {
        self.state
    }
    pub fn bytes(self) -> &'a [u8] {
        self.bytes
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum M1BootControlSelectionError {
    BothInvalid,
    AmbiguousGeneration,
}

/// Select the newest page among those matching the current machine policy.
/// The expected values must come from the admitted machine policy, not either disk page.
/// A wire-valid page from another policy or over the candidate attempt ceiling is ignored
/// before comparing generations. This data selection does not grant boot authority.
pub fn select_for_policy<'a>(
    first: &'a [u8],
    second: &'a [u8],
    slot_capacity_bytes: u64,
    machine_policy_epoch: u64,
    machine_policy_digest: [u8; 32],
    candidate_attempt_ceiling: u32,
) -> Result<M1BootControlPage<'a>, M1BootControlSelectionError> {
    let matches_policy = |page: &M1BootControlPage<'a>| {
        let state = page.state();
        state.machine_policy_epoch == machine_policy_epoch
            && state.machine_policy_digest == machine_policy_digest
            && state.candidate_attempts_started <= candidate_attempt_ceiling
    };
    let left = M1BootControlPage::parse(first, slot_capacity_bytes)
        .ok()
        .filter(matches_policy);
    let right = M1BootControlPage::parse(second, slot_capacity_bytes)
        .ok()
        .filter(matches_policy);
    match (left, right) {
        (None, None) => Err(M1BootControlSelectionError::BothInvalid),
        (Some(page), None) | (None, Some(page)) => Ok(page),
        (Some(left), Some(right)) => match left
            .state
            .record_generation
            .cmp(&right.state.record_generation)
        {
            core::cmp::Ordering::Greater => Ok(left),
            core::cmp::Ordering::Less => Ok(right),
            core::cmp::Ordering::Equal => Err(M1BootControlSelectionError::AmbiguousGeneration),
        },
    }
}

fn validate_capacity(slot_capacity_bytes: u64) -> Result<(), M1BootControlError> {
    if slot_capacity_bytes <= M1_BOOT_SOURCE_SLOT_OFFSET {
        return Err(M1BootControlError::InvalidSlotCapacity);
    }
    Ok(())
}

fn validate_identity_capacity(
    identity: Option<M1SourceIdentity>,
    slot_capacity_bytes: u64,
) -> Result<(), M1BootControlError> {
    if let Some(identity) = identity {
        let end = M1_BOOT_SOURCE_SLOT_OFFSET
            .checked_add(identity.source_bytes)
            .ok_or(M1BootControlError::SourceExceedsSlot)?;
        if end > slot_capacity_bytes {
            return Err(M1BootControlError::SourceExceedsSlot);
        }
    }
    Ok(())
}

fn validate_pair(
    last_good: Option<M1SourceIdentity>,
    candidate: Option<M1SourceIdentity>,
) -> Result<(), M1BootControlError> {
    if let (Some(left), Some(right)) = (last_good, candidate) {
        if left.physical_slot == right.physical_slot {
            return Err(M1BootControlError::DuplicateSlotIdentity);
        }
    }
    Ok(())
}

fn decode_flagged_identity(
    bytes: &[u8],
    offset: usize,
    present: bool,
) -> Result<Option<M1SourceIdentity>, M1BootControlError> {
    if !present {
        if bytes[offset..offset + 64].iter().any(|x| *x != 0) {
            return Err(M1BootControlError::IdentityReserved);
        }
        return Ok(None);
    }
    Ok(Some(decode_identity(bytes, offset)?))
}

fn decode_identity(bytes: &[u8], offset: usize) -> Result<M1SourceIdentity, M1BootControlError> {
    if bytes[offset + 1..offset + 8].iter().any(|x| *x != 0) {
        return Err(M1BootControlError::IdentityReserved);
    }
    M1SourceIdentity::new(
        bytes[offset],
        read_u64(bytes, offset + 8),
        read_u64(bytes, offset + 16),
        read_u64(bytes, offset + 24),
        read_array(bytes, offset + 32),
    )
    .ok_or(M1BootControlError::InvalidIdentity)
}

fn encode_identity(bytes: &mut [u8], offset: usize, identity: M1SourceIdentity) {
    bytes[offset] = identity.physical_slot;
    put_u64(bytes, offset + 8, identity.physical_slot_generation);
    put_u64(bytes, offset + 16, identity.generation_sequence);
    put_u64(bytes, offset + 24, identity.source_bytes);
    bytes[offset + 32..offset + 64].copy_from_slice(&identity.source_digest);
}

fn read_array(bytes: &[u8], offset: usize) -> [u8; 32] {
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes[offset..offset + 32]);
    out
}
fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}
fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}
fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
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
const fn digest_is_zero(digest: &[u8; 32]) -> bool {
    let mut i = 0;
    let mut v = 0u8;
    while i < 32 {
        v |= digest[i];
        i += 1;
    }
    v == 0
}

/// CRC32C (Castagnoli), reflected form, initial/final xor `0xffff_ffff`.
pub fn crc32c(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    let mut i = 0;
    while i < bytes.len() {
        crc ^= bytes[i] as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0x82f6_3b78
            } else {
                crc >> 1
            };
            bit += 1;
        }
        i += 1;
    }
    !crc
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;

    const SLOT_CAPACITY: u64 = 16 * 1024 * 1024;

    fn identity(slot: u8) -> M1SourceIdentity {
        M1SourceIdentity::new(
            slot,
            1,
            2,
            M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as u64,
            [slot + 1; 32],
        )
        .unwrap()
    }
    fn state(record_generation: u64) -> M1BootControlState {
        M1BootControlState {
            record_generation,
            machine_policy_epoch: 7,
            machine_policy_digest: [9; 32],
            last_boot_attempt: 4,
            candidate_attempts_started: 0,
            last_good: Some(identity(0)),
            candidate: None,
            in_flight: None,
        }
    }
    fn page(generation: u64) -> [u8; M1_BOOT_CONTROL_RECORD_BYTES] {
        state(generation).encode(SLOT_CAPACITY).unwrap()
    }
    fn refresh_crc(bytes: &mut [u8; M1_BOOT_CONTROL_RECORD_BYTES]) {
        let crc = crc32c(&bytes[..M1_BOOT_CONTROL_CRC_OFFSET]);
        bytes[M1_BOOT_CONTROL_CRC_OFFSET..M1_BOOT_CONTROL_CRC_OFFSET + 4]
            .copy_from_slice(&crc.to_le_bytes());
    }

    #[test]
    fn round_trip_and_crc32c_vector() {
        let bytes = page(1);
        assert_eq!(
            M1BootControlPage::parse(&bytes, SLOT_CAPACITY)
                .unwrap()
                .state(),
            state(1)
        );
        assert_eq!(&bytes[..8], b"SOSBCTL2");
        assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 2);
        assert_eq!(crc32c(b"123456789"), 0xe306_9283);
    }

    #[test]
    fn rejects_v1_mixed_control_and_corrupt_envelopes() {
        let good = page(1);
        let mut cases = [good; 6];
        cases[0][..8].copy_from_slice(b"SOSBCTL1");
        cases[1][8] = 1;
        cases[2][14] = 0x80;
        cases[3][4088] ^= 1;
        cases[4][320] = 1;
        cases[5][4080] ^= 1;
        assert_eq!(
            M1BootControlPage::parse(&cases[0], SLOT_CAPACITY).unwrap_err(),
            M1BootControlError::InvalidMagic
        );
        assert!(matches!(
            M1BootControlPage::parse(&cases[1], SLOT_CAPACITY).unwrap_err(),
            M1BootControlError::UnsupportedVersion(1)
        ));
        assert_eq!(
            M1BootControlPage::parse(&cases[2], SLOT_CAPACITY).unwrap_err(),
            M1BootControlError::UnknownFlags
        );
        assert_eq!(
            M1BootControlPage::parse(&cases[3], SLOT_CAPACITY).unwrap_err(),
            M1BootControlError::InvalidCommitMarker
        );
        assert_eq!(
            M1BootControlPage::parse(&cases[4], SLOT_CAPACITY).unwrap_err(),
            M1BootControlError::NonZeroReserved
        );
        assert_eq!(
            M1BootControlPage::parse(&cases[5], SLOT_CAPACITY).unwrap_err(),
            M1BootControlError::CrcMismatch
        );
    }

    #[test]
    fn source_size_and_slot_capacity_are_bounded() {
        assert!(M1SourceIdentity::new(
            0,
            1,
            2,
            M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as u64 - 1,
            [1; 32]
        )
        .is_none());
        assert!(
            M1SourceIdentity::new(0, 1, 2, M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as u64, [1; 32])
                .is_some()
        );
        assert!(M1SourceIdentity::new(0, 1, 2, MAX_M1_BOOT_SOURCE_BYTES, [1; 32]).is_some());
        assert!(M1SourceIdentity::new(0, 1, 2, MAX_M1_BOOT_SOURCE_BYTES + 1, [1; 32]).is_none());
        let value = M1BootControlState {
            last_good: Some(
                M1SourceIdentity::new(0, 1, 2, M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as u64, [1; 32])
                    .unwrap(),
            ),
            ..state(1)
        };
        assert_eq!(
            value.encode(8191).unwrap_err(),
            M1BootControlError::SourceExceedsSlot
        );
        assert_eq!(
            value.encode(8192).unwrap().len(),
            M1_BOOT_CONTROL_RECORD_BYTES
        );
        let bytes = value.encode(8192).unwrap();
        assert_eq!(
            M1BootControlPage::parse(&bytes, 8191).unwrap_err(),
            M1BootControlError::SourceExceedsSlot
        );
        assert_eq!(
            M1BootControlPage::parse(&bytes, M1_BOOT_SOURCE_SLOT_OFFSET).unwrap_err(),
            M1BootControlError::InvalidSlotCapacity
        );
    }

    #[test]
    fn rejects_semantic_identity_and_in_flight_errors() {
        let mut value = state(1);
        value.candidate = Some(identity(0));
        assert_eq!(
            value.encode(SLOT_CAPACITY).unwrap_err(),
            M1BootControlError::DuplicateSlotIdentity
        );
        let mut value = state(1);
        value.candidate_attempts_started = 1;
        assert_eq!(
            value.encode(SLOT_CAPACITY).unwrap_err(),
            M1BootControlError::CandidateAttemptsWithoutCandidate
        );
        let mut value = state(1);
        value.in_flight = Some(M1InFlightState {
            boot_attempt: 3,
            identity: identity(0),
            source: M1InFlightSource::LastGood,
        });
        assert_eq!(
            value.encode(SLOT_CAPACITY).unwrap_err(),
            M1BootControlError::InFlightMismatch
        );
        let mut value = state(1);
        value.last_good = None;
        value.candidate = Some(identity(1));
        value.in_flight = Some(M1InFlightState {
            boot_attempt: 4,
            identity: identity(1),
            source: M1InFlightSource::Candidate,
        });
        assert_eq!(
            value.encode(SLOT_CAPACITY).unwrap_err(),
            M1BootControlError::InFlightMismatch
        );
    }

    #[test]
    fn parser_rejects_noncanonical_and_mismatched_identity_fields() {
        let mut bad_header = page(1);
        bad_header[10..12].copy_from_slice(&0u16.to_le_bytes());
        refresh_crc(&mut bad_header);
        assert_eq!(
            M1BootControlPage::parse(&bad_header, SLOT_CAPACITY).unwrap_err(),
            M1BootControlError::InvalidHeaderBytes
        );

        let mut absent_identity = page(1);
        absent_identity[144] = 1;
        refresh_crc(&mut absent_identity);
        assert_eq!(
            M1BootControlPage::parse(&absent_identity, SLOT_CAPACITY).unwrap_err(),
            M1BootControlError::IdentityReserved
        );

        let mut bad_identity = page(1);
        bad_identity[80] = 2;
        refresh_crc(&mut bad_identity);
        assert_eq!(
            M1BootControlPage::parse(&bad_identity, SLOT_CAPACITY).unwrap_err(),
            M1BootControlError::InvalidIdentity
        );

        let mut bad_flight = page(1);
        bad_flight[14] |= M1_BOOT_CONTROL_FLAG_IN_FLIGHT as u8;
        bad_flight[208..216].copy_from_slice(&4u64.to_le_bytes());
        encode_identity(&mut bad_flight, 216, identity(1));
        bad_flight[280] = 1;
        refresh_crc(&mut bad_flight);
        assert_eq!(
            M1BootControlPage::parse(&bad_flight, SLOT_CAPACITY).unwrap_err(),
            M1BootControlError::InFlightMismatch
        );
    }

    #[test]
    fn current_policy_selection_is_strict() {
        let one = page(1);
        let two = page(2);
        assert_eq!(
            select_for_policy(&one, &two, SLOT_CAPACITY, 7, [9; 32], 1)
                .unwrap()
                .state()
                .record_generation,
            2
        );
        assert!(matches!(
            select_for_policy(&one, &one, SLOT_CAPACITY, 7, [9; 32], 1),
            Err(M1BootControlSelectionError::AmbiguousGeneration)
        ));
        let mut bad = one;
        bad[0] = 0;
        assert_eq!(
            select_for_policy(&one, &bad, SLOT_CAPACITY, 7, [9; 32], 1)
                .unwrap()
                .state()
                .record_generation,
            1
        );
        assert_eq!(
            select_for_policy(&bad, &bad, SLOT_CAPACITY, 7, [9; 32], 1),
            Err(M1BootControlSelectionError::BothInvalid)
        );

        let mut stale_epoch = state(3);
        stale_epoch.machine_policy_epoch = 8;
        let stale_epoch = stale_epoch.encode(SLOT_CAPACITY).unwrap();
        assert_eq!(
            select_for_policy(&one, &stale_epoch, SLOT_CAPACITY, 7, [9; 32], 1)
                .unwrap()
                .state()
                .record_generation,
            1
        );
        let mut stale_digest = state(3);
        stale_digest.machine_policy_digest = [8; 32];
        let stale_digest = stale_digest.encode(SLOT_CAPACITY).unwrap();
        assert_eq!(
            select_for_policy(&one, &stale_digest, SLOT_CAPACITY, 7, [9; 32], 1)
                .unwrap()
                .state()
                .record_generation,
            1
        );
        let mut over_ceiling = state(3);
        over_ceiling.candidate = Some(identity(1));
        over_ceiling.candidate_attempts_started = 2;
        let over_ceiling = over_ceiling.encode(SLOT_CAPACITY).unwrap();
        assert_eq!(
            select_for_policy(&one, &over_ceiling, SLOT_CAPACITY, 7, [9; 32], 1)
                .unwrap()
                .state()
                .record_generation,
            1
        );
        assert_eq!(
            select_for_policy(&stale_epoch, &stale_digest, SLOT_CAPACITY, 7, [9; 32], 1),
            Err(M1BootControlSelectionError::BothInvalid)
        );
    }
}
