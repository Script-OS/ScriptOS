//! Authority-free Native ELF note descriptors.

use crate::kernel_abi::{KERNEL_ABI_REVISION, SCRIPTOS_NATIVE_TRAP_ABI};
use crate::package_requirements::{
    PackageContentRequirement, PackageContentRequirements, RecordKind,
    HEADER_BYTES as CONTENT_HEADER_BYTES,
};
#[cfg(feature = "package-format")]
use crate::package_service_requirements::PackageServiceRequirements;
use crate::startup_abi::STARTUP_ABI_REVISION;

pub const NOTE_OWNER: &[u8; 9] = b"ScriptOS\0";
pub const NT_SOS_ABI: u32 = 1;
pub const NT_SOS_IMPORTS: u32 = 2;
pub const ABI_MAGIC: [u8; 8] = *b"SOSNABI1";
pub const ABI_BYTES: usize = 256;
pub const IMPORTS_MAGIC: [u8; 8] = *b"SOSNIMP1";
pub const IMPORTS_HEADER_BYTES: usize = 24;
pub const IMPORTS_RECORD_BYTES: usize = 4;
pub const MAX_IMPORTS: usize = 64;
pub const ROLE_ENTRY: u8 = 1;
pub const ROLE_RUNTIME: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbiNote {
    pub roles: u8,
    pub link_model: u8,
    pub target_profile: [u8; 32],
    pub required_features: u64,
    pub native_abi: [u8; 16],
    pub kernel_abi: u32,
    pub trap_abi: u16,
    pub startup_abi: u16,
    pub entry_contract: [u8; 16],
    pub loader_profile: [u8; 32],
    pub abi_requirement: [u8; 32],
    pub derived_policy: [u8; 32],
    pub imports_digest: [u8; 32],
    pub service_requirements_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Framing,
    Identity,
    Role,
    Abi,
    Capacity,
    Reference,
    Requirement,
    OutputTooSmall,
}

impl AbiNote {
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() != ABI_BYTES
            || bytes[..8] != ABI_MAGIC
            || r16(bytes, 8) != 1
            || r16(bytes, 10) as usize != ABI_BYTES
            || bytes[14..16].iter().any(|b| *b != 0)
        {
            return Err(Error::Framing);
        }
        let note = Self {
            roles: bytes[12],
            link_model: bytes[13],
            target_profile: array(bytes, 16),
            required_features: r64(bytes, 48),
            native_abi: array(bytes, 56),
            kernel_abi: r32(bytes, 72),
            trap_abi: r16(bytes, 76),
            startup_abi: r16(bytes, 78),
            entry_contract: array(bytes, 80),
            loader_profile: array(bytes, 96),
            abi_requirement: array(bytes, 128),
            derived_policy: array(bytes, 160),
            imports_digest: array(bytes, 192),
            service_requirements_digest: array(bytes, 224),
        };
        note.validate()?;
        Ok(note)
    }

    pub fn encode(&self, output: &mut [u8]) -> Result<usize, Error> {
        self.validate()?;
        if output.len() < ABI_BYTES {
            return Err(Error::OutputTooSmall);
        }
        output[..ABI_BYTES].fill(0);
        output[..8].copy_from_slice(&ABI_MAGIC);
        w16(output, 8, 1);
        w16(output, 10, ABI_BYTES as u16);
        output[12] = self.roles;
        output[13] = self.link_model;
        output[16..48].copy_from_slice(&self.target_profile);
        w64(output, 48, self.required_features);
        output[56..72].copy_from_slice(&self.native_abi);
        w32(output, 72, self.kernel_abi);
        w16(output, 76, self.trap_abi);
        w16(output, 78, self.startup_abi);
        output[80..96].copy_from_slice(&self.entry_contract);
        output[96..128].copy_from_slice(&self.loader_profile);
        output[128..160].copy_from_slice(&self.abi_requirement);
        output[160..192].copy_from_slice(&self.derived_policy);
        output[192..224].copy_from_slice(&self.imports_digest);
        output[224..256].copy_from_slice(&self.service_requirements_digest);
        Ok(ABI_BYTES)
    }

    fn validate(&self) -> Result<(), Error> {
        if self.roles == 0 || self.roles & !3 != 0 || self.link_model != 1 {
            return Err(Error::Role);
        }
        if self.target_profile == [0; 32]
            || self.loader_profile == [0; 32]
            || self.abi_requirement == [0; 32]
            || self.derived_policy == [0; 32]
            || self.imports_digest == [0; 32]
            || self.service_requirements_digest == [0; 32]
            || self.native_abi == [0; 16]
        {
            return Err(Error::Identity);
        }
        if (self.roles & ROLE_ENTRY != 0) != (self.entry_contract != [0; 16]) {
            return Err(Error::Role);
        }
        if self.kernel_abi != KERNEL_ABI_REVISION
            || self.trap_abi != SCRIPTOS_NATIVE_TRAP_ABI
            || self.startup_abi != STARTUP_ABI_REVISION
        {
            return Err(Error::Abi);
        }
        Ok(())
    }
}

