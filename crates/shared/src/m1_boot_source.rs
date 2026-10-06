//! Canonical, authority-free M1 source envelope containing one SYSTEM and one normal bundle.
//!
//! The caller supplies machine-approved identities and protected slot capacity. This parser only
//! checks those facts against the bytes; it does not authenticate a slot or grant boot authority.

use crate::boot_bundle::{
    boot_bundle_digest, BootBundleError, BootBundleView, MAX_BOOT_BUNDLE_BYTES,
};

pub const M1_BOOT_SOURCE_MAGIC: [u8; 8] = *b"SOSM1SRC";
pub const M1_BOOT_SOURCE_VERSION: u16 = 2;
pub const M1_BOOT_SOURCE_HEADER_BYTES: usize = 192;
pub const M1_BOOT_SOURCE_HEADER_BLOCK_BYTES: usize = 4096;
pub const M1_BOOT_SOURCE_SLOT_OFFSET: u64 = 4096;
pub const MAX_M1_BOOT_SOURCE_BYTES: u64 =
    (MAX_BOOT_BUNDLE_BYTES as u64) * 2 + (M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as u64 * 2 - 1);
pub const M1_BOOT_SOURCE_DIGEST_DOMAIN: &[u8] = b"ScriptOS M1BootSource v2\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum M1BootSourceError {
    Truncated,
    InvalidMagic,
    UnsupportedVersion(u16),
    InvalidHeader,
    UnknownFlags,
    NonZeroReserved,
    NonZeroPadding,
    SourceLengthMismatch,
    SourceCapacityExceeded,
    BundleRangeInvalid,
    ZeroDigest,
    ZeroWorkspaceId,
    DuplicateWorkspaceId,
    TopologyMismatch,
    WorkspaceIdMismatch,
    GenerationMismatch,
    OuterDigestMismatch,
    LocalDigestMismatch,
    InnerBundle(BootBundleError),
}

