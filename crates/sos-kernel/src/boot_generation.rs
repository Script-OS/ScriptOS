//! D114/C3 BootService bundle authenticity and object-integrity gate.
//!
//! The canonical decoder lives in `shared::boot_bundle` because HiveBase and SoS must agree on
//! exact bytes.  This module adds the SoS-owned checks: the private-handoff receipt must identify
//! these exact bytes, every object digest must match, and every root must target the running
//! kernel ABI.  Success is deliberately *not* a BootGenerationId or StartPermit: the three root
//! plan schemas and their lifecycle consumers still have to verify before generation binding.

use shared::boot_bundle::{
    BootBundleAuthenticityReceipt, BootBundleError, BootBundleView, BootObjectKind,
    BOOT_BUNDLE_DIGEST_DOMAIN, BOOT_OBJECT_DIGEST_DOMAIN,
};
use shared::kernel_abi::KERNEL_ABI_REVISION;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootGenerationVerificationError {
    Structure(BootBundleError),
    ReceiptLengthMismatch,
    ReceiptSequenceMismatch,
    ReceiptDigestMismatch,
    ObjectDigestMismatch { index: u32 },
    KernelAbiMismatch { root_index: u32, found: u32 },
}

impl From<BootBundleError> for BootGenerationVerificationError {
    fn from(error: BootBundleError) -> Self {
        Self::Structure(error)
    }
}

/// Exact authenticated bytes with canonical root/object tables and verified object contents.
///
/// This value is intentionally borrowed from the boot-reserved buffer.  It cannot outlive or
/// silently substitute the bytes covered by the receipt.  It is not yet a generation authority.
#[derive(Clone, Copy, Debug)]
pub struct AuthenticatedBootBundle<'a> {
    view: BootBundleView<'a>,
    receipt: BootBundleAuthenticityReceipt,
}

impl<'a> AuthenticatedBootBundle<'a> {
    pub const fn view(self) -> BootBundleView<'a> {
        self.view
    }

    pub const fn receipt(self) -> BootBundleAuthenticityReceipt {
        self.receipt
    }
}

/// Consume a HiveBase private-handoff observation and prove that it covers this canonical bundle.
///
/// The caller remains responsible for enforcing the channel boundary: this function must not be
/// exposed through Native ABI or ordinary IPC, because an equal receipt-shaped value is not a
/// machine-trust observation.
pub fn verify_authenticated_boot_bundle(
    bytes: &[u8],
    receipt: BootBundleAuthenticityReceipt,
) -> Result<AuthenticatedBootBundle<'_>, BootGenerationVerificationError> {
    let view = BootBundleView::parse(bytes)?;
    let header = view.header();
    if receipt.bundle_bytes() != header.bundle_bytes {
        return Err(BootGenerationVerificationError::ReceiptLengthMismatch);
    }
    if receipt.generation_sequence() != header.generation_sequence {
        return Err(BootGenerationVerificationError::ReceiptSequenceMismatch);
    }

    let expected_bundle_digest = bundle_digest(bytes);
    if !constant_time_eq::constant_time_eq_32(&expected_bundle_digest, &receipt.bundle_digest()) {
        return Err(BootGenerationVerificationError::ReceiptDigestMismatch);
    }

    for index in 0..header.object_count as usize {
        let object = view.object(index)?;
        let object_bytes = view.object_bytes(index)?;
        let expected = object_digest(object.kind, object_bytes);
        if !constant_time_eq::constant_time_eq_32(&expected, &object.digest) {
            return Err(BootGenerationVerificationError::ObjectDigestMismatch {
                index: index as u32,
            });
        }
    }

    for index in 0..header.root_count as usize {
        let root = view.root(index)?;
        if root.kernel_abi_revision != KERNEL_ABI_REVISION {
            return Err(BootGenerationVerificationError::KernelAbiMismatch {
                root_index: index as u32,
                found: root.kernel_abi_revision,
            });
        }
    }

    Ok(AuthenticatedBootBundle { view, receipt })
}

pub fn bundle_digest(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(BOOT_BUNDLE_DIGEST_DOMAIN);
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    *hasher.update(bytes).finalize().as_bytes()
}

