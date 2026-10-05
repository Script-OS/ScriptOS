//! Host-only canonical M1 source encoder and signed slot-header preparer.
//!
//! The caller supplies the machine-approved policy, trusted roster, and signing key. These
//! helpers produce bytes only; they do not select a physical device or grant boot authority.

use ed25519_dalek::{Signer, SigningKey};
use shared::{
    boot_bundle::{boot_bundle_digest, BootBundleError, BootBundleView, MAX_BOOT_BUNDLE_BYTES},
    boot_slot::TrustedBootRoster,
    m1_boot_control::M1SourceIdentity,
    m1_boot_slot::{
        authenticate_m1_boot_slot_header, verify_m1_boot_slot_payload, M1BootSlotError,
        M1_BOOT_SLOT_HEADER_BLOCK_BYTES, M1_BOOT_SLOT_HEADER_BYTES, M1_BOOT_SLOT_MAGIC,
        M1_BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519, M1_BOOT_SLOT_SOURCE_OFFSET, M1_BOOT_SLOT_VERSION,
    },
    m1_boot_source::{
        m1_boot_source_digest, M1BootSourceError, M1BootSourcePolicy, M1BootSourceView,
        M1_BOOT_SOURCE_HEADER_BLOCK_BYTES, M1_BOOT_SOURCE_HEADER_BYTES, M1_BOOT_SOURCE_MAGIC,
        M1_BOOT_SOURCE_SLOT_OFFSET, M1_BOOT_SOURCE_VERSION,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum M1BootSourceEncodeError {
    InnerBundle(BootBundleError),
    Source(M1BootSourceError),
    SizeOverflow,
    SourceCapacityExceeded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum M1SignedSlotPrepareError {
    Source(M1BootSourceError),
    Slot(M1BootSlotError),
    InvalidPhysicalSlot,
    InvalidPhysicalSlotGeneration,
    InvalidSigningKeyId,
    InvalidIdentity,
}

impl From<M1BootSourceError> for M1SignedSlotPrepareError {
    fn from(error: M1BootSourceError) -> Self {
        Self::Source(error)
    }
}

impl From<M1BootSlotError> for M1SignedSlotPrepareError {
    fn from(error: M1BootSlotError) -> Self {
        Self::Slot(error)
    }
}

/// Prepared host-side signed header and the exact identity to place in future control2 state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M1SignedSlotPreparation {
    pub header: [u8; M1_BOOT_SLOT_HEADER_BLOCK_BYTES],
    pub identity: M1SourceIdentity,
}

/// Validate and sign exact canonical M1 source bytes for one caller-selected physical slot.
/// This prepares bytes only; it performs no disk I/O and does not grant boot authority.
pub fn prepare_m1_signed_slot(
    source_bytes: &[u8],
    policy: M1BootSourcePolicy,
    physical_slot_generation: u64,
    physical_slot: u8,
    signing: &SigningKey,
    signing_key_id: [u8; 32],
    roster: TrustedBootRoster<'_>,
) -> Result<M1SignedSlotPreparation, M1SignedSlotPrepareError> {
    if physical_slot > 1 {
        return Err(M1SignedSlotPrepareError::InvalidPhysicalSlot);
    }
    if physical_slot_generation == 0 {
        return Err(M1SignedSlotPrepareError::InvalidPhysicalSlotGeneration);
    }
    if signing_key_id.iter().all(|byte| *byte == 0) {
        return Err(M1SignedSlotPrepareError::InvalidSigningKeyId);
    }

    let source_digest = m1_boot_source_digest(source_bytes);
    let source = M1BootSourceView::parse(source_bytes, policy, &source_digest)?;
    let source_len = u64::try_from(source_bytes.len())
        .map_err(|_| M1SignedSlotPrepareError::Source(M1BootSourceError::SourceCapacityExceeded))?;
    let mut header = [0u8; M1_BOOT_SLOT_HEADER_BLOCK_BYTES];
    header[0..8].copy_from_slice(&M1_BOOT_SLOT_MAGIC);
    put_u16(&mut header, 8, M1_BOOT_SLOT_VERSION);
    put_u16(&mut header, 10, M1_BOOT_SLOT_HEADER_BYTES as u16);
    put_u16(&mut header, 12, M1_BOOT_SLOT_SIGNATURE_ALGORITHM_ED25519);
    put_u64(&mut header, 16, policy.protected_slot_bytes);
    put_u64(&mut header, 24, physical_slot_generation);
    put_u64(&mut header, 32, policy.generation_sequence);
    put_u64(&mut header, 40, M1_BOOT_SLOT_SOURCE_OFFSET);
    put_u64(&mut header, 48, source_len);
    header[64..96].copy_from_slice(&signing_key_id);
    header[96..128].copy_from_slice(&source.source_digest());
    let signature = signing.sign(&header[..128]);
    header[128..192].copy_from_slice(&signature.to_bytes());

    let authenticated =
        authenticate_m1_boot_slot_header(&header, policy.protected_slot_bytes, roster)?;
    verify_m1_boot_slot_payload(authenticated, source_bytes, policy)?;
    let identity = M1SourceIdentity::new(
        physical_slot,
        physical_slot_generation,
        policy.generation_sequence,
        source_len,
        source_digest,
    )
    .ok_or(M1SignedSlotPrepareError::InvalidIdentity)?;
    Ok(M1SignedSlotPreparation { header, identity })
}

impl From<BootBundleError> for M1BootSourceEncodeError {
    fn from(error: BootBundleError) -> Self {
        Self::InnerBundle(error)
    }
}

impl From<M1BootSourceError> for M1BootSourceEncodeError {
    fn from(error: M1BootSourceError) -> Self {
        Self::Source(error)
    }
}

/// Encode the canonical SYSTEM-then-normal source and verify it with the shared parser.
///
/// `protected_slot_bytes` is the complete protected slot size, including the slot header block.
pub fn encode_m1_boot_source(
    system_bundle_bytes: &[u8],
    normal_bundle_bytes: &[u8],
    generation_sequence: u64,
    topology_policy_digest: [u8; 32],
    system_workspace_id: u64,
    normal_workspace_id: u64,
    protected_slot_bytes: u64,
) -> Result<Vec<u8>, M1BootSourceEncodeError> {
    let system_bundle = BootBundleView::parse(system_bundle_bytes)?;
    let normal_bundle = BootBundleView::parse(normal_bundle_bytes)?;
    if system_bundle.header().generation_sequence != generation_sequence
        || normal_bundle.header().generation_sequence != generation_sequence
    {
        return Err(M1BootSourceEncodeError::Source(
            M1BootSourceError::GenerationMismatch,
        ));
    }
    if system_bundle_bytes.is_empty()
        || normal_bundle_bytes.is_empty()
        || system_bundle_bytes.len() > MAX_BOOT_BUNDLE_BYTES
        || normal_bundle_bytes.len() > MAX_BOOT_BUNDLE_BYTES
    {
        return Err(M1BootSourceEncodeError::Source(
            M1BootSourceError::BundleRangeInvalid,
        ));
    }

    let system_offset = M1_BOOT_SOURCE_HEADER_BLOCK_BYTES;
    let system_end = system_offset
        .checked_add(system_bundle_bytes.len())
        .ok_or(M1BootSourceEncodeError::SizeOverflow)?;
    let normal_offset = system_end
        .checked_add(M1_BOOT_SOURCE_HEADER_BLOCK_BYTES - 1)
        .ok_or(M1BootSourceEncodeError::SizeOverflow)?
        & !(M1_BOOT_SOURCE_HEADER_BLOCK_BYTES - 1);
    let source_bytes = normal_offset
        .checked_add(normal_bundle_bytes.len())
        .ok_or(M1BootSourceEncodeError::SizeOverflow)?;
    let source_bytes_u64 =
        u64::try_from(source_bytes).map_err(|_| M1BootSourceEncodeError::SizeOverflow)?;
    let slot_end = M1_BOOT_SOURCE_SLOT_OFFSET
        .checked_add(source_bytes_u64)
        .ok_or(M1BootSourceEncodeError::SizeOverflow)?;
    if protected_slot_bytes < M1_BOOT_SOURCE_SLOT_OFFSET || slot_end > protected_slot_bytes {
        return Err(M1BootSourceEncodeError::SourceCapacityExceeded);
    }

    let mut bytes = vec![0u8; source_bytes];
    bytes[0..8].copy_from_slice(&M1_BOOT_SOURCE_MAGIC);
    put_u16(&mut bytes, 8, M1_BOOT_SOURCE_VERSION);
    put_u16(&mut bytes, 10, M1_BOOT_SOURCE_HEADER_BYTES as u16);
    put_u64(&mut bytes, 16, source_bytes_u64);
    put_u64(&mut bytes, 24, generation_sequence);
    bytes[32..64].copy_from_slice(&topology_policy_digest);
    put_u64(&mut bytes, 64, system_workspace_id);
    put_u64(&mut bytes, 72, normal_workspace_id);
    put_u64(&mut bytes, 80, system_offset as u64);
    put_u64(
        &mut bytes,
        88,
        u64::try_from(system_bundle_bytes.len())
            .map_err(|_| M1BootSourceEncodeError::SizeOverflow)?,
    );
    bytes[96..128].copy_from_slice(&boot_bundle_digest(system_bundle_bytes));
    put_u64(&mut bytes, 128, normal_offset as u64);
    put_u64(
        &mut bytes,
        136,
        u64::try_from(normal_bundle_bytes.len())
            .map_err(|_| M1BootSourceEncodeError::SizeOverflow)?,
    );
    bytes[144..176].copy_from_slice(&boot_bundle_digest(normal_bundle_bytes));
    bytes[system_offset..system_end].copy_from_slice(system_bundle_bytes);
    bytes[normal_offset..source_bytes].copy_from_slice(normal_bundle_bytes);

    let policy = M1BootSourcePolicy {
        generation_sequence,
        topology_policy_digest,
        system_workspace_id,
        normal_workspace_id,
        protected_slot_bytes,
    };
    let digest = m1_boot_source_digest(&bytes);
    M1BootSourceView::parse(&bytes, policy, &digest)?;
    Ok(bytes)
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::boot_bundle::{
        encode_boot_bundle, BootBundleObject, BootBundleRoot, BootBundleSpec,
    };
    use shared::boot_bundle::BootObjectKind;
    use shared::boot_slot::{TrustedBootKey, TrustedBootRoster};
    use shared::m1_boot_control::{select_for_policy, M1BootControlState};

    fn bundle(generation_sequence: u64) -> Vec<u8> {
        let kinds = [
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImagePlan,
            BootObjectKind::ExecutionContext,
            BootObjectKind::InitialHandlePlan,
            BootObjectKind::RootImageBytes,
            BootObjectKind::KernelBootstrapPlan,
            BootObjectKind::KernelImageBytes,
        ];
        encode_boot_bundle(&BootBundleSpec {
            generation_sequence,
            roots: vec![
                BootBundleRoot {
                    root_role_id: 10,
                    pm_genesis: true,
                    kernel_abi_revision: 1,
                    root_image_plan_object: 0,
                    execution_context_object: 1,
                    initial_handle_plan_object: 2,
                    dependencies: vec![],
                },
                BootBundleRoot {
                    root_role_id: 20,
                    pm_genesis: false,
                    kernel_abi_revision: 1,
                    root_image_plan_object: 3,
                    execution_context_object: 4,
                    initial_handle_plan_object: 5,
                    dependencies: vec![0],
                },
            ],
            objects: kinds
                .into_iter()
                .enumerate()
                .map(|(index, kind)| BootBundleObject {
                    kind,
                    bytes: vec![index as u8 + 1],
                })
                .collect(),
        })
        .unwrap()
    }

    #[test]
    fn canonical_source_roundtrips_with_shared_parser() {
        let system = bundle(7);
        let normal = bundle(7);
        let topology = [9; 32];
        let source = encode_m1_boot_source(&system, &normal, 7, topology, 11, 12, 1 << 20).unwrap();
        let digest = m1_boot_source_digest(&source);
        let parsed = M1BootSourceView::parse(
            &source,
            M1BootSourcePolicy {
                generation_sequence: 7,
                topology_policy_digest: topology,
                system_workspace_id: 11,
                normal_workspace_id: 12,
                protected_slot_bytes: 1 << 20,
            },
            &digest,
        )
        .unwrap();
        assert_eq!(parsed.bytes(), source);
        assert_eq!(parsed.system_digest(), boot_bundle_digest(&system));
        assert_eq!(parsed.normal_digest(), boot_bundle_digest(&normal));
    }

    #[test]
    fn rejects_generation_mismatch_and_insufficient_slot() {
        let system = bundle(7);
        let wrong_generation = bundle(8);
        assert_eq!(
            encode_m1_boot_source(&system, &wrong_generation, 7, [9; 32], 11, 12, 1 << 20),
            Err(M1BootSourceEncodeError::Source(
                M1BootSourceError::GenerationMismatch
            ))
        );
        let normal = bundle(7);
        assert_eq!(
            encode_m1_boot_source(&system, &normal, 7, [9; 32], 11, 12, 4096),
            Err(M1BootSourceEncodeError::SourceCapacityExceeded)
        );
    }

    fn signed_fixture() -> (
        Vec<u8>,
        M1BootSourcePolicy,
        SigningKey,
        [u8; 32],
        [TrustedBootKey; 1],
    ) {
        let source =
            encode_m1_boot_source(&bundle(7), &bundle(7), 7, [9; 32], 11, 12, 1 << 20).unwrap();
        let signing = SigningKey::from_bytes(&[0x73; 32]);
        let key_id = [0x44; 32];
        let keys = [TrustedBootKey::new(key_id, signing.verifying_key().to_bytes()).unwrap()];
        (
            source,
            M1BootSourcePolicy {
                generation_sequence: 7,
                topology_policy_digest: [9; 32],
                system_workspace_id: 11,
                normal_workspace_id: 12,
                protected_slot_bytes: 1 << 20,
            },
            signing,
            key_id,
            keys,
        )
    }

    #[test]
    fn prepares_signed_slot_and_exact_control_identity() {
        let (source, policy, signing, key_id, keys) = signed_fixture();
        let roster = TrustedBootRoster::new(3, &keys).unwrap();
        let prepared =
            prepare_m1_signed_slot(&source, policy, 5, 1, &signing, key_id, roster).unwrap();
        let header =
            authenticate_m1_boot_slot_header(&prepared.header, policy.protected_slot_bytes, roster)
                .unwrap();
        assert_eq!(header.physical_slot_generation, 5);
        assert_eq!(prepared.identity.physical_slot(), 1);
        assert_eq!(prepared.identity.physical_slot_generation(), 5);
        assert_eq!(prepared.identity.generation_sequence(), 7);
        assert_eq!(prepared.identity.source_bytes(), source.len() as u64);
        assert_eq!(
            prepared.identity.source_digest(),
            m1_boot_source_digest(&source)
        );

        let page = M1BootControlState {
            record_generation: 1,
            machine_policy_epoch: 3,
            machine_policy_digest: [0x29; 32],
            last_boot_attempt: 0,
            candidate_attempts_started: 0,
            last_good: None,
            candidate: Some(prepared.identity),
            in_flight: None,
        }
        .encode(policy.protected_slot_bytes)
        .unwrap();
        let selected = select_for_policy(
            &page,
            &[0; 4096],
            policy.protected_slot_bytes,
            3,
            [0x29; 32],
            1,
        )
        .unwrap();
        let candidate = selected.state().candidate.unwrap();
        assert!(candidate.matches_slot_header(1, header));
        assert!(!candidate.matches_slot_header(0, header));
        for mismatched in [
            shared::m1_boot_slot::M1BootSlotHeader {
                physical_slot_generation: header.physical_slot_generation + 1,
                ..header
            },
            shared::m1_boot_slot::M1BootSlotHeader {
                generation_sequence: header.generation_sequence + 1,
                ..header
            },
            shared::m1_boot_slot::M1BootSlotHeader {
                source_bytes: header.source_bytes + 1,
                ..header
            },
            shared::m1_boot_slot::M1BootSlotHeader {
                source_digest: [0x42; 32],
                ..header
            },
        ] {
            assert!(!candidate.matches_slot_header(1, mismatched));
        }
    }

    #[test]
    fn rejects_untrusted_key_wrong_policy_oversize_and_tampered_source() {
        let (source, policy, signing, key_id, keys) = signed_fixture();
        let roster = TrustedBootRoster::new(3, &keys).unwrap();
        assert_eq!(
            prepare_m1_signed_slot(&source, policy, 5, 0, &signing, [0x55; 32], roster),
            Err(M1SignedSlotPrepareError::Slot(
                M1BootSlotError::UnknownSigningKey
            ))
        );
        let other_signing = SigningKey::from_bytes(&[0x74; 32]);
        assert_eq!(
            prepare_m1_signed_slot(&source, policy, 5, 0, &other_signing, key_id, roster),
            Err(M1SignedSlotPrepareError::Slot(
                M1BootSlotError::SignatureMismatch
            ))
        );

        let wrong_policy = M1BootSourcePolicy {
            topology_policy_digest: [0x33; 32],
            ..policy
        };
        assert!(matches!(
            prepare_m1_signed_slot(&source, wrong_policy, 5, 0, &signing, key_id, roster),
            Err(M1SignedSlotPrepareError::Source(
                M1BootSourceError::TopologyMismatch
            ))
        ));

        let too_small = M1BootSourcePolicy {
            protected_slot_bytes: 8192,
            ..policy
        };
        assert!(matches!(
            prepare_m1_signed_slot(&source, too_small, 5, 0, &signing, key_id, roster),
            Err(M1SignedSlotPrepareError::Source(
                M1BootSourceError::SourceCapacityExceeded
            ))
        ));

        let mut tampered = source;
        *tampered.last_mut().unwrap() ^= 1;
        assert!(matches!(
            prepare_m1_signed_slot(&tampered, policy, 5, 0, &signing, key_id, roster),
            Err(M1SignedSlotPrepareError::Source(
                M1BootSourceError::LocalDigestMismatch
            ))
        ));
    }
}
