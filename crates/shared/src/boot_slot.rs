//! Canonical protected A/B boot slot v1 contract.
//!
//! Parsing is always available and authority-free.  The `boot-auth` feature adds the pure strict
//! Ed25519/BLAKE3 mechanism used by HiveBase; the trusted roster and current boot-attempt facts
//! must still come from HiveBase machine-generation authority, never from disk bytes.

use crate::boot_bundle::{BootBundleError, MAX_BOOT_BUNDLE_BYTES};
#[cfg(feature = "boot-auth")]
use crate::boot_bundle::{BootBundleView, BOOT_BUNDLE_DIGEST_DOMAIN};

pub const BOOT_SLOT_MAGIC: [u8; 8] = *b"SOSSLOT1";
pub const BOOT_SLOT_VERSION: u16 = 1;
pub const BOOT_SLOT_HEADER_BYTES: usize = 256;
pub const BOOT_SLOT_HEADER_BLOCK_BYTES: usize = 4096;
pub const BOOT_SLOT_BUNDLE_OFFSET: u64 = 4096;
pub const BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519: u16 = 1;
pub const MAX_TRUSTED_BOOT_KEYS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootSlotError {
    Truncated,
    InvalidMagic,
    UnsupportedVersion(u16),
    UnsupportedSignatureAlgorithm(u16),
    InvalidHeader,
    UnknownFlags,
    NonZeroReserved,
    SlotCapacityMismatch,
    BundleRangeInvalid,
    ZeroKeyId,
    ZeroBundleDigest,
    InvalidTrustRoster,
    UnknownSigningKey,
    InvalidVerifyingKey,
    SignatureMismatch,
    BundleDigestMismatch,
    BundleLengthMismatch,
    BundleSequenceMismatch,
    InnerBundle(BootBundleError),
}

