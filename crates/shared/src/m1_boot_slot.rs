//! Canonical protected A/B M1 boot slot v2 contract.
//!
//! Header parsing and source validation are authority-free. With `boot-auth`, the strict
//! Ed25519 check uses only a caller-owned [`TrustedBootRoster`]; disk bytes cannot add trust.

#[cfg(feature = "boot-auth")]
use crate::boot_slot::TrustedBootRoster;
use crate::m1_boot_source::MAX_M1_BOOT_SOURCE_BYTES;
use crate::m1_boot_source::{M1BootSourceError, M1BootSourcePolicy, M1BootSourceView};

pub const M1_BOOT_SLOT_MAGIC: [u8; 8] = *b"SOSSLOT2";
pub const M1_BOOT_SLOT_VERSION: u16 = 2;
pub const M1_BOOT_SLOT_HEADER_BYTES: usize = 256;
pub const M1_BOOT_SLOT_HEADER_BLOCK_BYTES: usize = 4096;
pub const M1_BOOT_SLOT_SOURCE_OFFSET: u64 = 4096;
pub const M1_BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519: u16 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum M1BootSlotError {
    Truncated,
    InvalidMagic,
    UnsupportedVersion(u16),
    UnsupportedSignatureAlgorithm(u16),
    InvalidHeader,
    UnknownFlags,
    NonZeroReserved,
    SlotCapacityMismatch,
    SourceRangeInvalid,
    ZeroKeyId,
    ZeroSourceDigest,
    UnknownSigningKey,
    InvalidVerifyingKey,
    SignatureMismatch,
    SourceLengthMismatch,
    SourceSequenceMismatch,
    InnerSource(M1BootSourceError),
}

