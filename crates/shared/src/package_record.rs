//! Canonical immutable Package Store candidate record.
//!
//! This codec validates the manifest and storage metadata only.  It does not prove publication,
//! raw-store durability, provenance signatures, trust policy or execution authority.

use crate::build_provenance::{BUILD_PROVENANCE_BYTES, MAX_TRUSTED_PROVENANCE_KEYS};
use crate::package_manifest::PackageManifest;
use crate::package_object_storage::{RootDescriptor, ROOT_BYTES};

pub const HEADER_BYTES: usize = 32;
pub const MAX_BYTES: usize = HEADER_BYTES
    + crate::package_manifest::MAX_BYTES
    + crate::package_manifest::MAX_COUNTS[0] * ROOT_BYTES
    + POLICY_MAX_BYTES
    + ROOT_BYTES;
pub const POLICY_MAX_BYTES: usize = 16 + 64 * MAX_TRUSTED_PROVENANCE_KEYS;
const POLICY_MIN_BYTES: usize = 16 + 64;
const RECORD_MAGIC: [u8; 8] = *b"SOSPKR01";
const REVISION: u16 = 1;
const _: () = {
    assert!(MAX_BYTES == 156_000);
    assert!(MAX_BYTES as u64 <= crate::raw_store::RAW_STORE_OBJECT_MAX_PAYLOAD_BYTES);
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Manifest,
    Mapping,
    Output,
}

pub struct PackageRecord<'a> {
    bytes: &'a [u8],
    manifest: PackageManifest<'a>,
    manifest_bytes: &'a [u8],
    policy_component: &'a [u8],
    object_count: usize,
    attestation_count: u32,
    provenance: RootDescriptor,
}

pub struct RecordInput<'a> {
    pub manifest: &'a [u8],
    pub objects: &'a [RootDescriptor],
    pub policy_component: &'a [u8],
    pub attestation_count: u32,
    pub provenance: RootDescriptor,
}

impl<'a> PackageRecord<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_BYTES || bytes.len() > MAX_BYTES {
            return Err(Error::Format);
        }
        if bytes[..8] != RECORD_MAGIC
            || read_u16(bytes, 8) != REVISION
            || read_u16(bytes, 10) != HEADER_BYTES as u16
        {
            return Err(Error::Format);
        }
        let manifest_len = usize::try_from(read_u32(bytes, 12)).map_err(|_| Error::Format)?;
        let object_count = usize::from(read_u16(bytes, 16));
        let policy_len = usize::from(read_u16(bytes, 18));
        let attestation_count = read_u32(bytes, 20);
        let total_len = usize::try_from(read_u64(bytes, 24)).map_err(|_| Error::Format)?;
        if total_len != bytes.len()
            || manifest_len > bytes.len().saturating_sub(HEADER_BYTES)
            || object_count > crate::package_manifest::MAX_COUNTS[0]
            || !valid_policy_length(policy_len)
            || attestation_count == 0
        {
            return Err(Error::Format);
        }
        let manifest_end = HEADER_BYTES
            .checked_add(manifest_len)
            .ok_or(Error::Format)?;
        let mapping_bytes = object_count.checked_mul(ROOT_BYTES).ok_or(Error::Format)?;
        let policy_start = manifest_end
            .checked_add(mapping_bytes)
            .ok_or(Error::Format)?;
        let provenance_start = policy_start.checked_add(policy_len).ok_or(Error::Format)?;
        let expected_total = provenance_start
            .checked_add(ROOT_BYTES)
            .ok_or(Error::Format)?;
        if expected_total != total_len || expected_total != bytes.len() {
            return Err(Error::Format);
        }

        let manifest_bytes = &bytes[HEADER_BYTES..manifest_end];
        let manifest = PackageManifest::parse(manifest_bytes).map_err(|_| Error::Manifest)?;
        if manifest.counts()[0] != object_count {
            return Err(Error::Mapping);
        }
        for index in 0..object_count {
            let start = manifest_end + index * ROOT_BYTES;
            let root = RootDescriptor::parse(&bytes[start..start + ROOT_BYTES])
                .map_err(|_| Error::Mapping)?;
            let object = manifest.object(index).ok_or(Error::Mapping)?;
            if root.byte_length() != object.byte_length || root.object_hash() != object.hash {
                return Err(Error::Mapping);
            }
        }
        let policy_component = &bytes[policy_start..provenance_start];
        let provenance = RootDescriptor::parse(&bytes[provenance_start..expected_total])
            .map_err(|_| Error::Mapping)?;
        let provenance_length = u64::from(attestation_count)
            .checked_mul(BUILD_PROVENANCE_BYTES as u64)
            .ok_or(Error::Mapping)?;
        if provenance.byte_length() != provenance_length {
            return Err(Error::Mapping);
        }
        Ok(Self {
            bytes,
            manifest,
            manifest_bytes,
            policy_component,
            object_count,
            attestation_count,
            provenance,
        })
    }

    pub fn manifest(&self) -> &PackageManifest<'a> {
        &self.manifest
    }

    pub fn manifest_bytes(&self) -> &'a [u8] {
        self.manifest_bytes
    }

    pub fn policy_component(&self) -> &'a [u8] {
        self.policy_component
    }

    pub fn object_mapping(&self, index: usize) -> Option<RootDescriptor> {
        if index >= self.object_count {
            return None;
        }
        let manifest_start = HEADER_BYTES;
        let mapping_start = manifest_start + self.manifest_bytes.len();
        let start = mapping_start + index * ROOT_BYTES;
        RootDescriptor::parse(&self.bytes[start..start + ROOT_BYTES]).ok()
    }

    pub fn provenance_mapping(&self) -> RootDescriptor {
        self.provenance
    }

    pub fn attestation_count(&self) -> u32 {
        self.attestation_count
    }

    pub fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }
}