pub fn object_digest(kind: BootObjectKind, bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(BOOT_OBJECT_DIGEST_DOMAIN);
    hasher.update(&kind.raw().to_le_bytes());
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    *hasher.update(bytes).finalize().as_bytes()
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use shared::boot_bundle::{
        BootObjectKind, BOOT_BUNDLE_HEADER_BYTES, BOOT_BUNDLE_MAGIC, BOOT_BUNDLE_VERSION,
        BOOT_OBJECT_ALIGNMENT, BOOT_OBJECT_RECORD_BYTES, BOOT_PAYLOAD_ALIGNMENT,
        BOOT_ROOT_RECORD_BYTES, ROOT_FLAG_PM_GENESIS,
    };
    use std::vec;
    use std::vec::Vec;

    fn align_up(value: usize, alignment: usize) -> usize {
        (value + alignment - 1) & !(alignment - 1)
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

    fn valid_bundle() -> Vec<u8> {
        let root_count = 1usize;
        let object_count = 4usize;
        let roots_offset = BOOT_BUNDLE_HEADER_BYTES;
        let dependencies_offset = roots_offset + BOOT_ROOT_RECORD_BYTES;
        let objects_offset = dependencies_offset;
        let payload_offset = align_up(
            objects_offset + object_count * BOOT_OBJECT_RECORD_BYTES,
            BOOT_PAYLOAD_ALIGNMENT,
        );
        let payloads: [&[u8]; 4] = [
            b"root image plan v1",
            b"execution context v1",
            b"initial handle plan v1",
            b"native image bytes",
        ];
        let kinds = [
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
        ];
        let mut bytes = vec![0u8; payload_offset];
        let mut next_object = payload_offset;
        for (index, payload) in payloads.iter().enumerate() {
            next_object = align_up(next_object, BOOT_OBJECT_ALIGNMENT);
            bytes.resize(next_object, 0);
            let record = objects_offset + index * BOOT_OBJECT_RECORD_BYTES;
            put_u16(&mut bytes, record, kinds[index].raw());
            put_u64(&mut bytes, record + 8, next_object as u64);
            put_u64(&mut bytes, record + 16, payload.len() as u64);
            let digest = object_digest(kinds[index], payload);
            bytes[record + 24..record + 56].copy_from_slice(&digest);
            bytes.extend_from_slice(payload);
            next_object += payload.len();
        }
        bytes.resize(align_up(bytes.len(), BOOT_OBJECT_ALIGNMENT), 0);

        bytes[0..8].copy_from_slice(&BOOT_BUNDLE_MAGIC);
        put_u16(&mut bytes, 8, BOOT_BUNDLE_VERSION);
        put_u16(&mut bytes, 10, BOOT_BUNDLE_HEADER_BYTES as u16);
        let bundle_len = bytes.len() as u64;
        put_u64(&mut bytes, 16, bundle_len);
        put_u64(&mut bytes, 24, 9);
        put_u32(&mut bytes, 32, root_count as u32);
        put_u32(&mut bytes, 36, 0);
        put_u32(&mut bytes, 40, object_count as u32);
        put_u64(&mut bytes, 48, roots_offset as u64);
        put_u64(&mut bytes, 56, dependencies_offset as u64);
        put_u64(&mut bytes, 64, objects_offset as u64);
        put_u64(&mut bytes, 72, payload_offset as u64);
        put_u64(&mut bytes, 80, bundle_len - payload_offset as u64);

        put_u64(&mut bytes, roots_offset, 0x10);
        put_u32(&mut bytes, roots_offset + 8, ROOT_FLAG_PM_GENESIS);
        put_u32(&mut bytes, roots_offset + 12, KERNEL_ABI_REVISION);
        put_u32(&mut bytes, roots_offset + 16, 0);
        put_u32(&mut bytes, roots_offset + 20, 1);
        put_u32(&mut bytes, roots_offset + 24, 2);
        bytes
    }

    fn receipt(bytes: &[u8]) -> BootBundleAuthenticityReceipt {
        BootBundleAuthenticityReceipt::new(1, 2, 3, 9, bytes.len() as u64, bundle_digest(bytes))
            .unwrap()
    }

    #[test]
    fn exact_receipt_and_all_object_digests_verify() {
        let bytes = valid_bundle();
        let verified = verify_authenticated_boot_bundle(&bytes, receipt(&bytes)).unwrap();
        assert_eq!(verified.view().header().root_count, 1);
        assert_eq!(verified.receipt().trust_policy_epoch(), 3);
    }

    #[test]
    fn receipt_cannot_be_replayed_over_different_bytes_length_or_sequence() {
        let bytes = valid_bundle();
        let mut wrong_length = receipt(&bytes);
        wrong_length = BootBundleAuthenticityReceipt::new(
            wrong_length.boot_attempt(),
            wrong_length.physical_slot_generation(),
            wrong_length.trust_policy_epoch(),
            wrong_length.generation_sequence(),
            wrong_length.bundle_bytes() + 8,
            wrong_length.bundle_digest(),
        )
        .unwrap();
        assert_eq!(
            verify_authenticated_boot_bundle(&bytes, wrong_length).unwrap_err(),
            BootGenerationVerificationError::ReceiptLengthMismatch
        );

        let wrong_sequence = BootBundleAuthenticityReceipt::new(
            1,
            2,
            3,
            10,
            bytes.len() as u64,
            bundle_digest(&bytes),
        )
        .unwrap();
        assert_eq!(
            verify_authenticated_boot_bundle(&bytes, wrong_sequence).unwrap_err(),
            BootGenerationVerificationError::ReceiptSequenceMismatch
        );
    }

    #[test]
    fn equal_shaped_but_wrong_receipt_digest_fails_constant_time_gate() {
        let bytes = valid_bundle();
        let wrong =
            BootBundleAuthenticityReceipt::new(1, 2, 3, 9, bytes.len() as u64, [7; 32]).unwrap();
        assert_eq!(
            verify_authenticated_boot_bundle(&bytes, wrong).unwrap_err(),
            BootGenerationVerificationError::ReceiptDigestMismatch
        );
    }

    #[test]
    fn object_tamper_is_distinct_from_receipt_tamper() {
        let mut bytes = valid_bundle();
        let view = BootBundleView::parse(&bytes).unwrap();
        let payload = view.object(3).unwrap().offset as usize;
        bytes[payload] ^= 0x55;
        let authenticated_tamper = receipt(&bytes);
        assert_eq!(
            verify_authenticated_boot_bundle(&bytes, authenticated_tamper).unwrap_err(),
            BootGenerationVerificationError::ObjectDigestMismatch { index: 3 }
        );
    }

    #[test]
    fn root_abi_is_checked_after_authenticated_object_closure() {
        let mut bytes = valid_bundle();
        put_u32(
            &mut bytes,
            BOOT_BUNDLE_HEADER_BYTES + 12,
            KERNEL_ABI_REVISION + 1,
        );
        let exact_receipt = receipt(&bytes);
        assert_eq!(
            verify_authenticated_boot_bundle(&bytes, exact_receipt).unwrap_err(),
            BootGenerationVerificationError::KernelAbiMismatch {
                root_index: 0,
                found: KERNEL_ABI_REVISION + 1,
            }
        );
    }
}