impl From<BootBundleError> for BootSlotError {
    fn from(error: BootBundleError) -> Self {
        Self::InnerBundle(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootSlotHeader {
    pub slot_bytes: u64,
    pub physical_slot_generation: u64,
    pub generation_sequence: u64,
    pub bundle_offset: u64,
    pub bundle_bytes: u64,
    pub signing_key_id: [u8; 32],
    pub bundle_digest: [u8; 32],
    pub signature: [u8; 64],
}

#[derive(Clone, Copy, Debug)]
pub struct BootSlotHeaderView<'a> {
    block: &'a [u8],
    header: BootSlotHeader,
}

impl<'a> BootSlotHeaderView<'a> {
    pub fn parse(block: &'a [u8], physical_slot_bytes: u64) -> Result<Self, BootSlotError> {
        if block.len() < BOOT_SLOT_HEADER_BLOCK_BYTES {
            return Err(BootSlotError::Truncated);
        }
        if block.len() != BOOT_SLOT_HEADER_BLOCK_BYTES {
            return Err(BootSlotError::InvalidHeader);
        }
        if block[0..8] != BOOT_SLOT_MAGIC {
            return Err(BootSlotError::InvalidMagic);
        }
        let version = read_u16(block, 8)?;
        if version != BOOT_SLOT_VERSION {
            return Err(BootSlotError::UnsupportedVersion(version));
        }
        if read_u16(block, 10)? as usize != BOOT_SLOT_HEADER_BYTES {
            return Err(BootSlotError::InvalidHeader);
        }
        let algorithm = read_u16(block, 12)?;
        if algorithm != BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519 {
            return Err(BootSlotError::UnsupportedSignatureAlgorithm(algorithm));
        }
        if read_u16(block, 14)? != 0 {
            return Err(BootSlotError::UnknownFlags);
        }
        if read_u64(block, 56)? != 0 || !all_zero(&block[192..]) {
            return Err(BootSlotError::NonZeroReserved);
        }

        let mut signing_key_id = [0u8; 32];
        signing_key_id.copy_from_slice(&block[64..96]);
        let mut bundle_digest = [0u8; 32];
        bundle_digest.copy_from_slice(&block[96..128]);
        let mut signature = [0u8; 64];
        signature.copy_from_slice(&block[128..192]);
        let header = BootSlotHeader {
            slot_bytes: read_u64(block, 16)?,
            physical_slot_generation: read_u64(block, 24)?,
            generation_sequence: read_u64(block, 32)?,
            bundle_offset: read_u64(block, 40)?,
            bundle_bytes: read_u64(block, 48)?,
            signing_key_id,
            bundle_digest,
            signature,
        };
        if header.slot_bytes != physical_slot_bytes {
            return Err(BootSlotError::SlotCapacityMismatch);
        }
        if header.physical_slot_generation == 0 || header.generation_sequence == 0 {
            return Err(BootSlotError::InvalidHeader);
        }
        if header.bundle_offset != BOOT_SLOT_BUNDLE_OFFSET
            || header.slot_bytes < BOOT_SLOT_BUNDLE_OFFSET
            || header.bundle_bytes == 0
            || header.bundle_bytes > MAX_BOOT_BUNDLE_BYTES as u64
            || header
                .bundle_offset
                .checked_add(header.bundle_bytes)
                .is_none_or(|end| end > header.slot_bytes)
        {
            return Err(BootSlotError::BundleRangeInvalid);
        }
        if digest_is_zero(&header.signing_key_id) {
            return Err(BootSlotError::ZeroKeyId);
        }
        if digest_is_zero(&header.bundle_digest) {
            return Err(BootSlotError::ZeroBundleDigest);
        }
        Ok(Self { block, header })
    }

    pub const fn header(self) -> BootSlotHeader {
        self.header
    }

    pub fn signed_prefix(self) -> &'a [u8] {
        &self.block[..128]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrustedBootKey {
    key_id: [u8; 32],
    public_key: [u8; 32],
}

impl TrustedBootKey {
    pub const fn new(key_id: [u8; 32], public_key: [u8; 32]) -> Option<Self> {
        if digest_is_zero(&key_id) || digest_is_zero(&public_key) {
            None
        } else {
            Some(Self { key_id, public_key })
        }
    }

    pub const fn key_id(self) -> [u8; 32] {
        self.key_id
    }

    pub const fn public_key(self) -> [u8; 32] {
        self.public_key
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TrustedBootRoster<'a> {
    trust_policy_epoch: u64,
    keys: &'a [TrustedBootKey],
}

impl<'a> TrustedBootRoster<'a> {
    pub fn new(trust_policy_epoch: u64, keys: &'a [TrustedBootKey]) -> Result<Self, BootSlotError> {
        if trust_policy_epoch == 0 || keys.is_empty() || keys.len() > MAX_TRUSTED_BOOT_KEYS {
            return Err(BootSlotError::InvalidTrustRoster);
        }
        for index in 0..keys.len() {
            for previous in 0..index {
                if keys[index].key_id == keys[previous].key_id {
                    return Err(BootSlotError::InvalidTrustRoster);
                }
            }
        }
        Ok(Self {
            trust_policy_epoch,
            keys,
        })
    }

    pub const fn trust_policy_epoch(self) -> u64 {
        self.trust_policy_epoch
    }

    pub const fn key_count(self) -> usize {
        self.keys.len()
    }

    /// Validate every configured public key before a machine policy can reach protected I/O.
    #[cfg(feature = "boot-auth")]
    pub fn validate_verifying_keys(self) -> Result<(), BootSlotError> {
        use ed25519_dalek::VerifyingKey;

        for key in self.keys {
            VerifyingKey::from_bytes(&key.public_key)
                .map_err(|_| BootSlotError::InvalidVerifyingKey)?;
        }
        Ok(())
    }

    #[cfg(feature = "boot-auth")]
    pub(crate) fn find(self, key_id: &[u8; 32]) -> Option<TrustedBootKey> {
        self.keys.iter().copied().find(|key| key.key_id == *key_id)
    }
}

/// Strictly authenticate only the canonical slot header. The returned header is a data fact, not
/// an authority: HiveBase must immediately wrap it in its private attempt-bound candidate type.
/// Payload bytes are deliberately absent so selection cannot allocate from an unsigned length.
#[cfg(feature = "boot-auth")]
pub fn authenticate_boot_slot_header(
    header_block: &[u8],
    physical_slot_bytes: u64,
    roster: TrustedBootRoster<'_>,
) -> Result<BootSlotHeader, BootSlotError> {
    use ed25519_dalek::{Signature, VerifyingKey};

    let view = BootSlotHeaderView::parse(header_block, physical_slot_bytes)?;
    let header = view.header();
    let trusted_key = roster
        .find(&header.signing_key_id)
        .ok_or(BootSlotError::UnknownSigningKey)?;
    let verifying_key = VerifyingKey::from_bytes(&trusted_key.public_key)
        .map_err(|_| BootSlotError::InvalidVerifyingKey)?;
    let signature = Signature::from_bytes(&header.signature);
    verifying_key
        .verify_strict(view.signed_prefix(), &signature)
        .map_err(|_| BootSlotError::SignatureMismatch)?;
    Ok(header)
}

/// Verify the selected payload against an already authenticated header. This pure mechanism does
/// not mint an authenticity receipt; only HiveBase's attempt-bound authority may do that after the
/// durable InFlight transition.
#[cfg(feature = "boot-auth")]
pub fn verify_boot_slot_payload(
    header: BootSlotHeader,
    bundle: &[u8],
) -> Result<(), BootSlotError> {
    if bundle.len() as u64 != header.bundle_bytes {
        return Err(BootSlotError::BundleLengthMismatch);
    }
    let digest = bundle_digest(bundle);
    if !constant_time_eq::constant_time_eq_32(&digest, &header.bundle_digest) {
        return Err(BootSlotError::BundleDigestMismatch);
    }
    let inner = BootBundleView::parse(bundle)?;
    if inner.header().generation_sequence != header.generation_sequence {
        return Err(BootSlotError::BundleSequenceMismatch);
    }
    Ok(())
}

#[cfg(feature = "boot-auth")]
fn bundle_digest(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(BOOT_BUNDLE_DIGEST_DOMAIN);
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    *hasher.update(bytes).finalize().as_bytes()
}

fn exact_slice(bytes: &[u8], offset: usize, length: usize) -> Result<&[u8], BootSlotError> {
    let end = offset.checked_add(length).ok_or(BootSlotError::Truncated)?;
    bytes.get(offset..end).ok_or(BootSlotError::Truncated)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, BootSlotError> {
    let field = exact_slice(bytes, offset, 2)?;
    Ok(u16::from_le_bytes([field[0], field[1]]))
}

fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, BootSlotError> {
    let field = exact_slice(bytes, offset, 8)?;
    Ok(u64::from_le_bytes([
        field[0], field[1], field[2], field[3], field[4], field[5], field[6], field[7],
    ]))
}

const fn digest_is_zero(digest: &[u8; 32]) -> bool {
    let mut index = 0;
    let mut nonzero = 0u8;
    while index < digest.len() {
        nonzero |= digest[index];
        index += 1;
    }
    nonzero == 0
}

fn all_zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::boot_bundle::{
        BootObjectKind, BOOT_BUNDLE_HEADER_BYTES, BOOT_BUNDLE_MAGIC, BOOT_BUNDLE_VERSION,
        BOOT_OBJECT_RECORD_BYTES, BOOT_PAYLOAD_ALIGNMENT, BOOT_ROOT_RECORD_BYTES,
        ROOT_FLAG_PM_GENESIS,
    };
    use std::vec;
    use std::vec::Vec;

    const PHYSICAL_SLOT_BYTES: u64 = 8 * 1024 * 1024;

    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn valid_inner_bundle() -> Vec<u8> {
        let roots_offset = BOOT_BUNDLE_HEADER_BYTES;
        let objects_offset = roots_offset + BOOT_ROOT_RECORD_BYTES;
        let object_count = 6usize;
        let payload_offset =
            (objects_offset + object_count * BOOT_OBJECT_RECORD_BYTES + BOOT_PAYLOAD_ALIGNMENT - 1)
                & !(BOOT_PAYLOAD_ALIGNMENT - 1);
        let payloads: [&[u8]; 6] = [
            b"image plan",
            b"execution",
            b"handles",
            b"root image",
            b"kernel plan",
            b"kernel image",
        ];
        let kinds = [
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
            BootObjectKind::KernelBootstrapPlan,
            BootObjectKind::KernelImageBytes,
        ];
        let mut bytes = vec![0u8; payload_offset];
        let mut next = payload_offset;
        for index in 0..object_count {
            let record = objects_offset + index * BOOT_OBJECT_RECORD_BYTES;
            put_u16(&mut bytes, record, kinds[index].raw());
            put_u64(&mut bytes, record + 8, next as u64);
            put_u64(&mut bytes, record + 16, payloads[index].len() as u64);
            bytes[record + 24..record + 56].fill(index as u8 + 1);
            bytes.extend_from_slice(payloads[index]);
            bytes.resize((bytes.len() + 7) & !7, 0);
            next = bytes.len();
        }
        bytes[0..8].copy_from_slice(&BOOT_BUNDLE_MAGIC);
        put_u16(&mut bytes, 8, BOOT_BUNDLE_VERSION);
        put_u16(&mut bytes, 10, BOOT_BUNDLE_HEADER_BYTES as u16);
        let bundle_len = bytes.len() as u64;
        put_u64(&mut bytes, 16, bundle_len);
        put_u64(&mut bytes, 24, 11);
        put_u32(&mut bytes, 32, 1);
        put_u32(&mut bytes, 36, 0);
        put_u32(&mut bytes, 40, object_count as u32);
        put_u64(&mut bytes, 48, roots_offset as u64);
        put_u64(&mut bytes, 56, objects_offset as u64);
        put_u64(&mut bytes, 64, objects_offset as u64);
        put_u64(&mut bytes, 72, payload_offset as u64);
        put_u64(&mut bytes, 80, bundle_len - payload_offset as u64);
        put_u64(&mut bytes, roots_offset, 1);
        put_u32(&mut bytes, roots_offset + 8, ROOT_FLAG_PM_GENESIS);
        put_u32(&mut bytes, roots_offset + 12, 1);
        put_u32(&mut bytes, roots_offset + 16, 0);
        put_u32(&mut bytes, roots_offset + 20, 1);
        put_u32(&mut bytes, roots_offset + 24, 2);
        bytes
    }

    fn unsigned_header(bundle: &[u8], key_id: [u8; 32]) -> Vec<u8> {
        let mut header = vec![0u8; BOOT_SLOT_HEADER_BLOCK_BYTES];
        header[0..8].copy_from_slice(&BOOT_SLOT_MAGIC);
        put_u16(&mut header, 8, BOOT_SLOT_VERSION);
        put_u16(&mut header, 10, BOOT_SLOT_HEADER_BYTES as u16);
        put_u16(&mut header, 12, BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519);
        put_u64(&mut header, 16, PHYSICAL_SLOT_BYTES);
        put_u64(&mut header, 24, 7);
        put_u64(&mut header, 32, 11);
        put_u64(&mut header, 40, BOOT_SLOT_BUNDLE_OFFSET);
        put_u64(&mut header, 48, bundle.len() as u64);
        header[64..96].copy_from_slice(&key_id);
        #[cfg(feature = "boot-auth")]
        header[96..128].copy_from_slice(&bundle_digest(bundle));
        #[cfg(not(feature = "boot-auth"))]
        header[96..128].fill(1);
        header
    }

    #[test]
    fn canonical_header_rejects_capacity_flags_and_nonzero_padding() {
        let bundle = valid_inner_bundle();
        let header = unsigned_header(&bundle, [1; 32]);
        assert!(BootSlotHeaderView::parse(&header, PHYSICAL_SLOT_BYTES).is_ok());

        let mut capacity = header.clone();
        put_u64(&mut capacity, 16, PHYSICAL_SLOT_BYTES + 4096);
        assert_eq!(
            BootSlotHeaderView::parse(&capacity, PHYSICAL_SLOT_BYTES).unwrap_err(),
            BootSlotError::SlotCapacityMismatch
        );

        let mut flags = header.clone();
        put_u16(&mut flags, 14, 1);
        assert_eq!(
            BootSlotHeaderView::parse(&flags, PHYSICAL_SLOT_BYTES).unwrap_err(),
            BootSlotError::UnknownFlags
        );

        let mut padding = header;
        padding[4095] = 1;
        assert_eq!(
            BootSlotHeaderView::parse(&padding, PHYSICAL_SLOT_BYTES).unwrap_err(),
            BootSlotError::NonZeroReserved
        );
    }

    #[test]
    fn header_rejects_length_version_algorithm_and_bundle_range_boundaries() {
        let bundle = valid_inner_bundle();
        let header = unsigned_header(&bundle, [1; 32]);

        assert_eq!(
            BootSlotHeaderView::parse(
                &header[..BOOT_SLOT_HEADER_BLOCK_BYTES - 1],
                PHYSICAL_SLOT_BYTES
            )
            .unwrap_err(),
            BootSlotError::Truncated
        );
        let mut oversized_block = header.clone();
        oversized_block.push(0);
        assert_eq!(
            BootSlotHeaderView::parse(&oversized_block, PHYSICAL_SLOT_BYTES).unwrap_err(),
            BootSlotError::InvalidHeader
        );

        let mut version = header.clone();
        put_u16(&mut version, 8, BOOT_SLOT_VERSION + 1);
        assert_eq!(
            BootSlotHeaderView::parse(&version, PHYSICAL_SLOT_BYTES).unwrap_err(),
            BootSlotError::UnsupportedVersion(BOOT_SLOT_VERSION + 1)
        );

        let mut algorithm = header.clone();
        put_u16(
            &mut algorithm,
            12,
            BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519 + 1,
        );
        assert_eq!(
            BootSlotHeaderView::parse(&algorithm, PHYSICAL_SLOT_BYTES).unwrap_err(),
            BootSlotError::UnsupportedSignatureAlgorithm(BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519 + 1)
        );

        let mut zero_bundle = header.clone();
        put_u64(&mut zero_bundle, 48, 0);
        assert_eq!(
            BootSlotHeaderView::parse(&zero_bundle, PHYSICAL_SLOT_BYTES).unwrap_err(),
            BootSlotError::BundleRangeInvalid
        );

        let mut over_ceiling = header.clone();
        put_u64(&mut over_ceiling, 48, MAX_BOOT_BUNDLE_BYTES as u64 + 1);
        assert_eq!(
            BootSlotHeaderView::parse(&over_ceiling, PHYSICAL_SLOT_BYTES).unwrap_err(),
            BootSlotError::BundleRangeInvalid
        );

        let mut end_past_slot = header;
        put_u64(&mut end_past_slot, 16, BOOT_SLOT_BUNDLE_OFFSET + 1);
        put_u64(&mut end_past_slot, 48, 2);
        assert_eq!(
            BootSlotHeaderView::parse(&end_past_slot, BOOT_SLOT_BUNDLE_OFFSET + 1).unwrap_err(),
            BootSlotError::BundleRangeInvalid
        );
    }

    #[test]
    fn trust_roster_rejects_zero_duplicate_and_unbounded_keys() {
        let key = TrustedBootKey::new([1; 32], [2; 32]).unwrap();
        assert_eq!(
            TrustedBootRoster::new(0, &[key]).unwrap_err(),
            BootSlotError::InvalidTrustRoster
        );
        assert_eq!(
            TrustedBootRoster::new(1, &[key, key]).unwrap_err(),
            BootSlotError::InvalidTrustRoster
        );
        assert!(TrustedBootKey::new([0; 32], [2; 32]).is_none());
    }

    #[cfg(feature = "boot-auth")]
    mod authenticated {
        use super::*;
        use ed25519_dalek::{Signer, SigningKey, VerifyingKey};

        fn signed_fixture(bundle: &[u8]) -> (Vec<u8>, TrustedBootKey) {
            let signing = SigningKey::from_bytes(&[0x42; 32]);
            let key_id = [0xA5; 32];
            let mut header = unsigned_header(bundle, key_id);
            let signature = signing.sign(&header[..128]);
            header[128..192].copy_from_slice(&signature.to_bytes());
            let trusted = TrustedBootKey::new(key_id, signing.verifying_key().to_bytes()).unwrap();
            (header, trusted)
        }

        #[test]
        fn strict_header_authentication_precedes_payload_verification() {
            let bundle = valid_inner_bundle();
            let (header, key) = signed_fixture(&bundle);
            let keys = [key];
            let roster = TrustedBootRoster::new(3, &keys).unwrap();
            let authenticated =
                authenticate_boot_slot_header(&header, PHYSICAL_SLOT_BYTES, roster).unwrap();
            assert_eq!(authenticated.physical_slot_generation, 7);
            assert_eq!(authenticated.generation_sequence, 11);
            assert_eq!(authenticated.bundle_bytes, bundle.len() as u64);
            assert_eq!(verify_boot_slot_payload(authenticated, &bundle), Ok(()));
        }

        #[test]
        fn unknown_key_signature_and_bundle_tamper_fail_distinctly() {
            let bundle = valid_inner_bundle();
            let (header, key) = signed_fixture(&bundle);
            let unknown_keys = [TrustedBootKey::new([0xB6; 32], key.public_key()).unwrap()];
            let unknown = TrustedBootRoster::new(3, &unknown_keys).unwrap();
            assert_eq!(
                authenticate_boot_slot_header(&header, PHYSICAL_SLOT_BYTES, unknown).unwrap_err(),
                BootSlotError::UnknownSigningKey
            );

            let keys = [key];
            let roster = TrustedBootRoster::new(3, &keys).unwrap();
            let mut bad_signature = header.clone();
            bad_signature[128] ^= 1;
            assert_eq!(
                authenticate_boot_slot_header(&bad_signature, PHYSICAL_SLOT_BYTES, roster)
                    .unwrap_err(),
                BootSlotError::SignatureMismatch
            );

            let mut tampered = bundle.clone();
            let last = tampered.len() - 1;
            tampered[last] ^= 1;
            assert_eq!(
                verify_boot_slot_payload(
                    authenticate_boot_slot_header(&header, PHYSICAL_SLOT_BYTES, roster).unwrap(),
                    &tampered,
                )
                .unwrap_err(),
                BootSlotError::BundleDigestMismatch
            );
        }

        #[test]
        fn malformed_and_weak_roster_keys_are_rejected_after_key_id_match() {
            let bundle = valid_inner_bundle();
            let (header, key) = signed_fixture(&bundle);

            let malformed_public_key = (2..=u8::MAX)
                .find_map(|y| {
                    let mut bytes = [0; 32];
                    bytes[0] = y;
                    VerifyingKey::from_bytes(&bytes).err().map(|_| bytes)
                })
                .expect("compressed Edwards encodings include malformed points");
            let malformed_key = TrustedBootKey::new(key.key_id(), malformed_public_key).unwrap();
            let malformed_keys = [malformed_key];
            let malformed_roster = TrustedBootRoster::new(3, &malformed_keys).unwrap();
            assert_eq!(
                authenticate_boot_slot_header(&header, PHYSICAL_SLOT_BYTES, malformed_roster)
                    .unwrap_err(),
                BootSlotError::InvalidVerifyingKey
            );

            // The canonical Edwards encoding of the identity is nonzero but small-order.
            let mut weak_public_key = [0; 32];
            weak_public_key[0] = 1;
            let weak_key = TrustedBootKey::new(key.key_id(), weak_public_key).unwrap();
            let weak_keys = [weak_key];
            let weak_roster = TrustedBootRoster::new(3, &weak_keys).unwrap();
            assert_eq!(
                authenticate_boot_slot_header(&header, PHYSICAL_SLOT_BYTES, weak_roster)
                    .unwrap_err(),
                BootSlotError::SignatureMismatch
            );
        }

        #[test]
        fn noncanonical_signature_scalar_is_rejected_with_known_roster_key() {
            let bundle = valid_inner_bundle();
            let (header, key) = signed_fixture(&bundle);
            let keys = [key];
            let roster = TrustedBootRoster::new(3, &keys).unwrap();

            let mut noncanonical_signature = header;
            noncanonical_signature[160..192].fill(0xff);
            assert_eq!(
                authenticate_boot_slot_header(&noncanonical_signature, PHYSICAL_SLOT_BYTES, roster)
                    .unwrap_err(),
                BootSlotError::SignatureMismatch
            );
        }

        #[test]
        fn signed_outer_and_inner_sequences_must_match() {
            let mut bundle = valid_inner_bundle();
            put_u64(&mut bundle, 24, 12);
            let (header, key) = signed_fixture(&bundle);
            let keys = [key];
            let roster = TrustedBootRoster::new(3, &keys).unwrap();
            assert_eq!(
                verify_boot_slot_payload(
                    authenticate_boot_slot_header(&header, PHYSICAL_SLOT_BYTES, roster).unwrap(),
                    &bundle,
                )
                .unwrap_err(),
                BootSlotError::BundleSequenceMismatch
            );
        }
    }
}
