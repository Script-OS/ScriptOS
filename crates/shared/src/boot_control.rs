//! Authority-free wire contract for the protected A/B boot-control pages.
//!
//! This module only decodes and encodes the canonical 4096-byte record described by
//! `docs/interfaces/storage-formats/boot-slot-v1.1.md`.  It does not select a device, trust a
//! machine policy, authenticate a slot, or mint a boot capability.  Those decisions remain in
//! HiveBase.  In particular, the CRC and commit marker are integrity checks, not authentication.

use crate::boot_bundle::MAX_BOOT_BUNDLE_BYTES;

pub const BOOT_CONTROL_MAGIC: [u8; 8] = *b"SOSBCTL1";
pub const BOOT_CONTROL_VERSION: u16 = 1;
pub const BOOT_CONTROL_HEADER_BYTES: usize = 320;
pub const BOOT_CONTROL_RECORD_BYTES: usize = 4096;
pub const BOOT_CONTROL_CRC_OFFSET: usize = 4080;
pub const BOOT_CONTROL_MARKER_OFFSET: usize = 4088;
pub const BOOT_CONTROL_COMMIT_MARKER: [u8; 8] = *b"SOSCMT1!";
pub const BOOT_CONTROL_FLAG_LAST_GOOD: u16 = 1 << 0;
pub const BOOT_CONTROL_FLAG_CANDIDATE: u16 = 1 << 1;
pub const BOOT_CONTROL_FLAG_IN_FLIGHT: u16 = 1 << 2;
pub const BOOT_CONTROL_KNOWN_FLAGS: u16 =
    BOOT_CONTROL_FLAG_LAST_GOOD | BOOT_CONTROL_FLAG_CANDIDATE | BOOT_CONTROL_FLAG_IN_FLIGHT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootControlError {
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
    IdentityReserved,
    DuplicateSlotIdentity,
    CandidateAttemptsWithoutCandidate,
    InFlightMismatch,
    InvalidInFlightSource,
    CrcMismatch,
    InvalidCommitMarker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootSlotIdentity {
    physical_slot: u8,
    physical_slot_generation: u64,
    generation_sequence: u64,
    bundle_bytes: u64,
    bundle_digest: [u8; 32],
}

impl BootSlotIdentity {
    pub const fn new(
        physical_slot: u8,
        physical_slot_generation: u64,
        generation_sequence: u64,
        bundle_bytes: u64,
        bundle_digest: [u8; 32],
    ) -> Option<Self> {
        if (physical_slot > 1)
            || physical_slot_generation == 0
            || generation_sequence == 0
            || bundle_bytes == 0
            || bundle_bytes > MAX_BOOT_BUNDLE_BYTES as u64
            || digest_is_zero(&bundle_digest)
        {
            None
        } else {
            Some(Self {
                physical_slot,
                physical_slot_generation,
                generation_sequence,
                bundle_bytes,
                bundle_digest,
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
    pub const fn bundle_bytes(self) -> u64 {
        self.bundle_bytes
    }
    pub const fn bundle_digest(self) -> [u8; 32] {
        self.bundle_digest
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InFlightSource {
    LastGood,
    Candidate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InFlightState {
    pub boot_attempt: u64,
    pub identity: BootSlotIdentity,
    pub source: InFlightSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootControlState {
    pub record_generation: u64,
    pub machine_policy_epoch: u64,
    pub machine_policy_digest: [u8; 32],
    pub last_boot_attempt: u64,
    pub candidate_attempts_started: u32,
    pub last_good: Option<BootSlotIdentity>,
    pub candidate: Option<BootSlotIdentity>,
    pub in_flight: Option<InFlightState>,
}

impl BootControlState {
    pub fn validate(self) -> Result<(), BootControlError> {
        if self.record_generation == 0 || self.machine_policy_epoch == 0 {
            return Err(BootControlError::InvalidRecordGeneration);
        }
        if digest_is_zero(&self.machine_policy_digest) {
            return Err(BootControlError::InvalidPolicyIdentity);
        }
        validate_pair(self.last_good, self.candidate)?;
        if self.candidate.is_none() && self.candidate_attempts_started != 0 {
            return Err(BootControlError::CandidateAttemptsWithoutCandidate);
        }
        if let Some(in_flight) = self.in_flight {
            if in_flight.boot_attempt == 0 || in_flight.boot_attempt != self.last_boot_attempt {
                return Err(BootControlError::InFlightMismatch);
            }
            let expected = match in_flight.source {
                InFlightSource::LastGood => self.last_good,
                InFlightSource::Candidate => {
                    if self.candidate_attempts_started == 0 {
                        return Err(BootControlError::InFlightMismatch);
                    }
                    self.candidate
                }
            };
            if expected != Some(in_flight.identity) {
                return Err(BootControlError::InFlightMismatch);
            }
        }
        Ok(())
    }

    pub const fn flags(self) -> u16 {
        (if self.last_good.is_some() {
            BOOT_CONTROL_FLAG_LAST_GOOD
        } else {
            0
        }) | (if self.candidate.is_some() {
            BOOT_CONTROL_FLAG_CANDIDATE
        } else {
            0
        }) | (if self.in_flight.is_some() {
            BOOT_CONTROL_FLAG_IN_FLIGHT
        } else {
            0
        })
    }

    pub fn encode(self) -> Result<[u8; BOOT_CONTROL_RECORD_BYTES], BootControlError> {
        self.validate()?;
        let mut bytes = [0u8; BOOT_CONTROL_RECORD_BYTES];
        bytes[0..8].copy_from_slice(&BOOT_CONTROL_MAGIC);
        put_u16(&mut bytes, 8, BOOT_CONTROL_VERSION);
        put_u16(&mut bytes, 10, BOOT_CONTROL_HEADER_BYTES as u16);
        put_u16(&mut bytes, 12, BOOT_CONTROL_RECORD_BYTES as u16);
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
                InFlightSource::LastGood => 1,
                InFlightSource::Candidate => 2,
            };
        }
        let crc = crc32c(&bytes[..BOOT_CONTROL_CRC_OFFSET]);
        put_u32(&mut bytes, BOOT_CONTROL_CRC_OFFSET, crc);
        bytes[BOOT_CONTROL_MARKER_OFFSET..].copy_from_slice(&BOOT_CONTROL_COMMIT_MARKER);
        Ok(bytes)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootControlPage<'a> {
    state: BootControlState,
    bytes: &'a [u8],
}

impl<'a> BootControlPage<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, BootControlError> {
        if bytes.len() < BOOT_CONTROL_RECORD_BYTES {
            return Err(BootControlError::Truncated);
        }
        if bytes.len() != BOOT_CONTROL_RECORD_BYTES {
            return Err(BootControlError::InvalidRecordBytes);
        }
        if bytes[0..8] != BOOT_CONTROL_MAGIC {
            return Err(BootControlError::InvalidMagic);
        }
        let version = read_u16(bytes, 8);
        if version != BOOT_CONTROL_VERSION {
            return Err(BootControlError::UnsupportedVersion(version));
        }
        if read_u16(bytes, 10) as usize != BOOT_CONTROL_HEADER_BYTES {
            return Err(BootControlError::InvalidHeaderBytes);
        }
        if read_u16(bytes, 12) as usize != BOOT_CONTROL_RECORD_BYTES {
            return Err(BootControlError::InvalidRecordBytes);
        }
        let flags = read_u16(bytes, 14);
        if flags & !BOOT_CONTROL_KNOWN_FLAGS != 0 {
            return Err(BootControlError::UnknownFlags);
        }
        if bytes[76..80].iter().any(|x| *x != 0)
            || bytes[281..320].iter().any(|x| *x != 0)
            || bytes[320..4080].iter().any(|x| *x != 0)
            || bytes[4084..4088].iter().any(|x| *x != 0)
        {
            return Err(BootControlError::NonZeroReserved);
        }
        if bytes[BOOT_CONTROL_MARKER_OFFSET..] != BOOT_CONTROL_COMMIT_MARKER {
            return Err(BootControlError::InvalidCommitMarker);
        }
        if crc32c(&bytes[..BOOT_CONTROL_CRC_OFFSET]) != read_u32(bytes, BOOT_CONTROL_CRC_OFFSET) {
            return Err(BootControlError::CrcMismatch);
        }
        let mut policy_digest = [0u8; 32];
        policy_digest.copy_from_slice(&bytes[32..64]);
        let last_good =
            decode_flagged_identity(bytes, 80, flags & BOOT_CONTROL_FLAG_LAST_GOOD != 0)?;
        let candidate =
            decode_flagged_identity(bytes, 144, flags & BOOT_CONTROL_FLAG_CANDIDATE != 0)?;
        validate_pair(last_good, candidate)?;
        let attempts = read_u32(bytes, 72);
        if candidate.is_none() && attempts != 0 {
            return Err(BootControlError::CandidateAttemptsWithoutCandidate);
        }
        let in_flight = if flags & BOOT_CONTROL_FLAG_IN_FLIGHT != 0 {
            let boot_attempt = read_u64(bytes, 208);
            let identity = decode_identity(bytes, 216)?;
            let source = match bytes[280] {
                1 => InFlightSource::LastGood,
                2 => InFlightSource::Candidate,
                _ => return Err(BootControlError::InvalidInFlightSource),
            };
            Some(InFlightState {
                boot_attempt,
                identity,
                source,
            })
        } else {
            if bytes[208..280].iter().any(|x| *x != 0) || bytes[280] != 0 {
                return Err(BootControlError::InFlightMismatch);
            }
            None
        };
        let state = BootControlState {
            record_generation: read_u64(bytes, 16),
            machine_policy_epoch: read_u64(bytes, 24),
            machine_policy_digest: policy_digest,
            last_boot_attempt: read_u64(bytes, 64),
            candidate_attempts_started: attempts,
            last_good,
            candidate,
            in_flight,
        };
        state.validate()?;
        Ok(Self { state, bytes })
    }

    pub const fn state(self) -> BootControlState {
        self.state
    }
    pub fn bytes(self) -> &'a [u8] {
        self.bytes
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootControlSelectionError {
    BothInvalid,
    AmbiguousGeneration,
}

/// Select the only valid page, or the unique page with the greatest record generation.
/// Invalid pages are ignored only when the other page is valid; two valid pages at the same
/// generation are never resolved by byte comparison.
pub fn select_newest<'a>(
    first: &'a [u8],
    second: &'a [u8],
) -> Result<BootControlPage<'a>, BootControlSelectionError> {
    let left = BootControlPage::parse(first).ok();
    let right = BootControlPage::parse(second).ok();
    match (left, right) {
        (None, None) => Err(BootControlSelectionError::BothInvalid),
        (Some(page), None) | (None, Some(page)) => Ok(page),
        (Some(left), Some(right)) => match left
            .state
            .record_generation
            .cmp(&right.state.record_generation)
        {
            core::cmp::Ordering::Greater => Ok(left),
            core::cmp::Ordering::Less => Ok(right),
            core::cmp::Ordering::Equal => Err(BootControlSelectionError::AmbiguousGeneration),
        },
    }
}

fn validate_pair(
    last_good: Option<BootSlotIdentity>,
    candidate: Option<BootSlotIdentity>,
) -> Result<(), BootControlError> {
    if let (Some(left), Some(right)) = (last_good, candidate) {
        if left.physical_slot == right.physical_slot {
            return Err(BootControlError::DuplicateSlotIdentity);
        }
    }
    Ok(())
}

fn decode_flagged_identity(
    bytes: &[u8],
    offset: usize,
    present: bool,
) -> Result<Option<BootSlotIdentity>, BootControlError> {
    if !present {
        if bytes[offset..offset + 64].iter().any(|x| *x != 0) {
            return Err(BootControlError::IdentityReserved);
        }
        return Ok(None);
    }
    Ok(Some(decode_identity(bytes, offset)?))
}

fn decode_identity(bytes: &[u8], offset: usize) -> Result<BootSlotIdentity, BootControlError> {
    if bytes[offset + 1..offset + 8].iter().any(|x| *x != 0) {
        return Err(BootControlError::IdentityReserved);
    }
    BootSlotIdentity::new(
        bytes[offset],
        read_u64(bytes, offset + 8),
        read_u64(bytes, offset + 16),
        read_u64(bytes, offset + 24),
        read_array(bytes, offset + 32),
    )
    .ok_or(BootControlError::InvalidIdentity)
}

fn encode_identity(bytes: &mut [u8], offset: usize, identity: BootSlotIdentity) {
    bytes[offset] = identity.physical_slot;
    put_u64(bytes, offset + 8, identity.physical_slot_generation);
    put_u64(bytes, offset + 16, identity.generation_sequence);
    put_u64(bytes, offset + 24, identity.bundle_bytes);
    bytes[offset + 32..offset + 64].copy_from_slice(&identity.bundle_digest);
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

    fn identity(slot: u8) -> BootSlotIdentity {
        BootSlotIdentity::new(slot, 1, 2, 3, [slot + 1; 32]).unwrap()
    }
    fn state(record_generation: u64) -> BootControlState {
        BootControlState {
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
    fn page(generation: u64) -> [u8; 4096] {
        state(generation).encode().unwrap()
    }

    #[test]
    fn round_trip_and_crc32c_vector() {
        let bytes = page(1);
        assert_eq!(BootControlPage::parse(&bytes).unwrap().state(), state(1));
        assert_eq!(crc32c(b"123456789"), 0xe306_9283);
    }
    #[test]
    fn rejects_header_marker_crc_padding_and_flags() {
        let good = page(1);
        let mut cases = [good; 6];
        cases[0][0] ^= 1;
        cases[1][8] = 2;
        cases[2][14] = 0x80;
        cases[3][4088] ^= 1;
        cases[4][320] = 1;
        cases[5][4080] ^= 1;
        assert_eq!(
            BootControlPage::parse(&cases[0]).unwrap_err(),
            BootControlError::InvalidMagic
        );
        assert!(matches!(
            BootControlPage::parse(&cases[1]).unwrap_err(),
            BootControlError::UnsupportedVersion(_)
        ));
        assert_eq!(
            BootControlPage::parse(&cases[2]).unwrap_err(),
            BootControlError::UnknownFlags
        );
        assert_eq!(
            BootControlPage::parse(&cases[3]).unwrap_err(),
            BootControlError::InvalidCommitMarker
        );
        assert_eq!(
            BootControlPage::parse(&cases[4]).unwrap_err(),
            BootControlError::NonZeroReserved
        );
        assert_eq!(
            BootControlPage::parse(&cases[5]).unwrap_err(),
            BootControlError::CrcMismatch
        );
    }
    #[test]
    fn rejects_semantic_identity_and_inflight_errors() {
        assert!(
            BootSlotIdentity::new(0, 1, 2, MAX_BOOT_BUNDLE_BYTES as u64 + 1, [1; 32]).is_none()
        );
        let mut value = state(1);
        value.candidate = Some(identity(0));
        assert_eq!(
            value.encode().unwrap_err(),
            BootControlError::DuplicateSlotIdentity
        );
        let mut value = state(1);
        value.candidate_attempts_started = 1;
        assert_eq!(
            value.encode().unwrap_err(),
            BootControlError::CandidateAttemptsWithoutCandidate
        );
        let mut value = state(1);
        value.in_flight = Some(InFlightState {
            boot_attempt: 3,
            identity: identity(0),
            source: InFlightSource::LastGood,
        });
        assert_eq!(
            value.encode().unwrap_err(),
            BootControlError::InFlightMismatch
        );
        let mut value = state(1);
        value.last_good = None;
        value.candidate = Some(identity(1));
        value.in_flight = Some(InFlightState {
            boot_attempt: 4,
            identity: identity(1),
            source: InFlightSource::Candidate,
        });
        assert_eq!(
            value.encode().unwrap_err(),
            BootControlError::InFlightMismatch
        );
    }

    #[test]
    fn parser_rejects_noncanonical_header_and_absent_identity_bytes() {
        fn refresh_crc(bytes: &mut [u8; BOOT_CONTROL_RECORD_BYTES]) {
            let crc = crc32c(&bytes[..BOOT_CONTROL_CRC_OFFSET]);
            bytes[BOOT_CONTROL_CRC_OFFSET..BOOT_CONTROL_CRC_OFFSET + 4]
                .copy_from_slice(&crc.to_le_bytes());
        }

        let mut bad_header = page(1);
        bad_header[10..12].copy_from_slice(&0u16.to_le_bytes());
        refresh_crc(&mut bad_header);
        assert_eq!(
            BootControlPage::parse(&bad_header).unwrap_err(),
            BootControlError::InvalidHeaderBytes
        );

        let mut bad_record = page(1);
        bad_record[12..14].copy_from_slice(&2048u16.to_le_bytes());
        refresh_crc(&mut bad_record);
        assert_eq!(
            BootControlPage::parse(&bad_record).unwrap_err(),
            BootControlError::InvalidRecordBytes
        );

        let mut absent_candidate = page(1);
        absent_candidate[144] = 1;
        refresh_crc(&mut absent_candidate);
        assert_eq!(
            BootControlPage::parse(&absent_candidate).unwrap_err(),
            BootControlError::IdentityReserved
        );

        let mut identity_reserved = page(1);
        identity_reserved[81] = 1;
        refresh_crc(&mut identity_reserved);
        assert_eq!(
            BootControlPage::parse(&identity_reserved).unwrap_err(),
            BootControlError::IdentityReserved
        );
    }
    #[test]
    fn newest_selection_is_strict() {
        let one = page(1);
        let two = page(2);
        assert_eq!(
            select_newest(&one, &two).unwrap().state().record_generation,
            2
        );
        assert!(matches!(
            select_newest(&one, &one),
            Err(BootControlSelectionError::AmbiguousGeneration)
        ));
        let mut bad = one;
        bad[0] = 0;
        assert_eq!(
            select_newest(&one, &bad).unwrap().state().record_generation,
            1
        );
        assert_eq!(
            select_newest(&bad, &bad),
            Err(BootControlSelectionError::BothInvalid)
        );
    }
}