impl From<BootBundleError> for M1BootSourceError {
    fn from(error: BootBundleError) -> Self {
        Self::InnerBundle(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M1BootSourcePolicy {
    pub generation_sequence: u64,
    pub topology_policy_digest: [u8; 32],
    pub system_workspace_id: u64,
    pub normal_workspace_id: u64,
    /// Total physical protected slot size, including its 4096-byte slot header block.
    pub protected_slot_bytes: u64,
}

impl M1BootSourcePolicy {
    /// Project the existing envelope policy from the complete M1 machine input. The manifest
    /// supplies the topology, workspace IDs and protected capacity together; no disk claim or
    /// single-kernel root set can select them. This checked data projection grants no I/O or boot
    /// authority and does not replace slot authentication or actual artifact reconciliation.
    #[cfg(feature = "machine-generation")]
    pub fn from_manifest(
        manifest: crate::machine_generation::MachineGenerationManifest<'_, '_>,
        generation_sequence: u64,
    ) -> Option<Self> {
        if generation_sequence == 0 {
            return None;
        }
        manifest.validate().ok()?;
        let topology = manifest.m1_boot_topology()?;
        Some(Self {
            generation_sequence,
            topology_policy_digest: topology.policy_digest(),
            system_workspace_id: topology.system().roots().roots()[0].system_workspace_id,
            normal_workspace_id: topology.normal().roots().roots()[0].system_workspace_id,
            protected_slot_bytes: manifest.slots()[0].bytes(manifest.logical_block_bytes())?,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct M1BootSourceView<'a> {
    bytes: &'a [u8],
    generation_sequence: u64,
    topology_policy_digest: [u8; 32],
    system_workspace_id: u64,
    normal_workspace_id: u64,
    system_digest: [u8; 32],
    normal_digest: [u8; 32],
    source_digest: [u8; 32],
    system_bundle: BootBundleView<'a>,
    normal_bundle: BootBundleView<'a>,
}

/// Exact identity of one local M1 source. This copyable data is not a source loan, authenticity
/// receipt or closure permit. Only the protected HiveBase parent can attach it to a backing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct M1LocalSourceIdentity {
    boot_attempt: u64,
    physical_slot_generation: u64,
    source_lease_epoch: u64,
    source_digest: [u8; 32],
    system: bool,
    workspace_id: u64,
    local_offset: u64,
    local_bytes: u64,
    local_digest: [u8; 32],
}

impl M1LocalSourceIdentity {
    pub const fn boot_attempt(self) -> u64 {
        self.boot_attempt
    }
    pub const fn physical_slot_generation(self) -> u64 {
        self.physical_slot_generation
    }
    pub const fn source_lease_epoch(self) -> u64 {
        self.source_lease_epoch
    }
    pub const fn source_digest(self) -> [u8; 32] {
        self.source_digest
    }
    pub const fn is_system(self) -> bool {
        self.system
    }
    pub const fn workspace_id(self) -> u64 {
        self.workspace_id
    }
    pub const fn local_offset(self) -> u64 {
        self.local_offset
    }
    pub const fn local_bytes(self) -> u64 {
        self.local_bytes
    }
    pub const fn local_digest(self) -> [u8; 32] {
        self.local_digest
    }
}

impl<'a> M1BootSourceView<'a> {
    pub fn parse(
        bytes: &'a [u8],
        policy: M1BootSourcePolicy,
        expected_source_digest: &[u8; 32],
    ) -> Result<Self, M1BootSourceError> {
        if bytes.len() < M1_BOOT_SOURCE_HEADER_BLOCK_BYTES {
            return Err(M1BootSourceError::Truncated);
        }
        if bytes[0..8] != M1_BOOT_SOURCE_MAGIC {
            return Err(M1BootSourceError::InvalidMagic);
        }
        let version = read_u16(bytes, 8)?;
        if version != M1_BOOT_SOURCE_VERSION {
            return Err(M1BootSourceError::UnsupportedVersion(version));
        }
        if read_u16(bytes, 10)? as usize != M1_BOOT_SOURCE_HEADER_BYTES {
            return Err(M1BootSourceError::InvalidHeader);
        }
        if read_u32(bytes, 12)? != 0 {
            return Err(M1BootSourceError::UnknownFlags);
        }
        if !all_zero(&bytes[176..192]) {
            return Err(M1BootSourceError::NonZeroReserved);
        }
        if !all_zero(&bytes[M1_BOOT_SOURCE_HEADER_BYTES..M1_BOOT_SOURCE_HEADER_BLOCK_BYTES]) {
            return Err(M1BootSourceError::NonZeroPadding);
        }

        let source_bytes = read_u64(bytes, 16)?;
        if source_bytes > MAX_M1_BOOT_SOURCE_BYTES {
            return Err(M1BootSourceError::SourceCapacityExceeded);
        }
        let generation_sequence = read_u64(bytes, 24)?;
        let topology_policy_digest = read_digest(bytes, 32)?;
        let system_workspace_id = read_u64(bytes, 64)?;
        let normal_workspace_id = read_u64(bytes, 72)?;
        let system_offset = read_u64(bytes, 80)?;
        let system_bytes = read_u64(bytes, 88)?;
        let system_digest = read_digest(bytes, 96)?;
        let normal_offset = read_u64(bytes, 128)?;
        let normal_bytes = read_u64(bytes, 136)?;
        let normal_digest = read_digest(bytes, 144)?;

        if source_bytes != bytes.len() as u64 {
            return Err(M1BootSourceError::SourceLengthMismatch);
        }
        let slot_end = M1_BOOT_SOURCE_SLOT_OFFSET
            .checked_add(source_bytes)
            .ok_or(M1BootSourceError::SourceCapacityExceeded)?;
        if policy.protected_slot_bytes < M1_BOOT_SOURCE_SLOT_OFFSET
            || slot_end > policy.protected_slot_bytes
        {
            return Err(M1BootSourceError::SourceCapacityExceeded);
        }
        if generation_sequence == 0 || policy.generation_sequence == 0 {
            return Err(M1BootSourceError::InvalidHeader);
        }
        if generation_sequence != policy.generation_sequence {
            return Err(M1BootSourceError::GenerationMismatch);
        }
        if is_zero(&topology_policy_digest) {
            return Err(M1BootSourceError::ZeroDigest);
        }
        if topology_policy_digest != policy.topology_policy_digest {
            return Err(M1BootSourceError::TopologyMismatch);
        }
        if system_workspace_id == 0 || normal_workspace_id == 0 {
            return Err(M1BootSourceError::ZeroWorkspaceId);
        }
        if system_workspace_id == normal_workspace_id {
            return Err(M1BootSourceError::DuplicateWorkspaceId);
        }
        if system_workspace_id != policy.system_workspace_id
            || normal_workspace_id != policy.normal_workspace_id
        {
            return Err(M1BootSourceError::WorkspaceIdMismatch);
        }
        if is_zero(&system_digest) || is_zero(&normal_digest) || is_zero(expected_source_digest) {
            return Err(M1BootSourceError::ZeroDigest);
        }

        if system_offset != M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as u64
            || system_bytes == 0
            || system_bytes > MAX_BOOT_BUNDLE_BYTES as u64
        {
            return Err(M1BootSourceError::BundleRangeInvalid);
        }
        let system_end = system_offset
            .checked_add(system_bytes)
            .ok_or(M1BootSourceError::BundleRangeInvalid)?;
        let canonical_normal_offset = system_end
            .checked_add(M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as u64 - 1)
            .ok_or(M1BootSourceError::BundleRangeInvalid)?
            & !((M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as u64) - 1);
        if normal_offset != canonical_normal_offset
            || normal_bytes == 0
            || normal_bytes > MAX_BOOT_BUNDLE_BYTES as u64
        {
            return Err(M1BootSourceError::BundleRangeInvalid);
        }
        let normal_end = normal_offset
            .checked_add(normal_bytes)
            .ok_or(M1BootSourceError::BundleRangeInvalid)?;
        if normal_end != source_bytes {
            return Err(M1BootSourceError::BundleRangeInvalid);
        }

        let system_end_usize = usize_from_u64(system_end)?;
        let normal_offset_usize = usize_from_u64(normal_offset)?;
        let normal_end_usize = usize_from_u64(normal_end)?;
        if system_end_usize > bytes.len() || normal_end_usize != bytes.len() {
            return Err(M1BootSourceError::Truncated);
        }
        if !all_zero(&bytes[system_end_usize..normal_offset_usize]) {
            return Err(M1BootSourceError::NonZeroPadding);
        }

        let system_slice = bytes
            .get(M1_BOOT_SOURCE_HEADER_BLOCK_BYTES..system_end_usize)
            .ok_or(M1BootSourceError::Truncated)?;
        let normal_slice = bytes
            .get(normal_offset_usize..normal_end_usize)
            .ok_or(M1BootSourceError::Truncated)?;
        let source_digest = m1_boot_source_digest(bytes);
        if !digest_eq(&source_digest, expected_source_digest) {
            return Err(M1BootSourceError::OuterDigestMismatch);
        }
        if !digest_eq(&boot_bundle_digest(system_slice), &system_digest)
            || !digest_eq(&boot_bundle_digest(normal_slice), &normal_digest)
        {
            return Err(M1BootSourceError::LocalDigestMismatch);
        }
        let system_bundle = BootBundleView::parse(system_slice)?;
        let normal_bundle = BootBundleView::parse(normal_slice)?;
        if system_bundle.header().generation_sequence != generation_sequence
            || normal_bundle.header().generation_sequence != generation_sequence
        {
            return Err(M1BootSourceError::GenerationMismatch);
        }
        Ok(Self {
            bytes,
            generation_sequence,
            topology_policy_digest,
            system_workspace_id,
            normal_workspace_id,
            system_digest,
            normal_digest,
            source_digest,
            system_bundle,
            normal_bundle,
        })
    }

    pub const fn bytes(self) -> &'a [u8] {
        self.bytes
    }
    pub const fn generation_sequence(self) -> u64 {
        self.generation_sequence
    }
    pub const fn topology_policy_digest(self) -> [u8; 32] {
        self.topology_policy_digest
    }
    pub const fn system_workspace_id(self) -> u64 {
        self.system_workspace_id
    }
    pub const fn normal_workspace_id(self) -> u64 {
        self.normal_workspace_id
    }
    pub const fn system_digest(self) -> [u8; 32] {
        self.system_digest
    }
    pub const fn normal_digest(self) -> [u8; 32] {
        self.normal_digest
    }
    pub const fn source_digest(self) -> [u8; 32] {
        self.source_digest
    }
    pub const fn system_bundle(self) -> BootBundleView<'a> {
        self.system_bundle
    }
    pub const fn normal_bundle(self) -> BootBundleView<'a> {
        self.normal_bundle
    }

    /// Project the canonical local bounds and digests without granting any authority to the
    /// caller-supplied attempt/slot/lease facts. HiveBase supplies these from its committed seal.
    pub fn local_identity(
        self,
        system: bool,
        boot_attempt: u64,
        physical_slot_generation: u64,
        source_lease_epoch: u64,
    ) -> Option<M1LocalSourceIdentity> {
        if boot_attempt == 0 || physical_slot_generation == 0 || source_lease_epoch == 0 {
            return None;
        }
        let (bundle, workspace_id, local_digest) = if system {
            (
                self.system_bundle,
                self.system_workspace_id,
                self.system_digest,
            )
        } else {
            (
                self.normal_bundle,
                self.normal_workspace_id,
                self.normal_digest,
            )
        };
        let local_offset =
            (bundle.bytes().as_ptr() as usize).checked_sub(self.bytes.as_ptr() as usize)? as u64;
        Some(M1LocalSourceIdentity {
            boot_attempt,
            physical_slot_generation,
            source_lease_epoch,
            source_digest: self.source_digest,
            system,
            workspace_id,
            local_offset,
            local_bytes: bundle.bytes().len() as u64,
            local_digest,
        })
    }
}

pub fn m1_boot_source_digest(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(M1_BOOT_SOURCE_DIGEST_DOMAIN);
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    *hasher.update(bytes).finalize().as_bytes()
}

fn exact_slice(bytes: &[u8], offset: usize, length: usize) -> Result<&[u8], M1BootSourceError> {
    let end = offset
        .checked_add(length)
        .ok_or(M1BootSourceError::Truncated)?;
    bytes.get(offset..end).ok_or(M1BootSourceError::Truncated)
}
fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, M1BootSourceError> {
    let b = exact_slice(bytes, offset, 2)?;
    Ok(u16::from_le_bytes([b[0], b[1]]))
}
fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, M1BootSourceError> {
    let b = exact_slice(bytes, offset, 4)?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, M1BootSourceError> {
    let b = exact_slice(bytes, offset, 8)?;
    Ok(u64::from_le_bytes([
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
    ]))
}
fn read_digest(bytes: &[u8], offset: usize) -> Result<[u8; 32], M1BootSourceError> {
    let mut digest = [0; 32];
    digest.copy_from_slice(exact_slice(bytes, offset, 32)?);
    Ok(digest)
}
fn usize_from_u64(value: u64) -> Result<usize, M1BootSourceError> {
    usize::try_from(value).map_err(|_| M1BootSourceError::BundleRangeInvalid)
}
fn is_zero(digest: &[u8; 32]) -> bool {
    digest.iter().all(|byte| *byte == 0)
}
fn all_zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|byte| *byte == 0)
}
fn digest_eq(left: &[u8; 32], right: &[u8; 32]) -> bool {
    left.iter()
        .zip(right)
        .fold(0u8, |diff, (a, b)| diff | (a ^ b))
        == 0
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
        let bundle_len = bytes.len() as u64;
        put_u64(&mut bytes, 16, bundle_len);
        put_u64(&mut bytes, 24, sequence);
        put_u32(&mut bytes, 32, 1);
        put_u32(&mut bytes, 40, count as u32);
        put_u64(&mut bytes, 48, roots as u64);
        put_u64(&mut bytes, 56, objects as u64);
        put_u64(&mut bytes, 64, objects as u64);
        put_u64(&mut bytes, 72, payload as u64);
        put_u64(&mut bytes, 80, bundle_len - payload as u64);
        put_u64(&mut bytes, roots, 1);
        put_u32(&mut bytes, roots + 8, ROOT_FLAG_PM_GENESIS);
        put_u32(&mut bytes, roots + 12, 1);
        put_u32(&mut bytes, roots + 16, 0);
        put_u32(&mut bytes, roots + 20, 1);
        put_u32(&mut bytes, roots + 24, 2);
        bytes
    }