impl From<M1BootSourceError> for M1BootSlotError {
    fn from(error: M1BootSourceError) -> Self {
        Self::InnerSource(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M1BootSlotHeader {
    pub slot_bytes: u64,
    pub physical_slot_generation: u64,
    pub generation_sequence: u64,
    pub source_offset: u64,
    pub source_bytes: u64,
    pub signing_key_id: [u8; 32],
    pub source_digest: [u8; 32],
    pub signature: [u8; 64],
}

#[derive(Clone, Copy, Debug)]
pub struct M1BootSlotHeaderView<'a> {
    block: &'a [u8],
    header: M1BootSlotHeader,
}

impl<'a> M1BootSlotHeaderView<'a> {
    pub fn parse(block: &'a [u8], physical_slot_bytes: u64) -> Result<Self, M1BootSlotError> {
        if block.len() < M1_BOOT_SLOT_HEADER_BLOCK_BYTES {
            return Err(M1BootSlotError::Truncated);
        }
        if block.len() != M1_BOOT_SLOT_HEADER_BLOCK_BYTES {
            return Err(M1BootSlotError::InvalidHeader);
        }
        if block[0..8] != M1_BOOT_SLOT_MAGIC {
            return Err(M1BootSlotError::InvalidMagic);
        }
        let version = read_u16(block, 8)?;
        if version != M1_BOOT_SLOT_VERSION {
            return Err(M1BootSlotError::UnsupportedVersion(version));
        }
        if read_u16(block, 10)? as usize != M1_BOOT_SLOT_HEADER_BYTES {
            return Err(M1BootSlotError::InvalidHeader);
        }
        let algorithm = read_u16(block, 12)?;
        if algorithm != M1_BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519 {
            return Err(M1BootSlotError::UnsupportedSignatureAlgorithm(algorithm));
        }
        if read_u16(block, 14)? != 0 {
            return Err(M1BootSlotError::UnknownFlags);
        }
        if read_u64(block, 56)? != 0 || !all_zero(&block[192..]) {
            return Err(M1BootSlotError::NonZeroReserved);
        }

        let mut signing_key_id = [0; 32];
        signing_key_id.copy_from_slice(&block[64..96]);
        let mut source_digest = [0; 32];
        source_digest.copy_from_slice(&block[96..128]);
        let mut signature = [0; 64];
        signature.copy_from_slice(&block[128..192]);
        let header = M1BootSlotHeader {
            slot_bytes: read_u64(block, 16)?,
            physical_slot_generation: read_u64(block, 24)?,
            generation_sequence: read_u64(block, 32)?,
            source_offset: read_u64(block, 40)?,
            source_bytes: read_u64(block, 48)?,
            signing_key_id,
            source_digest,
            signature,
        };
        if header.slot_bytes != physical_slot_bytes {
            return Err(M1BootSlotError::SlotCapacityMismatch);
        }
        if header.physical_slot_generation == 0 || header.generation_sequence == 0 {
            return Err(M1BootSlotError::InvalidHeader);
        }
        let source_end = header.source_offset.checked_add(header.source_bytes);
        if header.source_offset != M1_BOOT_SLOT_SOURCE_OFFSET
            || header.source_bytes < M1_BOOT_SLOT_HEADER_BLOCK_BYTES as u64
            || header.source_bytes > MAX_M1_BOOT_SOURCE_BYTES
            || header.slot_bytes < M1_BOOT_SLOT_SOURCE_OFFSET
            || source_end.is_none_or(|end| end > header.slot_bytes)
        {
            return Err(M1BootSlotError::SourceRangeInvalid);
        }
        if is_zero(&header.signing_key_id) {
            return Err(M1BootSlotError::ZeroKeyId);
        }
        if is_zero(&header.source_digest) {
            return Err(M1BootSlotError::ZeroSourceDigest);
        }
        Ok(Self { block, header })
    }

    pub const fn header(self) -> M1BootSlotHeader {
        self.header
    }

    /// The fixed v1-compatible signed prefix, exactly `[0, 128)`.
    pub fn signed_prefix(self) -> &'a [u8] {
        &self.block[..128]
    }
}

/// Strictly authenticate a canonical slot header using HiveBase's caller-supplied roster.
/// The returned header remains a data fact and does not mint boot authority.
#[cfg(feature = "boot-auth")]
pub fn authenticate_m1_boot_slot_header(
    header_block: &[u8],
    physical_slot_bytes: u64,
    roster: TrustedBootRoster<'_>,
) -> Result<M1BootSlotHeader, M1BootSlotError> {
    use ed25519_dalek::{Signature, VerifyingKey};

    let view = M1BootSlotHeaderView::parse(header_block, physical_slot_bytes)?;
    let header = view.header();
    let trusted_key = roster
        .find(&header.signing_key_id)
        .ok_or(M1BootSlotError::UnknownSigningKey)?;
    let verifying_key = VerifyingKey::from_bytes(&trusted_key.public_key())
        .map_err(|_| M1BootSlotError::InvalidVerifyingKey)?;
    verifying_key
        .verify_strict(
            view.signed_prefix(),
            &Signature::from_bytes(&header.signature),
        )
        .map_err(|_| M1BootSlotError::SignatureMismatch)?;
    Ok(header)
}

/// Verify the exact source against the authenticated header and the caller's machine-approved
/// M1 policy. This validates source and local bundle digests plus every canonical source rule.
pub fn verify_m1_boot_slot_payload<'a>(
    header: M1BootSlotHeader,
    source: &'a [u8],
    policy: M1BootSourcePolicy,
) -> Result<M1BootSourceView<'a>, M1BootSlotError> {
    if source.len() as u64 != header.source_bytes {
        return Err(M1BootSlotError::SourceLengthMismatch);
    }
    if header.source_offset != M1_BOOT_SLOT_SOURCE_OFFSET
        || header.source_bytes < M1_BOOT_SLOT_HEADER_BLOCK_BYTES as u64
        || header.source_bytes > MAX_M1_BOOT_SOURCE_BYTES
        || header
            .source_offset
            .checked_add(header.source_bytes)
            .is_none_or(|end| end > header.slot_bytes)
    {
        return Err(M1BootSlotError::SourceRangeInvalid);
    }
    if policy.generation_sequence != header.generation_sequence {
        return Err(M1BootSlotError::SourceSequenceMismatch);
    }
    if policy.protected_slot_bytes != header.slot_bytes {
        return Err(M1BootSlotError::SlotCapacityMismatch);
    }
    Ok(M1BootSourceView::parse(
        source,
        policy,
        &header.source_digest,
    )?)
}