pub fn encode(input: &RecordInput<'_>, output: &mut [u8]) -> Result<usize, Error> {
    let manifest = PackageManifest::parse(input.manifest).map_err(|_| Error::Manifest)?;
    if manifest.counts()[0] != input.objects.len()
        || !valid_policy_length(input.policy_component.len())
        || input.attestation_count == 0
        || u64::from(input.attestation_count)
            .checked_mul(BUILD_PROVENANCE_BYTES as u64)
            .is_none_or(|length| input.provenance.byte_length() != length)
    {
        return Err(Error::Mapping);
    }
    for (index, root) in input.objects.iter().enumerate() {
        let object = manifest.object(index).ok_or(Error::Mapping)?;
        if root.byte_length() != object.byte_length || root.object_hash() != object.hash {
            return Err(Error::Mapping);
        }
    }
    let mapping_bytes = input
        .objects
        .len()
        .checked_mul(ROOT_BYTES)
        .ok_or(Error::Mapping)?;
    let total = HEADER_BYTES
        .checked_add(input.manifest.len())
        .and_then(|value| value.checked_add(mapping_bytes))
        .and_then(|value| value.checked_add(input.policy_component.len()))
        .and_then(|value| value.checked_add(ROOT_BYTES))
        .ok_or(Error::Mapping)?;
    if total > MAX_BYTES || output.len() < total || input.manifest.len() > u32::MAX as usize {
        return Err(Error::Output);
    }

    let mut header = [0u8; HEADER_BYTES];
    header[..8].copy_from_slice(&RECORD_MAGIC);
    header[8..10].copy_from_slice(&REVISION.to_le_bytes());
    header[10..12].copy_from_slice(&(HEADER_BYTES as u16).to_le_bytes());
    header[12..16].copy_from_slice(&(input.manifest.len() as u32).to_le_bytes());
    header[16..18].copy_from_slice(&(input.objects.len() as u16).to_le_bytes());
    header[18..20].copy_from_slice(&(input.policy_component.len() as u16).to_le_bytes());
    header[20..24].copy_from_slice(&input.attestation_count.to_le_bytes());
    header[24..32].copy_from_slice(&(total as u64).to_le_bytes());
    output[..HEADER_BYTES].copy_from_slice(&header);
    let mut cursor = HEADER_BYTES;
    output[cursor..cursor + input.manifest.len()].copy_from_slice(input.manifest);
    cursor += input.manifest.len();
    for root in input.objects {
        root.encode(
            (&mut output[cursor..cursor + ROOT_BYTES])
                .try_into()
                .unwrap(),
        );
        cursor += ROOT_BYTES;
    }
    output[cursor..cursor + input.policy_component.len()].copy_from_slice(input.policy_component);
    cursor += input.policy_component.len();
    input.provenance.encode(
        (&mut output[cursor..cursor + ROOT_BYTES])
            .try_into()
            .unwrap(),
    );
    Ok(total)
}

fn valid_policy_length(length: usize) -> bool {
    (POLICY_MIN_BYTES..=POLICY_MAX_BYTES).contains(&length) && (length - 16) % 64 == 0
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap())
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}