    fn source() -> Vec<u8> {
        let system = bundle(7);
        let normal = bundle(7);
        let normal_offset = (4096 + system.len() + 4095) & !4095;
        let mut bytes = vec![0u8; normal_offset + normal.len()];
        bytes[0..8].copy_from_slice(&M1_BOOT_SOURCE_MAGIC);
        put_u16(&mut bytes, 8, M1_BOOT_SOURCE_VERSION);
        put_u16(&mut bytes, 10, M1_BOOT_SOURCE_HEADER_BYTES as u16);
        let source_len = bytes.len() as u64;
        put_u64(&mut bytes, 16, source_len);
        put_u64(&mut bytes, 24, 7);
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
            protected_slot_bytes: 64 * 1024,
        }
    }

    #[test]
    fn equal_local_bytes_cannot_substitute_vm_workspace_or_attempt_identity() {
        let bytes = source();
        let digest = m1_boot_source_digest(&bytes);
        let view = M1BootSourceView::parse(&bytes, policy(), &digest).unwrap();
        let system = view.local_identity(true, 13, 17, 19).unwrap();
        let normal = view.local_identity(false, 13, 17, 19).unwrap();
        // The fixture deliberately has byte-identical bundles. Both physical parent and
        // local digest equality still fail to identify the VM, workspace or canonical bounds.
        assert_eq!(view.system_bundle().bytes(), view.normal_bundle().bytes());
        assert_eq!(system.local_digest(), normal.local_digest());
        assert_eq!(system.local_bytes(), normal.local_bytes());
        assert_ne!(system, normal);
        for (identity, is_system, workspace, local) in [
            (system, true, 10, view.system_bundle()),
            (normal, false, 11, view.normal_bundle()),
        ] {
            assert_eq!(identity.boot_attempt(), 13);
            assert_eq!(identity.physical_slot_generation(), 17);
            assert_eq!(identity.source_lease_epoch(), 19);
            assert_eq!(identity.source_digest(), digest);
            assert_eq!(identity.is_system(), is_system);
            assert_eq!(identity.workspace_id(), workspace);
            let offset = identity.local_offset() as usize;
            assert_eq!(
                &bytes[offset..offset + identity.local_bytes() as usize],
                local.bytes()
            );
            assert_eq!(identity.local_digest(), boot_bundle_digest(local.bytes()));
        }
        assert_eq!(
            system.local_offset(),
            M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as u64
        );
        assert_eq!(
            normal.local_offset() % M1_BOOT_SOURCE_HEADER_BLOCK_BYTES as u64,
            0
        );
        assert_eq!(
            normal.local_offset() + normal.local_bytes(),
            bytes.len() as u64
        );
        for (attempt, slot, epoch) in [(14, 17, 19), (13, 18, 19), (13, 17, 20)] {
            assert_ne!(
                view.local_identity(true, attempt, slot, epoch).unwrap(),
                system
            );
        }
        for (attempt, slot, epoch) in [(0, 17, 19), (13, 0, 19), (13, 17, 0)] {
            assert_eq!(view.local_identity(true, attempt, slot, epoch), None);
        }
    }

    #[test]
    fn envelope_rejects_wrong_ids_padding_sequence_digest_and_slot_capacity() {
        let canonical = source();
        let outer = m1_boot_source_digest(&canonical);

        let parsed = M1BootSourceView::parse(&canonical, policy(), &outer).unwrap();
        assert_eq!(parsed.system_bundle().header().generation_sequence, 7);
        assert_eq!(parsed.normal_bundle().header().generation_sequence, 7);
        assert_eq!(parsed.system_workspace_id(), 10);
        assert_eq!(parsed.normal_workspace_id(), 11);

        let mut wrong_id = canonical.clone();
        put_u64(&mut wrong_id, 64, 12);
        assert_eq!(
            M1BootSourceView::parse(&wrong_id, policy(), &m1_boot_source_digest(&wrong_id))
                .unwrap_err(),
            M1BootSourceError::WorkspaceIdMismatch
        );
        let mut padding = canonical.clone();
        padding[192] = 1;
        assert_eq!(
            M1BootSourceView::parse(&padding, policy(), &m1_boot_source_digest(&padding))
                .unwrap_err(),
            M1BootSourceError::NonZeroPadding
        );
        let mut sequence = policy();
        sequence.generation_sequence = 8;
        assert_eq!(
            M1BootSourceView::parse(&canonical, sequence, &outer).unwrap_err(),
            M1BootSourceError::GenerationMismatch
        );
        assert_eq!(
            M1BootSourceView::parse(&canonical, policy(), &[9; 32]).unwrap_err(),
            M1BootSourceError::OuterDigestMismatch
        );
        let mut small_slot = policy();
        small_slot.protected_slot_bytes = canonical.len() as u64 + 4095;
        assert_eq!(
            M1BootSourceView::parse(&canonical, small_slot, &outer).unwrap_err(),
            M1BootSourceError::SourceCapacityExceeded
        );
        let mut corrupt_local = canonical.clone();
        corrupt_local[96] ^= 1;
        assert_eq!(
            M1BootSourceView::parse(
                &corrupt_local,
                policy(),
                &m1_boot_source_digest(&corrupt_local)
            )
            .unwrap_err(),
            M1BootSourceError::LocalDigestMismatch
        );

        let normal_offset = read_u64(&canonical, 128).unwrap() as usize;
        let normal_bytes = read_u64(&canonical, 136).unwrap() as usize;
        let normal_digest_offset = 144;

        let mut bad_inner_magic = canonical.clone();
        bad_inner_magic[normal_offset] ^= 1;
        let digest =
            boot_bundle_digest(&bad_inner_magic[normal_offset..normal_offset + normal_bytes]);
        bad_inner_magic[normal_digest_offset..normal_digest_offset + 32].copy_from_slice(&digest);
        let outer_digest = m1_boot_source_digest(&bad_inner_magic);
        assert_eq!(
            M1BootSourceView::parse(&bad_inner_magic, policy(), &outer_digest).unwrap_err(),
            M1BootSourceError::InnerBundle(BootBundleError::InvalidMagic)
        );

        let mut wrong_local_sequence = canonical.clone();
        put_u64(&mut wrong_local_sequence, normal_offset + 24, 8);
        let digest =
            boot_bundle_digest(&wrong_local_sequence[normal_offset..normal_offset + normal_bytes]);
        wrong_local_sequence[normal_digest_offset..normal_digest_offset + 32]
            .copy_from_slice(&digest);
        let outer_digest = m1_boot_source_digest(&wrong_local_sequence);
        assert_eq!(
            M1BootSourceView::parse(&wrong_local_sequence, policy(), &outer_digest).unwrap_err(),
            M1BootSourceError::GenerationMismatch
        );
    }
}