fn exact_slice(bytes: &[u8], offset: usize, length: usize) -> Result<&[u8], M1BootSlotError> {
    let end = offset
        .checked_add(length)
        .ok_or(M1BootSlotError::Truncated)?;
    bytes.get(offset..end).ok_or(M1BootSlotError::Truncated)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, M1BootSlotError> {
    let field = exact_slice(bytes, offset, 2)?;
    Ok(u16::from_le_bytes([field[0], field[1]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, M1BootSlotError> {
    let field = exact_slice(bytes, offset, 8)?;
    Ok(u64::from_le_bytes([
        field[0], field[1], field[2], field[3], field[4], field[5], field[6], field[7],
    ]))
}

fn is_zero(bytes: &[u8; 32]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}
fn all_zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::boot_bundle::{
        boot_bundle_digest, BootObjectKind, BOOT_BUNDLE_HEADER_BYTES, BOOT_BUNDLE_MAGIC,
        BOOT_BUNDLE_VERSION, BOOT_OBJECT_RECORD_BYTES, BOOT_PAYLOAD_ALIGNMENT,
        BOOT_ROOT_RECORD_BYTES, ROOT_FLAG_PM_GENESIS,
    };
    use crate::m1_boot_source::{
        m1_boot_source_digest, M1_BOOT_SOURCE_HEADER_BYTES, M1_BOOT_SOURCE_MAGIC,
        M1_BOOT_SOURCE_VERSION,
    };
    use std::vec;
    use std::vec::Vec;

    const SLOT_BYTES: u64 = 64 * 1024;

    fn put_u16(bytes: &mut [u8], at: usize, value: u16) {
        bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }
    fn put_u32(bytes: &mut [u8], at: usize, value: u32) {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    fn put_u64(bytes: &mut [u8], at: usize, value: u64) {
        bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn bundle(sequence: u64) -> Vec<u8> {
        let roots = BOOT_BUNDLE_HEADER_BYTES;
        let objects = roots + BOOT_ROOT_RECORD_BYTES;
        let count = 6usize;
        let payload = (objects + count * BOOT_OBJECT_RECORD_BYTES + BOOT_PAYLOAD_ALIGNMENT - 1)
            & !(BOOT_PAYLOAD_ALIGNMENT - 1);
        let kinds = [
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
            BootObjectKind::KernelBootstrapPlan,
            BootObjectKind::KernelImageBytes,
        ];
        let contents: [&[u8]; 6] = [b"p", b"e", b"h", b"r", b"k", b"i"];
        let mut bytes = vec![0u8; payload];
        let mut next = payload;
        for index in 0..count {
            let record = objects + index * BOOT_OBJECT_RECORD_BYTES;
            put_u16(&mut bytes, record, kinds[index].raw());
            put_u64(&mut bytes, record + 8, next as u64);
            put_u64(&mut bytes, record + 16, contents[index].len() as u64);
            bytes[record + 24..record + 56].fill(index as u8 + 1);
            bytes.extend_from_slice(contents[index]);
            bytes.resize((bytes.len() + 7) & !7, 0);
            next = bytes.len();
        }
        bytes[0..8].copy_from_slice(&BOOT_BUNDLE_MAGIC);
        put_u16(&mut bytes, 8, BOOT_BUNDLE_VERSION);
        put_u16(&mut bytes, 10, BOOT_BUNDLE_HEADER_BYTES as u16);
        let length = bytes.len() as u64;
        put_u64(&mut bytes, 16, length);
        put_u64(&mut bytes, 24, sequence);
        put_u32(&mut bytes, 32, 1);
        put_u32(&mut bytes, 40, count as u32);
        put_u64(&mut bytes, 48, roots as u64);
        put_u64(&mut bytes, 56, objects as u64);
        put_u64(&mut bytes, 64, objects as u64);
        put_u64(&mut bytes, 72, payload as u64);
        put_u64(&mut bytes, 80, length - payload as u64);
        put_u64(&mut bytes, roots, 1);
        put_u32(&mut bytes, roots + 8, ROOT_FLAG_PM_GENESIS);
        put_u32(&mut bytes, roots + 12, 1);
        put_u32(&mut bytes, roots + 20, 1);
        put_u32(&mut bytes, roots + 24, 2);
        bytes
    }

    fn source(sequence: u64) -> Vec<u8> {
        let system = bundle(sequence);
        let normal = bundle(sequence);
        let normal_offset = (4096 + system.len() + 4095) & !4095;
        let mut bytes = vec![0u8; normal_offset + normal.len()];
        bytes[0..8].copy_from_slice(&M1_BOOT_SOURCE_MAGIC);
        put_u16(&mut bytes, 8, M1_BOOT_SOURCE_VERSION);
        put_u16(&mut bytes, 10, M1_BOOT_SOURCE_HEADER_BYTES as u16);
        let source_length = bytes.len() as u64;
        put_u64(&mut bytes, 16, source_length);
        put_u64(&mut bytes, 24, sequence);
        bytes[32..64].fill(3);
        put_u64(&mut bytes, 64, 10);
        put_u64(&mut bytes, 72, 11);
        put_u64(&mut bytes, 80, 4096);
        put_u64(&mut bytes, 88, system.len() as u64);
        bytes[96..128].copy_from_slice(&boot_bundle_digest(&system));
        put_u64(&mut bytes, 128, normal_offset as u64);
        put_u64(&mut bytes, 136, normal.len() as u64);
        bytes[144..176].copy_from_slice(&boot_bundle_digest(&normal));
        bytes[4096..4096 + system.len()].copy_from_slice(&system);
        bytes[normal_offset..].copy_from_slice(&normal);
        bytes
    }

    fn policy() -> M1BootSourcePolicy {
        M1BootSourcePolicy {
            generation_sequence: 7,
            topology_policy_digest: [3; 32],
            system_workspace_id: 10,
            normal_workspace_id: 11,
            protected_slot_bytes: SLOT_BYTES,
        }
    }

    fn unsigned_header(source: &[u8]) -> Vec<u8> {
        let mut block = vec![0u8; M1_BOOT_SLOT_HEADER_BLOCK_BYTES];
        block[0..8].copy_from_slice(&M1_BOOT_SLOT_MAGIC);
        put_u16(&mut block, 8, M1_BOOT_SLOT_VERSION);
        put_u16(&mut block, 10, M1_BOOT_SLOT_HEADER_BYTES as u16);
        put_u16(&mut block, 12, M1_BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519);
        put_u64(&mut block, 16, SLOT_BYTES);
        put_u64(&mut block, 24, 2);
        put_u64(&mut block, 32, 7);
        put_u64(&mut block, 40, M1_BOOT_SLOT_SOURCE_OFFSET);
        put_u64(&mut block, 48, source.len() as u64);
        block[64..96].fill(0xA5);
        block[96..128].copy_from_slice(&m1_boot_source_digest(source));
        block
    }

    #[test]
    fn header_is_strict_v2_and_bounds_source_by_slot_and_format() {
        let source = source(7);
        let block = unsigned_header(&source);
        let parsed = M1BootSlotHeaderView::parse(&block, SLOT_BYTES).unwrap();
        assert_eq!(parsed.header().generation_sequence, 7);
        assert_eq!(parsed.signed_prefix().len(), 128);

        let mut legacy = block.clone();
        legacy[0..8].copy_from_slice(b"SOSSLOT1");
        assert_eq!(
            M1BootSlotHeaderView::parse(&legacy, SLOT_BYTES).unwrap_err(),
            M1BootSlotError::InvalidMagic
        );

        let mut too_large = block.clone();
        put_u64(&mut too_large, 48, MAX_M1_BOOT_SOURCE_BYTES + 1);
        assert_eq!(
            M1BootSlotHeaderView::parse(&too_large, SLOT_BYTES).unwrap_err(),
            M1BootSlotError::SourceRangeInvalid
        );

        let mut too_short = block.clone();
        put_u64(
            &mut too_short,
            48,
            M1_BOOT_SLOT_HEADER_BLOCK_BYTES as u64 - 1,
        );
        assert_eq!(
            M1BootSlotHeaderView::parse(&too_short, SLOT_BYTES).unwrap_err(),
            M1BootSlotError::SourceRangeInvalid
        );

        let mut reserved = block;
        reserved[56] = 1;
        assert_eq!(
            M1BootSlotHeaderView::parse(&reserved, SLOT_BYTES).unwrap_err(),
            M1BootSlotError::NonZeroReserved
        );
    }

    #[test]
    fn source_verification_binds_digest_policy_sequence_and_length() {
        let source = source(7);
        let header = M1BootSlotHeaderView::parse(&unsigned_header(&source), SLOT_BYTES)
            .unwrap()
            .header();
        let view = verify_m1_boot_slot_payload(header, &source, policy()).unwrap();
        assert_eq!(view.generation_sequence(), 7);
        assert_eq!(view.system_workspace_id(), 10);

        let mut tampered = source.clone();
        tampered[4096] ^= 1;
        assert!(matches!(
            verify_m1_boot_slot_payload(header, &tampered, policy()),
            Err(M1BootSlotError::InnerSource(
                M1BootSourceError::OuterDigestMismatch
            ))
        ));

        let mut wrong_policy = policy();
        wrong_policy.topology_policy_digest = [4; 32];
        assert!(matches!(
            verify_m1_boot_slot_payload(header, &source, wrong_policy),
            Err(M1BootSlotError::InnerSource(
                M1BootSourceError::TopologyMismatch
            ))
        ));
        wrong_policy = policy();
        wrong_policy.system_workspace_id = 12;
        assert!(matches!(
            verify_m1_boot_slot_payload(header, &source, wrong_policy),
            Err(M1BootSlotError::InnerSource(
                M1BootSourceError::WorkspaceIdMismatch
            ))
        ));
        wrong_policy = policy();
        wrong_policy.generation_sequence = 8;
        assert_eq!(
            verify_m1_boot_slot_payload(header, &source, wrong_policy).unwrap_err(),
            M1BootSlotError::SourceSequenceMismatch
        );
        assert_eq!(
            verify_m1_boot_slot_payload(header, &source[..source.len() - 1], policy()).unwrap_err(),
            M1BootSlotError::SourceLengthMismatch
        );
        wrong_policy = policy();
        wrong_policy.protected_slot_bytes += 4096;
        assert_eq!(
            verify_m1_boot_slot_payload(header, &source, wrong_policy).unwrap_err(),
            M1BootSlotError::SlotCapacityMismatch
        );
    }

    #[cfg(feature = "boot-auth")]
    #[test]
    fn strict_signature_uses_only_the_supplied_roster() {
        use crate::boot_slot::{TrustedBootKey, TrustedBootRoster};
        use ed25519_dalek::{Signer, SigningKey};

        let source = source(7);
        let signing = SigningKey::from_bytes(&[0x42; 32]);
        let mut block = unsigned_header(&source);
        let signature = signing.sign(&block[..128]).to_bytes();
        block[128..192].copy_from_slice(&signature);
        let trusted = TrustedBootKey::new([0xA5; 32], signing.verifying_key().to_bytes()).unwrap();
        let trusted_keys = [trusted];
        let roster = TrustedBootRoster::new(9, &trusted_keys).unwrap();
        assert_eq!(
            authenticate_m1_boot_slot_header(&block, SLOT_BYTES, roster)
                .unwrap()
                .source_bytes,
            source.len() as u64
        );

        let outsider = TrustedBootKey::new([0xB6; 32], signing.verifying_key().to_bytes()).unwrap();
        let outsider_keys = [outsider];
        let outsider_roster = TrustedBootRoster::new(9, &outsider_keys).unwrap();
        assert_eq!(
            authenticate_m1_boot_slot_header(&block, SLOT_BYTES, outsider_roster),
            Err(M1BootSlotError::UnknownSigningKey)
        );
    }
}