pub struct ImportsNote<'a> {
    bytes: &'a [u8],
    count: usize,
    contents: PackageContentRequirements<'a>,
}

impl<'a> ImportsNote<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        if bytes.len() < IMPORTS_HEADER_BYTES + CONTENT_HEADER_BYTES {
            return Err(Error::Framing);
        }
        if bytes[..8] != IMPORTS_MAGIC
            || r16(bytes, 8) != 1
            || r16(bytes, 10) as usize != IMPORTS_HEADER_BYTES
            || r16(bytes, 20) as usize != IMPORTS_RECORD_BYTES
            || r16(bytes, 22) != 0
        {
            return Err(Error::Framing);
        }
        let count = r32(bytes, 16) as usize;
        if count > MAX_IMPORTS {
            return Err(Error::Capacity);
        }
        let contents_start = IMPORTS_HEADER_BYTES
            .checked_add(count * IMPORTS_RECORD_BYTES)
            .ok_or(Error::Capacity)?;
        let contents =
            PackageContentRequirements::parse(bytes.get(contents_start..).ok_or(Error::Framing)?)
                .map_err(|_| Error::Requirement)?;
        if contents.len() != count
            || r32(bytes, 12) as usize != bytes.len()
            || r32(bytes, 12) as usize != contents_start + contents.as_bytes().len()
        {
            return Err(Error::Framing);
        }
        let note = Self {
            bytes,
            count,
            contents,
        };
        note.validate_ordinals()?;
        for index in 0..count {
            let requirement = note.contents.get(index).ok_or(Error::Reference)?;
            if requirement.kind != RecordKind::RuntimeCode || requirement.optional {
                return Err(Error::Requirement);
            }
        }
        Ok(note)
    }
    pub const fn len(&self) -> usize {
        self.count
    }
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }
    pub const fn as_bytes(&self) -> &'a [u8] {
        self.bytes
    }
    pub const fn contents(&self) -> &PackageContentRequirements<'a> {
        &self.contents
    }
    #[cfg(feature = "package-format")]
    pub fn digest(&self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS Native Imports v1\0");
        hasher.update(&(self.bytes.len() as u64).to_le_bytes());
        hasher.update(self.bytes);
        *hasher.finalize().as_bytes()
    }
    pub fn get(&self, index: usize) -> Option<(u32, PackageContentRequirement)> {
        if index >= self.count {
            return None;
        }
        Some((
            r32(
                self.bytes,
                IMPORTS_HEADER_BYTES + index * IMPORTS_RECORD_BYTES,
            ),
            self.contents.get(index)?,
        ))
    }
    fn validate_ordinals(&self) -> Result<(), Error> {
        for i in 0..self.count {
            let ordinal = r32(self.bytes, IMPORTS_HEADER_BYTES + i * IMPORTS_RECORD_BYTES);
            if ordinal as usize >= self.count {
                return Err(Error::Reference);
            }
            for j in 0..i {
                if ordinal == r32(self.bytes, IMPORTS_HEADER_BYTES + j * IMPORTS_RECORD_BYTES) {
                    return Err(Error::Reference);
                }
            }
        }
        Ok(())
    }
}

pub fn encode_imports(
    contents: &PackageContentRequirements<'_>,
    ordinals: &[u32],
    output: &mut [u8],
) -> Result<usize, Error> {
    if ordinals.len() > MAX_IMPORTS || ordinals.len() != contents.len() {
        return Err(Error::Capacity);
    }
    for index in 0..contents.len() {
        let requirement = contents.get(index).ok_or(Error::Reference)?;
        if requirement.kind != RecordKind::RuntimeCode || requirement.optional {
            return Err(Error::Requirement);
        }
        if ordinals[index] as usize >= ordinals.len()
            || ordinals[..index].contains(&ordinals[index])
        {
            return Err(Error::Reference);
        }
    }
    let total =
        IMPORTS_HEADER_BYTES + ordinals.len() * IMPORTS_RECORD_BYTES + contents.as_bytes().len();
    if output.len() < total {
        return Err(Error::OutputTooSmall);
    }
    output[..total].fill(0);
    output[..8].copy_from_slice(&IMPORTS_MAGIC);
    w16(output, 8, 1);
    w16(output, 10, IMPORTS_HEADER_BYTES as u16);
    w32(output, 12, total as u32);
    w32(output, 16, ordinals.len() as u32);
    w16(output, 20, IMPORTS_RECORD_BYTES as u16);
    for (index, ordinal) in ordinals.iter().copied().enumerate() {
        w32(
            output,
            IMPORTS_HEADER_BYTES + index * IMPORTS_RECORD_BYTES,
            ordinal,
        );
    }
    let start = IMPORTS_HEADER_BYTES + ordinals.len() * IMPORTS_RECORD_BYTES;
    output[start..total].copy_from_slice(contents.as_bytes());
    Ok(total)
}

#[cfg(feature = "package-format")]
pub fn service_requirements_digest(requirements: &PackageServiceRequirements<'_>) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"ScriptOS Native Service Requirements v1\0");
    hasher.update(&(requirements.as_bytes().len() as u64).to_le_bytes());
    hasher.update(requirements.as_bytes());
    *hasher.finalize().as_bytes()
}

fn array<const N: usize>(bytes: &[u8], offset: usize) -> [u8; N] {
    bytes[offset..offset + N].try_into().unwrap()
}
fn r16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(array(bytes, offset))
}
fn r32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(array(bytes, offset))
}
fn r64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(array(bytes, offset))
}
fn w16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}
fn w32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}
fn w64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package_requirements::{
        encode as encode_contents, PackageContentRequirement, PackageVersion, VersionRange,
    };

    fn contents<'a>(
        storage: &'a mut [u8],
        kind: RecordKind,
        optional: bool,
    ) -> PackageContentRequirements<'a> {
        let record = PackageContentRequirement {
            slot: 9,
            kind,
            optional,
            provider_package_id: [1; 32],
            version: VersionRange::new(PackageVersion::new(1, 0, 0), None),
            abi_contract: [2; 32],
            symbol_version_set_digest: if kind == RecordKind::RuntimeCode {
                [3; 32]
            } else {
                [0; 32]
            },
            optional_revision_pin: [0; 32],
        };
        let len = encode_contents(&[record], storage).unwrap();
        PackageContentRequirements::parse(&storage[..len]).unwrap()
    }

    fn many_contents<'a>(storage: &'a mut [u8], count: usize) -> PackageContentRequirements<'a> {
        let base = PackageContentRequirement {
            slot: 1,
            kind: RecordKind::RuntimeCode,
            optional: false,
            provider_package_id: [1; 32],
            version: VersionRange::new(PackageVersion::new(1, 0, 0), None),
            abi_contract: [2; 32],
            symbol_version_set_digest: [3; 32],
            optional_revision_pin: [0; 32],
        };
        let mut records = [base; MAX_IMPORTS];
        for (index, record) in records.iter_mut().take(count).enumerate() {
            record.slot = index as u32 + 1;
        }
        let len = encode_contents(&records[..count], storage).unwrap();
        PackageContentRequirements::parse(&storage[..len]).unwrap()
    }

    fn abi() -> AbiNote {
        AbiNote {
            roles: ROLE_ENTRY | ROLE_RUNTIME,
            link_model: 1,
            target_profile: [1; 32],
            required_features: 0,
            native_abi: [2; 16],
            kernel_abi: KERNEL_ABI_REVISION,
            trap_abi: SCRIPTOS_NATIVE_TRAP_ABI,
            startup_abi: STARTUP_ABI_REVISION,
            entry_contract: [3; 16],
            loader_profile: [4; 32],
            abi_requirement: [5; 32],
            derived_policy: [6; 32],
            imports_digest: [7; 32],
            service_requirements_digest: [8; 32],
        }
    }

    #[test]
    fn abi_roundtrip_and_failure_does_not_write() {
        let note = abi();
        let mut bytes = [0xa5; ABI_BYTES];
        assert_eq!(note.encode(&mut bytes), Ok(ABI_BYTES));
        assert_eq!(AbiNote::parse(&bytes), Ok(note));
        for len in 0..ABI_BYTES {
            assert!(AbiNote::parse(&bytes[..len]).is_err());
        }
        let mut bad = note;
        bad.roles = 0;
        let mut output = [0xa5; ABI_BYTES];
        assert!(bad.encode(&mut output).is_err());
        assert!(output.iter().all(|byte| *byte == 0xa5));
        bad = note;
        bad.entry_contract = [0; 16];
        assert!(bad.encode(&mut output).is_err());
        assert!(output.iter().all(|byte| *byte == 0xa5));
        bad = note;
        bad.roles = ROLE_RUNTIME;
        bad.entry_contract = [0; 16];
        assert!(bad.encode(&mut output).is_ok());
        output.fill(0xa5);
        bad = note;
        bad.link_model = 0;
        assert_eq!(bad.encode(&mut output), Err(Error::Role));
        for field in [0usize, 1, 2, 3, 4, 5, 6] {
            let mut invalid = note;
            match field {
                0 => invalid.target_profile = [0; 32],
                1 => invalid.native_abi = [0; 16],
                2 => invalid.loader_profile = [0; 32],
                3 => invalid.abi_requirement = [0; 32],
                4 => invalid.derived_policy = [0; 32],
                5 => invalid.imports_digest = [0; 32],
                _ => invalid.service_requirements_digest = [0; 32],
            }
            assert!(invalid.encode(&mut output).is_err());
            assert!(output.iter().all(|byte| *byte == 0xa5));
        }
        let mut invalid = note;
        invalid.kernel_abi = 0;
        assert_eq!(invalid.encode(&mut output), Err(Error::Abi));
        invalid = note;
        invalid.trap_abi = 0;
        assert_eq!(invalid.encode(&mut output), Err(Error::Abi));
        invalid = note;
        invalid.startup_abi = 0;
        assert_eq!(invalid.encode(&mut output), Err(Error::Abi));
    }

    #[test]
    fn short_output_and_late_invalid_records_never_write() {
        let note = abi();
        for len in 0..ABI_BYTES {
            let mut out = [0xa5; ABI_BYTES + 1];
            assert_eq!(note.encode(&mut out[..len]), Err(Error::OutputTooSmall));
            assert!(out.iter().all(|&v| v == 0xa5));
        }
        let mut bytes = [0xa5; ABI_BYTES + 1];
        note.encode(&mut bytes).unwrap();
        assert_eq!(bytes[ABI_BYTES], 0xa5);
        assert!(AbiNote::parse(&bytes).is_err());
        let mut unaligned = [0; ABI_BYTES + 1];
        unaligned[1..].copy_from_slice(&bytes[..ABI_BYTES]);
        assert_eq!(AbiNote::parse(&unaligned[1..]), Ok(note));
        for offset in [0, 8, 10, 12, 13, 14, 15, 72, 76, 78] {
            let mut bad = bytes;
            bad[offset] ^= 0x80;
            assert!(
                AbiNote::parse(&bad[..ABI_BYTES]).is_err(),
                "offset {offset}"
            );
        }

        let mut content_bytes = [0; 24 + 2 * 160];
        let content = many_contents(&mut content_bytes, 2);
        let mut out = [0xa5; 24 + 2 * 4 + 24 + 2 * 160 + 1];
        let total = out.len() - 1;
        for len in 0..total {
            assert_eq!(
                encode_imports(&content, &[1, 0], &mut out[..len]),
                Err(Error::OutputTooSmall)
            );
            assert!(out.iter().all(|&v| v == 0xa5));
        }
        for ordinals in [&[0, 0][..], &[0, 2], &[0]] {
            assert!(encode_imports(&content, ordinals, &mut out).is_err());
            assert!(out.iter().all(|&v| v == 0xa5));
        }
        assert_eq!(encode_imports(&content, &[1, 0], &mut out), Ok(total));
        assert_eq!(out[total], 0xa5);
        let parsed = ImportsNote::parse(&out[..total]).unwrap();
        assert_eq!(parsed.get(0).unwrap().0, 1);
        assert_eq!(parsed.get(1).unwrap().0, 0);
        assert!(parsed.get(2).is_none());
        assert!(parsed.get(usize::MAX).is_none());
        for offset in [0, 12, 16, 24 + 8 + 16] {
            let mut bad = out;
            bad[offset] ^= 1;
            assert!(ImportsNote::parse(&bad[..total]).is_err());
        }
        // The embedded table remains independently valid Resource data, but a
        // Native import cannot silently reinterpret it as RuntimeCode.
        let mut resource_bytes = [0; 184];
        let resource = contents(&mut resource_bytes, RecordKind::Resource, true);
        let mut mixed = [0; 212];
        mixed[..24].copy_from_slice(&out[..24]);
        w32(&mut mixed, 12, 212);
        w32(&mut mixed, 16, 1);
        mixed[28..].copy_from_slice(resource.as_bytes());
        assert!(ImportsNote::parse(&mixed).is_err());
    }

    #[test]
    fn imports_empty_and_ordinal_zero_based_roundtrip() {
        let mut empty_content_bytes = [0u8; 24];
        let empty_len = encode_contents(&[], &mut empty_content_bytes).unwrap();
        let empty = PackageContentRequirements::parse(&empty_content_bytes[..empty_len]).unwrap();
        let mut output = [0xa5; 48];
        let len = encode_imports(&empty, &[], &mut output).unwrap();
        assert_eq!(len, 48);
        assert_eq!(ImportsNote::parse(&output[..len]).unwrap().len(), 0);
        assert_eq!(&output[..8], &IMPORTS_MAGIC);

        let mut content_bytes = [0u8; 184];
        let content = contents(&mut content_bytes, RecordKind::RuntimeCode, false);
        let mut output = [0xa5; 212];
        let len = encode_imports(&content, &[0], &mut output).unwrap();
        let parsed = ImportsNote::parse(&output[..len]).unwrap();
        assert_eq!(parsed.get(0).unwrap().0, 0);
        assert_eq!(parsed.get(0).unwrap().1, content.get(0).unwrap());
    }

    #[test]
    fn imports_reject_optional_resource_bad_ordinals_and_tail() {
        let mut resource_bytes = [0u8; 184];
        let resource = contents(&mut resource_bytes, RecordKind::Resource, false);
        let mut output = [0xa5; 212];
        assert_eq!(
            encode_imports(&resource, &[0], &mut output),
            Err(Error::Requirement)
        );
        assert!(output.iter().all(|byte| *byte == 0xa5));

        let mut runtime_bytes = [0u8; 184];
        let runtime = contents(&mut runtime_bytes, RecordKind::RuntimeCode, false);
        assert_eq!(
            encode_imports(&runtime, &[1], &mut output),
            Err(Error::Reference)
        );
        assert!(output.iter().all(|byte| *byte == 0xa5));

        let len = encode_imports(&runtime, &[0], &mut output).unwrap();
        let mut tailed = [0u8; 213];
        tailed[..len].copy_from_slice(&output[..len]);
        tailed[len] = 1;
        assert!(ImportsNote::parse(&tailed).is_err());
    }

    #[test]
    fn imports_cover_full_capacity_truncation_unaligned_and_header_drift() {
        let mut content_bytes = [0u8; 24 + MAX_IMPORTS * 160];
        let content = many_contents(&mut content_bytes, MAX_IMPORTS);
        let mut output = [0xa5; 24 + MAX_IMPORTS * 4 + 24 + MAX_IMPORTS * 160];
        let ordinals: [u32; MAX_IMPORTS] = core::array::from_fn(|index| index as u32);
        let len = encode_imports(&content, &ordinals, &mut output).unwrap();
        assert_eq!(
            ImportsNote::parse(&output[..len]).unwrap().len(),
            MAX_IMPORTS
        );
        assert_eq!(
            encode_imports(&content, &[0; MAX_IMPORTS + 1], &mut output),
            Err(Error::Capacity)
        );
        for cut in 0..len {
            assert!(ImportsNote::parse(&output[..cut]).is_err(), "cut {cut}");
        }
        let mut unaligned = [0u8; 1 + 24 + MAX_IMPORTS * 4 + 24 + MAX_IMPORTS * 160];
        unaligned[1..1 + len].copy_from_slice(&output[..len]);
        assert_eq!(
            ImportsNote::parse(&unaligned[1..1 + len]).unwrap().len(),
            MAX_IMPORTS
        );
        for (offset, value) in [(8, 2u8), (10, 1u8), (20, 3u8), (22, 1u8)] {
            let mut bad = output;
            bad[offset] = value;
            assert!(ImportsNote::parse(&bad[..len]).is_err());
        }
        let mut bad = output;
        bad[16..20].copy_from_slice(&65u32.to_le_bytes());
        assert!(ImportsNote::parse(&bad[..len]).is_err());
        let mut duplicate = output;
        duplicate[24 + 4..24 + 8].copy_from_slice(&0u32.to_le_bytes());
        assert!(ImportsNote::parse(&duplicate[..len]).is_err());
    }

    #[cfg(feature = "package-format")]
    #[test]
    fn digest_domains_are_distinct() {
        let mut content_bytes = [0u8; 24];
        let content_len = crate::package_requirements::encode(&[], &mut content_bytes).unwrap();
        let content = PackageContentRequirements::parse(&content_bytes[..content_len]).unwrap();
        let mut imports = [0u8; 48];
        let len = encode_imports(&content, &[], &mut imports).unwrap();
        let a = ImportsNote::parse(&imports[..len]).unwrap().digest();
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"ScriptOS Native Service Requirements v1\0");
        hasher.update(&(len as u64).to_le_bytes());
        hasher.update(&imports[..len]);
        assert_ne!(a, *hasher.finalize().as_bytes());
    }
}
